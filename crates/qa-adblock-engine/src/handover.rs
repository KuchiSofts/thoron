// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-handover-check`: native ad blocking on by default, and the hand-over from uBlock
//! Origin, checked end to end and offline (ROADMAP P5.17, P5.24): the browser started as a person starts it, in the
//! steps default, off, kept and both. The whole text is [`crate::texts::HANDOVER_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Server};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::common::{self, eval_checked, open_tab};
use crate::Options;

pub const UBO_ID: &str = "fkgkibajhfbepljeaefdnfnegdcjomkh";
pub const PAGE_HOST: &str = "handover-page.test";
pub const AD_HOST: &str = "ads.handover-page.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 2.5;
pub const INSTALL_WAIT_S: f64 = 60.0;
pub const PAGE: &str =
    "<!doctype html><title>Thoron hand-over check</title><img id=\"ad\" src=\"http://ads.handover-page.test/ad.png\">";
pub const READ_BOTH: &str = "JSON.stringify({shown: !document.getElementById('both-box').hidden})";

/// `installed()`: uBlock Origin unpacked into the profile's extensions.
pub fn installed(profile: &Path) -> bool {
    let folder = profile.join("Default").join("Extensions").join(UBO_ID);
    folder.is_dir() && std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_some())
}

/// `default_problems()`: a new profile has the built-in blocker on, the blocked host's image never asked for,
/// and no uBlock Origin.
pub fn default_problems(asked: usize, has_ubo: bool, blocking: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !matches!(blocking, Value::Bool(true)) {
        out.push(format!("default: chrome://adblock has blocking {}", py::repr(blocking)));
    }
    if asked > 0 {
        out.push(format!(
            "default: the image of the blocked host was asked for {asked} time(s)"
        ));
    }
    if has_ubo {
        out.push("default: a new profile got the built-in uBlock Origin next to the built-in blocker".into());
    }
    out
}

/// `both_problems()`: the menu says both are on; "Keep both" hides it for good.
pub fn both_problems(first: &Value, after_keep: &Value, again: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::truthy_of(common::pget(first, "shown")?) {
        out.push("both: the menu does not say that uBlock Origin is on as well".into());
    }
    if py::truthy_of(common::pget(after_keep, "shown")?) {
        out.push("both: \"Keep both\" did not hide it".into());
    }
    if py::truthy_of(common::pget(again, "shown")?) {
        out.push("both: it shows again after \"Keep both\"".into());
    }
    Ok(out)
}

fn handover_server() -> Result<(Server, Arc<AtomicUsize>)> {
    let asked = Arc::new(AtomicUsize::new(0));
    let shared = asked.clone();
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        if request.path.starts_with("/ad.png") {
            shared.fetch_add(1, Ordering::SeqCst);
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
    Ok((server, asked))
}

/// The command line `_start()` runs: no switch for the blocker, preinstalled extensions on (no
/// --disable-default-apps); only what keeps the run offline and plain http.
pub fn start_command(browser: &Path, profile: &Path, port: u16, native_off: bool) -> Vec<String> {
    let mapping = format!("MAP {PAGE_HOST} 127.0.0.1:{port}, MAP {AD_HOST} 127.0.0.1:{port}");
    let disable = format!(
        "{NO_HTTPS_FIRST}{}",
        if native_off { ",ThoronNativeAdblock" } else { "" }
    );
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={disable}"),
        format!("--host-resolver-rules={mapping}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_start()`: the browser as a person starts it.
fn start(browser: &Path, profile: &Path, port: u16, native_off: bool) -> Result<Process> {
    let args = start_command(browser, profile, port, native_off);
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    bench::spawn(&args, false)
}

/// What `_call()` runs in the page: its own handler called, the answer as JSON text.
pub fn call_expression(name: &str, args: &[Value]) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js'); \
         return JSON.stringify(await sendWithPromise({}, ...{})); }})()",
        common::quoted(name),
        py::dumps(&Value::List(args.to_vec()))
    )
}

/// `_call()`: a call of the page's own handler; its answer.
fn call(ws: &mut WebSocket, name: &str, args: &[Value]) -> Result<Value> {
    common::loads_or(&eval_checked(ws, &call_expression(name, args))?, "null")
}

fn wait_installed(profile: &Path, seconds: f64) -> bool {
    let end = py::monotonic() + seconds;
    while py::monotonic() < end {
        if installed(profile) {
            return true;
        }
        py::sleep(1.0);
    }
    installed(profile)
}

/// The end of a profile's run: a normal exit when DevTools was there, the whole tree ended when the browser still
/// runs otherwise; then the profile removed.
fn finish(port: Option<u16>, proc: &mut Process, profile: &Path) -> Result<()> {
    match port {
        Some(port) => close_browser(port, proc)?,
        None if proc.poll().is_none() => bench::stop(proc, profile),
        None => {}
    }
    files::rmtree(profile);
    Ok(())
}

/// `run()`: the steps on two profiles; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let mut report = |step: &str, found: Vec<String>, seen: String, problems: &mut Vec<String>| {
        let _ = writeln!(out, "{}  {step}: {seen}", common::verdict(&found));
        problems.extend(found);
    };
    let (server, asked) = handover_server()?;
    let count = || asked.load(Ordering::SeqCst);

    // default: a new profile, nothing switched
    let profile = common::mkdtemp("handover-new-", work)?;
    let mut proc = start(browser, &profile, server.port(), false)?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let mut settings = open_tab(devtools, SETTINGS_URL)?;
        py::sleep(SETTLE_S);
        let answer = call(&mut settings, "setMyFilters", &[json!(format!("||{AD_HOST}^"))])?;
        if py::truthy(&answer) {
            return Err(Error::Runtime(format!(
                "the filters were not taken: {}",
                py::repr(&answer)
            )));
        }
        let current = call(&mut settings, "getSettings", &[])?;
        // `(_call(settings, "getSettings") or {}).get("blocking")`
        let current = py::or_else(current, json!({}));
        let blocking = common::pget(&current, "blocking")?.cloned().unwrap_or(Value::Null);
        settings.close();
        let before = count();
        let page = open_tab(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        py::sleep(SETTLE_S);
        page.close();
        let has_ubo = wait_installed(&profile, 20.0); // it would be put in within seconds of the start
        let found = default_problems(count() - before, has_ubo, &blocking);
        let seen = json!({"blocking": blocking, "asked": count() - before, "ubo": has_ubo});
        report("default", found, py::repr(&seen), &mut problems);
        Ok(())
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught_all(&e) => problems.push(format!("default: the run failed: {e}")),
        Err(e) => {
            finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    finish(port, &mut proc, &profile)?;

    // off: the built-in blocker switched off, a new profile; then kept and both
    let profile = common::mkdtemp("handover-old-", work)?;
    let mut proc = start(browser, &profile, server.port(), true)?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let got = wait_installed(&profile, INSTALL_WAIT_S);
        let found = if got {
            Vec::new()
        } else {
            vec!["off: with the built-in blocker off, a new profile got no uBlock Origin".to_string()]
        };
        report("off", found, py::repr(&json!({"ubo": got})), &mut problems);
        close_browser(devtools, &mut proc)?;
        port = None;
        if !got {
            return Ok(());
        }
        proc = start(browser, &profile, server.port(), false)?;
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        py::sleep(SETTLE_S + 2.0);
        let mut extensions = open_tab(devtools, "chrome://extensions/")?;
        py::sleep(SETTLE_S);
        let info = common::loads_or(
            &eval_checked(
                &mut extensions,
                &format!(
                    "new Promise((done) => chrome.developerPrivate.getExtensionInfo(\
                     {}, (i) => done(JSON.stringify(i ? \
                     {{state: i.state}} : {{}}))))",
                    common::quoted(UBO_ID)
                ),
            )?,
            "{}",
        )?;
        extensions.close();
        // `installed(profile) and info.get("state") == "ENABLED"`: get only when it is installed
        let kept = installed(&profile) && py::eq_of(common::pget(&info, "state")?, &json!("ENABLED"));
        let found = if kept {
            Vec::new()
        } else {
            let shown = if py::truthy(&info) {
                py::str(&info)
            } else {
                "gone".into()
            };
            vec![format!("kept: uBlock Origin is {shown}")]
        };
        report("kept", found, py::str(&info), &mut problems);

        let page = open_tab(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        py::sleep(SETTLE_S);
        let mut menu = open_tab(devtools, MENU_URL)?;
        py::sleep(SETTLE_S);
        let first = common::loads_or(&eval_checked(&mut menu, READ_BOTH)?, "{}")?;
        eval_checked(&mut menu, "document.getElementById('both-keep').click(); 1")?;
        py::sleep(0.5);
        let after_keep = common::loads_or(&eval_checked(&mut menu, READ_BOTH)?, "{}")?;
        menu.close();
        let mut menu = open_tab(devtools, MENU_URL)?;
        py::sleep(SETTLE_S);
        let again = common::loads_or(&eval_checked(&mut menu, READ_BOTH)?, "{}")?;
        menu.close();
        page.close();
        let shown = py::repr(&json!([first, after_keep, again]));
        report(
            "both",
            both_problems(&first, &after_keep, &again)?,
            shown,
            &mut problems,
        );
        Ok(())
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught_all(&e) => problems.push(format!("off/kept/both: the run failed: {e}")),
        Err(e) => {
            finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    finish(port, &mut proc, &profile)?;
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
    let _ = writeln!(out, "{}", common::summary("HANDOVER", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
