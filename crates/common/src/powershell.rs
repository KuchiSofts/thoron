// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Windows PowerShell 5.1 wrote, byte for byte, for the programs that do the work of its scripts: values as
//! `ConvertTo-Json` writes them (its own layout and escapes), and text as `Set-Content -Encoding utf8` writes it.
//! The Sandbox checks' scripts kept their findings that way, and their Rust programs keep them the same.

use std::fs;
use std::io;
use std::path::Path;

/// A value as a script held it.
#[derive(Clone, Debug, PartialEq)]
pub enum Ps {
    /// `$null`.
    Null,
    Bool(bool),
    /// An integer of any of .NET's integer types.
    Int(i64),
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

    /// `$map[key] = value`: a key already there (in any case) keeps its place and its spelling.
    pub fn set(&mut self, key: impl Into<String>, value: Ps) {
        let key = key.into();
        if let Ps::Ordered(pairs) | Ps::Object(pairs) = self {
            match pairs.iter_mut().find(|(k, _)| k.to_lowercase() == key.to_lowercase()) {
                Some((_, old)) => *old = value,
                None => pairs.push((key, value)),
            }
        }
    }

    /// `$map[key]`.
    pub fn get(&self, key: &str) -> Option<&Ps> {
        match self {
            Ps::Ordered(pairs) | Ps::Object(pairs) => pairs
                .iter()
                .find(|(k, _)| k.to_lowercase() == key.to_lowercase())
                .map(|(_, v)| v),
            _ => None,
        }
    }

    /// The value as PowerShell turns it into text (`"$value"` for one value, an array's items joined by spaces).
    pub fn text(&self) -> String {
        match self {
            Ps::Null => String::new(),
            Ps::Bool(true) => "True".into(),
            Ps::Bool(false) => "False".into(),
            Ps::Int(n) => n.to_string(),
            Ps::Double(x) => double_text(*x),
            Ps::Str(s) => s.clone(),
            Ps::List(items) => items
                .iter()
                .map(|item| match item {
                    Ps::List(_) => "System.Object[]".to_string(),
                    other => other.text(),
                })
                .collect::<Vec<_>>()
                .join(" "),
            Ps::Ordered(_) => "System.Collections.Specialized.OrderedDictionary".into(),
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
/// A list or map deeper than `depth` (the value itself is 0) is written as its text.
///
/// Not modeled: the pipeline's unrolling of a list given as the value (`@(1) | ConvertTo-Json` writes `1`, an
/// empty one nothing), and the order of a plain `@{}` Hashtable's keys (its hash order; [`Ps::Ordered`] keeps
/// the order given). The checks pipe an `[ordered]` map, never a list.
pub fn convert_to_json(value: &Ps, depth: usize) -> String {
    let mut out = String::new();
    write_value(value, 0, depth, 0, &mut out);
    out
}

fn write_value(value: &Ps, level: usize, depth: usize, column: usize, out: &mut String) {
    let deeper = level > depth;
    match value {
        Ps::Null => out.push_str("null"),
        Ps::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Ps::Int(n) => out.push_str(&n.to_string()),
        Ps::Double(x) => out.push_str(&double_json(*x)),
        Ps::Str(s) => out.push_str(&string_json(s)),
        Ps::List(_) | Ps::Ordered(_) | Ps::Object(_) if deeper => out.push_str(&string_json(&value.text())),
        Ps::List(items) => {
            out.push('[');
            let entries: Vec<String> = items
                .iter()
                .map(|item| {
                    let mut text = String::new();
                    write_value(item, level + 1, depth, column + 4, &mut text);
                    text
                })
                .collect();
            close(entries, column, ']', out);
        }
        Ps::Ordered(pairs) | Ps::Object(pairs) => {
            out.push('{');
            let entries: Vec<String> = pairs
                .iter()
                .map(|(key, item)| {
                    let mut text = format!("{}:  ", string_json(key));
                    let at = column + 4 + text.encode_utf16().count();
                    write_value(item, level + 1, depth, at, &mut text);
                    text
                })
                .collect();
            close(entries, column, '}', out);
        }
    }
}

/// The entries of a list or a map, one a line four spaces in from `column` (where its opening bracket is), and
/// the closing bracket under the opening one. An empty one keeps an empty line.
fn close(entries: Vec<String>, column: usize, bracket: char, out: &mut String) {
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

/// A `[double]` as ConvertTo-Json writes it: .NET Framework's round-trip format ("R": 15 digits when they read
/// back as the same number, else 17), NaN and Infinity as words.
pub fn double_json(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let short = general(x, 15);
    if short.parse::<f64>() == Ok(x) {
        short
    } else {
        general(x, 17)
    }
}

/// A `[double]` as PowerShell turns it into text (.NET Framework's `ToString()`, 15 digits).
pub fn double_text(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    general(x, 15)
}

/// .NET's "G<precision>" format of a finite double: at most `precision` significant digits, no trailing zeros,
/// scientific (`1.5E-07`, `1E+20`) when the exponent is below -4 or not below the precision. Zero is "0" whatever
/// its sign, as .NET Framework wrote it.
fn general(x: f64, precision: usize) -> String {
    if x == 0.0 {
        return "0".into();
    }
    let scientific = format!("{:.*e}", precision - 1, x);
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let sign = if negative { "-" } else { "" };
    if exponent > -5 && exponent < precision as i32 {
        let point = exponent + 1;
        let text = if point <= 0 {
            format!("0.{}{digits}", "0".repeat((-point) as usize))
        } else if point as usize >= digits.len() {
            format!("{digits}{}", "0".repeat(point as usize - digits.len()))
        } else {
            format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
        };
        format!("{sign}{text}")
    } else {
        let (first, rest) = digits.split_at(1);
        let fraction = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let exp_sign = if exponent < 0 { '-' } else { '+' };
        format!("{sign}{first}{fraction}E{exp_sign}{:02}", exponent.abs())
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
