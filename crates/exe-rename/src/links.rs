// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the shortcut code does with text, on every system: which files are shortcuts, and an icon location
//! (`<path>,<index>`) read and written as WScript.Shell's `IconLocation` did it.

/// Whether a file's name is a shortcut's, as `Get-ChildItem -Filter *.lnk` found them by their long names: it ends
/// with `.lnk`, in any case. (Windows' filter also matched a short 8.3 name such as `X~1.LNK` of `x.lnk2`, which
/// WScript.Shell then refused, ending the whole listing: such a file is no shortcut here.)
pub fn is_link_name(name: &str) -> bool {
    let name = name.as_bytes();
    name.len() >= 4 && name[name.len() - 4..].eq_ignore_ascii_case(b".lnk")
}

/// The most UTF-16 units of a target (and of an icon's file) that WScript.Shell passed on: MAX_PATH less its end.
pub const MOST_PATH: usize = 259;
/// The most UTF-16 units of the arguments that WScript.Shell passed on (INFOTIPSIZE less its end).
pub const MOST_ARGUMENTS: usize = 1023;
/// The most UTF-16 units of a working folder (and of a description) the shell gives back (MAX_PATH). A longer
/// working folder is cut to it before the shell sees it: the shell let one run over the arguments it held.
pub const MOST_TEXT: usize = 260;

/// `text` cut to at most `units` UTF-16 units (never between the two halves of a pair), as WScript.Shell cut what
/// it was given to its buffers.
pub fn truncated(text: &str, units: usize) -> &str {
    let mut used = 0;
    for (at, c) in text.char_indices() {
        used += c.len_utf16();
        if used > units {
            return &text[..at];
        }
    }
    text
}

/// An icon location as `IconLocation` gave it: the icon's file, a comma and the icon's index.
pub fn icon_location(path: &str, index: i32) -> String {
    format!("{path},{index}")
}

/// An icon location as setting `IconLocation` read it: the file before the last comma and the index after it (the
/// whole text and 0 without a comma). None for an empty text, which it refused.
pub fn parse_icon_location(text: &str) -> Option<(String, i32)> {
    if text.is_empty() {
        return None;
    }
    Some(match text.rsplit_once(',') {
        Some((path, index)) => (path.to_string(), c_atoi(index)),
        None => (text.to_string(), 0),
    })
}

/// C's `atoi` as the index was read: blanks skipped, a sign, the digits that follow, wrapping at 32 bits; 0 when
/// there are no digits.
pub fn c_atoi(text: &str) -> i32 {
    let mut chars = text
        .trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
        .chars()
        .peekable();
    let negative = match chars.peek() {
        Some('-') => {
            chars.next();
            true
        }
        Some('+') => {
            chars.next();
            false
        }
        _ => false,
    };
    let mut value: i32 = 0;
    for c in chars {
        let Some(digit) = c.to_digit(10).filter(|_| c.is_ascii_digit()) else {
            break;
        };
        value = value.wrapping_mul(10).wrapping_add(digit as i32);
    }
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
