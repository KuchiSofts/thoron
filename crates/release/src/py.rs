// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What these programs say as Python said it for the tools they replace: a path as pathlib writes it, a file's
//! text as `Path.read_text()` reads it, and an error of the system or of a UTF-8 decoding in Python's words.

use std::fs;
use std::io;
use std::path::Path;

pub use thoron_common::python::{list, repr};

/// A path as `str(pathlib.Path(...))` writes it: Windows' separator on Windows, no repeated separator, no `.`
/// part and no separator at the end.
pub fn path_str(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    normalize(&text, cfg!(windows))
}

fn normalize(text: &str, windows: bool) -> String {
    if windows {
        let text = text.replace('/', "\\");
        // the drive (C:) or the share (\\server\share), then the root, then the parts
        let (anchor, rest) = if text.starts_with("\\\\") && !text.starts_with("\\\\\\") {
            let parts: Vec<&str> = text[2..].splitn(3, '\\').collect();
            if parts.len() >= 2 && !parts[0].is_empty() && !parts[1].is_empty() {
                let share = format!("\\\\{}\\{}", parts[0], parts[1]);
                let rest = parts.get(2).copied().unwrap_or("");
                (format!("{share}\\"), rest.to_string())
            } else {
                (String::new(), text.clone())
            }
        } else if text.len() >= 2 && text.as_bytes()[1] == b':' && text.as_bytes()[0].is_ascii_alphabetic() {
            let rest = &text[2..];
            if let Some(stripped) = rest.strip_prefix('\\') {
                (format!("{}\\", &text[..2]), stripped.to_string())
            } else {
                (text[..2].to_string(), rest.to_string())
            }
        } else if let Some(stripped) = text.strip_prefix('\\') {
            ("\\".to_string(), stripped.to_string())
        } else {
            (String::new(), text.clone())
        };
        let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty() && *p != ".").collect();
        let joined = format!("{anchor}{}", parts.join("\\"));
        if joined.is_empty() {
            ".".to_string()
        } else {
            joined
        }
    } else {
        let root = if text.starts_with("//") && !text.starts_with("///") {
            "//"
        } else if text.starts_with('/') {
            "/"
        } else {
            ""
        };
        let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        let joined = format!("{root}{}", parts.join("/"));
        if joined.is_empty() {
            ".".to_string()
        } else {
            joined
        }
    }
}

/// The text the system gives for an error, without Rust's ` (os error N)`.
fn system_text(error: &io::Error) -> String {
    let text = error.to_string();
    match text.rfind(" (os error ") {
        Some(at) if text.ends_with(')') => text[..at].to_string(),
        _ => text,
    }
}

fn errno_text(errno: i32) -> &'static str {
    match errno {
        2 => "No such file or directory",
        9 => "Bad file descriptor",
        12 => "Not enough space",
        13 => "Permission denied",
        17 => "File exists",
        18 => "Cross-device link",
        20 => "Not a directory",
        21 => "Is a directory",
        24 => "Too many open files",
        28 => "No space left on device",
        _ => "Invalid argument",
    }
}

/// The C runtime's errno for a Windows error (its `_dosmaperr`).
#[cfg(windows)]
fn errno_of(code: i32) -> i32 {
    match code {
        2 | 3 | 15 | 18 | 53 | 161 | 206 => 2,
        4 => 24,
        5 | 32 | 33 | 19 | 65 | 82 | 108 | 1816 => 13,
        6 => 9,
        8 | 14 => 12,
        17 => 18,
        80 | 183 => 17,
        112 => 28,
        _ => 22,
    }
}

/// An error opening or reading a file as Python's `open()` says it: `[Errno 2] No such file or directory: 'x'`.
pub fn open_error(error: &io::Error, path: &Path) -> String {
    let name = repr(&path_str(path));
    #[cfg(windows)]
    {
        if let Some(code) = error.raw_os_error() {
            let errno = errno_of(code);
            return format!("[Errno {errno}] {}: {name}", errno_text(errno));
        }
    }
    #[cfg(unix)]
    {
        if let Some(errno) = error.raw_os_error() {
            return format!("[Errno {errno}] {}: {name}", system_text(error));
        }
    }
    let _ = errno_text;
    format!("{}: {name}", system_text(error))
}

/// An error of a call to the system as Python's `os` functions say it: on Windows `[WinError 3] The system cannot
/// find the path specified: 'x'`, elsewhere as `open_error`.
pub fn os_error(error: &io::Error, path: &Path) -> String {
    #[cfg(windows)]
    {
        if let Some(code) = error.raw_os_error() {
            return format!("[WinError {code}] {}: {}", system_text(error), repr(&path_str(path)));
        }
    }
    open_error(error, path)
}

/// Why `data` is not UTF-8, as Python's codec says it.
pub fn utf8_error(data: &[u8], error: std::str::Utf8Error) -> String {
    let at = error.valid_up_to();
    let (length, reason) = match error.error_len() {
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

/// Text read as `Path.read_text(encoding="utf-8")` reads it: line ends made `\n`; with `sig` a byte order mark
/// at the start is left out (`utf-8-sig`). The error is Python's, for an `OSError` or a `UnicodeDecodeError`.
pub fn read_text(path: &Path, sig: bool) -> Result<String, ReadError> {
    let data = fs::read(path).map_err(|e| ReadError::Os(open_error(&e, path)))?;
    let body = if sig {
        data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data)
    } else {
        &data[..]
    };
    let text = decode(body).map_err(ReadError::Decode)?;
    Ok(universal_newlines(&text))
}

/// Why a file's text could not be read: the system's error, or bytes that are not UTF-8 (a `ValueError` in
/// Python, which some tools catch and some do not).
#[derive(Debug)]
pub enum ReadError {
    Os(String),
    Decode(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Os(text) | ReadError::Decode(text) => f.write_str(text),
        }
    }
}

/// `\r\n` and a lone `\r` made `\n`, as Python's text files read them.
pub fn universal_newlines(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Python's `str.splitlines()`: every line end Python knows, the ends left out.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes: Vec<(usize, char)> = text.char_indices().collect();
    let mut i = 0;
    while i < bytes.len() {
        let (at, c) = bytes[i];
        let end = match c {
            '\r' => {
                if bytes.get(i + 1).map(|(_, n)| *n) == Some('\n') {
                    i += 1;
                    Some(at + 2)
                } else {
                    Some(at + 1)
                }
            }
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                Some(at + c.len_utf8())
            }
            _ => None,
        };
        if let Some(end) = end {
            out.push(&text[start..at]);
            start = end;
        }
        i += 1;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Python's `str.strip()` with no argument: Unicode white space at both ends.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// Python's `str.isspace()` for one character.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\x1c'..='\x1f')
}

/// Python's `str.split()` with no argument.
pub fn split(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|s| !s.is_empty()).collect()
}

/// `f"{x:.1f}"`: a number with one digit after the point, rounded half to even as Python rounds.
pub fn fixed(value: f64, digits: usize) -> String {
    format!("{value:.digits$}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_as_pathlib_writes_them() {
        assert_eq!(normalize("a/b//c/./d/", true), "a\\b\\c\\d");
        assert_eq!(normalize("C:/x/", true), "C:\\x");
        assert_eq!(normalize("C:\\", true), "C:\\");
        assert_eq!(normalize("", true), ".");
        assert_eq!(normalize("\\\\server\\share\\x", true), "\\\\server\\share\\x");
        assert_eq!(normalize("a//b/./c/", false), "a/b/c");
        assert_eq!(normalize("/x/", false), "/x");
        assert_eq!(normalize("./", false), ".");
    }

    #[test]
    fn test_utf8_errors_in_pythons_words() {
        let check = |data: &[u8], want: &str| {
            let error = std::str::from_utf8(data).unwrap_err();
            assert_eq!(utf8_error(data, error), want);
        };
        check(
            b"\xff",
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        );
        check(
            b"ab\xe4A",
            "'utf-8' codec can't decode byte 0xe4 in position 2: invalid continuation byte",
        );
        check(
            b"\xf0\x9fA",
            "'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte",
        );
        check(
            b"\xe4\xb8",
            "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data",
        );
    }

    #[test]
    fn test_lines_as_python_splits_them() {
        assert_eq!(splitlines("a\r\nb\rc\nd"), vec!["a", "b", "c", "d"]);
        assert_eq!(splitlines("a\n\nb\n"), vec!["a", "", "b"]);
        assert_eq!(splitlines(""), Vec::<&str>::new());
        assert_eq!(split("  a \t b\n"), vec!["a", "b"]);
    }
}
