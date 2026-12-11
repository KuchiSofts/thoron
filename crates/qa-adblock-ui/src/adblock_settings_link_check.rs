// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-settings-link-check`: Thoron adblock in the side menu of chrome://settings, checked
//! end to end and offline (ROADMAP P5.30). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, verdict, Options};

pub const DOC: &str = r#"Thoron adblock in the side menu of chrome://settings, checked end to end and offline (ROADMAP P5.30).

The browser's own Settings lead to Thoron adblock's page as they lead to the extensions: an entry below
"Extensions" that opens chrome://adblock in a new tab. Steps:

    shown     with the built-in blocker on, the side menu has "Thoron adblock" with its icon, leading to
              chrome://adblock
    opens     a click on it opens chrome://adblock in a new tab
    hidden    with the built-in blocker off, the entry is not shown

    thoron-qa-adblock-ui adblock-settings-link-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const SETTINGS_URL: &str = "chrome://settings/";
pub const NAME: &str = "Thoron adblock";
/// The entry, found through every shadow root of the page: is it shown, its text, where it leads.
pub const FIND: &str = r#"(() => {
  const find = (root) => {
    const hit = root.querySelector('#thoronAdblockLink');
    if (hit) return hit;
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) { const deep = find(el.shadowRoot); if (deep) return deep; }
    }
    return null;
  };
  const link = find(document);
  if (!link) return JSON.stringify(null);
  const box = link.getBoundingClientRect();
  return JSON.stringify({shown: !link.hidden && link.getClientRects().length > 0,
                         text: link.textContent.trim(), href: link.getAttribute('href'),
                         target: link.getAttribute('target'),
                         icon: !!link.querySelector('cr-icon')?.shadowRoot?.querySelector('svg path, svg g'),
                         x: Math.round(box.left + box.width / 2), y: Math.round(box.top + box.height / 2)});
})()"#;

pub fn shown_problems(found: &Value) -> Result<Vec<String>> {
    if !py::truthy(found) {
        return Ok(vec!["shown: the side menu has no Thoron adblock entry".into()]);
    }
    // `found.get(...)`: AttributeError for what is not a dict
    py::get_of(found, "shown")?;
    let get = |key: &str| shared::get(found, key);
    let mut out = Vec::new();
    if !py::truthy_of(get("shown")) {
        out.push("shown: the entry is hidden while the blocker is on".into());
    }
    if !py::truthy_of(get("icon")) {
        out.push("shown: the entry's icon is not drawn".into());
    }
    if !py::eq_of(get("text"), &json!(NAME)) {
        out.push(format!(
            "shown: the entry reads {}, not {}",
            py::repr_of(get("text")),
            thoron_common::python::repr(NAME)
        ));
    }
    if !py::eq_of(get("href"), &json!("chrome://adblock")) || !py::eq_of(get("target"), &json!("_blank")) {
        out.push(format!(
            "shown: the entry leads to {} ({}), not chrome://adblock in a new tab",
            py::repr_of(get("href")),
            py::repr_of(get("target"))
        ));
    }
    Ok(out)
}

pub fn opens_problems(urls: &[Value]) -> Result<Vec<String>> {
    // `any(u.startswith("chrome://adblock") for u in urls)`: stops at the first that does
    for u in urls {
        if py::text_for(u, "startswith")?.starts_with("chrome://adblock") {
            return Ok(Vec::new());
        }
    }
    Ok(vec![format!(
        "opens: no chrome://adblock tab after the click ({})",
        py::repr(&Value::List(urls.to_vec()))
    )])
}

pub fn hidden_problems(found: &Value) -> Result<Vec<String>> {
    if py::truthy(found) && py::truthy_of(py::get_of(found, "shown")?) {
        return Ok(vec!["hidden: the entry is shown while the blocker is off".into()]);
    }
    Ok(Vec::new())
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, native: bool) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        // wide enough for Settings to show its side menu (a narrow window folds it away)
        "--window-size=1400,900".into(),
        if native {
            "--enable-features=ThoronNativeAdblock".into()
        } else {
            "--disable-features=ThoronNativeAdblock".into()
        },
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser with the built-in blocker on or off.
pub fn launch(browser: &Path, profile: &Path, native: bool) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, native), false)
}

/// `_eval()`: the page's JSON answer read (null when it gave nothing).
fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = shared::evaluate(ws, expression, false)?;
    shared::loads_or(&shared::value_of(&reply)?, "null")
}

/// `_tabs()`: the addresses of the pages the browser has open.
fn tabs(port: u16) -> Result<Vec<Value>> {
    // `[t.get("url", "") for t in ... if t.get("type") == "page"]`
    let mut out = Vec::new();
    for t in shared::targets(port)? {
        if py::eq_of(py::get_of(&t, "type")?, &json!("page")) {
            out.push(py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!("")));
        }
    }
    Ok(out)
}

type StepsFn<'a> = dyn FnMut(&mut WebSocket, u16) -> Result<Vec<String>> + 'a;

/// One start of the browser with Settings open; what `steps` found.
fn session(browser: &Path, work: &Path, native: bool, steps: &mut StepsFn) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("settings-link-", work)?;
    let mut proc = launch(browser, &profile, native)?;
    let mut port: Option<u16> = None;
    let found = (|| -> Result<Vec<String>> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let mut ws = shared::open_ws(devtools, SETTINGS_URL)?;
        py::sleep(3.0);
        let found = steps(&mut ws, devtools);
        ws.close();
        found
    })();
    let found = match found {
        Err(e) if caught(&e) => Ok(vec![format!("the run failed: {e}")]),
        other => other,
    };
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
    closed?;
    found
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut on = |ws: &mut WebSocket, port: u16| -> Result<Vec<String>> {
        let found = eval(ws, FIND)?;
        let problems = shown_problems(&found)?;
        let _ = writeln!(out, "{}  shown: {}", verdict(&problems), py::str(&found));
        if py::truthy(&found) {
            // a click of the mouse: a page's own click() opens no tab (no user gesture)
            let x = shared::item(&found, "x")?.clone();
            let y = shared::item(&found, "y")?.clone();
            for kind in ["mousePressed", "mouseReleased"] {
                ws.call(
                    "Input.dispatchMouseEvent",
                    json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
                )?;
            }
        }
        py::sleep(2.0);
        let urls = tabs(port)?;
        let more = opens_problems(&urls)?;
        let _ = writeln!(out, "{}  opens: {}", verdict(&more), py::repr(&Value::List(urls)));
        Ok(problems.into_iter().chain(more).collect())
    };
    let mut problems = session(browser, work, true, &mut on)?;
    let mut off = |ws: &mut WebSocket, _port: u16| -> Result<Vec<String>> {
        let found = eval(ws, FIND)?;
        let problems = hidden_problems(&found)?;
        let _ = writeln!(out, "{}  hidden: {}", verdict(&problems), py::str(&found));
        Ok(problems)
    };
    problems.extend(session(browser, work, false, &mut off)?);
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-settings-link-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "SETTINGS LINK", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
