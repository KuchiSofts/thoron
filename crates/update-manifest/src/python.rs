// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text as the Python tools printed it: a path as `str(Path(...))` writes it, an OSError as `str(exc)` words it,
//! and `bytes.strip()`.

use std::io;
use std::path::Path;

/// `data.strip()` of bytes: ASCII whitespace off both ends.
pub fn strip_bytes(data: &[u8]) -> &[u8] {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    let start = data.iter().position(|b| !space(b)).unwrap_or(data.len());
    let end = data.iter().rposition(|b| !space(b)).map_or(start, |i| i + 1);
    &data[start..end]
}

/// The drive (`C:`, `\\server\share`) and the rest of a Windows path.
#[cfg(windows)]
fn split_drive(text: &str) -> (&str, &str) {
    let b = text.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return text.split_at(2);
    }
    if let Some(rest) = text.strip_prefix(r"\\") {
        let Some(first) = rest.find('\\') else {
            return (text, "");
        };
        let after = 2 + first + 1;
        let end = text[after..].find('\\').map_or(text.len(), |i| after + i);
        return text.split_at(end);
    }
    ("", text)
}

/// `str(Path(path))`: the separators of the system, no `.` step, no doubled or trailing separator.
pub fn path_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    {
        let text = text.replace('/', "\\");
        let (drive, rest) = split_drive(&text);
        let rooted = rest.starts_with('\\');
        let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty() && *p != ".").collect();
        let mut out = drive.to_string();
        if rooted {
            out.push('\\');
        }
        out.push_str(&parts.join("\\"));
        if out.is_empty() {
            ".".into()
        } else {
            out
        }
    }
    #[cfg(not(windows))]
    {
        let root = if text.starts_with("//") && !text.starts_with("///") {
            "//"
        } else if text.starts_with('/') {
            "/"
        } else {
            ""
        };
        let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
        let out = format!("{root}{}", parts.join("/"));
        if out.is_empty() {
            ".".into()
        } else {
            out
        }
    }
}

/// `Path(path).name`: the last step of the path, or nothing.
pub fn path_name(path: &Path) -> String {
    let text = path_text(path);
    let last = text.rsplit(['/', '\\']).next().unwrap_or("");
    if last == "." || last.ends_with(':') {
        String::new()
    } else {
        last.to_string()
    }
}

/// `str(exc)` of the OSError that opening `path` raises in Python: `[Errno 2] No such file or directory: 'x'`.
pub fn os_error(error: &io::Error, path: &Path) -> String {
    let named = thoron_common::python::repr(&path_text(path));
    let (errno, words) = match error.kind() {
        io::ErrorKind::NotFound => (2, "No such file or directory"),
        io::ErrorKind::PermissionDenied => (13, "Permission denied"),
        io::ErrorKind::AlreadyExists => (17, "File exists"),
        io::ErrorKind::IsADirectory => (21, "Is a directory"),
        io::ErrorKind::NotADirectory => (20, "Not a directory"),
        io::ErrorKind::InvalidInput | io::ErrorKind::InvalidFilename => (22, "Invalid argument"),
        _ => return format!("{error}: {named}"),
    };
    format!("[Errno {errno}] {words}: {named}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_errors_as_python_writes_them() {
        assert_eq!(strip_bytes(b" \r\nkey\n\x0b"), b"key");
        assert_eq!(strip_bytes(b" \n"), b"");
        #[cfg(windows)]
        {
            assert_eq!(path_text(Path::new("C:/x//y/./update.json")), r"C:\x\y\update.json");
            assert_eq!(path_text(Path::new(r"\\server\share\x\")), r"\\server\share\x");
            assert_eq!(path_text(Path::new("./a")), "a");
            assert_eq!(path_name(Path::new("C:/x/update.json")), "update.json");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(path_text(Path::new("/x//y/./update.json/")), "/x/y/update.json");
            assert_eq!(path_name(Path::new("/x/update.json")), "update.json");
        }
        assert_eq!(path_text(Path::new("")), ".");
        let missing = io::Error::from(io::ErrorKind::NotFound);
        assert_eq!(
            os_error(&missing, Path::new("missing.json")),
            "[Errno 2] No such file or directory: 'missing.json'"
        );
    }
}
