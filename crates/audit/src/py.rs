// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python 3.12's ways with text, bytes, files and errors that the tools' output depends on (thoron-common's), and
//! the exception a tool ends with.

use std::fmt;
use std::fs::File;
use std::io;
use std::path::Path;

pub use thoron_common::paths::{os_join as join, path_str};
pub use thoron_common::python::{
    bytes_repr, digit, head, int, is_space, is_word, list, lower, repr, split, splitlines, strip, thousands,
};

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

/// `data.decode("utf-8", "replace")`.
pub fn decode_replace(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// `data.decode("utf-8")`, with the UnicodeDecodeError Python raises.
pub fn decode_utf8(data: &[u8]) -> Result<&str, PyError> {
    thoron_common::python::decode_utf8(data).map_err(|message| PyError::new("UnicodeDecodeError", message))
}

/// The OSError Python's `open()` raises for a failed file operation on `name`.
pub fn os_error(error: &io::Error, name: &str) -> PyError {
    let error = thoron_common::python::open_error(error, name);
    PyError::new(error.class, error.message)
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
