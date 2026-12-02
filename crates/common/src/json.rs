// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON, read the way Python's `json` module reads it (the Python tool this program replaces used it), and the
//! report written the way `json.dumps(..., indent=2)` writes it.
//!
//! The files read come from another browser's profile, so the reader never recurses: a document is held as a
//! flat list of nodes, nesting up to [`MOST_DEPTH`] containers is read (the depth Python 3.12 reads), and
//! anything else gives None, never an error or a crash. Like Python it takes NaN and Infinity, lone surrogate
//! escapes, and a repeated key (the last one counts), and it refuses control characters inside a string and
//! integers longer than 4300 digits.

/// The deepest nesting of objects and arrays that is read.
pub const MOST_DEPTH: usize = 2997;
/// The most values a document may hold. A browser's largest files hold a few million; a crafted one of a few tens
/// of MB could otherwise take gigabytes here, where running out of memory ends the program.
pub const MOST_NODES: usize = 8_000_000;
/// The longest integer Python reads (`sys.get_int_max_str_digits()`).
const MOST_INT_DIGITS: usize = 4300;

enum Node {
    Null,
    Bool(bool),
    Number {
        zero: bool,
    },
    /// The text in WTF-8: UTF-8, with a lone surrogate written as UTF-8 would write its code point.
    Text(Vec<u8>),
    List(Vec<usize>),
    Map(Vec<(Vec<u8>, usize)>),
}

/// A parsed document.
pub struct Json {
    nodes: Vec<Node>,
}

/// One value of a document.
#[derive(Clone, Copy)]
pub struct Value<'a> {
    doc: &'a Json,
    at: usize,
}

impl Json {
    /// The document in `text`, or None when it is not JSON.
    pub fn parse(text: &str) -> Option<Json> {
        parse(text.as_bytes())
    }

    pub fn root(&self) -> Value<'_> {
        Value { doc: self, at: 0 }
    }
}

impl<'a> Value<'a> {
    fn node(&self) -> &'a Node {
        &self.doc.nodes[self.at]
    }

    pub fn is_map(&self) -> bool {
        matches!(self.node(), Node::Map(_))
    }

    pub fn is_list(&self) -> bool {
        matches!(self.node(), Node::List(_))
    }

    /// Whether the value is `text`.
    pub fn is_text(&self, text: &str) -> bool {
        matches!(self.node(), Node::Text(t) if t == text.as_bytes())
    }

    /// Whether Python counts the value as true: not null, false, zero, or an empty string, list or object.
    pub fn truthy(&self) -> bool {
        match self.node() {
            Node::Null => false,
            Node::Bool(value) => *value,
            Node::Number { zero } => !zero,
            Node::Text(text) => !text.is_empty(),
            Node::List(items) => !items.is_empty(),
            Node::Map(pairs) => !pairs.is_empty(),
        }
    }

    /// The value of `key` in an object (the last one when the key is repeated); None for anything else.
    pub fn get(&self, key: &str) -> Option<Value<'a>> {
        let Node::Map(pairs) = self.node() else { return None };
        pairs
            .iter()
            .rev()
            .find(|(k, _)| k == key.as_bytes())
            .map(|(_, at)| Value { doc: self.doc, at: *at })
    }

    /// The items of an array; nothing for anything else.
    pub fn items(&self) -> Vec<Value<'a>> {
        let Node::List(items) = self.node() else {
            return Vec::new();
        };
        items.iter().map(|at| Value { doc: self.doc, at: *at }).collect()
    }

    /// The values of an object, one per key (a repeated key's last value); nothing for anything else.
    pub fn values(&self) -> Vec<Value<'a>> {
        let Node::Map(pairs) = self.node() else {
            return Vec::new();
        };
        let mut last = std::collections::HashMap::new();
        for (i, (key, _)) in pairs.iter().enumerate() {
            last.insert(key.as_slice(), i);
        }
        pairs
            .iter()
            .enumerate()
            .filter(|(i, (key, _))| last.get(key.as_slice()) == Some(i))
            .map(|(_, (_, at))| Value { doc: self.doc, at: *at })
            .collect()
    }
}

fn whitespace(b: &[u8], mut i: usize) -> usize {
    while matches!(b.get(i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        i += 1;
    }
    i
}

fn parse(b: &[u8]) -> Option<Json> {
    let mut nodes: Vec<Node> = Vec::new();
    // the open containers, innermost last, each with the key its next value goes under (objects)
    let mut open: Vec<(usize, Option<Vec<u8>>)> = Vec::new();
    let mut i = whitespace(b, 0);
    'value: loop {
        let at = nodes.len();
        if at >= MOST_NODES {
            return None;
        }
        match *b.get(i)? {
            first @ (b'{' | b'[') => {
                if open.len() + 1 > MOST_DEPTH {
                    return None;
                }
                let map = first == b'{';
                nodes.push(if map {
                    Node::Map(Vec::new())
                } else {
                    Node::List(Vec::new())
                });
                i = whitespace(b, i + 1);
                if b.get(i) == Some(if map { &b'}' } else { &b']' }) {
                    i += 1;
                } else if map {
                    let (key, after) = key(b, i)?;
                    open.push((at, Some(key)));
                    i = after;
                    continue 'value;
                } else {
                    open.push((at, None));
                    continue 'value;
                }
            }
            b'"' => {
                let (text, after) = string(b, i)?;
                nodes.push(Node::Text(text));
                i = after;
            }
            _ => {
                let (node, after) = scalar(b, i)?;
                nodes.push(node);
                i = after;
            }
        }
        // a value is complete: it goes into its container, and may complete that one
        let mut done = at;
        loop {
            let Some((parent, pending)) = open.last_mut() else {
                return (whitespace(b, i) == b.len()).then_some(Json { nodes });
            };
            let parent = *parent;
            let map = match (&mut nodes[parent], pending.take()) {
                (Node::Map(pairs), Some(key)) => {
                    pairs.push((key, done));
                    true
                }
                (Node::List(items), None) => {
                    items.push(done);
                    false
                }
                _ => return None,
            };
            i = whitespace(b, i);
            match b.get(i) {
                Some(b',') => {
                    i = whitespace(b, i + 1);
                    if map {
                        let (key, after) = key(b, i)?;
                        open.last_mut()?.1 = Some(key);
                        i = after;
                    }
                    continue 'value;
                }
                Some(b'}') if map => {}
                Some(b']') if !map => {}
                _ => return None,
            }
            i += 1;
            open.pop();
            done = parent;
        }
    }
}

/// `"key"` and the `:` after it; the index of the value that follows.
fn key(b: &[u8], i: usize) -> Option<(Vec<u8>, usize)> {
    let (key, after) = string(b, i)?;
    let colon = whitespace(b, after);
    (b.get(colon) == Some(&b':')).then(|| (key, whitespace(b, colon + 1)))
}

fn hex4(b: &[u8], i: usize) -> Option<u32> {
    let digits = b.get(i..i + 4)?;
    let mut value = 0;
    for digit in digits {
        value = value * 16 + (*digit as char).to_digit(16)?;
    }
    Some(value)
}

fn push_code_point(out: &mut Vec<u8>, cp: u32) {
    // UTF-8's own layout, applied to surrogates too (WTF-8)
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

/// The string that starts at `b[i]` (a `"`), and the index after it.
fn string(b: &[u8], mut i: usize) -> Option<(Vec<u8>, usize)> {
    if b.get(i) != Some(&b'"') {
        return None;
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        let c = *b.get(i)?;
        match c {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                let escape = *b.get(i + 1)?;
                i += 2;
                match escape {
                    b'"' | b'\\' | b'/' => out.push(escape),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'u' => {
                        let mut cp = hex4(b, i)?;
                        i += 4;
                        // a high surrogate followed by another \u escape: a pair when that one is a low surrogate
                        if (0xD800..0xDC00).contains(&cp) && b.get(i) == Some(&b'\\') && b.get(i + 1) == Some(&b'u') {
                            let low = hex4(b, i + 2)?;
                            if (0xDC00..0xE000).contains(&low) {
                                cp = 0x10000 + ((cp - 0xD800) << 10) + (low - 0xDC00);
                                i += 6;
                            }
                        }
                        push_code_point(&mut out, cp);
                    }
                    _ => return None,
                }
            }
            0..=0x1F => return None,
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
}

/// null, true, false, NaN, Infinity, -Infinity or a number, at `b[i]`.
fn scalar(b: &[u8], i: usize) -> Option<(Node, usize)> {
    let rest = &b[i..];
    for (word, node) in [
        (&b"null"[..], Node::Null),
        (b"true", Node::Bool(true)),
        (b"false", Node::Bool(false)),
        (b"NaN", Node::Number { zero: false }),
        (b"Infinity", Node::Number { zero: false }),
        (b"-Infinity", Node::Number { zero: false }),
    ] {
        if rest.starts_with(word) {
            return Some((node, i + word.len()));
        }
    }
    let start = i;
    let mut i = i;
    if b.get(i) == Some(&b'-') {
        i += 1;
    }
    let digits = |b: &[u8], mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    match b.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => i = digits(b, i),
        _ => return None,
    }
    let int_digits = i - start - usize::from(b[start] == b'-');
    let mut float = false;
    if b.get(i) == Some(&b'.') && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
        float = true;
        i = digits(b, i + 1);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(b.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        let end = digits(b, j);
        // "1e" or "1e+" is the number 1 followed by something that is not JSON
        if end > j {
            float = true;
            i = end;
        }
    }
    let text = std::str::from_utf8(&b[start..i]).ok()?;
    let zero = if float {
        text.parse::<f64>().ok()? == 0.0
    } else {
        if int_digits > MOST_INT_DIGITS {
            return None;
        }
        text.bytes().all(|c| c == b'-' || c == b'0')
    };
    Some((Node::Number { zero }, i))
}

/// A value of the report.
pub enum Out {
    Bool(bool),
    Int(u64),
    Text(String),
    List(Vec<Out>),
    Map(Vec<(String, Out)>),
}

/// `value` as `json.dumps(value, indent=2)` writes it: two spaces per level, ", " never at a line's end, every
/// character outside printable ASCII as a \u escape.
pub fn dumps(value: &Out) -> String {
    let mut out = String::new();
    write(&mut out, value, 0);
    out
}

fn write(out: &mut String, value: &Out, level: usize) {
    match value {
        Out::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Out::Int(value) => out.push_str(&value.to_string()),
        Out::Text(text) => quote(out, text),
        Out::List(items) if items.is_empty() => out.push_str("[]"),
        Out::Map(pairs) if pairs.is_empty() => out.push_str("{}"),
        Out::List(items) => {
            out.push('[');
            for (n, item) in items.iter().enumerate() {
                out.push_str(if n == 0 { "\n" } else { ",\n" });
                indent(out, level + 1);
                write(out, item, level + 1);
            }
            out.push('\n');
            indent(out, level);
            out.push(']');
        }
        Out::Map(pairs) => {
            out.push('{');
            for (n, (key, item)) in pairs.iter().enumerate() {
                out.push_str(if n == 0 { "\n" } else { ",\n" });
                indent(out, level + 1);
                quote(out, key);
                out.push_str(": ");
                write(out, item, level + 1);
            }
            out.push('\n');
            indent(out, level);
            out.push('}');
        }
    }
}

fn indent(out: &mut String, level: usize) {
    for _ in 0..level {
        out.push_str("  ");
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
