// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `json.dumps(value, indent=1)` as Python writes it: one space per level, "," at line ends, ": " after keys,
//! `[]` and `{}` when empty, and every character outside printable ASCII as a \u escape (pairs past U+FFFF).

pub use thoron_common::json::Out;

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
    out.extend(std::iter::repeat_n(' ', level));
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

/// A string value.
pub fn text(value: &str) -> Out {
    Out::Text(value.to_string())
}

/// A list of strings.
pub fn texts<S: AsRef<str>>(values: &[S]) -> Out {
    Out::List(values.iter().map(|v| text(v.as_ref())).collect())
}
