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
    /// TypeError: `json.loads(None)`, `None + 1` and the like. Not a ValueError: `except (OSError, RuntimeError,
    /// ValueError)` lets it through.
    Type(String),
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
    /// StopIteration: `next()` of an iterator with nothing more (its text is empty).
    Iteration,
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

    /// The Python class name, as the last line of a traceback starts. An OSError is named as Python names it by
    /// its error number (FileNotFoundError for "[Errno 2] ..." or "[WinError 2] ...", and so on).
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Os(t) if t.starts_with("<urlopen error ") => "urllib.error.URLError",
            Error::Os(t) if t.starts_with("HTTP Error ") => "urllib.error.HTTPError",
            Error::Os(t) => os_kind(t).unwrap_or("OSError"),
            Error::Connection(t) => os_kind(t).unwrap_or("ConnectionError"),
            Error::Timeout(t) => os_kind(t).unwrap_or("TimeoutError"),
            Error::Value(t) => value_kind(t),
            Error::Type(_) => "TypeError",
            Error::Key(_) => "KeyError",
            Error::Index(_) => "IndexError",
            Error::Runtime(_) => "RuntimeError",
            Error::Bench(_) => "BenchError",
            Error::Vm(_) => "VmError",
            Error::Expired(_) => "subprocess.TimeoutExpired",
            Error::Iteration => "StopIteration",
        }
    }

    /// The last line of the traceback Python prints for it: "FileNotFoundError: [Errno 2] ...", or the class
    /// alone when its text is empty ("StopIteration").
    pub fn line(&self) -> String {
        let text = self.to_string();
        if text.is_empty() {
            self.kind().to_string()
        } else {
            format!("{}: {text}", self.kind())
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
            | Error::Type(t)
            | Error::Key(t)
            | Error::Index(t)
            | Error::Runtime(t)
            | Error::Bench(t)
            | Error::Vm(t)
            | Error::Expired(t) => t,
            Error::Iteration => "",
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
        // a program Command could not find: Python's CreateProcess (or exec) error
        if e.kind() == io::ErrorKind::NotFound && e.to_string() == "program not found" {
            return if cfg!(windows) {
                "[WinError 2] The system cannot find the file specified".into()
            } else {
                "[Errno 2] No such file or directory".into()
            };
        }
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

/// The ValueError subclass a text comes from, as the last line of a traceback names it: json's "Expecting value:
/// line 1 column 1 (char 0)" is a json.decoder.JSONDecodeError, "'utf-8' codec can't decode ..." a
/// UnicodeDecodeError.
fn value_kind(text: &str) -> &'static str {
    static JSON: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r": line \d+ column \d+ \(char \d+\)\z").expect("valid"));
    if text.starts_with("'utf-8' codec can't decode ") {
        "UnicodeDecodeError"
    } else if JSON.is_match(text) {
        "json.decoder.JSONDecodeError"
    } else {
        "ValueError"
    }
}

/// The OSError subclass Python makes of an error whose text starts "[Errno N]" or "[WinError N]" (PEP 3151), None
/// for one it keeps an OSError (or for a text with no number).
pub fn os_kind(text: &str) -> Option<&'static str> {
    let number = |rest: &str| -> Option<i64> {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        rest[digits.len()..]
            .starts_with(']')
            .then(|| digits.parse().ok())
            .flatten()
    };
    let errno = if let Some(rest) = text.strip_prefix("[WinError ") {
        winerror_to_errno(number(rest)?)
    } else {
        number(text.strip_prefix("[Errno ")?)?
    };
    errno_kind(errno)
}

/// CPython's `winerror_to_errno` (PC/errmap.h) for the codes that pick a subclass.
fn winerror_to_errno(winerror: i64) -> i64 {
    match winerror {
        // Winsock's codes are errno values, a few of them less 10000
        10004 | 10009 | 10013 | 10014 | 10022 | 10024 => winerror - 10000,
        10000..=11999 => winerror,
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => 13,
        80 | 183 => 17,
        267 => 20,
        109 | 232 => 32,
        128 | 129 => 10,
        89 | 164 | 215 => 11,
        _ => 22,
    }
}

/// The subclass of OSError for an errno (Objects/exceptions.c; on Windows the socket errors are Winsock's).
fn errno_kind(errno: i64) -> Option<&'static str> {
    let common = match errno {
        1 | 13 => Some("PermissionError"),
        2 => Some("FileNotFoundError"),
        3 => Some("ProcessLookupError"),
        4 => Some("InterruptedError"),
        10 => Some("ChildProcessError"),
        11 => Some("BlockingIOError"),
        17 => Some("FileExistsError"),
        20 => Some("NotADirectoryError"),
        21 => Some("IsADirectoryError"),
        32 => Some("BrokenPipeError"),
        _ => None,
    };
    common.or(if cfg!(windows) {
        match errno {
            10035..=10037 => Some("BlockingIOError"),
            10053 => Some("ConnectionAbortedError"),
            10054 => Some("ConnectionResetError"),
            10058 => Some("BrokenPipeError"),
            10060 => Some("TimeoutError"),
            10061 => Some("ConnectionRefusedError"),
            _ => None,
        }
    } else {
        match errno {
            114 | 115 => Some("BlockingIOError"),
            103 => Some("ConnectionAbortedError"),
            104 => Some("ConnectionResetError"),
            108 => Some("BrokenPipeError"),
            110 => Some("TimeoutError"),
            111 => Some("ConnectionRefusedError"),
            _ => None,
        }
    })
}

pub type Result<T> = std::result::Result<T, Error>;
