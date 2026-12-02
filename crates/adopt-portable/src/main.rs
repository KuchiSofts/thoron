// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-adopt-portable: an upstream Thorium portable folder taken over into a Thoron portable copy, its key
//! protected at once and every saved password and cookie checked.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "\
Take over an upstream Thorium portable folder into a Thoron portable copy (ROADMAP P4.10, design 7.8). Windows.

Upstream Thorium's portable package starts its browser with `--disable-encryption`, which keeps the key of the
saved passwords and cookies in its `USER_DATA\\Local State` unprotected: anyone who holds the drive can read
them. Thoron never does that. This program, with the original left exactly as it was:

    1. copies the folder into the Thoron copy's empty `User Data` (the copy of thoron-import-profile: every file
       checked by SHA-256, the source read only and found unchanged afterwards);
    2. protects the copy's key at once, the way an unlocked Thoron copy keeps it (Windows' DPAPI for the account
       running the program), so the copy never holds it in the clear;
    3. checks that every saved password and cookie of every profile in the copy decrypts with the key the copy
       now holds;
    4. only then gives the folder its name, `User Data`.

The person then starts the Thoron copy and locks it with a passphrase on chrome://thoron-portable, which writes
the key file and opens it again before it counts (P4.9). The program asks for no passphrase and writes no key
file: the passphrase is typed into Thoron only. The report holds counts only, never a value.

    thoron-adopt-portable --from <Thorium portable folder, or its USER_DATA> --into <ThoronPortable>
Exit status: 0 taken over, 1 refused or failed (nothing of the original was changed).";

#[cfg(windows)]
mod stop {
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        // Ctrl+C and Ctrl+Break: the takeover stops at its next step and its copy goes
        if kind <= 1 {
            thoron_adopt_portable::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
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
        thoron_adopt_portable::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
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
    eprintln!("thoron-adopt-portable: {text}\n\n{USAGE}");
    ExitCode::from(2)
}

fn say(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn main() -> ExitCode {
    let (mut source, mut into) = (None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        let (name, inline) = match text.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name.to_string(), Some(PathBuf::from(value))),
            _ => (text.clone(), None),
        };
        let slot = match name.as_str() {
            "-h" | "--help" => {
                say(USAGE);
                return ExitCode::SUCCESS;
            }
            "--from" => &mut source,
            "--into" => &mut into,
            _ => return usage_error(&format!("unknown argument {text}")),
        };
        let value = match inline {
            Some(value) => value,
            None => match args.next() {
                Some(value) => PathBuf::from(value),
                None => return usage_error(&format!("{name} needs a folder")),
            },
        };
        *slot = Some(value);
    }
    let (Some(source), Some(into)) = (source, into) else {
        return usage_error("both --from and --into are needed");
    };
    stop::catch();
    // a Local State nested as deep as Python reads it is written back recursively: room for that
    let worker = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || thoron_adopt_portable::run(&source, &into, &mut |text| say(text)));
    match worker.map(|worker| worker.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        _ => ExitCode::from(1),
    }
}
