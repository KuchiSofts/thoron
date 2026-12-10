// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-context-check`: native ad blocking, "Block element..." in the page's context menu,
//! checked end to end and offline (ROADMAP P5.41), with "Subscribe to filter list...", "Block element in frame..."
//! (P5.53), "Temporarily allow large media elements" (P5.64) and the setting that takes the items away (P5.46). Windows
//! only: a context menu is a window of its own, which a headless browser never shows; the browser runs with a
//! window, off the screen, and the items are chosen with UI Automation. The whole text and the command line:
//! [`crate::texts::CONTEXT_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::error::{Error, Result};
use thoron_qa::http;
use thoron_qa::py;

use crate::common;
use crate::texts::{CONTEXT_FRAME as FRAME, CONTEXT_PAGE as PAGE};

pub const PAGE_HOST: &str = "context-check.test";
pub const FRAME_HOST: &str = "context-frame.test";
pub const SUBSCRIBE: &str = "Subscribe to filter list";
pub const IN_FRAME: &str = "Block element in frame";
pub const LARGE_MEDIA: &str = "Temporarily allow large media";
pub const VIDEO_BYTES: usize = 200 * 1024;
pub const LIST_URL: &str = "https://lists.example/check.txt";
/// The string ends in "...", which Chromium's menus show as one character.
pub const ITEM: &str = "Block element";
pub const SETTLE_S: f64 = 2.5;
pub use crate::texts::CONTEXT_MEDIA_LOG as MEDIA_LOG;

/// On a subscribe link: the item is in the menu and opens the page that asks about the list.
pub fn subscribe_problems(names: &[String], asked: &Value) -> Result<Vec<String>> {
    if !names.iter().any(|name| name.starts_with(SUBSCRIBE)) {
        return Ok(vec![format!(
            "subscribe: {} is not in the menu of the link ({})",
            thoron_common::python::repr(SUBSCRIBE),
            common::repr_list(names)
        )]);
    }
    // `not asked.get("shown") or asked.get("url") != LIST_URL`: Python's get, with its AttributeError
    if !py::truthy_of(common::pget(asked, "shown")?) || !py::eq_of(common::pget(asked, "url")?, &json!(LIST_URL)) {
        return Ok(vec![format!(
            "subscribe: the page does not ask about the list ({})",
            py::str(asked)
        )]);
    }
    Ok(Vec::new())
}

fn lines(text: &str) -> Vec<&str> {
    py::splitlines(text)
        .into_iter()
        .filter(|l| !py::strip(l).is_empty())
        .collect()
}

/// In a frame: the picker there made a rule for the frame's site.
pub fn frame_problems(my_filters: &str) -> Vec<String> {
    let head = format!("{FRAME_HOST}##");
    if !lines(my_filters)
        .iter()
        .any(|l| l.starts_with(&head) && l.contains("in-frame"))
    {
        return vec![format!(
            "frame: no rule for the frame's element in My filters ({})",
            thoron_common::python::repr(py::strip(my_filters))
        )];
    }
    Vec::new()
}

/// `bars`, `log`: the bars of stopped media on the page, and for each request of the video in the logger whether
/// it was blocked, before and after the item was chosen.
pub fn large_media_problems(names: &[String], bars: (&Value, &Value), log: (&Value, &Value)) -> Result<Vec<String>> {
    if !names.iter().any(|name| name.starts_with(LARGE_MEDIA)) {
        return Ok(vec![format!(
            "large media: {} is not in the menu ({})",
            thoron_common::python::repr(LARGE_MEDIA),
            common::repr_list(names)
        )]);
    }
    let mut out = Vec::new();
    if !(py::eq(bars.0, &json!(1)) && py::eq(bars.1, &json!(0))) {
        out.push(format!(
            "large media: the bars of stopped media were {} then {}, not 1 then 0",
            py::str(bars.0),
            py::str(bars.1)
        ));
    }
    // `len(after) <= len(before) or after.count(True) != before.count(True)`: what the logger gave, as Python
    // measured and counted it
    let (before, after) = log;
    if py::len_of(after)? <= py::len_of(before)? || count_true(after)? != count_true(before)? {
        out.push(format!(
            "large media: the video was not let through ({} then {})",
            py::str(before),
            py::str(after)
        ));
    }
    Ok(out)
}

/// `value.count(True)`: a list counts what equals True (1 too); a text cannot count a bool.
fn count_true(value: &Value) -> Result<usize> {
    match value {
        Value::List(items) => Ok(items.iter().filter(|v| py::eq(v, &json!(true))).count()),
        Value::Str(_) => Err(Error::Type("must be str, not bool".into())),
        _ => py::count_of(value, ""),
    }
}

/// With "Make use of the context menu" off: the menu opens, without the item.
pub fn off_problems(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return vec!["off: the context menu did not open".into()];
    }
    if names.iter().any(|name| name.starts_with(ITEM)) {
        return vec![format!(
            "off: {} is still in the menu with its setting off",
            thoron_common::python::repr(ITEM)
        )];
    }
    Vec::new()
}

/// A rule for the clicked element in My filters, and the element hidden after a reload.
pub fn rule_problems(my_filters: &str, hidden: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let head = format!("{PAGE_HOST}##");
    if !lines(my_filters)
        .iter()
        .any(|l| l.starts_with(&head) && l.contains("promo"))
    {
        out.push(format!(
            "no rule for the clicked element in My filters ({})",
            thoron_common::python::repr(py::strip(my_filters))
        ));
    }
    if !py::eq(hidden, &json!("hidden")) {
        out.push(format!("the clicked element is {} after a reload", py::str(hidden)));
    }
    out
}

/// The local server (HTTP/1.1): the warm-up page, the test page, the frame's page and a large video.
pub fn start_server() -> Result<http::Server> {
    Ok(common::start_server(
        http::Protocol::Http11,
        &["GET"],
        |request, reply| {
            let name = request
                .header("Host")
                .unwrap_or("")
                .split(':')
                .next()
                .unwrap_or("")
                .to_string();
            if request.path.starts_with("/big.mp4") {
                reply.send_response(200);
                reply.send_header("Content-Type", "video/mp4");
                reply.send_header("Content-Length", &VIDEO_BYTES.to_string());
                if reply.end_headers().is_ok() {
                    // except OSError: pass (the browser stopped it)
                    if reply.write(&vec![0u8; VIDEO_BYTES]).is_err() {
                        reply.caught();
                    }
                }
                return;
            }
            let body = if request.path == "/warm.html" {
                thoron_qa::texts::WARM_HTML
            } else if name == FRAME_HOST {
                FRAME
            } else {
                PAGE
            };
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html; charset=utf-8");
            reply.send_header("Content-Length", &body.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(body.as_bytes());
            }
        },
    )?)
}

/// The command line of the browser with a window, off the screen.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!(
            "--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP {FRAME_HOST} 127.0.0.1:{port}, MAP * \
             ~NOTFOUND, EXCLUDE 127.0.0.1"
        ),
        // off the screen: the check needs a real window, not the person's attention
        "--window-position=-4000,-4000".into(),
        "--window-size=900,900".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

#[cfg(windows)]
mod windows {
    use super::*;
    use thoron_qa::adblock_site_switch_check::{devtools_port, open};
    use thoron_qa::cdp::WebSocket;

    use thoron_qa::win;

    use crate::adblock_trust_check::finish_run;
    use crate::common::Steps;

    /// `_eval()`: the value of `expression` (no promise awaited).
    fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
        )?;
        common::result_value(&reply)
    }

    fn loads(value: &Value) -> Result<Value> {
        match value {
            Value::Str(text) => py::loads_text(text),
            other => Err(Error::Type(format!(
                "the JSON object must be str, bytes or bytearray, not {}",
                common::type_name(other)
            ))),
        }
    }

    fn mouse(page: &mut WebSocket, x: &Value, y: &Value, button: &str) -> Result<()> {
        for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
            page.call(
                "Input.dispatchMouseEvent",
                json!({"type": kind, "x": x, "y": y, "button": button, "clickCount": 1}),
            )?;
            py::sleep(0.2);
        }
        Ok(())
    }

    /// `value[key] + add`: Python's indexing and its `+` (an int stays one, a float stays one).
    fn plus(value: &Value, key: &str, add: i64) -> Result<Value> {
        py::plus(common::item(value, key)?, &json!(add))
    }

    /// `box[at] + box[size] / 2`, as Python computed it.
    fn middle(rect: &Value, at: &str, size: &str) -> Result<Value> {
        let origin = common::item(rect, at)?;
        let half = py::halve(common::item(rect, size)?)?;
        py::plus(origin, &half)
    }

    fn right_click(page: &mut WebSocket, element_id: &str) -> Result<()> {
        let expression = format!(
            "JSON.stringify(document.getElementById({}).getBoundingClientRect())",
            py::dumps(&json!(element_id))
        );
        let rect = loads(&eval(page, &expression)?)?;
        let x = middle(&rect, "x", "width")?;
        let y = middle(&rect, "y", "height")?;
        mouse(page, &x, &y, "right")
    }

    fn enter(page: &mut WebSocket) -> Result<()> {
        for kind in ["keyDown", "keyUp"] {
            let text = if kind == "keyDown" { "\r" } else { "" };
            page.call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": text}),
            )?;
        }
        Ok(())
    }

    /// The names of the menu items of the test browser once a menu is open (waits a few seconds for one).
    fn names(pid: u32) -> Result<Vec<String>> {
        win::menu_items(pid)
    }

    fn my_filters(profile: &Path) -> Result<String> {
        match common::read_text(&profile.join("Thoron Adblock").join("my-filters.txt")) {
            Ok(text) => Ok(text),
            Err(e) if e.is_os() => Ok(String::new()),
            Err(e) => Err(e),
        }
    }

    fn repr_strip(text: &str) -> String {
        thoron_common::python::repr(py::strip(text))
    }

    fn steps(port: u16, server_port: u16, pid: u32, profile: &Path, report: &mut Steps) -> Result<()> {
        open(port, &format!("http://127.0.0.1:{server_port}/warm.html"))?;
        py::sleep(3.0);
        let page_target = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
        let page_id = common::target_id(&page_target);
        let mut page = WebSocket::new(&common::ws_url(&page_target)?)?;
        // INVOKE: the menu item whose name starts with the prefix chosen: "chosen", or "no item"
        let choose = |prefix: &str| win::choose_menu_item(pid, prefix);
        let result = (|| -> Result<()> {
            py::sleep(SETTLE_S);
            right_click(&mut page, "promo-box")?;
            let chosen = choose(ITEM)?;
            if chosen != "chosen" {
                report.problems.push(format!(
                    "the menu item {} was not found ({})",
                    thoron_common::python::repr(ITEM),
                    thoron_common::python::repr(&chosen)
                ));
            } else {
                py::sleep(1.5);
                enter(&mut page)?;
                py::sleep(2.0);
                page.call("Page.reload", Value::Null)?;
                py::sleep(SETTLE_S);
                let hidden = eval(
                    &mut page,
                    "(() => { const e = document.getElementById('promo-box'); return !e ? 'gone' : \
                     getComputedStyle(e).display === 'none' ? 'hidden' : 'shown'; })()",
                )?;
                let mine = my_filters(profile)?;
                report.problems.extend(rule_problems(&mine, &hidden));
                let line = format!(
                    "{}  context menu: My filters {}, element {}",
                    common::verdict(&report.problems),
                    repr_strip(&mine),
                    py::str(&hidden)
                );
                report.say(&line);
            }

            // a subscribe link: "Subscribe to filter list..." opens the page that asks about the list
            right_click(&mut page, "sub")?;
            let menu = names(pid)?;
            // `{t["id"] for t in _targets(port)}`
            let mut before = Vec::new();
            for t in common::targets(port)? {
                before.push(py::hashable(common::item(&t, "id")?)?.clone());
            }
            choose(SUBSCRIBE)?;
            py::sleep(3.0);
            let mut asked = json!({});
            for target in common::targets(port)? {
                // `target["id"] not in before and target.get("url", "").startswith("chrome://adblock/")`
                let id = py::hashable(common::item(&target, "id")?)?.clone();
                let fresh = !py::contains(&before, &id)
                    && py::text_for(
                        &common::pget(&target, "url")?.cloned().unwrap_or(json!("")),
                        "startswith",
                    )?
                    .starts_with("chrome://adblock/");
                if fresh {
                    let mut ws = WebSocket::new(&common::ws_url(&target)?)?;
                    let read = eval(
                        &mut ws,
                        "JSON.stringify({shown: !document.getElementById('subscribe-box').hidden, url: \
                         document.getElementById('subscribe-url').textContent})",
                    )
                    .and_then(|v| common::loads_or(&v, "{}"));
                    ws.close();
                    asked = read?;
                }
            }
            let found = subscribe_problems(&menu, &asked)?;
            report.report("subscribe", found, &py::str(&asked));
            let page_id = page_id.clone()?;
            common::activate(port, &page_id)?;
            py::sleep(1.0);

            // in a frame: "Block element in frame..." starts the picker there; a click picks, Enter creates
            let frame = loads(&eval(
                &mut page,
                "JSON.stringify(document.getElementById('frame').getBoundingClientRect())",
            )?)?;
            let (fx, fy) = (plus(&frame, "x", 150)?, plus(&frame, "y", 40)?);
            mouse(&mut page, &fx, &fy, "right")?;
            let chosen = choose(IN_FRAME)?;
            py::sleep(1.5);
            mouse(&mut page, &fx, &fy, "left")?;
            py::sleep(1.0);
            enter(&mut page)?;
            py::sleep(2.0);
            let mine = my_filters(profile)?;
            let found = if chosen == "chosen" {
                frame_problems(&mine)
            } else {
                vec![format!(
                    "frame: {} was not in the menu ({})",
                    thoron_common::python::repr(IN_FRAME),
                    thoron_common::python::repr(&chosen)
                )]
            };
            report.report("frame", found, &format!("My filters {}", repr_strip(&mine)));

            // the site's large media stopped: "Temporarily allow large media elements" (the settings page stays
            // open, so its logger keeps the requests let through too)
            let mut settings = common::connect(port, "chrome://adblock/")?;
            let off = (|| -> Result<Value> {
                let media_log = |settings: &mut WebSocket| -> Result<Value> {
                    let reply = settings.call(
                        "Runtime.evaluate",
                        json!({"expression": MEDIA_LOG, "returnByValue": true, "awaitPromise": true}),
                    )?;
                    common::loads_or(&common::result_value(&reply)?, "[]")
                };
                py::sleep(1.5);
                settings.call(
                    "Runtime.evaluate",
                    json!({"awaitPromise": true, "expression": format!(
                        "(async () => (await import('chrome://resources/js/cr.js')).sendWithPromise('setHostSwitches', \
                         {}, ['media']))()",
                        py::dumps(&json!(PAGE_HOST))
                    )}),
                )?;
                common::activate(port, &page_id)?;
                page.call("Page.reload", Value::Null)?;
                py::sleep(SETTLE_S + 2.0);
                let bars = "document.querySelectorAll('thoron-large-media').length";
                let bars_before = eval(&mut page, bars)?;
                let log_before = media_log(&mut settings)?;
                right_click(&mut page, "keep")?;
                let menu = names(pid)?;
                choose(LARGE_MEDIA)?;
                py::sleep(SETTLE_S + 1.0);
                let bars_after = eval(&mut page, bars)?;
                let log_after = media_log(&mut settings)?;
                let found = large_media_problems(&menu, (&bars_before, &bars_after), (&log_before, &log_after))?;
                let line = format!(
                    "bars {} then {}, video {} then {}",
                    py::str(&bars_before),
                    py::str(&bars_after),
                    py::str(&log_before),
                    py::str(&log_after)
                );
                report.report("large media", found, &line);
                // "Make use of the context menu" off on chrome://adblock: the item is gone
                eval(
                    &mut settings,
                    "document.querySelector('[data-setting=\"context-menu\"]').click(); 1",
                )?;
                py::sleep(1.0);
                eval(
                    &mut settings,
                    "document.querySelector('[data-setting=\"context-menu\"]').checked",
                )
            })();
            settings.close();
            let off = off?;
            common::activate(port, &page_id)?;
            py::sleep(1.0);
            right_click(&mut page, "keep")?;
            let menu = names(pid)?;
            let mut found = off_problems(&menu);
            if !matches!(off, Value::Bool(false)) {
                found.push("off: the setting did not turn off".into());
            }
            let line = if found.is_empty() {
                format!(
                    "PASS  off: {} menu items, none {}",
                    menu.len(),
                    thoron_common::python::repr(ITEM)
                )
            } else {
                format!("FAIL  off: {}", common::repr_list(&menu))
            };
            report.say(&line);
            report.problems.extend(found);
            Ok(())
        })();
        page.close();
        result
    }

    /// `run()`: every step; the problems found. An error only for what Python would not have caught.
    pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
        let profile = common::mkdtemp("context-", work)?;
        let mut report = Steps::new(out);
        let server = start_server()?;
        let mut proc = thoron_qa::bench::spawn(&launch_command(browser, &profile, server.port()), false)?;
        let pid = proc.pid();
        let mut port = None;
        let result = (|| -> Result<()> {
            let p = devtools_port(&profile)?;
            port = Some(p);
            steps(p, server.port(), pid, &profile, &mut report)
        })();
        let caught = |e: &Error| common::caught_key(e) || matches!(e, Error::Expired(_));
        if let Err(e) = &result {
            if caught(e) {
                report.problems.push(format!("the run failed: {e}"));
            }
        }
        finish_run(port, &mut proc, &profile)?;
        drop(server);
        match result {
            Err(e) if !caught(&e) => Err(e),
            _ => Ok(report.problems),
        }
    }
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    #[cfg(windows)]
    {
        if let Err(e) = common::make_work(work) {
            return common::crashed(&e, err);
        }
        match windows::run(&thoron_common::paths::resolve(browser), work, out) {
            Ok(problems) => common::finish(out, &problems, "CONTEXT CHECK"),
            Err(e) => common::crashed(&e, err),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (browser, work, err);
        let _ = writeln!(out, "CONTEXT CHECK: not on Windows, nothing to check");
        0
    }
}
