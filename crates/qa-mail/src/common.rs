// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks of this crate do with the pages' answers as Python did: `d.get(key)`, `d[key]` with its
//! KeyError, `len()`, the repr of a tuple, a step's PASS or FAIL line and the last lines of a check.
//!
//! Python's TypeError (a key asked of a list, `len()` of None) is an [`Error::Value`] here with Python's text:
//! every check that catches one catches the other.

use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::close_browser;
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::py;

/// `{}`, for `d.get(key, {})`.
pub static EMPTY: LazyLock<Value> = LazyLock::new(|| Value::Map(Map::new()));

/// `[]`, for `d.get(key, [])`.
pub static NO_ITEMS: Value = Value::List(Vec::new());

/// None.
pub static NONE: Value = Value::Null;

/// `d.get(key)`: None for a missing key, or for anything that is not an object.
pub fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|map| map.get(key))
}

/// `d.get(key, default)`.
pub fn get_or<'a>(value: &'a Value, key: &str, default: &'a Value) -> &'a Value {
    get(value, key).unwrap_or(default)
}

/// `d.get(key)` of what must be an object: Python's AttributeError for anything else.
pub fn attr_get<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    py::get_of(value, key)
}

/// `d.get(key)` of what the page gave, None when it is missing; Python's AttributeError for what is no object.
pub fn pget(value: &Value, key: &str) -> Result<Value> {
    Ok(attr_get(value, key)?.cloned().unwrap_or(Value::Null))
}

/// `state.get("accounts", [])`, iterated as Python iterates it.
pub fn accounts_of(state: &Value) -> Result<Vec<Value>> {
    py::iter_of(attr_get(state, "accounts")?.unwrap_or(&NO_ITEMS))
}

/// `next((a for a in state.get("accounts", []) if pick(a)), None)`: the accounts read up to the first one picked.
pub fn first_account(state: &Value, pick: impl Fn(&Value) -> Result<bool>) -> Result<Option<Value>> {
    for a in accounts_of(state)? {
        if pick(&a)? {
            return Ok(Some(a));
        }
    }
    Ok(None)
}

/// `next((a for a in state.get("accounts", []) if a.get("email") == email), {})`.
pub fn account_of(state: &Value, email: &str) -> Result<Value> {
    let text = Value::from(email);
    Ok(first_account(state, |a| Ok(py::eq(&pget(a, "email")?, &text)))?.unwrap_or_else(|| EMPTY.clone()))
}

/// `d.get(key)` where a missing key is None.
pub fn get_none<'a>(value: &'a Value, key: &str) -> &'a Value {
    get(value, key).unwrap_or(&NONE)
}

/// The items of a list (`for x in d.get(key, [])`): none for anything else.
pub fn items(value: &Value) -> &[Value] {
    match value {
        Value::List(items) => items,
        _ => &[],
    }
}

/// The name of a value's type, as Python names it.
pub fn type_name(value: &Value) -> &'static str {
    value.type_name()
}

/// Python's TypeError with its text.
pub fn type_error(text: impl Into<String>) -> Error {
    Error::Type(text.into())
}

/// `value[key]`: a KeyError for a missing key, a TypeError for anything that is not an object.
pub fn at<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    match value {
        Value::Map(map) => map.get(key).ok_or_else(|| Error::key(key)),
        Value::Str(_) => Err(type_error("string indices must be integers, not 'str'")),
        Value::List(_) => Err(type_error("list indices must be integers or slices, not str")),
        other => Err(type_error(format!(
            "'{}' object is not subscriptable",
            type_name(other)
        ))),
    }
}

/// `value[0]` as Python indexes what a page or a file gave: a list's first item, a text's first character; KeyError
/// for a dict, IndexError when empty, TypeError for anything else.
pub fn first_of(value: &Value) -> Result<Value> {
    match value {
        Value::List(items) => items
            .first()
            .cloned()
            .ok_or_else(|| Error::Index("list index out of range".into())),
        Value::Str(text) => text
            .to_string_lossy()
            .chars()
            .next()
            .map(|c| json!(c.to_string()))
            .ok_or_else(|| Error::Index("string index out of range".into())),
        Value::Map(_) => Err(Error::Key("0".into())),
        other => Err(type_error(format!(
            "'{}' object is not subscriptable",
            type_name(other)
        ))),
    }
}

/// `len(value)`: a text's characters, a list's items, an object's keys; a TypeError for anything else.
pub fn len(value: &Value) -> Result<usize> {
    match value {
        Value::Str(s) => Ok(s.code_points().count()),
        Value::List(items) => Ok(items.len()),
        Value::Map(map) => Ok(map.len()),
        other => Err(type_error(format!(
            "object of type '{}' has no len()",
            type_name(other)
        ))),
    }
}

/// The repr of a tuple of reprs: `(a, b)`, `(a,)`.
pub fn tuple(items: &[String]) -> String {
    if items.len() == 1 {
        format!("({},)", items[0])
    } else {
        format!("({})", items.join(", "))
    }
}

/// The repr of a list of reprs: `[a, b]`.
pub fn list(items: &[String]) -> String {
    format!("[{}]", items.join(", "))
}

/// The repr of a list of texts: `['a', 'b']`.
pub fn texts<S: AsRef<str>>(items: &[S]) -> String {
    list(
        &items
            .iter()
            .map(|s| thoron_common::python::repr(s.as_ref()))
            .collect::<Vec<_>>(),
    )
}

/// `value == text`.
pub fn is_text(value: &Value, text: &str) -> bool {
    value.as_str() == Some(text)
}

/// `d.get(key) == text`.
pub fn get_is(value: &Value, key: &str, text: &str) -> bool {
    get(value, key).is_some_and(|v| is_text(v, text))
}

/// `d.get(key, 0)` of what a page gave, for Python's `-` ([`py::sub`]): AttributeError for what is not a dict.
pub fn get0(value: &Value, key: &str) -> Result<Value> {
    Ok(attr_get(value, key)?.cloned().unwrap_or_else(|| json!(0)))
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(*b as i64 as f64),
        Value::Int(_) | Value::Float(_) => value.as_f64(),
        _ => None,
    }
}

/// Python's `a < b` of what JSON gives: numbers (a bool as an int), texts, lists (and tuples) item by item; a
/// TypeError for anything else.
pub fn lt(a: &Value, b: &Value) -> Result<bool> {
    let (mut a, mut b) = (a, b);
    loop {
        if let (Some(x), Some(y)) = (number(a), number(b)) {
            return Ok(x < y);
        }
        match (a, b) {
            (Value::Str(x), Value::Str(y)) => return Ok(x < y),
            // lists by their first items that differ (a loop, so that no nesting can use up the stack)
            (Value::List(x), Value::List(y)) => match x.iter().zip(y).find(|(p, q)| !py::eq(p, q)) {
                Some((p, q)) => (a, b) = (p, q),
                None => return Ok(x.len() < y.len()),
            },
            _ => {
                return Err(type_error(format!(
                    "'<' not supported between instances of '{}' and '{}'",
                    type_name(a),
                    type_name(b)
                )))
            }
        }
    }
}

/// `sorted(items)`: stable, and a TypeError where Python cannot compare two of them.
pub fn sorted(mut items: Vec<Value>) -> Result<Vec<Value>> {
    for i in 1..items.len() {
        let mut j = i;
        while j > 0 && lt(&items[j], &items[j - 1])? {
            items.swap(j, j - 1);
            j -= 1;
        }
    }
    Ok(items)
}

/// The repr of a list of tuples, each held as a list.
pub fn tuples(items: &[Value]) -> String {
    list(
        &items
            .iter()
            .map(|t| tuple(&self::items(t).iter().map(py::repr).collect::<Vec<_>>()))
            .collect::<Vec<_>>(),
    )
}

/// The steps of a check and the problems they found: `report(name, found, detail)` prints the step's line.
pub struct Steps<'a> {
    out: &'a mut dyn Write,
    pub problems: Vec<String>,
}

impl<'a> Steps<'a> {
    pub fn new(out: &'a mut dyn Write) -> Steps<'a> {
        Steps {
            out,
            problems: Vec::new(),
        }
    }

    /// `print(f"{'PASS' if not found else 'FAIL'}  {name}: {detail}")`, and the problems kept.
    pub fn report(&mut self, name: &str, found: Vec<String>, detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let _ = writeln!(self.out, "{verdict}  {name}: {detail}");
        self.problems.extend(found);
    }

    /// A line of its own.
    pub fn print(&mut self, line: &str) {
        let _ = writeln!(self.out, "{line}");
    }

    pub fn out(&mut self) -> &mut dyn Write {
        &mut *self.out
    }
}

/// The last lines of a check: every problem, then "<TITLE>: PASSED" or "<TITLE>: FAILED (n problem(s))"; the
/// exit code.
pub fn verdict(out: &mut dyn Write, problems: &[String], title: &str) -> u8 {
    for problem in problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "{title}: PASSED");
        0
    } else {
        let _ = writeln!(out, "{title}: FAILED ({} problem(s))", problems.len());
        1
    }
}

/// What Python writes when an error nothing catches ends a check (the last line of its traceback), and the exit
/// code 1.
pub fn ended(err: &mut dyn Write, e: &Error) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}

/// Whether a check's `except (...)` catches it: `classes` are the names in that tuple, as the Python check wrote
/// them (a subclass is caught with its class: ConnectionError with OSError, JSONDecodeError with ValueError).
pub fn caught(e: &Error, classes: &[&str]) -> bool {
    classes.iter().any(|class| match *class {
        "OSError" => e.is_os(),
        "RuntimeError" => e.is_runtime(),
        "ValueError" => matches!(e, Error::Value(_)),
        "KeyError" => matches!(e, Error::Key(_)),
        "TypeError" => matches!(e, Error::Type(_)),
        "AttributeError" => matches!(e, Error::Attribute(_)),
        "IndexError" => matches!(e, Error::Index(_)),
        _ => false,
    })
}

/// `json.loads(text)` of a text that may not be JSON (a ValueError then).
pub fn loads(text: &str) -> Result<Value> {
    py::loads(text)
}

/// `json.loads(value)` of what a page answered: a TypeError when it is not a text.
pub fn loads_value(value: &Value) -> Result<Value> {
    match value {
        Value::Str(text) => py::loads_text(text),
        other => Err(type_error(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
    }
}

/// A text a page answered that `json.loads` is given: a TypeError when it is not a text.
pub fn json_text(value: &Value) -> Result<String> {
    match value {
        Value::Str(text) => Ok(text.to_string_lossy()),
        other => Err(type_error(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            type_name(other)
        ))),
    }
}

/// A text a page answered, where Python uses it as a text (`x in text`): a TypeError when it is not one.
pub fn text_of(value: &Value) -> Result<String> {
    match value {
        Value::Str(text) => Ok(text.to_string_lossy()),
        other => Err(type_error(format!(
            "argument of type '{}' is not iterable",
            type_name(other)
        ))),
    }
}

/// `page.close()` in a check's `finally`: the page's connection closed and the browser closed normally; when that
/// fails with an OSError or a RuntimeError the browser is stopped and its profile removed.
pub fn close_finally(proc: &mut Process, port: u16, ws: WebSocket, profile: &Path) -> Result<()> {
    ws.close();
    match close_browser(port, proc) {
        Err(e) if e.is_os() || e.is_runtime() => {
            bench::stop(proc, profile);
            Ok(())
        }
        other => other,
    }
}
