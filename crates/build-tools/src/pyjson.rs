// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON as Python's `json` module reads and writes it: objects keep their first-seen key order (a repeated key
//! keeps its first place and takes its last value), integers of any size stay exact, NaN and Infinity are read,
//! errors are worded as `json.JSONDecodeError` words them, and `json.dumps(..., indent=n, sort_keys=...)` is
//! written byte for byte (every character outside ASCII as a \u escape, floats as Python's repr).

use crate::py::{float_repr, repr, Failure};

/// A JSON value as Python holds it.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// The digits, with "-" for a negative number: Python's ints have no size limit.
    Int(String),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    pub fn str(text: &str) -> Value {
        Value::Str(text.to_string())
    }

    pub fn int(n: i128) -> Value {
        Value::Int(n.to_string())
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&Vec<(String, Value)>> {
        match self {
            Value::Map(m) => Some(m),
            _ => None,
        }
    }

    /// `value[key]` of an object (None when it is not an object or has no such key).
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_map()?.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// Sets `key` in an object, in place when it is there, else at the end.
    pub fn set(&mut self, key: &str, value: Value) {
        if let Value::Map(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| k == key) {
                Some(pair) => pair.1 = value,
                None => pairs.push((key.to_string(), value)),
            }
        }
    }

    /// Python's type name of the value.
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

    /// `str(value)`, as an f-string prints it.
    pub fn py_str(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            other => other.py_repr(),
        }
    }

    /// `repr(value)`.
    pub fn py_repr(&self) -> String {
        match self {
            Value::Null => "None".into(),
            Value::Bool(true) => "True".into(),
            Value::Bool(false) => "False".into(),
            Value::Int(digits) => digits.clone(),
            Value::Float(x) => float_repr(*x),
            Value::Str(s) => repr(s),
            Value::List(items) => format!("[{}]", items.iter().map(Value::py_repr).collect::<Vec<_>>().join(", ")),
            Value::Map(pairs) => format!(
                "{{{}}}",
                pairs
                    .iter()
                    .map(|(k, v)| format!("{}: {}", repr(k), v.py_repr()))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Reading

/// How deep objects and arrays may nest before Python's recursion limit stops the decoder.
const MOST_DEPTH: usize = 990;

struct Parser<'a> {
    s: &'a [char],
}

enum Stop {
    /// Python's StopIteration: "Expecting value" at this position.
    Value(usize),
    Error(Failure),
}

fn decode_error(message: &str, s: &[char], pos: usize) -> Failure {
    let line = s[..pos].iter().filter(|c| **c == '\n').count() + 1;
    let column = match s[..pos].iter().rposition(|c| *c == '\n') {
        Some(nl) => pos - nl,
        None => pos + 1,
    };
    Failure::new(
        "json.decoder.JSONDecodeError",
        format!("{message}: line {line} column {column} (char {pos})"),
    )
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl Parser<'_> {
    fn ws(&self, mut i: usize) -> usize {
        while i < self.s.len() && is_ws(self.s[i]) {
            i += 1;
        }
        i
    }

    fn err(&self, message: &str, pos: usize) -> Stop {
        Stop::Error(decode_error(message, self.s, pos))
    }

    fn literal(&self, i: usize, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        i + w.len() <= self.s.len() && self.s[i..i + w.len()] == w[..]
    }

    fn value(&self, i: usize, depth: usize) -> Result<(Value, usize), Stop> {
        let Some(&c) = self.s.get(i) else {
            return Err(Stop::Value(i));
        };
        match c {
            '"' => {
                let (text, end) = self.string(i + 1)?;
                Ok((Value::Str(text), end))
            }
            '{' => self.object(i + 1, depth + 1),
            '[' => self.array(i + 1, depth + 1),
            'n' if self.literal(i, "null") => Ok((Value::Null, i + 4)),
            't' if self.literal(i, "true") => Ok((Value::Bool(true), i + 4)),
            'f' if self.literal(i, "false") => Ok((Value::Bool(false), i + 5)),
            'N' if self.literal(i, "NaN") => Ok((Value::Float(f64::NAN), i + 3)),
            'I' if self.literal(i, "Infinity") => Ok((Value::Float(f64::INFINITY), i + 8)),
            '-' if self.literal(i, "-Infinity") => Ok((Value::Float(f64::NEG_INFINITY), i + 9)),
            '-' | '0'..='9' => self.number(i),
            _ => Err(Stop::Value(i)),
        }
    }

    fn number(&self, start: usize) -> Result<(Value, usize), Stop> {
        let s = self.s;
        let digit = |i: usize| s.get(i).is_some_and(|c| c.is_ascii_digit());
        let mut i = start;
        if s[i] == '-' {
            i += 1;
            if i >= s.len() {
                return Err(Stop::Value(start));
            }
        }
        match s[i] {
            '1'..='9' => {
                i += 1;
                while digit(i) {
                    i += 1;
                }
            }
            '0' => i += 1,
            _ => return Err(Stop::Value(start)),
        }
        let mut float = false;
        if i + 1 < s.len() && s[i] == '.' && digit(i + 1) {
            float = true;
            i += 2;
            while digit(i) {
                i += 1;
            }
        }
        if i + 1 < s.len() && (s[i] == 'e' || s[i] == 'E') {
            let e_start = i;
            i += 1;
            if i + 1 < s.len() && (s[i] == '-' || s[i] == '+') {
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
        let text: String = s[start..i].iter().collect();
        if float {
            return Ok((Value::Float(text.parse().unwrap_or(f64::NAN)), i));
        }
        let digits = text.trim_start_matches('-').len();
        if digits > 4300 {
            return Err(Stop::Error(Failure::new(
                "ValueError",
                format!(
                    "Exceeds the limit (4300 digits) for integer string conversion: value has {digits} digits; use \
                     sys.set_int_max_str_digits() to increase the limit"
                ),
            )));
        }
        let normal = if text == "-0" { "0".to_string() } else { text };
        Ok((Value::Int(normal), i))
    }

    /// The string whose first character is at `start` (after the quote), and the index after its closing quote.
    fn string(&self, start: usize) -> Result<(String, usize), Stop> {
        let s = self.s;
        let begin = start - 1;
        let mut out = String::new();
        let mut i = start;
        loop {
            let mut next = i;
            while next < s.len() && s[next] != '"' && s[next] != '\\' {
                if (s[next] as u32) <= 0x1f {
                    return Err(self.err("Invalid control character at", next));
                }
                next += 1;
            }
            out.extend(&s[i..next]);
            if next >= s.len() {
                return Err(self.err("Unterminated string starting at", begin));
            }
            if s[next] == '"' {
                return Ok((out, next + 1));
            }
            next += 1; // the backslash
            if next >= s.len() {
                return Err(self.err("Unterminated string starting at", begin));
            }
            let c = s[next];
            if c != 'u' {
                let decoded = match c {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(self.err("Invalid \\escape", next - 1)),
                };
                out.push(decoded);
                i = next + 1;
                continue;
            }
            next += 1;
            let end = next + 4;
            if end >= s.len() {
                return Err(self.err("Invalid \\uXXXX escape", next - 1));
            }
            let hex = |from: usize, end: usize| -> Result<u32, Stop> {
                let mut value = 0;
                for &d in &s[from..end] {
                    value = value << 4
                        | d.to_digit(16)
                            .ok_or_else(|| self.err("Invalid \\uXXXX escape", end - 5))?;
                }
                Ok(value)
            };
            let mut code = hex(next, end)?;
            let mut after = end;
            if (0xd800..0xdc00).contains(&code) && end + 6 < s.len() && s[end] == '\\' && s[end + 1] == 'u' {
                let low = hex(end + 2, end + 6)?;
                if (0xdc00..0xe000).contains(&low) {
                    code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                    after = end + 6;
                }
            }
            // a lone surrogate cannot be held in Rust's text: it reads as U+FFFD
            out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            i = after;
        }
    }

    fn object(&self, start: usize, depth: usize) -> Result<(Value, usize), Stop> {
        if depth > MOST_DEPTH {
            return Err(Stop::Error(Failure::new(
                "RecursionError",
                "maximum recursion depth exceeded while decoding a JSON object from a unicode string",
            )));
        }
        let s = self.s;
        let mut pairs: Vec<(String, Value)> = Vec::new();
        let mut i = self.ws(start);
        if i < s.len() && s[i] == '}' {
            return Ok((Value::Map(pairs), i + 1));
        }
        loop {
            if i >= s.len() || s[i] != '"' {
                return Err(self.err("Expecting property name enclosed in double quotes", i));
            }
            let (key, next) = self.string(i + 1)?;
            i = self.ws(next);
            if i >= s.len() || s[i] != ':' {
                return Err(self.err("Expecting ':' delimiter", i));
            }
            i = self.ws(i + 1);
            let (value, next) = self.value(i, depth)?;
            match pairs.iter_mut().find(|(k, _)| *k == key) {
                Some(pair) => pair.1 = value,
                None => pairs.push((key, value)),
            }
            i = self.ws(next);
            if i < s.len() && s[i] == '}' {
                return Ok((Value::Map(pairs), i + 1));
            }
            if i >= s.len() || s[i] != ',' {
                return Err(self.err("Expecting ',' delimiter", i));
            }
            i = self.ws(i + 1);
        }
    }

    fn array(&self, start: usize, depth: usize) -> Result<(Value, usize), Stop> {
        if depth > MOST_DEPTH {
            return Err(Stop::Error(Failure::new(
                "RecursionError",
                "maximum recursion depth exceeded while decoding a JSON array from a unicode string",
            )));
        }
        let s = self.s;
        let mut items = Vec::new();
        let mut i = self.ws(start);
        if i < s.len() && s[i] == ']' {
            return Ok((Value::List(items), i + 1));
        }
        loop {
            let (value, next) = self.value(i, depth)?;
            items.push(value);
            i = self.ws(next);
            if i < s.len() && s[i] == ']' {
                return Ok((Value::List(items), i + 1));
            }
            if i >= s.len() || s[i] != ',' {
                return Err(self.err("Expecting ',' delimiter", i));
            }
            i = self.ws(i + 1);
        }
    }
}

/// `json.loads(text)`.
pub fn loads(text: &str) -> Result<Value, Failure> {
    let chars: Vec<char> = text.chars().collect();
    if chars.first() == Some(&'\u{feff}') {
        return Err(decode_error("Unexpected UTF-8 BOM (decode using utf-8-sig)", &chars, 0));
    }
    let parser = Parser { s: &chars };
    let start = parser.ws(0);
    match parser.value(start, 0) {
        Ok((value, end)) => {
            let end = parser.ws(end);
            if end != chars.len() {
                return Err(decode_error("Extra data", &chars, end));
            }
            Ok(value)
        }
        Err(Stop::Value(pos)) => Err(decode_error("Expecting value", &chars, pos)),
        Err(Stop::Error(failure)) => Err(failure),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Writing

/// `json.dumps(value, indent=indent, sort_keys=sort_keys)`, with ensure_ascii as Python's default.
pub fn dumps(value: &Value, indent: usize, sort_keys: bool) -> String {
    let mut out = String::new();
    write(&mut out, value, indent, sort_keys, 0);
    out
}

fn newline(out: &mut String, indent: usize, level: usize) {
    out.push('\n');
    out.push_str(&" ".repeat(indent * level));
}

fn write(out: &mut String, value: &Value, indent: usize, sort_keys: bool, level: usize) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(digits) => out.push_str(digits),
        Value::Float(x) if x.is_nan() => out.push_str("NaN"),
        Value::Float(x) if x.is_infinite() => out.push_str(if *x > 0.0 { "Infinity" } else { "-Infinity" }),
        Value::Float(x) => out.push_str(&float_repr(*x)),
        Value::Str(s) => quote(out, s),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                newline(out, indent, level + 1);
                write(out, item, indent, sort_keys, level + 1);
            }
            newline(out, indent, level);
            out.push(']');
        }
        Value::Map(pairs) => {
            let mut order: Vec<&(String, Value)> = pairs.iter().collect();
            if sort_keys {
                order.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (n, (key, item)) in order.into_iter().enumerate() {
                if n > 0 {
                    out.push(',');
                }
                newline(out, indent, level + 1);
                quote(out, key);
                out.push_str(": ");
                write(out, item, indent, sort_keys, level + 1);
            }
            newline(out, indent, level);
            out.push('}');
        }
    }
}

/// A string as `json.dumps` writes it with ensure_ascii.
pub fn quote(out: &mut String, text: &str) {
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
            ' '..='~' => out.push(c),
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
