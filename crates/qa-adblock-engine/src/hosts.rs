// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-hosts-check`: Thoron adblock, lines that only name a host: the host is stopped,
//! checked end to end and offline (ROADMAP S.14): a plain host name and a hosts file line typed into My filters, and
//! the steps before, stopped and others. The whole text is [`crate::texts::HOSTS_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Server};
use thoron_qa::{bench, py};

use crate::common::{self, get, open_tab};
use crate::Options;

pub const PLAIN: &str = "plain-line.test";
pub const HOSTS_FILE: &str = "hosts-line.test";
pub const OTHER: &str = "other-site.test";
pub const LINES: &str = "plain-line.test\n0.0.0.0 hosts-line.test\n127.0.0.1 localhost.localdomain\n";
pub const BLOCKED_TITLE: &str = "Thoron blocked this page";
pub const SETTLE_S: f64 = 2.5;
/// name -> (address, whether the lines stop it)
pub const PAGES: [(&str, &str, bool); 5] = [
    ("plain", "http://plain-line.test/page", true),
    ("plain-www", "http://www.plain-line.test/", true),
    ("hosts-file", "http://hosts-line.test/", true),
    ("mention", "http://other-site.test/?next=plain-line.test", false),
    ("other", "http://other-site.test/page", false),
];
pub const READ: &str = "JSON.stringify({title: document.title, text: document.body ? document.body.innerText : ''})";

/// `seen[name].get(key)`: the page's answer read with Python's get (`seen` holds every page).
fn page_get(seen: &Value, name: &str, key: &str) -> Result<Value> {
    let page = get(seen, name).cloned().unwrap_or_else(|| json!({}));
    Ok(common::pget(&page, key)?.cloned().unwrap_or(Value::Null))
}

fn host_of(address: &str) -> &str {
    address.split('/').nth(2).unwrap_or("")
}

/// `before_problems()`: without the lines every page opens.
pub fn before_problems(seen: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (name, _, _) in PAGES {
        let title = page_get(seen, name, "title")?;
        if !py::eq(&title, &json!("a page")) {
            out.push(format!(
                "before: {name} did not open without the lines ({})",
                py::repr(&title)
            ));
        }
    }
    Ok(out)
}

/// `stopped_problems()`: the pages of the hosts the lines name are not opened, the blocked page names the site,
/// and the server is not asked (`asked`: the hosts it was asked for).
pub fn stopped_problems(seen: &Value, asked: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (name, address, stopped) in PAGES {
        if !stopped {
            continue;
        }
        let host = host_of(address);
        let title = page_get(seen, name, "title")?;
        if !py::eq(&title, &json!(BLOCKED_TITLE)) {
            out.push(format!("stopped: {address} was opened ({})", py::repr(&title)));
        } else {
            // `host.removeprefix("www.") not in seen[name].get("text", "")`: Python's `in` on the page's text
            let page = get(seen, name).cloned().unwrap_or_else(|| json!({}));
            let text = common::pget(&page, "text")?.cloned().unwrap_or_else(|| json!(""));
            if !py::in_of(host.strip_prefix("www.").unwrap_or(host), &text)? {
                out.push(format!(
                    "stopped: the blocked page for {address} does not name the site"
                ));
            }
        }
        if asked.iter().any(|a| a == host) {
            out.push(format!("stopped: {host} was asked although its page is blocked"));
        }
    }
    Ok(out)
}

/// `others_problems()`: a page that only mentions such a host opens, and so does the page of another host.
pub fn others_problems(seen: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (name, address, stopped) in PAGES {
        if stopped {
            continue;
        }
        let title = page_get(seen, name, "title")?;
        if !py::eq(&title, &json!("a page")) {
            out.push(format!("others: {address} was not opened ({})", py::repr(&title)));
        }
    }
    Ok(out)
}

fn hosts_server() -> Result<(Server, Arc<Mutex<Vec<String>>>)> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let shared = asked.clone();
    let server = Server::start_methods(Protocol::Http10, &["GET"], move |request, reply| {
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(common::host_of(request));
        let body: &[u8] = b"<!doctype html><title>a page</title><p>a page";
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html");
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?;
    Ok((server, asked))
}

/// `_visit_all()`: every page opened in a tab of its own; what each shows.
fn visit_all(port: u16) -> Result<Value> {
    let mut seen = Map::new();
    for (name, address, _) in PAGES {
        let mut ws = open_tab(port, "about:blank")?;
        let read = (|| -> Result<Value> {
            ws.call("Page.navigate", json!({"url": address}))?;
            py::sleep(SETTLE_S);
            let reply = ws.call("Runtime.evaluate", json!({"expression": READ, "returnByValue": true}))?;
            common::loads_or(&common::value_of(&reply)?, "{}")
        })();
        ws.close();
        seen.insert(name.to_string().into(), read?);
    }
    Ok(Value::Map(seen))
}

/// `_type_lines()`: the lines typed into My filters and saved.
fn type_lines(port: u16) -> Result<()> {
    let mut ws = open_tab(port, "chrome://adblock/#mine")?;
    let typed = (|| -> Result<()> {
        py::sleep(4.0);
        ws.call(
            "Runtime.evaluate",
            json!({"expression": format!(
                "const b = document.getElementById('my-filters'); b.value = {}; \
                 b.dispatchEvent(new Event('input')); document.getElementById('save-filters').click(); 1",
                common::quoted(LINES)
            )}),
        )?;
        py::sleep(5.0); // the engine is built again with them
        Ok(())
    })();
    ws.close();
    typed
}

/// The command line the check starts the browser with.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    let mut names: Vec<&str> = PAGES.iter().map(|(_, address, _)| host_of(address)).collect();
    names.sort();
    names.dedup();
    let rules: Vec<String> = names
        .iter()
        .map(|name| format!("MAP {name} 127.0.0.1:{port}"))
        .collect();
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!(
            "--host-resolver-rules={}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            rules.join(", ")
        ),
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        format!(
            "--disable-features={}",
            thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `{n: s.get('title') for n, s in seen.items()}`: each page's answer read with Python's get.
fn titles(seen: &Value) -> Result<String> {
    let mut brief = Map::new();
    for (name, shown) in seen.as_object().into_iter().flatten() {
        brief.insert(
            name.clone(),
            py::get_of(shown, "title")?.cloned().unwrap_or(Value::Null),
        );
    }
    Ok(py::repr(&Value::Map(brief)))
}

/// `run()`: the steps before, stopped and others on one profile; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("hosts-lines-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let (server, asked) = hosts_server()?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, server.port()), false)?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        // the line is written whole or not at all: a page's answer that is no dict ends the run there
        let mut step = |name: &str, found: Vec<String>, seen: &Value| -> Result<()> {
            let shown = titles(seen)?;
            let _ = writeln!(out, "{}  {name}: {shown}", common::verdict(&found));
            problems.extend(found);
            Ok(())
        };
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        py::sleep(4.0);
        let seen = visit_all(devtools)?;
        step("before", before_problems(&seen)?, &seen)?;
        type_lines(devtools)?;
        asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let seen = visit_all(devtools)?;
        let hosts = asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
        step("stopped", stopped_problems(&seen, &hosts)?, &seen)?;
        step("others", others_problems(&seen)?, &seen)?;
        Ok(())
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught_all(&e) => problems.push(format!("the run failed: {e}")),
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    Ok(problems)
}

/// `main()`: the run, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let problems = match run(&thoron_common::paths::resolve(&a.browser), &a.work, out) {
        Ok(problems) => problems,
        Err(e) => return common::ended(err, e.into()),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("HOSTS", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
