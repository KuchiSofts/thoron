// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-site-switch-check`: native ad blocking, per-site switch, checked offline (ROADMAP
//! P5.16): the choice made the way the Settings page does, then the local ad test page of
//! `thoron-browser-checks mv2-check` loaded, in the modes none, site, everywhere and restart, with the blocked count
//! and the Settings page's labels looked at too. The whole text is [`crate::texts::SITE_SWITCH_DOC`]. What about
//! seventy other checks share of it (the DevTools port, a new tab, a normal exit, the Settings call) is in thoron-qa.

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open, settings_call};
use thoron_qa::cdp::TEXT_JS;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::common::{self, get};
use crate::Options;
use thoron_browser_checks::mv2_check::{self as mv2, TestServer};

pub const MODES: [&str; 3] = ["none", "site", "everywhere"];
pub const PAGE_TIMEOUT_S: f64 = 90.0;
/// chrome://settings/content/ads while native blocking is on: Thoron's labels, not upstream's.
pub const LABELS_EXPECTED: [&str; 3] = [
    "Ads and trackers",
    "Block ads and trackers",
    "Ads and many trackers are blocked",
];
pub const LABELS_UPSTREAM: [&str; 2] = ["Intrusive ads", "intrusive or misleading ads"];
/// The browser's per-page count behind the address bar badge (blocked_count.cc, --vmodule=blocked_count=1).
static COUNT_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Thoron native ad blocking: blocked on this page: (\d+)").expect("a valid pattern"));

/// `blocked_count()`: the highest count of a page in the browser's log.
pub fn blocked_count(log: &str) -> i64 {
    COUNT_RE
        .captures_iter(log)
        .filter_map(|m| py::int(&m[1]))
        .max()
        .unwrap_or(0)
}

/// `a + b` of two numbers of the page's result (an int when both are).
/// `count_problems()`: the badge count must cover every blocked request (ended with an error, or answered with
/// a stand-in). `page.get("errors", 0) + page.get("stand_ins", 0)`, then `count < blocked`, as Python ran them.
pub fn count_problems(run: &Value, count: i64) -> Result<Vec<String>> {
    let run = py::or_else(run.clone(), json!({}));
    let page = py::or_else(common::pget(&run, "page")?.cloned().unwrap_or(Value::Null), json!({}));
    let errors = common::pget(&page, "errors")?.cloned().unwrap_or(json!(0));
    let stand_ins = common::pget(&page, "stand_ins")?.cloned().unwrap_or(json!(0));
    let blocked = py::plus(&errors, &stand_ins)?;
    if py::less(&json!(count), &blocked)? {
        return Ok(vec![format!(
            "the page counted {count} blocked requests, but {} ad requests were blocked",
            py::str(&blocked)
        )]);
    }
    Ok(Vec::new())
}

/// `label_problems()`: Thoron's labels missing, or upstream's still shown.
/// (`label not in text` and `label in text` as Python ran them on what the page gave.)
pub fn label_problems(text: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for label in LABELS_EXPECTED {
        if !py::in_of(label, text)? {
            out.push(format!("missing label: {}", common::repr(label)));
        }
    }
    for label in LABELS_UPSTREAM {
        if py::in_of(label, text)? {
            out.push(format!("upstream wording still shown: {}", common::repr(label)));
        }
    }
    Ok(out)
}

/// `problems()`: what is wrong with a mode's run; a ValueError for a mode that is not one.
pub fn problems(mode: &str, run: &Value) -> Result<Vec<String>> {
    // `page = run.get("page") if isinstance(run, dict) else None`, then `run.get("ok")`, `run.get("error", ...)`
    let page = if run.is_object() {
        common::pget(run, "page")?.cloned()
    } else {
        None
    };
    let ok = py::truthy_of(common::pget(run, "ok")?);
    let page = page.filter(Value::is_object);
    let Some(page) = page.filter(|_| ok) else {
        let error = common::pget(run, "error")?
            .map(py::str)
            .unwrap_or_else(|| "no page result".into());
        return Ok(vec![format!("the run failed: {error}")]);
    };
    let number = |key: &str| -> Result<Value> { Ok(common::pget(&page, key)?.cloned().unwrap_or(json!(0))) };
    let (attempts, loaded, errors) = (number("attempts")?, number("loaded")?, number("errors")?);
    match mode {
        "none" => Ok(if py::truthy(&loaded) {
            vec![format!(
                "{} of {} ad requests loaded with no choice made",
                py::str(&loaded),
                py::str(&attempts)
            )]
        } else {
            Vec::new()
        }),
        "site" | "everywhere" | "restart" => Ok(if py::truthy(&errors) || !py::eq(&loaded, &attempts) {
            vec![format!(
                "ads were blocked though allowed: {} of {} failed",
                py::str(&errors),
                py::str(&attempts)
            )]
        } else {
            Vec::new()
        }),
        other => Err(Error::Value(other.to_string())),
    }
}

/// The command line `_launch()` starts.
pub fn launch_command(browser: &Path, profile: &Path, port: u16, log: bool) -> Vec<String> {
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!(
            "--host-resolver-rules=MAP {} 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            mv2::AD_HOST
        ),
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        format!(
            "--disable-features={}",
            thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    if log {
        args.push("--enable-logging=stderr".into());
        args.push("--vmodule=blocked_count=1".into());
    }
    args.push("about:blank".into());
    args
}

/// `_launch()`: the browser headless with native blocking, the ad host sent to the local server; its log
/// written to `log` when there is one.
fn launch(browser: &Path, profile: &Path, port: u16, log: Option<&Path>) -> Result<Process> {
    // a port file left by the previous start of this profile would point at a closed port
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let args = launch_command(browser, profile, port, log.is_some());
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdout(Stdio::null());
    match log {
        Some(path) => {
            command.stderr(File::create(path)?);
        }
        None => {
            command.stderr(Stdio::null());
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: setsid is async-signal-safe and touches nothing of the parent; it runs in the child between
        // fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    Process::spawn(&mut command)
}

/// The ad test server's latest page result (Python's dict), read as JSON.
fn posted(server: &TestServer) -> Option<Value> {
    let dict = server.posted()?;
    let text = thoron_browser_checks::value::dumps(&dict).ok()?;
    py::loads(&text).ok()
}

/// An error of thoron-browser-checks ("<class>: <text>", as a traceback ends) as this crate's.
fn uncaught(e: thoron_browser_checks::Uncaught) -> Error {
    match e.0.strip_prefix("OSError: ") {
        Some(text) => Error::Os(text.to_string()),
        None => Error::Runtime(e.0),
    }
}

fn settings_tab(port: u16) -> Result<thoron_qa::cdp::WebSocket> {
    let target = open(port, "chrome://settings/content/ads")?;
    py::sleep(3.0);
    common::connect(&target)
}

/// `run_mode()`: one mode on `profile`: the choice made, the ad test page loaded; the run as a dict (its log's
/// path under "log").
pub fn run_mode(browser: &Path, profile: &Path, mode: &str) -> Result<Value> {
    let server = TestServer::start(Path::new("")).map_err(uncaught)?;
    let log: Option<PathBuf> = if mode == "none" {
        let name = profile
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Some(profile.parent().unwrap_or(Path::new("")).join(format!("{name}.log")))
    } else {
        None
    };
    let mut proc = launch(browser, profile, server.port, log.as_deref())?;
    let mut port = None;
    let ran = (|| -> Result<Value> {
        let devtools = devtools_port(profile)?;
        port = Some(devtools);
        let call = settings_call(mode)?;
        let mut labels = Value::Null;
        if mode == "none" {
            let mut ws = settings_tab(devtools)?;
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"expression": TEXT_JS, "returnByValue": true}),
            );
            ws.close();
            let reply = reply?;
            let result = py::index_of(&reply, "result")?;
            labels = common::pget(result, "value")?.cloned().unwrap_or(json!(""));
        }
        if let Some(call) = call {
            let mut ws = settings_tab(devtools)?;
            let called = ws.call("Runtime.evaluate", json!({"expression": call}));
            ws.close();
            called?;
            py::sleep(1.0);
        }
        open(devtools, &format!("http://127.0.0.1:{}/test.html", server.port))?;
        let deadline = py::monotonic() + PAGE_TIMEOUT_S;
        while py::monotonic() < deadline {
            let r = posted(&server);
            if let Some(r) = r.filter(py::truthy) {
                if py::eq_of(common::pget(&r, "attempts")?, &json!(mv2::ATTEMPTS))
                    && py::truthy_of(common::pget(&r, "frame")?)
                {
                    py::sleep(2.0);
                    break;
                }
            }
            py::sleep(0.5);
        }
        let page = posted(&server);
        // `bool(page and page.get("attempts") == ATTEMPTS)`
        let ok = match page.as_ref().filter(|p| py::truthy(p)) {
            Some(p) => py::eq_of(common::pget(p, "attempts")?, &json!(mv2::ATTEMPTS)),
            None => false,
        };
        let mut run = Map::new();
        run.insert("ok".into(), json!(ok));
        run.insert("page".into(), page.unwrap_or(Value::Null));
        run.insert("ad_requests".into(), json!(server.ad_requests()));
        run.insert("labels".into(), labels);
        run.insert(
            "log".into(),
            log.as_ref().map(|l| json!(common::py_path(l))).unwrap_or(Value::Null),
        );
        if !ok {
            run.insert(
                "error".into(),
                json!(format!("no final page result in {} s", py::num(PAGE_TIMEOUT_S))),
            );
        }
        Ok(Value::Map(run))
    })();
    let run = match ran {
        Err(e) if common::caught(&e) => Ok(json!({"ok": false, "error": e.to_string()})),
        other => other,
    };
    match port {
        Some(port) => close_browser(port, &mut proc)?,
        None => {
            proc.kill();
            proc.wait_timeout(20.0)?;
        }
    }
    drop(server);
    run
}

fn result(mode: &str, problems: Vec<String>, page: Value) -> Map {
    let mut r = Map::new();
    r.insert("mode".into(), json!(mode));
    r.insert("problems".into(), json!(problems));
    r.insert("page".into(), page);
    r
}

/// `run_all()`: every mode on a profile of its own (the restart run on the site run's), and the count and the
/// labels of the run without a choice.
pub fn run_all(browser: &Path, work: &Path) -> Result<Vec<Value>> {
    std::fs::create_dir_all(work)?;
    let mut results: Vec<Map> = Vec::new();
    for mode in MODES {
        let profile = common::mkdtemp(&format!("switch-{mode}-"), work)?;
        let ran = (|| -> Result<()> {
            let run = run_mode(browser, &profile, mode)?;
            let page = get(&run, "page").cloned().unwrap_or(Value::Null);
            results.push(result(mode, problems(mode, &run)?, page));
            if mode == "none" {
                let log = get(&run, "log")
                    .filter(|l| py::truthy(l))
                    .map(|l| PathBuf::from(py::str(l)));
                let text_log = match log.filter(|l| l.is_file()) {
                    Some(log) => files::read_text_lossy(&log)?,
                    None => String::new(),
                };
                let count = blocked_count(&text_log);
                let mut r = result("count", count_problems(&run, count)?, Value::Null);
                r.insert("count".into(), json!(count));
                results.push(r);
                // `text = run.get("labels") or ""`
                let found = match get(&run, "labels").filter(|l| py::truthy(l)) {
                    Some(text) => label_problems(text)?,
                    None => vec!["the Settings page text could not be read".to_string()],
                };
                results.push(result("labels", found, Value::Null));
            }
            if mode == "site" {
                let run = run_mode(browser, &profile, "restart")?;
                let page = get(&run, "page").cloned().unwrap_or(Value::Null);
                results.push(result("restart", problems("restart", &run)?, page));
            }
            Ok(())
        })();
        files::rmtree(&profile);
        ran?;
    }
    Ok(results
        .into_iter()
        .map(|mut r| {
            let passed = common::items(&r["problems"]).is_empty();
            r.insert("passed".into(), json!(passed));
            Value::Map(r)
        })
        .collect())
}

/// `main()`: the run, its JSON, and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let results = match run_all(&a.browser, &a.work) {
        Ok(results) => results,
        Err(e) => return common::ended(err, e.into()),
    };
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::List(results.clone()), 2));
    let ok = results.iter().all(|r| py::truthy_of(get(r, "passed")));
    let _ = writeln!(out, "SITE SWITCH CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}
