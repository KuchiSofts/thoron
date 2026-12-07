// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-linux linux-settings-import-check` (settings' import from another browser of the Chromium
//! family on Linux, ROADMAP P3.14) that other Linux checks use: a second saved password written as a browser
//! without a keyring writes it ("v10", with openssl), a new DevTools tab, and one DevTools call on a target.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use thoron_common::pyjson::Value;
use thoron_common::sqlite::{self, Connection};

use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::http;
use crate::linux_keyring_check::SavedPassword;
use crate::py;

/// The password a browser without a keyring saved.
pub const FIXED_PASSWORD: SavedPassword<'static> = SavedPassword {
    url: "https://example.net/login",
    username: "thoron-import-fixed",
    password: "made-up-fixed-secret",
};

/// Chromium's fixed key of "v10" values on Linux (AES-128, from the password "peanuts"), in hex.
pub const V10_KEY: &str = "fd621fe5a2b402539dfa147ca9272778";

/// `_v10(plaintext)`: `plaintext` encrypted as Chromium does without a keyring: "v10", then AES-128-CBC with the
/// fixed key and an IV of 16 spaces, by openssl; an error when openssl fails.
pub fn v10(plaintext: &str) -> Result<Vec<u8>> {
    let mut child = Command::new("openssl")
        .args(["enc", "-aes-128-cbc", "-K", V10_KEY, "-iv", &"20".repeat(16)])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Error::Os("no input for openssl".into()))?;
    let input = plaintext.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let done = child.wait_with_output()?;
    let _ = writer.join();
    if !done.status.success() {
        let code = done.status.code().map(i64::from).unwrap_or(-1);
        return Err(Error::Runtime(format!(
            "Command '['openssl', 'enc', '-aes-128-cbc', '-K', '{V10_KEY}', '-iv', '{}']' returned non-zero exit \
             status {code}.",
            "20".repeat(16)
        )));
    }
    let mut out = b"v10".to_vec();
    out.extend_from_slice(&done.stdout);
    Ok(out)
}

fn db_error(e: sqlite::Error) -> Error {
    Error::Runtime(format!("sqlite3.{}", e.python_name()))
}

/// `_add_fixed_password(profile)`: a second saved password, as a browser without a keyring writes it: a copy of
/// the first row of `logins` with another site, user and value.
pub fn add_fixed_password(profile: &Path) -> Result<()> {
    add_fixed_password_with(profile, &|| v10(FIXED_PASSWORD.password))
}

/// [`add_fixed_password`] with the encrypted value made by `encrypt` (called once the first row was read).
pub fn add_fixed_password_with(profile: &Path, encrypt: &dyn Fn() -> Result<Vec<u8>>) -> Result<()> {
    let db = Connection::open(&profile.join("Default").join("Login Data"), false).map_err(db_error)?;
    let columns: Vec<String> = db
        .rows("PRAGMA table_info(logins)", &[])
        .map_err(db_error)?
        .into_iter()
        .filter_map(|row| row.get(1).and_then(|name| name.as_text()).map(str::to_string))
        .filter(|name| name != "id")
        .collect();
    let first = db
        .rows(&format!("SELECT {} FROM logins LIMIT 1", columns.join(", ")), &[])
        .map_err(db_error)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Runtime("'NoneType' object is not iterable".into()))?;
    let encrypted = encrypt()?;
    let row: Vec<sqlite::Value> = columns
        .iter()
        .zip(first)
        .map(|(column, value)| match column.as_str() {
            "origin_url" | "action_url" => FIXED_PASSWORD.url.into(),
            "signon_realm" => "https://example.net/".into(),
            "username_value" => FIXED_PASSWORD.username.into(),
            "password_value" => encrypted.clone().into(),
            _ => value,
        })
        .collect();
    let places = vec!["?"; row.len()].join(", ");
    db.run(
        &format!(
            "INSERT INTO logins ({}) VALUES ({places})",
            columns[..row.len()].join(", ")
        ),
        &row,
    )
    .map_err(db_error)?;
    Ok(())
}

/// `_page(browser, url)`: `url` opened as written in a new tab of the browser with DevTools on `port`; the new
/// target's description, 4 s later.
pub fn page(port: u16, url: &str) -> Result<Value> {
    let target = http::put_json(&format!("http://127.0.0.1:{port}/json/new?{url}"), 10.0)?;
    py::sleep(4.0);
    Ok(target)
}

/// `_call(target, method, wait, **params)`: one DevTools call on `target`, waited for up to `wait` seconds (the
/// check's default is 30); its result.
pub fn call(target: &Value, method: &str, wait: f64, params: Value) -> Result<Value> {
    let url = target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    let mut ws = WebSocket::with_timeout(&url, wait)?;
    let result = ws.call(method, params);
    ws.close();
    result
}
