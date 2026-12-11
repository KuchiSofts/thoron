// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser password-check`: passwords are saved, kept and filled in again (ROADMAP P5.8: upstream #137,
//! #684, #1199); see [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine;
use thoron_common::pyjson::{json, Value};
use thoron_common::sqlite::{self, Value as Cell};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser password-check`.
pub const DOC: &str = r#"Passwords are saved, kept and filled in again (ROADMAP P5.8: upstream #137, #684, #1199).

The upstream reports: the browser offers to save a password and then has not saved it (#137, #1199), and a
password added by hand on the passwords page is gone after a restart (#684). This check does both on a
throwaway profile in a real window (the save prompt is a bubble, which a browser without a window has not),
against a sign-in page served on 127.0.0.1 with made-up names and a password made up for each run, never
shown. Nothing leaves the machine. Steps:

    prompted   after signing in on the local page, the browser offers to save (the bubble's Save button,
               found and pressed through UI Automation among the test browser's own windows only)
    saved      the password list (chrome://password-manager) holds it
    manual     a password added on the passwords page is in the list too
    encrypted  the profile's Login Data holds both, encrypted, and neither password in plain text
    kept       after the browser is closed and started again, the list still holds both
    filled     after the restart the sign-in page is filled in by the browser

    thoron-qa-browser password-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const USER: &str = "thoron-test-user";
pub const MANUAL_USER: &str = "thoron-manual-user";
pub const MANUAL_URL: &str = "https://login.example.com/";
pub const LOGIN_PAGE: &[u8] = br#"<!doctype html><meta charset="utf-8"><title>sign in</title>
<form method="post" action="/done">
  <input id="user" name="user" autocomplete="username">
  <input id="pass" name="pass" type="password" autocomplete="current-password">
  <button id="go" type="submit">Sign in</button>
</form>"#;
pub const DONE_PAGE: &[u8] = b"<!doctype html><meta charset='utf-8'><title>signed in</title><p>signed in";
pub const SAVE_BUTTON: &str = "Save";
pub const LIST: &str = "chrome.passwordsPrivate.getSavedPasswordList().then((l) => JSON.stringify(l.map((e) => ({\
                        user: e.username, where: JSON.stringify(e.affiliatedDomains || e.urls || '')}))))";
/// `ADD % (url, username, password)`, each written as JSON.
pub fn add(url: &str, username: &str, password: &str) -> String {
    format!(
        "chrome.passwordsPrivate.addPassword({{url: {}, username: {}, password: {}, note: '', \
         useAccountStore: false}}).then(() => JSON.stringify('added'), (e) => JSON.stringify(String(e)))",
        py::dumps(&json!(url)),
        py::dumps(&json!(username)),
        py::dumps(&json!(password))
    )
}
pub const FILLED: &str = "JSON.stringify((() => { const p = document.getElementById('pass'), u = \
                          document.getElementById('user'); const m = (e) => e.matches(':autofill') || \
                          e.matches(':-webkit-autofill'); return {user: m(u), pass: m(p)}; })())";

/// What is missing from the password list (`entries`: what the page gave, None when it could not be read). A list
/// of another shape ends with Python's error (`{e.get("user") for e in entries}`).
pub fn listed_problems(step: &str, entries: &Value, users: &[&str]) -> Result<Vec<String>> {
    if entries.is_null() {
        return Ok(vec![format!("{step}: the password list could not be read")]);
    }
    let mut found = Vec::new();
    for e in py::iter_of(entries)? {
        let user = py::get_of(&e, "user")?.cloned().unwrap_or(Value::Null);
        py::hashable(&user)?;
        found.push(user);
    }
    Ok(users
        .iter()
        .filter(|user| !found.iter().any(|f| py::eq(f, &json!(user))))
        .map(|user| format!("{step}: {user} is not in the password list"))
        .collect())
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || hay.windows(needle.len()).any(|w| w == needle)
}

/// A row of Login Data: origin, user, password.
pub type LoginRow = (Option<String>, Option<String>, Vec<u8>);

/// Each user has a row (origin, user, password), its password is encrypted (Chromium's `v10`/`v20` prefix),
/// never in plain text.
pub fn stored_problems(rows: &[LoginRow], secrets: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (user, password) in secrets {
        let Some(mine) = rows.iter().find(|r| r.1.as_deref() == Some(*user)) else {
            out.push(format!("encrypted: Login Data has no row for {user}"));
            continue;
        };
        let value = &mine.2;
        let head = &value[..value.len().min(3)];
        if head != b"v10" && head != b"v20" {
            out.push(format!(
                "encrypted: the password of {user} is not stored the way Chromium encrypts it"
            ));
        }
        let wide: Vec<u8> = password.encode_utf16().flat_map(u16::to_le_bytes).collect();
        if contains(value, password.as_bytes()) || contains(value, &wide) {
            out.push(format!("encrypted: the password of {user} is stored in plain text"));
        }
    }
    out
}

pub fn filled_problems(state: Option<&Value>) -> Result<Vec<String>> {
    let Some(state) = state.filter(|s| py::truthy(s)) else {
        return Ok(vec!["filled: the sign-in page could not be read".into()]);
    };
    // `state.get("pass")`: Python's AttributeError for an answer that is no object
    if !py::truthy_of(py::get_of(state, "pass")?) {
        return Ok(vec![
            "filled: the browser did not fill in the password on the sign-in page".into(),
        ]);
    }
    Ok(Vec::new())
}

/// The local sign-in page; it keeps its port for the whole run, so the saved password fits it again.
pub fn site() -> Result<Server> {
    Ok(Server::start(|request, reply| {
        let body = match request.method.as_str() {
            "GET" if request.path.starts_with("/login") => LOGIN_PAGE,
            // a POST: the form, thrown away
            "GET" | "POST" => DONE_PAGE,
            other => {
                let _ = reply.send_error(501, Some(&format!("Unsupported method ('{other}')")));
                return;
            }
        };
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html; charset=utf-8");
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?)
}

fn launch(browser: &Path, profile: &Path) -> Result<Process> {
    util::start(&[
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--window-position=40,40".into(),
        "--window-size=1100,800".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ])
}

/// What an expression gives, read as JSON when it is a text (None otherwise).
fn eval(ws: &mut WebSocket, expression: &str) -> Result<Option<Value>> {
    let reply = util::evaluate_awaited(ws, expression)?;
    match &util::result_value(&reply)? {
        Value::Str(text) => Ok(Some(py::loads_text(text)?)),
        _ => Ok(None),
    }
}

/// Wait until `expression` is true on the page (`seconds` at most).
fn wait(ws: &mut WebSocket, expression: &str, seconds: f64) -> Result<bool> {
    let end = py::monotonic() + seconds;
    while py::monotonic() < end {
        match eval(ws, &format!("JSON.stringify(!!({expression}))")) {
            Ok(value) if value.as_ref().is_some_and(py::truthy) => return Ok(true),
            Ok(_) => {}
            // the page is being replaced
            Err(e) if e.is_runtime() => {}
            Err(e) => return Err(e),
        }
        py::sleep(0.3);
    }
    Ok(false)
}

fn type_into(ws: &mut WebSocket, element: &str, text: &str) -> Result<()> {
    eval(
        ws,
        &format!("JSON.stringify(document.getElementById('{element}').focus())"),
    )?;
    ws.call("Input.insertText", json!({"text": text}))?;
    Ok(())
}

/// The button named `name` pressed in the test browser's windows by UI Automation (thoron-qa's `uia::press`: only
/// the elements of the test browser's process are looked at); whether it was found.
fn press(pid: u32, name: &str, tries: u32) -> Result<bool> {
    #[cfg(windows)]
    {
        thoron_qa::win::press_button(pid, name, tries)
    }
    #[cfg(not(windows))]
    {
        // UI Automation is Windows': elsewhere the press fails as it did when Windows PowerShell was not there
        let _ = (pid, name, tries);
        Err(Error::Os("[Errno 2] No such file or directory".into()))
    }
}

/// The password list (None when it could not be read).
fn list(port: u16) -> Result<Value> {
    let mut ws = util::open_tab(port, "chrome://password-manager/passwords")?;
    let read = (|| -> Result<Option<Value>> {
        if !wait(
            &mut ws,
            "typeof chrome !== 'undefined' && chrome.passwordsPrivate",
            10.0,
        )? {
            return Ok(None);
        }
        eval(&mut ws, LIST)
    })();
    ws.close();
    match read {
        Err(e) if e.is_runtime() => Ok(Value::Null),
        Err(e) => Err(e),
        // what the page gave, as it gave it
        Ok(value) => Ok(value.unwrap_or(Value::Null)),
    }
}

/// The rows of the profile's Login Data, read from a copy (origin, user, password).
fn rows(profile: &Path) -> Result<Vec<LoginRow>> {
    let name = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let copy = profile.with_file_name(format!("{name}-login-data"));
    files::copy2(&profile.join("Default").join("Login Data"), &copy)?;
    let found = sqlite::immutable_rows(&copy, "SELECT origin_url, username_value, password_value FROM logins");
    let _ = std::fs::remove_file(&copy);
    let found = found.ok_or_else(|| Error::Os("Login Data could not be read".into()))?;
    let text = |cell: Option<&Cell>| match cell {
        Some(Cell::Text(t)) => Some(t.clone()),
        Some(Cell::Integer(i)) => Some(i.to_string()),
        Some(Cell::Real(f)) => Some(py::float_repr(*f)),
        Some(Cell::Blob(b)) => Some(String::from_utf8_lossy(b).into_owned()),
        Some(Cell::Null) | None => None,
    };
    let bytes = |cell: Option<&Cell>| match cell {
        Some(Cell::Blob(b)) => b.clone(),
        Some(Cell::Text(t)) => t.clone().into_bytes(),
        _ => Vec::new(),
    };
    Ok(found
        .iter()
        .map(|row| (text(row.first()), text(row.get(1)), bytes(row.get(2))))
        .collect())
}

/// `secrets.token_urlsafe(12)`: 12 random bytes, written as URL-safe Base64 without padding.
fn token() -> Result<String> {
    let mut random = [0u8; 12];
    files::urandom(&mut random)?;
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random))
}

/// The check; its problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("passwords-", work)?;
    let (password, manual_password) = (format!("{}a1", token()?), format!("{}b2", token()?));
    let mut problems: Vec<String> = Vec::new();
    let mut report = |problems: &mut Vec<String>, step: &str, found: Vec<String>, detail: Option<&Value>| {
        let shown = match detail.filter(|d| py::truthy(d)) {
            Some(d) => format!(": {}", py::str(d)),
            None => String::new(),
        };
        let _ = writeln!(out, "{}  {step}{shown}", if found.is_empty() { "PASS" } else { "FAIL" });
        let _ = out.flush();
        problems.extend(found);
    };
    let mut server = site()?;
    let site_port = server.port();
    let mut proc = match launch(browser, &profile) {
        Ok(proc) => proc,
        Err(e) => {
            server.shutdown();
            return Err(e);
        }
    };
    let mut port = None;
    let ran = (|| -> Result<Option<Vec<String>>> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut page = util::open_tab(found, &format!("http://127.0.0.1:{site_port}/login"))?;
        if !wait(&mut page, "document.getElementById('pass')", 15.0)? {
            let mut early = problems.clone();
            early.push("the run failed: the sign-in page did not load".into());
            return Ok(Some(early));
        }
        // the password manager looks at the form once it is there
        py::sleep(1.0);
        type_into(&mut page, "user", USER)?;
        type_into(&mut page, "pass", &password)?;
        page.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13,
                   "nativeVirtualKeyCode": 13, "text": "\r"}),
        )?;
        page.call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyUp", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13,
                   "nativeVirtualKeyCode": 13}),
        )?;
        let signed_in = wait(&mut page, "document.title === 'signed in'", 15.0)?;
        page.close();
        let pressed = signed_in && press(proc.pid(), SAVE_BUTTON, 30)?;
        let prompted = if pressed {
            Vec::new()
        } else if signed_in {
            vec!["prompted: no offer to save the password after signing in".to_string()]
        } else {
            vec!["prompted: the sign-in page was not sent".to_string()]
        };
        report(&mut problems, "prompted", prompted, None);
        py::sleep(1.5);
        let saved = if pressed {
            listed_problems("saved", &list(found)?, &[USER])?
        } else {
            vec!["saved: nothing to look for".to_string()]
        };
        report(&mut problems, "saved", saved, None);

        let mut ws = util::open_tab(found, "chrome://password-manager/passwords")?;
        py::sleep(2.0);
        let answer = eval(&mut ws, &add(MANUAL_URL, MANUAL_USER, &manual_password))?;
        ws.close();
        py::sleep(1.0);
        let manual = listed_problems("manual", &list(found)?, &[MANUAL_USER])?;
        report(&mut problems, "manual", manual, answer.as_ref());

        close_browser(found, &mut proc)?;
        port = None;
        let stored = stored_problems(
            &rows(&profile)?,
            &[(USER, password.as_str()), (MANUAL_USER, manual_password.as_str())],
        );
        report(&mut problems, "encrypted", stored, None);

        let port_file = profile.join("DevToolsActivePort");
        match std::fs::remove_file(&port_file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        proc = launch(browser, &profile)?;
        let found = devtools_port(&profile)?;
        port = Some(found);
        py::sleep(2.0);
        let kept = listed_problems("kept", &list(found)?, &[USER, MANUAL_USER])?;
        report(&mut problems, "kept", kept, None);
        let mut page = util::open_tab(found, &format!("http://127.0.0.1:{site_port}/login"))?;
        wait(&mut page, "document.getElementById('pass')", 15.0)?;
        let mut state = None;
        for _ in 0..10 {
            py::sleep(1.0);
            state = eval(&mut page, FILLED)?;
            // `if state and state.get("pass")`: Python's get, past the truth test
            if let Some(s) = state.as_ref().filter(|s| py::truthy(s)) {
                if py::truthy_of(py::get_of(s, "pass")?) {
                    break;
                }
            }
        }
        page.close();
        report(
            &mut problems,
            "filled",
            filled_problems(state.as_ref())?,
            state.as_ref(),
        );
        Ok(None)
    })();
    let outcome = match ran {
        Ok(Some(early)) => Ok(early),
        Ok(None) => Ok(problems),
        Err(e) if util::caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(problems)
        }
        Err(e) => Err(e),
    };
    let closed = match port {
        Some(port) => close_browser(port, &mut proc),
        None => {
            bench::stop(&mut proc, &profile);
            Ok(())
        }
    };
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    server.shutdown();
    closed?;
    outcome
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let problems = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&thoron_common::paths::resolve(&a.browser), &a.work, out))
    {
        Ok(problems) => problems,
        Err(e) => return util::complain(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PASSWORD CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PASSWORD CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
