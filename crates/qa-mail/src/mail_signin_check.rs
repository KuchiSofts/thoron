// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-signin-check`: Thoron M-Notifier asks Gmail only while somebody is signed in to Google,
//! checked offline (ROADMAP S.15). The whole text is [`crate::texts::MAIL_SIGNIN_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::mail_check::{GET_STATE, MENU_URL};
use thoron_qa::mail_imap_check::{loads_or, reply_value};
use thoron_qa::{bench, files, py};

use crate::common::{at, attr_get, caught, ended, len, loads, type_error, type_name, verdict, NONE};

/// How long the look is given (s).
pub const LOOK_S: f64 = 6.0;
/// The made-up account in the browser's list of signed-in Google accounts.
pub const ACCOUNT: &str = "someone@example.com";
/// Where the browser keeps the answer to "which Google accounts are signed in" between starts.
pub const LIST_PREF: (&str, &str) = ("gaia_cookie", "last_list_accounts_binary_data");

/// `SET_COOKIE`: a made-up Google cookie, without which the browser empties that list.
pub fn set_cookie() -> Value {
    json!({"name": "LSID", "value": "stand-in", "url": "https://accounts.google.com/", "secure": true,
           "httpOnly": true})
}

/// `_varint(n)`: a protocol buffer's varint.
pub fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        out.push((n & 0x7f) as u8 | if n > 0x7f { 0x80 } else { 0 });
        n >>= 7;
        if n == 0 {
            return out;
        }
    }
}

/// `_field(number, payload)`: a length-delimited protocol buffer field.
pub fn field(number: u64, payload: &[u8]) -> Vec<u8> {
    let mut out = varint((number << 3) | 2);
    out.extend(varint(payload.len() as u64));
    out.extend_from_slice(payload);
    out
}

/// `listed_accounts(emails)`: the browser's saved list of signed-in Google accounts (base64 of a
/// ListAccountsResponse: field 1 an account, in it field 3 the address and field 10 an id).
pub fn listed_accounts(emails: &[&str]) -> String {
    let mut body = Vec::new();
    for (i, email) in emails.iter().enumerate() {
        let mut account = field(3, email.as_bytes());
        account.extend(field(10, format!("{}", 100000 + i).as_bytes()));
        body.extend(field(1, &account));
    }
    thoron_common::base64::encode(&body)
}

/// `with_list(preferences, emails)`: the profile's Preferences with the saved list of signed-in Google accounts.
pub fn with_list(preferences: &Value, emails: &[&str]) -> Result<Value> {
    let Value::Map(map) = preferences else {
        return Err(type_error(format!(
            "'{}' object is not iterable",
            type_name(preferences)
        )));
    };
    let mut out = map.clone();
    let mut cookie: Map = match out.get(LIST_PREF.0) {
        Some(Value::Map(inner)) => inner.clone(),
        Some(other) if py::truthy(other) => {
            return Err(type_error(format!("'{}' object is not iterable", type_name(other))))
        }
        _ => Map::new(),
    };
    cookie.insert(LIST_PREF.1.into(), json!(listed_accounts(emails)));
    out.insert(LIST_PREF.0.into(), Value::Map(cookie));
    Ok(Value::Map(out))
}

/// `state.get(key)`: Python's get, with its AttributeError for what is not a dict.
fn pget<'a>(state: &'a Value, key: &str) -> Result<&'a Value> {
    Ok(attr_get(state, key)?.unwrap_or(&NONE))
}

/// `len(state.get("accounts") or [])`.
fn accounts(state: &Value) -> Result<usize> {
    len(&py::or_else(pget(state, "accounts")?.clone(), json!([])))
}

/// `quiet_problems(state)`: without a Google sign-in the look ends as "signed-out", Gmail unasked.
pub fn quiet_problems(state: &Value) -> Result<Vec<String>> {
    if py::eq(pget(state, "problem")?, &json!("signed-out")) && !py::truthy(pget(state, "accounts")?) {
        return Ok(Vec::new());
    }
    Ok(vec![format!(
        "quiet: without a Google sign-in the look ended as {} with {} account(s): Gmail was asked",
        py::repr(pget(state, "problem")?),
        accounts(state)?
    )])
}

/// `asked_problems(state)`: with an account in the browser's list the look asks Gmail (and ends as "offline").
pub fn asked_problems(state: &Value) -> Result<Vec<String>> {
    if py::eq(pget(state, "problem")?, &json!("offline")) {
        return Ok(Vec::new());
    }
    Ok(vec![format!(
        "asked: with a Google account in the browser's list the look ended as {}, not 'offline': Gmail was not asked",
        py::repr(pget(state, "problem")?)
    )])
}

/// The command line `_look` starts the browser with.
pub fn launch_command(browser: &Path, profile: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronMailNotifier".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_look(browser, profile, cookie)`: the browser started, the notifier made to look; what its menu shows. With
/// `cookie` a made-up Google cookie is set before the browser closes.
pub fn look(browser: &Path, profile: &Path, cookie: bool) -> Result<Value> {
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
    let mut proc = bench::spawn(&launch_command(browser, profile), false)?;
    let mut port = None;
    let mut socket: Option<WebSocket> = None;
    let state = (|| -> Result<Value> {
        let devtools = devtools_port(profile)?;
        port = Some(devtools);
        let target = open(devtools, MENU_URL)?;
        let ws = socket.insert(WebSocket::new(&py::str(at(&target, "webSocketDebuggerUrl")?))?);
        py::sleep(3.0);
        ws.call("Runtime.evaluate", json!({"expression": "chrome.send('checkNow'); 1"}))?;
        py::sleep(LOOK_S);
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": GET_STATE, "awaitPromise": true, "returnByValue": true}),
        )?;
        let state = loads_or(&reply_value(&reply)?, "{}")?;
        if cookie {
            let mut params = Map::new();
            params.insert("expires".into(), json!(py::time().floor() as i64 + 86400));
            if let Some(more) = set_cookie().into_object() {
                params.extend(more);
            }
            ws.call("Network.setCookie", Value::Map(params))?;
            py::sleep(1.0);
        }
        Ok(state)
    })();
    if let Some(ws) = socket {
        ws.close();
    }
    match port {
        Some(port) => close_browser(port, &mut proc)?,
        None => bench::stop(&mut proc, profile),
    }
    state
}

/// `step(name, found, state)`.
fn step(out: &mut dyn Write, problems: &mut Vec<String>, name: &str, found: Vec<String>, state: &Value) -> Result<()> {
    let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
    let _ = writeln!(
        out,
        "{verdict}  {name}: problem {}, {} account(s)",
        py::repr(pget(state, "problem")?),
        accounts(state)?
    );
    problems.extend(found);
    Ok(())
}

/// `run(browser, work)`: both looks; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-signin-", work)?;
    let mut problems = Vec::new();
    let result = (|| -> Result<()> {
        let state = look(browser, &profile, true)?;
        let found = quiet_problems(&state)?;
        step(out, &mut problems, "quiet", found, &state)?;

        let preferences = profile.join("Default").join("Preferences");
        let current = loads(&files::read_text_py(&preferences)?)?;
        files::write_text_py(&preferences, &py::dumps(&with_list(&current, &[ACCOUNT])?))?;
        let state = look(browser, &profile, false)?;
        let found = asked_problems(&state)?;
        step(out, &mut problems, "asked", found, &state)?;
        Ok(())
    })();
    let failed = match result {
        Ok(()) => None,
        Err(e) if caught(&e, &["OSError", "RuntimeError", "ValueError", "KeyError", "TypeError"]) => {
            problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    files::rmtree(&profile);
    match failed {
        Some(e) => Err(e),
        None => Ok(problems),
    }
}

/// `main()` after the command line.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(work) {
        return ended(err, &e.into());
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => verdict(out, &problems, "MAIL SIGN-IN CHECK"),
        Err(e) => ended(err, &e),
    }
}
