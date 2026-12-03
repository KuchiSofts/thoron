// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's `html.unescape`: every character reference (named, decimal or hexadecimal) replaced by the text it
//! stands for, as HTML 5 says and Python does it.

use crate::html_entities::{HTML5, INVALID_CHARREFS, INVALID_CODEPOINTS};

fn named(name: &str) -> Option<&'static str> {
    HTML5.binary_search_by(|(k, _)| (*k).cmp(name)).ok().map(|i| HTML5[i].1)
}

/// What one reference `s` (the text after `&`) stands for.
fn replace(s: &str) -> String {
    if let Some(number) = s.strip_prefix('#') {
        let value = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u64::from_str_radix(hex.trim_end_matches(';'), 16).ok(),
            None => number.trim_end_matches(';').parse::<u64>().ok(),
        };
        // a number too large for u64 is above 0x10FFFF too
        let value = value.unwrap_or(u64::MAX);
        if let Some((_, c)) = INVALID_CHARREFS.iter().find(|(n, _)| u64::from(*n) == value) {
            return c.to_string();
        }
        if (0xD800..=0xDFFF).contains(&value) || value > 0x10FFFF {
            return '\u{FFFD}'.to_string();
        }
        if INVALID_CODEPOINTS.contains(&(value as u32)) {
            return String::new();
        }
        return char::from_u32(value as u32).map(String::from).unwrap_or_default();
    }
    if let Some(text) = named(s) {
        return text.to_string();
    }
    // the longest name it starts with (as the standard defines it)
    let ends: Vec<usize> = s.char_indices().map(|(i, _)| i).skip(2).collect();
    for end in ends.into_iter().rev() {
        if let Some(text) = named(&s[..end]) {
            return format!("{text}{}", &s[end..]);
        }
    }
    format!("&{s}")
}

/// The length of the reference at the start of `rest` (the text after `&`), as Python's pattern
/// `#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\f <&#;]{1,32};?` takes it; None when none starts there.
fn reference(rest: &str) -> Option<usize> {
    let b = rest.as_bytes();
    let semicolon = |at: usize| if b.get(at) == Some(&b';') { at + 1 } else { at };
    if b.first() == Some(&b'#') {
        if matches!(b.get(1), Some(b'x' | b'X')) {
            let n = b[2..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
            if n > 0 {
                return Some(semicolon(2 + n));
            }
        }
        let n = b[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        return (n > 0).then(|| semicolon(1 + n));
    }
    let mut end = 0;
    for (count, (i, c)) in rest.char_indices().enumerate() {
        if count == 32 || matches!(c, '\t' | '\n' | '\x0c' | ' ' | '<' | '&' | '#' | ';') {
            break;
        }
        end = i + c.len_utf8();
    }
    (end > 0).then(|| semicolon(end))
}

/// `html.unescape(text)`.
pub fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        match reference(after) {
            Some(n) => {
                out.push_str(&replace(&after[..n]));
                rest = &after[n..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}
