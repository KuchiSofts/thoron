// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail about-updater-check`: what the About page says about updates, and what the updater asks for, in a
//! real build (ROADMAP P3.9, P3.20). The whole text is [`crate::texts::ABOUT_UPDATER_DOC`]; the script that reads
//! the About page's update line is thoron-qa's (`about_updater_check::READ_STATUS`), which other checks share.

use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::pyjson::{json, Value};
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::mail_imap_check::loads_or;
use thoron_qa::{bench, files, py};

use crate::common::{at, ended, texts};

/// Every outside name unresolvable, the local address excepted.
pub const OFFLINE: &str = "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";

/// `GITHUB`: a name that belongs to GitHub (Python's re.I also takes the two Turkish i's for "i").
pub static GITHUB: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        "(?i)\\b(?:[a-z0-9\u{130}\u{131}-]+\\.)*(?:g[i\u{130}\u{131}]thub\\.com|g[i\u{130}\u{131}]thubusercontent\\.com)\\b",
    )
    .expect("a valid pattern")
});

/// `github_lines(net_log)`: the names in a network log that belong to GitHub, each once, sorted.
pub fn github_lines(net_log: &str) -> Vec<String> {
    let mut names: Vec<String> = GITHUB.find_iter(net_log).map(|m| m.as_str().to_lowercase()).collect();
    names.sort();
    names.dedup();
    names
}

/// `judge(status, asked, expect_key)`: what the page shows and the network log holds, with a key or without.
pub fn judge(status: &Value, asked: &[String], expect_key: bool) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    // `based = status.get("based") or ""`, then `based.startswith(...)`: what is not a text has no startswith
    let based = py::or_else(py::get_of(status, "based")?.cloned().unwrap_or(Value::Null), json!(""));
    if py::truthy(&based) && !py::text_for(&based, "startswith")?.starts_with("Based on Chromium") {
        problems.push(format!(
            "page: the line under the version says {}, not 'Based on Chromium'",
            py::repr(&based)
        ));
    }
    if !py::truthy_of(py::get_of(status, "found")?) {
        problems.push("page: the About page's update line was not found".into());
    } else if expect_key {
        if !py::truthy_of(py::get_of(status, "shown")?) {
            problems.push("page: with a key, the update line is not shown".into());
        }
        if !asked.iter().any(|a| a == "github.com") {
            problems.push("network: with a key, github.com was not asked".into());
        }
    } else {
        if py::truthy_of(py::get_of(status, "shown")?) {
            problems.push(format!(
                "page: without a key, an update line is shown: {}",
                py::repr(py::get_of(status, "text")?.unwrap_or(&Value::Null))
            ));
        }
        if !asked.is_empty() {
            problems.push(format!(
                "network: without a key, the updater asked {}",
                asked.join(", ")
            ));
        }
    }
    Ok(problems)
}

/// The command line the check starts the browser with: headless, a fresh profile, every outside name
/// unresolvable, a network log, background networking left on.
pub fn launch_command(browser: &Path, profile: &Path, net_log: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        format!("--host-resolver-rules={OFFLINE}"),
        format!("--log-net-log={}", net_log.display()),
        "--net-log-capture-mode=Default".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `run(browser, work, expect_key, wait)`: the About page opened in a fresh profile; the problems found.
pub fn run(browser: &Path, work: &Path, expect_key: bool, wait: f64, out: &mut dyn Write) -> Result<Vec<String>> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("about-", work)?;
    let name = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let net_log = profile.parent().unwrap_or(work).join(format!("{name}.netlog.json"));
    let mut proc = bench::spawn(&launch_command(browser, &profile, &net_log), false)?;
    let mut devtools = None;
    let mut status = json!({});
    let looked = (|| -> Result<()> {
        let port = devtools_port(&profile)?;
        devtools = Some(port);
        let target = open(port, "about:blank")?;
        let mut ws = WebSocket::new(&py::str(at(&target, "webSocketDebuggerUrl")?))?;
        let read = (|| -> Result<Value> {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            py::sleep(wait);
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"expression": READ_STATUS, "returnByValue": true}),
            )?;
            loads_or(
                py::get_of(at(&reply, "result")?, "value")?.unwrap_or(&thoron_common::pyjson::NULL),
                "{}",
            )
        })();
        ws.close();
        status = read?;
        Ok(())
    })();
    match devtools {
        Some(port) => close_browser(port, &mut proc)?,
        None => bench::stop(&mut proc, &profile),
    }
    looked?;
    let text = if net_log.exists() {
        files::read_text_lossy(&net_log)?
    } else {
        String::new()
    };
    let asked = github_lines(&text);
    let _ = writeln!(out, "page: {}", py::dumps(&status));
    let names = if asked.is_empty() {
        "none".to_string()
    } else {
        texts(&asked)
    };
    let _ = writeln!(
        out,
        "network: GitHub names in the log: {names} ({} characters of log)",
        text.chars().count()
    );
    let mut problems = judge(&status, &asked, expect_key)?;
    if text.is_empty() {
        problems.push("network: no network log was written".into());
    }
    files::rmtree(&profile);
    let _ = std::fs::remove_file(&net_log);
    Ok(problems)
}

/// `main()` after the command line: the check run in `<work>/about-updater`, its verdict.
pub fn main(browser: &Path, work: &Path, expect_key: bool, wait: f64, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run(browser, &work.join("about-updater"), expect_key, wait, out) {
        Ok(problems) => {
            for problem in &problems {
                let _ = writeln!(out, "FAIL  {problem}");
            }
            if problems.is_empty() {
                let _ = writeln!(out, "ABOUT UPDATER CHECK: PASSED");
                0
            } else {
                let _ = writeln!(out, "ABOUT UPDATER CHECK: FAILED ({} problem(s))", problems.len());
                1
            }
        }
        Err(e) => ended(err, &e),
    }
}
