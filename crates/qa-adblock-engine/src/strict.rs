// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/adblock_strict_check.py: native ad blocking, strict blocking: a page the lists block is not opened,
//! checked end to end and offline (ROADMAP P5.37), with the hosts of EasyList's first plain host rule and of
//! uBlock Origin's badware list's first `$doc` and `$all` rules, in three modes (control, native, site-off). The
//! whole text is [`crate::texts::STRICT_DOC`]. [`PLAIN_HOST`], [`page_hosts`] and the server are shared with the
//! proceed check.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use serde_json::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, full, get, get_text, open_tab};
use crate::Options;
use thoron_qa::adblock_earlyhints_check::ad_host;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const PLAIN_HOST: &str = "plain-strict.test";
pub const BLOCKED_TITLE: &str = "Thoron blocked this page";
pub const SETTLE_S: f64 = 2.5;
static PAGE_RULE: LazyLock<Regex> = LazyLock::new(|| full(r"\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^\$(doc|document|all)"));

/// `page_hosts()`: the first `$doc` (or `$document`) and the first `$all` rule of uBlock Origin's badware list
/// that name a whole host and nothing more: {"doc": host, "all": host}, in the order they were found.
pub fn page_hosts(lists_text: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    let mut current = String::new();
    for line in common::lines(lists_text) {
        if let Some(name) = line.strip_prefix("! thoron-list: ") {
            current = py::strip(name).to_string();
        } else if current == "ublock-badware" {
            if let Some(m) = PAGE_RULE.captures(line) {
                if NOT_FOR_REPORTS.iter().any(|word| m[1].contains(word)) {
                    continue;
                }
                let kind = if &m[2] == "all" { "all" } else { "doc" };
                if !found.iter().any(|(k, _)| k == kind) {
                    found.push((kind.to_string(), m[1].to_string()));
                }
            }
        }
    }
    found
}

/// The host of `kind` in `hosts` ("" when there is none).
pub fn host<'a>(hosts: &'a [(String, String)], kind: &str) -> &'a str {
    hosts
        .iter()
        .find(|(k, _)| k == kind)
        .map(|(_, h)| h.as_str())
        .unwrap_or("")
}

/// `{'doc': ..., 'all': ...}` as Python prints the dict.
pub fn hosts_repr(hosts: &[(String, String)]) -> String {
    let parts: Vec<String> = hosts
        .iter()
        .map(|(k, h)| format!("{}: {}", common::repr(k), common::repr(h)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// `cases()`: the address of each page the check opens.
pub fn cases(hosts: &[(String, String)]) -> Vec<(&'static str, String)> {
    let onward = py::quote(&format!("http://{PLAIN_HOST}/landing"), "");
    vec![
        ("host", format!("http://{}/page", host(hosts, "host"))),
        ("doc", format!("http://{}/page", host(hosts, "doc"))),
        ("all", format!("http://{}/page", host(hosts, "all"))),
        ("plain", format!("http://{PLAIN_HOST}/page")),
        ("redirect", format!("http://{PLAIN_HOST}/go")),
        ("onward", format!("http://{}/click?url={onward}", host(hosts, "host"))),
    ]
}

fn title(seen: &Value, kind: &str) -> Option<Value> {
    get(&common::get_object(seen, kind), "title").cloned()
}

/// `native_problems()`: what is wrong with what the pages showed (`seen`: each page's title, text and links,
/// and under "asked" the (host, path) pairs the server was asked for) with blocking on.
pub fn native_problems(seen: &Value, hosts: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    let asked: Vec<(String, String)> = common::items(get(seen, "asked").unwrap_or(&Value::Null))
        .iter()
        .map(|item| {
            let parts = common::items(item);
            let at = |i: usize| parts.get(i).map(py::str).unwrap_or_default();
            (at(0), at(1))
        })
        .collect();
    for kind in ["host", "doc", "all"] {
        let page = common::get_object(seen, kind);
        let named = host(hosts, kind);
        if !py::eq_of(get(&page, "title"), &json!(BLOCKED_TITLE)) {
            out.push(format!(
                "the {kind} page was opened (title {})",
                py::repr_of(get(&page, "title"))
            ));
        } else if !get_text(&page, "text").contains(named) {
            out.push(format!("the blocked {kind} page does not name its site {named}"));
        }
        if asked.iter().any(|(name, _)| name == named) {
            out.push(format!("the {kind} host was asked"));
        }
    }
    if !py::eq_of(title(seen, "plain").as_ref(), &json!("plain")) {
        out.push("the plain page did not open".into());
    }
    if !py::eq_of(title(seen, "redirect").as_ref(), &json!(BLOCKED_TITLE)) {
        out.push("a redirect to a blocked host was followed".into());
    }
    let onward = common::get_object(seen, "onward");
    let landing = format!("http://{PLAIN_HOST}/landing");
    if !py::eq_of(get(&onward, "title"), &json!(BLOCKED_TITLE)) {
        out.push("the blocked redirector was opened".into());
    } else if !common::contains_value(get(&onward, "links").unwrap_or(&json!([])), &json!(landing)) {
        out.push("the blocked redirector's page does not offer where it sends on to".into());
    } else if !asked
        .iter()
        .any(|(name, path)| name == PLAIN_HOST && path == "/landing")
    {
        out.push("the link to where the redirector sends on to did not open it".into());
    }
    out
}

/// `opened_problems()`: with blocking off (or ads allowed) every page of `kinds` opens.
pub fn opened_problems(seen: &Value, kinds: &[&str]) -> Vec<String> {
    kinds
        .iter()
        .filter(|kind| !py::eq_of(title(seen, kind).as_ref(), &json!("plain")))
        .map(|kind| {
            format!(
                "the {kind} page was not opened (title {})",
                py::repr_of(title(seen, kind).as_ref())
            )
        })
        .collect()
}

/// What the server was asked: (host, path) pairs.
pub type Asked = Arc<Mutex<BTreeSet<(String, String)>>>;

fn send(reply: &mut Responder, status: u16, body: &[u8], headers: &[(&str, &str)]) {
    reply.send_response(status);
    reply.send_header("Content-Type", "text/html; charset=utf-8");
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    for (name, value) in headers {
        reply.send_header(name, value);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

/// `Server`: answers for every name used, writes down which (host, path) were asked; `/go` of the plain host
/// sends the browser to the page of the "host" host.
pub fn strict_server(hosts: &[(String, String)]) -> Result<(Server, Asked)> {
    let asked: Asked = Arc::new(Mutex::new(BTreeSet::new()));
    let shared = asked.clone();
    let mut names: BTreeSet<String> = hosts.iter().map(|(_, h)| h.clone()).collect();
    names.insert(PLAIN_HOST.into());
    let go = format!("http://{}/page", host(hosts, "host"));
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let name = common::host_of(request);
        let path = request.path.split('?').next().unwrap_or("").to_string();
        if name == "127.0.0.1" && path == "/warm.html" {
            send(reply, 200, WARM_HTML.as_bytes(), &[]);
            return;
        }
        if names.contains(&name) && path != "/favicon.ico" {
            shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((name.clone(), path.clone()));
        }
        if name == PLAIN_HOST && path == "/go" {
            send(reply, 302, b"", &[("Location", &go)]);
        } else {
            send(reply, 200, b"<!doctype html><title>plain</title><p>a page</p>", &[]);
        }
    })?;
    Ok((server, asked))
}

pub const READ: &str = r#"JSON.stringify({title: document.title, text: document.body ? document.body.innerText : '',
  links: Array.from(document.querySelectorAll('a[href]')).map((a) => a.href)})"#;

/// `_visit()`: `url` opened in a new tab; the tab, and what it shows.
fn visit(port: u16, url: &str) -> Result<(WebSocket, Value)> {
    let mut ws = open_tab(port, "about:blank")?;
    ws.call("Page.navigate", json!({"url": url}))?;
    py::sleep(SETTLE_S);
    let reply = ws.call("Runtime.evaluate", json!({"expression": READ, "returnByValue": true}))?;
    let shown = common::loads_or(&common::value_of(&reply), "{}")?;
    Ok((ws, shown))
}

/// `_allow_ads_on()`: ads allowed on `host` the way the Settings page does it.
fn allow_ads_on(port: u16, host: &str) -> Result<()> {
    let mut ws = open_tab(port, "chrome://settings/content/ads")?;
    let called = (|| -> Result<()> {
        py::sleep(3.0);
        ws.call("Runtime.evaluate", json!({"expression": common::allow_call(host)}))?;
        py::sleep(1.0);
        Ok(())
    })();
    ws.close();
    called
}

/// `run_mode()`: the pages opened in one mode; a line for the mode, and the problems, each named with it.
pub fn run_mode(
    browser: &Path,
    work: &Path,
    hosts: &[(String, String)],
    mode: &str,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let profile = common::mkdtemp(&format!("strict-{mode}-"), work)?;
    let mut seen = Map::new();
    let urls = cases(hosts);
    let (server, asked) = strict_server(hosts)?;
    let mut names: BTreeSet<String> = hosts.iter().map(|(_, h)| h.clone()).collect();
    names.insert(PLAIN_HOST.into());
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut proc = launch(browser, &profile, server.port(), &refs, mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<Vec<String>> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            allow_ads_on(devtools, host(hosts, "host"))?;
        }
        if mode != "control" {
            common::warm_up(devtools, server.port())?;
        }
        let kinds: &[&str] = if mode == "site-off" {
            &["host"]
        } else {
            &["host", "doc", "all", "plain", "redirect", "onward"]
        };
        for kind in kinds {
            let url = &urls.iter().find(|(k, _)| k == kind).ok_or_else(|| Error::key(kind))?.1;
            let (mut ws, shown) = visit(devtools, url)?;
            let links = get(&shown, "links").is_some_and(py::truthy);
            seen.insert(kind.to_string(), shown);
            let clicked = (|| -> Result<()> {
                if *kind == "onward" && mode == "native" && links {
                    ws.call(
                        "Runtime.evaluate",
                        json!({"expression": "document.querySelector('a[href]').click(); 1", "userGesture": true}),
                    )?;
                    py::sleep(SETTLE_S);
                }
                Ok(())
            })();
            ws.close();
            clicked?;
        }
        let pairs: Vec<Value> = asked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(h, p)| json!([h, p]))
            .collect();
        seen.insert("asked".into(), Value::Array(pairs));
        let seen = Value::Object(seen.clone());
        Ok(if mode == "native" {
            native_problems(&seen, hosts)
        } else if mode == "site-off" {
            opened_problems(&seen, &["host"])
        } else {
            opened_problems(&seen, &["host", "doc", "all", "plain"])
        })
    })();
    let found = match ran {
        Ok(found) => found,
        Err(e) if common::caught(&e) || matches!(e, Error::Key(_)) => vec![format!("the run failed: {e}")],
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let brief: Map<String, Value> = seen
        .iter()
        .filter(|(k, _)| *k != "asked")
        .map(|(k, v)| {
            let shown = if v.is_object() {
                get(v, "title").cloned().unwrap_or(Value::Null)
            } else {
                v.clone()
            };
            (k.clone(), shown)
        })
        .collect();
    let more = if found.is_empty() {
        String::new()
    } else {
        format!("; {}", found.join("; "))
    };
    let _ = writeln!(
        out,
        "{}  {mode}: {}{more}",
        common::verdict(&found),
        py::dumps(&Value::Object(brief))
    );
    Ok(found.into_iter().map(|p| format!("{mode}: {p}")).collect())
}

/// `main()`: the hosts of the lists, every mode, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let text = match common::read_text(&lists_file) {
        Ok(text) => text,
        Err(e) => return common::ended(err, e.into()),
    };
    let mut hosts = page_hosts(&text);
    let host = ad_host(&text);
    let kinds: BTreeSet<&str> = hosts.iter().map(|(k, _)| k.as_str()).collect();
    let Some(host) = host.filter(|_| kinds == BTreeSet::from(["doc", "all"])) else {
        let _ = writeln!(
            out,
            "STRICT CHECK: FAILED (the lists hold no plain host rule, or no $doc and $all rule for a host)"
        );
        return 1;
    };
    hosts.push(("host".into(), host));
    let _ = writeln!(out, "    hosts: {}", hosts_repr(&hosts));
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut found = Vec::new();
    for mode in MODES {
        match run_mode(&browser, &a.work, &hosts, mode, out) {
            Ok(problems) => found.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("STRICT", &found));
    if found.is_empty() {
        0
    } else {
        1
    }
}
