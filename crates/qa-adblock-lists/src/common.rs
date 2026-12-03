// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks do alike: their verdict words, the errors they catch, `Runtime.evaluate` read as they read it,
//! a page opened through DevTools, values of the page read as Python reads them, paths printed as pathlib prints
//! them, and the browser's version.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use serde_json::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::open;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{http, process, py};

/// "PASS" when nothing was found, else "FAIL".
pub fn verdict(found: &[String]) -> &'static str {
    if found.is_empty() {
        "PASS"
    } else {
        "FAIL"
    }
}

/// The steps of a run: each one's line printed as it ends, its problems kept.
pub struct Steps<'a> {
    pub out: &'a mut dyn Write,
    pub problems: Vec<String>,
}

impl<'a> Steps<'a> {
    pub fn new(out: &'a mut dyn Write) -> Steps<'a> {
        Steps {
            out,
            problems: Vec::new(),
        }
    }

    /// `report(step, found, seen)`: `PASS  step: seen` (or FAIL), and the problems found kept.
    pub fn report(&mut self, step: &str, found: Vec<String>, seen: &str) {
        let _ = writeln!(self.out, "{}  {step}: {seen}", verdict(&found));
        self.problems.extend(found);
    }

    /// A line of its own.
    pub fn say(&mut self, line: &str) {
        let _ = writeln!(self.out, "{line}");
    }
}

/// The end of a check's `main()`: each problem, then `<NAME>: PASSED` or `<NAME>: FAILED (n problem(s))`; the
/// exit status.
pub fn finish(out: &mut dyn Write, problems: &[String], name: &str) -> u8 {
    for problem in problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "{name}: PASSED");
        0
    } else {
        let _ = writeln!(out, "{name}: FAILED ({} problem(s))", problems.len());
        1
    }
}

/// `work.mkdir(parents=True, exist_ok=True)`.
pub fn make_work(work: &Path) -> Result<()> {
    std::fs::create_dir_all(work).map_err(|e| file_error(&e, work))
}

/// `tempfile.mkdtemp(prefix=prefix, dir=work)`.
pub fn mkdtemp(prefix: &str, work: &Path) -> Result<std::path::PathBuf> {
    thoron_qa::files::mkdtemp(prefix, work).map_err(Error::from)
}

/// The end of a run in `finally`: the browser closed through DevTools once it had a port, else ended when it
/// still runs; its profile removed.
pub fn close_run(port: Option<u16>, proc: &mut thoron_qa::process::Process, profile: &Path) -> Result<()> {
    match port {
        Some(port) => thoron_qa::adblock_site_switch_check::close_browser(port, proc)?,
        None => {
            if proc.poll().is_none() {
                thoron_qa::bench::stop(proc, profile);
            }
        }
    }
    thoron_qa::files::rmtree(profile);
    Ok(())
}

/// Whether `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches `e` (a TypeError is a
/// ValueError here).
pub fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))
}

/// An uncaught error as Python ends with it: its last line on the standard error, exit status 1.
pub fn crashed(e: &Error, err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}

/// `reply.get("result", {}).get("value")`.
pub fn result_value(reply: &Value) -> Value {
    reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// `ws.call("Runtime.evaluate", expression=..., returnByValue=True, awaitPromise=True)`, its value: what the page
/// threw is not looked at.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    Ok(result_value(&reply))
}

/// `target["webSocketDebuggerUrl"]`.
pub fn ws_url(target: &Value) -> Result<String> {
    target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))
}

/// `WebSocket(_open(port, url)["webSocketDebuggerUrl"])`.
pub fn connect(port: u16, url: &str) -> Result<WebSocket> {
    WebSocket::new(&ws_url(&open(port, url)?)?)
}

/// `target["id"]` as text.
pub fn target_id(target: &Value) -> Result<String> {
    target.get("id").map(py::str).ok_or_else(|| Error::key("id"))
}

/// The tab `id` brought to the front (DevTools' /json/activate).
pub fn activate(port: u16, id: &str) -> Result<()> {
    http::get(&format!("http://127.0.0.1:{port}/json/activate/{id}"), 10.0).map(|_| ())
}

/// The browser's targets (DevTools' /json/list).
pub fn targets(port: u16) -> Result<Vec<Value>> {
    match http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)? {
        Value::Array(items) => Ok(items),
        other => Ok(vec![other]),
    }
}

/// `json.loads(value or default)`: a TypeError (here a ValueError) for a value that is no text.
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

/// `d.get(key)` of a dict; None for anything that is not one.
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// `d.get(key, [])` or `d.get(key) or []` as a list: the items of a list, nothing for anything else.
pub fn items(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    }
}

/// `str(d.get(key, ""))`.
pub fn text_of(value: Option<&Value>) -> String {
    value.map(py::str).unwrap_or_default()
}

/// An int as Python has one (`isinstance(v, int)`: True and False are ints too).
pub fn int_of(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) if !n.is_f64() => n.as_i64(),
        _ => None,
    }
}

/// A number as Python compares it (None for anything else).
pub fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// A float for JSON (`round()` results and the like), as Python writes it.
pub fn float(x: f64) -> Value {
    serde_json::Number::from_f64(x)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

/// `repr()` of a list of texts.
pub fn repr_list(items: &[String]) -> String {
    thoron_common::python::list(items)
}

/// `repr()` of a list of booleans.
pub fn repr_bools(items: &[bool]) -> String {
    let words: Vec<&str> = items.iter().map(|b| if *b { "True" } else { "False" }).collect();
    format!("[{}]", words.join(", "))
}

/// `repr()` of a list of ints.
pub fn repr_ints(items: &[i64]) -> String {
    let words: Vec<String> = items.iter().map(|n| n.to_string()).collect();
    format!("[{}]", words.join(", "))
}

/// A dict of `{key: value}` built in order, as Python's dict comprehension builds one (a key given again keeps
/// its place and takes the new value).
pub fn insert(map: &mut Map<String, Value>, key: &Value, value: Value) {
    map.insert(py::str(key), value);
}

/// `values[:limit or None]`: the first `limit` (from the end when negative), all for 0.
pub fn first<T: Clone>(values: &[T], limit: i64) -> Vec<T> {
    let n = values.len() as i64;
    let end = match limit {
        0 => n,
        l if l < 0 => (n + l).max(0),
        l => l.min(n),
    };
    values[..end as usize].to_vec()
}

/// `str(pathlib.Path(text))`: the separators made this system's, empty and `.` parts left out.
pub fn pure_path(text: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.to_string()
    };
    // a drive (C:) and a root (\) stay as they are
    let (drive, rest) = if cfg!(windows) && text.len() >= 2 && text.as_bytes()[1] == b':' {
        text.split_at(2)
    } else {
        ("", text.as_str())
    };
    let root = if rest.starts_with(sep) {
        sep.to_string()
    } else {
        String::new()
    };
    let parts: Vec<&str> = rest.split(sep).filter(|p| !p.is_empty() && *p != ".").collect();
    let out = format!("{drive}{root}{}", parts.join(&sep.to_string()));
    if out.is_empty() {
        ".".into()
    } else {
        out
    }
}

/// `str(pathlib.Path(base) / name)`.
pub fn join(base: &str, name: &str) -> String {
    let base = pure_path(base);
    if base == "." {
        name.to_string()
    } else if base.ends_with(['\\', '/']) || (cfg!(windows) && base.len() == 2 && base.ends_with(':')) {
        format!("{base}{name}")
    } else {
        format!("{base}{}{name}", if cfg!(windows) { '\\' } else { '/' })
    }
}

/// `pathlib.Path(text).name`: the last part.
pub fn name_of(text: &str) -> String {
    let pure = pure_path(text);
    let pure = if cfg!(windows) && pure.len() >= 2 && pure.as_bytes()[1] == b':' {
        &pure[2..]
    } else {
        &pure[..]
    };
    pure.rsplit(['\\', '/'])
        .next()
        .filter(|n| *n != ".")
        .unwrap_or("")
        .to_string()
}

/// `subprocess.run([browser, "--version"], capture_output=True, text=True, timeout=30).stdout.strip()`, "" when it
/// cannot be run.
pub fn browser_version(browser: &Path) -> String {
    match process::run(Command::new(browser).arg("--version"), Some(30.0)) {
        Ok(out) => py::strip(&out.text()).to_string(),
        Err(_) => String::new(),
    }
}

/// `path.read_text(encoding="utf-8")`, with the errors Python gives.
pub fn read_text(path: &Path) -> Result<String> {
    thoron_qa::files::read_text(path).map_err(|e| file_error(&e, path))
}

/// An error of a file as Python's `open()` gives it: `[Errno 2] No such file or directory: 'name'`.
pub fn file_error(e: &std::io::Error, path: &Path) -> Error {
    let name = thoron_common::python::repr(&path.display().to_string());
    match e.kind() {
        std::io::ErrorKind::NotFound => Error::Os(format!("[Errno 2] No such file or directory: {name}")),
        std::io::ErrorKind::PermissionDenied => Error::Os(format!("[Errno 13] Permission denied: {name}")),
        std::io::ErrorKind::InvalidData => Error::Value(format!("'utf-8' codec can't decode {name}: {e}")),
        _ => Error::from(std::io::Error::new(e.kind(), e.to_string())),
    }
}

/// `path.write_text(text, encoding="utf-8", newline="\n")`.
pub fn write_lf(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).map_err(|e| file_error(&e, path))
}

/// `path.parent.mkdir(parents=True, exist_ok=True)`.
pub fn make_parent(path: &Path) -> Result<()> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            std::fs::create_dir_all(parent).map_err(|e| file_error(&e, parent))
        }
        _ => Ok(()),
    }
}

/// The checks' local server: 127.0.0.1 and a free port, answering in `protocol`; `handler` answers each request
/// whose method is one of `methods` (any other gets Python's 501). The body is left to the handler, as a Python
/// handler reads `rfile` itself ([`http::Responder::read_body`]).
pub fn start_server(
    protocol: http::Protocol,
    methods: &'static [&'static str],
    handler: impl Fn(&http::Request, &mut http::Responder) + Send + Sync + 'static,
) -> std::io::Result<http::Server> {
    let handling = http::Handling {
        protocol,
        methods: Some(methods),
        read_body: false,
    };
    http::Server::start_handling(0, handling, handler)
}

/// `urllib.parse.urlsplit(path)`: the path and the query of a request's target.
pub fn split_target(target: &str) -> (&str, &str) {
    let target = target.split('#').next().unwrap_or("");
    target.split_once('?').unwrap_or((target, ""))
}

/// `urllib.parse.parse_qs(query).get(name)`: every value of `name`, in order (empty values left out).
pub fn query_values(query: &str, name: &str) -> Vec<String> {
    query
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (!value.is_empty() && py::unquote_plus(key) == name).then(|| py::unquote_plus(value))
        })
        .collect()
}
