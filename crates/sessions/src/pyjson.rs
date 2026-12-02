// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON as Python's `json` module reads and writes it, for the session tools: they read another browser's files
//! and Thoron's `Local State`, and print what Python printed (`json.dumps` with its options).
//!
//! The reader never recurses and nothing here recurses on a value (dropping, copying, comparing and writing go
//! by a list of their own), so no input can use up the stack. It reads what Python 3.12 reads: NaN and Infinity,
//! lone surrogate escapes (held as UTF-8 would write their code points), a repeated key (the last value counts,
//! in the place of the first), nesting up to [`MOST_DEPTH`] containers, integers up to 4300 digits; and it gives
//! Python's own error for anything else (`JSONDecodeError` with the line and column, `RecursionError`,
//! `ValueError`).

use std::collections::HashMap;
use std::fmt;

/// The deepest nesting of objects and arrays Python 3.12 reads.
pub const MOST_DEPTH: usize = 2997;
/// The longest integer Python reads (`sys.get_int_max_str_digits()`).
const MOST_INT_DIGITS: usize = 4300;
/// Objects with more keys than this get an index while they are read and compared.
const INDEXED: usize = 16;

/// A JSON value as Python holds it after `json.loads`.
pub enum Value {
    Null,
    Bool(bool),
    /// An integer of any size, as Python prints it.
    Int(String),
    Float(f64),
    /// Text in UTF-8, where a surrogate (from a lone `\ud800` escape) is written as UTF-8 would write its code
    /// point.
    Str(Vec<u8>),
    List(Vec<Value>),
    /// An object: each key once, in the order it first came, with its last value.
    Map(Vec<(Vec<u8>, Value)>),
}

impl Value {
    pub fn str(text: &str) -> Value {
        Value::Str(text.as_bytes().to_vec())
    }

    pub fn int(value: i64) -> Value {
        Value::Int(value.to_string())
    }

    /// An object of the given pairs (their keys are different).
    pub fn map(list: Vec<(&str, Value)>) -> Value {
        Value::Map(pairs(list))
    }

    /// The value of `key` in an object; None for anything else (Python's `dict.get`).
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Map(pairs) = self else { return None };
        pairs.iter().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let Value::Map(pairs) = self else { return None };
        pairs.iter_mut().find(|(k, _)| k == key.as_bytes()).map(|(_, v)| v)
    }

    /// `value[key] = item` on an object: the key keeps its place, or comes last. Nothing for anything else.
    pub fn set(&mut self, key: &str, item: Value) {
        let Value::Map(pairs) = self else { return };
        match pairs.iter_mut().find(|(k, _)| k == key.as_bytes()) {
            Some((_, v)) => *v = item,
            None => pairs.push((key.as_bytes().to_vec(), item)),
        }
    }

    pub fn is_map(&self) -> bool {
        matches!(self, Value::Map(_))
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// The text of a string (UTF-8, surrogates as their code points).
    pub fn text(&self) -> Option<&[u8]> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    /// An integer (never a bool), held to the range of i64: Python's `isinstance(v, int) and not
    /// isinstance(v, bool)`, for comparisons that give the same answer past that range.
    pub fn int_value(&self) -> Option<i64> {
        let Value::Int(digits) = self else { return None };
        Some(
            digits
                .parse::<i64>()
                .unwrap_or(if digits.starts_with('-') { i64::MIN } else { i64::MAX }),
        )
    }
}

/// The pairs of an object, its keys as bytes.
pub fn pairs(list: Vec<(&str, Value)>) -> Vec<(Vec<u8>, Value)> {
    list.into_iter().map(|(k, v)| (k.as_bytes().to_vec(), v)).collect()
}

impl Drop for Value {
    fn drop(&mut self) {
        // the children go to a list of their own, so a deep value is dropped without recursion
        let mut pending: Vec<Value> = Vec::new();
        match self {
            Value::List(items) if !items.is_empty() => pending.append(items),
            Value::Map(pairs) if !pairs.is_empty() => pending.extend(pairs.drain(..).map(|(_, v)| v)),
            _ => return,
        }
        while let Some(mut value) = pending.pop() {
            match &mut value {
                Value::List(items) => pending.append(items),
                Value::Map(pairs) => pending.extend(pairs.drain(..).map(|(_, v)| v)),
                _ => {}
            }
        }
    }
}

impl Clone for Value {
    /// Python's `copy.deepcopy`.
    fn clone(&self) -> Value {
        enum Step<'a> {
            Visit(&'a Value),
            List(usize),
            Map(&'a [(Vec<u8>, Value)]),
        }
        let mut steps = vec![Step::Visit(self)];
        let mut made: Vec<Value> = Vec::new();
        while let Some(step) = steps.pop() {
            match step {
                Step::Visit(Value::List(items)) => {
                    steps.push(Step::List(items.len()));
                    steps.extend(items.iter().rev().map(Step::Visit));
                }
                Step::Visit(Value::Map(pairs)) => {
                    steps.push(Step::Map(pairs));
                    steps.extend(pairs.iter().rev().map(|(_, v)| Step::Visit(v)));
                }
                Step::Visit(Value::Null) => made.push(Value::Null),
                Step::Visit(Value::Bool(b)) => made.push(Value::Bool(*b)),
                Step::Visit(Value::Int(digits)) => made.push(Value::Int(digits.clone())),
                Step::Visit(Value::Float(f)) => made.push(Value::Float(*f)),
                Step::Visit(Value::Str(text)) => made.push(Value::Str(text.clone())),
                Step::List(count) => {
                    let items = made.split_off(made.len() - count);
                    made.push(Value::List(items));
                }
                Step::Map(pairs) => {
                    let values = made.split_off(made.len() - pairs.len());
                    made.push(Value::Map(pairs.iter().map(|(k, _)| k.clone()).zip(values).collect()));
                }
            }
        }
        made.pop().unwrap_or(Value::Null)
    }
}

/// An integer as decimal digits, the way Python prints it, when `value` is a whole number.
fn whole(value: f64) -> Option<String> {
    if !value.is_finite() || value.fract() != 0.0 {
        return None;
    }
    let digits = format!("{value:.0}");
    Some(if digits == "-0" { "0".into() } else { digits })
}

/// Python's `==` between two numbers or other scalars (True is 1, 1.0 is 1, NaN is nothing).
fn scalar_eq(a: &Value, b: &Value) -> bool {
    fn number(v: &Value) -> Option<Result<String, f64>> {
        match v {
            Value::Bool(b) => Some(Ok(if *b { "1" } else { "0" }.into())),
            Value::Int(digits) => Some(Ok(digits.clone())),
            Value::Float(f) => Some(Err(*f)),
            _ => None,
        }
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        _ => match (number(a), number(b)) {
            (Some(Ok(x)), Some(Ok(y))) => x == y,
            (Some(Err(x)), Some(Err(y))) => x == y,
            (Some(Ok(x)), Some(Err(y))) | (Some(Err(y)), Some(Ok(x))) => whole(y).is_some_and(|y| y == x),
            _ => false,
        },
    }
}

impl PartialEq for Value {
    /// Python's `==`: objects whatever the order of their keys, lists item by item.
    fn eq(&self, other: &Value) -> bool {
        let mut pairs = vec![(self, other)];
        while let Some((a, b)) = pairs.pop() {
            match (a, b) {
                (Value::List(x), Value::List(y)) => {
                    if x.len() != y.len() {
                        return false;
                    }
                    pairs.extend(x.iter().zip(y));
                }
                (Value::Map(x), Value::Map(y)) => {
                    if x.len() != y.len() {
                        return false;
                    }
                    if x.len() <= INDEXED {
                        for (key, value) in x {
                            match y.iter().find(|(k, _)| k == key) {
                                Some((_, other)) => pairs.push((value, other)),
                                None => return false,
                            }
                        }
                    } else {
                        let index: HashMap<&[u8], &Value> = y.iter().map(|(k, v)| (k.as_slice(), v)).collect();
                        for (key, value) in x {
                            match index.get(key.as_slice()) {
                                Some(other) => pairs.push((value, other)),
                                None => return false,
                            }
                        }
                    }
                }
                (Value::List(_) | Value::Map(_), _) | (_, Value::List(_) | Value::Map(_)) => return false,
                _ => {
                    if !scalar_eq(a, b) {
                        return false;
                    }
                }
            }
        }
        true
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&String::from_utf8_lossy(&dumps(self, &Style::python(true))))
    }
}

// --- text: UTF-8 that may hold surrogates ----------------------------------------------------------------------

/// The code points of `text` (UTF-8 that may hold surrogates), and the bytes of each; a byte that starts none is
/// U+FFFD.
pub fn code_points(text: &[u8]) -> Vec<(u32, &[u8])> {
    let cont = |i: usize| text.get(i).is_some_and(|b| b & 0xC0 == 0x80);
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let b = text[i] as u32;
        let (cp, n) = if b < 0x80 {
            (b, 1)
        } else if (0xC0..0xE0).contains(&b) && cont(i + 1) {
            (((b & 0x1F) << 6) | (text[i + 1] as u32 & 0x3F), 2)
        } else if (0xE0..0xF0).contains(&b) && cont(i + 1) && cont(i + 2) {
            (
                ((b & 0x0F) << 12) | ((text[i + 1] as u32 & 0x3F) << 6) | (text[i + 2] as u32 & 0x3F),
                3,
            )
        } else if (0xF0..0xF8).contains(&b) && cont(i + 1) && cont(i + 2) && cont(i + 3) {
            let cp = ((b & 0x07) << 18)
                | ((text[i + 1] as u32 & 0x3F) << 12)
                | ((text[i + 2] as u32 & 0x3F) << 6)
                | (text[i + 3] as u32 & 0x3F);
            (cp, 4)
        } else {
            (0xFFFD, 1)
        };
        out.push((cp, &text[i..i + n]));
        i += n;
    }
    out
}

/// UTF-8's own layout, applied to surrogates too.
pub fn push_code_point(out: &mut Vec<u8>, cp: u32) {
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

/// Python's `text.encode("utf-16-le", "surrogatepass").decode("utf-16-le", "replace")`: a surrogate pair becomes
/// its character, a lone surrogate U+FFFD.
pub fn clean_text(text: &[u8]) -> String {
    let mut units = Vec::with_capacity(text.len());
    for (cp, _) in code_points(text) {
        if cp >= 0x10000 {
            let v = cp - 0x10000;
            units.push(0xD800 | (v >> 10) as u16);
            units.push(0xDC00 | (v & 0x3FF) as u16);
        } else {
            units.push(cp as u16);
        }
    }
    String::from_utf16_lossy(&units)
}

/// Python's `text.encode("utf-8", "replace")`: each surrogate becomes `?`.
pub fn utf8_replace(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for (cp, bytes) in code_points(text) {
        if (0xD800..0xE000).contains(&cp) {
            out.push(b'?');
        } else {
            out.extend_from_slice(bytes);
        }
    }
    out
}

/// Python's message for bytes that are not UTF-8 (`UnicodeDecodeError`).
pub fn utf8_error_text(bytes: &[u8], error: &std::str::Utf8Error) -> String {
    let start = error.valid_up_to();
    let (end, reason) = match error.error_len() {
        None => (bytes.len(), "unexpected end of data"),
        Some(n) => {
            let first = bytes[start];
            let invalid_start = (0x80..0xC2).contains(&first) || first >= 0xF5;
            (
                start + n,
                if invalid_start {
                    "invalid start byte"
                } else {
                    "invalid continuation byte"
                },
            )
        }
    };
    if end - start <= 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            bytes[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

// --- reading ---------------------------------------------------------------------------------------------------

/// Why a text is not read, in Python's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonError {
    /// `json.JSONDecodeError`: what was expected, and where (in characters, lines and columns from 1).
    Decode {
        message: &'static str,
        pos: usize,
        line: usize,
        column: usize,
    },
    /// `RecursionError`: nested deeper than Python reads.
    Recursion { object: bool },
    /// `ValueError`: an integer with more digits than Python reads.
    IntTooLong { digits: usize },
}

impl JsonError {
    /// The name of the Python exception.
    pub fn python_name(&self) -> &'static str {
        match self {
            JsonError::Decode { .. } => "JSONDecodeError",
            JsonError::Recursion { .. } => "RecursionError",
            JsonError::IntTooLong { .. } => "ValueError",
        }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JsonError::Decode {
                message,
                pos,
                line,
                column,
            } => write!(f, "{message}: line {line} column {column} (char {pos})"),
            JsonError::Recursion { object } => write!(
                f,
                "maximum recursion depth exceeded while decoding a JSON {} from a unicode string",
                if *object { "object" } else { "array" }
            ),
            JsonError::IntTooLong { digits } => write!(
                f,
                "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {digits} \
                 digits; use sys.set_int_max_str_digits() to increase the limit"
            ),
        }
    }
}

fn decode_error(text: &str, message: &'static str, at: usize) -> JsonError {
    let before = text.get(..at).unwrap_or(text);
    let pos = before.chars().count();
    let line = before.matches('\n').count() + 1;
    let column = match before.rfind('\n') {
        None => pos + 1,
        Some(nl) => pos - before[..nl].chars().count(),
    };
    JsonError::Decode {
        message,
        pos,
        line,
        column,
    }
}

fn skip(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

/// Python's `json.loads(text)`.
pub fn parse(text: &str) -> Result<Value, JsonError> {
    if text.starts_with('\u{feff}') {
        return Err(decode_error(text, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let b = text.as_bytes();
    let (value, end) = scan(text, skip(b, 0))?;
    let end = skip(b, end);
    if end != b.len() {
        return Err(decode_error(text, "Extra data", end));
    }
    Ok(value)
}

enum Open {
    List(Vec<Value>),
    Map {
        pairs: Vec<(Vec<u8>, Value)>,
        index: Option<HashMap<Vec<u8>, usize>>,
        key: Vec<u8>,
    },
}

/// `dict[key] = value`: a repeated key keeps its place and takes the new value.
fn insert(pairs: &mut Vec<(Vec<u8>, Value)>, index: &mut Option<HashMap<Vec<u8>, usize>>, key: Vec<u8>, value: Value) {
    let found = match index {
        Some(index) => index.get(&key).copied(),
        None => pairs.iter().position(|(k, _)| *k == key),
    };
    if let Some(at) = found {
        pairs[at].1 = value;
        return;
    }
    if let Some(index) = index {
        index.insert(key.clone(), pairs.len());
    }
    pairs.push((key, value));
    if index.is_none() && pairs.len() > INDEXED {
        *index = Some(pairs.iter().enumerate().map(|(i, (k, _))| (k.clone(), i)).collect());
    }
}

/// A key at `b[i]` (after the `{` or the `,`), its `:` and the whitespace after it: the key and where its value
/// starts.
fn key(text: &str, i: usize) -> Result<(Vec<u8>, usize), JsonError> {
    let b = text.as_bytes();
    if b.get(i) != Some(&b'"') {
        return Err(decode_error(
            text,
            "Expecting property name enclosed in double quotes",
            i,
        ));
    }
    let (key, after) = string(text, i + 1)?;
    let colon = skip(b, after);
    if b.get(colon) != Some(&b':') {
        return Err(decode_error(text, "Expecting ':' delimiter", colon));
    }
    Ok((key, skip(b, colon + 1)))
}

/// The value that starts at `b[i]`, and where it ends: the scanner of Python's `_json` module, with a list of
/// the open containers in place of its recursion.
fn scan(text: &str, mut i: usize) -> Result<(Value, usize), JsonError> {
    let b = text.as_bytes();
    let mut open: Vec<Open> = Vec::new();
    loop {
        let (mut value, mut end) = match b.get(i) {
            None => return Err(decode_error(text, "Expecting value", i)),
            Some(b'"') => {
                let (s, end) = string(text, i + 1)?;
                (Value::Str(s), end)
            }
            Some(first @ (b'{' | b'[')) => {
                let object = *first == b'{';
                if open.len() >= MOST_DEPTH {
                    return Err(JsonError::Recursion { object });
                }
                let j = skip(b, i + 1);
                let close = if object { b'}' } else { b']' };
                if b.get(j) == Some(&close) {
                    (
                        if object {
                            Value::Map(Vec::new())
                        } else {
                            Value::List(Vec::new())
                        },
                        j + 1,
                    )
                } else if object {
                    let (key, after) = key(text, j)?;
                    open.push(Open::Map {
                        pairs: Vec::new(),
                        index: None,
                        key,
                    });
                    i = after;
                    continue;
                } else {
                    open.push(Open::List(Vec::new()));
                    i = j;
                    continue;
                }
            }
            Some(_) => scalar(text, i)?,
        };
        // the value is complete: it goes into its container, which may be complete in turn
        loop {
            let Some(frame) = open.last_mut() else {
                return Ok((value, end));
            };
            let j = skip(b, end);
            let close = match frame {
                Open::List(items) => {
                    items.push(value);
                    b']'
                }
                Open::Map { pairs, index, key } => {
                    insert(pairs, index, std::mem::take(key), value);
                    b'}'
                }
            };
            match b.get(j) {
                Some(&c) if c == close => {
                    value = match open.pop() {
                        Some(Open::List(items)) => Value::List(items),
                        Some(Open::Map { pairs, .. }) => Value::Map(pairs),
                        None => Value::Null,
                    };
                    end = j + 1;
                }
                Some(b',') => {
                    let next = skip(b, j + 1);
                    i = match open.last_mut() {
                        Some(Open::Map { key: pending, .. }) => {
                            let (k, after) = key(text, next)?;
                            *pending = k;
                            after
                        }
                        _ => next,
                    };
                    break;
                }
                _ => return Err(decode_error(text, "Expecting ',' delimiter", j)),
            }
        }
    }
}

/// null, true, false, NaN, Infinity, -Infinity or a number at `b[i]`.
fn scalar(text: &str, i: usize) -> Result<(Value, usize), JsonError> {
    let rest = &text.as_bytes()[i..];
    type Word = (&'static [u8], fn() -> Value);
    let words: [Word; 6] = [
        (b"null", || Value::Null),
        (b"true", || Value::Bool(true)),
        (b"false", || Value::Bool(false)),
        (b"NaN", || Value::Float(f64::NAN)),
        (b"Infinity", || Value::Float(f64::INFINITY)),
        (b"-Infinity", || Value::Float(f64::NEG_INFINITY)),
    ];
    for (word, make) in words {
        if rest.starts_with(word) {
            return Ok((make(), i + word.len()));
        }
    }
    number(text, i)
}

/// A number at `b[start]`, as `_match_number_unicode` reads it.
fn number(text: &str, start: usize) -> Result<(Value, usize), JsonError> {
    let b = text.as_bytes();
    let len = b.len();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let expecting = || decode_error(text, "Expecting value", start);
    let mut i = start;
    if b[i] == b'-' {
        i += 1;
        if i >= len {
            return Err(expecting());
        }
    }
    match b[i] {
        b'1'..=b'9' => {
            i += 1;
            while digit(i) {
                i += 1;
            }
        }
        b'0' => i += 1,
        _ => return Err(expecting()),
    }
    let mut float = false;
    if i + 1 < len && b[i] == b'.' && digit(i + 1) {
        float = true;
        i += 2;
        while digit(i) {
            i += 1;
        }
    }
    if i + 1 < len && matches!(b[i], b'e' | b'E') {
        let e_start = i;
        i += 1;
        if i + 1 < len && matches!(b[i], b'-' | b'+') {
            i += 1;
        }
        while digit(i) {
            i += 1;
        }
        if digit(i - 1) {
            float = true;
        } else {
            i = e_start;
        }
    }
    let number = &text[start..i];
    if float {
        return Ok((Value::Float(number.parse::<f64>().unwrap_or(f64::NAN)), i));
    }
    let digits = number.trim_start_matches('-');
    if digits.len() > MOST_INT_DIGITS {
        return Err(JsonError::IntTooLong { digits: digits.len() });
    }
    let value = if digits == "0" {
        "0".to_string()
    } else {
        number.to_string()
    };
    Ok((Value::Int(value), i))
}

fn hex4(b: &[u8], i: usize) -> Option<u32> {
    let mut value = 0;
    for digit in b.get(i..i + 4)? {
        value = value * 16 + (*digit as char).to_digit(16)?;
    }
    Some(value)
}

/// The string whose text starts at `b[start]` (after its `"`), and the index after its closing `"`: Python's
/// `scanstring` with its errors.
fn string(text: &str, start: usize) -> Result<(Vec<u8>, usize), JsonError> {
    let b = text.as_bytes();
    let len = b.len();
    let begin = start - 1;
    let unterminated = || decode_error(text, "Unterminated string starting at", begin);
    let mut out = Vec::new();
    let mut end = start;
    loop {
        let mut next = end;
        while next < len && b[next] != b'"' && b[next] != b'\\' {
            if b[next] <= 0x1F {
                return Err(decode_error(text, "Invalid control character at", next));
            }
            next += 1;
        }
        if next >= len {
            return Err(unterminated());
        }
        out.extend_from_slice(&b[end..next]);
        let c = b[next];
        next += 1;
        if c == b'"' {
            return Ok((out, next));
        }
        if next == len {
            return Err(unterminated());
        }
        let escape = b[next];
        if escape != b'u' {
            end = next + 1;
            out.push(match escape {
                b'"' | b'\\' | b'/' => escape,
                b'b' => 8,
                b'f' => 12,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                _ => return Err(decode_error(text, "Invalid \\escape", end - 2)),
            });
            continue;
        }
        next += 1;
        end = next + 4;
        let bad_u = |at: usize| decode_error(text, "Invalid \\uXXXX escape", at);
        if end >= len {
            return Err(bad_u(next - 1));
        }
        let mut cp = hex4(b, next).ok_or_else(|| bad_u(end - 5))?;
        if (0xD800..0xDC00).contains(&cp) && end + 6 < len && b[end] == b'\\' && b[end + 1] == b'u' {
            let low = hex4(b, end + 2).ok_or_else(|| bad_u(end + 1))?;
            if (0xDC00..0xE000).contains(&low) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                end += 6;
            }
        }
        push_code_point(&mut out, cp);
    }
}

// --- writing ---------------------------------------------------------------------------------------------------

/// The options of `json.dumps` the tools use.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub indent: Option<usize>,
    pub item_separator: &'static str,
    pub key_separator: &'static str,
    pub ensure_ascii: bool,
}

impl Style {
    /// `json.dumps(value, ensure_ascii=...)`: one line, `", "` and `": "`.
    pub fn python(ensure_ascii: bool) -> Style {
        Style {
            indent: None,
            item_separator: ", ",
            key_separator: ": ",
            ensure_ascii,
        }
    }

    /// `json.dumps(value, indent=n, ensure_ascii=...)`.
    pub fn indented(indent: usize, ensure_ascii: bool) -> Style {
        Style {
            indent: Some(indent),
            item_separator: ",",
            key_separator: ": ",
            ensure_ascii,
        }
    }

    /// `json.dumps(value, ensure_ascii=False, separators=(",", ":"))`.
    pub fn compact() -> Style {
        Style {
            indent: None,
            item_separator: ",",
            key_separator: ":",
            ensure_ascii: false,
        }
    }
}

/// `repr(value)` of a float: the shortest digits that read back the same, in Python's layout.
pub fn float_repr(value: f64) -> String {
    if value.is_nan() {
        return "nan".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.into();
    }
    let sci = format!("{:e}", value.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let n = digits.len() as i32;
    let decpt = exp + 1;
    let body = if decpt <= -4 || decpt > 16 {
        let mut m = digits[..1].to_string();
        if n > 1 {
            m.push('.');
            m.push_str(&digits[1..]);
        }
        format!("{m}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    } else if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt >= n {
        format!("{digits}{}.0", "0".repeat((decpt - n) as usize))
    } else {
        format!("{}.{}", &digits[..decpt as usize], &digits[decpt as usize..])
    };
    if value.is_sign_negative() {
        format!("-{body}")
    } else {
        body
    }
}

fn quote(out: &mut Vec<u8>, text: &[u8], ensure_ascii: bool) {
    out.push(b'"');
    for (cp, bytes) in code_points(text) {
        match cp {
            0x22 => out.extend_from_slice(b"\\\""),
            0x5C => out.extend_from_slice(b"\\\\"),
            0x0A => out.extend_from_slice(b"\\n"),
            0x0D => out.extend_from_slice(b"\\r"),
            0x09 => out.extend_from_slice(b"\\t"),
            0x08 => out.extend_from_slice(b"\\b"),
            0x0C => out.extend_from_slice(b"\\f"),
            0..=0x1F => out.extend_from_slice(format!("\\u{cp:04x}").as_bytes()),
            0x20..=0x7E => out.push(cp as u8),
            _ if !ensure_ascii => out.extend_from_slice(bytes),
            0x10000.. => {
                let v = cp - 0x10000;
                let (high, low) = (0xD800 | (v >> 10), 0xDC00 | (v & 0x3FF));
                out.extend_from_slice(format!("\\u{high:04x}\\u{low:04x}").as_bytes());
            }
            _ => out.extend_from_slice(format!("\\u{cp:04x}").as_bytes()),
        }
    }
    out.push(b'"');
}

/// `json.dumps(value, ...)` in `style`, as bytes (UTF-8; a surrogate is written as UTF-8 would write its code
/// point, as Python's `encode("utf-8", "surrogatepass")` does).
pub fn dumps(value: &Value, style: &Style) -> Vec<u8> {
    enum Frame<'a> {
        List(std::slice::Iter<'a, Value>, bool),
        Map(std::slice::Iter<'a, (Vec<u8>, Value)>, bool),
    }
    let newline = |out: &mut Vec<u8>, level: usize| {
        if let Some(indent) = style.indent {
            out.push(b'\n');
            out.extend(std::iter::repeat_n(b' ', indent * level));
        }
    };
    let mut out = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut next = Some(value);
    loop {
        if let Some(value) = next.take() {
            match value {
                Value::List(items) if items.is_empty() => out.extend_from_slice(b"[]"),
                Value::Map(pairs) if pairs.is_empty() => out.extend_from_slice(b"{}"),
                Value::List(items) => {
                    out.push(b'[');
                    stack.push(Frame::List(items.iter(), true));
                }
                Value::Map(pairs) => {
                    out.push(b'{');
                    stack.push(Frame::Map(pairs.iter(), true));
                }
                Value::Null => out.extend_from_slice(b"null"),
                Value::Bool(b) => out.extend_from_slice(if *b { b"true" } else { b"false" }),
                Value::Int(digits) => out.extend_from_slice(digits.as_bytes()),
                Value::Float(f) if f.is_nan() => out.extend_from_slice(b"NaN"),
                Value::Float(f) if f.is_infinite() => {
                    out.extend_from_slice(if *f > 0.0 { b"Infinity" } else { b"-Infinity" })
                }
                Value::Float(f) => out.extend_from_slice(float_repr(*f).as_bytes()),
                Value::Str(text) => quote(&mut out, text, style.ensure_ascii),
            }
        }
        let level = stack.len();
        let Some(frame) = stack.last_mut() else { break };
        match frame {
            Frame::List(items, first) => match items.next() {
                Some(item) => {
                    if !*first {
                        out.extend_from_slice(style.item_separator.as_bytes());
                    }
                    *first = false;
                    newline(&mut out, level);
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    newline(&mut out, level - 1);
                    out.push(b']');
                }
            },
            Frame::Map(pairs, first) => match pairs.next() {
                Some((key, item)) => {
                    if !*first {
                        out.extend_from_slice(style.item_separator.as_bytes());
                    }
                    *first = false;
                    newline(&mut out, level);
                    quote(&mut out, key, style.ensure_ascii);
                    out.extend_from_slice(style.key_separator.as_bytes());
                    next = Some(item);
                }
                None => {
                    stack.pop();
                    newline(&mut out, level - 1);
                    out.push(b'}');
                }
            },
        }
    }
    out
}

/// `dumps` as text, for values that hold no surrogate (what the tools print).
pub fn dumps_text(value: &Value, style: &Style) -> String {
    String::from_utf8_lossy(&dumps(value, style)).into_owned()
}
