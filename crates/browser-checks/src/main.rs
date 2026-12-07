// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-browser-checks: checks of a built browser. `smoke` smoke-tests it (fresh profile, sandbox on, local page
//! only); `mv2-check` checks Manifest V2 ad blocking against a local page. `<command> --help` shows each one.

use std::ffi::OsString;
use std::io::{self, Write};
use std::process::ExitCode;
use std::thread;
use thoron_browser_checks::{execute, parse, system, Exit, Parse};

fn main() -> ExitCode {
    system::catch_interrupt();
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    // JSON nested thousands deep is read, printed and dropped by recursion: a thread with a large stack
    let worker = thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let mut out = |text: &str| {
            let mut stdout = io::stdout().lock();
            let _ = stdout.write_all(text.as_bytes());
            let _ = stdout.flush();
        };
        let mut err = |text: &str| {
            let _ = io::stderr().lock().write_all(text.as_bytes());
        };
        match parse(&args, system::terminal_columns()) {
            Parse::Done { code, stdout, stderr } => {
                out(&stdout);
                err(&stderr);
                Exit::Code(code)
            }
            Parse::Run(command) => execute(&command, &mut out, &mut err),
        }
    });
    match worker.map(|worker| worker.join()) {
        Ok(Ok(Exit::Code(code))) => ExitCode::from(code),
        Ok(Ok(Exit::Interrupted)) => system::exit_interrupted(),
        _ => ExitCode::from(1),
    }
}
