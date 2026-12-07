// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text, paths and errors as Python 3.12 has them, where the result of the Python tool this program replaced
//! depends on it: thoron-common's `\w`, `\s`, `str.splitlines`, `str.strip`, universal newlines, pathlib paths and
//! error texts, and this program's own ways with Python's regular expressions (`\s` and `\b` for Rust's regex,
//! `re.IGNORECASE`).

use std::io;
use std::path::{Path, PathBuf};

use regex::Regex;

pub use thoron_common::python::{is_space, is_word, strip, universal_newlines};

/// Python's `\b` between two characters (None: the start or the end of the text).
pub fn boundary(before: Option<char>, after: Option<char>) -> bool {
    before.is_some_and(is_word) != after.is_some_and(is_word)
}

/// A Python pattern for Rust's regex: `\s` becomes Python's whitespace. The patterns given here use nothing
/// else that the two read differently (no lookaround, no `\w`, `\b` or `$`, no IGNORECASE).
pub fn py_re(pattern: &str) -> Regex {
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push_str(r"[\s\x1c-\x1f]"),
            Some(next) => {
                out.push('\\');
                out.push(next);
            }
            None => out.push('\\'),
        }
    }
    Regex::new(&out).unwrap_or_else(|e| panic!("pattern {pattern}: {e}"))
}

/// An ASCII literal as Python's `re.IGNORECASE` matches it, for Rust's regex: each letter in both cases, and
/// the other letters Python takes for i, k and s (İ and ı, the Kelvin sign, ſ).
pub fn ignore_case(literal: &str) -> String {
    literal
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            'i' => "[iI\u{130}\u{131}]".to_string(),
            'k' => "[kK\u{212a}]".to_string(),
            's' => "[sS\u{17f}]".to_string(),
            l if l.is_ascii_lowercase() => format!("[{l}{}]", l.to_ascii_uppercase()),
            _ => regex::escape(&c.to_string()),
        })
        .collect()
}

/// Python's `str.splitlines(keepends)`: lines end at \n, \r, \r\n, \v, \f, \x1c, \x1d, \x1e, \x85, \u2028 and
/// \u2029.
pub fn splitlines(text: &str, keepends: bool) -> Vec<&str> {
    if keepends {
        thoron_common::python::splitlines_keepends(text)
    } else {
        thoron_common::python::splitlines(text)
    }
}

/// `bytes.decode("utf-8")`, or the last line of the traceback Python prints when it fails.
pub fn decode(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| {
        let message = thoron_common::python::decode_utf8(e.as_bytes())
            .err()
            .unwrap_or_default();
        format!("UnicodeDecodeError: {message}")
    })
}

/// `str(Path(text))`: the path as Python's pathlib writes it (separators made one, `.` parts and a trailing
/// separator dropped, the empty path as `.`; on Windows with backslashes).
pub fn py_path(text: &str) -> PathBuf {
    PathBuf::from(thoron_common::paths::path_str(text))
}

/// `base / rel` with pathlib.
pub fn py_join(base: &Path, rel: &str) -> PathBuf {
    let rel = py_path(rel);
    if base.as_os_str().is_empty() || base == Path::new(".") {
        return rel;
    }
    if rel == Path::new(".") {
        return base.to_path_buf();
    }
    base.join(rel)
}

/// What makes two paths equal for pathlib (and a key of a dict of paths): the text, on Windows in lowercase.
pub fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text.into_owned()
    }
}

/// The last line of the traceback Python prints when reading or writing `path` fails.
pub fn os_error(err: &io::Error, path: &Path) -> String {
    thoron_common::python::open_error(err, &path.to_string_lossy()).to_string()
}

/// The last line of the traceback Python prints when `program` cannot be started.
pub fn spawn_error(err: &io::Error, program: &str) -> String {
    thoron_common::python::spawn_error(err, program).to_string()
}
