// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/adblock_trust_check.py: native ad blocking, "Allow custom filters requiring trust" for My filters,
//! checked end to end and offline (ROADMAP P5.48). My filters hold a rule with a scriptlet any list may use and
//! one with a scriptlet that needs trust; with the setting off only the first sets its item, with it on both do.
//! The steps and the command line: [`crate::texts::TRUST_DOC`]. Its [`Server`] (a test page under a name of its
//! own) is the i18n and icon checks' too.

use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http;
use thoron_qa::py;

use crate::common::{self, eval, get, Steps};

pub const PAGE_HOST: &str = "trust-check.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const BUILD_S: f64 = 5.0;
pub const SETTLE_S: f64 = 2.5;
pub const MY_FILTERS: &str = "trust-check.test##+js(set-local-storage-item, thoron-plain, yes)\n\
                              trust-check.test##+js(trusted-set-local-storage-item, thoron-trusted, yes)\n";
pub const PAGE: &str = "<!doctype html><title>Thoron trust check</title><p>trust</p>";
pub const READ: &str =
    "JSON.stringify({plain: localStorage.getItem('thoron-plain'), trusted: localStorage.getItem('thoron-trusted')})";
pub const CLEAR: &str = "localStorage.clear(); 1";

/// One step: whether the setting is on, and the items the page has (`seen`).
pub fn step_problems(step: &str, trusted_on: bool, seen: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !py::eq_of(get(seen, "plain"), &json!("yes")) {
        out.push(format!(
            "{step}: the plain scriptlet did not set its item ({})",
            py::repr_of(get(seen, "plain"))
        ));
    }
    let want = if trusted_on { json!("yes") } else { Value::Null };
    if !py::eq_of(get(seen, "trusted"), &want) {
        out.push(format!(
            "{step}: the trusted scriptlet {} its item ({}) with the setting {}",
            if trusted_on { "did not set" } else { "set" },
            py::repr_of(get(seen, "trusted")),
            if trusted_on { "on" } else { "off" }
        ));
    }
    out
}

/// The local server (HTTP/1.1): every GET is answered with [`PAGE`]; stopped when dropped.
pub struct Server {
    server: http::Server,
    pub port: u16,
}

impl Server {
    pub fn start() -> Result<Server> {
        let server = common::start_server(http::Protocol::Http11, &["GET"], |_, reply| {
            let body = PAGE.as_bytes();
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html; charset=utf-8");
            reply.send_header("Content-Length", &body.len().to_string());
            reply.send_header("Cache-Control", "no-store");
            if reply.end_headers().is_ok() {
                let _ = reply.write(body);
            }
        })?;
        let port = server.port();
        Ok(Server { server, port })
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

fn checked(settings: &mut WebSocket) -> Result<Value> {
    eval(settings, "document.getElementById('trust-filters').checked")
}

fn steps(port: u16, settings: &mut Option<WebSocket>, page: &mut Option<WebSocket>, report: &mut Steps) -> Result<()> {
    let settings = settings.insert(common::connect(port, SETTINGS_URL)?);
    py::sleep(2.0);
    // typed, as a person would: the input event enables Save
    eval(
        settings,
        &format!(
            "(() => {{ const box = document.getElementById('my-filters'); box.value = {}; box.dispatchEvent(new \
             Event('input')); document.getElementById('save-filters').click(); return 1; }})()",
            py::dumps(&json!(MY_FILTERS))
        ),
    )?;
    py::sleep(BUILD_S);
    let page = page.insert(common::connect(port, &format!("http://{PAGE_HOST}/page.html"))?);
    for (step, on) in [("off", false), ("on", true), ("off", false)] {
        if !py::eq(&checked(settings)?, &json!(on)) {
            eval(settings, "document.getElementById('trust-filters').click(); 1")?;
            py::sleep(BUILD_S);
        }
        let shown = checked(settings)?;
        eval(page, CLEAR)?;
        page.call("Page.reload", json!({"ignoreCache": true}))?;
        py::sleep(SETTLE_S);
        let seen = common::loads_or(&eval(page, READ)?, "{}")?;
        let mut found = step_problems(step, on, &seen);
        // `shown is not on`: only the very boolean passes
        if shown != Value::Bool(on) {
            found.push(format!(
                "{step}: the setting reads {}, not {}",
                py::repr(&shown),
                if on { "True" } else { "False" }
            ));
        }
        report.report(step, found, &py::repr(&seen));
    }
    Ok(())
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("trust-", work)?;
    let mut report = Steps::new(out);
    let server = Server::start()?;
    let mut proc = launch(browser, &profile, server.port, &[PAGE_HOST], true, &[])?;
    let mut port = None;
    let (mut settings, mut page) = (None, None);
    let result = (|| -> Result<()> {
        let p = devtools_port(&profile)?;
        port = Some(p);
        steps(p, &mut settings, &mut page, &mut report)
    })();
    if let Err(e) = &result {
        if common::caught(e) {
            report.problems.push(format!("the run failed: {e}"));
        }
    }
    for ws in [settings, page].into_iter().flatten() {
        ws.close();
    }
    finish_run(port, &mut proc, &profile)?;
    drop(server);
    match result {
        Err(e) if !common::caught(&e) => Err(e),
        _ => Ok(report.problems),
    }
}

/// The browser closed through DevTools once it had a port, else its process tree ended; the profile removed.
pub fn finish_run(port: Option<u16>, proc: &mut thoron_qa::process::Process, profile: &Path) -> Result<()> {
    match port {
        Some(port) => thoron_qa::adblock_site_switch_check::close_browser(port, proc)?,
        None => thoron_qa::bench::stop(proc, profile),
    }
    thoron_qa::files::rmtree(profile);
    Ok(())
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => common::finish(out, &problems, "TRUST CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
