// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-chrome-passwords: Chrome's saved passwords into Thoron, and the exported file wiped afterwards.

use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use thoron_chrome_passwords::{browser_command, own_folders, wipe, Answer, Ended, Guide};

const USAGE: &str = "\
Guided import of Chrome's saved passwords into Thoron.

Chrome writes its saved passwords to a CSV file, Thoron reads that file, and this guide then overwrites the file
with random bytes and deletes it, with any copy of it beside it. It never prints, logs or keeps a password.

Usage:
    thoron-chrome-passwords --chrome <chrome.exe> --thoron <thoron.exe>
    thoron-chrome-passwords --wipe <file.csv>        only overwrite and delete this password file

Exit status: 0 when the passwords were handed over and the file is gone (or, with --wipe, when it is gone).";

static STOPPED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod stop {
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        use std::sync::atomic::Ordering;
        super::STOPPED.store(true, Ordering::SeqCst);
        // Ctrl+C and Ctrl+Break: noted, and the process goes on to wipe the file
        if kind <= 1 {
            return 1;
        }
        // the console closed, the person logged off or Windows shuts down: Windows ends the process once this
        // returns (or after 5 s), so an accepted file is wiped first, while this waits
        if thoron_chrome_passwords::ARMED.load(Ordering::SeqCst) {
            let start = std::time::Instant::now();
            while !thoron_chrome_passwords::WIPED.load(Ordering::SeqCst) && start.elapsed().as_millis() < 4500 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        1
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
        super::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn catch() {
        // Ctrl+C, the terminal closed, and a request to end: all end the guide the same way, wiping the file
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

/// A prompt answered on another thread, so that Ctrl+C is seen while the person has not answered yet.
fn ask(prompt: &str) -> Answer {
    let mut out = io::stdout();
    let _ = write!(out, "{prompt}");
    let _ = out.flush();
    let (send, receive) = mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = io::stdin().lock().read_line(&mut line);
        let _ = send.send(match read {
            Ok(0) | Err(_) => Answer::Stop,
            Ok(_) => Answer::Line(line),
        });
    });
    loop {
        if STOPPED.load(Ordering::SeqCst) {
            return Answer::Stop;
        }
        match receive.recv_timeout(Duration::from_millis(100)) {
            Ok(answer) => {
                return if STOPPED.load(Ordering::SeqCst) {
                    Answer::Stop
                } else {
                    answer
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => return Answer::Stop,
        }
    }
}

fn main() -> ExitCode {
    stop::catch();
    let mut args = std::env::args_os().skip(1);
    let (mut chrome, mut thoron, mut wipe_file): (Option<PathBuf>, Option<PathBuf>, Option<PathBuf>) =
        (None, None, None);
    while let Some(arg) = args.next() {
        let slot = match arg.to_str() {
            Some("--chrome") => &mut chrome,
            Some("--thoron") => &mut thoron,
            Some("--wipe") => &mut wipe_file,
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprintln!(
                    "thoron-chrome-passwords: unknown argument {}\n\n{USAGE}",
                    arg.to_string_lossy()
                );
                return ExitCode::from(2);
            }
        };
        match args.next() {
            Some(value) => *slot = Some(PathBuf::from(value)),
            None => {
                eprintln!("thoron-chrome-passwords: {} needs a path", arg.to_string_lossy());
                return ExitCode::from(2);
            }
        }
    }
    if let Some(file) = wipe_file {
        if std::fs::symlink_metadata(&file).is_err() {
            println!("there is no such file: {}", file.display());
            return ExitCode::FAILURE;
        }
        let gone = wipe(&file).unwrap_or(false);
        println!(
            "{}",
            if gone {
                "the file was overwritten and deleted"
            } else {
                "the file could not be deleted: close the program that has it open (such as Excel) and try again"
            }
        );
        return if gone { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let (Some(chrome), Some(thoron)) = (chrome, thoron) else {
        eprintln!("thoron-chrome-passwords: give --chrome and --thoron, or --wipe\n\n{USAGE}");
        return ExitCode::from(2);
    };
    let mut ask = ask;
    let mut say = |text: &str| {
        let _ = writeln!(io::stdout(), "{text}");
    };
    let mut open = |program: &std::path::Path| browser_command(program).spawn().map(|_| ());
    let mut wipe_one = |file: &std::path::Path| wipe(file);
    let mut guide = Guide {
        home: own_folders(),
        ask: &mut ask,
        say: &mut say,
        open: &mut open,
        wipe_one: &mut wipe_one,
    };
    match guide.run(&chrome, &thoron) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(Ended::Stopped) => {
            println!("\nStopped.");
            ExitCode::FAILURE
        }
        Err(Ended::Failed(error)) => {
            println!("A browser could not be started: {error}");
            ExitCode::FAILURE
        }
    }
}
