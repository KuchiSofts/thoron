// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's values as the two tools held them: what json.loads made of a page's result (any JSON), the dicts the
//! tools built around it, and what Python does with them: json.dumps, repr(), str(), ==, truth, sum() and int().
//! JSON is read and written by thoron-common's pyjson.

use crate::tables::{DIGIT_ZEROS, SPACES};
use crate::Uncaught;
use std::cmp::Ordering;
use std::fmt;
use thoron_common::{pyjson, python};

/// The deepest nesting json.loads reads in the tools' own code (Python 3.12's C recursion limit, measured there).
pub const MOST_DEPTH: usize = pyjson::MOST_DEPTH;
/// The same in the local server's request handler, which Python runs a few calls deeper.
pub const MOST_DEPTH_IN_HANDLER: usize = 2992;
/// How deep `json.dumps(..., indent=2)` in the tools' main() goes before Python's recursion limit stops it: a
/// container counts one, a float one more (Python formats it in a function of its own).
pub const MOST_DUMPS_DEPTH: usize = 995;
/// The longest integer Python reads (`sys.get_int_max_str_digits()`).
const MOST_INT_DIGITS: usize = 4300;

/// A Python str. Its code points are held as UTF-8 holds them, a lone surrogate (JSON's "\ud800" makes one, and
/// so can a file name) written the way UTF-8 writes any other code point of its size.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PyStr(Vec<u8>);

impl PyStr {
    pub fn new() -> PyStr {
        PyStr(Vec::new())
    }

    pub fn from_code_points(code_points: impl IntoIterator<Item = u32>) -> PyStr {
        let mut text = PyStr::new();
        for cp in code_points {
            text.push(cp);
        }
        text
    }

    pub fn push(&mut self, cp: u32) {
        push_code_point(&mut self.0, cp);
    }

    pub fn push_str(&mut self, text: &str) {
        self.0.extend_from_slice(text.as_bytes());
    }

    pub fn push_py(&mut self, text: &PyStr) {
        self.0.extend_from_slice(&text.0);
    }

    pub fn code_points(&self) -> CodePoints<'_> {
        CodePoints { bytes: &self.0, at: 0 }
    }

    /// The text in UTF-8, a lone surrogate in UTF-8's form for its size (Python's "surrogatepass").
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// The text, when it holds no lone surrogate.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// The text, a lone surrogate as U+FFFD.
    pub fn to_string_lossy(&self) -> String {
        self.code_points()
            .map(|cp| char::from_u32(cp).unwrap_or('\u{fffd}'))
            .collect()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The number of code points (Python's len()).
    pub fn len(&self) -> usize {
        self.code_points().count()
    }

    /// Python's repr() of the text.
    pub fn repr(&self) -> String {
        if let Some(text) = self.as_str() {
            return python::repr(text);
        }
        // lone surrogates: stand-ins that repr leaves alone, then Python's \udxxx in their place
        let points: Vec<u32> = self.code_points().collect();
        let marker = (0xF0000..0x110000)
            .find(|c| !points.contains(c))
            .and_then(char::from_u32)
            .unwrap_or('\u{f0000}');
        let mut text = String::new();
        let mut surrogates = Vec::new();
        for cp in points {
            match char::from_u32(cp) {
                Some(c) => text.push(c),
                None => {
                    surrogates.push(cp);
                    text.push(marker);
                }
            }
        }
        let mut next = surrogates.into_iter();
        let mut out = String::new();
        for c in python::repr(&text).chars() {
            if c == marker {
                if let Some(cp) = next.next() {
                    out.push_str(&format!("\\u{cp:04x}"));
                    continue;
                }
            }
            out.push(c);
        }
        out
    }
}

impl From<&str> for PyStr {
    fn from(text: &str) -> PyStr {
        PyStr(text.as_bytes().to_vec())
    }
}

impl From<String> for PyStr {
    fn from(text: String) -> PyStr {
        PyStr(text.into_bytes())
    }
}

impl fmt::Debug for PyStr {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

/// The code points of a [`PyStr`].
pub struct CodePoints<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Iterator for CodePoints<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let first = u32::from(*self.bytes.get(self.at)?);
        let (len, mut cp) = match first {
            0..=0x7F => (1, first),
            0xC0..=0xDF => (2, first & 0x1F),
            0xE0..=0xEF => (3, first & 0x0F),
            _ => (4, first & 0x07),
        };
        for i in 1..len {
            cp = (cp << 6) | (u32::from(self.bytes[self.at + i]) & 0x3F);
        }
        self.at += len;
        Some(cp)
    }
}

fn push_code_point(out: &mut Vec<u8>, cp: u32) {
    if cp < 0x80 {
        out.push(cp as u8);
    } else if cp < 0x800 {
        out.extend([0xC0 | (cp >> 6) as u8, 0x80 | (cp & 0x3F) as u8]);
    } else if cp < 0x10000 {
        out.extend([
            0xE0 | (cp >> 12) as u8,
            0x80 | ((cp >> 6) & 0x3F) as u8,
            0x80 | (cp & 0x3F) as u8,
        ]);
    } else {
        out.extend([
            0xF0 | (cp >> 18) as u8,
            0x80 | ((cp >> 12) & 0x3F) as u8,
            0x80 | ((cp >> 6) & 0x3F) as u8,
            0x80 | (cp & 0x3F) as u8,
        ]);
    }
}

/// A Python int, of any size.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Int {
    negative: bool,
    /// The digits without leading zeros: "0" for zero, which is never negative.
    digits: String,
}

impl Int {
    pub fn new(value: i64) -> Int {
        Int::from_digits(value < 0, &value.unsigned_abs().to_string())
    }

    /// The number written with ASCII `digits` (leading zeros allowed).
    pub fn from_digits(negative: bool, digits: &str) -> Int {
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() {
            return Int {
                negative: false,
                digits: "0".into(),
            };
        }
        Int {
            negative,
            digits: digits.into(),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.digits == "0"
    }

    pub fn is_negative(&self) -> bool {
        self.negative
    }

    pub fn to_i64(&self) -> Option<i64> {
        self.to_string().parse().ok()
    }

    /// float(self), correctly rounded; None where Python raises OverflowError (int too large to convert to float).
    pub fn to_f64(&self) -> Option<f64> {
        let value: f64 = self.to_string().parse().ok()?;
        value.is_finite().then_some(value)
    }

    pub fn add(&self, other: &Int) -> Int {
        if self.negative == other.negative {
            return Int::from_digits(self.negative, &add_digits(&self.digits, &other.digits));
        }
        match cmp_digits(&self.digits, &other.digits) {
            Ordering::Equal => Int::new(0),
            Ordering::Greater => Int::from_digits(self.negative, &sub_digits(&self.digits, &other.digits)),
            Ordering::Less => Int::from_digits(other.negative, &sub_digits(&other.digits, &self.digits)),
        }
    }

    /// Whether Python's `self == value` holds: exactly, as Python compares an int with a float.
    pub fn equals_float(&self, value: f64) -> bool {
        if !value.is_finite() || value.fract() != 0.0 {
            return false;
        }
        let text = format!("{value:.0}");
        let (negative, digits) = match text.strip_prefix('-') {
            Some(digits) => (true, digits),
            None => (false, text.as_str()),
        };
        *self == Int::from_digits(negative, digits)
    }
}

fn cmp_digits(a: &str, b: &str) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn add_digits(a: &str, b: &str) -> String {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut out = Vec::new();
    let mut carry = 0;
    for i in 0..a.len().max(b.len()) {
        let x = if i < a.len() { a[a.len() - 1 - i] - b'0' } else { 0 };
        let y = if i < b.len() { b[b.len() - 1 - i] - b'0' } else { 0 };
        let sum = x + y + carry;
        out.push(b'0' + sum % 10);
        carry = sum / 10;
    }
    if carry > 0 {
        out.push(b'0' + carry);
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// `a - b` for `a >= b`.
fn sub_digits(a: &str, b: &str) -> String {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut out = Vec::new();
    let mut borrow = 0;
    for i in 0..a.len() {
        let x = i16::from(a[a.len() - 1 - i] - b'0');
        let y = if i < b.len() {
            i16::from(b[b.len() - 1 - i] - b'0')
        } else {
            0
        };
        let mut diff = x - y - borrow;
        borrow = 0;
        if diff < 0 {
            diff += 10;
            borrow = 1;
        }
        out.push(b'0' + diff as u8);
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

impl Ord for Int {
    fn cmp(&self, other: &Int) -> Ordering {
        match (self.negative, other.negative) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_digits(&self.digits, &other.digits),
            (true, true) => cmp_digits(&other.digits, &self.digits),
        }
    }
}

impl PartialOrd for Int {
    fn partial_cmp(&self, other: &Int) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Int {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.negative {
            f.write_str("-")?;
        }
        f.write_str(&self.digits)
    }
}

impl fmt::Debug for Int {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

fn is_space(cp: u32) -> bool {
    SPACES.binary_search(&cp).is_ok()
}

/// The value of a Unicode decimal digit (what Python's \d and int() take).
pub fn decimal(cp: u32) -> Option<u8> {
    let at = match DIGIT_ZEROS.binary_search(&cp) {
        Ok(at) => at,
        Err(0) => return None,
        Err(after) => after - 1,
    };
    let offset = cp - DIGIT_ZEROS[at];
    (offset < 10).then_some(offset as u8)
}

/// The text as Python's str.split() splits it: on runs of white space.
pub fn split_whitespace(text: &[u32]) -> Vec<&[u32]> {
    text.split(|cp| is_space(*cp)).filter(|word| !word.is_empty()).collect()
}

/// Python's `int(text)`: the number, or the text of the ValueError it raises.
pub fn py_int(text: &PyStr) -> Result<Int, String> {
    // as Python does: Unicode white space and digits made ASCII first, the rest of a non-ASCII text cut off
    let mut ascii = Vec::new();
    for cp in text.code_points() {
        if cp < 127 {
            ascii.push(cp as u8);
        } else if is_space(cp) {
            ascii.push(b' ');
        } else if let Some(digit) = decimal(cp) {
            ascii.push(b'0' + digit);
        } else {
            ascii.push(b'?');
            break;
        }
    }
    let invalid = || {
        let repr: String = text.repr().chars().take(200).collect();
        format!("invalid literal for int() with base 10: {repr}")
    };
    let c_space = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r');
    // the C string ends at a NUL
    let end = ascii.iter().position(|c| *c == 0).unwrap_or(ascii.len());
    let s = &ascii[..end];
    let mut i = s.iter().position(|c| !c_space(c)).unwrap_or(s.len());
    let negative = match s.get(i) {
        Some(b'-') => {
            i += 1;
            true
        }
        Some(b'+') => {
            i += 1;
            false
        }
        _ => false,
    };
    if s.get(i) == Some(&b'_') {
        return Err(invalid());
    }
    let mut digits = String::new();
    let mut prev = 0u8;
    while let Some(&c) = s.get(i) {
        if c == b'_' {
            if prev == b'_' {
                return Err(invalid());
            }
        } else if c.is_ascii_digit() {
            digits.push(c as char);
        } else {
            break;
        }
        prev = c;
        i += 1;
    }
    if prev == b'_' || digits.is_empty() {
        return Err(invalid());
    }
    while s.get(i).is_some_and(c_space) {
        i += 1;
    }
    if i != s.len() {
        return Err(invalid());
    }
    if digits.len() > MOST_INT_DIGITS {
        return Err(format!(
            "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {} digits; use \
             sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        ));
    }
    if end != ascii.len() {
        return Err(invalid());
    }
    Ok(Int::from_digits(negative, &digits))
}

/// repr() of a float, which str() and json.dumps also write: the shortest digits that read back as the same
/// number, with an exponent below 1e-4 and from 1e16 on.
pub fn float_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    let scientific = format!("{value:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if !(-4..16).contains(&exponent) {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&format!(
            "e{}{:02}",
            if exponent < 0 { '-' } else { '+' },
            exponent.abs()
        ));
    } else if exponent < 0 {
        out.push_str("0.");
        out.push_str(&"0".repeat((-exponent - 1) as usize));
        out.push_str(&digits);
    } else {
        let whole = exponent as usize + 1;
        if digits.len() > whole {
            out.push_str(&digits[..whole]);
            out.push('.');
            out.push_str(&digits[whole..]);
        } else {
            out.push_str(&digits);
            out.push_str(&"0".repeat(whole - digits.len()));
            out.push_str(".0");
        }
    }
    out
}

/// A Python dict with str keys: in the order the keys came first, a key set again keeping its place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dict(Vec<(PyStr, Value)>);

impl Dict {
    pub fn new() -> Dict {
        Dict(Vec::new())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.get_py(&PyStr::from(key))
    }

    pub fn get_py(&self, key: &PyStr) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, value)| value)
    }

    /// `dict[key] = value`.
    pub fn set(&mut self, key: impl Into<PyStr>, value: impl Into<Value>) {
        let (key, value) = (key.into(), value.into());
        match self.0.iter_mut().find(|(k, _)| *k == key) {
            Some(pair) => pair.1 = value,
            None => self.0.push((key, value)),
        }
    }

    pub fn iter(&self) -> std::slice::Iter<'_, (PyStr, Value)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A Python value as JSON gives it, and the dicts and lists the tools built.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(Int),
    Float(f64),
    Str(PyStr),
    List(Vec<Value>),
    Dict(Dict),
}

impl From<bool> for Value {
    fn from(value: bool) -> Value {
        Value::Bool(value)
    }
}

impl From<Int> for Value {
    fn from(value: Int) -> Value {
        Value::Int(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Value {
        Value::Int(Int::new(value))
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Value {
        Value::Float(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Value {
        Value::Str(value.into())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Value {
        Value::Str(value.into())
    }
}

impl From<PyStr> for Value {
    fn from(value: PyStr) -> Value {
        Value::Str(value)
    }
}

impl From<Dict> for Value {
    fn from(value: Dict) -> Value {
        Value::Dict(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Value {
        Value::List(value)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Value {
        value.map_or(Value::None, Into::into)
    }
}

/// A number for Python's arithmetic and comparisons (a bool is the int 0 or 1).
#[derive(Clone, Debug)]
enum Num {
    Int(Int),
    Float(f64),
}

impl Num {
    fn value(self) -> Value {
        match self {
            Num::Int(value) => Value::Int(value),
            Num::Float(value) => Value::Float(value),
        }
    }
}

fn number(value: &Value) -> Option<Num> {
    match value {
        Value::Bool(value) => Some(Num::Int(Int::new(i64::from(*value)))),
        Value::Int(value) => Some(Num::Int(value.clone())),
        Value::Float(value) => Some(Num::Float(*value)),
        _ => None,
    }
}

fn int_to_float(value: &Int) -> Result<f64, Uncaught> {
    value
        .to_f64()
        .ok_or_else(|| Uncaught("OverflowError: int too large to convert to float".into()))
}

impl Value {
    pub fn text(text: &str) -> Value {
        Value::Str(text.into())
    }

    pub fn int(value: i64) -> Value {
        Value::Int(Int::new(value))
    }

    /// The name of the value's Python type.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::None => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Dict(_) => "dict",
        }
    }

    /// Whether Python counts the value as true.
    pub fn truthy(&self) -> bool {
        match self {
            Value::None => false,
            Value::Bool(value) => *value,
            Value::Int(value) => !value.is_zero(),
            Value::Float(value) => *value != 0.0,
            Value::Str(text) => !text.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Dict(pairs) => !pairs.is_empty(),
        }
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Value::Dict(dict) => Some(dict),
            _ => None,
        }
    }

    /// `value.get(key)`: AttributeError on anything but a dict.
    pub fn get(&self, key: &str) -> Result<Option<&Value>, Uncaught> {
        match self {
            Value::Dict(dict) => Ok(dict.get(key)),
            other => Err(Uncaught(format!(
                "AttributeError: '{}' object has no attribute 'get'",
                other.type_name()
            ))),
        }
    }

    /// `value[key]` with a str key.
    pub fn index(&self, key: &str) -> Result<&Value, Uncaught> {
        match self {
            Value::Dict(dict) => dict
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

    /// Python's `self == other`.
    pub fn py_eq(&self, other: &Value) -> bool {
        if let (Some(a), Some(b)) = (number(self), number(other)) {
            return match (a, b) {
                (Num::Int(a), Num::Int(b)) => a == b,
                (Num::Int(a), Num::Float(b)) | (Num::Float(b), Num::Int(a)) => a.equals_float(b),
                (Num::Float(a), Num::Float(b)) => a == b,
            };
        }
        match (self, other) {
            (Value::None, Value::None) => true,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a), Value::List(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.py_eq(y)),
            (Value::Dict(a), Value::Dict(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get_py(k).is_some_and(|w| v.py_eq(w)))
            }
            _ => false,
        }
    }

    /// Python's repr().
    pub fn repr(&self) -> String {
        let mut out = String::new();
        write_repr(&mut out, self);
        out
    }

    /// Python's str(): a str's own text, the repr() of anything else.
    pub fn to_py_str(&self) -> PyStr {
        match self {
            Value::Str(text) => text.clone(),
            other => other.repr().into(),
        }
    }
}

fn write_repr(out: &mut String, value: &Value) {
    match value {
        Value::None => out.push_str("None"),
        Value::Bool(true) => out.push_str("True"),
        Value::Bool(false) => out.push_str("False"),
        Value::Int(value) => out.push_str(&value.to_string()),
        Value::Float(value) => out.push_str(&float_repr(*value)),
        Value::Str(text) => out.push_str(&text.repr()),
        Value::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(", ");
                }
                write_repr(out, item);
            }
            out.push(']');
        }
        Value::Dict(pairs) => {
            out.push('{');
            for (n, (key, item)) in pairs.iter().enumerate() {
                if n > 0 {
                    out.push_str(", ");
                }
                out.push_str(&key.repr());
                out.push_str(": ");
                write_repr(out, item);
            }
            out.push('}');
        }
    }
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
        Value::Int(value) => value.to_i64().filter(|v| (LONG_MIN..=LONG_MAX).contains(v)),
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
        break add(Num::Int(Int::new(i_result)), item)?;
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
    Ok(pyjson::dumps(&to_json(value), pyjson::Style::default().indent(2)))
}

/// `json.dumps(value)`: one line, ", " and ": " between the parts.
pub fn dumps_compact(value: &Value) -> String {
    pyjson::dumps(&to_json(value), pyjson::Style::default())
}

/// The Python calls json.dumps with an indent nests for `value`.
fn frames(value: &Value) -> usize {
    match value {
        Value::Float(_) => 1,
        Value::List(items) => 1 + items.iter().map(frames).max().unwrap_or(0),
        Value::Dict(pairs) => 1 + pairs.iter().map(|(_, v)| frames(v)).max().unwrap_or(0),
        _ => 0,
    }
}

/// The value as thoron-common's pyjson holds it, to be written; without recursion, as deep as it is.
fn to_json(value: &Value) -> pyjson::Value {
    enum Step<'a> {
        Visit(&'a Value),
        List(usize),
        Dict(&'a Dict),
    }
    let mut steps = vec![Step::Visit(value)];
    let mut made: Vec<pyjson::Value> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Visit(Value::List(items)) => {
                steps.push(Step::List(items.len()));
                steps.extend(items.iter().rev().map(Step::Visit));
            }
            Step::Visit(Value::Dict(dict)) => {
                steps.push(Step::Dict(dict));
                steps.extend(dict.iter().rev().map(|(_, v)| Step::Visit(v)));
            }
            Step::Visit(scalar) => made.push(match scalar {
                Value::Bool(value) => pyjson::Value::Bool(*value),
                Value::Int(value) => pyjson::Value::Int(value.to_string()),
                Value::Float(value) => pyjson::Value::Float(*value),
                Value::Str(text) => pyjson::Value::Str(pyjson::Text::from_wtf8(text.0.clone())),
                _ => pyjson::Value::Null,
            }),
            Step::List(count) => {
                let items = made.split_off(made.len() - count);
                made.push(pyjson::Value::List(items));
            }
            Step::Dict(dict) => {
                let values = made.split_off(made.len() - dict.len());
                let keys = dict.iter().map(|(k, _)| pyjson::Text::from_wtf8(k.0.clone()));
                made.push(pyjson::Value::Map(keys.zip(values).collect()));
            }
        }
    }
    made.pop().unwrap_or(pyjson::Value::Null)
}

/// What json.loads gave, as the tools' value; without recursion, as deep as it is.
fn from_json(value: &pyjson::Value) -> Value {
    enum Step<'a> {
        Visit(&'a pyjson::Value),
        List(usize),
        Dict(&'a [(pyjson::Text, pyjson::Value)]),
    }
    let mut steps = vec![Step::Visit(value)];
    let mut made: Vec<Value> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Visit(pyjson::Value::List(items)) => {
                steps.push(Step::List(items.len()));
                steps.extend(items.iter().rev().map(Step::Visit));
            }
            Step::Visit(pyjson::Value::Map(pairs)) => {
                steps.push(Step::Dict(pairs));
                steps.extend(pairs.iter().rev().map(|(_, v)| Step::Visit(v)));
            }
            Step::Visit(scalar) => made.push(match scalar {
                pyjson::Value::Bool(value) => Value::Bool(*value),
                pyjson::Value::Int(digits) => Value::Int(Int::from_digits(
                    digits.starts_with('-'),
                    digits.trim_start_matches('-'),
                )),
                pyjson::Value::Float(value) => Value::Float(*value),
                pyjson::Value::Str(text) => Value::Str(PyStr(text.as_bytes().to_vec())),
                _ => Value::None,
            }),
            Step::List(count) => {
                let items = made.split_off(made.len() - count);
                made.push(Value::List(items));
            }
            Step::Dict(pairs) => {
                let values = made.split_off(made.len() - pairs.len());
                let keys = pairs.iter().map(|(k, _)| PyStr(k.as_bytes().to_vec()));
                made.push(Value::Dict(Dict(keys.zip(values).collect())));
            }
        }
    }
    made.pop().unwrap_or(Value::None)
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
        Ok(value) => Ok(from_json(&value)),
        Err(error @ pyjson::Error::Recursion { .. }) => Err(LoadError::TooDeep(format!("RecursionError: {error}"))),
        Err(_) => Err(LoadError::Invalid),
    }
}
