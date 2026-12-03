// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Other programs run as Python's `subprocess.run` ran them for the tools these programs replace, with its words
//! for a program that is not there or that failed.

use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

/// What a program did: its exit status (on Unix minus the signal that ended it, see `status_code`) and what it
/// wrote.
pub struct Done {
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl Done {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// Python's `returncode`: the exit status (on Windows the unsigned 32-bit number, 3221225477 for a crash),
    /// or minus the signal that ended the program.
    pub fn returncode(&self) -> i64 {
        match self.code {
            Some(code) if cfg!(windows) => i64::from(code as u32),
            Some(code) => i64::from(code),
            None => -1,
        }
    }
}

/// The status a program ended with, as `Done` keeps it: its exit status, or on Unix minus the signal that ended it
/// (an exit status there is 0 to 255, so a negative number is a signal).
pub fn status_code(status: std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.code().or_else(|| status.signal().map(|signal| -signal))
    }
    #[cfg(not(unix))]
    {
        status.code()
    }
}

/// Python's words for a program that could not be started.
pub fn spawn_error(error: &io::Error, program: &str) -> String {
    #[cfg(windows)]
    {
        let _ = program;
        if let Some(code) = error.raw_os_error() {
            let text = error.to_string();
            let text = text
                .rsplit_once(" (os error ")
                .map(|(t, _)| t.to_string())
                .unwrap_or(text);
            // Python leaves out the system message's trailing white space and dots
            let text = text.trim_end_matches(|c: char| c <= ' ' || c == '.');
            return format!("[WinError {code}] {text}");
        }
        // a program named without a folder and found on no folder of PATH: Rust's own search says "program not
        // found", Windows' CreateProcess said this to Python
        if error.kind() == io::ErrorKind::NotFound {
            return "[WinError 2] The system cannot find the file specified".to_string();
        }
        error.to_string()
    }
    #[cfg(not(windows))]
    {
        if let Some(code) = error.raw_os_error() {
            let text = error.to_string();
            let text = text
                .rsplit_once(" (os error ")
                .map(|(t, _)| t.to_string())
                .unwrap_or(text);
            return format!("[Errno {code}] {text}: {}", crate::py::repr(program));
        }
        if error.kind() == io::ErrorKind::NotFound {
            return format!("[Errno 2] No such file or directory: {}", crate::py::repr(program));
        }
        error.to_string()
    }
}

/// `command` run with `input` on its standard input (without it, the program's standard input is this one's, as
/// Python's `subprocess.run` left it: a signing command may ask for its passphrase there), both outputs kept.
pub fn output(command: &[String], input: Option<&[u8]>) -> Result<Done, String> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        // without `input`, standard input is this program's own, as subprocess.run left it
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::inherit()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(&e, &command[0]))?;
    let feeder = match (input, child.stdin.take()) {
        (Some(data), Some(mut stdin)) => {
            let data = data.to_vec();
            Some(std::thread::spawn(move || {
                let _ = stdin.write_all(&data);
            }))
        }
        _ => None,
    };
    let mut stderr = child.stderr.take();
    let errors = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(stderr) = stderr.as_mut() {
            let _ = stderr.read_to_end(&mut buffer);
        }
        buffer
    });
    let mut stdout = Vec::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_end(&mut stdout);
    }
    let status = child.wait().map_err(|e| spawn_error(&e, &command[0]))?;
    if let Some(feeder) = feeder {
        let _ = feeder.join();
    }
    let stderr = errors.join().unwrap_or_default();
    Ok(Done {
        code: status_code(status),
        stdout,
        stderr,
    })
}

/// The last line of Python's traceback for an error of running a program that a tool did not catch: the
/// exception's class before its text (`FileNotFoundError: [WinError 2] ...`, `subprocess.TimeoutExpired: ...`).
/// A text that names its class already (`KeyError: 'path'`) is that line as it is.
pub fn exception_line(text: &str) -> String {
    let number = |prefix: &str| -> Option<i32> {
        let rest = text.strip_prefix(prefix)?;
        rest[..rest.find(']')?].parse().ok()
    };
    let class = if let Some(code) = number("[WinError ") {
        match code {
            2 | 3 => "FileNotFoundError",
            5 => "PermissionError",
            _ => "OSError",
        }
    } else if let Some(errno) = number("[Errno ") {
        thoron_common::python::os_error_class(errno)
    } else if text.starts_with("Command '") && text.contains("' timed out after ") {
        "subprocess.TimeoutExpired"
    } else if text.starts_with("Command '") && text.contains("' returned non-zero exit status ") {
        "subprocess.CalledProcessError"
    } else {
        return text.to_string();
    };
    format!("{class}: {text}")
}

/// Python's `CalledProcessError` text.
pub fn called_process_error(command: &[String], code: i64) -> String {
    format!(
        "Command '{}' returned non-zero exit status {code}.",
        crate::py::list(command)
    )
}

/// `subprocess.run(command, check=True, capture_output=True, text=True).stdout`: what the program wrote, or the
/// error Python would raise when it cannot start or ends with another status than 0.
pub fn checked(command: &[String]) -> Result<String, String> {
    let done = output(command, None)?;
    if !done.ok() {
        return Err(called_process_error(command, done.returncode()));
    }
    Ok(crate::py::universal_newlines(&String::from_utf8_lossy(&done.stdout)))
}

/// Python's `str.strip()` of a program's output as text (errors replaced).
pub fn text(data: &[u8]) -> String {
    String::from_utf8_lossy(data).into_owned()
}

/// `output`, but the program is stopped after `timeout`, and Python's TimeoutExpired text is the error.
pub fn output_timeout(command: &[String], timeout: std::time::Duration) -> Result<Done, String> {
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| spawn_error(&e, &command[0]))?;
    let mut out = child.stdout.take();
    let mut errs = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(out) = out.as_mut() {
            let _ = out.read_to_end(&mut buffer);
        }
        buffer
    });
    let error_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        if let Some(errs) = errs.as_mut() {
            let _ = errs.read_to_end(&mut buffer);
        }
        buffer
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if start.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "Command '{}' timed out after {} seconds",
                    crate::py::list(command),
                    timeout.as_secs()
                ));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(spawn_error(&e, &command[0])),
        }
    };
    let stdout = reader.join().unwrap_or_default();
    let stderr = error_reader.join().unwrap_or_default();
    Ok(Done {
        code: status_code(status),
        stdout,
        stderr,
    })
}

/// A program on the search path (Python's `shutil.which`), with `.exe` on Windows.
pub fn which(name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    for folder in std::env::split_paths(&path) {
        let mut candidates = vec![folder.join(name)];
        if cfg!(windows) {
            candidates.insert(0, folder.join(format!("{name}.exe")));
        }
        for candidate in candidates {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
