// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-linux linux-keyring-check` (saved passwords on Linux with GNOME's keyring or KDE's KWallet,
//! ROADMAP P3.16, P5.8) that other Linux checks use: the KDE machine's set-up and session scripts, an expression
//! evaluated in a DevTools target, and a headless browser on its password page (inside the test machine, so on
//! Linux only).

use thoron_common::pyjson::{json, Value};

use crate::cdp::WebSocket;
use crate::error::Result;
use crate::py;

pub use crate::texts::{KDE_SCRIPT, KDE_SESSION};

/// A saved password as the checks make them up: the site, the user and the password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavedPassword<'a> {
    pub url: &'a str,
    pub username: &'a str,
    pub password: &'a str,
}

/// `_evaluate(target, expression)`: `expression` evaluated in the DevTools target `target` (its description from
/// /json), promises awaited; its value, or the exception's details when it has none.
pub fn evaluate(target: &Value, expression: &str) -> Result<Value> {
    let mut ws = WebSocket::of_target(target, 30.0)?;
    let got = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    );
    ws.close();
    evaluated(&got?)
}

/// What [`evaluate`] gives for a `Runtime.evaluate` reply: the value, or the exception's details (None when there
/// is neither): `got.get("result", {}).get("value", got.get("exceptionDetails"))`, with Python's error for a reply
/// of another shape.
pub fn evaluated(got: &Value) -> Result<Value> {
    let result = py::get_of(got, "result")?.cloned().unwrap_or_else(|| json!({}));
    let value = py::get_of(&result, "value")?.cloned();
    let details = py::get_of(got, "exceptionDetails")?.cloned().unwrap_or(Value::Null);
    Ok(value.unwrap_or(details))
}

/// The expression [`Browser::add`] saves a password with.
pub fn add_expression(entry: &SavedPassword) -> String {
    format!(
        "chrome.passwordsPrivate.addPassword({{url: {}, username: {}, password: {}, note: '', \
         useAccountStore: false}}).then(() => 'added', e => 'failed: ' + e)",
        py::dumps(&json!(entry.url)),
        py::dumps(&json!(entry.username)),
        py::dumps(&json!(entry.password))
    )
}

/// The expression [`Browser::readable`] reads every saved password with.
pub const READABLE: &str = "(async () => { const out = {}; const list = await chrome.passwordsPrivate\
                            .getSavedPasswordList(); for (const p of list) { let text = null; try { text = await \
                            chrome.passwordsPrivate.requestPlaintextPassword(p.id, 'VIEW'); } catch (e) { text = \
                            'error: ' + e; } out[(p.affiliatedDomains[0] || {}).signonRealm || String(p.id)] = \
                            text; } return JSON.stringify(out); })()";

/// What [`Browser::readable`] gives for the page's answer: the JSON it is, or {"error": the answer}.
pub fn readable_of(value: &Value) -> Value {
    match value {
        Value::Str(text) => py::loads_text(text).unwrap_or_else(|_| json!({"error": text})),
        other => json!({"error": py::str(other)}),
    }
}

/// The command line [`Browser::start`] runs.
pub fn browser_command(program: &str, profile: &std::path::Path, store: &str) -> Vec<String> {
    let mut args = vec![
        program.to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
    ];
    if store != "desktop" {
        args.push(format!("--password-store={store}"));
    }
    args.extend([
        "--headless=new".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

#[cfg(unix)]
pub use browser::Browser;

#[cfg(unix)]
mod browser {
    use std::path::{Path, PathBuf};

    use thoron_common::pyjson::Value;

    use super::{browser_command, evaluate, readable_of, SavedPassword, READABLE};
    use crate::bench;
    use crate::error::{Error, Result};
    use crate::files;
    use crate::http;
    use crate::process::Process;
    use crate::py;

    /// A browser started headless (no window is needed: the password page works the same) with DevTools on
    /// 127.0.0.1 and GNOME's keyring for passwords, or with the store `store` names; "desktop" gives no
    /// `--password-store`, so the browser chooses the store of the desktop it runs on.
    pub struct Browser {
        pub profile: PathBuf,
        pub proc: Process,
        pub port: u16,
        /// The password page's DevTools target.
        pub page: Value,
    }

    impl Browser {
        /// `Browser(program, profile, store)` (the check's default store is "gnome-libsecret").
        pub fn start(program: &str, profile: &Path, store: &str) -> Result<Browser> {
            let port_file = profile.join("DevToolsActivePort");
            let _ = std::fs::remove_file(&port_file);
            let proc = bench::spawn(&browser_command(program, profile, store), true)?;
            // a first start on a freshly made machine takes a while
            let end = py::monotonic() + 120.0;
            while py::monotonic() < end && !port_file.is_file() {
                py::sleep(0.5);
            }
            let text = files::read_text(&port_file)?;
            let first = py::split(&text).first().map(|s| s.to_string()).unwrap_or_default();
            let port = py::int(&first).and_then(|p| u16::try_from(p).ok()).ok_or_else(|| {
                let shown = thoron_common::python::repr(&first);
                Error::Value(format!("invalid literal for int() with base 10: {shown}"))
            })?;
            py::sleep(3.0);
            let page = http::put_json(
                &format!("http://127.0.0.1:{port}/json/new?chrome://password-manager/passwords"),
                10.0,
            )?;
            py::sleep(4.0);
            Ok(Browser {
                profile: profile.to_path_buf(),
                proc,
                port,
                page,
            })
        }

        /// `evaluate(expression)`: in the password page.
        pub fn evaluate(&self, expression: &str) -> Result<Value> {
            evaluate(&self.page, expression)
        }

        /// `add(entry)`: a password saved through the page's own API: "added", or "failed: <why>".
        pub fn add(&self, entry: &SavedPassword) -> Result<Value> {
            self.evaluate(&super::add_expression(entry))
        }

        /// `readable()`: every saved password's site and whether its plain text reads back, by site.
        pub fn readable(&self) -> Result<Value> {
            Ok(readable_of(&self.evaluate(READABLE)?))
        }

        /// `close()`: as when the session ends (SIGTERM to the browser's group, so the profile is saved), its
        /// group killed when it has not ended within 30 s.
        pub fn close(&mut self) {
            let group = self.proc.pid() as libc::pid_t;
            // SAFETY: killpg takes plain numbers; a group that is gone gives an error, which is handled below.
            let sent = unsafe { libc::killpg(group, libc::SIGTERM) } == 0;
            if !sent || self.proc.wait_timeout(30.0).is_err() {
                // SAFETY: as above; an error (the group is gone) is ignored, as the check ignores it.
                unsafe {
                    libc::killpg(group, libc::SIGKILL);
                }
            }
            py::sleep(2.0);
        }
    }
}
