// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-import-profile: Thorium's whole profile copied into Thoron, every file checked, and a report.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Import a Thorium profile into Thoron by copying it. Every file is copied and checked by SHA-256, Thorium's folder
is only read, and a report of what came over is written beside the destination (counts only, never a value).
It refuses, and changes nothing, while either browser runs or when Thoron's folder already holds a profile.

Usage:
    thoron-import-profile --from <Thorium's User Data folder> --to <Thoron's User Data folder>

For an installed Thoron on Windows:
    thoron-import-profile --from \"%LOCALAPPDATA%\\Thorium\\User Data\" --to \"%LOCALAPPDATA%\\Thoron\\User Data\"
On Linux:
    thoron-import-profile --from ~/.config/thorium --to ~/.config/thoron";

#[cfg(windows)]
mod stop {
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        // Ctrl+C and Ctrl+Break: the import stops at the next file and the report's copies go
        if kind <= 1 {
            thoron_import_profile::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
            return 1;
        }
        0
    }

    pub fn catch() {
        // SAFETY: the handler only stores to an atomic, which is safe on the console's own thread.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
}

#[cfg(unix)]
mod stop {
    extern "C" {
        fn signal(signum: i32, handler: extern "C" fn(i32)) -> usize;
    }

    extern "C" fn handler(_: i32) {
        thoron_import_profile::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn catch() {
        const SIGINT: i32 = 2;
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe {
            signal(SIGINT, handler);
        }
    }
}

fn usage_error(text: &str) -> ExitCode {
    eprintln!("thoron-import-profile: {text}\n\n{USAGE}");
    ExitCode::from(2)
}

fn say(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn main() -> ExitCode {
    let (mut source, mut dest) = (None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        let (name, inline) = match text.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(value.to_string())),
            _ => (text.clone(), None),
        };
        let slot = match name.as_str() {
            "-h" | "--help" => {
                say(USAGE);
                return ExitCode::SUCCESS;
            }
            "--from" => &mut source,
            "--to" => &mut dest,
            _ => return usage_error(&format!("unknown argument {text}")),
        };
        let value = match inline {
            Some(value) => PathBuf::from(value),
            None => match args.next() {
                Some(value) => PathBuf::from(value),
                None => return usage_error(&format!("{name} needs a folder")),
            },
        };
        *slot = Some(value);
    }
    let (Some(source), Some(dest)) = (source, dest) else {
        return usage_error("both --from and --to are needed");
    };
    stop::catch();
    ExitCode::from(thoron_import_profile::run(&source, &dest, &mut |text| say(text)))
}
