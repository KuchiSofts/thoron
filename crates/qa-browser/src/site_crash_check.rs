// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser site-crash-check`: does a site crash the browser's page (ROADMAP P5.6: upstream #1288,
//! "STATUS_ACCESS_VIOLATION" on Discord)?

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser site-crash-check`.
pub const DOC: &str = r#"Does a site crash the browser's page (ROADMAP P5.6: upstream #1288, "STATUS_ACCESS_VIOLATION" on Discord)?

Opens each address in a real window on the screen with a throwaway profile, signed in nowhere, and watches the
page for a while through DevTools: a crashed renderer ("Aw, Snap!", STATUS_ACCESS_VIOLATION and its kind) then
answers every DevTools command with "Target crashed", which is counted. Online: the sites are really visited,
nothing is typed or sent.
    thoron-qa-browser site-crash-check --browser <out>\thoron.exe --work <scratch dir>
        [--url https://discord.com/login --url https://discord.com/app] [--seconds 60]
"#;

pub const DEFAULT_URLS: [&str; 3] = [
    "https://discord.com/",
    "https://discord.com/login",
    "https://discord.com/app",
];

/// Whether DevTools' answer says the page crashed (a crashed renderer answers every command so).
pub fn crashed_in_error(message: &str) -> bool {
    message.to_lowercase().contains("crash")
}

/// What one address did: whether the page crashed, and the last title and address it showed (as the page gave
/// it: a text from a real page, anything from another).
#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub url: String,
    pub crashed: bool,
    pub title: Value,
}

/// One address in a real window, watched for `seconds`.
pub fn one(browser: &Path, url: &str, seconds: f64, work: &Path) -> Result<Watched> {
    let profile = files::mkdtemp("site-", work)?;
    let args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(&profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--window-position=40,40".into(),
        "--window-size=1200,850".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    let mut proc = util::start(&args)?;
    let mut port = None;
    let watched = (|| -> Result<Watched> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut ws = util::first_page(found)?;
        let mut crashed = false;
        let mut title = json!("");
        let looked = (|| -> Result<()> {
            ws.call("Page.enable", Value::Null)?;
            ws.call("Page.navigate", json!({"url": url}))?;
            let end = py::monotonic() + seconds;
            while py::monotonic() < end && !crashed {
                py::sleep(3.0);
                match util::evaluate(&mut ws, "document.title + ' | ' + location.href") {
                    // `title = got.get("result", {}).get("value") or title`
                    Ok(got) => {
                        let empty = json!({});
                        let result = py::get_of(&got, "result")?.unwrap_or(&empty);
                        if let Some(value) = py::get_of(result, "value")?.filter(|v| py::truthy(v)) {
                            title = value.clone();
                        }
                    }
                    // "Target crashed"; anything else is a page being replaced
                    Err(Error::Runtime(text)) => crashed = crashed_in_error(&text),
                    // the page's connection went with it
                    Err(e) if e.is_os() => crashed = true,
                    Err(e) => return Err(e),
                }
            }
            Ok(())
        })();
        ws.close();
        looked?;
        // `title[:120]`: what is not a text or a list ends the check, as it ended Python's
        Ok(Watched {
            url: url.to_string(),
            crashed,
            title: py::slice_to(&title, 120)?,
        })
    })();
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    watched
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    /// --url, each time it was given (empty: the Discord pages).
    pub urls: Vec<String>,
    pub seconds: f64,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return util::complain(err, &e.into());
    }
    let urls: Vec<String> = if a.urls.is_empty() {
        DEFAULT_URLS.iter().map(|u| u.to_string()).collect()
    } else {
        a.urls.clone()
    };
    let mut results = Vec::new();
    for url in &urls {
        match one(&a.browser, url, a.seconds, &a.work) {
            Ok(watched) => results.push(watched),
            Err(e) => return util::complain(err, &e),
        }
    }
    for r in &results {
        let _ = writeln!(
            out,
            "{}  {}: {}",
            if r.crashed { "CRASHED" } else { "ok" },
            r.url,
            py::str(&r.title)
        );
    }
    let bad = results.iter().filter(|r| r.crashed).count();
    if bad == 0 {
        let _ = writeln!(out, "SITE CRASH CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "SITE CRASH CHECK: FAILED ({bad} crash(es))");
        1
    }
}
