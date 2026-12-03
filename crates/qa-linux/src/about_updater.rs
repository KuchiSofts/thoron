// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/about_updater_check.py: what the About page says about updates, and what the updater asks for, in a
//! real build (ROADMAP P3.9, P3.20). Its whole description is [`DOC`], the help of
//! `thoron-qa-linux about-updater-check`. The Linux about-and-updater check runs it inside its test machines (it
//! ran the Python file there), so it is here; the Windows checks of the updater keep the Python one for now.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::args::{Kind, Opt};
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::py;

use crate::cli;
use crate::machine::{self, list_repr, repr};

pub use crate::texts::ABOUT_UPDATER_DOC as DOC;

pub const OFFLINE: &str = "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";

fn github() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:[a-z0-9-]+\.)*(?:github\.com|githubusercontent\.com)\b").expect("a fixed pattern")
    })
}

/// The names in a network log that belong to GitHub, each once.
pub fn github_lines(net_log: &str) -> Vec<String> {
    let found: std::collections::BTreeSet<String> =
        github().find_iter(net_log).map(|m| m.as_str().to_lowercase()).collect();
    found.into_iter().collect()
}

/// What the page and the network log say is wrong.
pub fn judge(status: &Value, asked: &[String], expect_key: bool) -> Vec<String> {
    let mut problems = Vec::new();
    let based = status
        .get("based")
        .filter(|b| py::truthy(b))
        .map(py::str)
        .unwrap_or_default();
    if !based.is_empty() && !based.starts_with("Based on Chromium") {
        problems.push(format!(
            "page: the line under the version says {}, not 'Based on Chromium'",
            repr(&based)
        ));
    }
    if !py::truthy_of(status.get("found")) {
        problems.push("page: the About page's update line was not found".into());
    } else if expect_key {
        if !py::truthy_of(status.get("shown")) {
            problems.push("page: with a key, the update line is not shown".into());
        }
        if !asked.iter().any(|a| a == "github.com") {
            problems.push("network: with a key, github.com was not asked".into());
        }
    } else {
        if py::truthy_of(status.get("shown")) {
            problems.push(format!(
                "page: without a key, an update line is shown: {}",
                py::repr_of(status.get("text"))
            ));
        }
        if !asked.is_empty() {
            problems.push(format!(
                "network: without a key, the updater asked {}",
                asked.join(", ")
            ));
        }
    }
    problems
}

/// The browser started on a fresh profile with every outside name unresolvable and a network log, its About page
/// read; what is wrong.
pub fn run(browser: &Path, work: &Path, expect_key: bool, wait: f64, out: &mut dyn Write) -> Result<Vec<String>> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("about-", work)?;
    let name = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let net_log = profile.parent().unwrap_or(work).join(format!("{name}.netlog.json"));
    let args = vec![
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
    ];
    let mut proc = bench::spawn(&args, false)?;
    let mut devtools = None;
    let read = (|| -> Result<Value> {
        let port = devtools_port(&profile)?;
        devtools = Some(port);
        let target = open(port, "about:blank")?;
        let url = target
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        let mut ws = WebSocket::new(&url)?;
        let status = (|| -> Result<Value> {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            py::sleep(wait);
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"expression": READ_STATUS, "returnByValue": true}),
            )?;
            let result = reply.get("result").ok_or_else(|| Error::key("result"))?;
            let value = result
                .get("value")
                .filter(|v| py::truthy(v))
                .map(py::str)
                .unwrap_or_else(|| "{}".into());
            py::loads(&value)
        })();
        ws.close();
        status
    })();
    match devtools {
        Some(port) => close_browser(port, &mut proc)?,
        None => bench::stop(&mut proc, &profile),
    }
    let status = read?;
    let text = if net_log.exists() {
        files::read_text_lossy(&net_log)?
    } else {
        String::new()
    };
    let asked = github_lines(&text);
    let _ = writeln!(out, "page: {}", py::dumps(&status));
    let _ = writeln!(
        out,
        "network: GitHub names in the log: {} ({} characters of log)",
        if asked.is_empty() {
            "none".to_string()
        } else {
            list_repr(&asked)
        },
        text.chars().count()
    );
    let mut problems = judge(&status, &asked, expect_key);
    if text.is_empty() {
        problems.push("network: no network log was written".into());
    }
    files::rmtree(&profile);
    let _ = std::fs::remove_file(&net_log);
    Ok(problems)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub expect_key: bool,
    pub wait: f64,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let problems = match run(&a.browser, &a.work.join("about-updater"), a.expect_key, a.wait, out) {
        Ok(problems) => problems,
        Err(e) => return machine::stopped(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    machine::verdict(out, "ABOUT UPDATER CHECK", problems.len())
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `about-updater` is made in it"),
        Opt::new("--expect-key", Kind::Flag).help("the build has an update key"),
        Opt::new("--wait", Kind::Float).help("seconds the About page is given (default 8)"),
    ];
    let prog = format!("{} about-updater-check", cli::PROGRAM);
    let description = cli::doc(DOC, "about_updater_check", "about-updater-check");
    let a = match cli::parse(&prog, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = Options {
        browser: PathBuf::from(a.text("--browser").unwrap_or_default()),
        work: PathBuf::from(a.text("--work").unwrap_or_default()),
        expect_key: a.flag("--expect-key"),
        wait: a.float("--wait", 8.0),
    };
    main(&options, out, err)
}
