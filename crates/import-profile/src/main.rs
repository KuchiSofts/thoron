// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-import-profile: Thorium's whole profile copied into Thoron, every file checked, and a report.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_common::paths::path_str;
use thoron_common::pyargs::{Opt, Parser};

/// The help's description: the Python tool's docstring, its command line as this program has it.
pub const DESCRIPTION: &str = "\
Import a Thorium profile into Thoron by copying it (design \u{a7}7.7, ROADMAP P3 import, P3.16; Windows and Linux).

The whole `User Data` folder is copied, never moved, and every file is verified by SHA-256. The
source is only read: Thorium keeps working exactly as before and stays a natural backup. Saved
passwords and cookies keep working: on Windows the DPAPI-wrapped key travels inside the copied
`Local State` (same Windows user); on Linux both browsers keep it in the desktop's keyring under the
same name, `Chromium Safe Storage` (same Linux user). On Linux the browser's own process-singleton
links at the top of the folder (`SingletonLock`, `SingletonCookie`, `SingletonSocket`) are left out.

Refused, with nothing changed, when: the source is not a `User Data` folder; either browser is
running (`lockfile` on Windows, `SingletonLock` on Linux); the folders overlap; or the destination
already holds a profile (a fresh install's empty `Crashpad` folder is fine).

After the copy it writes a report (ROADMAP P3.18) beside the destination, `Thoron import report.json`, and prints
it: for every profile how many bookmarks, history entries, saved passwords, cookies, autofill entries and
extensions came over, counted in the copy, and what was not brought over and why. It holds counts and names of
profiles and files only: never a password, a user name, an address, a cookie or any other value.
    thoron-import-profile --from \"%LOCALAPPDATA%\\Thorium\\User Data\" --to \"%LOCALAPPDATA%\\Thoron\\User Data\"
";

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

/// The command line as the Python tool's argparse read it.
pub fn parser() -> Parser {
    Parser::new(
        "thoron-import-profile",
        DESCRIPTION,
        vec![
            Opt::value("--from")
                .dest("source")
                .required()
                .help("Thorium 'User Data' folder"),
            Opt::value("--to")
                .dest("dest")
                .required()
                .help("Thoron 'User Data' folder"),
        ],
    )
}

fn say(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let a = match parser().parse(&args) {
        Ok(a) => a,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    // `type=Path`: str(Path(text)), so an empty one is the current folder
    let source = PathBuf::from(path_str(a.get("source").unwrap_or_default()));
    let dest = PathBuf::from(path_str(a.get("dest").unwrap_or_default()));
    stop::catch();
    ExitCode::from(thoron_import_profile::run(&source, &dest, &mut |text| say(text)))
}
