// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Python checks printed and read, done as Python does it: floats as `repr` and `format(x, "g")` give
//! them, `round`, `statistics.median`, Python's idea of white space and of line ends, its text files (CRLF on
//! Windows), its error texts, and paths as pathlib writes them.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub use thoron_common::python::repr;

/// What ended a check the way an uncaught Python exception or `SystemExit` ended it: the text it printed to
/// stderr, and exit status 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash(pub String);

impl Crash {
    pub fn new(text: impl Into<String>) -> Crash {
        Crash(text.into())
    }
}

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub use thoron_common::python::{
    float_repr, format_g, head as prefix, is_space, lstrip, median, native_newlines, round as round_to, round_whole,
    split as split_words, strip, universal_newlines, utf16le, write_text,
};

/// `str.splitlines(keepends)`: lines ended by any of Python's line breaks.
pub fn splitlines(text: &str, keepends: bool) -> Vec<&str> {
    if keepends {
        thoron_common::python::splitlines_keepends(text)
    } else {
        thoron_common::python::splitlines(text)
    }
}

/// Bytes decoded as UTF-8 strictly, or the text of Python's UnicodeDecodeError.
pub fn utf8(bytes: &[u8]) -> Result<&str, String> {
    thoron_common::python::decode_utf8(bytes)
}

/// Why reading a text file failed, as Python says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// OSError: the text of the exception.
    Os(String),
    /// UnicodeDecodeError (a ValueError): its text.
    Decode(String),
}

impl ReadError {
    /// The exception's text, as `str(exc)` gives it.
    pub fn text(&self) -> &str {
        match self {
            ReadError::Os(text) | ReadError::Decode(text) => text,
        }
    }

    /// The last line of Python's traceback for it.
    pub fn crash(&self) -> Crash {
        match self {
            ReadError::Os(text) => Crash(format!("{}: {text}", os_error_name(text))),
            ReadError::Decode(text) => Crash(format!("UnicodeDecodeError: {text}")),
        }
    }
}

fn os_error_name(text: &str) -> &'static str {
    if text.starts_with("[Errno 2]") {
        "FileNotFoundError"
    } else if text.starts_with("[Errno 13]") {
        "PermissionError"
    } else if text.starts_with("[Errno 21]") {
        "IsADirectoryError"
    } else {
        "OSError"
    }
}

/// `Path.read_text(encoding=...)`: the file as text, its line ends read as "\n". `sig`: a UTF-8 byte order mark at
/// the start is dropped ("utf-8-sig"); `replace`: bytes that are no UTF-8 read as U+FFFD (errors="replace").
pub fn read_text_as(path: &Path, sig: bool, replace: bool) -> Result<String, ReadError> {
    let bytes = fs::read(path).map_err(|err| ReadError::Os(os_error(&err, path)))?;
    let mut bytes = bytes.as_slice();
    if sig {
        bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    }
    let text = if replace {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        utf8(bytes).map_err(ReadError::Decode)?.to_string()
    };
    Ok(universal_newlines(&text))
}

/// `Path.read_text(encoding="utf-8")`.
pub fn read_text(path: &Path) -> Result<String, ReadError> {
    read_text_as(path, false, false)
}

/// The bytes Python writes for `text` in a text file.
pub fn text_file(text: &str) -> Vec<u8> {
    native_newlines(text).into_bytes()
}

/// The text of the OSError Python raises for `err` on `path`: `[Errno 2] No such file or directory: 'x'`.
pub fn os_error(err: &io::Error, path: &Path) -> String {
    thoron_common::python::open_error(err, &path.to_string_lossy()).message
}

/// A path as `pathlib.Path(text)` writes it: "." parts and doubled or trailing separators gone, and on Windows
/// every separator a backslash.
pub fn path(text: impl AsRef<OsStr>) -> PathBuf {
    PathBuf::from(thoron_common::paths::path_str(&text.as_ref().to_string_lossy()))
}

/// `str(path)`.
pub fn text_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `path.name`.
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The entries of a folder whose names `matches` (a pattern of one folder level, as `Path.glob` takes it: on
/// Windows without regard to case), in the order the folder lists them.
pub fn glob(folder: &Path, matches: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            matches(&if cfg!(windows) { name.to_lowercase() } else { name })
        })
        .map(|entry| entry.path())
        .collect()
}

/// The key pathlib sorts paths by: their parts, without regard to case on Windows.
pub fn sort_key(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| {
            let text = part.as_os_str().to_string_lossy().into_owned();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        })
        .collect()
}

/// `Path.suffix`: the last dot and what follows it in the name, or nothing.
pub fn suffix(path: &Path) -> String {
    let name = name_of(path);
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => name[at..].to_string(),
        _ => String::new(),
    }
}

/// `Path.relative_to(base).as_posix()`.
pub fn relative_posix(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    rel.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every file under `folder`, as `sorted(p for p in folder.rglob("*") if p.is_file())` lists them.
pub fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort_by_cached_key(|path| sort_key(path));
    found
}

/// `shutil.copy2`: the file and its modification time.
pub fn copy2(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    if let Ok(modified) = fs::metadata(from).and_then(|meta| meta.modified()) {
        if let Ok(file) = fs::File::options().write(true).open(to) {
            let _ = file.set_modified(modified);
        }
    }
    Ok(())
}

pub use thoron_common::python::mkdtemp;

/// `shutil.rmtree(path, ignore_errors=True)`.
pub fn rmtree_quiet(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

/// `time.time()`.
pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}
