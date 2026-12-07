// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-adopt-portable: an upstream Thorium portable folder taken over into a Thoron portable copy, its key
//! protected at once and every saved password and cookie checked.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};

use thoron_common::paths::path_str;
use thoron_common::pyargs::{Opt, Parser};

/// The help's description: the Python tool's docstring, its command line and its second step as this program has
/// them.
pub const DESCRIPTION: &str = "\
Take over an upstream Thorium portable folder into a Thoron portable copy (ROADMAP P4.10, design 7.8). Windows.

Upstream Thorium's portable package starts its browser with `--disable-encryption`, which keeps the key of the
saved passwords and cookies in its `USER_DATA\\Local State` unprotected: anyone who holds the drive can read
them. Thoron never does that. This tool, with the original left exactly as it was:

    1. copies the folder into the Thoron copy's empty `User Data` (thoron-import-profile: every file checked by
       SHA-256, the source read only and found unchanged afterwards);
    2. writes the copy's `Local State` with the key already protected, the way an unlocked Thoron copy keeps it
       (Windows' DPAPI for the account running the tool), so the copy never holds it in the clear;
    3. checks that every saved password and cookie of every profile in the copy decrypts with the key the copy
       now holds;
    4. only then gives the folder its name, `User Data`.

The person then starts the Thoron copy and locks it with a passphrase on chrome://thoron-portable, which writes
the key file and opens it again before it counts (P4.9). The tool asks for no passphrase and writes no key file:
the passphrase is typed into Thoron only. The report holds counts only, never a value.

    thoron-adopt-portable --from <Thorium portable folder, or its USER_DATA> --into <ThoronPortable>
Exit status: 0 taken over, 1 refused or failed (nothing of the original was changed).
";

/// Set once the takeover has ended and its unfinished copy is gone.
static ENDED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod stop {
    use std::sync::atomic::Ordering;

    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        thoron_adopt_portable::STOPPED.store(true, Ordering::SeqCst);
        // Ctrl+C and Ctrl+Break: the takeover stops at its next step and its copy goes
        if kind <= 1 {
            return 1;
        }
        // the console closed, the person logged off or Windows shuts down: Windows ends the process once this
        // returns (or after 5 s), so the takeover is given that time to stop and remove its unfinished copy
        let start = std::time::Instant::now();
        while !super::ENDED.load(Ordering::SeqCst) && start.elapsed().as_millis() < 4500 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        1
    }

    pub fn catch() {
        // SAFETY: the handler stores to atomics and sleeps, which is safe on the thread Windows runs it on.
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
        // Ctrl+C, the terminal closed, and a request to end: the takeover stops at its next step and its copy goes
        const SIGHUP: i32 = 1;
        const SIGINT: i32 = 2;
        const SIGTERM: i32 = 15;
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe {
            for signum in [SIGHUP, SIGINT, SIGTERM] {
                signal(signum, handler);
            }
        }
    }
}

/// The command line as the Python tool's argparse read it.
pub fn parser() -> Parser {
    Parser::new(
        "thoron-adopt-portable",
        DESCRIPTION,
        vec![
            Opt::value("--from").dest("source").required(),
            Opt::value("--into").required(),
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
    let into = PathBuf::from(path_str(a.get("into").unwrap_or_default()));
    stop::catch();
    // a Local State nested as deep as Python reads it is written back recursively: room for that
    let worker = std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        let code = thoron_adopt_portable::run(&source, &into, &mut |text| say(text));
        ENDED.store(true, Ordering::SeqCst);
        code
    });
    let code = match worker.map(|worker| worker.join()) {
        Ok(Ok(code)) => code,
        _ => 1,
    };
    // a panic ended the worker: its unfinished copy went as it unwound
    ENDED.store(true, Ordering::SeqCst);
    ExitCode::from(code)
}
