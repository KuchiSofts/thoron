// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON as Python's `json` module reads and writes it: objects keep their order, numbers stay whole numbers or
//! floats, NaN and Infinity are read, a repeated key keeps its first place and its last value, and a broken
//! document is refused with the words and the position Python gives (`Expecting value: line 1 column 1 (char
//! 0)`). `dumps` writes `json.dumps(value, indent=..., ensure_ascii=...)` byte for byte. Values compare, print
//! (`str`, `repr`) and count as true as Python's do. A lone surrogate in a string is read as U+FFFD.

use crate::py::float_repr;
use std::collections::HashMap;

/// The deepest nesting read, about what Python's recursion limit lets its decoder reach.
pub const MOST_DEPTH: usize = 990;

#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    /// A whole number beyond i64, as its decimal text.
    BigInt(String),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Dict(Dict),
}

/// A JSON object: its keys in the order they came.
#[derive(Clone, Debug, Default)]
pub struct Dict(Vec<(String, Value)>);

impl Dict {
    pub fn new() -> Dict {
        Dict(Vec::new())
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        self.0.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// `d[key] = value`: a key already there keeps its place.
    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        match self.get_mut(&key) {
            Some(slot) => *slot = value,
            None => self.0.push((key, value)),
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(at).1)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.0.iter().map(|(k, v)| (k, v))
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.0.iter().map(|(k, _)| k)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<K: Into<String>> FromIterator<(K, Value)> for Dict {
    fn from_iter<I: IntoIterator<Item = (K, Value)>>(items: I) -> Dict {
        let mut dict = Dict::new();
        for (key, value) in items {
            dict.insert(key, value);
        }
        dict
    }
}

/// A number as Python does arithmetic with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Num {
    Int(i128),
    Float(f64),
}

impl Num {
    pub fn f64(self) -> f64 {
        match self {
            Num::Int(n) => n as f64,
            Num::Float(x) => x,
        }
    }

    pub fn plus(self, other: Num) -> Num {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a
                .checked_add(b)
                .map(Num::Int)
                .unwrap_or(Num::Float(a as f64 + b as f64)),
            _ => Num::Float(self.f64() + other.f64()),
        }
    }

    pub fn minus(self, other: Num) -> Num {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a
                .checked_sub(b)
                .map(Num::Int)
                .unwrap_or(Num::Float(a as f64 - b as f64)),
            _ => Num::Float(self.f64() - other.f64()),
        }
    }

    pub fn abs(self) -> Num {
        match self {
            Num::Int(n) => Num::Int(n.abs()),
            Num::Float(x) => Num::Float(x.abs()),
        }
    }

    pub fn lt(self, other: Num) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a < b,
            _ => self.f64() < other.f64(),
        }
    }

    pub fn same(self, other: Num) -> bool {
        match (self, other) {
            (Num::Int(a), Num::Int(b)) => a == b,
            _ => self.f64() == other.f64(),
        }
    }

    /// `str(n)`.
    pub fn text(self) -> String {
        match self {
            Num::Int(n) => n.to_string(),
            Num::Float(x) => float_repr(x),
        }
    }

    pub fn value(self) -> Value {
        match self {
            Num::Int(n) => match i64::try_from(n) {
                Ok(n) => Value::Int(n),
                Err(_) => Value::BigInt(n.to_string()),
            },
            Num::Float(x) => Value::Float(x),
        }
    }
}

impl Value {
    pub fn str(text: impl Into<String>) -> Value {
        Value::Str(text.into())
    }

    pub fn as_dict(&self) -> Option<&Dict> {
        match self {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_dict_mut(&mut self) -> Option<&mut Dict> {
        match self {
            Value::Dict(d) => Some(d),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&Vec<Value>> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// `d.get(key)` of an object; None for a missing key or anything that is no object.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_dict()?.get(key)
    }

    /// The number, when the value is one (a bool counts as 0 or 1, as in Python).
    pub fn num(&self) -> Option<Num> {
        match self {
            Value::Bool(b) => Some(Num::Int(i128::from(*b))),
            Value::Int(n) => Some(Num::Int(i128::from(*n))),
            Value::BigInt(text) => Some(
                text.parse::<i128>()
                    .map(Num::Int)
                    .unwrap_or_else(|_| Num::Float(text.parse::<f64>().unwrap_or(f64::NAN))),
            ),
            Value::Float(x) => Some(Num::Float(*x)),
            _ => None,
        }
    }

    /// `isinstance(v, (int, float))`.
    pub fn is_number(&self) -> bool {
        self.num().is_some()
    }

    /// Whether Python counts the value as true.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::BigInt(_) => true,
            Value::Float(x) => *x != 0.0,
            Value::Str(text) => !text.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Dict(d) => !d.is_empty(),
        }
    }

    /// The type's name, as Python's error messages give it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) | Value::BigInt(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Dict(_) => "dict",
        }
    }

    /// `str(v)`, as an f-string prints it.
    pub fn text(&self) -> String {
        match self {
            Value::Str(text) => text.clone(),
            other => other.repr(),
        }
    }

    /// `repr(v)`.
    pub fn repr(&self) -> String {
        match self {
            Value::Null => "None".into(),
            Value::Bool(b) => if *b { "True" } else { "False" }.into(),
            Value::Int(n) => n.to_string(),
            Value::BigInt(text) => text.clone(),
            Value::Float(x) => float_repr(*x),
            Value::Str(text) => crate::py::repr(text),
            Value::List(items) => format!("[{}]", items.iter().map(Value::repr).collect::<Vec<_>>().join(", ")),
            Value::Dict(d) => format!(
                "{{{}}}",
                d.iter()
                    .map(|(k, v)| format!("{}: {}", crate::py::repr(k), v.repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

/// `a == b` in Python: numbers of any kind by value, objects without regard to the order of their keys.
pub fn eq(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (a.num(), b.num()) {
        return x.same(y);
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::List(x), Value::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq(p, q)),
        (Value::Dict(x), Value::Dict(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| eq(v, w)))
        }
        _ => false,
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Value) -> bool {
        eq(self, other)
    }
}

/// A document Python would not read: the text of the exception (a JSONDecodeError, or a ValueError for a whole
/// number too long) and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    pub kind: &'static str,
    pub text: String,
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value, DecodeError> {
    let fail = |msg: &str, at: usize| DecodeError {
        kind: "json.decoder.JSONDecodeError",
        text: position(text, msg, at),
    };
    if text.starts_with('\u{feff}') {
        return Err(fail("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let b = text.as_bytes();
    let start = skip_ws(b, 0);
    let mut parser = Parser { b, depth: 0 };
    let (value, end) = match parser.value(start) {
        Ok(found) => found,
        Err(Fault::Stop(at)) => return Err(fail("Expecting value", at)),
        Err(Fault::Msg(msg, at)) => return Err(fail(msg, at)),
        Err(Fault::Plain(kind, text)) => return Err(DecodeError { kind, text }),
    };
    let end = skip_ws(b, end);
    if end != b.len() {
        return Err(fail("Extra data", end));
    }
    Ok(value)
}

/// "msg: line L column C (char P)", the position in characters as Python counts them.
fn position(text: &str, msg: &str, at: usize) -> String {
    let before = &text[..at.min(text.len())];
    let pos = before.chars().count();
    let line = before.matches('\n').count() + 1;
    let column = match before.rfind('\n') {
        Some(nl) => before[nl + 1..].chars().count() + 1,
        None => pos + 1,
    };
    format!("{msg}: line {line} column {column} (char {pos})")
}

enum Fault {
    /// StopIteration: no value at this byte.
    Stop(usize),
    Msg(&'static str, usize),
    Plain(&'static str, String),
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

struct Parser<'a> {
    b: &'a [u8],
    depth: usize,
}

impl Parser<'_> {
    fn value(&mut self, i: usize) -> Result<(Value, usize), Fault> {
        let b = self.b;
        let Some(&c) = b.get(i) else {
            return Err(Fault::Stop(i));
        };
        let word = |w: &[u8]| b[i..].starts_with(w) && i + w.len() < b.len() + 1;
        match c {
            b'"' => {
                let (text, end) = self.string(i + 1)?;
                Ok((Value::Str(text), end))
            }
            b'{' | b'[' => {
                if self.depth >= MOST_DEPTH {
                    let what = if c == b'{' { "object" } else { "array" };
                    return Err(Fault::Plain(
                        "RecursionError",
                        format!("maximum recursion depth exceeded while decoding a JSON {what} from a unicode string"),
                    ));
                }
                self.depth += 1;
                let found = if c == b'{' {
                    self.object(i + 1)
                } else {
                    self.array(i + 1)
                };
                self.depth -= 1;
                found
            }
            b'n' if word(b"null") => Ok((Value::Null, i + 4)),
            b't' if word(b"true") => Ok((Value::Bool(true), i + 4)),
            b'f' if word(b"false") => Ok((Value::Bool(false), i + 5)),
            b'N' if word(b"NaN") => Ok((Value::Float(f64::NAN), i + 3)),
            b'I' if word(b"Infinity") => Ok((Value::Float(f64::INFINITY), i + 8)),
            b'-' if word(b"-Infinity") => Ok((Value::Float(f64::NEG_INFINITY), i + 9)),
            _ => self.number(i),
        }
    }

    fn object(&mut self, mut i: usize) -> Result<(Value, usize), Fault> {
        let b = self.b;
        let mut pairs: Vec<(String, Value)> = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        i = skip_ws(b, i);
        if b.get(i) != Some(&b'}') {
            loop {
                if b.get(i) != Some(&b'"') {
                    return Err(Fault::Msg("Expecting property name enclosed in double quotes", i));
                }
                let (key, after) = self.string(i + 1)?;
                i = skip_ws(b, after);
                if b.get(i) != Some(&b':') {
                    return Err(Fault::Msg("Expecting ':' delimiter", i));
                }
                i = skip_ws(b, i + 1);
                let (value, after) = self.value(i)?;
                match seen.get(&key) {
                    Some(&at) => pairs[at].1 = value,
                    None => {
                        seen.insert(key.clone(), pairs.len());
                        pairs.push((key, value));
                    }
                }
                i = skip_ws(b, after);
                if b.get(i) == Some(&b'}') {
                    break;
                }
                if b.get(i) != Some(&b',') {
                    return Err(Fault::Msg("Expecting ',' delimiter", i));
                }
                i = skip_ws(b, i + 1);
            }
        }
        Ok((Value::Dict(Dict(pairs)), i + 1))
    }

    fn array(&mut self, mut i: usize) -> Result<(Value, usize), Fault> {
        let b = self.b;
        let mut items = Vec::new();
        i = skip_ws(b, i);
        if b.get(i) != Some(&b']') {
            loop {
                let (value, after) = self.value(i)?;
                items.push(value);
                i = skip_ws(b, after);
                if b.get(i) == Some(&b']') {
                    break;
                }
                if b.get(i) != Some(&b',') {
                    return Err(Fault::Msg("Expecting ',' delimiter", i));
                }
                i = skip_ws(b, i + 1);
            }
        }
        Ok((Value::List(items), i + 1))
    }

    /// The string whose text starts at `b[start]` (after its quote), and the index after its closing quote.
    fn string(&self, start: usize) -> Result<(String, usize), Fault> {
        let b = self.b;
        let begin = start - 1;
        let mut out: Vec<u16> = Vec::new();
        let mut raw = String::new();
        let mut i = start;
        let flush = |out: &mut Vec<u16>, raw: &mut String| {
            if !out.is_empty() {
                raw.push_str(&String::from_utf16_lossy(out));
                out.clear();
            }
        };
        loop {
            let mut j = i;
            while j < b.len() && b[j] != b'"' && b[j] != b'\\' {
                if b[j] <= 0x1f {
                    return Err(Fault::Msg("Invalid control character at", j));
                }
                j += 1;
            }
            if j >= b.len() {
                return Err(Fault::Msg("Unterminated string starting at", begin));
            }
            if j > i {
                flush(&mut out, &mut raw);
                // the bytes come from a &str and end before an ASCII byte: whole characters
                raw.push_str(std::str::from_utf8(&b[i..j]).unwrap_or(""));
            }
            if b[j] == b'"' {
                flush(&mut out, &mut raw);
                return Ok((raw, j + 1));
            }
            // a backslash
            let Some(&escape) = b.get(j + 1) else {
                return Err(Fault::Msg("Unterminated string starting at", begin));
            };
            if escape != b'u' {
                let c = match escape {
                    b'"' => '"',
                    b'\\' => '\\',
                    b'/' => '/',
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    b'n' => '\n',
                    b'r' => '\r',
                    b't' => '\t',
                    _ => return Err(Fault::Msg("Invalid \\escape", j)),
                };
                flush(&mut out, &mut raw);
                raw.push(c);
                i = j + 2;
                continue;
            }
            let first = j + 2;
            let mut end = first + 4;
            if end >= b.len() {
                return Err(Fault::Msg("Invalid \\uXXXX escape", j + 1));
            }
            let Some(unit) = hex4(&b[first..end]) else {
                return Err(Fault::Msg("Invalid \\uXXXX escape", j + 1));
            };
            out.push(unit);
            if (0xD800..0xDC00).contains(&unit) && end + 6 < b.len() && b[end] == b'\\' && b[end + 1] == b'u' {
                let Some(low) = hex4(&b[end + 2..end + 6]) else {
                    return Err(Fault::Msg("Invalid \\uXXXX escape", end + 1));
                };
                if (0xDC00..0xE000).contains(&low) {
                    out.push(low);
                    end += 6;
                }
            }
            i = end;
        }
    }

    fn number(&self, start: usize) -> Result<(Value, usize), Fault> {
        let b = self.b;
        let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
        let mut i = start;
        if b.get(i) == Some(&b'-') {
            i += 1;
            if i >= b.len() {
                return Err(Fault::Stop(start));
            }
        }
        match b.get(i) {
            Some(b'1'..=b'9') => {
                i += 1;
                while digit(i) {
                    i += 1;
                }
            }
            Some(b'0') => i += 1,
            _ => return Err(Fault::Stop(start)),
        }
        let mut float = false;
        if i + 1 < b.len() && b[i] == b'.' && digit(i + 1) {
            float = true;
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        if i + 1 < b.len() && (b[i] == b'e' || b[i] == b'E') {
            let e_start = i;
            i += 1;
            if i + 1 < b.len() && (b[i] == b'-' || b[i] == b'+') {
                i += 1;
            }
            while digit(i) {
                i += 1;
            }
            if b[i - 1].is_ascii_digit() {
                float = true;
            } else {
                i = e_start;
            }
        }
        let text = std::str::from_utf8(&b[start..i]).unwrap_or("0");
        if float {
            return Ok((Value::Float(text.parse().unwrap_or(f64::NAN)), i));
        }
        let digits = text.trim_start_matches('-').len();
        if digits > 4300 {
            return Err(Fault::Plain(
                "ValueError",
                format!(
                    "Exceeds the limit (4300 digits) for integer string conversion: value has {digits} digits; use \
                     sys.set_int_max_str_digits() to increase the limit"
                ),
            ));
        }
        let value = match text.parse::<i64>() {
            Ok(n) => Value::Int(n),
            Err(_) => Value::BigInt(text.to_string()),
        };
        Ok((value, i))
    }
}

fn hex4(digits: &[u8]) -> Option<u16> {
    let mut unit = 0u16;
    for d in digits {
        unit = unit * 16 + (*d as char).to_digit(16)? as u16;
    }
    Some(unit)
}

/// `json.dumps(value, indent=indent, ensure_ascii=ensure_ascii)`.
pub fn dumps(value: &Value, indent: Option<usize>, ensure_ascii: bool) -> String {
    let mut out = String::new();
    write(&mut out, value, indent, ensure_ascii, 0);
    out
}

fn write(out: &mut String, value: &Value, indent: Option<usize>, ascii: bool, level: usize) {
    let item_sep = if indent.is_some() { "," } else { ", " };
    let newline = |out: &mut String, level: usize| {
        if let Some(width) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(width * level));
        }
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::BigInt(text) => out.push_str(text),
        Value::Float(x) => out.push_str(&if x.is_nan() {
            "NaN".to_string()
        } else if x.is_infinite() {
            if *x > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
        } else {
            float_repr(*x)
        }),
        Value::Str(text) => quote(out, text, ascii),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Dict(d) if d.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(item_sep);
                }
                newline(out, level + 1);
                write(out, item, indent, ascii, level + 1);
            }
            newline(out, level);
            out.push(']');
        }
        Value::Dict(d) => {
            out.push('{');
            for (n, (key, item)) in d.iter().enumerate() {
                if n > 0 {
                    out.push_str(item_sep);
                }
                newline(out, level + 1);
                quote(out, key, ascii);
                out.push_str(": ");
                write(out, item, indent, ascii, level + 1);
            }
            newline(out, level);
            out.push('}');
        }
    }
}

fn quote(out: &mut String, text: &str, ascii: bool) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\0'..='\u{1f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            ' '..='~' => out.push(c),
            _ if !ascii => out.push(c),
            _ => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// Builds an object from (key, value) pairs.
#[macro_export]
macro_rules! dict {
    ($($key:expr => $value:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut d = $crate::pyjson::Dict::new();
        $(d.insert($key, $crate::pyjson::Value::from($value));)*
        $crate::pyjson::Value::Dict(d)
    }};
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Int(n)
    }
}

impl From<i32> for Value {
    fn from(n: i32) -> Value {
        Value::Int(i64::from(n))
    }
}

impl From<u32> for Value {
    fn from(n: u32) -> Value {
        Value::Int(i64::from(n))
    }
}

impl From<usize> for Value {
    fn from(n: usize) -> Value {
        Value::Int(n as i64)
    }
}

impl From<f64> for Value {
    fn from(x: f64) -> Value {
        Value::Float(x)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Str(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Str(text)
    }
}

impl From<Dict> for Value {
    fn from(d: Dict) -> Value {
        Value::Dict(d)
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Value {
        Value::List(items)
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(item: Option<T>) -> Value {
        item.map(Into::into).unwrap_or(Value::Null)
    }
}
