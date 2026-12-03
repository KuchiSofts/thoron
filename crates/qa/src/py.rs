// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks print and write, the way Python 3.12 prints and writes it: `json.dumps` (ASCII only, its
//! separators, `indent`), `repr()` and `str()` of what `json.loads` gives, `repr()` of a float, `round()`,
//! `sum()` of floats (compensated, as 3.12 adds), `statistics.median`, `f"{x:g}"`, `==` and truth of values,
//! white space and `splitlines()` as `str` has them, and `urllib.parse.quote`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use thoron_common::pyjson;

use crate::error::{Error, Result};

pub use thoron_common::python::{
    float_repr, format_g, is_space, quote, round, rstrip, split, splitlines, strip, unquote, unquote_plus, Number,
};

/// A number the Python code had as an int (a time limit's default, say) printed as Python prints it: `60`, or
/// `60.5` when it has a fraction.
pub fn num(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e15 {
        format!("{}", x as i64)
    } else {
        float_repr(x)
    }
}

/// `sum()` of floats as Python 3.12 adds them (Neumaier's compensated sum).
pub fn sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut total, mut c) = (0.0f64, 0.0f64);
    for x in values {
        let t = total + x;
        if total.abs() >= x.abs() {
            c += (total - t) + x;
        } else {
            c += (x - t) + total;
        }
        total = t;
    }
    if c != 0.0 && c.is_finite() {
        total += c;
    }
    total
}

/// `statistics.median`: the middle value, or the mean of the two middle ones (NaN for no values).
pub fn median(values: &[f64]) -> f64 {
    thoron_common::python::median(values).unwrap_or(f64::NAN)
}

/// `max(values) - min(values)`.
pub fn range(values: &[f64]) -> f64 {
    let max = values.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let min = values.iter().cloned().fold(f64::INFINITY, f64::min);
    max - min
}

/// `int(text)` of a decimal text: white space around it, a sign, and `_` between digits allowed.
pub fn int(text: &str) -> Option<i64> {
    thoron_common::python::int64(text)
}

// --- JSON: thoron-common's pyjson, on the checks' serde_json values ---------------------------------------------

/// The deepest nesting the checks read: serde_json's own limit, kept because its values drop and convert by
/// recursion (Python reads up to `pyjson::MOST_DEPTH`).
const MOST_SERDE_DEPTH: usize = 128;

/// A serde_json value as `json.loads` would have given it, for Python's writing, showing and comparing.
fn to_py(value: &Value) -> pyjson::Value {
    match value {
        Value::Null => pyjson::Value::Null,
        Value::Bool(b) => pyjson::Value::Bool(*b),
        Value::Number(n) if n.is_f64() => pyjson::Value::Float(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => pyjson::Value::Int(n.to_string()),
        Value::String(s) => pyjson::Value::str(s),
        Value::Array(items) => pyjson::Value::List(items.iter().map(to_py).collect()),
        Value::Object(map) => pyjson::Value::Map(map.iter().map(|(k, v)| (k.into(), to_py(v))).collect()),
    }
}

/// What `json.loads` gave, as a serde_json value: an integer past 64 bits becomes a float (serde_json's own way),
/// a lone surrogate U+FFFD; NaN and Infinity, which serde_json cannot hold, are refused.
fn to_serde(value: &pyjson::Value) -> Result<Value> {
    Ok(match value {
        pyjson::Value::Null => Value::Null,
        pyjson::Value::Bool(b) => Value::Bool(*b),
        pyjson::Value::Int(digits) => match (digits.parse::<i64>(), digits.parse::<u64>()) {
            (Ok(n), _) => Value::from(n),
            (_, Ok(n)) => Value::from(n),
            _ => float_value(digits.parse::<f64>().unwrap_or(f64::NAN))?,
        },
        pyjson::Value::Float(x) => float_value(*x)?,
        pyjson::Value::Str(text) => Value::String(text.to_string_lossy()),
        pyjson::Value::List(items) => Value::Array(items.iter().map(to_serde).collect::<Result<_>>()?),
        pyjson::Value::Map(pairs) => Value::Object(
            pairs
                .iter()
                .map(|(k, v)| Ok((k.to_string_lossy(), to_serde(v)?)))
                .collect::<Result<Map<String, Value>>>()?,
        ),
    })
}

fn float_value(x: f64) -> Result<Value> {
    serde_json::Number::from_f64(x)
        .map(Value::Number)
        .ok_or_else(|| Error::Value(format!("{} cannot be held in a JSON value here", float_repr(x))))
}

fn json_error(error: pyjson::Error) -> Error {
    Error::Value(error.to_string())
}

const SERDE_READ: pyjson::Read = pyjson::Read {
    most_depth: MOST_SERDE_DEPTH,
    whole_numbers: false,
    single_keys: false,
};

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value> {
    to_serde(&pyjson::loads_with(text, SERDE_READ).map_err(json_error)?)
}

/// `json.loads(bytes)`: their encoding as json finds it (UTF-8 unless a BOM or zero bytes say otherwise).
pub fn loads_bytes(bytes: &[u8]) -> Result<Value> {
    to_serde(&pyjson::loads_bytes_with(bytes, SERDE_READ).map_err(json_error)?)
}

/// `json.dumps(value)`: on one line, ", " between items and ": " after keys, ASCII only.
pub fn dumps(value: &Value) -> String {
    pyjson::dumps(&to_py(value), pyjson::Style::default())
}

/// `json.dumps(value, indent=indent)`: an item a line, "," at the end of a line, ASCII only.
pub fn dumps_indent(value: &Value, indent: usize) -> String {
    pyjson::dumps(&to_py(value), pyjson::Style::default().indent(indent))
}

/// `repr()` of what `json.loads` gives: None, True, 'text', [1, 2], {'key': 'value'}.
pub fn repr(value: &Value) -> String {
    to_py(value).repr()
}

/// `str()` of what `json.loads` gives: a text as it is, anything else as `repr()`.
pub fn str(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => to_py(other).py_str(),
    }
}

/// `str()` of a value that may be missing (`d.get(key)`): None when it is.
pub fn str_of(value: Option<&Value>) -> String {
    value.map(str).unwrap_or_else(|| "None".into())
}

/// `repr()` of a value that may be missing (`d.get(key)`): None when it is.
pub fn repr_of(value: Option<&Value>) -> String {
    value.map(repr).unwrap_or_else(|| "None".into())
}

/// Whether Python counts the value as true.
pub fn truthy(value: &Value) -> bool {
    // a container's truth is its length alone: it is not copied whole for that
    match value {
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
        scalar => to_py(scalar).truthy(),
    }
}

/// Whether a value that may be missing counts as true (`d.get(key)` is None when it is missing).
pub fn truthy_of(value: Option<&Value>) -> bool {
    value.is_some_and(truthy)
}

/// `a == b` as Python compares what `json.loads` gives: numbers and booleans by value (True == 1 == 1.0),
/// lists item by item, objects key by key whatever their order.
pub fn eq(a: &Value, b: &Value) -> bool {
    to_py(a) == to_py(b)
}

/// What `json.loads` gave as a Python number: an int (a bool as 0 or 1) or a float; None for anything else.
pub fn number(value: &Value) -> Option<Number> {
    match value {
        Value::Bool(b) => Some(Number::Int(i128::from(*b))),
        Value::Number(n) => Some(match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => Number::Int(i128::from(i)),
            (_, Some(u)) => Number::Int(i128::from(u)),
            _ => Number::Float(n.as_f64().unwrap_or(f64::NAN)),
        }),
        _ => None,
    }
}

/// `d.get(key) == other`, where a missing key is None.
pub fn eq_of(value: Option<&Value>, other: &Value) -> bool {
    eq(value.unwrap_or(&Value::Null), other)
}

/// `value in container` for a list (by `==`).
pub fn contains(list: &[Value], value: &Value) -> bool {
    list.iter().any(|item| eq(item, value))
}

/// `d.get(key)` of an object; None for a missing key or anything that is not an object.
pub fn get<'a>(map: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    map.get(key)
}

/// A moment as `time.gmtime()` gives it: the UTC date and time of whole seconds since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tm {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `time.gmtime(seconds)`: a fraction of a second is dropped (toward the past, as Python floors it).
pub fn gmtime(seconds: f64) -> Tm {
    let secs = seconds.floor() as i64;
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // the civil date of a day number (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    Tm {
        year: yoe + era * 400 + i64::from(month <= 2),
        month: month as u32,
        day: day as u32,
        hour: (rest / 3600) as u32,
        minute: (rest % 3600 / 60) as u32,
        second: (rest % 60) as u32,
    }
}

/// `time.time()`: seconds since 1970.
pub fn time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn anchor() -> Instant {
    static ANCHOR: OnceLock<Instant> = OnceLock::new();
    *ANCHOR.get_or_init(Instant::now)
}

/// `time.perf_counter()`: seconds on the finest clock there is, from an arbitrary start.
pub fn perf_counter() -> f64 {
    anchor().elapsed().as_secs_f64()
}

/// `time.monotonic()`: on this port the same clock as [`perf_counter`].
pub fn monotonic() -> f64 {
    perf_counter()
}

/// `time.sleep(seconds)`.
pub fn sleep(seconds: f64) {
    if seconds > 0.0 && seconds.is_finite() {
        std::thread::sleep(Duration::from_secs_f64(seconds));
    }
}

/// `os.cpu_count()`: the logical processors of the machine, or 1.
pub fn cpu_count() -> usize {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetActiveProcessorCount(group: u16) -> u32;
        }
        const ALL_PROCESSOR_GROUPS: u16 = 0xffff;
        // SAFETY: the call takes a plain number and returns one.
        let n = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) };
        if n > 0 {
            return n as usize;
        }
    }
    #[cfg(unix)]
    {
        // SAFETY: sysconf takes a plain constant and returns a number.
        let n = unsafe { libc::sysconf(libc::_SC_NPROCESSORS_ONLN) };
        if n > 0 {
            return n as usize;
        }
    }
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
}
