// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks of this group share: the helpers they import from checks of other groups (`ad_host` of
//! tools/qa/adblock_earlyhints_check.py, `split_lists` of tools/qa/adblock_update_check.py, ported here under
//! the same names until they are in thoron-qa), their `_eval` and DevTools steps, their command line, and
//! Python's ways of printing what they saw.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};

use thoron_qa::adblock_cosmetic_check::NOT_FOR_REPORTS;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, http, py};

/// The line that starts each list in the bundled lists file.
pub const MARKER: &str = "! thoron-list: ";

fn host_rule() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^$").expect("the host rule pattern"))
}

/// adblock_earlyhints_check.ad_host: the first rule of EasyList that blocks a whole host and nothing more.
pub fn ad_host(lists_text: &str) -> Option<String> {
    let mut current = String::new();
    for line in py::splitlines(lists_text).into_iter().map(py::strip) {
        if let Some(rest) = line.strip_prefix(MARKER) {
            current = py::strip(rest).to_string();
        } else if current == "easylist" {
            if let Some(m) = host_rule().captures(line) {
                let host = &m[1];
                if !NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
                    return Some(host.to_string());
                }
            }
        }
    }
    None
}

/// `text.splitlines(keepends=True)`.
pub fn splitlines_keepends(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '\r' => {
                if let Some((_, '\n')) = chars.peek() {
                    chars.next();
                    i + 2
                } else {
                    i + 1
                }
            }
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                i + c.len_utf8()
            }
            _ => continue,
        };
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// adblock_update_check.split_lists: the bundled lists file, by list id (its "! thoron-list: <id>" lines), in
/// the order they come.
pub fn split_lists(text: &str) -> Vec<(String, String)> {
    let mut lists: Vec<(String, String)> = Vec::new();
    let mut current: Option<usize> = None;
    for line in splitlines_keepends(text) {
        if let Some(rest) = line.strip_prefix(MARKER) {
            let id = py::strip(rest).to_string();
            current = Some(match lists.iter().position(|(k, _)| *k == id) {
                Some(i) => {
                    lists[i].1.clear();
                    i
                }
                None => {
                    lists.push((id, String::new()));
                    lists.len() - 1
                }
            });
        } else if let Some(i) = current {
            lists[i].1.push_str(line);
        }
    }
    lists
}

/// `d.get(key)` of the lists as [`split_lists`] gives them.
pub fn list_of<'a>(lists: &'a [(String, String)], id: &str) -> Option<&'a str> {
    lists.iter().find(|(k, _)| k == id).map(|(_, v)| v.as_str())
}

/// Whether `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches it (a TypeError is a
/// [`Error::Value`] here).
pub fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))
}

/// `(self.headers.get("Host") or "").split(":")[0]`: the name the request was sent to.
pub fn host_name(request: &http::Request) -> String {
    request
        .header("Host")
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_string()
}

/// `self.path.split("?")[0]`.
pub fn path_only(request: &http::Request) -> &str {
    request.path.split('?').next().unwrap_or("")
}

/// The usual answer of the checks' handlers: 200, its type, its length, then the body; `no_store` adds
/// "Cache-Control: no-store", `extra` more headers after it.
pub fn send(reply: &mut http::Responder, status: u16, kind: &str, body: &[u8], no_store: bool, extra: &[(&str, &str)]) {
    reply.send_response(status);
    reply.send_header("Content-Type", kind);
    reply.send_header("Content-Length", &body.len().to_string());
    if no_store {
        reply.send_header("Cache-Control", "no-store");
    }
    for (name, value) in extra {
        reply.send_header(name, value);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

/// "PASS" when nothing was found, else "FAIL".
pub fn verdict(found: &[String]) -> &'static str {
    if found.is_empty() {
        "PASS"
    } else {
        "FAIL"
    }
}

/// The problems of a run and what it prints, as the checks' `report()` writes them.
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

    /// `print(text)`.
    pub fn print(&mut self, text: &str) {
        let _ = writeln!(self.out, "{text}");
    }

    /// `report(step, found, seen)`: "PASS  step: seen" (or FAIL), and the problems kept.
    pub fn report(&mut self, step: &str, found: Vec<String>, seen: &str) {
        let _ = writeln!(self.out, "{}  {step}: {seen}", verdict(&found));
        self.problems.extend(found);
    }
}

/// The end of every check's `main()`: each problem, then "<NAME> CHECK: PASSED" or "... FAILED (n problem(s))";
/// the exit code.
pub fn finish(out: &mut dyn Write, name: &str, problems: &[String]) -> u8 {
    for problem in problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "{name} CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "{name} CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}

/// What escaped a Python check's `main()`: its traceback's last line on the standard error, exit code 1.
pub fn crashed(err: &mut dyn Write, e: &Error) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}

/// Text written as Python's `print` writes it: on Windows every line ends in CRLF, also in a pipe or a file.
pub struct PythonLines<W: Write>(pub W);

impl<W: Write> Write for PythonLines<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !cfg!(windows) {
            return self.0.write(buf);
        }
        let mut start = 0;
        for (i, byte) in buf.iter().enumerate() {
            if *byte == b'\n' {
                self.0.write_all(&buf[start..i])?;
                self.0.write_all(b"\r\n")?;
                start = i + 1;
            }
        }
        self.0.write_all(&buf[start..])?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// The command line every check takes: `--browser`, `--work` and, for some, `--lists`.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub lists: Option<PathBuf>,
}

impl Options {
    /// `a.lists or a.browser.parent / "thoron_adblock_lists.txt"`.
    pub fn lists_file(&self) -> PathBuf {
        match &self.lists {
            Some(path) => path.clone(),
            None => self
                .browser
                .parent()
                .unwrap_or(Path::new(""))
                .join("thoron_adblock_lists.txt"),
        }
    }

    /// The lists file's text, read as Python reads it.
    pub fn read_lists(&self) -> Result<String> {
        let path = self.lists_file();
        files::read_text(&path).map_err(|e| file_error(&e, &path))
    }

    /// `a.work.mkdir(parents=True, exist_ok=True)`.
    pub fn make_work(&self) -> Result<()> {
        std::fs::create_dir_all(&self.work).map_err(|e| file_error(&e, &self.work))
    }

    /// `a.browser.resolve()`.
    pub fn browser_resolved(&self) -> PathBuf {
        thoron_common::paths::resolve(&self.browser)
    }
}

/// An error of a file as Python names it: `[WinError 2] The system cannot find the file specified: 'x'`.
pub fn file_error(e: &std::io::Error, path: &Path) -> Error {
    if e.kind() == std::io::ErrorKind::InvalidData {
        return Error::Value(format!("'utf-8' codec can't decode {}: {e}", py_path(path)));
    }
    let base = Error::from(std::io::Error::new(e.kind(), thoron_qa::error::os_text(e)));
    let text = format!(
        "{}: {}",
        thoron_qa::error::os_text(e),
        thoron_common::python::repr(&py_path(path))
    );
    match base {
        Error::Connection(_) => Error::Connection(text),
        Error::Timeout(_) => Error::Timeout(text),
        _ => Error::Os(text),
    }
}

/// `str(path)` as pathlib writes it: on Windows with `\` between the parts, without empty and `.` parts or a
/// trailing separator.
pub fn py_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.into_owned()
    };
    if text.is_empty() {
        return ".".into();
    }
    // a drive ("C:") and the separators the path starts with are kept as they are
    let (drive, rest) = if cfg!(windows) && text.len() >= 2 && text.as_bytes()[1] == b':' {
        text.split_at(2)
    } else {
        text.split_at(0)
    };
    let leading = rest.len() - rest.trim_start_matches(sep).len();
    let root = match leading {
        0 => String::new(),
        2 => format!("{sep}{sep}"),
        _ => sep.to_string(),
    };
    let parts: Vec<&str> = rest
        .split(sep)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = format!("{drive}{root}{}", parts.join(&sep.to_string()));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// `x[:n]` of a text: its first `n` characters.
pub fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Python's name of a value's type, as a TypeError names it.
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

/// `json.loads(value or default)`: the page's JSON text read, `default` when it gave nothing (a TypeError, as
/// [`Error::Value`], when it gave something that is not text).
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

/// `json.loads(value)`: the page's JSON text read (a TypeError, as [`Error::Value`], when it gave no text).
pub fn loads(value: &Value) -> Result<Value> {
    match value {
        Value::String(text) => py::loads(text),
        other => Err(Error::Value(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
    }
}

/// What the page gave as a dict the check adds to (`seen["font"] = ...`): a TypeError (as [`Error::Value`])
/// when it is something else.
pub fn dict(value: Value) -> Result<Map<String, Value>> {
    match value {
        Value::Object(map) => Ok(map),
        other => Err(Error::Value(format!(
            "'{}' object does not support item assignment",
            type_name(&other)
        ))),
    }
}

/// `value[key]` of what `json.loads` gave: [`Error::Key`] when it is missing, a TypeError (as [`Error::Value`])
/// when the value is no dict.
pub fn item<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    match value {
        Value::Object(map) => map.get(key).ok_or_else(|| Error::key(key)),
        other => Err(Error::Value(format!(
            "{} indices must be integers or slices, not str",
            type_name(other)
        ))),
    }
}

/// `d.get(key)` of a value that may be no dict (None then).
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// `d.get(key, "")` as text: the text, or "" when it is missing (`str()` of anything else).
pub fn text_of(value: &Value, key: &str) -> String {
    match get(value, key) {
        Some(Value::String(s)) => s.clone(),
        Some(other) => py::str(other),
        None => String::new(),
    }
}

/// `needle in haystack` for what the page gave: a list's item, a text's part, a dict's key.
pub fn is_in(needle: &str, haystack: &Value) -> bool {
    match haystack {
        Value::Array(items) => items.iter().any(|item| item.as_str() == Some(needle)),
        Value::String(text) => text.contains(needle),
        Value::Object(map) => map.contains_key(needle),
        _ => false,
    }
}

/// `repr()` of a tuple of values.
pub fn tuple(items: &[&Value]) -> String {
    let parts: Vec<String> = items.iter().map(|item| py::repr(item)).collect();
    if parts.len() == 1 {
        format!("({},)", parts[0])
    } else {
        format!("({})", parts.join(", "))
    }
}

/// `repr()` of a list whose items are already written out.
pub fn list(parts: &[String]) -> String {
    format!("[{}]", parts.join(", "))
}

/// `repr()` of a list of texts.
pub fn str_list(items: &[String]) -> String {
    thoron_common::python::list(items)
}

/// `str()` of a bool.
pub fn py_bool(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// `a is b` for what `json.loads` gave: the same bool, both None, or the same small int (Python keeps one of
/// each from -5 to 256).
pub fn is_same(a: Option<&Value>, b: Option<&Value>) -> bool {
    match (a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null)) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => match (x.as_i64(), y.as_i64()) {
            (Some(x), Some(y)) => x == y && (-5..=256).contains(&x),
            _ => false,
        },
        _ => false,
    }
}

/// The number of a value Python counts as a number (`isinstance(x, (int, float))`, bools among them).
pub fn number(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// `ws.call("Runtime.evaluate", expression=..., returnByValue=True[, awaitPromise=True])`: the whole reply.
pub fn evaluate(ws: &mut WebSocket, expression: &str, await_promise: bool) -> Result<Value> {
    let params = if await_promise {
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true})
    } else {
        json!({"expression": expression, "returnByValue": true})
    };
    ws.call("Runtime.evaluate", params)
}

/// `reply.get("result", {}).get("value")`.
pub fn value_of(reply: &Value) -> Value {
    reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// The checks' `_eval`: `expression` evaluated in the page (promises awaited), its value; what the page threw
/// is not looked at.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    Ok(value_of(&evaluate(ws, expression, true)?))
}

/// The checks' `_eval` that raises: a RuntimeError with the page's own text when it threw.
pub fn eval_checked(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = evaluate(ws, expression, true)?;
    if let Some(details) = reply.get("exceptionDetails") {
        let text = get(details, "text")
            .map(py::str)
            .unwrap_or_else(|| "the page threw".to_string());
        return Err(Error::Runtime(text));
    }
    Ok(value_of(&reply))
}

/// `target["webSocketDebuggerUrl"]`.
pub fn ws_url(target: &Value) -> Result<String> {
    item(target, "webSocketDebuggerUrl").map(py::str)
}

/// `WebSocket(target["webSocketDebuggerUrl"])`.
pub fn connect(target: &Value) -> Result<WebSocket> {
    WebSocket::new(&ws_url(target)?)
}

/// `WebSocket(_open(port, url)["webSocketDebuggerUrl"])`.
pub fn open_ws(port: u16, url: &str) -> Result<WebSocket> {
    connect(&thoron_qa::adblock_site_switch_check::open(port, url)?)
}

/// `urllib.request.urlopen(f"http://127.0.0.1:{port}/json/activate/{id}", timeout=10).read()`.
pub fn activate(port: u16, target: &Value) -> Result<()> {
    let id = py::str(item(target, "id")?);
    http::get(&format!("http://127.0.0.1:{port}/json/activate/{id}"), 10.0).map(|_| ())
}

/// `json.loads(urlopen(f"http://127.0.0.1:{port}/json/list").read())`: the browser's targets.
pub fn targets(port: u16) -> Result<Vec<Value>> {
    let listing = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    match listing {
        Value::Array(items) => Ok(items),
        other => Err(Error::Value(format!("'{}' object is not iterable", type_name(&other)))),
    }
}

/// The middle of an element's box as the checks read it (`box["x"] + box["width"] / 2`, and so on).
pub fn middle(rect: &Value, dx: Option<f64>) -> Result<(f64, f64)> {
    let num = |key: &str| -> Result<f64> {
        let value = item(rect, key)?;
        number(Some(value)).ok_or_else(|| {
            Error::Value(format!(
                "unsupported operand type(s) for /: '{}' and 'int'",
                type_name(value)
            ))
        })
    };
    let x = match dx {
        Some(dx) => num("x")? + dx,
        None => num("x")? + num("width")? / 2.0,
    };
    Ok((x, num("y")? + num("height")? / 2.0))
}

/// A mouse click on (x, y) of the page: moved, pressed, released, a pause after each.
pub fn click_at(ws: &mut WebSocket, x: f64, y: f64, pause: f64) -> Result<()> {
    for kind in ["mouseMoved", "mousePressed", "mouseReleased"] {
        ws.call(
            "Input.dispatchMouseEvent",
            json!({"type": kind, "x": x, "y": y, "button": "left", "clickCount": 1}),
        )?;
        py::sleep(pause);
    }
    Ok(())
}

/// Closes a connection that may not have been opened.
pub fn close(ws: Option<WebSocket>) {
    if let Some(ws) = ws {
        ws.close();
    }
}

/// Whether `name` matches `pattern` as `Path.glob` matches a file name (`*` any text; any case on Windows).
pub fn glob_match(pattern: &str, name: &str) -> bool {
    let (pattern, name) = if cfg!(windows) {
        (pattern.to_lowercase(), name.to_lowercase())
    } else {
        (pattern.to_string(), name.to_string())
    };
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    true
}

/// `[f for f in folder.glob(pattern) if not f.name.endswith(".crdownload")]`, in the folder's order.
pub fn saved_files(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            (glob_match(pattern, &name) && !name.ends_with(".crdownload")).then(|| entry.path())
        })
        .collect()
}

/// `path.read_text(encoding="utf-8")` with Python's error.
pub fn read_text(path: &Path) -> Result<String> {
    files::read_text(path).map_err(|e| file_error(&e, path))
}

/// `tempfile.mkdtemp(prefix=prefix, dir=work)` with Python's error.
pub fn mkdtemp(prefix: &str, work: &Path) -> Result<PathBuf> {
    files::mkdtemp(prefix, work).map_err(|e| file_error(&e, work))
}
