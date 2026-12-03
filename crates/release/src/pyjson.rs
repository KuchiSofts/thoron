// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON read as Python's `json.loads` reads it, with its error messages (`Expecting value: line 1 column 2
//! (char 1)`), and written as `json.dumps` writes it (`indent`, `sort_keys`, every character outside ASCII as a
//! `\u` escape). The documents are small (a release's security list, a delta's file list, one line of a check),
//! so the reader holds them as a tree; it stops at a depth Python would not reach either.

/// A JSON value. An object keeps its keys in the order they came; a repeated key keeps its first place and its
/// last value, as a Python dict does.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    /// An integer, as its digits.
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(text) => Some(text),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Value]> {
        match self {
            Value::List(items) => Some(items),
            _ => None,
        }
    }

    /// Python's truth of the value.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Int(n) => *n != 0,
            Value::Float(f) => *f != 0.0,
            Value::Str(s) => !s.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Map(pairs) => !pairs.is_empty(),
        }
    }

    pub fn map(pairs: Vec<(&str, Value)>) -> Value {
        Value::Map(pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    pub fn str(text: &str) -> Value {
        Value::Str(text.to_string())
    }
}

const MOST_DEPTH: usize = 900;

struct Reader<'a> {
    chars: Vec<char>,
    text: &'a str,
}

/// The error of `json.loads`: what was expected, and where (in characters).
fn error(text: &str, chars: &[char], message: &str, at: usize) -> String {
    let before: String = chars[..at.min(chars.len())].iter().collect();
    let line = before.matches('\n').count() + 1;
    let column = match before.rfind('\n') {
        Some(newline) => before[newline + 1..].chars().count() + 1,
        None => at + 1,
    };
    let _ = text;
    format!("{message}: line {line} column {column} (char {at})")
}

/// The document in `text`, or Python's error message.
pub fn loads(text: &str) -> Result<Value, String> {
    let reader = Reader {
        chars: text.chars().collect(),
        text,
    };
    if reader.chars.first() == Some(&'\u{feff}') {
        return Err(reader.fail("Unexpected UTF-8 BOM (decode using utf-8-sig)", 0));
    }
    let start = reader.space(0);
    let (value, end) = reader.value(start, 0).map_err(|e| match e {
        Fail::Stop(at) => reader.fail("Expecting value", at),
        Fail::Message(m) => m,
    })?;
    let end = reader.space(end);
    if end != reader.chars.len() {
        return Err(reader.fail("Extra data", end));
    }
    Ok(value)
}

enum Fail {
    /// Nothing that begins a value at this place (Python's StopIteration).
    Stop(usize),
    Message(String),
}

impl Reader<'_> {
    fn fail(&self, message: &str, at: usize) -> String {
        error(self.text, &self.chars, message, at)
    }

    fn space(&self, mut at: usize) -> usize {
        while matches!(self.chars.get(at), Some(' ' | '\t' | '\n' | '\r')) {
            at += 1;
        }
        at
    }

    fn word(&self, at: usize, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        self.chars.len() >= at + w.len() && self.chars[at..at + w.len()] == w[..]
    }

    fn value(&self, at: usize, depth: usize) -> Result<(Value, usize), Fail> {
        if depth > MOST_DEPTH {
            return Err(Fail::Message(
                "maximum recursion depth exceeded while decoding a JSON document".into(),
            ));
        }
        let Some(&c) = self.chars.get(at) else {
            return Err(Fail::Stop(at));
        };
        match c {
            '"' => self.string(at + 1).map(|(s, end)| (Value::Str(s), end)),
            '{' => self.object(at + 1, depth),
            '[' => self.array(at + 1, depth),
            'n' if self.word(at, "null") => Ok((Value::Null, at + 4)),
            't' if self.word(at, "true") => Ok((Value::Bool(true), at + 4)),
            'f' if self.word(at, "false") => Ok((Value::Bool(false), at + 5)),
            'N' if self.word(at, "NaN") => Ok((Value::Float(f64::NAN), at + 3)),
            'I' if self.word(at, "Infinity") => Ok((Value::Float(f64::INFINITY), at + 8)),
            '-' if self.word(at, "-Infinity") => Ok((Value::Float(f64::NEG_INFINITY), at + 9)),
            _ => self.number(at),
        }
    }

    fn number(&self, start: usize) -> Result<(Value, usize), Fail> {
        let digit = |i: usize| self.chars.get(i).is_some_and(|c| c.is_ascii_digit());
        let mut at = start;
        if self.chars.get(at) == Some(&'-') {
            at += 1;
        }
        if self.chars.get(at) == Some(&'0') {
            at += 1;
        } else if digit(at) {
            while digit(at) {
                at += 1;
            }
        } else {
            return Err(Fail::Stop(start));
        }
        let mut float = false;
        if self.chars.get(at) == Some(&'.') && digit(at + 1) {
            float = true;
            at += 1;
            while digit(at) {
                at += 1;
            }
        }
        if matches!(self.chars.get(at), Some('e' | 'E')) {
            let mut e = at + 1;
            if matches!(self.chars.get(e), Some('+' | '-')) {
                e += 1;
            }
            if digit(e) {
                while digit(e) {
                    e += 1;
                }
                float = true;
                at = e;
            }
        }
        let text: String = self.chars[start..at].iter().collect();
        if float {
            Ok((Value::Float(text.parse().unwrap_or(f64::NAN)), at))
        } else {
            Ok((Value::Int(text.parse().unwrap_or(i128::MAX)), at))
        }
    }

    /// A string whose opening quote is just before `at`.
    fn string(&self, at: usize) -> Result<(String, usize), Fail> {
        let begin = at - 1;
        let mut out = String::new();
        let mut i = at;
        loop {
            let Some(&c) = self.chars.get(i) else {
                return Err(Fail::Message(self.fail("Unterminated string starting at", begin)));
            };
            match c {
                '"' => return Ok((out, i + 1)),
                '\\' => {
                    let Some(&e) = self.chars.get(i + 1) else {
                        return Err(Fail::Message(self.fail("Unterminated string starting at", begin)));
                    };
                    let simple = match e {
                        '"' => Some('"'),
                        '\\' => Some('\\'),
                        '/' => Some('/'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'n' => Some('\n'),
                        'r' => Some('\r'),
                        't' => Some('\t'),
                        _ => None,
                    };
                    if let Some(s) = simple {
                        out.push(s);
                        i += 2;
                        continue;
                    }
                    if e != 'u' {
                        return Err(Fail::Message(self.fail("Invalid \\escape", i)));
                    }
                    let unit = self
                        .hex4(i + 2)
                        .ok_or_else(|| Fail::Message(self.fail("Invalid \\uXXXX escape", i)))?;
                    i += 6;
                    if (0xd800..0xdc00).contains(&unit)
                        && self.chars.get(i) == Some(&'\\')
                        && self.chars.get(i + 1) == Some(&'u')
                    {
                        if let Some(low) = self.hex4(i + 2) {
                            if (0xdc00..0xe000).contains(&low) {
                                let code = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                                i += 6;
                                continue;
                            }
                        } else {
                            return Err(Fail::Message(self.fail("Invalid \\uXXXX escape", i)));
                        }
                    }
                    out.push(char::from_u32(unit).unwrap_or('\u{fffd}'));
                }
                c if (c as u32) < 0x20 => {
                    return Err(Fail::Message(self.fail("Invalid control character at", i)));
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
    }

    fn hex4(&self, at: usize) -> Option<u32> {
        if at + 4 > self.chars.len() {
            return None;
        }
        let mut value = 0;
        for c in &self.chars[at..at + 4] {
            value = value * 16 + c.to_digit(16)?;
        }
        Some(value)
    }

    fn object(&self, at: usize, depth: usize) -> Result<(Value, usize), Fail> {
        let mut pairs: Vec<(String, Value)> = Vec::new();
        let mut i = self.space(at);
        if self.chars.get(i) == Some(&'}') {
            return Ok((Value::Map(pairs), i + 1));
        }
        loop {
            if self.chars.get(i) != Some(&'"') {
                return Err(Fail::Message(
                    self.fail("Expecting property name enclosed in double quotes", i),
                ));
            }
            let (key, end) = self.string(i + 1)?;
            i = self.space(end);
            if self.chars.get(i) != Some(&':') {
                return Err(Fail::Message(self.fail("Expecting ':' delimiter", i)));
            }
            i = self.space(i + 1);
            let (value, end) = self.value(i, depth + 1).map_err(|e| match e {
                Fail::Stop(at) => Fail::Message(self.fail("Expecting value", at)),
                other => other,
            })?;
            match pairs.iter_mut().find(|(k, _)| *k == key) {
                Some(pair) => pair.1 = value,
                None => pairs.push((key, value)),
            }
            i = self.space(end);
            match self.chars.get(i) {
                Some('}') => return Ok((Value::Map(pairs), i + 1)),
                Some(',') => i = self.space(i + 1),
                _ => return Err(Fail::Message(self.fail("Expecting ',' delimiter", i))),
            }
        }
    }

    fn array(&self, at: usize, depth: usize) -> Result<(Value, usize), Fail> {
        let mut items = Vec::new();
        let mut i = self.space(at);
        if self.chars.get(i) == Some(&']') {
            return Ok((Value::List(items), i + 1));
        }
        loop {
            let (value, end) = self.value(i, depth + 1).map_err(|e| match e {
                Fail::Stop(at) => Fail::Message(self.fail("Expecting value", at)),
                other => other,
            })?;
            items.push(value);
            i = self.space(end);
            match self.chars.get(i) {
                Some(']') => return Ok((Value::List(items), i + 1)),
                Some(',') => i = self.space(i + 1),
                _ => return Err(Fail::Message(self.fail("Expecting ',' delimiter", i))),
            }
        }
    }
}

/// `json.dumps(value, indent=indent, sort_keys=sort_keys)`; without `indent` on one line with `, ` and `: `.
pub fn dumps(value: &Value, indent: Option<usize>, sort_keys: bool) -> String {
    let mut out = String::new();
    write(&mut out, value, indent, sort_keys, 0);
    out
}

fn float(value: f64) -> String {
    if value.is_nan() {
        "NaN".into()
    } else if value.is_infinite() {
        if value > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        }
    } else {
        let text = format!("{value:?}");
        text
    }
}

fn write(out: &mut String, value: &Value, indent: Option<usize>, sort_keys: bool, level: usize) {
    let newline = |out: &mut String, level: usize| {
        if let Some(width) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(width * level));
        }
    };
    let item_separator = if indent.is_some() { "," } else { ", " };
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Float(f) => out.push_str(&float(*f)),
        Value::Str(s) => quote(out, s),
        Value::List(items) if items.is_empty() => out.push_str("[]"),
        Value::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Value::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                if n > 0 {
                    out.push_str(item_separator);
                }
                newline(out, level + 1);
                write(out, item, indent, sort_keys, level + 1);
            }
            newline(out, level);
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
                    out.push_str(item_separator);
                }
                newline(out, level + 1);
                quote(out, key);
                out.push_str(": ");
                write(out, item, indent, sort_keys, level + 1);
            }
            newline(out, level);
            out.push('}');
        }
    }
}

fn quote(out: &mut String, text: &str) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_errors_in_pythons_words() {
        for (text, want) in [
            ("", "Expecting value: line 1 column 1 (char 0)"),
            ("[", "Expecting value: line 1 column 2 (char 1)"),
            ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
            ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
            ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
            (
                "{1: 2}",
                "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
            ),
            ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
            ("[]\n x", "Extra data: line 2 column 2 (char 4)"),
            ("\"a\\qb\"", "Invalid \\escape: line 1 column 3 (char 2)"),
            ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
        ] {
            assert_eq!(loads(text).unwrap_err(), want, "{text:?}");
        }
    }

    #[test]
    fn test_values_and_writing() {
        let value = loads(r#"{"b": [1, 2.5, "x\u00e9"], "a": null, "b": true}"#).unwrap();
        assert_eq!(value.get("b"), Some(&Value::Bool(true)));
        assert_eq!(dumps(&value, None, false), r#"{"b": true, "a": null}"#);
        assert_eq!(dumps(&value, Some(1), true), "{\n \"a\": null,\n \"b\": true\n}");
        let list = loads("[1, 2.5, \"x\u{e9}\"]").unwrap();
        assert_eq!(dumps(&list, None, false), "[1, 2.5, \"x\\u00e9\"]");
    }
}
