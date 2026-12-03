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
use thoron_common::paths::path_str;
use thoron_common::pyargs::{Opt, Parser};

/// The help's description: the Python tool's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Guided import of Chrome's saved passwords into Thoron (ROADMAP P3.17).

Chrome locks its saved passwords to itself (app-bound encryption): another program cannot read them, and Thoron
does not try. Chrome itself can write them to a CSV file, and Thoron's password manager can read such a file. This
tool guides those two steps and makes sure the file, which holds every password in plain text, does not stay:

    1. it opens Chrome and names its password settings, where \"Export passwords\" writes the CSV (a browser opens
       no chrome:// page given on its command line, on Windows, Linux and macOS alike:
       chrome/browser/ui/startup/url_util.cc, so the person types the address);
    2. it checks the file: Chrome's columns, at least one entry, not in a folder that a cloud service copies
       (OneDrive, Google Drive, Dropbox, iCloud, Box, Proton Drive, Nextcloud), and private to this Windows
       user's own folders;
    3. it opens Thoron and names its password settings, where \"Import passwords\" reads it;
    4. when the person says the import is done (or gives up, or the guide stops on an error), it overwrites the
       file with random bytes, flushes it to the disk, and deletes it; it does the same with the other copies of
       Chrome's file beside it (\"passwords.csv\", \"passwords (1).csv\"). A file it cannot delete (one that is open
       in another program) is named, with the command that wipes it.

It reads the file's first line (the column names) and counts the lines; it never prints, logs or keeps a value.
Overwriting does not reach copies that a disk keeps by itself (flash wear levelling, a snapshot, a backup); the
guide says so, and that is why step 2 refuses a synced folder before anything is imported.

    thoron-chrome-passwords --chrome <chrome.exe> --thoron <thoron.exe>
    thoron-chrome-passwords --wipe <file.csv>       only step 4
";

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

/// The command line as the Python tool's argparse read it.
pub fn parser() -> Parser {
    Parser::new(
        "thoron-chrome-passwords",
        DESCRIPTION,
        vec![
            Opt::value("--chrome").help("Chrome's program, chrome.exe"),
            Opt::value("--thoron").help("Thoron's program, thoron.exe"),
            Opt::value("--wipe").help("only overwrite and delete this password file"),
        ],
    )
}

fn main() -> ExitCode {
    stop::catch();
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let p = parser();
    let a = match p.parse(&args) {
        Ok(a) => a,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    // `type=Path`: str(Path(text)), so an empty one is the current folder
    let path = |name: &str| a.get(name).map(|text| PathBuf::from(path_str(text)));
    let (chrome, thoron, wipe_file) = (path("--chrome"), path("--thoron"), path("--wipe"));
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
        // parser.error(...): the usage and the words on stderr, exit status 2
        eprint!("{}", p.error("--chrome and --thoron, or --wipe"));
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
