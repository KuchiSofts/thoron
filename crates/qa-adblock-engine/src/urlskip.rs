// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-urlskip-check`: native ad blocking, `$urlskip`, checked end to end and offline
//! (ROADMAP P5.26): a navigation to a tracking redirector sent straight to the address written inside it (from a
//! parameter, and decoded from base64), but not a form sent with POST nor a frame, with native blocking on and
//! off. The whole text is [`crate::texts::URLSKIP_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine;
use regex::Regex;
use serde_json::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Server};
use thoron_qa::{bench, files, http, py};

use crate::common::{self, full, get, get_text};
use crate::Options;

pub const DEST: &str = "dest.test";
/// The test server speaks plain HTTP: the browser must not try HTTPS first (as in `adblock-cosmetic-check`).
pub const NO_HTTPS_FIRST: &str = "HttpsUpgrades,HttpsFirstBalancedModeAutoEnable";
pub const SETTLE_S: f64 = 3.0;
// ||host^$urlskip=?name  and  ||host/path?name=$urlskip=?name -base64 (with or without "doc,")
static PARAM_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\|\|([a-z0-9.-]+)\^\$(?:doc,|document,)?urlskip=\?([A-Za-z_][A-Za-z0-9_]*)"));
/// The rule names the parameter twice (Python's pattern says so with a back reference; here the two are
/// compared after the match).
static BASE64_RE: LazyLock<Regex> = LazyLock::new(|| {
    full(concat!(
        r"\|\|([a-z0-9.-]+)((?:/[A-Za-z0-9_.-]+)+)\?([A-Za-z_][A-Za-z0-9_]*)=",
        r"\$(?:doc,|document,)?urlskip=\?([A-Za-z_][A-Za-z0-9_]*) -base64"
    ))
});

/// One scenario: its name, the case it uses, whether the redirector is skipped, how it is opened.
pub struct Scenario {
    pub name: &'static str,
    pub case: &'static str,
    pub skipped: bool,
    pub how: &'static str,
}

pub const SCENARIOS: [Scenario; 4] = [
    Scenario {
        name: "param",
        case: "param",
        skipped: true,
        how: "open",
    },
    Scenario {
        name: "base64",
        case: "base64",
        skipped: true,
        how: "open",
    },
    Scenario {
        name: "post",
        case: "param",
        skipped: false,
        how: "post",
    },
    Scenario {
        name: "frame",
        case: "param",
        skipped: false,
        how: "frame",
    },
];

/// `cases()`: the first usable rule of each kind in the lists. A kind without one is left out.
pub fn cases(lists_text: &str) -> Map<String, Value> {
    let mut out = Map::new();
    for line in common::lines(lists_text) {
        if let Some(m) = PARAM_RE.captures(line).filter(|_| !out.contains_key("param")) {
            out.insert(
                "param".into(),
                json!({"host": &m[1], "path": "/", "name": &m[2], "base64": false}),
            );
        } else if let Some(m) = BASE64_RE
            .captures(line)
            .filter(|m| !out.contains_key("base64") && m[3] == m[4])
        {
            out.insert(
                "base64".into(),
                json!({"host": &m[1], "path": &m[2], "name": &m[3], "base64": true}),
            );
        }
    }
    out
}

/// `hosts()`: the rules' site names and the destination's, sorted.
pub fn hosts(found: &Map<String, Value>) -> Vec<String> {
    let mut names: Vec<String> = found.values().map(|case| get_text(case, "host")).collect();
    names.push(DEST.into());
    names.sort();
    names.dedup();
    names
}

/// `redirector_url()`: the redirector's address with the destination written in it.
pub fn redirector_url(case: &Value, destination: &str) -> String {
    let value = if py::truthy_of(get(case, "base64")) {
        base64::engine::general_purpose::STANDARD.encode(destination.as_bytes())
    } else {
        destination.to_string()
    };
    format!(
        "http://{}{}?{}={}",
        get_text(case, "host"),
        get_text(case, "path"),
        get_text(case, "name"),
        py::quote(&value, "")
    )
}

/// A request the server got: host, path with query, method.
pub type Seen = (String, String, String);

/// `problems()`: whether the redirector was skipped (or not) as the scenario wants.
pub fn problems(name: &str, skipped: bool, host: &str, seen: &[Seen], method: &str) -> Vec<String> {
    let asked = seen.iter().any(|(h, _, m)| h == host && m == method);
    let landed = seen
        .iter()
        .any(|(h, p, _)| h == DEST && p.contains(&format!("case={name}")));
    let mut out = Vec::new();
    if skipped {
        if seen.iter().any(|(h, _, _)| h == host) {
            out.push(format!("the redirector was asked ({host})"));
        }
        if !landed {
            out.push("the destination was not reached".into());
        }
    } else {
        if !asked {
            out.push(format!("the redirector was not asked with {method} ({host})"));
        }
        if landed {
            out.push("the navigation was sent on to the destination".into());
        }
    }
    out
}

fn skip_server() -> Result<(Server, Arc<Mutex<Vec<Seen>>>)> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let shared = seen.clone();
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        let host = common::host_of(request);
        shared.lock().unwrap_or_else(|e| e.into_inner()).push((
            host.clone(),
            request.path.clone(),
            request.method.clone(),
        ));
        let (path, query) = match common::urlsplit(&request.path) {
            Ok(split) => split,
            // urlsplit's ValueError: Python's handler raised
            Err(text) => return reply.fail(format!("ValueError: {text}")),
        };
        let to = common::query_value(&query, "to").unwrap_or_default();
        let body = if host == "127.0.0.1" && path == "/post.html" {
            format!(
                "<form id=\"f\" method=\"post\" action=\"{to}\"><input name=\"a\" value=\"1\"></form>\
                 <script>document.getElementById(\"f\").submit();</script>"
            )
        } else if host == "127.0.0.1" && path == "/frame.html" {
            format!("<iframe src=\"{to}\" width=\"300\" height=\"100\"></iframe>")
        } else {
            format!("<p>{}</p>", if host == DEST { "landed" } else { "redirector" })
        };
        let data = format!("<!doctype html><meta charset=\"utf-8\"><title>urlskip check</title>{body}");
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html; charset=utf-8");
        reply.send_header("Content-Length", &data.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_ok() {
            let _ = reply.write(data.as_bytes());
        }
    })?;
    Ok((server, seen))
}

/// The command line `run_mode()` starts the browser with.
pub fn launch_command(browser: &Path, profile: &Path, port: u16, names: &[String], native: bool) -> Vec<String> {
    let rules: Vec<String> = names.iter().map(|h| format!("MAP {h} 127.0.0.1:{port}")).collect();
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
    ];
    if native {
        args.push("--enable-features=ThoronNativeAdblock".into());
        args.push(format!("--disable-features={NO_HTTPS_FIRST}"));
    } else {
        args.push(format!("--disable-features=ThoronNativeAdblock,{NO_HTTPS_FIRST}"));
    }
    args.push(format!(
        "--host-resolver-rules={}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        rules.join(", ")
    ));
    args.push("--remote-debugging-address=127.0.0.1".into());
    args.push("--remote-debugging-port=0".into());
    args.push("about:blank".into());
    args
}

/// `run_mode()`: every scenario with native blocking on or off; a line for each, and the problems.
pub fn run_mode(
    browser: &Path,
    work: &Path,
    found: &Map<String, Value>,
    native: bool,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let mut found_problems: Vec<String> = Vec::new();
    let profile = common::mkdtemp("urlskip-", work)?;
    let (server, seen) = skip_server()?;
    let server_port = server.port();
    let mut proc = bench::spawn(
        &launch_command(browser, &profile, server_port, &hosts(found), native),
        false,
    )?;
    let devtools = devtools_port(&profile)?;
    let ran = (|| -> Result<()> {
        let target = http::put_json(&format!("http://127.0.0.1:{devtools}/json/new?about:blank"), 20.0)?;
        let mut tab = common::connect(&target)?;
        // the engine is loaded by the first page; give it a moment before the scenarios
        tab.call(
            "Page.navigate",
            json!({"url": format!("http://{DEST}/landed.html?case=warm-up")}),
        )?;
        py::sleep(SETTLE_S + 2.0);
        for scenario in &SCENARIOS {
            let case = found
                .get(scenario.case)
                .ok_or_else(|| thoron_qa::Error::key(scenario.case))?;
            let to = redirector_url(case, &format!("http://{DEST}/landed.html?case={}", scenario.name));
            let url = if scenario.how == "open" {
                to.clone()
            } else {
                format!(
                    "http://127.0.0.1:{server_port}/{}.html?to={}",
                    scenario.how,
                    py::quote(&to, "")
                )
            };
            seen.lock().unwrap_or_else(|e| e.into_inner()).clear();
            tab.call("Page.navigate", json!({"url": url}))?;
            py::sleep(SETTLE_S);
            let skipped = scenario.skipped && native;
            let method = if scenario.how == "post" { "POST" } else { "GET" };
            let log = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let found_here = problems(scenario.name, skipped, &get_text(case, "host"), &log, method);
            let mode = if native { "native" } else { "control" };
            let detail = if skipped && found_here.is_empty() {
                "the destination, the redirector never asked".to_string()
            } else if found_here.is_empty() {
                "the redirector".to_string()
            } else {
                found_here.join("; ")
            };
            let _ = writeln!(
                out,
                "{}  {mode} {}: {detail}",
                common::verdict(&found_here),
                scenario.name
            );
            found_problems.extend(found_here.iter().map(|p| format!("{mode} {}: {p}", scenario.name)));
        }
        tab.close();
        Ok(())
    })();
    close_browser(devtools, &mut proc)?;
    drop(server);
    ran?;
    files::rmtree(&profile);
    Ok(found_problems)
}

/// `main()`: the cases of the lists, both modes, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let found = match common::read_text(&lists_file) {
        Ok(text) => cases(&text),
        Err(e) => return common::ended(err, e.into()),
    };
    let missing: Vec<&str> = ["param", "base64"]
        .into_iter()
        .filter(|kind| !found.contains_key(*kind))
        .collect();
    if !missing.is_empty() {
        let _ = writeln!(
            out,
            "URLSKIP CHECK: FAILED (the lists hold no simple rule of the kind: {})",
            missing.join(", ")
        );
        return 1;
    }
    for (kind, case) in &found {
        let path = get_text(case, "path");
        let shown = if path == "/" { "" } else { path.as_str() };
        let _ = writeln!(
            out,
            "{kind}: ||{}{shown} reads ?{}",
            get_text(case, "host"),
            get_text(case, "name")
        );
    }
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let mut found_problems = Vec::new();
    for native in [true, false] {
        match run_mode(&a.browser, &a.work, &found, native, out) {
            Ok(problems) => found_problems.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found_problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("URLSKIP", &found_problems));
    if found_problems.is_empty() {
        0
    } else {
        1
    }
}
