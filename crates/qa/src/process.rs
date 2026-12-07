// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Programs the checks start: the browser under test (`subprocess.Popen`), and programs run to their end with a
//! time limit (`subprocess.run(..., capture_output=True, timeout=...)`). Exit codes are Python's: Windows' own
//! number as it is (0xC0000005 is 3221225477), a signal on Linux as its negative number.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};
use crate::py;

/// A program that was started and may still run.
pub struct Process {
    child: Option<Child>,
    pid: u32,
    code: Option<i64>,
    /// `repr(args)`: the program and its arguments as Python writes the list it was started with.
    args: String,
}

/// `repr(args)` of a command: its program and arguments as Python writes a list of them.
fn args_repr(command: &Command) -> String {
    let mut items = vec![command.get_program().to_string_lossy().into_owned()];
    items.extend(command.get_args().map(|a| a.to_string_lossy().into_owned()));
    thoron_common::python::list(&items)
}

/// The OSError Python's subprocess raised when the program could not be started (on Linux it names the program).
pub fn not_started(error: &std::io::Error, command: &Command) -> Error {
    let program = command.get_program().to_string_lossy();
    Error::Os(thoron_common::python::spawn_error(error, &program).message)
}

/// subprocess.TimeoutExpired's words: "Command '[...]' timed out after 10 seconds".
fn expired(args: &str, seconds: f64) -> Error {
    Error::Expired(format!("Command '{args}' timed out after {} seconds", py::num(seconds)))
}

impl Process {
    /// Starts `command`.
    pub fn spawn(command: &mut Command) -> Result<Process> {
        let child = command.spawn().map_err(|e| not_started(&e, command))?;
        Ok(Process {
            pid: child.id(),
            child: Some(child),
            code: None,
            args: args_repr(command),
        })
    }

    /// A stand-in for a program that has ended already, for tests.
    pub fn fake(pid: u32) -> Process {
        Process {
            child: None,
            pid,
            code: Some(0),
            args: "[]".into(),
        }
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// `proc.poll()`: the exit code once it has ended.
    pub fn poll(&mut self) -> Option<i64> {
        if self.code.is_none() {
            if let Some(child) = self.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    self.code = Some(thoron_common::python::returncode(status));
                }
            }
        }
        self.code
    }

    /// `proc.wait()`.
    pub fn wait(&mut self) -> Result<i64> {
        if let Some(code) = self.code {
            return Ok(code);
        }
        let status = match self.child.as_mut() {
            Some(child) => child.wait()?,
            None => return Ok(0),
        };
        let code = thoron_common::python::returncode(status);
        self.code = Some(code);
        Ok(code)
    }

    /// `proc.wait(timeout=seconds)`: [`Error::Expired`] when it still runs after them.
    pub fn wait_timeout(&mut self, seconds: f64) -> Result<i64> {
        let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
        let mut pause: f64 = 0.0005;
        loop {
            if let Some(code) = self.poll() {
                return Ok(code);
            }
            let left = end.saturating_duration_since(Instant::now()).as_secs_f64();
            if left <= 0.0 {
                return Err(expired(&self.args, seconds));
            }
            // as Python's own wait: short pauses that grow to 50 ms
            py::sleep(pause.min(left));
            pause = (pause * 2.0).min(0.05);
        }
    }

    /// `proc.kill()`: ended at once (TerminateProcess on Windows, SIGKILL on Linux).
    pub fn kill(&mut self) {
        if self.poll().is_none() {
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
            }
        }
    }
}

/// What a program that ran to its end left.
pub struct Output {
    pub code: i64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Output {
    /// `stdout` as text (`text=True, errors="replace"`): its line ends read as `\n`, as text mode reads them.
    pub fn text(&self) -> String {
        thoron_common::python::universal_newlines(&String::from_utf8_lossy(&self.stdout))
    }
}

/// `subprocess.run(command, capture_output=True, timeout=timeout)`: its exit code and what it wrote; a program
/// still running at the time limit is ended and [`Error::Expired`] given.
pub fn run(command: &mut Command, timeout: Option<f64>) -> Result<Output> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|e| not_started(&e, command))?;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(out) = out.as_mut() {
            let _ = out.read_to_end(&mut bytes);
        }
        bytes
    });
    let err_reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(err) = err.as_mut() {
            let _ = err.read_to_end(&mut bytes);
        }
        bytes
    });
    let pid = child.id();
    let mut process = Process {
        child: Some(child),
        pid,
        code: None,
        args: args_repr(command),
    };
    let code = match timeout {
        Some(seconds) => match process.wait_timeout(seconds) {
            Ok(code) => code,
            Err(e) => {
                process.kill();
                let _ = process.wait();
                let _ = reader.join();
                let _ = err_reader.join();
                return Err(e);
            }
        },
        None => process.wait()?,
    };
    Ok(Output {
        code,
        stdout: reader.join().unwrap_or_default(),
        stderr: err_reader.join().unwrap_or_default(),
    })
}
