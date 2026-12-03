// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's `html.unescape`: numeric references (with its table of replaced and dropped code points) and the
//! HTML5 named references, a name without ";" matched by its longest known beginning.

use crate::tables::{HTML5, INVALID_CHARREFS, INVALID_CODEPOINTS};
use regex::{Captures, Regex};
use std::sync::OnceLock;

/// The longest decimal reference Python's int() reads; a longer one makes html.unescape raise ValueError.
use thoron_common::python::MOST_INT_DIGITS;

fn charref() -> &'static Regex {
    static CHARREF: OnceLock<Regex> = OnceLock::new();
    CHARREF.get_or_init(|| {
        Regex::new(r"&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\x0c <&#;]{1,32};?)").expect("the pattern is valid")
    })
}

fn named(name: &str) -> Option<&'static str> {
    HTML5
        .binary_search_by(|(key, _)| key.as_bytes().cmp(name.as_bytes()))
        .ok()
        .map(|at| HTML5[at].1)
}

/// `html.unescape(text)`; None where Python raises ValueError (a decimal reference of more than 4300 digits).
pub fn unescape(text: &str) -> Option<String> {
    if !text.contains('&') {
        return Some(text.to_string());
    }
    let mut failed = false;
    let out = charref().replace_all(text, |caps: &Captures| match replace(&caps[1]) {
        Some(text) => text,
        None => {
            failed = true;
            String::new()
        }
    });
    (!failed).then(|| out.into_owned())
}

fn replace(s: &str) -> Option<String> {
    if let Some(number) = s.strip_prefix('#') {
        let (digits, radix) = match number.strip_prefix(['x', 'X']) {
            Some(hex) => (hex, 16),
            None => (number, 10),
        };
        let digits = digits.strip_suffix(';').unwrap_or(digits);
        if radix == 10 && digits.len() > MOST_INT_DIGITS {
            return None;
        }
        // anything past U+10FFFF is treated alike
        let mut num: u32 = 0;
        for digit in digits.chars() {
            num = num
                .saturating_mul(radix)
                .saturating_add(digit.to_digit(radix)?)
                .min(0x110000);
        }
        if let Some((_, c)) = INVALID_CHARREFS.iter().find(|(code, _)| *code == num) {
            return Some(c.to_string());
        }
        if (0xD800..=0xDFFF).contains(&num) || num > 0x10FFFF {
            return Some("\u{fffd}".into());
        }
        if INVALID_CODEPOINTS.binary_search(&num).is_ok() {
            return Some(String::new());
        }
        return Some(char::from_u32(num)?.to_string());
    }
    if let Some(value) = named(s) {
        return Some(value.into());
    }
    // the longest name the text begins with (as the standard says), from all but one character down to two
    let ends: Vec<usize> = s.char_indices().map(|(at, _)| at).skip(2).collect();
    for end in ends.into_iter().rev() {
        if let Some(value) = named(&s[..end]) {
            return Some(format!("{value}{}", &s[end..]));
        }
    }
    Some(format!("&{s}"))
}
