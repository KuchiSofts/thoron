// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/qa/adblock_site_switch_check.py (native ad blocking, per-site switch, ROADMAP P5.16) that
//! about seventy other checks use: the DevTools port of a test profile, a new tab through DevTools, a normal
//! exit of the browser through DevTools, and the Settings page's own handler call for the switch.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::files;
use crate::http;
use crate::process::Process;
use crate::py;

/// The test host on any port: the restart run gets a new server port.
pub const SITE_PATTERN: &str = "127.0.0.1";

/// The Settings page's own handler call for a mode's choice (None: make no choice); [`Error::Value`] for a mode
/// that is not one.
pub fn settings_call(mode: &str) -> Result<Option<String>> {
    match mode {
        "site" => {
            let args = json!([SITE_PATTERN, "", "ads", "allow", false]);
            Ok(Some(format!(
                "chrome.send('setCategoryPermissionForPattern', {})",
                py::dumps(&args)
            )))
        }
        "everywhere" => Ok(Some(format!(
            "chrome.send('setDefaultValueForContentType', {})",
            py::dumps(&json!(["ads", "allow"]))
        ))),
        "none" | "restart" => Ok(None),
        other => Err(Error::Value(other.to_string())),
    }
}

/// `_devtools_port()`: the DevTools port the browser wrote into `profile`, waited for up to 30 s; an
/// [`Error::Runtime`] when it never comes.
pub fn devtools_port(profile: &Path) -> Result<u16> {
    let port_file = profile.join("DevToolsActivePort");
    for _ in 0..150 {
        // the browser may still be writing it (Windows refuses the read then)
        match files::read_text(&port_file) {
            Ok(text) => {
                if let Some(first) = py::splitlines(&text).first() {
                    let digits = py::strip(first);
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                        if let Some(port) = py::int(first).and_then(|p| u16::try_from(p).ok()) {
                            return Ok(port);
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                return Err(Error::Value(format!("'utf-8' codec can't decode the port file: {e}")))
            }
            Err(_) => {}
        }
        py::sleep(0.2);
    }
    Err(Error::Runtime("DevTools did not start".into()))
}

/// `_open()`: `url` opened in a new tab through DevTools; the new target's description.
pub fn open(port: u16, url: &str) -> Result<Value> {
    http::put_json(
        &format!("http://127.0.0.1:{port}/json/new?{}", py::quote(url, ":/")),
        10.0,
    )
}

/// `_close_browser()`: a normal exit, so the profile is saved as it is when a person closes the browser; when
/// DevTools does not answer or the browser does not end within 30 s, its whole tree is ended instead.
pub fn close_browser(port: u16, proc: &mut Process) -> Result<()> {
    let closed = (|| -> Result<()> {
        let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
        let url = version
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        let mut ws = WebSocket::new(&url)?;
        let called = ws.call("Browser.close", Value::Null);
        ws.close();
        match called {
            Err(e) if !e.is_os() => return Err(e),
            _ => {}
        }
        proc.wait_timeout(30.0)?;
        Ok(())
    })();
    match closed {
        Err(e) if e.is_os() || matches!(e, Error::Value(_) | Error::Key(_) | Error::Expired(_)) => {
            if cfg!(windows) {
                let _ = crate::process::run(
                    Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
                    None,
                );
            } else {
                proc.kill();
            }
            proc.wait_timeout(20.0)?;
        }
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    py::sleep(2.0);
    Ok(())
}
