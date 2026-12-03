// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_chrome_passwords/run.ps1, the `guide-logon` command of `thoron-qa-sandbox-inside`: what
//! Windows Sandbox runs at logon for `thoron-qa-sandbox sandbox-chrome-passwords-check` (the .wsb's
//! LogonCommand). It installs Thoron for this user and Chrome from Google's own address, gives the Sandbox's own
//! account the password made for the run, runs `guide-run` and shuts the PC down, so it stops at once anywhere but
//! in Windows Sandbox (whose account is WDAGUtilityAccount).
//!
//! Each step it reaches is a line of `out\reached.txt` ("HH:mm:ss text", UTF-8 with a BOM, CRLF line ends, as
//! PowerShell's Add-Content wrote it); `guide-run`'s errors go to `out\guide-err.txt`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::guide_run::{refusal, CHROME, IN, OUT};
use crate::shared::{Inside, INSIDE_PROGRAM};

/// What runs inside the Sandbox for the check.
pub const INSIDE: &[Inside] = &[("guide-logon", main)];

/// Chrome's installer, from Google's own address.
pub const CHROME_MSI: &str = "https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi";
/// The host whose name is waited for before the download (the Sandbox's network comes up after logon).
pub const HOST: &str = "dl.google.com";

/// A program the logon starts, as Start-Process (or PowerShell's own call of a program) was given it.
#[derive(Clone, Debug, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    /// The arguments as they go on its command line, each as it is (Start-Process joins them with spaces).
    pub args: Vec<String>,
    /// `| Out-Null`: what it writes is dropped.
    pub quiet: bool,
    /// `-RedirectStandardError`: the file its errors go to.
    pub errors: Option<PathBuf>,
    /// `WaitForExit`: how long it is waited for, in seconds; None: until it ends.
    pub wait: Option<f64>,
}

impl Launch {
    fn new(program: impl Into<PathBuf>, args: &[&str], wait: Option<f64>) -> Launch {
        Launch {
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            quiet: false,
            errors: None,
            wait,
        }
    }
}

/// What the logon does to the system; the tests give their own.
pub trait System {
    /// `Get-Date -Format HH:mm:ss`: the local time.
    fn clock(&self) -> String;
    /// The program started and waited for: its exit code, or None when it could not start or had not ended in
    /// time (PowerShell shows nothing for either).
    fn run(&self, launch: &Launch) -> Option<i64>;
    /// `[System.Net.Dns]::GetHostAddresses(host)` without an error.
    fn resolves(&self, host: &str) -> bool;
    /// `Invoke-WebRequest url -OutFile file`; the error's words when it fails.
    fn download(&self, url: &str, file: &Path) -> Result<(), String>;
    /// `Test-Path`.
    fn exists(&self, path: &Path) -> bool;
    /// `Start-Sleep`.
    fn sleep(&self, seconds: f64);
}

/// The places and the account the logon works with: the Sandbox's shared folders and its environment.
#[derive(Clone, Debug, PartialEq)]
pub struct Places {
    /// `$env:USERNAME`.
    pub user: String,
    /// The folder the check filled (read-only): `C:\ThoronTest\in`.
    pub input: PathBuf,
    /// The folder the check reads back: `C:\ThoronTest\out`.
    pub output: PathBuf,
    /// `$env:TEMP`.
    pub temp: PathBuf,
    /// `$env:LOCALAPPDATA`.
    pub local: PathBuf,
}

impl Places {
    /// The Sandbox's own.
    pub fn real() -> Places {
        let env = |name: &str| std::env::var_os(name).map(PathBuf::from).unwrap_or_default();
        Places {
            user: std::env::var("USERNAME").unwrap_or_default(),
            input: PathBuf::from(IN),
            output: PathBuf::from(OUT),
            temp: env("TEMP"),
            local: env("LOCALAPPDATA"),
        }
    }
}

/// `guide-logon`: the exit status.
pub fn main(_args: &[String]) -> u8 {
    let places = Places::real();
    #[cfg(windows)]
    let system = imp::Real::start();
    #[cfg(not(windows))]
    let system = imp::Real;
    logon(&system, &places, &mut std::io::stdout(), &mut std::io::stderr())
}

/// One line added to reached.txt as `Add-Content -Encoding utf8` adds it: a BOM first in a new (or empty) file,
/// the line with CRLF.
pub fn add_line(file: &Path, line: &str) -> std::io::Result<()> {
    let empty = fs::metadata(file).map(|m| m.len() == 0).unwrap_or(true);
    let mut bytes = Vec::new();
    if empty {
        bytes.extend_from_slice(b"\xef\xbb\xbf");
    }
    bytes.extend_from_slice(line.as_bytes());
    bytes.extend_from_slice(b"\r\n");
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)?
        .write_all(&bytes)
}

/// `Get-ChildItem <folder> -Filter '*.exe' | Select-Object -First 1`: the first program file of the folder.
fn first_program(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.ends_with(".exe") && entry.file_type()?.is_file() {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// An exit code as PowerShell puts it in a text: nothing when there is none.
fn code(found: Option<i64>) -> String {
    found.map(|c| c.to_string()).unwrap_or_default()
}

/// A .NET boolean in a text.
fn boolean(yes: bool) -> &'static str {
    if yes {
        "True"
    } else {
        "False"
    }
}

/// The program the logon starts the guide with: the program inside, from the tools the check copied in
/// (`in\tools`).
pub fn guide_program(places: &Places) -> PathBuf {
    places.input.join("tools").join(format!("{INSIDE_PROGRAM}.exe"))
}

/// The steps of run.ps1, one after the other; a step that fails is written to `err` and the next one still runs
/// (`$ErrorActionPreference = 'Continue'`). The exit status.
pub fn logon(system: &dyn System, places: &Places, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Some(why) = refusal(&places.user) {
        let _ = writeln!(out, "{why}");
        return 1;
    }
    let reached_file = places.output.join("reached.txt");
    let reached = |text: &str, err: &mut dyn Write| {
        if let Err(e) = add_line(&reached_file, &format!("{} {text}", system.clock())) {
            let _ = writeln!(err, "Add-Content: {e}");
        }
    };
    reached("start", err);
    // Thoron for this user, from the Sandbox's own disk (the installer stops with 109 from a read-only folder)
    let installer = first_program(&places.input.join("install")).unwrap_or_else(|e| {
        let _ = writeln!(err, "Get-ChildItem: {e}");
        None
    });
    let exit = match installer {
        Some(installer) => {
            let copy = places.temp.join(installer.file_name().unwrap_or_default());
            if let Err(e) = fs::copy(&installer, &copy) {
                let _ = writeln!(err, "Copy-Item: {e}");
            }
            system.run(&Launch::new(copy, &["--silent", "--do-not-launch-chrome"], Some(600.0)))
        }
        None => {
            let _ = writeln!(
                err,
                "Start-Process: no installer in {}",
                places.input.join("install").display()
            );
            None
        }
    };
    let thoron = places.local.join("Thoron").join("Application").join("thoron.exe");
    reached(
        &format!(
            "thoron install exit {}; thoron.exe: {}",
            code(exit),
            boolean(system.exists(&thoron))
        ),
        err,
    );
    // Chrome from Google's own address
    for _ in 0..150 {
        if system.resolves(HOST) {
            break;
        }
        system.sleep(2.0);
    }
    let msi = places.temp.join("chrome.msi");
    for attempt in 1..=3 {
        match system.download(CHROME_MSI, &msi) {
            Ok(()) => break,
            Err(why) => {
                reached(&format!("download try {attempt}: {why}"), err);
                system.sleep(10.0);
            }
        }
    }
    let quoted = format!("\"{}\"", msi.display());
    let exit = system.run(&Launch::new(
        "msiexec.exe",
        &["/i", &quoted, "/qn", "/norestart"],
        Some(900.0),
    ));
    reached(
        &format!(
            "chrome msiexec exit {}; chrome.exe: {}",
            code(exit),
            boolean(system.exists(Path::new(CHROME)))
        ),
        err,
    );
    // a known password for the Sandbox's own account, which Windows asks for before Chrome exports passwords
    let known = match fs::read_to_string(places.input.join("known.txt")) {
        Ok(text) => Some(text.trim().to_string()),
        Err(e) => {
            let _ = writeln!(err, "Get-Content: {e}");
            None
        }
    };
    let mut args = vec!["user", places.user.as_str()];
    args.extend(known.as_deref());
    let mut net = Launch::new("net", &args, None);
    net.quiet = true;
    let exit = system.run(&net);
    reached(&format!("account password set: {}", code(exit)), err);
    let mut guide = Launch::new(guide_program(places), &["guide-run"], Some(1200.0));
    guide.errors = Some(places.output.join("guide-err.txt"));
    system.run(&guide);
    reached("done", err);
    system.sleep(2.0);
    system.run(&Launch::new("shutdown.exe", &["/s", "/t", "0"], None));
    0
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::{Launch, System};

    /// Elsewhere than on Windows nothing is started (the account check has stopped the logon before).
    pub struct Real;

    impl System for Real {
        fn clock(&self) -> String {
            String::new()
        }

        fn run(&self, _launch: &Launch) -> Option<i64> {
            None
        }

        fn resolves(&self, _host: &str) -> bool {
            false
        }

        fn download(&self, _url: &str, _file: &Path) -> Result<(), String> {
            Err("Windows only".into())
        }

        fn exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn sleep(&self, _seconds: f64) {}
    }
}

#[cfg(windows)]
mod imp {
    use std::fs::File;
    use std::net::ToSocketAddrs;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    use thoron_qa::py;
    use windows::core::HSTRING;
    use windows::Win32::System::Com::Urlmon::URLDownloadToFileW;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
    use windows::Win32::System::SystemInformation::GetLocalTime;

    use super::{Launch, System};

    /// The Sandbox's own system.
    pub struct Real;

    impl Real {
        /// COM started for the download.
        pub fn start() -> Real {
            // SAFETY: COM started for this thread before the download's first COM call.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            Real
        }
    }

    impl System for Real {
        fn clock(&self) -> String {
            // SAFETY: a plain call that returns the local time.
            let now = unsafe { GetLocalTime() };
            format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
        }

        fn run(&self, launch: &Launch) -> Option<i64> {
            let mut command = Command::new(&launch.program);
            for arg in &launch.args {
                command.raw_arg(arg);
            }
            if launch.quiet {
                command.stdout(Stdio::null());
            }
            if let Some(file) = &launch.errors {
                match File::create(file) {
                    Ok(file) => {
                        command.stderr(file);
                    }
                    Err(e) => {
                        eprintln!("Start-Process: {e}");
                        return None;
                    }
                }
            }
            let mut child = match command.spawn() {
                Ok(child) => child,
                Err(e) => {
                    eprintln!("Start-Process: {}: {e}", launch.program.display());
                    return None;
                }
            };
            let end = launch.wait.map(|seconds| py::monotonic() + seconds);
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => return status.code().map(i64::from),
                    Ok(None) => {}
                    Err(e) => {
                        eprintln!("WaitForExit: {e}");
                        return None;
                    }
                }
                if end.is_some_and(|end| py::monotonic() >= end) {
                    // left running, as WaitForExit(timeout) leaves it
                    return None;
                }
                py::sleep(0.1);
            }
        }

        fn resolves(&self, host: &str) -> bool {
            (host, 443).to_socket_addrs().is_ok()
        }

        fn download(&self, url: &str, file: &Path) -> Result<(), String> {
            // SAFETY: two strings alive for the call; no caller object and no progress callback.
            unsafe { URLDownloadToFileW(None, &HSTRING::from(url), &HSTRING::from(file), 0, None) }
                .map_err(|e| e.to_string())
        }

        fn exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn sleep(&self, seconds: f64) {
            py::sleep(seconds);
        }
    }
}
