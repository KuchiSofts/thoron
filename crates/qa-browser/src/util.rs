// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Small pieces the checks of this crate share: starting and ending the test browser, reading a page through
//! DevTools, and writing values the way Python wrote them.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_qa::adblock_site_switch_check::close_browser;
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http;
use thoron_qa::process::Process;
use thoron_qa::py;

/// `subprocess.Popen(args, stdout=DEVNULL, stderr=DEVNULL)`.
pub fn start(args: &[String]) -> Result<Process> {
    bench::spawn(args, false)
}

/// `str(path)`.
pub fn text(path: &Path) -> String {
    path.display().to_string()
}

/// The `finally` most checks end with: a normal exit through DevTools when its port is known, else the whole
/// process tree ended and the profile removed (`bench._stop`).
pub fn close_or_stop(port: Option<u16>, proc: &mut Process, profile: &Path) -> Result<()> {
    match port {
        Some(port) => close_browser(port, proc),
        None => {
            bench::stop(proc, profile);
            Ok(())
        }
    }
}

/// Whether `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches it (a TypeError is a
/// [`Error::Value`] here).
pub fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))
}

/// `StopIteration` of `next()` on an empty generator: its text is empty.
pub fn stop_iteration() -> Error {
    Error::Index(String::new())
}

/// `reply.get("result", {}).get("value")`: Null when there is none.
pub fn result_value(reply: &Value) -> Value {
    reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// `ws.call("Runtime.evaluate", expression=expression, returnByValue=True)`.
pub fn evaluate(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true}),
    )
}

/// `ws.call("Runtime.evaluate", expression=expression, returnByValue=True, awaitPromise=True)`.
pub fn evaluate_awaited(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )
}

/// `ws.call(...)["result"].get("value", "")`: a KeyError when the reply has no result.
pub fn value_or_empty(reply: &Value) -> Result<Value> {
    let result = reply.get("result").ok_or_else(|| Error::key("result"))?;
    Ok(result.get("value").cloned().unwrap_or_else(|| json!("")))
}

/// `json.loads(text or default)`: a text that is empty (or no text: None) reads as `default`.
pub fn loads_or(value: &Value, default: &str) -> Result<Value> {
    match value {
        Value::String(s) if !s.is_empty() => py::loads(s),
        other if py::truthy(other) => Err(Error::Value(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
        _ => py::loads(default),
    }
}

/// Python's name of the type of what `json.loads` gives.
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

/// The first page of the browser's targets, connected (`next(t for t in listing if t.get("type") == "page")`).
pub fn first_page(port: u16) -> Result<WebSocket> {
    let listing = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    let items = listing.as_array().cloned().unwrap_or_default();
    let page = items
        .iter()
        .find(|t| py::eq_of(t.get("type"), &json!("page")))
        .ok_or_else(stop_iteration)?;
    let url = page
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::new(&py::str(url))
}

/// `_open(port, url)["webSocketDebuggerUrl"]`, connected.
pub fn open_tab(port: u16, url: &str) -> Result<WebSocket> {
    let target = thoron_qa::adblock_site_switch_check::open(port, url)?;
    let address = target
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::new(&py::str(address))
}

/// `repr()` of a tuple of texts: ('a', 'b').
pub fn tuple_repr(items: &[&str]) -> String {
    let parts: Vec<String> = items.iter().map(|s| thoron_common::python::repr(s)).collect();
    if parts.len() == 1 {
        format!("({},)", parts[0])
    } else {
        format!("({})", parts.join(", "))
    }
}

/// `text[:n]`: the first `n` code points.
pub fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// `shutil.which(name)`: the program on PATH (with PATHEXT's endings on Windows), or None.
pub fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let endings: Vec<String> = if cfg!(windows) {
        let ext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        let mut endings: Vec<String> = ext.split(';').filter(|e| !e.is_empty()).map(String::from).collect();
        if endings.iter().any(|e| name.to_lowercase().ends_with(&e.to_lowercase())) {
            endings = vec![String::new()];
        }
        endings
    } else {
        vec![String::new()]
    };
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if cfg!(windows) {
        dirs.insert(0, PathBuf::from("."));
    }
    for dir in dirs {
        for ending in &endings {
            let candidate = dir.join(format!("{name}{ending}"));
            if candidate.is_file() && executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn executable(_path: &Path) -> bool {
    true
}

/// An error no `except` of the check caught: its last line of the traceback, exit code 1.
pub fn complain(err: &mut dyn Write, e: &Error) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}
