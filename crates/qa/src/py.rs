// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks print and write, the way Python 3.12 prints and writes it: `json.dumps` (ASCII only, its
//! separators, `indent`), `repr()` and `str()` of what `json.loads` gives, `repr()` of a float, `round()`,
//! `sum()` of floats (compensated, as 3.12 adds), `statistics.median`, `f"{x:g}"`, `==` and truth of values,
//! white space and `splitlines()` as `str` has them, and `urllib.parse.quote`.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use thoron_common::pyjson;
use thoron_common::pyjson::{Map, Value};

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

/// The words of the StatisticsError (a ValueError) `statistics.median([])` raises.
pub const NO_MEDIAN: &str = "no median for empty data";

/// `statistics.median(values)`. Err: no values (StatisticsError).
pub fn median_of(values: &[f64]) -> Result<f64> {
    thoron_common::python::median(values).ok_or_else(|| Error::Value(NO_MEDIAN.into()))
}

/// `max(values) - min(values)` (-inf for no values, where Python raises ValueError).
pub fn range(values: &[f64]) -> f64 {
    let max = thoron_common::python::max(values).unwrap_or(f64::NEG_INFINITY);
    let min = thoron_common::python::min(values).unwrap_or(f64::INFINITY);
    max - min
}

/// `int(text)` of a decimal text: white space around it, a sign, and `_` between digits allowed.
pub fn int(text: &str) -> Option<i64> {
    thoron_common::python::int64(text)
}

// --- JSON: thoron-common's pyjson, the values as Python holds them ----------------------------------------------

fn json_error(error: pyjson::Error) -> Error {
    Error::Value(error.to_string())
}

/// `json.loads(text)`: integers of any length, lone surrogates, NaN and Infinity kept, and nesting read as deep as
/// Python reads it.
pub fn loads(text: &str) -> Result<Value> {
    pyjson::loads(text).map_err(json_error)
}

/// `json.loads(text)` of a str that may hold a lone surrogate (a value read from JSON).
pub fn loads_text(text: &pyjson::Text) -> Result<Value> {
    pyjson::loads_text(text).map_err(json_error)
}

/// `json.loads(bytes)`: their encoding as json finds it (UTF-8 unless a BOM or zero bytes say otherwise).
pub fn loads_bytes(bytes: &[u8]) -> Result<Value> {
    pyjson::loads_bytes(bytes).map_err(json_error)
}

/// `json.dumps(value)`: on one line, ", " between items and ": " after keys, ASCII only.
pub fn dumps(value: &Value) -> String {
    pyjson::dumps(value, pyjson::Style::default())
}

/// `json.dumps(value, separators=(",", ":"), ensure_ascii=False)`: the shortest form, the text as it is (a lone
/// surrogate, which a String cannot hold, as U+FFFD; [`pyjson::dumps_bytes`] keeps it, as WTF-8).
pub fn compact(value: &Value) -> String {
    pyjson::dumps(value, pyjson::Style::default().separators(",", ":").ensure_ascii(false))
}

/// `json.dumps(value, indent=indent)`: an item a line, "," at the end of a line, ASCII only.
pub fn dumps_indent(value: &Value, indent: usize) -> String {
    pyjson::dumps(value, pyjson::Style::default().indent(indent))
}

/// `repr()` of what `json.loads` gives: None, True, 'text', [1, 2], {'key': 'value'}.
pub fn repr(value: &Value) -> String {
    value.repr()
}

/// `str()` of what `json.loads` gives: a text as it is, anything else as `repr()`.
pub fn str(value: &Value) -> String {
    value.py_str()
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
    value.truthy()
}

/// Whether a value that may be missing counts as true (`d.get(key)` is None when it is missing).
pub fn truthy_of(value: Option<&Value>) -> bool {
    value.is_some_and(truthy)
}

/// `a == b` as Python compares what `json.loads` gives: numbers and booleans by value (True == 1 == 1.0),
/// lists item by item, objects key by key whatever their order.
pub fn eq(a: &Value, b: &Value) -> bool {
    a == b
}

/// What `json.loads` gave as a Python number: an int (a bool as 0 or 1) or a float; None for anything else. An
/// int past 128 bits is taken as the float nearest it.
pub fn number(value: &Value) -> Option<Number> {
    match value {
        Value::Bool(b) => Some(Number::Int(i128::from(*b))),
        Value::Int(digits) => Some(match digits.parse::<i128>() {
            Ok(n) => Number::Int(n),
            Err(_) => Number::Float(digits.parse::<f64>().unwrap_or(f64::NAN)),
        }),
        Value::Float(x) => Some(Number::Float(*x)),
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

/// `text in value` as Python tests it: a substring of a str, an item (by `==`) of a list, a key of a dict. None
/// where Python raises TypeError ("argument of type 'int' is not iterable").
pub fn text_in(text: &str, value: &Value) -> Option<bool> {
    match value {
        Value::Str(s) => Some(s.contains_text(&pyjson::Text::from(text))),
        Value::List(items) => Some(items.iter().any(|item| eq(item, &Value::Str(text.into())))),
        Value::Map(map) => Some(map.get(text).is_some()),
        _ => None,
    }
}

/// `reply.get("result", {}).get("value")` of a DevTools reply, as the Python checks read a page's answer: None when
/// there is none, and AttributeError where a part is not a dict (what a real browser never sends).
pub fn result_value(reply: &Value) -> Result<Value> {
    let empty = Value::Map(Map::new());
    let result = get_of(reply, "result")?.unwrap_or(&empty);
    Ok(get_of(result, "value")?.cloned().unwrap_or(Value::Null))
}

/// `json.loads(value)` of what a page gave: a text is read as JSON; anything else is Python's TypeError ("the JSON
/// object must be str, bytes or bytearray, not int").
pub fn loads_of(value: &Value) -> Result<Value> {
    match value {
        Value::Str(text) => loads_text(text),
        other => Err(Error::Type(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            other.type_name()
        ))),
    }
}

/// `value[key]` with a text key, as Python runs it: a dict's item (KeyError when it is missing); a list, a text or
/// anything else is Python's TypeError.
pub fn index_of<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    match value {
        Value::Map(map) => map.get(key).ok_or_else(|| Error::key(key)),
        Value::List(_) => Err(Error::Type("list indices must be integers or slices, not str".into())),
        Value::Str(_) => Err(Error::Type("string indices must be integers, not 'str'".into())),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// `value[index]` as Python runs it on parsed JSON: a list or a text by a whole number (a bool is one too; from the
/// end when it is below 0), a dict by a key that hashes; Python's IndexError, KeyError or TypeError otherwise.
pub fn subscript(value: &Value, index: &Value) -> Result<Value> {
    let whole = |i: &Value| -> Option<i128> {
        match i {
            Value::Bool(b) => Some(i128::from(*b)),
            Value::Int(digits) => digits.parse().ok(),
            _ => None,
        }
    };
    let at = |len: usize, i: i128| -> Option<usize> {
        let i = if i < 0 { i + len as i128 } else { i };
        usize::try_from(i).ok().filter(|i| *i < len)
    };
    match value {
        Value::List(items) => match whole(index) {
            Some(i) => at(items.len(), i)
                .map(|i| items[i].clone())
                .ok_or_else(|| Error::Index("list index out of range".into())),
            None => Err(Error::Type(format!(
                "list indices must be integers or slices, not {}",
                index.type_name()
            ))),
        },
        Value::Str(text) => match whole(index) {
            Some(i) => {
                let points: Vec<u32> = text.code_points().collect();
                at(points.len(), i)
                    .map(|i| Value::Str(pyjson::Text::from_code_points([points[i]])))
                    .ok_or_else(|| Error::Index("string index out of range".into()))
            }
            None => Err(Error::Type(format!(
                "string indices must be integers, not '{}'",
                index.type_name()
            ))),
        },
        // JSON's keys are texts: any other key that hashes is missing
        Value::Map(map) => match hashable(index)? {
            Value::Str(key) => map.get(key).cloned().ok_or_else(|| Error::key_text(key)),
            other => Err(Error::Key(repr(other))),
        },
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// A number Python can compare and subtract (an int, a float or a bool), as a float.
fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(_) | Value::Float(_) => value.as_f64(),
        _ => None,
    }
}

/// `a > b` (`greater`) or `a < b` as Python compares two values: numbers with numbers, texts with texts; anything
/// else is Python's TypeError.
fn beyond(a: &Value, b: &Value, greater: bool) -> Result<bool> {
    let op = if greater { ">" } else { "<" };
    match (a, b) {
        // lists compare item by item: the first pair that differs decides (its own error if it cannot), else the
        // shorter one is the smaller
        (Value::List(x), Value::List(y)) => {
            for (p, q) in x.iter().zip(y) {
                if !eq(p, q) {
                    return beyond(p, q, greater);
                }
            }
            Ok(if greater { x.len() > y.len() } else { x.len() < y.len() })
        }
        (Value::Str(x), Value::Str(y)) => {
            let (x, y): (Vec<u32>, Vec<u32>) = (x.code_points().collect(), y.code_points().collect());
            Ok(if greater { x > y } else { x < y })
        }
        _ => match (number_of(a), number_of(b)) {
            (Some(x), Some(y)) => Ok(if greater { x > y } else { x < y }),
            _ => Err(Error::Type(format!(
                "'{op}' not supported between instances of '{}' and '{}'",
                a.type_name(),
                b.type_name()
            ))),
        },
    }
}

/// `max(items)` (`greatest`) or `min(items)` of a list that is not empty, with Python's TypeError for values it
/// cannot compare (the new item is named first, as Python's own message names it).
pub fn extreme(items: &[Value], greatest: bool) -> Result<Value> {
    let mut best = items.first().cloned().unwrap_or(Value::Null);
    for item in items.iter().skip(1) {
        if beyond(item, &best, greatest)? {
            best = item.clone();
        }
    }
    Ok(best)
}

/// `100 * a / b` as Python runs it: `100 * a` repeats a text or a list (so the error is the division's), refuses
/// None and a dict; a division by zero is ZeroDivisionError.
pub fn share(a: &Value, b: &Value) -> Result<f64> {
    let times = match a {
        Value::Str(_) | Value::List(_) => "str_or_list",
        other if number_of(other).is_none() => {
            return Err(Error::Type(format!(
                "unsupported operand type(s) for *: 'int' and '{}'",
                other.type_name()
            )))
        }
        _ => "number",
    };
    let top_name = if times == "number" {
        if matches!(a, Value::Float(_)) {
            "float"
        } else {
            "int"
        }
    } else {
        a.type_name()
    };
    match (times, number_of(b)) {
        ("number", Some(y)) => {
            if y == 0.0 {
                return Err(Error::ZeroDivision("division by zero".into()));
            }
            Ok(100.0 * number_of(a).unwrap_or_default() / y)
        }
        _ => Err(Error::Type(format!(
            "unsupported operand type(s) for /: '{top_name}' and '{}'",
            b.type_name()
        ))),
    }
}

/// `sorted(value)` as Python sorts what a page or a probe gave: its items in order (a list's, a dict's keys, a
/// text's characters), with Python's TypeError for what is not iterable or cannot be compared ("'<' not supported
/// between instances of 'int' and 'str'", the later item named first, as Python's insertion sort meets them).
pub fn sorted(value: &Value) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for item in iter_of(value)? {
        // binary insertion as Python's sort for short lists: where `item < out[mid]`
        let (mut lo, mut hi) = (0, out.len());
        while lo < hi {
            let mid = (lo + hi) / 2;
            if beyond(&item, &out[mid], false)? {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        out.insert(lo, item);
    }
    Ok(out)
}

/// `a + b` as Python adds what a page gave: numbers add (an int stays an int), two texts or two lists join;
/// anything else is Python's TypeError.
pub fn plus(a: &Value, b: &Value) -> Result<Value> {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Ok(Value::Str(pyjson::Text::from_code_points(
            x.code_points().chain(y.code_points()),
        ))),
        (Value::List(x), Value::List(y)) => Ok(Value::List(x.iter().chain(y).cloned().collect())),
        _ => match (number_of(a), number_of(b)) {
            (Some(x), Some(y)) => {
                let ints = !matches!(a, Value::Float(_)) && !matches!(b, Value::Float(_));
                match (ints, int_of(a), int_of(b)) {
                    (true, Some(i), Some(j)) => Ok(Value::Int((i + j).to_string())),
                    _ => Ok(serde_like_float(x + y)),
                }
            }
            // a text or a list on the left names what it can be joined with, as Python does
            _ => Err(Error::Type(match a {
                Value::Str(_) | Value::List(_) => format!(
                    "can only concatenate {} (not \"{}\") to {}",
                    a.type_name(),
                    b.type_name(),
                    a.type_name()
                ),
                _ => format!(
                    "unsupported operand type(s) for +: '{}' and '{}'",
                    a.type_name(),
                    b.type_name()
                ),
            })),
        },
    }
}

/// `value / 2`: Python's true division by two (always a float), its TypeError for anything not a number.
pub fn halve(value: &Value) -> Result<Value> {
    match number_of(value) {
        Some(x) => Ok(serde_like_float(x / 2.0)),
        None => Err(Error::Type(format!(
            "unsupported operand type(s) for /: '{}' and 'int'",
            value.type_name()
        ))),
    }
}

/// An int or a bool as an i128 (a bool is 0 or 1).
fn int_of(value: &Value) -> Option<i128> {
    match value {
        Value::Bool(b) => Some(i128::from(*b)),
        Value::Int(digits) => digits.parse().ok(),
        _ => None,
    }
}

fn serde_like_float(x: f64) -> Value {
    Value::Float(x)
}

/// `a < b` as Python compares two values ([`extreme`]'s rules), with its TypeError.
pub fn less(a: &Value, b: &Value) -> Result<bool> {
    beyond(a, b, false)
}

/// Whether a character is a decimal digit as Python's `str.isdigit` and `int()` take it (ASCII and the other
/// scripts' digits, Unicode category Nd).
pub fn is_decimal(c: char) -> bool {
    unicode_digit(c).is_some()
}

/// The value of a Unicode decimal digit (Nd): its offset from the zero of its block of ten.
pub fn unicode_digit(c: char) -> Option<u32> {
    // the zeros of every block of ten decimal digits Unicode 15 has in the BMP
    const ZEROS: &[u32] = &[
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0,
        0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
        0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let v = u32::from(c);
    ZEROS.iter().find(|z| (**z..*z + 10).contains(&v)).map(|z| v - z)
}

/// `int(text)` of a text of decimal digits.
pub fn decimal(text: &str) -> Option<u64> {
    let mut n: u64 = 0;
    for c in text.chars() {
        n = n.checked_mul(10)?.checked_add(u64::from(unicode_digit(c)?))?;
    }
    Some(n)
}

/// `a - b` of two numbers; anything else is Python's TypeError.
pub fn minus(a: &Value, b: &Value) -> Result<f64> {
    match (number_of(a), number_of(b)) {
        (Some(x), Some(y)) => Ok(x - y),
        _ => Err(Error::Type(format!(
            "unsupported operand type(s) for -: '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))),
    }
}

/// `a - b` as Python computes it on what a page gave: an int of two ints or bools, a float when either is a float;
/// anything else is Python's TypeError naming both types.
pub fn sub(a: &Value, b: &Value) -> Result<Value> {
    match (number_of(a), number_of(b)) {
        (Some(x), Some(y)) => {
            let ints = !matches!(a, Value::Float(_)) && !matches!(b, Value::Float(_));
            match (ints, int_of(a), int_of(b)) {
                (true, Some(i), Some(j)) => Ok(Value::Int((i - j).to_string())),
                _ => Ok(serde_like_float(x - y)),
            }
        }
        _ => Err(Error::Type(format!(
            "unsupported operand type(s) for -: '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))),
    }
}

/// `for x in value` as Python iterates what a page gave: a list's items, a dict's keys, a text's characters;
/// anything else is Python's TypeError ("'int' object is not iterable").
pub fn iter_of(value: &Value) -> Result<Vec<Value>> {
    match value {
        Value::List(items) => Ok(items.clone()),
        Value::Map(map) => Ok(map.keys().map(|k| Value::Str(k.clone())).collect()),
        Value::Str(text) => Ok(text
            .code_points()
            .map(|cp| Value::Str(pyjson::Text::from_code_points([cp])))
            .collect()),
        other => Err(Error::Type(format!("'{}' object is not iterable", other.type_name()))),
    }
}

/// The text a str method runs on (`value.split(...)`, `value.strip()`): a text; anything else is Python's
/// AttributeError ("'int' object has no attribute 'split'").
pub fn text_for(value: &Value, method: &str) -> Result<String> {
    match value {
        Value::Str(text) => Ok(text.to_string_lossy()),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute '{method}'",
            other.type_name()
        ))),
    }
}

/// `value or default`: the value when it is truthy, else the default.
pub fn or_else(value: Value, default: Value) -> Value {
    if truthy(&value) {
        value
    } else {
        default
    }
}

/// `value.get(key)` as Python runs it on what a page or a probe gave: None for a missing key of a dict, and
/// AttributeError ("'list' object has no attribute 'get'") for anything that is not a dict.
pub fn get_of<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    match value {
        Value::Map(map) => Ok(map.get(key)),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'get'",
            other.type_name()
        ))),
    }
}

/// `value[:n]` as Python runs it: a text's first n characters, a list's first n items; a dict is a KeyError of
/// the slice, anything else is not subscriptable (TypeError).
pub fn slice_to(value: &Value, n: usize) -> Result<Value> {
    match value {
        Value::Str(text) => Ok(Value::Str(pyjson::Text::from_code_points(text.code_points().take(n)))),
        Value::List(items) => Ok(Value::List(items.iter().take(n).cloned().collect())),
        Value::Map(_) => Err(Error::Key(format!("slice(None, {n}, None)"))),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// `text in value` with Python's TypeError where it raises ("argument of type 'int' is not iterable").
pub fn in_of(text: &str, value: &Value) -> Result<bool> {
    text_in(text, value).ok_or_else(|| Error::Type(format!("argument of type '{}' is not iterable", value.type_name())))
}

/// The text a regular expression searches: a text; anything else is Python's TypeError ("expected string or
/// bytes-like object, got 'list'").
pub fn text_for_re(value: &Value) -> Result<String> {
    match value {
        Value::Str(text) => Ok(text.to_string_lossy()),
        other => Err(Error::Type(format!(
            "expected string or bytes-like object, got '{}'",
            other.type_name()
        ))),
    }
}

/// `len(value)`, with Python's TypeError for what has no length.
pub fn len_of(value: &Value) -> Result<usize> {
    match value {
        Value::List(items) => Ok(items.len()),
        Value::Map(map) => Ok(map.len()),
        Value::Str(text) => Ok(text.code_points().count()),
        other => Err(Error::Type(format!(
            "object of type '{}' has no len()",
            other.type_name()
        ))),
    }
}

/// `ord(value)`: the code point of a text of one character; Python's TypeError for anything else.
pub fn ord_of(value: &Value) -> Result<u32> {
    match value {
        Value::Str(text) => {
            let points: Vec<u32> = text.code_points().collect();
            match points[..] {
                [one] => Ok(one),
                _ => Err(Error::Type(format!(
                    "ord() expected a character, but string of length {} found",
                    points.len()
                ))),
            }
        }
        other => Err(Error::Type(format!(
            "ord() expected string of length 1, but {} found",
            other.type_name()
        ))),
    }
}

/// `value.count(item)` of a text item: how often a text holds it (without overlaps), or how many of a list's
/// items equal it; anything else has no `count` (AttributeError).
pub fn count_of(value: &Value, item: &str) -> Result<usize> {
    match value {
        Value::Str(text) => Ok(text.to_string_lossy().matches(item).count()),
        Value::List(items) => Ok(items.iter().filter(|v| eq(v, &Value::Str(item.into()))).count()),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'count'",
            other.type_name()
        ))),
    }
}

/// A value Python can put in a set or use as a dict key; a list or a dict is its TypeError ("unhashable type").
pub fn hashable(value: &Value) -> Result<&Value> {
    match value {
        Value::List(_) | Value::Map(_) => Err(Error::Type(format!("unhashable type: '{}'", value.type_name()))),
        other => Ok(other),
    }
}

/// `d.get(key)` of an object; None for a missing key or anything that is not an object.
pub fn get<'a>(map: &'a Map, key: &str) -> Option<&'a Value> {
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
    let (year, month, day, hour, minute, second) = thoron_common::python::gmtime(seconds.floor() as i64);
    Tm {
        year,
        month,
        day,
        hour,
        minute,
        second,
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
