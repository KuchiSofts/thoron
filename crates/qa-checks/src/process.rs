// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Programs run as the Python checks ran them with `subprocess`: their output captured as text, a time limit,
//! their exit status as Python gives it (an unsigned number on Windows, minus the signal on Linux).

use crate::py::Crash;
use std::ffi::OsStr;
use std::io::Read;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// `Popen.returncode`.
pub fn returncode(status: ExitStatus) -> i64 {
    #[cfg(windows)]
    {
        status.code().map(|code| i64::from(code as u32)).unwrap_or(-1)
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        match status.code() {
            Some(code) => i64::from(code),
            None => -i64::from(status.signal().unwrap_or(0)),
        }
    }
}

/// The exception Python raises when a program cannot be started.
pub fn not_started(program: &OsStr, err: &std::io::Error) -> Crash {
    if cfg!(windows) {
        let code = err.raw_os_error().unwrap_or(2);
        let name = if code == 2 || code == 3 {
            "FileNotFoundError"
        } else {
            "OSError"
        };
        let text = err.to_string();
        let text = text.split(" (os error").next().unwrap_or(&text).to_string();
        Crash(format!("{name}: [WinError {code}] {text}"))
    } else {
        Crash(
            crate::py::ReadError::Os(crate::py::os_error(err, Path::new(program)))
                .crash()
                .0,
        )
    }
}

/// What a program printed, as `subprocess.run(..., capture_output=True, text=True)` gives it: line ends read as "\n".
pub fn text(bytes: &[u8]) -> String {
    crate::py::universal_newlines(&String::from_utf8_lossy(bytes))
}

/// Runs `program` with `args`, its output captured; past `timeout` it is killed and the check ends as
/// `subprocess.TimeoutExpired` ended it. The exit status and the text it printed to stdout.
pub fn run(program: &Path, args: &[String], timeout: Duration) -> Result<(i64, String), Crash> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| not_started(program.as_os_str(), &err))?;
    let out = reader(&mut child, true);
    let err = reader(&mut child, false);
    let end = Instant::now() + timeout;
    let status = loop {
        if let Ok(Some(status)) = child.try_wait() {
            break status;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            let mut command = vec![program.to_string_lossy().into_owned()];
            command.extend(args.iter().cloned());
            return Err(Crash(format!(
                "subprocess.TimeoutExpired: Command '{}' timed out after {} seconds",
                thoron_common::python::list(&command),
                timeout.as_secs()
            )));
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let stdout = out.join().unwrap_or_default();
    let _ = err.join();
    Ok((returncode(status), text(&stdout)))
}

/// A thread that reads all of the child's stdout (or stderr), so that a full pipe never stops it.
fn reader(child: &mut Child, stdout: bool) -> std::thread::JoinHandle<Vec<u8>> {
    let mut pipe: Option<Box<dyn Read + Send>> = if stdout {
        child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)
    } else {
        child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)
    };
    std::thread::spawn(move || {
        let mut data = Vec::new();
        if let Some(pipe) = pipe.as_mut() {
            let _ = pipe.read_to_end(&mut data);
        }
        data
    })
}

/// `subprocess.run(args, capture_output=True)` whose result is not looked at: started, waited for.
pub fn run_quiet(program: &OsStr, args: &[&OsStr]) -> Result<(), Crash> {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|_| ())
        .map_err(|err| not_started(program, &err))
}

/// The text a program printed to stdout (`subprocess.run(args, capture_output=True, text=True).stdout`).
pub fn output(program: &OsStr, args: &[&OsStr]) -> Result<String, Crash> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|err| not_started(program, &err))?;
    Ok(text(&out.stdout))
}
