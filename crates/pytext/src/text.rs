// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's text: what `str.isspace`, `str.splitlines` and `str.strip` count, the `\s` and `\w` of `re`, and text
//! files read and written as `Path.read_text` and `Path.write_text` do.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use regex::{Captures, Regex};

/// Python's `\s`, for use inside `[...]` in a regex: Unicode's white space and the separators U+001C to U+001F.
pub const SPACE: &str = r"\s\x1C-\x1F";
/// Python's `\w`, for use inside `[...]` in a regex: letters, numbers and `_`.
pub const WORD: &str = r"\p{L}\p{N}_";

/// Whether Python's `str.isspace` counts `c` as white space.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// Whether `c` is a word character of Python's `re` (`\w`): a letter, a number or `_`.
pub fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    static ONE: OnceLock<Regex> = OnceLock::new();
    let one = ONE.get_or_init(|| Regex::new(&format!("^[{WORD}]$")).expect("a valid pattern"));
    one.is_match(c.encode_utf8(&mut [0; 4]))
}

/// Whether Python's `\b` holds before byte `at` of `text` when the character at `at` is a word character: the
/// character before it is none, or not a word character.
pub fn boundary_before(text: &str, at: usize) -> bool {
    text[..at].chars().next_back().is_none_or(|c| !is_word(c))
}

/// Whether Python's `\b` holds at byte `at` of `text` after a word character: the next character is none, or not
/// a word character.
pub fn boundary_after(text: &str, at: usize) -> bool {
    text[at..].chars().next().is_none_or(|c| !is_word(c))
}

/// The character before byte `at`, if any.
pub fn char_before(text: &str, at: usize) -> Option<char> {
    text[..at].chars().next_back()
}

/// The byte just after the character that starts at `at` (or `at + 1` at the end).
fn next_char(text: &str, at: usize) -> usize {
    at + text[at..].chars().next().map_or(1, char::len_utf8)
}

/// The matches of `re` in `text` that `keep` accepts, as Python's `finditer` finds those of the same pattern with a
/// look-behind or `\b` at its start: where a match is refused the search goes on from the next character.
pub fn captures_where<'t>(re: &Regex, text: &'t str, keep: impl Fn(&Captures) -> bool) -> Vec<Captures<'t>> {
    let mut found = Vec::new();
    let mut at = 0;
    while at <= text.len() {
        let Some(caps) = re.captures_at(text, at) else { break };
        let whole = caps.get(0).expect("group 0 always matches");
        if keep(&caps) {
            at = if whole.end() > whole.start() {
                whole.end()
            } else {
                next_char(text, whole.end())
            };
            found.push(caps);
        } else {
            at = next_char(text, whole.start());
        }
    }
    found
}

/// Whether `re` matches somewhere in `text` where `keep` accepts the match (Python's `search` of the same pattern
/// with a look-around or `\b` that `keep` checks).
pub fn search_where(re: &Regex, text: &str, keep: impl Fn(&Captures) -> bool) -> bool {
    let mut at = 0;
    while at <= text.len() {
        let Some(caps) = re.captures_at(text, at) else {
            return false;
        };
        if keep(&caps) {
            return true;
        }
        at = next_char(text, caps.get(0).expect("group 0 always matches").start());
    }
    false
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// The lines of `text` as Python's `str.splitlines()` gives them: split at every line break Python knows (also
/// `\v`, `\f`, U+001C to U+001E, U+0085, U+2028 and U+2029), `\r\n` counting as one, no empty last line.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !is_line_break(c) {
            continue;
        }
        lines.push(&text[start..i]);
        start = i + c.len_utf8();
        if c == '\r' {
            if let Some(&(j, '\n')) = chars.peek() {
                chars.next();
                start = j + 1;
            }
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `text.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `text.lstrip()`.
pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text.rstrip()`.
pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `text[:count]`: the first `count` characters.
pub fn first_chars(text: &str, count: usize) -> &str {
    match text.char_indices().nth(count) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// `len(text)`: the number of characters.
pub fn char_count(text: &str) -> usize {
    text.chars().count()
}

/// The text with universal newlines, as Python reads a text file: `\r\n` and a lone `\r` become `\n`.
pub fn universal_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `path.read_text(encoding="utf-8")`: UTF-8 or an error (InvalidData), with universal newlines.
pub fn read_text(path: &Path) -> io::Result<String> {
    let bytes = fs::read(path)?;
    let text = String::from_utf8(bytes).map_err(|e| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("'utf-8' codec can't decode {}: {e}", path.display()),
        )
    })?;
    Ok(universal_newlines(&text))
}

/// `path.read_text(encoding="utf-8", errors="replace")`: what is not UTF-8 becomes U+FFFD, with universal newlines.
pub fn read_text_lossy(path: &Path) -> io::Result<String> {
    Ok(universal_newlines(&String::from_utf8_lossy(&fs::read(path)?)))
}

/// The text as Python's text files write it: on Windows every `\n` becomes `\r\n`.
pub fn native_newlines(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

/// `path.write_text(text, encoding="utf-8")`: with Windows' line ends on Windows.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, native_newlines(text))
}

/// `urllib.parse.unquote(text)`: `%XX` sequences in runs of ASCII decoded as UTF-8 (what is not UTF-8 becomes
/// U+FFFD), anything else as it is.
pub fn unquote(text: &str) -> String {
    if !text.contains('%') {
        return text.to_string();
    }
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let ascii = rest.find(|c: char| !c.is_ascii()).unwrap_or(rest.len());
        out.push_str(&String::from_utf8_lossy(&unquote_bytes(&rest[..ascii])));
        rest = &rest[ascii..];
        let other = rest.find(|c: char| c.is_ascii()).unwrap_or(rest.len());
        out.push_str(&rest[..other]);
        rest = &rest[other..];
    }
    out
}

fn unquote_bytes(ascii: &str) -> Vec<u8> {
    let mut bits = ascii.as_bytes().split(|&b| b == b'%');
    let mut out = bits.next().unwrap_or_default().to_vec();
    for item in bits {
        let hex = item.get(..2).and_then(|h| std::str::from_utf8(h).ok());
        match hex.and_then(|h| {
            u8::from_str_radix(h, 16)
                .ok()
                .filter(|_| h.bytes().all(|b| b.is_ascii_hexdigit()))
        }) {
            Some(byte) => {
                out.push(byte);
                out.extend_from_slice(&item[2..]);
            }
            None => {
                out.push(b'%');
                out.extend_from_slice(item);
            }
        }
    }
    out
}
