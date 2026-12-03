// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text as Python prints it, for programs whose output must stay the one of the Python tool they replaced.

/// `items` as Python prints a list of strings: `['a', 'b']`.
pub fn list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| repr(item)).collect();
    format!("[{}]", quoted.join(", "))
}

pub fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            '\0'..='\u{1f}' | '\u{7f}'..='\u{a0}' | '\u{ad}' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Why `data` is not UTF-8, as Python's codec says it.
pub fn utf8_error(data: &[u8], error: std::str::Utf8Error) -> String {
    utf8_error_at(data, error.valid_up_to(), error.error_len())
}

/// Why `data` is not UTF-8 from `at` on, where `length` bytes (None: the rest of the data, cut short) make no
/// character, as Python's codec says it.
pub fn utf8_error_at(data: &[u8], at: usize, length: Option<usize>) -> String {
    let (length, reason) = match length {
        None => (data.len() - at, "unexpected end of data"),
        Some(length) => {
            let first = data[at];
            let start = matches!(first, 0xC2..=0xF4);
            (
                length,
                if start {
                    "invalid continuation byte"
                } else {
                    "invalid start byte"
                },
            )
        }
    };
    if length <= 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {at}: {reason}",
            data[at]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {at}-{}: {reason}",
            at + length - 1
        )
    }
}

/// UTF-8 bytes as text, or Python's error.
pub fn decode(data: &[u8]) -> Result<String, String> {
    match std::str::from_utf8(data) {
        Ok(text) => Ok(text.to_string()),
        Err(error) => Err(utf8_error(data, error)),
    }
}
