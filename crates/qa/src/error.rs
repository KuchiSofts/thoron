// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Errors in the families Python's checks catch by name, so a port catches the same ones: an `except OSError`
//! is [`Error::is_os`], an `except RuntimeError` is [`Error::is_runtime`], and so on. The text is what `str()` of
//! the Python exception gives.

use std::fmt;
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// OSError: a file, a socket, a program that could not be started, an HTTP error (urllib's are OSErrors).
    Os(String),
    /// ConnectionError, an OSError: the other end closed or refused the connection.
    Connection(String),
    /// TimeoutError, an OSError: a socket waited longer than its time limit.
    Timeout(String),
    /// ValueError, JSON that is not JSON among them.
    Value(String),
    /// KeyError: a key that is not there (the text is the key's repr, as Python prints it).
    Key(String),
    /// IndexError.
    Index(String),
    /// RuntimeError.
    Runtime(String),
    /// bench.BenchError.
    Bench(String),
    /// wsl_test_vm.VmError, a RuntimeError.
    Vm(String),
    /// subprocess.TimeoutExpired: a program that did not end in time.
    Expired(String),
}

impl Error {
    /// Whether `except OSError` catches it.
    pub fn is_os(&self) -> bool {
        matches!(self, Error::Os(_) | Error::Connection(_) | Error::Timeout(_))
    }

    /// Whether `except RuntimeError` catches it.
    pub fn is_runtime(&self) -> bool {
        matches!(self, Error::Runtime(_) | Error::Vm(_))
    }

    /// A KeyError for `key`, with the text Python gives it.
    pub fn key(key: &str) -> Error {
        Error::Key(thoron_common::python::repr(key))
    }

    /// The Python class name, as the last line of a traceback starts.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Os(_) => "OSError",
            Error::Connection(_) => "ConnectionError",
            Error::Timeout(_) => "TimeoutError",
            Error::Value(_) => "ValueError",
            Error::Key(_) => "KeyError",
            Error::Index(_) => "IndexError",
            Error::Runtime(_) => "RuntimeError",
            Error::Bench(_) => "BenchError",
            Error::Vm(_) => "VmError",
            Error::Expired(_) => "TimeoutExpired",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::Os(t)
            | Error::Connection(t)
            | Error::Timeout(t)
            | Error::Value(t)
            | Error::Key(t)
            | Error::Index(t)
            | Error::Runtime(t)
            | Error::Bench(t)
            | Error::Vm(t)
            | Error::Expired(t) => t,
        };
        f.write_str(text)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout("timed out".into()),
            io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe => Error::Connection(os_text(&e)),
            _ => Error::Os(os_text(&e)),
        }
    }
}

/// An operating system error as Python writes it: `[WinError 2] The system cannot find the file specified` on
/// Windows, `[Errno 2] No such file or directory` elsewhere; other errors keep their own text.
pub fn os_text(e: &io::Error) -> String {
    let Some(code) = e.raw_os_error() else {
        return e.to_string();
    };
    let text = e.to_string();
    let text = text.strip_suffix(&format!(" (os error {code})")).unwrap_or(&text);
    // Python takes the trailing dots and white space off the system's message
    let text = text.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    if cfg!(windows) {
        format!("[WinError {code}] {text}")
    } else {
        format!("[Errno {code}] {text}")
    }
}

pub type Result<T> = std::result::Result<T, Error>;
