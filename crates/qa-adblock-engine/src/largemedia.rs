// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-largemedia-check`: native ad blocking, "Temporarily allow large media", checked
//! end to end and offline (ROADMAP P5.62): a video over the size stopped and a bar put after it, the page unable to use
//! the bar, a person's click letting the video through, another site still stopped. The whole text is
//! [`crate::texts::LARGEMEDIA_DOC`].

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Server};
use thoron_qa::py;

use crate::common::{self, eval_checked, get, open_tab};
use crate::Options;

pub const PAGE_HOST: &str = "media-page.test";
pub const OTHER_HOST: &str = "other-media.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 3.0;
pub const VIDEO_BYTES: usize = 200 * 1024;
pub const PAGE: &str = concat!(
    "<!doctype html><title>Thoron large media check</title>",
    "<video id=\"v\" src=\"/big.mp4\" muted></video><p>after</p>",
);
pub const READ_BAR: &str = r#"JSON.stringify((() => { const bar = document.querySelector('thoron-large-media');
  if (!bar) return {bar: false};
  const r = bar.getBoundingClientRect();
  return {bar: true, x: r.x + 20, y: r.y + r.height / 2, next: bar.previousElementSibling === document.getElementById('v')};
})())"#;

/// `log.count(True)`: a list's count (1 counts, as 1 == True), Python's error for anything else.
fn count_true(log: &Value) -> Result<usize> {
    match log {
        Value::List(items) => Ok(items.iter().filter(|v| py::eq(v, &json!(true))).count()),
        Value::Str(_) => Err(Error::Type("must be str, not bool".into())),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'count'",
            other.type_name()
        ))),
    }
}

/// `True in log`: Python's `in` on what the logger gave.
fn has_true(log: &Value) -> Result<bool> {
    match log {
        Value::List(items) => Ok(py::contains(items, &json!(true))),
        // a JSON object's keys are texts, and no text is True
        Value::Map(_) => Ok(false),
        Value::Str(_) => Err(Error::Type(
            "'in <string>' requires string as left operand, not bool".into(),
        )),
        other => Err(Error::Type(format!(
            "argument of type '{}' is not iterable",
            other.type_name()
        ))),
    }
}

/// `str(log)`.
fn list(log: &Value) -> String {
    py::str(log)
}

/// `blocked_problems()`: `log` holds, for each request of the video in the logger, whether it was blocked. A
/// request is put there as let through when it goes out, and as blocked too when its answer is over the size.
pub fn blocked_problems(bar: &Value, log: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::truthy_of(common::pget(bar, "bar")?) || !py::truthy_of(common::pget(bar, "next")?) {
        out.push(format!("blocked: no bar after the stopped video ({})", py::repr(bar)));
    }
    if !has_true(log)? {
        out.push(format!(
            "blocked: the logger has the video as {}, never blocked",
            list(log)
        ));
    }
    Ok(out)
}

/// `script_problems()`: the page cannot reach what the bar calls, and its own click changes nothing.
pub fn script_problems(reachable: &Value, before: &Value, log: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(reachable, &json!("undefined")) {
        out.push(format!(
            "script: the page sees thoronAllowMedia as {}",
            py::repr(reachable)
        ));
    }
    if py::len_of(log)? != py::len_of(before)? {
        out.push("script: the page's own click made the video load again".into());
    }
    Ok(out)
}

/// `click_problems()`: a person's click: the video asked for again and let through, the bar gone.
pub fn click_problems(before: &Value, log: &Value, bar: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::len_of(log)? <= py::len_of(before)? {
        out.push(format!(
            "click: the video was not asked for again ({} then {})",
            list(before),
            list(log)
        ));
    } else if count_true(log)? != count_true(before)? {
        out.push(format!(
            "click: the video was blocked again ({} then {})",
            list(before),
            list(log)
        ));
    }
    if py::truthy_of(common::pget(bar, "bar")?) {
        out.push("click: the bar is still there".into());
    }
    Ok(out)
}

/// `READ_LOG`: for each request of the video in the logger of the tab whose address holds `host`, whether it
/// was blocked.
pub fn read_log(host: &str) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');\n  \
         const tab = (await sendWithPromise('getLog')).find((t) => t.url.includes({})) || {{entries: []}};\n  \
         return JSON.stringify(tab.entries.filter((e) => e.url.endsWith('/big.mp4')).map((e) => e.blocked !== false));\n\
         }})()",
        common::quoted(host)
    )
}

/// How many times each host took the whole video.
type Full = Arc<Mutex<HashMap<String, usize>>>;

fn media_server() -> Result<(Server, Full)> {
    let full = Arc::new(Mutex::new(HashMap::new()));
    let shared = full.clone();
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let name = common::host_of(request);
        if request.path.starts_with("/big.mp4") {
            reply.send_response(200);
            reply.send_header("Content-Type", "video/mp4");
            reply.send_header("Content-Length", &VIDEO_BYTES.to_string());
            reply.send_header("Cache-Control", "no-store");
            if reply.end_headers().is_err() {
                return;
            }
            let chunk = [0u8; 4096];
            for _ in 0..VIDEO_BYTES / 4096 {
                if reply.write(&chunk).is_err() {
                    // except OSError: pass (the browser stopped it)
                    reply.caught();
                    return;
                }
            }
            // every byte was taken
            *shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entry(name)
                .or_insert(0) += 1;
            return;
        }
        let body = PAGE.as_bytes();
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html; charset=utf-8");
        reply.send_header("Content-Length", &body.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?;
    Ok((server, full))
}

/// `json.loads(_eval(settings, READ_LOG % json.dumps(host)) or "[]")`: the log as the page gave it.
fn media_log(settings: &mut WebSocket, host: &str) -> Result<Value> {
    common::loads_or(&eval_checked(settings, &read_log(host))?, "[]")
}

/// `run()`: every step on one profile; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let profile = common::mkdtemp("largemedia-", work)?;
    let (server, _full) = media_server()?;
    let mut proc = launch(browser, &profile, server.port(), &[PAGE_HOST, OTHER_HOST], true, &[])?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let mut report = |step: &str, found: Vec<String>, seen: String| {
            let _ = writeln!(out, "{}  {step}: {seen}", common::verdict(&found));
            problems.extend(found);
        };
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let mut settings = open_tab(devtools, SETTINGS_URL)?;
        py::sleep(SETTLE_S);
        for host in [PAGE_HOST, OTHER_HOST] {
            eval_checked(
                &mut settings,
                &format!(
                    "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js'); \
                     return await sendWithPromise('setHostSwitches', {}, ['media']); }})()",
                    common::quoted(host)
                ),
            )?;
        }
        // the settings page stays open: its logger keeps the requests let through too
        let target = open(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        let mut page = common::connect(&target)?;
        let steps = (|| -> Result<()> {
            py::sleep(SETTLE_S + 1.0);
            let bar = common::loads_or(&eval_checked(&mut page, READ_BAR)?, "{}")?;
            py::sleep(2.0); // the logger asks every two seconds
            report(
                "blocked",
                blocked_problems(&bar, &media_log(&mut settings, PAGE_HOST)?)?,
                py::repr(&bar),
            );

            // the page's own world: the helper is not there; the bar is in a closed shadow tree, so the page can
            // only click its outside
            let reachable = eval_checked(&mut page, "typeof thoronAllowMedia")?;
            let before = media_log(&mut settings, PAGE_HOST)?;
            eval_checked(&mut page, "document.querySelector('thoron-large-media').click(); 1")?;
            py::sleep(3.0);
            let log = media_log(&mut settings, PAGE_HOST)?;
            let shown = json!([reachable, log]);
            report("script", script_problems(&reachable, &before, &log)?, py::repr(&shown));
            let before = log;

            if py::truthy_of(get(&bar, "bar")) {
                page.call("Page.bringToFront", Value::Null)?;
                for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
                    let x = py::index_of(&bar, "x")?.clone();
                    let y = py::index_of(&bar, "y")?.clone();
                    page.call(
                        "Input.dispatchMouseEvent",
                        json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
                    )?;
                    py::sleep(0.1);
                }
                py::sleep(SETTLE_S);
            }
            py::sleep(2.0);
            let after = common::loads_or(&eval_checked(&mut page, READ_BAR)?, "{}")?;
            let log = media_log(&mut settings, PAGE_HOST)?;
            let shown = json!([before, log]);
            report("click", click_problems(&before, &log, &after)?, py::repr(&shown));

            let mut other = open_tab(devtools, &format!("http://{OTHER_HOST}/page.html"))?;
            py::sleep(SETTLE_S + 1.0);
            let seen = common::loads_or(&eval_checked(&mut other, READ_BAR)?, "{}")?;
            other.close();
            py::sleep(2.0);
            let log = media_log(&mut settings, OTHER_HOST)?;
            // `seen.get("bar") and True in log`
            let found = if py::truthy_of(common::pget(&seen, "bar")?) && has_true(&log)? {
                Vec::new()
            } else {
                vec![format!("other: {OTHER_HOST} shows {}, {}", py::repr(&seen), list(&log))]
            };
            let shown = json!([get(&seen, "bar").cloned().unwrap_or(Value::Null), log]);
            report("other", found, py::repr(&shown));
            Ok(())
        })();
        page.close();
        settings.close();
        steps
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
    let _ = writeln!(out, "{}", common::summary("LARGE MEDIA", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
