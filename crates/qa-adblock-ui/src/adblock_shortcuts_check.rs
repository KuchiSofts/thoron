// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-shortcuts-check`: native ad blocking, uBlock Origin's keyboard shortcuts, checked end
//! to end and offline (ROADMAP P5.50). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval, verdict, Options};

pub const DOC: &str = r#"Native ad blocking, uBlock Origin's keyboard shortcuts, checked end to end and offline (ROADMAP P5.50).

The shortcuts are set on chrome://adblock by pressing the keys in a box, as a person would; then the keys are
pressed on a page. A local server serves a test page under a name of its own (host-resolver rules; every other
name fails, so nothing leaves the PC) with a script that writes the title and an element to zap. Steps:

    set         Ctrl+Alt+Z for the zapper, Ctrl+Alt+J for JavaScript: the boxes show them
    zapper      Ctrl+Alt+Z on the page, then a click on the element: it is gone
    javascript  Ctrl+Alt+J: the page reloads without its script; again: with it
    unset       a key press that is no shortcut (Ctrl+Alt+Q) reaches the page; after Clear, Ctrl+Alt+Z too

    thoron-qa-adblock-ui adblock-shortcuts-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "shortcuts-check.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 2.5;
pub const PAGE: &str = "<!doctype html><title>no script</title>\
                        <p id=\"zap-me\" style=\"width:300px;height:80px;background:#c33\">zap me</p><p id=\"keep\">stays</p>\
                        <script>document.title = 'script ran'; window.keys = [];\
                        addEventListener('keydown', (e) => window.keys.push(e.code));</script>";
/// CDP modifiers: Alt 1, Ctrl 2.
pub const CTRL_ALT: i64 = 3;
/// KEYS: a letter's code and its virtual key.
pub const KEYS: [(&str, &str, i64); 3] = [("Z", "KeyZ", 90), ("J", "KeyJ", 74), ("Q", "KeyQ", 81)];

fn key(letter: &str) -> Result<(&'static str, i64)> {
    KEYS.iter()
        .find(|(l, _, _)| *l == letter)
        .map(|(_, code, vk)| (*code, *vk))
        .ok_or_else(|| Error::key(letter))
}

pub fn set_problems(shown: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (name, keys) in [("zapper", "Ctrl+Alt+Z"), ("javascript", "Ctrl+Alt+J")] {
        // `shown.get(name)`: AttributeError for what is not a dict
        let got = py::get_of(shown, name)?;
        if !py::eq_of(got, &json!(keys)) {
            out.push(format!(
                "set: the box for {name} shows {}, not {}",
                py::repr_of(got),
                thoron_common::python::repr(keys)
            ));
        }
    }
    Ok(out)
}

pub fn page_problems(
    step: &str,
    seen: &Value,
    script: bool,
    zapped: Option<bool>,
    page_keys: Option<&[&str]>,
) -> Result<Vec<String>> {
    // `seen.get(...)`: AttributeError for what is not a dict
    py::get_of(seen, "title")?;
    let get = |key: &str| shared::get(seen, key);
    let mut out = Vec::new();
    if py::eq_of(get("title"), &json!("script ran")) != script {
        out.push(format!(
            "{step}: the page's script {} ({})",
            if script { "did not run" } else { "ran" },
            py::repr_of(get("title"))
        ));
    }
    if let Some(zapped) = zapped {
        if !py::eq_of(get("zapped"), &json!(zapped)) {
            out.push(format!(
                "{step}: the element is {}",
                if py::truthy_of(get("zapped")) {
                    "gone"
                } else {
                    "still there"
                }
            ));
        }
    }
    if let Some(page_keys) = page_keys {
        let want = json!(page_keys);
        if !py::eq_of(get("keys"), &want) {
            out.push(format!(
                "{step}: the page got the keys {}, not {}",
                py::str_of(get("keys")),
                py::repr(&want)
            ));
        }
    }
    Ok(out)
}

fn press(page: &mut WebSocket, letter: &str) -> Result<()> {
    let (code, vk) = key(letter)?;
    for kind in ["rawKeyDown", "keyUp"] {
        page.call(
            "Input.dispatchKeyEvent",
            json!({"type": kind, "modifiers": CTRL_ALT, "code": code, "key": letter.to_lowercase(),
                   "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk}),
        )?;
        py::sleep(0.1);
    }
    Ok(())
}

fn set(settings: &mut WebSocket, command: &str, letter: &str) -> Result<()> {
    let (code, _) = key(letter)?;
    eval(
        settings,
        &format!(
            "(() => {{ const box = document.querySelector('#shortcuts input[data-command={}]'); \
             box.focus(); box.dispatchEvent(new KeyboardEvent('keydown', {{key: {}, code: {}, ctrlKey: true, altKey: true, \
             bubbles: true, cancelable: true}})); return 1; }})()",
            py::dumps(&json!(command)),
            py::dumps(&json!(letter.to_lowercase())),
            py::dumps(&json!(code))
        ),
    )?;
    py::sleep(1.5);
    Ok(())
}

/// The test page, for every request.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new() -> Result<Server> {
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], |_, reply| {
            shared::send(reply, 200, "text/html; charset=utf-8", PAGE.as_bytes(), true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port })
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

pub const READ_PAGE: &str = "JSON.stringify({title: document.title, zapped: !document.getElementById('zap-me'), \
                             keys: window.keys || []})";

fn read_page(page: &mut WebSocket) -> Result<Value> {
    shared::loads_or(&eval(page, READ_PAGE)?, "{}")
}

fn steps_on(
    settings: &mut Option<WebSocket>,
    page_ws: &mut Option<WebSocket>,
    port: u16,
    out: &mut dyn Write,
    problems: &mut Vec<String>,
) -> Result<()> {
    let settings = settings.insert(shared::open_ws(port, SETTINGS_URL)?);
    py::sleep(2.0);
    set(settings, "zapper", "Z")?;
    set(settings, "javascript", "J")?;
    let shown = shared::loads_or(
        &eval(
            settings,
            "JSON.stringify(Object.fromEntries(Array.from(document.querySelectorAll('#shortcuts input'))\
             .map((i) => [i.dataset.command, i.value])))",
        )?,
        "{}",
    )?;
    let found = set_problems(&shown)?;
    let _ = writeln!(out, "{}  set: {}", verdict(&found), py::str(&shown));
    problems.extend(found);

    let target = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
    let page = page_ws.insert(shared::connect(&target)?);
    shared::activate(port, &target)?;
    py::sleep(SETTLE_S);

    // zapper: the shortcut, then a click on the element
    press(page, "Z")?;
    py::sleep(1.0);
    let rect = shared::loads(&eval(
        page,
        "JSON.stringify(document.getElementById('zap-me').getBoundingClientRect())",
    )?)?;
    let (x, y) = shared::middle(&rect, None)?;
    shared::click_at(page, x, y, 0.2)?;
    py::sleep(0.5);
    let seen = read_page(page)?;
    let found = page_problems("zapper", &seen, true, Some(true), None)?;
    let _ = writeln!(out, "{}  zapper: {}", verdict(&found), py::str(&seen));
    problems.extend(found);
    page.call(
        "Input.dispatchKeyEvent",
        json!({"type": "keyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27}),
    )?;

    // javascript: off, then on again (each reloads the page)
    for (step, script) in [("javascript-off", false), ("javascript-on", true)] {
        press(page, "J")?;
        py::sleep(SETTLE_S);
        let seen = read_page(page)?;
        let found = page_problems(step, &seen, script, None, None)?;
        let _ = writeln!(
            out,
            "{}  {step}: {}",
            verdict(&found),
            py::repr(shared::item(&seen, "title")?)
        );
        problems.extend(found);
    }

    // keys that are no shortcut reach the page; after Clear, the zapper's too
    eval(
        settings,
        "document.querySelector('#shortcuts input[data-command=\"zapper\"]').nextElementSibling.click(); 1",
    )?;
    py::sleep(1.5);
    press(page, "Q")?;
    press(page, "Z")?;
    py::sleep(0.5);
    let seen = read_page(page)?;
    let found = page_problems("unset", &seen, true, None, Some(&["KeyQ", "KeyZ"]))?;
    let _ = writeln!(
        out,
        "{}  unset: the page got {}",
        verdict(&found),
        py::str_of(py::get_of(&seen, "keys")?)
    );
    problems.extend(found);
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("shortcuts-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new()?;
    let mut proc = launch(browser, &profile, server.port, &[PAGE_HOST], true, &[])?;
    let mut port: Option<u16> = None;
    let (mut settings, mut page): (Option<WebSocket>, Option<WebSocket>) = (None, None);
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        steps_on(&mut settings, &mut page, devtools, out, &mut problems)
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    shared::close(settings);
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

/// What `thoron-qa-adblock-ui adblock-shortcuts-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "SHORTCUTS", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
