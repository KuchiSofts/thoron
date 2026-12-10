// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-subscribe-check`: native ad blocking, "subscribe" links of filter list sites, checked
//! end to end and offline (ROADMAP P5.53). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval, verdict, Options};

pub const DOC: &str = r#"Native ad blocking, "subscribe" links of filter list sites, checked end to end and offline (ROADMAP P5.53).

As uBlock Origin handles them, a link abp:subscribe?location=<list>&title=<title> (or the same at
https://subscribe.adblockplus.org/) opens chrome://adblock, which asks whether to add the list; it is added
only when the person says so. A local server serves a test page with both kinds of link and the list itself
(host-resolver rules; every other name fails, so nothing leaves the PC; the updater is pointed at the server,
which lets a list at a local address be added). Steps:

    abp       a click on the abp: link opens the page asking about "Check list"; "Add the list" adds it
    org       a click on the subscribe.adblockplus.org link opens the page asking about "Org list"
    script    a page that goes to an abp: link on its own, without a click, opens nothing

    thoron-qa-adblock-ui adblock-subscribe-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "subscribe-check.test";
pub const SETTLE_S: f64 = 2.5;
pub const LIST_TEXT: &str = "! Title: Thoron subscribe check\n||extra-list.test^\n";

pub fn list_url(port: u16, name: &str) -> String {
    format!("http://127.0.0.1:{port}/lists/{name}.txt")
}

pub fn page_html(port: u16) -> String {
    // urlencode({"location": ..., "title": ...}, quote_via=quote)
    let q = |name: &str, title: &str| {
        format!(
            "location={}&title={}",
            py::quote(&list_url(port, name), ""),
            py::quote(title, "")
        )
    };
    format!(
        "<!doctype html><title>Thoron subscribe check</title><style>a{{display:block;padding:20px}}</style>\
         <a id=\"abp\" href=\"abp:subscribe?{}\">Subscribe</a>\
         <a id=\"org\" href=\"https://subscribe.adblockplus.org/?{}\">Subscribe here</a>",
        q("check", "Check list"),
        q("org", "Org list")
    )
}

pub fn ask_problems(step: &str, asked: &Value, title: &str, url: &str) -> Result<Vec<String>> {
    // Python's first `asked.get("shown")` raises its AttributeError for what is not a dict; past it every get is a dict's
    shared::pget(asked, "shown")?;
    let get = |key: &str| shared::get(asked, key);
    if !py::truthy_of(get("shown")) {
        return Ok(vec![format!("{step}: no page asks whether to add the list")]);
    }
    let mut out = Vec::new();
    if !py::eq_of(get("title"), &json!(format!("Add the filter list \"{title}\"?"))) {
        out.push(format!("{step}: the page asks {}", py::repr_of(get("title"))));
    }
    if !py::eq_of(get("url"), &json!(url)) {
        out.push(format!(
            "{step}: the page names {}, not {}",
            py::repr_of(get("url")),
            thoron_common::python::repr(url)
        ));
    }
    Ok(out)
}

/// The list and the test page with its links.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new() -> Result<Server> {
        let port_cell = Arc::new(OnceLock::<u16>::new());
        let port_seen = port_cell.clone();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let (body, kind) = if shared::path_only(request).starts_with("/lists/") {
                (LIST_TEXT.to_string(), "text/plain; charset=utf-8")
            } else {
                (
                    page_html(port_seen.get().copied().unwrap_or(0)),
                    "text/html; charset=utf-8",
                )
            };
            shared::send(reply, 200, kind, body.as_bytes(), false, &[]);
        })?;
        let port = inner.port();
        let _ = port_cell.set(port);
        Ok(Server { inner, port })
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        format!(
            "--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP subscribe.adblockplus.org \
             127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser with the updater pointed at the local server.
pub fn launch(browser: &Path, profile: &Path, port: u16) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, port), !cfg!(windows))
}

/// `_settings_tabs()`: the browser's chrome://adblock tabs.
fn settings_tabs(port: u16) -> Result<Vec<Value>> {
    // `t.get("url", "").startswith("chrome://adblock/")` of each, as Python reads it
    let mut out = Vec::new();
    for t in shared::targets(port)? {
        let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
        if py::text_for(&url, "startswith")?.starts_with("chrome://adblock/") {
            out.push(t);
        }
    }
    Ok(out)
}

fn ids(port: u16) -> Result<Vec<Value>> {
    settings_tabs(port)?
        .iter()
        // `{t["id"] for t in ...}`: each id must hash
        .map(|t| shared::item(t, "id").and_then(|id| py::hashable(id).cloned()))
        .collect()
}

pub const READ_ASK: &str = "JSON.stringify({shown: !document.getElementById('subscribe-box').hidden, \
                            title: document.getElementById('subscribe-title').textContent, \
                            url: document.getElementById('subscribe-url').textContent})";

/// `box["x"] + 10`: an int stays an int.
fn plus_ten(value: &Value) -> Result<Value> {
    match value {
        n @ Value::Int(_) if n.is_i64() => Ok(json!(n.as_i64().unwrap_or(0) + 10)),
        other => shared::number(Some(other)).map(|x| json!(x + 10.0)).ok_or_else(|| {
            Error::Type(format!(
                "unsupported operand type(s) for +: '{}' and 'int'",
                shared::type_name(other)
            ))
        }),
    }
}

fn click(page: &mut WebSocket, element_id: &str) -> Result<()> {
    let rect = shared::loads(&eval(
        page,
        &format!("JSON.stringify(document.getElementById('{element_id}').getBoundingClientRect())"),
    )?)?;
    let x = plus_ten(shared::item(&rect, "x")?)?;
    let (_, y) = shared::middle(&rect, Some(0.0))?;
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        page.call(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
        )?;
        py::sleep(0.1);
    }
    Ok(())
}

/// The page that asks, opened after the click (`before`: the chrome://adblock tabs before it).
fn asked(port: u16, before: &[Value]) -> Result<(Value, Option<WebSocket>)> {
    for _ in 0..20 {
        py::sleep(0.5);
        // `[t for t in _settings_tabs(port) if t["id"] not in before]`
        let mut new: Vec<Value> = Vec::new();
        for t in settings_tabs(port)? {
            if !py::contains(before, py::hashable(shared::item(&t, "id")?)?) {
                new.push(t);
            }
        }
        if let Some(first) = new.first() {
            let mut ws = shared::connect(first)?;
            py::sleep(1.5);
            let seen = shared::loads_or(&eval(&mut ws, READ_ASK)?, "{}")?;
            return Ok((seen, Some(ws)));
        }
    }
    Ok((json!({}), None))
}

fn steps_on(
    page: &mut WebSocket,
    port: u16,
    server_port: u16,
    out: &mut dyn Write,
    problems: &mut Vec<String>,
) -> Result<()> {
    py::sleep(SETTLE_S);
    for (step, element, name, title) in [("abp", "abp", "check", "Check list"), ("org", "org", "org", "Org list")] {
        let before = ids(port)?;
        click(page, element)?;
        let (seen, ws) = asked(port, &before)?;
        let mut found = ask_problems(step, &seen, title, &list_url(server_port, name))?;
        if let Some(mut ws) = ws {
            let added = (|| -> Result<()> {
                if step == "abp" && found.is_empty() {
                    eval(&mut ws, "document.getElementById('subscribe-add').click(); 1")?;
                    py::sleep(4.0);
                    let lists = shared::loads_or(
                        &eval(
                            &mut ws,
                            "(async () => JSON.stringify((await (await import('chrome://resources/js/cr.js'))\
                             .sendWithPromise('getState')).lists.map((l) => l.url)))()",
                        )?,
                        "[]",
                    )?;
                    if !shared::is_in(&list_url(server_port, name), &lists)? {
                        found.push(format!("abp: the list was not added ({})", py::str(&lists)));
                    }
                }
                Ok(())
            })();
            ws.close();
            added?;
        }
        let _ = writeln!(out, "{}  {step}: {}", verdict(&found), py::repr(&seen));
        problems.extend(found);
    }

    // without a click: nothing opens
    let before = ids(port)?;
    eval(page, "location.href = document.getElementById('abp').href; 1")?;
    py::sleep(3.0);
    let mut opened = 0;
    for t in settings_tabs(port)? {
        if !py::contains(&before, py::hashable(shared::item(&t, "id")?)?) {
            opened += 1;
        }
    }
    let found = if opened > 0 {
        vec![format!("script: a page opened {opened} tab(s) without a click")]
    } else {
        Vec::new()
    };
    let _ = writeln!(out, "{}  script: {opened} tab(s) opened", verdict(&found));
    problems.extend(found);
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("subscribe-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new()?;
    let mut proc = launch(browser, &profile, server.port)?;
    let mut port: Option<u16> = None;
    let mut page: Option<WebSocket> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let page = page.insert(shared::open_ws(devtools, &format!("http://{PAGE_HOST}/page.html"))?);
        steps_on(page, devtools, server.port, out, &mut problems)
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    shared::close(page);
    let closed = match port {
        Some(port) => close_browser(port, &mut proc),
        None => {
            bench::stop(&mut proc, &profile);
            Ok(())
        }
    };
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    server.shutdown();
    closed?;
    outcome?;
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-subscribe-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "SUBSCRIBE", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
