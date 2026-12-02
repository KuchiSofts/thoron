// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON read, changed and written again the way Python's `json` module does it, for files a Python tool read and
//! wrote back: `json.loads` (with the words of Python 3.12's own reader when the text is not JSON) and
//! `json.dumps` with its separators or indent (everything outside printable ASCII as a \u escape, floats as
//! Python's `repr`). Files are read as `Path.read_text(encoding="utf-8")` reads them and written as `write_text`
//! writes them.
//!
//! `thoron_common::json` only reads; this keeps the whole document: integers as Python writes them back, keys in
//! the order of a Python dict (a repeated key keeps its first place and its last value), lone surrogates. The
//! reader never recurses and reads as deep as `thoron_common::json::MOST_DEPTH`, as Python 3.12 does.

use std::collections::HashMap;
use std::fmt;

use thoron_common::json::MOST_DEPTH;

/// The longest integer Python reads (`sys.get_int_max_str_digits()`).
const MOST_INT_DIGITS: usize = 4300;

/// A JSON value as Python holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// An integer, as Python writes it back (`-0` is `0`).
    Int(String),
    Float(f64),
    /// UTF-16 code units, so a lone surrogate stays as Python keeps it.
    Str(Vec<u16>),
    List(Vec<Value>),
    Map(Vec<(Vec<u16>, Value)>),
}

/// Why a text could not be read: Python's exception and its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// `json.JSONDecodeError` (a ValueError)
    Decode(String),
    /// ValueError: text that is not UTF-8, an integer too long for Python
    Value(String),
    /// RecursionError: nested deeper than Python reads
    Recursion(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Decode(text) | Error::Value(text) | Error::Recursion(text) => f.write_str(text),
        }
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

pub fn narrow(units: &[u16]) -> String {
    String::from_utf16_lossy(units)
}

impl Value {
    pub fn text(text: &str) -> Value {
        Value::Str(wide(text))
    }

    /// The text of a string (a lone surrogate as U+FFFD); None for anything else.
    pub fn as_text(&self) -> Option<String> {
        match self {
            Value::Str(units) => Some(narrow(units)),
            _ => None,
        }
    }

    /// The value of `key` in an object; None for anything else.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let Value::Map(pairs) = self else { return None };
        let key = wide(key);
        pairs.iter().find(|(k, _)| *k == key).map(|(_, value)| value)
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Value> {
        let Value::Map(pairs) = self else { return None };
        let key = wide(key);
        pairs.iter_mut().find(|(k, _)| *k == key).map(|(_, value)| value)
    }

    /// `self[key] = value` on an object: a key that is there keeps its place. False for anything else.
    pub fn set(&mut self, key: &str, value: Value) -> bool {
        let Value::Map(pairs) = self else { return false };
        let key = wide(key);
        match pairs.iter_mut().find(|(k, _)| *k == key) {
            Some(pair) => pair.1 = value,
            None => pairs.push((key, value)),
        }
        true
    }

    /// The name of its type in Python.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "NoneType",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Map(_) => "dict",
        }
    }
}

// --- reading -------------------------------------------------------------------------------------------------

/// The text of a file's bytes as `Path.read_text(encoding="utf-8")` gives it: strict UTF-8, an error in Python's
/// words, and every "\r\n" and "\r" made "\n".
pub fn decode_text(bytes: &[u8]) -> Result<String, Error> {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => {
            let start = error.valid_up_to();
            let (end, why) = match error.error_len() {
                None => (bytes.len(), "unexpected end of data"),
                Some(n) if n == 1 && !matches!(bytes[start], 0xC2..=0xF4) => (start + 1, "invalid start byte"),
                Some(n) => (start + n, "invalid continuation byte"),
            };
            return Err(Error::Value(if end - start == 1 {
                format!(
                    "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {why}",
                    bytes[start]
                )
            } else {
                format!(
                    "'utf-8' codec can't decode bytes in position {start}-{}: {why}",
                    end - 1
                )
            }));
        }
    };
    if !text.contains('\r') {
        return Ok(text.to_string());
    }
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

/// The bytes `Path.write_text(text, encoding="utf-8")` writes: on Windows every "\n" is "\r\n".
pub fn encode_text(text: &str) -> Vec<u8> {
    if cfg!(windows) {
        text.replace('\n', "\r\n").into_bytes()
    } else {
        text.as_bytes().to_vec()
    }
}

fn decode_error(s: &[char], what: &str, pos: usize) -> Error {
    let before = &s[..pos.min(s.len())];
    let line = before.iter().filter(|c| **c == '\n').count() + 1;
    let column = match before.iter().rposition(|c| *c == '\n') {
        Some(at) => pos - at,
        None => pos + 1,
    };
    Error::Decode(format!("{what}: line {line} column {column} (char {pos})"))
}

fn expecting_value(s: &[char], pos: usize) -> Error {
    decode_error(s, "Expecting value", pos)
}

fn skip(s: &[char], mut i: usize) -> usize {
    while matches!(s.get(i), Some(' ' | '\t' | '\n' | '\r')) {
        i += 1;
    }
    i
}

fn word(s: &[char], i: usize, word: &str) -> bool {
    let n = word.chars().count();
    i + n <= s.len() && s[i..i + n].iter().copied().eq(word.chars())
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value, Error> {
    let s: Vec<char> = text.chars().collect();
    if s.first() == Some(&'\u{feff}') {
        return Err(decode_error(&s, "Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let (value, end) = scan(&s, skip(&s, 0))?;
    let end = skip(&s, end);
    if end != s.len() {
        return Err(decode_error(&s, "Extra data", end));
    }
    Ok(value)
}

enum Frame {
    List(Vec<Value>),
    Map {
        pairs: Vec<(Vec<u16>, Value)>,
        places: HashMap<Vec<u16>, usize>,
        key: Vec<u16>,
    },
}

/// A key and its ':' in an object, from `idx` (its opening quote) to the start of its value.
fn key(s: &[char], idx: &mut usize) -> Result<Vec<u16>, Error> {
    if s.get(*idx) != Some(&'"') {
        return Err(decode_error(
            s,
            "Expecting property name enclosed in double quotes",
            *idx,
        ));
    }
    let (key, next) = scanstring(s, *idx + 1)?;
    let at = skip(s, next);
    if s.get(at) != Some(&':') {
        return Err(decode_error(s, "Expecting ':' delimiter", at));
    }
    *idx = skip(s, at + 1);
    Ok(key)
}

/// The value that starts at `idx` and where it ends, as Python's scanner reads it, without recursing.
fn scan(s: &[char], mut idx: usize) -> Result<(Value, usize), Error> {
    let mut open: Vec<Frame> = Vec::new();
    loop {
        let Some(&c) = s.get(idx) else {
            return Err(expecting_value(s, idx));
        };
        let mut value = match c {
            '"' => {
                let (text, next) = scanstring(s, idx + 1)?;
                idx = next;
                Value::Str(text)
            }
            '{' | '[' => {
                if open.len() + 1 > MOST_DEPTH {
                    let what = if c == '{' { "object" } else { "array" };
                    return Err(Error::Recursion(format!(
                        "maximum recursion depth exceeded while decoding a JSON {what} from a unicode string"
                    )));
                }
                idx = skip(s, idx + 1);
                if c == '{' && s.get(idx) == Some(&'}') {
                    idx += 1;
                    Value::Map(Vec::new())
                } else if c == '[' && s.get(idx) == Some(&']') {
                    idx += 1;
                    Value::List(Vec::new())
                } else {
                    open.push(if c == '{' {
                        let key = key(s, &mut idx)?;
                        Frame::Map {
                            pairs: Vec::new(),
                            places: HashMap::new(),
                            key,
                        }
                    } else {
                        Frame::List(Vec::new())
                    });
                    continue;
                }
            }
            'n' if word(s, idx, "null") => {
                idx += 4;
                Value::Null
            }
            't' if word(s, idx, "true") => {
                idx += 4;
                Value::Bool(true)
            }
            'f' if word(s, idx, "false") => {
                idx += 5;
                Value::Bool(false)
            }
            'N' if word(s, idx, "NaN") => {
                idx += 3;
                Value::Float(f64::NAN)
            }
            'I' if word(s, idx, "Infinity") => {
                idx += 8;
                Value::Float(f64::INFINITY)
            }
            '-' if word(s, idx, "-Infinity") => {
                idx += 9;
                Value::Float(f64::NEG_INFINITY)
            }
            _ => {
                let (number, next) = number(s, idx)?;
                idx = next;
                number
            }
        };
        // the value is whole: it goes into the container it is in, which may end with it
        loop {
            let closed = match open.last_mut() {
                None => return Ok((value, idx)),
                Some(Frame::List(items)) => {
                    items.push(value);
                    idx = skip(s, idx);
                    s.get(idx) == Some(&']')
                }
                Some(Frame::Map { pairs, places, key }) => {
                    let key = std::mem::take(key);
                    match places.get(&key) {
                        Some(&at) => pairs[at].1 = value,
                        None => {
                            places.insert(key.clone(), pairs.len());
                            pairs.push((key, value));
                        }
                    }
                    idx = skip(s, idx);
                    s.get(idx) == Some(&'}')
                }
            };
            if closed {
                idx += 1;
                value = match open.pop() {
                    Some(Frame::List(items)) => Value::List(items),
                    Some(Frame::Map { pairs, .. }) => Value::Map(pairs),
                    None => unreachable!("a container was open"),
                };
                continue;
            }
            if s.get(idx) != Some(&',') {
                return Err(decode_error(s, "Expecting ',' delimiter", idx));
            }
            idx = skip(s, idx + 1);
            if let Some(Frame::Map { key: slot, .. }) = open.last_mut() {
                *slot = key(s, &mut idx)?;
            }
            break;
        }
    }
}

/// A number from `start`, as Python's scanner reads it: an int, or a float when it has a fraction or exponent.
fn number(s: &[char], start: usize) -> Result<(Value, usize), Error> {
    let last = s.len() - 1;
    let digit = |i: usize| s.get(i).is_some_and(char::is_ascii_digit);
    let mut idx = start;
    if s[idx] == '-' {
        idx += 1;
        if idx > last {
            return Err(expecting_value(s, start));
        }
    }
    if ('1'..='9').contains(&s[idx]) {
        idx += 1;
        while digit(idx) {
            idx += 1;
        }
    } else if s[idx] == '0' {
        idx += 1;
    } else {
        return Err(expecting_value(s, start));
    }
    let mut float = false;
    if idx < last && s[idx] == '.' && digit(idx + 1) {
        float = true;
        idx += 2;
        while digit(idx) {
            idx += 1;
        }
    }
    if idx < last && (s[idx] == 'e' || s[idx] == 'E') {
        let e_start = idx;
        idx += 1;
        if idx < last && (s[idx] == '-' || s[idx] == '+') {
            idx += 1;
        }
        while digit(idx) {
            idx += 1;
        }
        if digit(idx - 1) {
            float = true;
        } else {
            idx = e_start;
        }
    }
    let text: String = s[start..idx].iter().collect();
    if float {
        return Ok((Value::Float(text.parse().unwrap_or(f64::NAN)), idx));
    }
    let digits = text.trim_start_matches('-');
    if digits.len() > MOST_INT_DIGITS {
        return Err(Error::Value(format!(
            "Exceeds the limit ({MOST_INT_DIGITS} digits) for integer string conversion: value has {} digits; \
             use sys.set_int_max_str_digits() to increase the limit",
            digits.len()
        )));
    }
    let int = if digits == "0" { digits.to_string() } else { text };
    Ok((Value::Int(int), idx))
}

fn hex(c: char) -> Option<u32> {
    c.to_digit(16)
}

/// The string whose text starts at `start` (after its opening quote) and the place after its closing quote, as
/// Python's scanner reads it (strict: no control character in it).
fn scanstring(s: &[char], start: usize) -> Result<(Vec<u16>, usize), Error> {
    let len = s.len();
    let begin = start - 1;
    let mut out: Vec<u16> = Vec::new();
    let mut end = start;
    let mut buffer = [0u16; 2];
    loop {
        let mut next = end;
        let mut c = '\0';
        while next < len {
            c = s[next];
            if c == '"' || c == '\\' {
                break;
            }
            if (c as u32) <= 0x1f {
                return Err(decode_error(s, "Invalid control character at", next));
            }
            next += 1;
        }
        if c != '"' && c != '\\' {
            return Err(decode_error(s, "Unterminated string starting at", begin));
        }
        for ch in &s[end..next] {
            out.extend_from_slice(ch.encode_utf16(&mut buffer));
        }
        next += 1;
        if c == '"' {
            end = next;
            break;
        }
        if next == len {
            return Err(decode_error(s, "Unterminated string starting at", begin));
        }
        if s[next] != 'u' {
            end = next + 1;
            let unit = match s[next] {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                _ => return Err(decode_error(s, "Invalid \\escape", end - 2)),
            };
            out.push(unit as u16);
            continue;
        }
        next += 1;
        end = next + 4;
        if end >= len {
            return Err(decode_error(s, "Invalid \\uXXXX escape", next - 1));
        }
        let mut code = 0u32;
        for &ch in &s[next..end] {
            code = code << 4 | hex(ch).ok_or_else(|| decode_error(s, "Invalid \\uXXXX escape", end - 5))?;
        }
        next = end;
        if (0xD800..=0xDBFF).contains(&code) && end + 6 < len && s[next] == '\\' && s[next + 1] == 'u' {
            next += 2;
            end += 6;
            let mut low = 0u32;
            for &ch in &s[next..end] {
                low = low << 4 | hex(ch).ok_or_else(|| decode_error(s, "Invalid \\uXXXX escape", end - 5))?;
            }
            out.push(code as u16);
            if (0xDC00..=0xDFFF).contains(&low) {
                out.push(low as u16);
            } else {
                end -= 6;
            }
        } else {
            out.push(code as u16);
        }
    }
    Ok((out, end))
}

// --- writing -------------------------------------------------------------------------------------------------

/// The separators and indent of `json.dumps`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// `separators=(",", ":")`
    Compact,
    /// the default: `", "` and `": "`
    Spaced,
    /// `indent=n`: `","` and `": "`, one item per line
    Indent(usize),
}

/// `json.dumps(value)` in the given style, with `ensure_ascii` and `allow_nan` as Python has them by default.
pub fn dumps(value: &Value, style: Style) -> String {
    let mut out = String::new();
    write(&mut out, value, style, 0);
    out
}

fn newline(out: &mut String, style: Style, level: usize) {
    if let Style::Indent(n) = style {
        out.push('\n');
        out.push_str(&" ".repeat(n * level));
    }
}

fn write(out: &mut String, value: &Value, style: Style, level: usize) {
    let (item, colon) = match style {
        Style::Compact => (",", ":"),
        Style::Spaced => (", ", ": "),
        Style::Indent(_) => (",", ": "),
    };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Value::Int(digits) => out.push_str(digits),
        Value::Float(value) => out.push_str(&float_text(*value)),
        Value::Str(units) => quote(out, units),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (n, value) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(item);
                }
                newline(out, style, level + 1);
                write(out, value, style, level + 1);
            }
            newline(out, style, level);
            out.push(']');
        }
        Value::Map(pairs) => {
            out.push('{');
            for (n, (key, value)) in pairs.iter().enumerate() {
                if n > 0 {
                    out.push_str(item);
                }
                newline(out, style, level + 1);
                quote(out, key);
                out.push_str(colon);
                write(out, value, style, level + 1);
            }
            newline(out, style, level);
            out.push('}');
        }
    }
}

/// A string as `json.dumps` writes it with `ensure_ascii`: printable ASCII as it is, the rest escaped.
pub fn quote(out: &mut String, units: &[u16]) {
    out.push('"');
    for &unit in units {
        match unit {
            0x22 => out.push_str("\\\""),
            0x5C => out.push_str("\\\\"),
            0x08 => out.push_str("\\b"),
            0x0C => out.push_str("\\f"),
            0x0A => out.push_str("\\n"),
            0x0D => out.push_str("\\r"),
            0x09 => out.push_str("\\t"),
            0x20..=0x7E => out.push(unit as u8 as char),
            _ => out.push_str(&format!("\\u{unit:04x}")),
        }
    }
    out.push('"');
}

/// A float as `json.dumps` writes it: NaN and the infinities by name, the rest as Python's `repr`.
pub fn float_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    float_repr(value)
}

/// Python's `repr` of a finite float: the shortest digits that read back as it, in positional form when the
/// decimal point falls within 16 digits of them, else as `1.5e+16` / `1e-05`.
pub fn float_repr(value: f64) -> String {
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let exp_form = format!("{value:e}");
    let (mantissa, exponent) = exp_form.split_once('e').unwrap_or((&exp_form, "0"));
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let exponent: i32 = exponent.parse().unwrap_or(0);
    // the value is 0.<digits> times ten to `point`
    let point = exponent + 1;
    let count = digits.len() as i32;
    if !(-4 < point && point <= 16) {
        let (first, rest) = digits.split_at(1);
        let rest = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let e_sign = if exponent < 0 { '-' } else { '+' };
        return format!("{sign}{first}{rest}e{e_sign}{:02}", exponent.abs());
    }
    if point <= 0 {
        format!("{sign}0.{}{digits}", "0".repeat((-point) as usize))
    } else if point >= count {
        format!("{sign}{digits}{}.0", "0".repeat((point - count) as usize))
    } else {
        let (whole, fraction) = digits.split_at(point as usize);
        format!("{sign}{whole}.{fraction}")
    }
}
