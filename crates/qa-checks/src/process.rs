// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Programs run as the Python checks ran them with `subprocess`: thoron-qa's runs (their output captured as text,
//! a time limit, their exit status as Python gives it), ended as the checks end: with the last line of Python's
//! traceback.

use crate::py::Crash;
use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

pub use thoron_common::python::returncode;

/// The exception Python raises when a program cannot be started.
pub fn not_started(program: &OsStr, err: &std::io::Error) -> Crash {
    Crash(thoron_common::python::spawn_error(err, &program.to_string_lossy()).to_string())
}

/// What a program printed, as `subprocess.run(..., capture_output=True, text=True)` gives it: line ends read as "\n".
pub fn text(bytes: &[u8]) -> String {
    crate::py::universal_newlines(&String::from_utf8_lossy(bytes))
}

/// `subprocess.run([program, *args], capture_output=True, text=True, timeout=timeout)`: past `timeout` it is
/// killed and the check ends as `subprocess.TimeoutExpired` ended it. The exit status and the text it printed to
/// stdout.
pub fn run(program: &Path, args: &[String], timeout: Duration) -> Result<(i64, String), Crash> {
    let mut command = Command::new(program);
    command.args(args);
    let done = thoron_qa::process::run(&mut command, Some(timeout.as_secs_f64())).map_err(|e| Crash(e.line()))?;
    Ok((done.code, done.text()))
}

/// `subprocess.run(args, capture_output=True)` whose result is not looked at: started, waited for.
pub fn run_quiet(program: &OsStr, args: &[&OsStr]) -> Result<(), Crash> {
    let mut command = Command::new(program);
    command.args(args);
    thoron_qa::process::run(&mut command, None)
        .map(|_| ())
        .map_err(|e| Crash(e.line()))
}

/// The text a program printed to stdout (`subprocess.run(args, capture_output=True, text=True).stdout`).
pub fn output(program: &OsStr, args: &[&OsStr]) -> Result<String, Crash> {
    let mut command = Command::new(program);
    command.args(args);
    let done = thoron_qa::process::run(&mut command, None).map_err(|e| Crash(e.line()))?;
    Ok(done.text())
}
