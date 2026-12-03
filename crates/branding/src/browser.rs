// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The headless browser that rasterises the drawings: Edge on Windows 11, or Chromium or Thoron on Linux, with a
//! throwaway profile, so no real browser profile is touched. Every error is the last line of the traceback the
//! Python tools ended with (`FileNotFoundError: ...`, `subprocess.CalledProcessError: ...`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use thoron_common::paths::resolve;
use thoron_common::paths::{as_uri, display};
use thoron_common::python::{list, open_error, os_error, spawn_error, write_text};
use thoron_common::python::{OsError, TempDir};

use crate::ico::png_size;

pub const BROWSER_CANDIDATES: [&str; 6] = [
    r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
    "/usr/bin/google-chrome",
    "/usr/bin/thoron",
];
/// How long one screenshot may take.
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// The first browser of BROWSER_CANDIDATES this PC has.
pub fn find_browser() -> Result<PathBuf, String> {
    BROWSER_CANDIDATES
        .iter()
        .map(PathBuf::from)
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            "FileNotFoundError: no headless-capable Chromium-family browser found; pass --browser".to_string()
        })
}

/// `str(exc)` of the CalledProcessError of `cmd` that ended with `returncode` (on Linux a signal is negative).
pub fn called_process_error(cmd: &[String], returncode: i64) -> String {
    let cmd = list(cmd);
    if returncode < 0 {
        return match signal_name(-returncode) {
            Some(name) => format!("Command '{cmd}' died with <Signals.{name}: {}>.", -returncode),
            None => format!("Command '{cmd}' died with unknown signal {}.", -returncode),
        };
    }
    format!("Command '{cmd}' returned non-zero exit status {returncode}.")
}

/// The name Python's `signal.Signals` gives a signal number of Linux.
fn signal_name(number: i64) -> Option<&'static str> {
    const NAMES: [&str; 31] = [
        "SIGHUP",
        "SIGINT",
        "SIGQUIT",
        "SIGILL",
        "SIGTRAP",
        "SIGABRT",
        "SIGBUS",
        "SIGFPE",
        "SIGKILL",
        "SIGUSR1",
        "SIGSEGV",
        "SIGUSR2",
        "SIGPIPE",
        "SIGALRM",
        "SIGTERM",
        "SIGSTKFLT",
        "SIGCHLD",
        "SIGCONT",
        "SIGSTOP",
        "SIGTSTP",
        "SIGTTIN",
        "SIGTTOU",
        "SIGURG",
        "SIGXCPU",
        "SIGXFSZ",
        "SIGVTALRM",
        "SIGPROF",
        "SIGWINCH",
        "SIGIO",
        "SIGPWR",
        "SIGSYS",
    ];
    match number {
        1..=31 => Some(NAMES[(number - 1) as usize]),
        34 => Some("SIGRTMIN"),
        64 => Some("SIGRTMAX"),
        _ => None,
    }
}

/// A process's exit status as Python's returncode: Windows' unsigned code, minus the signal elsewhere.
fn returncode(status: std::process::ExitStatus) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -i64::from(signal);
        }
    }
    status.code().map_or(-1, |code| {
        if cfg!(windows) {
            i64::from(code as u32)
        } else {
            i64::from(code)
        }
    })
}

/// `subprocess.run([browser, *args], check=True, capture_output=True, timeout=120)`: an error when it cannot
/// start, fails or takes longer than TIMEOUT (it is stopped then).
pub fn run(browser: &Path, args: &[String]) -> Result<(), String> {
    let program = display(browser);
    let cmd: Vec<String> = std::iter::once(program.clone()).chain(args.iter().cloned()).collect();
    let mut child = Command::new(browser)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| {
            // a folder such as "." or "C:\": CreateProcess refuses it as Python found (Rust refuses it itself)
            if cfg!(windows) && browser.file_name().is_none() && e.raw_os_error().is_none() {
                return "PermissionError: [WinError 5] Access is denied".to_string();
            }
            spawn_error(&e, &program).to_string()
        })?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("OSError: {e}"))? {
            let code = returncode(status);
            if code == 0 {
                return Ok(());
            }
            return Err(format!(
                "subprocess.CalledProcessError: {}",
                called_process_error(&cmd, code)
            ));
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!(
                "subprocess.TimeoutExpired: Command '{}' timed out after {} seconds",
                list(&cmd),
                TIMEOUT.as_secs()
            ));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A temporary folder for one screenshot: its page and the browser's throwaway profile.
pub fn scratch(prefix: &str) -> Result<TempDir, String> {
    TempDir::new(prefix).map_err(|e| format!("OSError: {e}"))
}

/// `Path(path).mkdir(parents=True, exist_ok=True)` with its errors: a folder that is missing is made after its
/// parent, and one that is there already (as a folder) is fine.
pub fn mkdir_parents(path: &Path) -> Result<(), String> {
    /// One `os.mkdir`; an error only when the folder is not there afterwards (exist_ok).
    fn make_one(path: &Path) -> Result<(), std::io::Error> {
        match fs::create_dir(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && path.is_dir() => Ok(()),
            done => done,
        }
    }
    fn mkdir(path: &Path) -> Result<(), OsError> {
        match make_one(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let parent = python_parent(path);
                if parent == path {
                    return Err(os_error(&e, &display(path)));
                }
                mkdir(&parent)?;
                make_one(path).map_err(|e| os_error(&e, &display(path)))
            }
            done => done.map_err(|e| os_error(&e, &display(path))),
        }
    }
    mkdir(path).map_err(|e| e.to_string())
}

/// `Path.parent` as Python gives it: `.` for a single relative name, the path itself at a root.
fn python_parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if parent.as_os_str().is_empty() => PathBuf::from("."),
        Some(parent) => parent.to_path_buf(),
        None => path.to_path_buf(),
    }
}

/// `image` (a file) shown at `width` x `height` on an otherwise empty, transparent page `page_name` in `tmp`, saved
/// as `out_png`; the browser's profile is `tmp`'s too.
pub fn screenshot(
    tmp: &TempDir,
    image: &Path,
    (width, height): (i64, i64),
    out_png: &Path,
    browser: &Path,
    page_name: &str,
) -> Result<(), String> {
    let page = tmp.path().join(page_name);
    let html = format!(
        "<!doctype html><html><body style='margin:0;background:transparent;overflow:hidden'><img src='{}' \
         width='{width}' height='{height}' style='display:block'></body></html>",
        as_uri(image)
    );
    write_text(&page, &html).map_err(|e| open_error(&e, &display(&page)).to_string())?;
    let args = vec![
        "--headless".to_string(),
        "--disable-gpu".to_string(),
        "--hide-scrollbars".to_string(),
        "--no-first-run".to_string(),
        "--force-device-scale-factor=1".to_string(),
        "--default-background-color=00000000".to_string(),
        format!("--user-data-dir={}", display(&tmp.path().join("profile"))),
        format!("--window-size={width},{height}"),
        format!("--screenshot={}", display(&resolve(out_png))),
        as_uri(&page),
    ];
    run(browser, &args)
}

/// The size of the PNG at `path` (`png_size(path.read_bytes())`).
pub fn png_file_size(path: &Path) -> Result<(u32, u32), String> {
    png_size(&fs::read(path).map_err(|e| open_error(&e, &display(path)).to_string())?)
}
