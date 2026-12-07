// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's values as the two tools held them: what json.loads made of a page's result (any JSON) and the dicts
//! the tools built around it are thoron-common's pyjson values (their `==`, `repr()`, `str()` and truth are
//! Python's there); what is the tools' own is here: `value.get(key)` and `value[key]` with the errors Python
//! raised, `sum()`, `json.dumps` in main() (and where Python's recursion limit stopped it) and `json.loads` with
//! the nesting limit of the place that called it.

use crate::Uncaught;
use thoron_common::{pyjson, python};

pub use thoron_common::pyint::Int;
pub use thoron_common::pyjson::{Text, Value};

/// The deepest nesting json.loads reads in the tools' own code (Python 3.12's C recursion limit, measured there).
pub const MOST_DEPTH: usize = pyjson::MOST_DEPTH;
/// The same in the local server's request handler, which Python runs a few calls deeper.
pub const MOST_DEPTH_IN_HANDLER: usize = 2992;
/// How deep `json.dumps(..., indent=2)` in the tools' main() goes before Python's recursion limit stops it: a
/// container counts one, a float one more (Python formats it in a function of its own).
pub const MOST_DUMPS_DEPTH: usize = 995;

/// The text as Python's str.split() splits it: on runs of white space.
pub fn split_whitespace(text: &[u32]) -> Vec<&[u32]> {
    let space = |cp: &u32| char::from_u32(*cp).is_some_and(python::is_space);
    text.split(space).filter(|word| !word.is_empty()).collect()
}

/// A dict of these keys and values, in this order.
pub fn dict<K: Into<Text>>(pairs: impl IntoIterator<Item = (K, Value)>) -> Value {
    Value::map(pairs)
}

/// The int of a value that is one (an int, or a bool as the int 0 or 1).
pub fn int_of(value: &Value) -> Option<Int> {
    match value {
        Value::Int(digits) => Int::from_decimal(digits),
        Value::Bool(b) => Some(Int::from(*b)),
        _ => None,
    }
}

/// An int as a value.
pub fn int_value(value: &Int) -> Value {
    Value::Int(value.to_string())
}

/// Python's `str(value)`: a str's own text (a lone surrogate kept), the repr() of anything else.
pub fn str_text(value: &Value) -> Text {
    match value {
        Value::Str(text) => text.clone(),
        other => Text::from(other.repr()),
    }
}

/// `value.get(key)`: AttributeError on anything but a dict.
pub fn get<'v>(value: &'v Value, key: &str) -> Result<Option<&'v Value>, Uncaught> {
    match value {
        Value::Map(_) => Ok(value.get(key)),
        other => Err(Uncaught(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            other.type_name()
        ))),
    }
}

/// `value[key]` with a str key.
pub fn index<'v>(value: &'v Value, key: &str) -> Result<&'v Value, Uncaught> {
    match value {
        Value::Map(_) => value
            .get(key)
            .ok_or_else(|| Uncaught(format!("KeyError: {}", python::repr(key)))),
        Value::List(_) => Err(Uncaught(
            "TypeError: list indices must be integers or slices, not str".into(),
        )),
        Value::Str(_) => Err(Uncaught("TypeError: string indices must be integers, not 'str'".into())),
        other => Err(Uncaught(format!(
            "TypeError: '{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// A number for Python's arithmetic (a bool is the int 0 or 1).
#[derive(Clone, Debug)]
enum Num {
    Int(Int),
    Float(f64),
}

impl Num {
    fn value(self) -> Value {
        match self {
            Num::Int(value) => int_value(&value),
            Num::Float(value) => Value::Float(value),
        }
    }
}

fn number(value: &Value) -> Option<Num> {
    match value {
        Value::Float(value) => Some(Num::Float(*value)),
        other => int_of(other).map(Num::Int),
    }
}

fn int_to_float(value: &Int) -> Result<f64, Uncaught> {
    value
        .to_f64()
        .ok_or_else(|| Uncaught("OverflowError: int too large to convert to float".into()))
}

/// Python's `a + b` for a number `a` and any value `b`.
fn add(a: Num, b: &Value) -> Result<Num, Uncaught> {
    let Some(b_num) = number(b) else {
        let a_type = if matches!(a, Num::Int(_)) { "int" } else { "float" };
        return Err(Uncaught(format!(
            "TypeError: unsupported operand type(s) for +: '{a_type}' and '{}'",
            b.type_name()
        )));
    };
    Ok(match (a, b_num) {
        (Num::Int(a), Num::Int(b)) => Num::Int(a.add(&b)),
        (Num::Int(a), Num::Float(b)) => Num::Float(int_to_float(&a)? + b),
        (Num::Float(a), Num::Int(b)) => Num::Float(a + int_to_float(&b)?),
        (Num::Float(a), Num::Float(b)) => Num::Float(a + b),
    })
}

/// Python 3.12's `sum(items)` (start 0): its fast paths for C longs and floats, the float one with Neumaier's
/// compensation, then plain additions; an error as Python raises it.
pub fn py_sum(items: &[&Value]) -> Result<Value, Uncaught> {
    // C's long: 32 bits on Windows
    const LONG_MAX: i64 = if cfg!(windows) { i32::MAX as i64 } else { i64::MAX };
    const LONG_MIN: i64 = -LONG_MAX - 1;
    let long = |value: &Value| match value {
        Value::Bool(value) => Some(i64::from(*value)),
        Value::Int(_) => int_of(value)
            .and_then(|value| value.to_i64())
            .filter(|v| (LONG_MIN..=LONG_MAX).contains(v)),
        _ => None,
    };
    let mut rest = items.iter();
    let mut i_result: i64 = 0;
    let mut result = loop {
        let Some(item) = rest.next() else {
            return Ok(Value::int(i_result));
        };
        if let Some(b) = long(item) {
            let fits = if i_result >= 0 {
                b <= LONG_MAX - i_result
            } else {
                b >= LONG_MIN - i_result
            };
            if fits {
                i_result += b;
                continue;
            }
        }
        break add(Num::Int(Int::from(i_result)), item)?;
    };
    if let Num::Float(start) = result {
        let (mut f_result, mut c) = (start, 0.0f64);
        result = loop {
            let Some(item) = rest.next() else {
                if c != 0.0 && c.is_finite() {
                    f_result += c;
                }
                return Ok(Value::Float(f_result));
            };
            if let Value::Float(x) = item {
                let t = f_result + x;
                if f_result.abs() >= x.abs() {
                    c += (f_result - t) + x;
                } else {
                    c += (x - t) + f_result;
                }
                f_result = t;
                continue;
            }
            if let Some(value) = long(item) {
                f_result += value as f64;
                continue;
            }
            if c != 0.0 && c.is_finite() {
                f_result += c;
            }
            break add(Num::Float(f_result), item)?;
        };
    }
    for item in rest {
        result = add(result, item)?;
    }
    Ok(result.value())
}

/// `json.dumps(value, indent=2)` as print() in the tools' main() wrote it, or the RecursionError Python raised
/// for a value nested too deep.
pub fn dumps(value: &Value) -> Result<String, Uncaught> {
    if frames(value) > MOST_DUMPS_DEPTH {
        return Err(Uncaught("RecursionError: maximum recursion depth exceeded".into()));
    }
    Ok(pyjson::dumps(value, pyjson::Style::default().indent(2)))
}

/// `json.dumps(value)`: one line, ", " and ": " between the parts.
pub fn dumps_compact(value: &Value) -> String {
    pyjson::dumps(value, pyjson::Style::default())
}

/// The Python calls json.dumps with an indent nests for `value` (without recursion, as deep as it is).
fn frames(value: &Value) -> usize {
    let mut most = 0;
    let mut pending = vec![(value, 0usize)];
    while let Some((value, above)) = pending.pop() {
        match value {
            Value::Float(_) => most = most.max(above + 1),
            Value::List(items) => {
                most = most.max(above + 1);
                pending.extend(items.iter().map(|item| (item, above + 1)));
            }
            Value::Map(pairs) => {
                most = most.max(above + 1);
                pending.extend(pairs.iter().map(|(_, item)| (item, above + 1)));
            }
            _ => {}
        }
    }
    most
}

/// Why json.loads gave no value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// It raised a ValueError: not JSON, or an integer of more than 4300 digits.
    Invalid,
    /// It raised RecursionError: containers nested deeper than its limit. The last line of the traceback.
    TooDeep(String),
}

impl LoadError {
    /// The error as Python's traceback ends, for callers that did not catch it.
    pub fn uncaught(self) -> Uncaught {
        match self {
            LoadError::Invalid => Uncaught("json.decoder.JSONDecodeError: Expecting value".into()),
            LoadError::TooDeep(text) => Uncaught(text),
        }
    }
}

/// `json.loads(text)` (thoron-common's pyjson) where Python's limit for nesting is `most_depth`: objects keep the
/// order their keys came in (a repeated key keeps its first place and takes the last value), NaN and Infinity are
/// read, integers of any size are kept exactly.
pub fn loads(text: &str, most_depth: usize) -> Result<Value, LoadError> {
    let read = pyjson::Read {
        most_depth,
        ..pyjson::Read::default()
    };
    match pyjson::loads_with(text, read) {
        Ok(value) => Ok(value),
        Err(error @ pyjson::Error::Recursion { .. }) => Err(LoadError::TooDeep(format!("RecursionError: {error}"))),
        Err(_) => Err(LoadError::Invalid),
    }
}
