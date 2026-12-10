// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks do alike: their verdict words, the errors they catch, `Runtime.evaluate` read as they read it,
//! a page opened through DevTools, values of the page read as Python reads them, paths printed as pathlib prints
//! them, and the browser's version.

use std::io::Write;
use std::path::Path;
use std::process::Command;

use thoron_common::pyjson::{json, Map, MapKey, Value};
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

/// Whether `except (OSError, RuntimeError, ValueError, KeyError)` catches `e` (not a TypeError).
pub fn caught_key(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))
}

/// Whether `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches `e`.
pub fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_) | Error::Type(_))
}

/// An uncaught error as Python ends with it: its last line on the standard error, exit status 1.
pub fn crashed(e: &Error, err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "{}", e.line());
    1
}

/// `reply.get("result", {}).get("value")`, with Python's AttributeError where a part is not a dict.
pub fn result_value(reply: &Value) -> Result<Value> {
    py::result_value(reply)
}

/// `ws.call("Runtime.evaluate", expression=..., returnByValue=True, awaitPromise=True)`, its value: what the page
/// threw is not looked at.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    result_value(&reply)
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

/// The browser's targets (DevTools' /json/list), iterated as Python's `for t in _targets(port)` iterates them.
pub fn targets(port: u16) -> Result<Vec<Value>> {
    py::iter_of(&http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?)
}

/// `json.loads(value or default)`: a TypeError (here a ValueError) for a value that is no text.
pub fn loads_or(value: &Value, default: &str) -> Result<Value> {
    if !py::truthy(value) {
        return py::loads(default);
    }
    match value {
        Value::Str(text) => py::loads_text(text),
        other => Err(Error::Type(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
    }
}

/// Python's name of the type of what `json.loads` gives.
pub fn type_name(value: &Value) -> &'static str {
    value.type_name()
}

/// `d.get(key)` as Python runs it on what a page gave: None for a missing key, AttributeError for anything that
/// is not a dict.
pub fn pget<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    py::get_of(value, key)
}

/// `d[key]` as Python runs it on what a page gave (KeyError, or TypeError for what is not a dict).
pub fn item<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    py::index_of(value, key)
}

/// `d.get(key)` of a dict the check built itself; None for anything that is not one.
pub fn get<'a, K: MapKey + ?Sized>(value: &'a Value, key: &K) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// `d.get(key, [])` or `d.get(key) or []` as a list: the items of a list, nothing for anything else.
pub fn items(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::List(items)) => items.clone(),
        _ => Vec::new(),
    }
}

/// `str(d.get(key, ""))`.
pub fn text_of(value: Option<&Value>) -> String {
    value.map(py::str).unwrap_or_default()
}

/// An int as Python has one (`isinstance(v, int)`: True and False are ints too).
pub fn int_of(value: &Value) -> Option<i128> {
    // 128 bits hold every whole number a page's JavaScript writes as one (from 1e21 it writes an exponent)
    match value {
        Value::Bool(b) => Some(i128::from(*b)),
        Value::Int(digits) => digits.parse().ok(),
        _ => None,
    }
}

/// A number as Python compares it (None for anything else).
pub fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        n @ Value::Int(_) => n.as_f64(),
        Value::Float(x) => Some(*x),
        _ => None,
    }
}

/// A float for JSON (`round()` results and the like), as Python writes it.
pub fn float(x: f64) -> Value {
    Value::Float(x)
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
pub fn insert(map: &mut Map, key: &Value, value: Value) {
    map.insert(py::str(key).into(), value);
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
    // thoron-qa's: a UNC path keeps both its leading separators
    thoron_qa::files::py_path(Path::new(text))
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
    thoron_qa::files::read_text_py(path)
}

/// An error of an `os` call on a file (`mkdir`, `unlink` ...) as Python gives it: `[WinError 3] The system cannot
/// find the path specified: 'name'`; the UnicodeDecodeError of text that is not UTF-8.
pub fn file_error(e: &std::io::Error, path: &Path) -> Error {
    if thoron_common::python::is_decode_error(e) {
        return Error::Value(e.to_string());
    }
    thoron_qa::files::os_error(e, path)
}

/// `path.write_text(text, encoding="utf-8", newline="\n")`.
pub fn write_lf(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text).map_err(|e| thoron_qa::files::open_error(&e, path))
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
    start_server_quietly(protocol, methods, false, handler)
}

/// [`start_server`] of a server whose `handle_error()` the check silenced (`quiet`): what a handler raises ends
/// its connection without the report on stderr.
pub fn start_server_quietly(
    protocol: http::Protocol,
    methods: &'static [&'static str],
    quiet: bool,
    handler: impl Fn(&http::Request, &mut http::Responder) + Send + Sync + 'static,
) -> std::io::Result<http::Server> {
    let handling = http::Handling {
        protocol,
        methods: Some(methods),
        read_body: false,
        quiet_errors: quiet,
        ..http::Handling::default()
    };
    http::Server::start_handling(0, handling, handler)
}

/// `urllib.parse.urlsplit(path)`: the path and the query of a request's target; Err with the words of the
/// ValueError it raises (a handler then raises it: Python's server reported it and closed the connection).
pub fn split_target(target: &str) -> std::result::Result<(String, String), String> {
    thoron_common::urllib::urlsplit(target).map(|split| (split.path, split.query))
}

pub use thoron_common::urllib::query_values;
