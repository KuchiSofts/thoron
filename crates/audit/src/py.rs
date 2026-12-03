// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python 3.12's ways with text, bytes, files and errors that the tools' output depends on.

use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;

use crate::pychars::{DIGIT, LOWERED, UNPRINTABLE, WORD};

/// Python's `repr()` of a string. (thoron_common::python::repr shows characters past U+00AD that Python escapes,
/// such as U+200B or U+2028, as they are.)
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
            '\0'..='\u{1f}' | '\u{7f}' => out.push_str(&format!("\\x{:02x}", c as u32)),
            c if !c.is_ascii() && in_ranges(&UNPRINTABLE, c).is_some() => {
                let code = c as u32;
                out.push_str(&match code {
                    0..=0xFF => format!("\\x{code:02x}"),
                    0x100..=0xFFFF => format!("\\u{code:04x}"),
                    _ => format!("\\U{code:08x}"),
                });
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// Python's printing of a list of strings: `['a', 'b']`.
pub fn list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| repr(item)).collect();
    format!("[{}]", quoted.join(", "))
}

/// An exception the Python tool did not catch: the last line of its traceback is `kind: message`, exit status 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PyError {
    pub kind: String,
    pub message: String,
}

impl PyError {
    pub fn new(kind: &str, message: impl Into<String>) -> PyError {
        PyError {
            kind: kind.to_string(),
            message: message.into(),
        }
    }

    pub fn value(message: impl Into<String>) -> PyError {
        PyError::new("ValueError", message)
    }

    pub fn runtime(message: impl Into<String>) -> PyError {
        PyError::new("RuntimeError", message)
    }

    pub fn bad_zip(message: impl Into<String>) -> PyError {
        PyError::new("zipfile.BadZipFile", message)
    }
}

impl fmt::Display for PyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.message.is_empty() {
            write!(f, "{}", self.kind)
        } else {
            write!(f, "{}: {}", self.kind, self.message)
        }
    }
}

/// `str.isspace()`, which is also what `str.strip()`, `str.split()` and `re`'s `\s` take as white space.
pub fn is_space(c: char) -> bool {
    matches!(
        c,
        '\t'..='\r'
            | '\u{1c}'..=' '
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.split()`.
pub fn split(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|part| !part.is_empty()).collect()
}

/// `str.splitlines()`.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        ) {
            lines.push(&text[start..i]);
            start = i + c.len_utf8();
            if c == '\r' && chars.peek().map(|&(_, next)| next) == Some('\n') {
                chars.next();
                start += 1;
            }
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn in_ranges(table: &[(u32, u32)], c: char) -> Option<(u32, u32)> {
    let code = c as u32;
    let index = table.partition_point(|&(first, _)| first <= code);
    let (first, last) = *table.get(index.checked_sub(1)?)?;
    (code <= last).then_some((first, last))
}

/// A word character of `re` (`str.isalnum()` or `_`).
pub fn is_word(c: char) -> bool {
    if c.is_ascii() {
        c.is_ascii_alphanumeric() || c == '_'
    } else {
        in_ranges(&WORD, c).is_some()
    }
}

/// The value of a decimal digit (`str.isdecimal()`, `re`'s `\d`).
pub fn digit(c: char) -> Option<u32> {
    if c.is_ascii() {
        return c.to_digit(10);
    }
    in_ranges(&DIGIT, c).map(|(zero, _)| (c as u32 - zero) % 10)
}

/// `int(text)` of a string of decimal digits (as `\d+` matched it); a value past u64 counts as u64::MAX.
pub fn int(text: &str) -> u64 {
    text.chars()
        .filter_map(digit)
        .fold(0u64, |value, d| value.saturating_mul(10).saturating_add(u64::from(d)))
}

fn python_lowers(c: char) -> bool {
    let code = c as u32;
    let index = LOWERED.partition_point(|&(first, _, _)| first <= code);
    index
        .checked_sub(1)
        .map(|i| LOWERED[i])
        .is_some_and(|(first, last, step)| code <= last && (code - first) % step == 0)
}

/// `str.lower()`: Rust's lowercase, except for characters Unicode gave a lowercase after Python 3.12's Unicode 15.
pub fn lower(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let newer = |c: char| !python_lowers(c) && c.to_lowercase().ne(std::iter::once(c));
    if !text.chars().any(newer) {
        return text.to_lowercase();
    }
    let mut out = String::with_capacity(text.len());
    let mut start = 0;
    for (i, c) in text.char_indices() {
        if newer(c) {
            out.push_str(&text[start..i].to_lowercase());
            out.push(c);
            start = i + c.len_utf8();
        }
    }
    out.push_str(&text[start..].to_lowercase());
    out
}

/// `text[:count]`: the first `count` characters.
pub fn head(text: &str, count: usize) -> &str {
    text.char_indices().nth(count).map_or(text, |(i, _)| &text[..i])
}

/// `f"{number:,}"`.
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// `data.decode("utf-8", "replace")`.
pub fn decode_replace(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// `data.decode("utf-8")`, with the UnicodeDecodeError Python raises.
pub fn decode_utf8(data: &[u8]) -> Result<&str, PyError> {
    let error = match std::str::from_utf8(data) {
        Ok(text) => return Ok(text),
        Err(error) => error,
    };
    let start = error.valid_up_to();
    let (end, reason) = match error.error_len() {
        Some(1) if !(0xC2..=0xF4).contains(&data[start]) => (start + 1, "invalid start byte"),
        Some(len) => (start + len, "invalid continuation byte"),
        None => (data.len(), "unexpected end of data"),
    };
    let message = if end == start + 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            data[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    };
    Err(PyError::new("UnicodeDecodeError", message))
}

/// Python's repr of a bytes object: `b'...'`.
pub fn bytes_repr(data: &[u8]) -> String {
    let quote = if data.contains(&b'\'') && !data.contains(&b'"') {
        b'"'
    } else {
        b'\''
    };
    let mut out = String::from("b");
    out.push(quote as char);
    for &b in data {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'\t' => out.push_str("\\t"),
            b'\n' => out.push_str("\\n"),
            b'\r' => out.push_str("\\r"),
            b if b == quote => {
                out.push('\\');
                out.push(b as char);
            }
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push(quote as char);
    out
}

/// The OSError Python raises for a failed file operation on `name`.
pub fn os_error(error: &io::Error, name: &str) -> PyError {
    let (kind, errno, text) = match (error.kind(), error.raw_os_error()) {
        (io::ErrorKind::NotFound, _) => ("FileNotFoundError", 2, "No such file or directory"),
        (io::ErrorKind::PermissionDenied, _) => ("PermissionError", 13, "Permission denied"),
        (_, Some(21)) if cfg!(unix) => ("IsADirectoryError", 21, "Is a directory"),
        (_, Some(20)) if cfg!(unix) => ("NotADirectoryError", 20, "Not a directory"),
        (_, Some(123)) if cfg!(windows) => ("OSError", 22, "Invalid argument"),
        _ => return PyError::new("OSError", format!("{error}: {}", repr(name))),
    };
    PyError::new(kind, format!("[Errno {errno}] {text}: {}", repr(name)))
}

/// `open(path, "rb")`: a file to read, refused as Python refuses it (a folder is never one).
pub fn open(path: &Path, name: &str) -> Result<File, PyError> {
    let file = File::open(path).map_err(|e| os_error(&e, name))?;
    #[cfg(unix)]
    if file.metadata().is_ok_and(|m| m.is_dir()) {
        return Err(PyError::new(
            "IsADirectoryError",
            format!("[Errno 21] Is a directory: {}", repr(name)),
        ));
    }
    Ok(file)
}

/// `str(pathlib.Path(text))`: separators made the system's, empty and `.` parts dropped.
pub fn path_str(text: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.to_string()
    };
    let (anchor, rest) = if cfg!(windows) {
        let bytes = text.as_bytes();
        let drive = if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            2
        } else if text.starts_with("\\\\") {
            // \\server\share: the share is part of the anchor
            let parts: Vec<usize> = text.match_indices('\\').map(|(i, _)| i).collect();
            match parts.get(3) {
                Some(&end) => end,
                None => text.len(),
            }
        } else {
            0
        };
        let root = text[drive..].starts_with('\\');
        let split = drive + usize::from(root);
        (text[..split].to_string(), &text[split..])
    } else if text.starts_with("//") && !text.starts_with("///") {
        ("//".to_string(), &text[2..])
    } else if text.starts_with('/') {
        ("/".to_string(), text.trim_start_matches('/'))
    } else {
        (String::new(), &text[..])
    };
    let parts: Vec<&str> = rest.split(sep).filter(|p| !p.is_empty() && *p != ".").collect();
    if anchor.is_empty() && parts.is_empty() {
        return ".".to_string();
    }
    anchor + &parts.join(&sep.to_string())
}

/// `os.path.join(top, name)`.
pub fn join(top: &str, name: &str) -> String {
    let ends = if cfg!(windows) {
        top.ends_with(['/', '\\']) || (top.len() == 2 && top.as_bytes()[1] == b':')
    } else {
        top.ends_with('/')
    };
    if top.is_empty() || ends {
        format!("{top}{name}")
    } else {
        format!("{top}{}{name}", std::path::MAIN_SEPARATOR)
    }
}
