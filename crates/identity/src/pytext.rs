// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text, paths and errors as Python 3.12 has them, where the result of the Python tool this program replaced
//! depends on it: its regular expressions' `\w`, `\s` and `\b`, `str.splitlines`, `str.strip`, text files read
//! with universal newlines, `pathlib` paths, and the last line of a traceback.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::python::repr;

/// Python's `\w` in a text pattern: a letter, a number or `_` (`str.isalnum()` or `_`).
pub fn is_word(c: char) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\p{L}\p{N}_]$").unwrap());
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    let mut buf = [0u8; 4];
    WORD.is_match(c.encode_utf8(&mut buf))
}

/// Python's `\s` and `str.isspace()`: Unicode's White_Space and the separators \x1c to \x1f.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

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
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '\r' => {
                if chars.peek().is_some_and(|&(_, next)| next == '\n') {
                    chars.next();
                    i + 2
                } else {
                    i + 1
                }
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => i + c.len_utf8(),
            _ => continue,
        };
        lines.push(&text[start..if keepends { end } else { i }]);
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// Python's `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Text read in Python's text mode: \r\n and a lone \r become \n.
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `bytes.decode("utf-8")`, or the last line of the traceback Python prints when it fails.
pub fn decode(bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| {
        let bytes = e.as_bytes();
        let err = e.utf8_error();
        let at = err.valid_up_to();
        let (len, reason) = match err.error_len() {
            None => (bytes.len() - at, "unexpected end of data"),
            Some(1) if !matches!(bytes[at], 0xc2..=0xf4) => (1, "invalid start byte"),
            Some(n) => (n, "invalid continuation byte"),
        };
        let which = if len == 1 {
            format!("byte 0x{:02x} in position {at}", bytes[at])
        } else {
            format!("bytes in position {at}-{}", at + len - 1)
        };
        format!("UnicodeDecodeError: 'utf-8' codec can't decode {which}: {reason}")
    })
}

/// `str(Path(text))`: the path as Python's pathlib writes it (separators made one, `.` parts and a trailing
/// separator dropped, the empty path as `.`; on Windows with backslashes).
pub fn py_path(text: &str) -> PathBuf {
    PathBuf::from(py_path_text(text))
}

fn py_path_text(text: &str) -> String {
    let (sep, text) = if cfg!(windows) {
        ('\\', text.replace('/', "\\"))
    } else {
        ('/', text.to_string())
    };
    let mut head = String::new();
    let mut rest = text.as_str();
    if cfg!(windows) {
        let b = rest.as_bytes();
        if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            head.push_str(&rest[..2]);
            rest = &rest[2..];
        } else if rest.starts_with("\\\\") && !rest.starts_with("\\\\\\") {
            // \\server\share is the drive of a network path
            let parts: Vec<&str> = rest[2..].splitn(3, '\\').collect();
            if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                head = format!("\\\\{}\\{}", parts[0], parts[1]);
                rest = parts.get(2).copied().unwrap_or("");
                head.push('\\');
                let parts = clean_parts(rest, sep);
                return head + &parts.join("\\");
            }
        }
        if rest.starts_with('\\') {
            head.push('\\');
        }
    } else if rest.starts_with("//") && !rest.starts_with("///") {
        head.push_str("//");
    } else if rest.starts_with('/') {
        head.push('/');
    }
    let parts = clean_parts(rest, sep);
    let out = head + &parts.join(&sep.to_string());
    if out.is_empty() {
        ".".to_string()
    } else {
        out
    }
}

fn clean_parts(text: &str, sep: char) -> Vec<&str> {
    text.split(sep).filter(|p| !p.is_empty() && *p != ".").collect()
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
    let (name, errno, text) = match err.kind() {
        io::ErrorKind::NotFound => ("FileNotFoundError", 2, "No such file or directory"),
        io::ErrorKind::PermissionDenied => ("PermissionError", 13, "Permission denied"),
        io::ErrorKind::IsADirectory => ("IsADirectoryError", 21, "Is a directory"),
        _ => return format!("OSError: {err}: {}", repr(&path.to_string_lossy())),
    };
    format!("{name}: [Errno {errno}] {text}: {}", repr(&path.to_string_lossy()))
}

/// The last line of the traceback Python prints when `program` cannot be started.
pub fn spawn_error(err: &io::Error, program: &str) -> String {
    if err.kind() != io::ErrorKind::NotFound {
        return format!("OSError: {err}");
    }
    if cfg!(windows) {
        "FileNotFoundError: [WinError 2] The system cannot find the file specified".to_string()
    } else {
        format!(
            "FileNotFoundError: [Errno 2] No such file or directory: {}",
            repr(program)
        )
    }
}
