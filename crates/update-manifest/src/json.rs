// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON as Python 3.12's `json` module reads and writes it, with the values kept as Python keeps them: objects in
//! the order of their keys, whole numbers exact whatever their length, strings with any code point (a lone
//! surrogate too). The manifest needs more than `thoron_common::json` gives: the value of every key, a repeated
//! key and a fraction refused at the point Python refuses them, and Python's own words for what is not JSON.
//!
//! The reader never recurses: the open containers are a list, and like Python it stops at the 2998th level.

use std::fmt::Write as _;

/// How deep Python 3.12 reads nested arrays and objects.
pub const MOST_DEPTH: usize = 2997;
/// The longest whole number Python reads (`sys.get_int_max_str_digits()`).
const MOST_INT_DIGITS: usize = 4300;

/// A string as Python holds it: any code point, a lone surrogate too, kept in WTF-8 (UTF-8 that also writes the
/// surrogates).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Text(Vec<u8>);

impl Text {
    /// The text as a Rust string; None when it holds a lone surrogate.
    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    /// The code points, lone surrogates included.
    pub fn chars(&self) -> Vec<u32> {
        let b = &self.0;
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            let (c, n) = match b[i] {
                x if x < 0x80 => (x as u32, 1),
                x if x >= 0xF0 => (
                    ((x as u32 & 7) << 18)
                        | ((b[i + 1] as u32 & 63) << 12)
                        | ((b[i + 2] as u32 & 63) << 6)
                        | (b[i + 3] as u32 & 63),
                    4,
                ),
                x if x >= 0xE0 => (
                    ((x as u32 & 15) << 12) | ((b[i + 1] as u32 & 63) << 6) | (b[i + 2] as u32 & 63),
                    3,
                ),
                x => (((x as u32 & 31) << 6) | (b[i + 1] as u32 & 63), 2),
            };
            out.push(c);
            i += n;
        }
        out
    }

    fn push(&mut self, c: u32) {
        let b = &mut self.0;
        match c {
            0..=0x7F => b.push(c as u8),
            0x80..=0x7FF => b.extend([0xC0 | (c >> 6) as u8, 0x80 | (c & 63) as u8]),
            0x800..=0xFFFF => b.extend([
                0xE0 | (c >> 12) as u8,
                0x80 | ((c >> 6) & 63) as u8,
                0x80 | (c & 63) as u8,
            ]),
            _ => b.extend([
                0xF0 | (c >> 18) as u8,
                0x80 | ((c >> 12) & 63) as u8,
                0x80 | ((c >> 6) & 63) as u8,
                0x80 | (c & 63) as u8,
            ]),
        }
    }

    /// The number of code points, as Python's `len` counts them.
    pub fn len(&self) -> usize {
        self.0.iter().filter(|b| (**b & 0xC0) != 0x80).count()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        Text(text.as_bytes().to_vec())
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        Text(text.into_bytes())
    }
}

/// A value, as `json.loads` gives it.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    /// A whole number in its one written form (as Python's `str` writes it: no `-0`, no leading zero).
    Int(String),
    Float(f64),
    Str(Text),
    List(Vec<Value>),
    /// The keys in their order; a key is there once.
    Map(Vec<(Text, Value)>),
}

impl PartialEq for Value {
    /// Python's equality of what JSON gives: an object equals another with the same keys and values in any
    /// order, and 1 equals 1.0.
    fn eq(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => a
                .parse::<f64>()
                .is_ok_and(|a| a == *b && b.fract() == 0.0 && a.abs() < 9.0e15),
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a), Value::List(b)) => a == b,
            (Value::Map(a), Value::Map(b)) => {
                a.len() == b.len() && a.iter().all(|(key, value)| other.get_text(key) == Some(value))
            }
            _ => false,
        }
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Value {
        Value::Str(Text::from(text))
    }
}

impl From<String> for Value {
    fn from(text: String) -> Value {
        Value::Str(Text::from(text))
    }
}

impl From<i64> for Value {
    fn from(n: i64) -> Value {
        Value::Int(n.to_string())
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl Value {
    /// An object of these keys and values, in this order (a key given twice keeps its first place and its last
    /// value, as a Python dict does).
    pub fn map<K: Into<Text>>(pairs: impl IntoIterator<Item = (K, Value)>) -> Value {
        let mut out = Value::Map(Vec::new());
        for (key, value) in pairs {
            out.set(key, value);
        }
        out
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.get_text(&Text::from(key))
    }

    pub fn get_text(&self, key: &Text) -> Option<&Value> {
        match self {
            Value::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let key = Text::from(key);
        match self {
            Value::Map(pairs) => pairs.iter_mut().find(|(k, _)| *k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// `self[key] = value` of an object (nothing for anything else).
    pub fn set<K: Into<Text>>(&mut self, key: K, value: Value) {
        let key = key.into();
        if let Value::Map(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| *k == key) {
                Some(pair) => pair.1 = value,
                None => pairs.push((key, value)),
            }
        }
    }

    /// `del self[key]` of an object.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let key = Text::from(key);
        if let Value::Map(pairs) = self {
            if let Some(at) = pairs.iter().position(|(k, _)| *k == key) {
                return Some(pairs.remove(at).1);
            }
        }
        None
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => text.as_str(),
            _ => None,
        }
    }

    /// The whole number, when it is one that fits in 64 bits (never a bool).
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(digits) => digits.parse().ok(),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&Vec<(Text, Value)>> {
        match self {
            Value::Map(pairs) => Some(pairs),
            _ => None,
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Value::Map(_))
    }

    /// Whether Python counts the value as true.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(digits) => digits != "0",
            Value::Float(x) => *x != 0.0,
            Value::Str(text) => !text.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Map(pairs) => !pairs.is_empty(),
        }
    }
}

// --- reading -------------------------------------------------------------------------------------------------------

/// What the reader is told to refuse besides what is not JSON.
#[derive(Clone, Copy, Default)]
pub struct Strict {
    /// A fraction, an exponent, NaN or Infinity is refused (`parse_float` and `parse_constant` that raise).
    pub whole_numbers: bool,
    /// A key given twice in one object is refused (an `object_pairs_hook` that raises).
    pub single_keys: bool,
}

/// Why a text was not read.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadError {
    /// Not JSON: the message is `str()` of Python's exception (JSONDecodeError, RecursionError, ValueError).
    NotJson(String),
    /// With `whole_numbers`: a number that is not a whole number in digits.
    NotWhole,
    /// With `single_keys`: this key came twice.
    Duplicate(Text),
}

/// `json.loads(text)` with the refusals of `strict`.
pub fn loads(text: &str, strict: Strict) -> Result<Value, ReadError> {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() == Some(&'\u{feff}') {
        return Err(not_json(&chars, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let start = skip(&chars, 0);
    let (value, end) = Reader { s: &chars, strict }.value_at(start)?;
    let end = skip(&chars, end);
    if end != chars.len() {
        return Err(not_json(&chars, "Extra data", end));
    }
    Ok(value)
}

fn skip(s: &[char], mut i: usize) -> usize {
    while i < s.len() && matches!(s[i], ' ' | '\t' | '\n' | '\r') {
        i += 1;
    }
    i
}

/// Python's JSONDecodeError text: the message, then where.
fn not_json(s: &[char], message: &str, pos: usize) -> ReadError {
    let line = s[..pos].iter().filter(|c| **c == '\n').count() + 1;
    let column = match s[..pos].iter().rposition(|c| *c == '\n') {
        Some(newline) => pos - newline,
        None => pos + 1,
    };
    ReadError::NotJson(format!("{message}: line {line} column {column} (char {pos})"))
}

struct Reader<'a> {
    s: &'a [char],
    strict: Strict,
}

/// A container being read.
enum Open {
    List(Vec<Value>),
    Map(Vec<(Text, Value)>, Text),
}

/// Where a value is wanted: StopIteration in Python's scanner, which becomes "Expecting value".
struct Expecting(usize);

impl Reader<'_> {
    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn value_at(&self, start: usize) -> Result<(Value, usize), ReadError> {
        let mut stack: Vec<Open> = Vec::new();
        let mut i = start;
        loop {
            // a value starts at i: a scalar, or a container that opens
            let mut done = match self.at(i) {
                Some('{') | Some('[') => {
                    if stack.len() >= MOST_DEPTH {
                        let what = if self.at(i) == Some('{') { "object" } else { "array" };
                        return Err(ReadError::NotJson(format!(
                            "maximum recursion depth exceeded while decoding a JSON {what} from a unicode string"
                        )));
                    }
                    if self.at(i) == Some('[') {
                        let j = skip(self.s, i + 1);
                        if self.at(j) == Some(']') {
                            Some((Value::List(Vec::new()), j + 1))
                        } else {
                            stack.push(Open::List(Vec::new()));
                            i = j;
                            None
                        }
                    } else {
                        let j = skip(self.s, i + 1);
                        if self.at(j) == Some('}') {
                            Some((self.close_map(Vec::new())?, j + 1))
                        } else {
                            let (key, after) = self.key_at(j)?;
                            stack.push(Open::Map(Vec::new(), key));
                            i = after;
                            None
                        }
                    }
                }
                _ => match self.scalar_at(i) {
                    Ok(done) => Some(done),
                    Err(Ok(Expecting(at))) => return Err(not_json(self.s, "Expecting value", at)),
                    Err(Err(error)) => return Err(error),
                },
            };
            // a value ended: it goes into the innermost container, which may end too
            while let Some((value, end)) = done.take() {
                let Some(open) = stack.last_mut() else {
                    return Ok((value, end));
                };
                let j = skip(self.s, end);
                match open {
                    Open::List(items) => {
                        items.push(value);
                        match self.at(j) {
                            Some(']') => {
                                let Some(Open::List(items)) = stack.pop() else {
                                    unreachable!()
                                };
                                done = Some((Value::List(items), j + 1));
                            }
                            Some(',') => i = skip(self.s, j + 1),
                            _ => return Err(not_json(self.s, "Expecting ',' delimiter", j)),
                        }
                    }
                    Open::Map(pairs, key) => {
                        pairs.push((std::mem::take(key), value));
                        match self.at(j) {
                            Some('}') => {
                                let Some(Open::Map(pairs, _)) = stack.pop() else {
                                    unreachable!()
                                };
                                done = Some((self.close_map(pairs)?, j + 1));
                            }
                            Some(',') => {
                                let (next, after) = self.key_at(skip(self.s, j + 1))?;
                                *key = next;
                                i = after;
                            }
                            _ => return Err(not_json(self.s, "Expecting ',' delimiter", j)),
                        }
                    }
                }
            }
        }
    }

    /// A key, its `:` and the space after: (the key, where its value starts).
    fn key_at(&self, i: usize) -> Result<(Text, usize), ReadError> {
        if self.at(i) != Some('"') {
            return Err(not_json(self.s, "Expecting property name enclosed in double quotes", i));
        }
        let (key, after) = self.string_at(i + 1)?;
        let j = skip(self.s, after);
        if self.at(j) != Some(':') {
            return Err(not_json(self.s, "Expecting ':' delimiter", j));
        }
        Ok((key, skip(self.s, j + 1)))
    }

    /// An object from its pairs: the last value of a repeated key in the first one's place, or a refusal.
    fn close_map(&self, pairs: Vec<(Text, Value)>) -> Result<Value, ReadError> {
        let mut out: Vec<(Text, Value)> = Vec::with_capacity(pairs.len());
        for (key, value) in pairs {
            match out.iter_mut().find(|(k, _)| *k == key) {
                Some(_) if self.strict.single_keys => return Err(ReadError::Duplicate(key)),
                Some(pair) => pair.1 = value,
                None => out.push((key, value)),
            }
        }
        Ok(Value::Map(out))
    }

    /// A string, number or name at `i`; `Expecting` when there is none.
    fn scalar_at(&self, i: usize) -> Result<(Value, usize), Result<Expecting, ReadError>> {
        let s = self.s;
        let word = |w: &str| {
            let w: Vec<char> = w.chars().collect();
            s.len() > i + w.len() - 1 && s[i..i + w.len()] == w[..]
        };
        match self.at(i) {
            None => return Err(Ok(Expecting(i))),
            Some('"') => return self.string_at(i + 1).map(|(t, end)| (Value::Str(t), end)).map_err(Err),
            Some('n') if word("null") => return Ok((Value::Null, i + 4)),
            Some('t') if word("true") => return Ok((Value::Bool(true), i + 4)),
            Some('f') if word("false") => return Ok((Value::Bool(false), i + 5)),
            Some('N') if word("NaN") => return self.constant(f64::NAN, i + 3),
            Some('I') if word("Infinity") => return self.constant(f64::INFINITY, i + 8),
            Some('-') if word("-Infinity") => return self.constant(f64::NEG_INFINITY, i + 9),
            _ => {}
        }
        self.number_at(i)
    }

    fn constant(&self, value: f64, end: usize) -> Result<(Value, usize), Result<Expecting, ReadError>> {
        if self.strict.whole_numbers {
            return Err(Err(ReadError::NotWhole));
        }
        Ok((Value::Float(value), end))
    }

    /// `_match_number_unicode` of Python's scanner.
    fn number_at(&self, start: usize) -> Result<(Value, usize), Result<Expecting, ReadError>> {
        let s = self.s;
        let digit = |i: usize| s.get(i).is_some_and(|c| c.is_ascii_digit());
        let last = s.len() - 1;
        let mut i = start;
        if s[i] == '-' {
            i += 1;
            if i > last {
                return Err(Ok(Expecting(start)));
            }
        }
        if ('1'..='9').contains(&s[i]) {
            i += 1;
            while digit(i) {
                i += 1;
            }
        } else if s[i] == '0' {
            i += 1;
        } else {
            return Err(Ok(Expecting(start)));
        }
        let mut fraction = false;
        if i < last && s[i] == '.' && digit(i + 1) {
            fraction = true;
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        if i < last && (s[i] == 'e' || s[i] == 'E') {
            let e = i;
            i += 1;
            if i < last && (s[i] == '-' || s[i] == '+') {
                i += 1;
            }
            while digit(i) {
                i += 1;
            }
            if digit(i - 1) {
                fraction = true;
            } else {
                i = e;
            }
        }
        let text: String = s[start..i].iter().collect();
        if fraction {
            if self.strict.whole_numbers {
                return Err(Err(ReadError::NotWhole));
            }
            return Ok((Value::Float(text.parse().unwrap_or(f64::NAN)), i));
        }
        let digits = text.trim_start_matches('-').len();
        if digits > MOST_INT_DIGITS {
            return Err(Err(ReadError::NotJson(format!(
                "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {digits} \
                 digits; use sys.set_int_max_str_digits() to increase the limit"
            ))));
        }
        let text = if text == "-0" { "0".to_string() } else { text };
        Ok((Value::Int(text), i))
    }

    /// The string whose first character is at `start` (after its `"`), and the index after its closing `"`.
    fn string_at(&self, start: usize) -> Result<(Text, usize), ReadError> {
        let s = self.s;
        let begin = start - 1;
        let mut out = Text::default();
        let mut i = start;
        let hex4 = |at: usize| -> Option<u32> {
            let mut n = 0;
            for k in 0..4 {
                n = n * 16 + s.get(at + k)?.to_digit(16)?;
            }
            Some(n)
        };
        loop {
            let Some(&c) = s.get(i) else {
                return Err(not_json(s, "Unterminated string starting at", begin));
            };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {}
                c if (c as u32) <= 0x1f => return Err(not_json(s, "Invalid control character at", i)),
                c => {
                    out.push(c as u32);
                    i += 1;
                    continue;
                }
            }
            // an escape
            i += 1;
            let Some(&e) = s.get(i) else {
                return Err(not_json(s, "Unterminated string starting at", begin));
            };
            if e != 'u' {
                let c = match e {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(not_json(s, "Invalid \\escape", i - 1)),
                };
                out.push(c as u32);
                i += 1;
                continue;
            }
            // \uXXXX: four hex digits, which must be followed by at least one more character
            i += 1;
            let end = i + 4;
            if end >= s.len() {
                return Err(not_json(s, "Invalid \\uXXXX escape", i - 1));
            }
            let Some(mut c) = hex4(i) else {
                return Err(not_json(s, "Invalid \\uXXXX escape", end - 5));
            };
            i = end;
            if (0xD800..=0xDBFF).contains(&c) && end + 6 < s.len() && s[end] == '\\' && s[end + 1] == 'u' {
                let Some(low) = hex4(end + 2) else {
                    return Err(not_json(s, "Invalid \\uXXXX escape", end + 1));
                };
                if (0xDC00..=0xDFFF).contains(&low) {
                    c = 0x10000 + (((c - 0xD800) << 10) | (low - 0xDC00));
                    i = end + 6;
                }
            }
            out.push(c);
        }
    }
}

// --- writing -------------------------------------------------------------------------------------------------------

/// `json.dumps(text)`: in quotes, every character outside printable ASCII as an escape.
pub fn quote(text: &Text) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            0x20..=0x7E => out.push(c as u8 as char),
            0x10000.. => {
                let v = c - 0x10000;
                let _ = write!(out, "\\u{:04x}\\u{:04x}", 0xD800 + (v >> 10), 0xDC00 + (v & 0x3FF));
            }
            _ => {
                let _ = write!(out, "\\u{c:04x}");
            }
        }
    }
    out.push('"');
    out
}

/// How `dumps` writes.
#[derive(Clone, Copy)]
pub struct Style {
    /// Spaces a level; None writes everything on one line (`, ` and `: ` between).
    pub indent: Option<usize>,
    pub sort_keys: bool,
}

/// `json.dumps(value, ...)` with `ensure_ascii` and `allow_nan=False`: None for NaN and the infinities.
pub fn dumps(value: &Value, style: Style) -> Option<String> {
    let mut out = String::new();
    write_value(&mut out, value, style, 0)?;
    Some(out)
}

fn write_value(out: &mut String, value: &Value, style: Style, level: usize) -> Option<()> {
    let newline = |out: &mut String, level: usize| {
        if let Some(indent) = style.indent {
            out.push('\n');
            out.push_str(&" ".repeat(indent * level));
        }
    };
    let separator = if style.indent.is_some() { "," } else { ", " };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(digits) => out.push_str(digits),
        Value::Float(x) if !x.is_finite() => return None,
        Value::Float(x) => out.push_str(&float_repr(*x)),
        Value::Str(text) => out.push_str(&quote(text)),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(separator);
                }
                newline(out, level + 1);
                write_value(out, item, style, level + 1)?;
            }
            newline(out, level);
            out.push(']');
        }
        Value::Map(pairs) => {
            let mut order: Vec<&(Text, Value)> = pairs.iter().collect();
            if style.sort_keys {
                order.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (n, (key, item)) in order.into_iter().enumerate() {
                if n > 0 {
                    out.push_str(separator);
                }
                newline(out, level + 1);
                out.push_str(&quote(key));
                out.push_str(": ");
                write_value(out, item, style, level + 1)?;
            }
            newline(out, level);
            out.push('}');
        }
    }
    Some(())
}

/// Python's `repr` of a float: the shortest digits that read back, written as `float.__repr__` writes them.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    // "d.ddde-x" from Rust: the same shortest digits as Python's
    let scientific = format!("{x:e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if negative { "-" } else { "" };
    if !(-4..16).contains(&exponent) {
        let mut m = digits[..1].to_string();
        if digits.len() > 1 {
            m.push('.');
            m.push_str(&digits[1..]);
        }
        let e_sign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{m}e{e_sign}{:02}", exponent.abs());
    }
    let point = exponent + 1;
    if point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-point) as usize))
    } else if point as usize >= digits.len() {
        format!("{sign}{digits}{}.0", "0".repeat(point as usize - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point as usize], &digits[point as usize..])
    }
}

/// Python's `repr` (and `str`) of a value as JSON gives it: `{'name': 'x', 'n': [1, True, None]}`.
pub fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Int(digits) => digits.clone(),
        Value::Float(x) => float_repr(*x),
        Value::Str(text) => text_repr(text),
        Value::List(items) => format!("[{}]", items.iter().map(repr).collect::<Vec<_>>().join(", ")),
        Value::Map(pairs) => format!(
            "{{{}}}",
            pairs
                .iter()
                .map(|(k, v)| format!("{}: {}", text_repr(k), repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Python's `repr` of a string that may hold a lone surrogate (written `\udXXX`).
pub fn text_repr(text: &Text) -> String {
    match text.as_str() {
        Some(plain) => thoron_common::python::repr(plain),
        None => {
            let chars = text.chars();
            let has = |q: u32| chars.contains(&q);
            let quote = if has(0x27) && !has(0x22) { '"' } else { '\'' };
            let mut out = String::from(quote);
            for c in chars {
                match char::from_u32(c) {
                    Some(ch) => {
                        let one = thoron_common::python::repr(&ch.to_string());
                        let inner = &one[1..one.len() - 1];
                        if ch == quote {
                            out.push('\\');
                            out.push(ch);
                        } else if (ch == '"' || ch == '\'') && inner.starts_with('\\') {
                            out.push(ch);
                        } else {
                            out.push_str(inner);
                        }
                    }
                    None => {
                        let _ = write!(out, "\\u{c:04x}");
                    }
                }
            }
            out.push(quote);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Value, ReadError> {
        loads(text, Strict::default())
    }

    #[test]
    fn python_s_words_for_what_is_not_json() {
        // each message as Python 3.12's json.loads gives it
        for (text, want) in [
            ("", "Expecting value: line 1 column 1 (char 0)"),
            (" ", "Expecting value: line 1 column 2 (char 1)"),
            (
                "{",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            ("{\"a\"", "Expecting ':' delimiter: line 1 column 5 (char 4)"),
            ("{\"a\":", "Expecting value: line 1 column 6 (char 5)"),
            ("{\"a\":1", "Expecting ',' delimiter: line 1 column 7 (char 6)"),
            (
                "{\"a\":1,",
                "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
            ),
            (
                "{\"a\":1,}",
                "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
            ),
            ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
            ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
            ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
            ("\"a\\x\"", "Invalid \\escape: line 1 column 3 (char 2)"),
            ("\"\\u12\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
            ("\"\\u12g4\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
            ("[-]", "Expecting value: line 1 column 2 (char 1)"),
            ("-", "Expecting value: line 1 column 1 (char 0)"),
            ("01", "Extra data: line 1 column 2 (char 1)"),
            ("1 2", "Extra data: line 1 column 3 (char 2)"),
            ("nul", "Expecting value: line 1 column 1 (char 0)"),
            (
                "{1:2}",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
            ("[1,\n  2,\n  x]", "Expecting value: line 3 column 3 (char 11)"),
            ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
            ("[", "Expecting value: line 1 column 2 (char 1)"),
            ("\"\\", "Unterminated string starting at: line 1 column 1 (char 0)"),
            ("\"\\u004", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
            ("1e", "Extra data: line 1 column 2 (char 1)"),
            ("1.", "Extra data: line 1 column 2 (char 1)"),
            ("NaN1", "Extra data: line 1 column 4 (char 3)"),
            ("\"\\ud800\\u00\"", "Invalid \\uXXXX escape: line 1 column 9 (char 8)"),
            ("\"\\ud800\\x\"", "Invalid \\escape: line 1 column 8 (char 7)"),
            ("[1,2", "Expecting ',' delimiter: line 1 column 5 (char 4)"),
            ("{\"a\":1 \"b\":2}", "Expecting ',' delimiter: line 1 column 8 (char 7)"),
            ("{\"a\":1}x", "Extra data: line 1 column 8 (char 7)"),
            ("\"\\u0041", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
            ("tru", "Expecting value: line 1 column 1 (char 0)"),
            ("[nul]", "Expecting value: line 1 column 2 (char 1)"),
            ("{\"a\":-}", "Expecting value: line 1 column 6 (char 5)"),
            ("{\"a\":--1}", "Expecting value: line 1 column 6 (char 5)"),
            ("1.5e", "Extra data: line 1 column 4 (char 3)"),
            ("1e+", "Extra data: line 1 column 2 (char 1)"),
            ("\n\n  [1,\n x]", "Expecting value: line 4 column 2 (char 9)"),
            ("-01", "Extra data: line 1 column 3 (char 2)"),
        ] {
            assert_eq!(read(text), Err(ReadError::NotJson(want.into())), "{text:?}");
        }
        let big = "1".repeat(4301);
        assert_eq!(
            read(&big),
            Err(ReadError::NotJson(
                "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
                 sys.set_int_max_str_digits() to increase the limit"
                    .into()
            ))
        );
        let deep = "[".repeat(2998);
        assert_eq!(
            read(&deep),
            Err(ReadError::NotJson(
                "maximum recursion depth exceeded while decoding a JSON array from a unicode string".into()
            ))
        );
        let deep_ok = format!("{}{}", "[".repeat(2997), "]".repeat(2997));
        assert!(read(&deep_ok).is_ok());
        assert_eq!(
            read(&"[".repeat(2000)),
            Err(ReadError::NotJson(
                "Expecting value: line 1 column 2001 (char 2000)".into()
            ))
        );
    }

    #[test]
    fn what_python_reads() {
        assert_eq!(read("-0"), Ok(Value::Int("0".into())));
        assert_eq!(
            read("12345678901234567890123"),
            Ok(Value::Int("12345678901234567890123".into()))
        );
        assert_eq!(read("[1]  \n "), Ok(Value::List(vec![Value::from(1)])));
        let Ok(Value::Str(lone)) = read("\"\\ud800\\u0041\"") else {
            panic!()
        };
        assert_eq!(lone.chars(), vec![0xD800, 0x41]);
        assert_eq!(quote(&lone), "\"\\ud800A\"");
        let Ok(Value::Str(pair)) = read("\"\\ud83d\\ude00\"") else {
            panic!()
        };
        assert_eq!(pair.as_str(), Some("\u{1F600}"));
        assert_eq!(quote(&pair), "\"\\ud83d\\ude00\"");
        assert_eq!(read("{\"a\": 1, \"b\": 2, \"a\": 3}"), read("{\"a\": 3, \"b\": 2}"));
        let strict = Strict {
            whole_numbers: true,
            single_keys: true,
        };
        assert_eq!(
            loads("{\"a\": 1, \"a\": 1}", strict),
            Err(ReadError::Duplicate(Text::from("a")))
        );
        for number in ["1.5", "1e2", "NaN", "Infinity", "-Infinity", "[1, 0.5"] {
            assert_eq!(loads(number, strict), Err(ReadError::NotWhole), "{number}");
        }
        // the fraction is met before the end of the object, the repeated key at it
        assert_eq!(loads("{\"a\": 1.5, \"a\": 1}", strict), Err(ReadError::NotWhole));
    }

    #[test]
    fn floats_and_values_are_written_as_python_writes_them() {
        for (x, want) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1.5e-5, "1.5e-05"),
            (1e16, "1e+16"),
            (123456789012345.6, "123456789012345.6"),
            (-0.0001, "-0.0001"),
            (2.5e300, "2.5e+300"),
        ] {
            assert_eq!(float_repr(x), want);
        }
        let value = read("{\"name\": \"x\", \"n\": [1, true, null, 1.5, \"it's\"]}").unwrap();
        assert_eq!(repr(&value), "{'name': 'x', 'n': [1, True, None, 1.5, \"it's\"]}");
        let style = Style {
            indent: Some(2),
            sort_keys: true,
        };
        assert_eq!(
            dumps(&read("{\"b\": [], \"a\": {\"c\": [1, 2]}}").unwrap(), style).unwrap(),
            "{\n  \"a\": {\n    \"c\": [\n      1,\n      2\n    ]\n  },\n  \"b\": []\n}"
        );
        let flat = Style {
            indent: None,
            sort_keys: false,
        };
        assert_eq!(
            dumps(&read("{\"b\": 1, \"a\": \"\u{e9}\"}").unwrap(), flat).unwrap(),
            "{\"b\": 1, \"a\": \"\\u00e9\"}"
        );
        assert_eq!(dumps(&Value::Float(f64::NAN), flat), None);
    }
}
