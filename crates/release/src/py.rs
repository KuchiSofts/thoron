// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What these programs say as Python said it for the tools they replace (thoron-common's): a path as pathlib
//! writes it, a file's text as `Path.read_text()` reads it, and an error of the system or of a UTF-8 decoding in
//! Python's words.

use std::path::Path;

pub use thoron_common::python::{
    casefold, decode, fixed, is_space, list, repr, split, splitlines, strip, universal_newlines, utf8_error,
};

/// A path as `str(pathlib.Path(...))` writes it: Windows' separator on Windows, no repeated separator, no `.`
/// part and no separator at the end.
pub fn path_str(path: &Path) -> String {
    thoron_common::paths::display(path)
}

/// An error opening or reading a file as Python's `open()` says it: `[Errno 2] No such file or directory: 'x'`.
pub fn open_error(error: &std::io::Error, path: &Path) -> String {
    thoron_common::python::open_error(error, &path_str(path)).message
}

/// An error of a call to the system as Python's `os` functions say it: on Windows `[WinError 3] The system cannot
/// find the path specified: 'x'`, elsewhere as `open_error`.
pub fn os_error(error: &std::io::Error, path: &Path) -> String {
    thoron_common::python::os_error(error, &path_str(path)).message
}

/// Text read as `Path.read_text(encoding="utf-8")` reads it: line ends made `\n`; with `sig` a byte order mark
/// at the start is left out (`utf-8-sig`). The error is Python's, for an `OSError` or a `UnicodeDecodeError`.
pub fn read_text(path: &Path, sig: bool) -> Result<String, ReadError> {
    let read = if sig {
        thoron_common::python::read_text_sig(path)
    } else {
        thoron_common::python::read_text(path)
    };
    read.map_err(|e| {
        if thoron_common::python::is_decode_error(&e) {
            ReadError::Decode(e.to_string())
        } else {
            ReadError::Os(open_error(&e, path))
        }
    })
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

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)` as Python 3.12.4 and later make it (thoron-common's `try_mkdtemp`: on
/// Windows a folder only its owner, SYSTEM and the Administrators may use).
pub use thoron_common::python::try_mkdtemp as mkdtemp_private;

/// A text as a case-insensitive pattern of ASCII letters sees it in Python (`re.IGNORECASE`): Python also takes the
/// dotted capital I (U+0130) and the dotless small i (U+0131) for `i`, which Rust's simple case folding does not.
pub fn ignorecase(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(['\u{130}', '\u{131}']) {
        std::borrow::Cow::Owned(text.replace(['\u{130}', '\u{131}'], "i"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}
