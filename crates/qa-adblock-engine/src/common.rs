// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks of this crate write the same way each: the browser's DevTools tabs and evaluations, the
//! per-site switch and the warm-up page, the end of a run, the local server's view of a request, the lists file
//! read line by line, and the way a run ends when Python would end it (`raise SystemExit(text)`, an error that
//! nothing catches).

use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::{json, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use thoron_qa::http::Request;

/// How a check stops early: `raise SystemExit(text)`, or an error that nothing catches.
#[derive(Debug, PartialEq)]
pub enum Stop {
    Exit(String),
    Error(Error),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Error(e)
    }
}

impl From<std::io::Error> for Stop {
    fn from(e: std::io::Error) -> Stop {
        Stop::Error(e.into())
    }
}

/// What Python writes when a check stops early, and its exit code: the text of `SystemExit`, or the error's
/// class and text (the last line of the traceback).
pub fn ended(err: &mut dyn Write, stop: Stop) -> u8 {
    match stop {
        Stop::Exit(text) => {
            let _ = writeln!(err, "{text}");
        }
        Stop::Error(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
        }
    }
    1
}

/// Whether `except (OSError, RuntimeError, ValueError)` catches it.
pub fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_))
}

/// Whether `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches it (a TypeError is a
/// ValueError here: thoron-qa has no class of its own for it).
pub fn caught_all(e: &Error) -> bool {
    caught(e) || matches!(e, Error::Key(_))
}

/// `target["webSocketDebuggerUrl"]`.
pub fn ws_url(target: &Value) -> Result<String> {
    target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))
}

/// `WebSocket(target["webSocketDebuggerUrl"])`.
pub fn connect(target: &Value) -> Result<WebSocket> {
    WebSocket::new(&ws_url(target)?)
}

/// `WebSocket(_open(port, url)["webSocketDebuggerUrl"])`: `url` in a new tab, connected.
pub fn open_tab(port: u16, url: &str) -> Result<WebSocket> {
    connect(&open(port, url)?)
}

/// The Settings page's own call that allows ads on `name`.
pub fn allow_call(name: &str) -> String {
    let allow = json!([name, "", "ads", "allow", false]);
    format!("chrome.send('setCategoryPermissionForPattern', {})", py::dumps(&allow))
}

/// Ads allowed on each of `names` the way the Settings page does it (the per-site switch).
pub fn allow_ads(port: u16, names: &[String]) -> Result<()> {
    let target = open(port, "chrome://settings/content/ads")?;
    py::sleep(3.0);
    let mut ws = connect(&target)?;
    let called = (|| -> Result<()> {
        for name in names {
            ws.call("Runtime.evaluate", json!({"expression": allow_call(name)}))?;
        }
        Ok(())
    })();
    ws.close();
    called?;
    py::sleep(1.0);
    Ok(())
}

/// The engine loads when the first page asks for it: one page goes by first.
pub fn warm_up(port: u16, server_port: u16) -> Result<()> {
    open(port, &format!("http://127.0.0.1:{server_port}/warm.html"))?;
    py::sleep(4.0);
    Ok(())
}

/// `Runtime.evaluate` of `expression` (by value, a promise awaited): its value, None when it has none.
pub fn eval_value(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    Ok(value_of(&reply))
}

/// `reply.get("result", {}).get("value")`.
pub fn value_of(reply: &Value) -> Value {
    reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// As [`eval_value`], and a RuntimeError with the page's text when the page throws.
pub fn eval_checked(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    if let Some(details) = reply.get("exceptionDetails") {
        let text = details
            .get("text")
            .map(py::str)
            .unwrap_or_else(|| "the page threw".into());
        return Err(Error::Runtime(text));
    }
    Ok(value_of(&reply))
}

/// The name Python gives a value's type.
pub fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(n) if n.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// `json.loads(value or default)`: the page's JSON text read, `default` when it gave nothing.
pub fn loads_or(value: &Value, default: &str) -> Result<Value> {
    if !py::truthy(value) {
        return py::loads(default);
    }
    match value {
        Value::String(text) => py::loads(text),
        other => Err(Error::Value(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
    }
}

/// The end of a run, as each check's `finally` has it: a normal exit through DevTools when it started, its whole
/// tree ended otherwise; then the throwaway profile removed.
pub fn finish(port: Option<u16>, proc: &mut Process, profile: &Path) -> Result<()> {
    match port {
        Some(port) => close_browser(port, proc)?,
        None => bench::stop(proc, profile),
    }
    files::rmtree(profile);
    Ok(())
}

/// `tempfile.mkdtemp(prefix=prefix, dir=work)`.
pub fn mkdtemp(prefix: &str, work: &Path) -> Result<PathBuf> {
    Ok(files::mkdtemp(prefix, work)?)
}

/// `(self.headers.get("Host") or "").split(":")[0]`.
pub fn host_of(request: &Request) -> String {
    let host = request.header("Host").unwrap_or("");
    host.split(':').next().unwrap_or("").to_string()
}

/// `int(self.headers.get("Content-Length") or 0)`.
pub fn content_length(request: &Request) -> i64 {
    request
        .header("Content-Length")
        .filter(|v| !v.is_empty())
        .and_then(py::int)
        .unwrap_or(0)
}

/// What a page posted: `json.loads(body.decode("utf-8"))`, None when it is not JSON.
pub fn posted_json(request: &Request) -> Option<Value> {
    let text = std::str::from_utf8(&request.body).ok()?;
    py::loads(text).ok()
}

/// `urllib.parse.urlsplit(target)`: the path and the query of a request's target or of a whole address (its
/// scheme and host left out).
pub fn urlsplit(target: &str) -> (String, String) {
    let mut rest = target;
    if let Some(i) = rest.find(':') {
        let scheme = &rest[..i];
        let first = scheme.bytes().next();
        if first.is_some_and(|b| b.is_ascii_alphabetic())
            && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        {
            rest = &rest[i + 1..];
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        rest = &after[after.find(['/', '?', '#']).unwrap_or(after.len())..];
    }
    let without_fragment = rest.split('#').next().unwrap_or("");
    match without_fragment.split_once('?') {
        Some((path, query)) => (path.to_string(), query.to_string()),
        None => (without_fragment.to_string(), String::new()),
    }
}

/// `urllib.parse.unquote_plus(text)`.
pub fn unquote_plus(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() && bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit() => {
                let hex = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(bytes[i + 1]) * 16 + hex(bytes[i + 2]));
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `urllib.parse.parse_qs(query).get(key, [default])[0]`: the first value of `key`, blank values left out.
pub fn query_value(query: &str, key: &str) -> Option<String> {
    for part in query.split('&') {
        if part.is_empty() {
            continue;
        }
        let (name, value) = match part.split_once('=') {
            Some((name, value)) => (name, value),
            None => continue,
        };
        if value.is_empty() {
            continue;
        }
        if unquote_plus(name) == key {
            return Some(unquote_plus(value));
        }
    }
    None
}

/// A pattern that must match a whole text (`re.fullmatch`).
pub fn full(pattern: &str) -> Regex {
    Regex::new(&format!("^(?:{pattern})$")).expect("a valid pattern")
}

/// The lines of the lists, each stripped (`line.strip() for line in text.splitlines()`).
pub fn lines(text: &str) -> Vec<&str> {
    py::splitlines(text).into_iter().map(py::strip).collect()
}

/// `str(path)` as Python's pathlib writes it: with the system's own separators.
pub fn py_path(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    }
}

/// The bundled lists next to the browser, unless `--lists` names a file.
pub fn lists_file(lists: Option<&Path>, browser: &Path) -> PathBuf {
    match lists {
        Some(path) => path.to_path_buf(),
        None => browser
            .parent()
            .unwrap_or(Path::new(""))
            .join("thoron_adblock_lists.txt"),
    }
}

/// `path.read_text(encoding="utf-8")`.
pub fn read_text(path: &Path) -> Result<String> {
    files::read_text(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::InvalidData {
            Error::Value(format!("'utf-8' codec can't decode the file: {e}"))
        } else {
            e.into()
        }
    })
}

/// "PASS" or "FAIL" for what was found.
pub fn verdict(found: &[String]) -> &'static str {
    if found.is_empty() {
        "PASS"
    } else {
        "FAIL"
    }
}

/// The last line of a check that counts its problems: `<NAME> CHECK: PASSED` or `... FAILED (n problem(s))`.
pub fn summary(name: &str, problems: &[String]) -> String {
    if problems.is_empty() {
        format!("{name} CHECK: PASSED")
    } else {
        format!("{name} CHECK: FAILED ({} problem(s))", problems.len())
    }
}

/// `json.dumps(text)` of a text.
pub fn quoted(text: &str) -> String {
    py::dumps(&Value::String(text.to_string()))
}

/// `repr(text)` of a text.
pub fn repr(text: &str) -> String {
    thoron_common::python::repr(text)
}

/// A dict of texts (`{name: value, ...}`) as a JSON object, in order.
pub fn object(pairs: &[(&str, Value)]) -> Value {
    Value::Object(pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect())
}

/// `d.get(key)` of a value that may not be an object (None then).
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|m| m.get(key))
}

/// `d.get(key) or {}` as an object (a missing or false value gives an empty one).
pub fn get_object(value: &Value, key: &str) -> Value {
    match get(value, key) {
        Some(v) if py::truthy(v) => v.clone(),
        _ => json!({}),
    }
}

/// `d.get(key, "")` as a text: the value as it is when it is a text.
pub fn get_text(value: &Value, key: &str) -> String {
    match get(value, key) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => py::str(other),
        None => String::new(),
    }
}

/// The items of a list (none for anything else).
pub fn items(value: &Value) -> Vec<Value> {
    value.as_array().cloned().unwrap_or_default()
}

/// `item in container`: an item of a list, a piece of a text, a key of an object.
pub fn contains_value(container: &Value, item: &Value) -> bool {
    match (container, item) {
        (Value::Array(list), _) => py::contains(list, item),
        (Value::String(text), Value::String(piece)) => text.contains(piece.as_str()),
        (Value::Object(map), Value::String(key)) => map.contains_key(key),
        _ => false,
    }
}

/// `set(a) == set(b)`.
pub fn same_set(a: &[Value], b: &[Value]) -> bool {
    a.iter().all(|x| py::contains(b, x)) && b.iter().all(|x| py::contains(a, x))
}

/// The values without repeats, in their first order (`set()`, sorted afterwards where it is shown).
pub fn unique(values: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for value in values {
        if !py::contains(&out, value) {
            out.push(value.clone());
        }
    }
    out
}

/// `sorted(values)` of texts, as a list.
pub fn sorted(values: &[Value]) -> Value {
    let mut out = values.to_vec();
    out.sort_by_key(py::str);
    Value::Array(out)
}
