// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/adblock_earlyhints_check.py: native ad blocking, preloads announced by "103 Early Hints", checked
//! end to end and offline (ROADMAP P5.28): a page that announces a script of an ad host and a style sheet of a
//! plain host that way, in three modes (control, native, site-off). The whole text is
//! [`crate::texts::EARLYHINTS_DOC`]. [`ad_host`] is shared: the rules and strict checks use it too.

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use serde_json::{json, Value};
use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::{launch, navigate};
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, full, get};
use crate::Options;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const PAGE_HOST: &str = "hints-check.test";
pub const PLAIN_HOST: &str = "plain-hints.test";
pub const AD_PATH: &str = "/early.js";
pub const PLAIN_PATH: &str = "/early.css";
/// The page itself comes this long after its early hints.
pub const HINT_WAIT_S: f64 = 1.5;
pub const SETTLE_S: f64 = 4.0;
static HOST_RULE: LazyLock<Regex> = LazyLock::new(|| full(r"\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^"));

/// `ad_host()`: the first rule of EasyList that blocks a whole host and nothing more.
pub fn ad_host(lists_text: &str) -> Option<String> {
    let mut current = String::new();
    for line in common::lines(lists_text) {
        if let Some(name) = line.strip_prefix("! thoron-list: ") {
            current = py::strip(name).to_string();
        } else if current == "easylist" {
            if let Some(m) = HOST_RULE.captures(line) {
                if !NOT_FOR_REPORTS.iter().any(|word| m[1].contains(word)) {
                    return Some(m[1].to_string());
                }
            }
        }
    }
    None
}

/// `early_hints()`: the "103 Early Hints" answer that announces both preloads.
pub fn early_hints(ad_url: &str, plain_url: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 103 Early Hints\r\n\
         Link: <{ad_url}>; rel=preload; as=script\r\n\
         Link: <{plain_url}>; rel=preload; as=style\r\n\r\n"
    )
    .into_bytes()
}

/// `problems()`: what is wrong with what the server was asked (`asked`: "page", the ad host and the plain host,
/// each true when it was).
pub fn problems(native: bool, asked: &Value, host: &str) -> Vec<String> {
    let was = |key: &str| py::truthy_of(get(asked, key));
    let mut out = Vec::new();
    if !was("page") {
        out.push("the page itself did not load".to_string());
    }
    if native && was(host) {
        out.push("the preload from the ad host was made".into());
    }
    if !native && !was(host) {
        out.push("the preload from the ad host was not made, though blocking is off".into());
    }
    if !was(PLAIN_HOST) {
        out.push("the plain preload was not made".into());
    }
    out
}

fn send(reply: &mut Responder, ctype: &str, body: &[u8]) {
    reply.send_response(200);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

type Asked = Arc<Mutex<Value>>;

fn hints_server(host: &str) -> Result<(Server, Asked)> {
    let mut first = serde_json::Map::new();
    first.insert("page".into(), json!(false));
    first.insert(host.into(), json!(false));
    first.insert(PLAIN_HOST.into(), json!(false));
    let asked: Asked = Arc::new(Mutex::new(Value::Object(first)));
    let (host, seen) = (host.to_string(), asked.clone());
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let mark = |key: &str| {
            if let Value::Object(map) = &mut *seen.lock().unwrap_or_else(|e| e.into_inner()) {
                map.insert(key.into(), json!(true));
            }
        };
        let name = common::host_of(request);
        if name == "127.0.0.1" && request.path == "/warm.html" {
            send(reply, "text/html; charset=utf-8", WARM_HTML.as_bytes());
        } else if name == PAGE_HOST && request.path == "/page.html" {
            let hints = early_hints(
                &format!("http://{host}{AD_PATH}"),
                &format!("http://{PLAIN_HOST}{PLAIN_PATH}"),
            );
            if reply.write(&hints).is_err() || reply.flush().is_err() {
                return;
            }
            py::sleep(HINT_WAIT_S);
            mark("page");
            send(
                reply,
                "text/html; charset=utf-8",
                b"<!doctype html><title>Thoron early hints check</title><p>page</p>",
            );
        } else if name == host && request.path == AD_PATH {
            mark(&host);
            send(reply, "text/javascript", b"// ad\n");
        } else if name == PLAIN_HOST && request.path == PLAIN_PATH {
            mark(PLAIN_HOST);
            send(reply, "text/css", b"p{color:inherit}\n");
        } else {
            send(reply, "text/plain", b"not here");
        }
    })?;
    Ok((server, asked))
}

/// `run_mode()`: the page loaded in one mode; the problems found, each named with the mode.
pub fn run_mode(browser: &Path, work: &Path, host: &str, mode: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp(&format!("hints-{mode}-"), work)?;
    let (server, asked) = hints_server(host)?;
    let server_port = server.port();
    // Sites send early hints over HTTP/2 or 3; the local server speaks HTTP/1.1, for which Chromium reads them
    // only with this feature. What the browser then does with them is the same.
    let mut proc = launch(
        browser,
        &profile,
        server_port,
        &[PAGE_HOST, PLAIN_HOST, host],
        mode != "control",
        &["EnableEarlyHintsOnHttp11"],
    )?;
    let mut port = None;
    let ran = (|| -> Result<Vec<String>> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &[PAGE_HOST.to_string()])?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        navigate(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        py::sleep(HINT_WAIT_S + SETTLE_S);
        let seen = asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Ok(problems(mode == "native", &seen, host))
    })();
    let found = match ran {
        Ok(found) => found,
        Err(e) if common::caught(&e) => vec![format!("the run failed: {e}")],
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let seen = asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let state = |key: &str| {
        if py::truthy_of(get(&seen, key)) {
            "asked"
        } else {
            "not asked"
        }
    };
    let more = if found.is_empty() {
        String::new()
    } else {
        format!("; {}", found.join("; "))
    };
    let _ = writeln!(
        out,
        "{}  {mode}: ad host {}, plain host {}{more}",
        common::verdict(&found),
        state(host),
        state(PLAIN_HOST)
    );
    Ok(found.into_iter().map(|p| format!("{mode}: {p}")).collect())
}

/// `main()`: the ad host of the lists, every mode, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let text = match common::read_text(&lists_file) {
        Ok(text) => text,
        Err(e) => return common::ended(err, e.into()),
    };
    let Some(host) = ad_host(&text) else {
        let _ = writeln!(out, "EARLY HINTS CHECK: FAILED (EasyList holds no plain host rule)");
        return 1;
    };
    let _ = writeln!(out, "    ad host: {host}");
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut found = Vec::new();
    for mode in MODES {
        match run_mode(&browser, &a.work, &host, mode, out) {
            Ok(problems) => found.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("EARLY HINTS", &found));
    if found.is_empty() {
        0
    } else {
        1
    }
}
