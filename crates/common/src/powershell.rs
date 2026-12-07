// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Windows PowerShell 5.1 wrote, byte for byte, for the programs that do the work of its scripts: values as
//! `ConvertTo-Json` writes them (its own layout and escapes), and text as `Set-Content -Encoding utf8` writes it.
//! The Sandbox checks' scripts kept their findings that way, and their Rust programs keep them the same.

use std::fs;
use std::io;
use std::path::Path;

use crate::netfx;

mod from_json;
pub use from_json::{convert_from_json, JSON_RECURSION_LIMIT};

/// A value as a script held it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ps {
    /// `$null`.
    Null,
    Bool(bool),
    /// An integer of any of .NET's integer types.
    Int(i64),
    /// A `[decimal]`, as ConvertFrom-Json reads a number with a fraction (it keeps every digit: 1.50 is not 1.5).
    Decimal(netfx::Decimal),
    /// A `[double]`.
    Double(f64),
    Str(String),
    /// An array.
    List(Vec<Ps>),
    /// `[ordered]@{}`: its keys in the order they were added; a key is found whatever its case.
    Ordered(Vec<(String, Ps)>),
    /// `[pscustomobject]`: its properties in order.
    Object(Vec<(String, Ps)>),
}

impl Ps {
    /// `[ordered]@{}` with these keys and values.
    pub fn ordered<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Ps)>) -> Ps {
        let mut map = Ps::Ordered(Vec::new());
        for (key, value) in pairs {
            map.set(key, value);
        }
        map
    }

    /// `$map[key] = value`: a key already there (in any case, as .NET's OrdinalIgnoreCase) keeps its place and its
    /// spelling.
    pub fn set(&mut self, key: impl Into<String>, value: Ps) {
        let key = key.into();
        if let Ps::Ordered(pairs) | Ps::Object(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| netfx::equals_ignore_case(k, &key)) {
                Some((_, old)) => *old = value,
                None => pairs.push((key, value)),
            }
        }
    }

    /// `$map[key]`, or `$object.key`: the key in any case (.NET's OrdinalIgnoreCase).
    pub fn get(&self, key: &str) -> Option<&Ps> {
        match self {
            Ps::Ordered(pairs) | Ps::Object(pairs) => pairs
                .iter()
                .find(|(k, _)| netfx::equals_ignore_case(k, key))
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// `[bool]$value`: a list by its items (none: false, one: that item, more: true), a map or an object true
    /// (empty too), NaN true (measured).
    pub fn truthy(&self) -> bool {
        match self {
            Ps::Null => false,
            Ps::Bool(b) => *b,
            Ps::Int(n) => *n != 0,
            Ps::Decimal(d) => !d.is_zero(),
            Ps::Double(x) => *x != 0.0,
            Ps::Str(s) => !s.is_empty(),
            Ps::List(items) => match items.as_slice() {
                [] => false,
                [one] => one.truthy(),
                _ => true,
            },
            Ps::Ordered(_) | Ps::Object(_) => true,
        }
    }

    /// The value as PowerShell turns it into text (`"$value"` for one value, an array's items joined by spaces).
    pub fn text(&self) -> String {
        match self {
            Ps::Null => String::new(),
            Ps::Bool(true) => "True".into(),
            Ps::Bool(false) => "False".into(),
            Ps::Int(n) => n.to_string(),
            Ps::Decimal(d) => d.text(),
            Ps::Double(x) => double_text(*x),
            Ps::Str(s) => s.clone(),
            // an item that is a list is its type, an object nothing (measured)
            Ps::List(items) => items
                .iter()
                .map(|item| match item {
                    Ps::List(_) => "System.Object[]".to_string(),
                    Ps::Object(_) => String::new(),
                    other => other.text(),
                })
                .collect::<Vec<_>>()
                .join(" "),
            Ps::Ordered(_) => "System.Collections.Specialized.OrderedDictionary".into(),
            // an empty [pscustomobject] is nothing (measured)
            Ps::Object(pairs) if pairs.is_empty() => String::new(),
            // its properties not in turn as text (measured): a list is its type, an object nothing
            Ps::Object(pairs) => {
                let inner: Vec<String> = pairs
                    .iter()
                    .map(|(k, v)| match v {
                        Ps::List(_) => format!("{k}=System.Object[]"),
                        Ps::Object(_) => format!("{k}="),
                        other => format!("{k}={}", other.text()),
                    })
                    .collect();
                format!("@{{{}}}", inner.join("; "))
            }
        }
    }
}

impl From<bool> for Ps {
    fn from(b: bool) -> Ps {
        Ps::Bool(b)
    }
}

impl From<i64> for Ps {
    fn from(n: i64) -> Ps {
        Ps::Int(n)
    }
}

impl From<f64> for Ps {
    fn from(x: f64) -> Ps {
        Ps::Double(x)
    }
}

impl From<&str> for Ps {
    fn from(s: &str) -> Ps {
        Ps::Str(s.to_string())
    }
}

impl From<String> for Ps {
    fn from(s: String) -> Ps {
        Ps::Str(s)
    }
}

/// `ConvertTo-Json -InputObject value -Depth depth`: Windows PowerShell 5.1's layout (a nested value starts where
/// its key ends, entries four spaces further in, CRLF line ends, two spaces after a colon), no line end after it.
/// A list or map deeper than `depth` (the value itself is 0) is written as its text (an empty `[pscustomobject]`
/// as ""), and a key spelled exactly `__type` (JavaScriptSerializer's type field) is written first (measured).
///
/// Not modeled: the pipeline's unrolling of a list given as the value (`@(1) | ConvertTo-Json` writes `1`, an
/// empty one nothing), and the order of a plain `@{}` Hashtable's keys (its hash order; [`Ps::Ordered`] keeps
/// the order given). The checks pipe an `[ordered]` map, never a list.
pub fn convert_to_json(value: &Ps, depth: usize) -> String {
    let mut out = String::new();
    write_value(value, 0, depth, Some(0), &mut out);
    out
}

/// `ConvertTo-Json -Compress -InputObject value -Depth depth`: JavaScriptSerializer's text as it is, without
/// PowerShell's layout (no space, no line end); depth and `__type` as in [`convert_to_json`].
pub fn convert_to_json_compressed(value: &Ps, depth: usize) -> String {
    let mut out = String::new();
    write_value(value, 0, depth, None, &mut out);
    out
}

/// One value at `level`; `column` is where it starts on its line, None for the compressed text.
fn write_value(value: &Ps, level: usize, depth: usize, column: Option<usize>, out: &mut String) {
    let deeper = level > depth;
    match value {
        Ps::Null => out.push_str("null"),
        Ps::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Ps::Int(n) => out.push_str(&n.to_string()),
        Ps::Decimal(d) => out.push_str(&d.text()),
        Ps::Double(x) => out.push_str(&double_json(*x)),
        Ps::Str(s) => out.push_str(&string_json(s)),
        Ps::List(_) | Ps::Ordered(_) | Ps::Object(_) if deeper => out.push_str(&string_json(&value.text())),
        Ps::List(items) => {
            out.push('[');
            let entries: Vec<String> = items
                .iter()
                .map(|item| {
                    let mut text = String::new();
                    write_value(item, level + 1, depth, column.map(|c| c + 4), &mut text);
                    text
                })
                .collect();
            close(entries, column, ']', out);
        }
        Ps::Ordered(pairs) | Ps::Object(pairs) => {
            out.push('{');
            let typed = pairs.iter().filter(|(key, _)| key == "__type");
            let entries: Vec<String> = typed
                .chain(pairs.iter().filter(|(key, _)| key != "__type"))
                .map(|(key, item)| {
                    let mut text = format!("{}:", string_json(key));
                    if column.is_some() {
                        text.push_str("  ");
                    }
                    let at = column.map(|c| c + 4 + text.encode_utf16().count());
                    write_value(item, level + 1, depth, at, &mut text);
                    text
                })
                .collect();
            close(entries, column, '}', out);
        }
    }
}

/// The entries of a list or a map, one a line four spaces in from `column` (where its opening bracket is), and
/// the closing bracket under the opening one; an empty one keeps an empty line. Compressed: only commas.
fn close(entries: Vec<String>, column: Option<usize>, bracket: char, out: &mut String) {
    let Some(column) = column else {
        out.push_str(&entries.join(","));
        out.push(bracket);
        return;
    };
    out.push_str("\r\n");
    let pad = " ".repeat(column + 4);
    let lines: Vec<String> = entries.iter().map(|entry| format!("{pad}{entry}")).collect();
    out.push_str(&lines.join(",\r\n"));
    out.push_str("\r\n");
    out.push_str(&" ".repeat(column));
    out.push(bracket);
}

/// A string as .NET's JavaScriptSerializer writes it: in quotes, with `"`, `\`, control characters, `'`, `<`, `>`,
/// `&`, U+0085, U+2028 and U+2029 escaped.
pub fn string_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 || matches!(c, '\'' | '<' | '>' | '&' | '\u{85}' | '\u{2028}' | '\u{2029}') => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A `[double]` as ConvertTo-Json writes it: .NET Framework's round-trip format ("R": 15 digits when .NET reads
/// them back as the same number, else 17; [`netfx::double_r`]), NaN and Infinity as words.
pub fn double_json(x: f64) -> String {
    match special(x) {
        Some(word) => word.into(),
        None => netfx::double_r(x),
    }
}

/// A `[double]` as PowerShell turns it into text (.NET Framework's `ToString()`, 15 digits; [`netfx::double_g15`]).
pub fn double_text(x: f64) -> String {
    match special(x) {
        Some(word) => word.into(),
        None => netfx::double_g15(x),
    }
}

/// NaN and the infinities as .NET writes them.
fn special(x: f64) -> Option<&'static str> {
    if x.is_nan() {
        Some("NaN")
    } else if x.is_infinite() {
        Some(if x > 0.0 { "Infinity" } else { "-Infinity" })
    } else {
        None
    }
}

/// `Set-Content -Encoding utf8 <path> <text>`: UTF-8 with a BOM, the text and a CRLF line end; the file replaced.
pub fn set_content_utf8(path: &Path, text: &str) -> io::Result<()> {
    let mut bytes = vec![0xef, 0xbb, 0xbf];
    bytes.extend_from_slice(text.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    fs::write(path, bytes)
}

/// `value | ConvertTo-Json -Depth depth | Set-Content -Encoding utf8 <path>`.
pub fn save_json(path: &Path, value: &Ps, depth: usize) -> io::Result<()> {
    set_content_utf8(path, &convert_to_json(value, depth))
}
