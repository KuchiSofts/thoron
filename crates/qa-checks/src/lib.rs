// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's QA checks that stand on their own, one program each (ROADMAP R track): what the Python checks in
//! tools/qa did, with the same arguments, the same output byte for byte and the same exit status.
//!
//! - `thoron-updater-handoff-check`: the release's own updater applies the release (P4.6)
//! - `thoron-delta-apply-check`: a delta package applied by the updater, with real builds (P4.1)
//! - `thoron-perf-gate`: a release's benchmark against the baseline (Q.3)
//! - `thoron-cpu-trace`: processor use of a running browser, process by process (P5.3)
//! - `thoron-sandbox-sse4-sde-check`: the SSE4 build on an emulated processor without AVX (P2.7)
//! - `thoron-profile-check`: did a new version keep a profile 1:1 (Q.7)
//! - `thoron-adblock-update-check`: the ad blocker's list updates, end to end and offline (P5.15)
//! - `thoron-identity-check`: where a person can still read "Thorium" in a build (B.3)
//!
//! and [`xn_file`], X-notifier's file of accounts written and read for the mail checks (P5.80).
//!
//! The checks that start a browser, Windows Sandbox or a trace are run by a person; their parts that need none of
//! that are tested here.

pub mod adblock_update_check;
pub mod archive;
pub mod args;
pub mod cpu_trace;
pub mod delta_apply_check;
pub mod identity_check;
pub mod perf_gate;
pub mod process;
pub mod profile_check;
pub mod py;
pub mod pyjson;
pub mod sandbox_sse4_sde_check;
pub mod sqlite;
pub mod updater_handoff_check;
pub mod xn_file;

use std::io::Write;

/// Prints what argparse printed for help or a wrong command line; its exit status.
pub fn stop(exit: args::Exit, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let _ = out.write_all(exit.stdout.as_bytes());
    let _ = err.write_all(exit.stderr.as_bytes());
    exit.code
}

/// Prints the last line of what an uncaught Python exception printed; exit status 1.
pub fn crashed(crash: py::Crash, err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "{}", crash.0);
    1
}

/// Text written as Python's `print` writes it: on Windows every line ends in CRLF, also in a pipe or a file.
pub struct PythonLines<W: Write>(pub W);

impl<W: Write> Write for PythonLines<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if !cfg!(windows) {
            return self.0.write(buf);
        }
        let mut start = 0;
        for (i, byte) in buf.iter().enumerate() {
            if *byte == b'\n' {
                self.0.write_all(&buf[start..i])?;
                self.0.write_all(b"\r\n")?;
                start = i + 1;
            }
        }
        self.0.write_all(&buf[start..])?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

/// A program's `main`: its arguments to `cli`, its output to stdout and stderr.
pub fn main_with(cli: fn(&[String], &mut dyn Write, &mut dyn Write) -> u8) -> std::process::ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let mut stdout = PythonLines(std::io::stdout().lock());
    let mut stderr = PythonLines(std::io::stderr().lock());
    let code = cli(&argv, &mut stdout, &mut stderr);
    let _ = stdout.flush();
    std::process::ExitCode::from(code)
}

#[cfg(test)]
mod tests;
