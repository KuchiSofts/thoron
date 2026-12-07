// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/profile_rehearsal.txt")]

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_common::pyjson::{self, Style, Value};
use thoron_common::pyjson::{json, Value as Json};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, http, py};
use thoron_qa_checks::profile_check::{self, Failure};

use crate::util;

/// docs/build/WINDOWS.md, "Upgrading": nothing leaves the machine, nothing but 127.0.0.1 resolves.
pub const OFFLINE: [&str; 9] = [
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-sync",
    "--disable-background-networking",
    "--disable-component-update",
    "--proxy-server=http://127.0.0.1:9",
    "--proxy-bypass-list=<-loopback>",
    "--host-resolver-rules=MAP * ~NOTFOUND",
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
];
/// Seconds until the build must answer on its DevTools port.
pub const START_TIMEOUT: f64 = 120.0;
/// Seconds a build with a large profile may take to close.
pub const CLOSE_TIMEOUT: i64 = 180;
/// A profile written less than this ago may belong to a browser that is still closing.
pub const QUIET_SECONDS: f64 = 15.0;
/// A file system's clock may run a little ahead of this one: not yet "in the future".
pub const CLOCK_SLACK: f64 = 5.0;
pub const CLOUD_NAMES: [&str; 6] = [
    "google drive",
    "googledrive",
    "my drive",
    "onedrive",
    "dropbox",
    "icloud",
];
pub const TABS_NOT_CHECKED: &str =
    "tabs and tab groups were not checked: a browser without a window does not restore them";

/// What a rehearsal found.
#[derive(Clone, Debug)]
pub struct Rehearsal {
    pub problems: Vec<String>,
    pub notes: Vec<String>,
    /// The snapshot from before (an empty dict when there is none).
    pub before: Value,
    pub after: Option<Value>,
}

impl Default for Rehearsal {
    fn default() -> Rehearsal {
        Rehearsal {
            problems: Vec::new(),
            notes: Vec::new(),
            before: Value::Map(Default::default()),
            after: None,
        }
    }
}

/// Why `rehearse` ended without a rehearsal.
#[derive(Debug)]
pub enum Stop {
    /// Nothing was copied and nothing was started (the Python tool's Refused).
    Refused(String),
    /// An error nothing caught, with its last traceback line.
    Crash(String),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Crash(format!("{}: {e}", e.kind()))
    }
}

pub fn launch_arguments(browser: &Path, copy: &Path, headless: bool, log: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", copy.display()),
    ];
    args.extend(OFFLINE.iter().map(|s| s.to_string()));
    args.push("--remote-debugging-address=127.0.0.1".into());
    args.push("--remote-debugging-port=0".into());
    if let Some(log) = log {
        args.extend([
            "--enable-logging".to_string(),
            "--v=0".into(),
            format!("--log-file={}", log.display()),
        ]);
    }
    if headless {
        args.push("--headless=new".into());
    }
    args
}

/// The bytes in a folder, and when and in which file it was last written (dates in the future aside).
pub fn measure(folder: &Path) -> (u64, f64, String) {
    let now = util::now();
    let mut total = 0u64;
    let mut newest = 0.0f64;
    let mut where_ = String::new();
    walk(folder, &mut |name, meta| {
        total += meta.len();
        let written = util::mtime(meta);
        if newest < written && written <= now + CLOCK_SLACK {
            newest = written.min(now);
            where_ = name.to_string();
        }
    });
    (total, newest, where_)
}

/// `os.walk`: each folder's files first, then its folders, links to folders not followed.
fn walk(folder: &Path, each: &mut dyn FnMut(&str, &fs::Metadata)) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue; // the copy will say which file cannot be read
        };
        let is_dir = if meta.file_type().is_symlink() {
            path.is_dir()
        } else {
            meta.is_dir()
        };
        if is_dir {
            if !meta.file_type().is_symlink() {
                dirs.push(path);
            }
        } else {
            each(&entry.file_name().to_string_lossy(), &meta);
        }
    }
    for dir in dirs {
        walk(&dir, each);
    }
}

pub fn size(folder: &Path) -> u64 {
    measure(folder).0
}

fn same_path(a: &Path, b: &Path) -> bool {
    util::normcase(&a.to_string_lossy()) == util::normcase(&b.to_string_lossy())
}

/// What `refusal` asks of the machine; tests stand in for the free room.
pub struct Machine<'a> {
    /// `shutil.disk_usage(path).free`.
    pub disk_free: &'a dyn Fn(&Path) -> Result<u64>,
}

impl Default for Machine<'_> {
    fn default() -> Self {
        Machine {
            disk_free: &crate::winsys::disk_free,
        }
    }
}

/// Why the rehearsal must not start, or None.
pub fn refusal(m: &Machine, browser: &Path, user_data: &Path, work: &Path) -> Result<Option<String>> {
    let user_data = thoron_common::paths::resolve(user_data);
    let work = thoron_common::paths::resolve(work);
    if !browser.is_file() {
        return Ok(Some(format!("no browser at {}", browser.display())));
    }
    if !user_data.join("Local State").is_file() {
        return Ok(Some(format!(
            "{} is not a 'User Data' folder (no 'Local State')",
            user_data.display()
        )));
    }
    if user_data.join("lockfile").exists() {
        return Ok(Some(format!(
            "the browser of {} is running; close it completely first (the profile of a running browser is never \
             copied)",
            user_data.display()
        )));
    }
    if !work.is_dir() {
        return Ok(Some(format!("no work folder at {}", work.display())));
    }
    if same_path(&work, &user_data) || work.ancestors().skip(1).any(|p| same_path(p, &user_data)) {
        return Ok(Some(format!(
            "the work folder {} is inside the profile",
            work.display()
        )));
    }
    for folder in work.ancestors() {
        if folder.join(".git").exists() {
            return Ok(Some(format!(
                "the work folder is in a git repository ({}); a copy of a profile holds cookies and saved passwords \
                 and never belongs there",
                folder.display()
            )));
        }
        let name = folder
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        if CLOUD_NAMES.iter().any(|cloud| name.to_lowercase().contains(cloud)) {
            return Ok(Some(format!(
                "the work folder looks cloud-synced ('{name}'); a copy of a profile holds cookies and saved \
                 passwords: use a private folder on a local drive"
            )));
        }
    }
    let (need, written, where_) = measure(&user_data);
    if util::now() - written < QUIET_SECONDS {
        return Ok(Some(format!(
            "the profile was written a moment ago ({where_}), so its browser may still be closing; wait half a \
             minute and run this again"
        )));
    }
    if (m.disk_free)(&work)? < need + need / 10 {
        return Ok(Some(format!(
            "too little room on the drive of {}: the copy needs {:.1} GB",
            work.display(),
            need as f64 / (1u64 << 30) as f64
        )));
    }
    Ok(None)
}

/// The browser on the copy, as the rehearsal handles it; tests stand in for it.
pub trait Browser {
    fn poll(&mut self) -> Option<i64>;
    fn wait_timeout(&mut self, seconds: f64) -> Result<i64>;
    fn pid(&self) -> u32;
    fn kill(&mut self);
}

impl Browser for Process {
    fn poll(&mut self) -> Option<i64> {
        Process::poll(self)
    }

    fn wait_timeout(&mut self, seconds: f64) -> Result<i64> {
        Process::wait_timeout(self, seconds)
    }

    fn pid(&self) -> u32 {
        Process::pid(self)
    }

    fn kill(&mut self) {
        Process::kill(self);
    }
}

pub fn devtools_port(copy: &Path, proc: &mut dyn Browser, timeout: f64) -> Result<u16> {
    let port_file = copy.join("DevToolsActivePort");
    let deadline = py::monotonic() + timeout;
    while py::monotonic() < deadline {
        // the browser may still be writing it (Windows refuses the read then)
        if let Ok(text) = files::read_text(&port_file) {
            if let Some(first) = py::splitlines(&text).first() {
                let digits = py::strip(first);
                if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(port) = py::int(first).and_then(|p| u16::try_from(p).ok()) {
                        return Ok(port);
                    }
                }
            }
        }
        if let Some(code) = proc.poll() {
            return Err(Error::Runtime(format!("it ended at once (exit code {code})")));
        }
        py::sleep(0.2);
    }
    Err(Error::Runtime(format!("no DevTools port after {timeout:.0} s")))
}

fn browser_socket(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 30.0)?;
    let url = version
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::new(&py::str(url))
}

/// The exit a person causes by closing the browser, so the profile is saved the same way.
pub fn ask_to_close(port: u16) -> Result<()> {
    let mut ws = browser_socket(port)?;
    let called = ws.call("Browser.close", Json::Null);
    ws.close();
    match called {
        // the browser may drop the connection instead of answering
        Err(e) if !(e.is_os() || matches!(e, Error::Value(_))) => Err(e),
        _ => Ok(()),
    }
}

/// A DevTools connection to the browser, as `minimize_windows` uses it.
pub trait Calls {
    fn call(&mut self, method: &str, params: Json) -> Result<Json>;
    fn close(&mut self);
}

struct Socket(Option<WebSocket>);

impl Calls for Socket {
    fn call(&mut self, method: &str, params: Json) -> Result<Json> {
        match self.0.as_mut() {
            Some(ws) => ws.call(method, params),
            None => Err(Error::Connection("closed".into())),
        }
    }

    fn close(&mut self) {
        if let Some(ws) = self.0.take() {
            ws.close();
        }
    }
}

fn connect(port: u16) -> Result<Box<dyn Calls>> {
    Ok(Box::new(Socket(Some(browser_socket(port)?))))
}

/// Minimizes each window of the browser on the copy once, as it appears (a restore opens them one by one), for
/// `seconds`. Returns how many it minimized.
pub fn minimize_windows(
    port: u16,
    seconds: f64,
    connect: &dyn Fn(u16) -> Result<Box<dyn Calls>>,
    now: &mut dyn FnMut() -> f64,
    sleep: &dyn Fn(f64),
) -> Result<usize> {
    let mut done: Vec<Json> = Vec::new();
    let deadline = now() + seconds;
    let mut ws = connect(port)?;
    let walked = (|| -> Result<()> {
        while now() < deadline {
            let targets = ws.call("Target.getTargets", Json::Null)?;
            let infos = targets
                .get("targetInfos")
                .ok_or_else(|| Error::key("targetInfos"))?
                .clone();
            for target in infos.as_array().cloned().unwrap_or_default() {
                if target.get("type").map(py::str).as_deref() != Some("page") {
                    continue;
                }
                let window = (|| -> Result<Json> {
                    let id = target.get("targetId").ok_or_else(|| Error::key("targetId"))?;
                    let found = ws.call("Browser.getWindowForTarget", json!({"targetId": id}))?;
                    found.get("windowId").cloned().ok_or_else(|| Error::key("windowId"))
                })();
                let window = match window {
                    Ok(window) => window,
                    Err(e) if e.is_runtime() || matches!(e, Error::Key(_)) => continue, // not in a window (yet)
                    Err(e) => return Err(e),
                };
                if !done.iter().any(|w| py::eq(w, &window)) {
                    ws.call(
                        "Browser.setWindowBounds",
                        json!({"windowId": window, "bounds": {"windowState": "minimized"}}),
                    )?;
                    done.push(window);
                }
            }
            sleep(0.25);
        }
        Ok(())
    })();
    ws.close();
    walked?;
    Ok(done.len())
}

/// By force. Only ever for the browser this tool started itself, on its own copy.
pub fn stop_tree(proc: &mut dyn Browser) {
    if cfg!(windows) {
        let _ = thoron_qa::process::run(
            Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
            None,
        );
    } else {
        proc.kill();
    }
    let _ = proc.wait_timeout(30.0);
}

/// How the new build is started: its command line -> the browser.
pub type Starter<'a> = dyn FnMut(&[String]) -> Result<Box<dyn Browser>> + 'a;

/// The new build's start on the copy, its DevTools port, its close and stop, and the pauses; tests stand in for
/// them.
pub struct RunHooks<'a> {
    pub start: &'a mut Starter<'a>,
    pub port_of: &'a dyn Fn(&Path, &mut dyn Browser, f64) -> Result<u16>,
    pub ask_to_close: &'a dyn Fn(u16) -> Result<()>,
    pub sleep: &'a dyn Fn(f64),
    pub stop: &'a dyn Fn(&mut dyn Browser),
    pub hide: Option<&'a dyn Fn(u16) -> Result<usize>>,
    pub log: Option<&'a Path>,
}

fn start_browser(args: &[String]) -> Result<Box<dyn Browser>> {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdout(Stdio::null()).stderr(Stdio::null());
    Ok(Box::new(Process::spawn(&mut command)?))
}

fn hide_windows(port: u16) -> Result<usize> {
    minimize_windows(port, 15.0, &connect, &mut py::monotonic, &py::sleep)
}

/// Open the copy with the new build, let it work, ask it to close. What went wrong, or None.
pub fn run_with(
    h: &mut RunHooks,
    browser: &Path,
    copy: &Path,
    seconds: i64,
    headless: bool,
    close_timeout: i64,
) -> Result<Option<String>> {
    let _ = fs::remove_file(copy.join("DevToolsActivePort")); // left by the browser the copy came from
    let mut proc = (h.start)(&launch_arguments(browser, copy, headless, h.log))?;
    let port = match (h.port_of)(copy, proc.as_mut(), START_TIMEOUT) {
        Ok(port) => port,
        Err(e) if e.is_runtime() => {
            (h.stop)(proc.as_mut());
            return Ok(Some(format!("the new build did not start on the copy: {e}")));
        }
        Err(e) => return Err(e),
    };
    if let Some(hide) = h.hide {
        match hide(port) {
            Ok(_) => {}
            // a window that stays in view is no reason to stop
            Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_)) => {}
            Err(e) => return Err(e),
        }
    }
    (h.sleep)(seconds as f64);
    if let Some(code) = proc.poll() {
        return Ok(Some(format!(
            "the new build ended by itself within {seconds} s (exit code {code})"
        )));
    }
    let forced = "it was stopped by force, so this rehearsal does not count";
    match (h.ask_to_close)(port) {
        Ok(()) => {}
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_)) => {
            (h.stop)(proc.as_mut());
            return Ok(Some(format!(
                "the new build could not be asked to close ({}); {forced}",
                crate::util::type_name(&e)
            )));
        }
        Err(e) => return Err(e),
    }
    match proc.wait_timeout(close_timeout as f64) {
        Ok(_) => Ok(None),
        Err(Error::Expired(_)) => {
            (h.stop)(proc.as_mut());
            Ok(Some(format!(
                "the new build did not close within {close_timeout} s of being asked; {forced}"
            )))
        }
        Err(e) => Err(e),
    }
}

/// `run` as the tool runs it: the real browser, port, close and stop.
pub fn run(
    browser: &Path,
    copy: &Path,
    seconds: i64,
    headless: bool,
    close_timeout: i64,
    minimized: bool,
    log: Option<&Path>,
) -> Result<Option<String>> {
    let mut start = start_browser;
    let hide: &dyn Fn(u16) -> Result<usize> = &hide_windows;
    let mut h = RunHooks {
        start: &mut start,
        port_of: &devtools_port,
        ask_to_close: &ask_to_close,
        sleep: &py::sleep,
        stop: &stop_tree,
        hide: minimized.then_some(hide),
        log,
    };
    run_with(&mut h, browser, copy, seconds, headless, close_timeout)
}

/// What `rehearse` does to files and time; tests stand in for them.
pub struct Hooks<'a> {
    pub machine: Machine<'a>,
    /// `shutil.copytree(source, dest, symlinks=True)`.
    pub copytree: &'a dyn Fn(&Path, &Path) -> std::result::Result<(), CopyError>,
    /// `shutil.rmtree(path, onexc=...)`: a read-only file made writable and removed again.
    pub rmtree: &'a dyn Fn(&Path) -> io::Result<()>,
    pub sleep: &'a dyn Fn(f64),
}

impl Default for Hooks<'_> {
    fn default() -> Self {
        Hooks {
            machine: Machine::default(),
            copytree: &copytree,
            rmtree: &rmtree,
            sleep: &py::sleep,
        }
    }
}

/// Why a profile was not copied completely.
#[derive(Clone, Debug, PartialEq)]
pub enum CopyError {
    /// shutil.Error: (source, destination, why) of every file that could not be copied.
    Many(Vec<(String, String, String)>),
    /// Another OSError: its file name (or "") and its text.
    Os(String, String),
}

/// An error of a file as `str()` of Python's OSError gives it: the system's words and the file's name.
fn os_error_of(e: &io::Error, path: &Path) -> String {
    format!(
        "{}: {}",
        thoron_qa::error::os_text(e),
        thoron_common::python::repr(&path.display().to_string())
    )
}

fn copy_link(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    #[cfg(windows)]
    {
        if fs::metadata(from).map(|m| m.is_dir()).unwrap_or(false) {
            std::os::windows::fs::symlink_dir(target, to)
        } else {
            std::os::windows::fs::symlink_file(target, to)
        }
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, to)
    }
}

fn copy_into(source: &Path, dest: &Path, errors: &mut Vec<(String, String, String)>) {
    let entries = match fs::read_dir(source) {
        Ok(entries) => entries,
        Err(e) => {
            errors.push((
                source.display().to_string(),
                dest.display().to_string(),
                os_error_of(&e, source),
            ));
            return;
        }
    };
    for entry in entries.flatten() {
        let (from, to) = (entry.path(), dest.join(entry.file_name()));
        let meta = match fs::symlink_metadata(&from) {
            Ok(meta) => meta,
            Err(e) => {
                errors.push((
                    from.display().to_string(),
                    to.display().to_string(),
                    os_error_of(&e, &from),
                ));
                continue;
            }
        };
        let done = if meta.file_type().is_symlink() {
            copy_link(&from, &to).map_err(|e| os_error_of(&e, &to))
        } else if meta.is_dir() {
            match fs::create_dir_all(&to) {
                Ok(()) => {
                    copy_into(&from, &to, errors);
                    Ok(())
                }
                Err(e) => Err(os_error_of(&e, &to)),
            }
        } else {
            files::copy2(&from, &to).map_err(|e| os_error_of(&e, &from))
        };
        if let Err(why) = done {
            errors.push((from.display().to_string(), to.display().to_string(), why));
        }
    }
}

/// `shutil.copytree(source, dest, symlinks=True)`: every file it can copy, and then every one it could not.
pub fn copytree(source: &Path, dest: &Path) -> std::result::Result<(), CopyError> {
    fs::create_dir_all(dest).map_err(|e| CopyError::Os(dest.display().to_string(), os_error_of(&e, dest)))?;
    let mut errors = Vec::new();
    copy_into(source, dest, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(CopyError::Many(errors))
    }
}

fn writable_then_again(path: &Path) -> io::Result<()> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
    }
    Ok(())
}

/// `shutil.rmtree(path, onexc=_writable_then_again)`.
pub fn rmtree(path: &Path) -> io::Result<()> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(_) => {
            // a read-only file: made writable, and everything removed again
            for entry in util::rglob_any(path).unwrap_or_default() {
                let _ = writable_then_again(&entry);
            }
            fs::remove_dir_all(path)
        }
    }
}

pub fn not_copied(error: &CopyError) -> String {
    let failures = match error {
        CopyError::Many(failures) => failures.clone(),
        CopyError::Os(filename, text) => vec![(filename.clone(), String::new(), text.clone())],
    };
    let first = failures.first().cloned().unwrap_or_default();
    format!(
        "the profile could not be copied completely: {} file(s) could not be copied, the first: {} ({}); the new \
         build was not started",
        failures.len(),
        first.0,
        first.2
    )
}

/// Delete the folder this run made. What to tell the person when that fails.
pub fn delete(h: &Hooks, root: &Path) -> Option<String> {
    for _ in 0..10 {
        if (h.rmtree)(root).is_ok() {
            return None;
        }
        (h.sleep)(1.0); // a helper process of the browser may hold a file for a moment
    }
    Some(format!(
        "the copy could not be deleted; it holds cookies and saved passwords, delete it yourself: {}",
        root.display()
    ))
}

fn crash(text: String) -> Stop {
    Stop::Crash(text)
}

fn snapshot_when_closed(h: &Hooks, copy: &Path) -> std::result::Result<Value, Failure> {
    for _ in 0..40 {
        // the last helper processes let go of the folder a moment later
        if !copy.join("lockfile").exists() {
            break;
        }
        (h.sleep)(0.5);
    }
    profile_check::snapshot(copy) // refuses a folder that is still locked
}

fn profiles(snapshot: &Value) -> Vec<(String, Value)> {
    match snapshot.get("profiles") {
        Some(Value::Map(d)) => d.iter().map(|(k, v)| (k.to_string_lossy(), v.clone())).collect(),
        _ => Vec::new(),
    }
}

/// The rehearsal's run of the new build: (browser, copy, seconds, headless, close timeout) -> what went wrong.
pub type Runner<'a> = dyn FnMut(&Path, &Path, i64, bool, i64) -> Result<Option<String>> + 'a;

#[allow(clippy::too_many_arguments)]
fn on_copy(
    h: &Hooks,
    browser: &Path,
    copy: &Path,
    seconds: i64,
    headless: bool,
    close_timeout: i64,
    runner: &mut Runner,
    say: &mut dyn FnMut(&str),
) -> std::result::Result<Rehearsal, Stop> {
    let before = match profile_check::snapshot(copy) {
        Ok(before) => before,
        Err(Failure::Refused(text)) => {
            return Ok(Rehearsal {
                problems: vec![text],
                before: Value::Map(Default::default()),
                ..Rehearsal::default()
            })
        }
        Err(Failure::Crash(c)) => return Err(crash(c.0)),
    };
    let mut result = Rehearsal {
        before,
        ..Rehearsal::default()
    };
    for (name, profile) in profiles(&result.before) {
        let line = profile_check::summary_line(&name, &profile).map_err(|c| crash(c.0))?;
        say(&format!("before: {line}"));
    }
    say(&format!(
        "the new build runs on the copy for {seconds} s, offline{}",
        if headless {
            ""
        } else {
            "; a window opens and closes by itself, do not use it"
        }
    ));
    if let Some(problem) = runner(browser, copy, seconds, headless, close_timeout)?.filter(|p| !p.is_empty()) {
        result.problems.push(problem);
        return Ok(result);
    }
    let after = match snapshot_when_closed(h, copy) {
        Ok(after) => after,
        Err(Failure::Refused(text)) => {
            result.problems.push(text);
            return Ok(result);
        }
        Err(Failure::Crash(c)) => return Err(crash(c.0)),
    };
    for (name, profile) in profiles(&after) {
        let line = profile_check::summary_line(&name, &profile).map_err(|c| crash(c.0))?;
        say(&format!("after:  {line}"));
    }
    let mut problems = profile_check::compare(&result.before, &after).map_err(|c| crash(c.0))?;
    result.after = Some(after);
    result
        .notes
        .extend(profile_check::notes(&result.before).map_err(|c| crash(c.0))?);
    if headless {
        problems.retain(|p| !p.contains(profile_check::NO_NEW_SESSION));
        result.notes.push(TABS_NOT_CHECKED.into());
    }
    result.problems.extend(problems);
    Ok(result)
}

/// Steps 1 to 5 of the module text. Refused before anything is copied or started.
#[allow(clippy::too_many_arguments)]
pub fn rehearse(
    h: &Hooks,
    browser: &Path,
    user_data: &Path,
    work: &Path,
    seconds: i64,
    headless: bool,
    close_timeout: i64,
    runner: &mut Runner,
    say: &mut dyn FnMut(&str),
    err: &mut dyn Write,
) -> std::result::Result<Rehearsal, Stop> {
    if let Some(why) = refusal(&h.machine, browser, user_data, work)? {
        return Err(Stop::Refused(why));
    }
    let root = files::mkdtemp("rehearsal-", work).map_err(Error::from)?; // new, and only this user can open it
    say("copying the profile");
    let copy = root.join("User Data");
    let result = match (h.copytree)(user_data, &copy) {
        Err(e) => Ok(Rehearsal {
            problems: vec![not_copied(&e)],
            before: Value::Map(Default::default()),
            ..Rehearsal::default()
        }),
        Ok(()) => on_copy(h, browser, &copy, seconds, headless, close_timeout, runner, say),
    };
    let left = delete(h, &root);
    match (result, left) {
        (Ok(mut result), Some(left)) => {
            result.problems.push(left);
            Ok(result)
        }
        (Err(stop), Some(left)) => {
            let _ = writeln!(err, "profile rehearsal: {left}");
            Err(stop)
        }
        (result, None) => result,
    }
}

/// The new build's run as `main` makes it: (browser, copy, seconds, headless, close timeout, minimized, log).
pub type RunFn<'a> = dyn Fn(&Path, &Path, i64, bool, i64, bool, Option<&Path>) -> Result<Option<String>> + 'a;

/// What `main` uses that tests replace.
pub struct MainHooks<'a> {
    pub rehearse: Hooks<'a>,
    pub run: &'a RunFn<'a>,
}

impl Default for MainHooks<'_> {
    fn default() -> Self {
        MainHooks {
            rehearse: Hooks::default(),
            run: &run,
        }
    }
}

pub const PROG: &str = "thoron-qa-portable profile-rehearsal";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&MainHooks::default(), argv, out, err)
}

pub fn main_with(hooks: &MainHooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text)
            .required()
            .help("the new build's browser executable"),
        Opt::new("--user-data", Kind::Text)
            .required()
            .help("the 'User Data' folder to rehearse on"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a private local folder for the copy"),
        Opt::new("--seconds", Kind::Int).help("how long the new build runs on the copy"),
        Opt::new("--close-timeout", Kind::Int),
        Opt::new("--headless", Kind::Flag).help("no window; tabs and tab groups are not checked"),
        Opt::new("--minimized", Kind::Flag).help("the copy's windows are minimized as they appear"),
        Opt::new("--before-out", Kind::Text).help("keep the snapshot from before (counts only) in this file"),
        Opt::new("--browser-log", Kind::Text)
            .help("the new build's own log, a file inside --work; deleted when the rehearsal passes"),
    ];
    let a = match crate::parse(PROG, crate::texts::PROFILE_REHEARSAL, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let (browser, user_data, work) = (path("--browser"), path("--user-data"), path("--work"));
    let (seconds, close_timeout) = (
        a.int("--seconds").unwrap_or(60),
        a.int("--close-timeout").unwrap_or(CLOSE_TIMEOUT),
    );
    let (headless, minimized) = (a.flag("--headless"), a.flag("--minimized"));
    let log = a.get("--browser-log").map(crate::resolve);
    let say = |out: &mut dyn Write, text: &str| {
        let _ = writeln!(out, "profile rehearsal: {text}");
        let _ = out.flush();
    };
    if let Some(log) = &log {
        let inside = |p: &Path| PathBuf::from(util::normcase(&p.to_string_lossy()));
        if !inside(log).starts_with(inside(&thoron_common::paths::resolve(&work))) {
            say(
                out,
                "refused: the browser log must be inside the work folder (it names the pages of the copy)",
            );
            return 2;
        }
    }
    let mut runner = |b: &Path, c: &Path, s: i64, headless: bool, t: i64| {
        (hooks.run)(b, c, s, headless, t, minimized, log.as_deref())
    };
    let rehearsed = rehearse_printing(
        &hooks.rehearse,
        &browser,
        &user_data,
        &work,
        seconds,
        headless,
        close_timeout,
        &mut runner,
        out,
        err,
    );
    let result = match rehearsed {
        Ok(result) => result,
        Err(Stop::Refused(why)) => {
            say(out, &format!("refused: {why}"));
            return 2;
        }
        Err(Stop::Crash(text)) => {
            let _ = writeln!(err, "{text}");
            return 1;
        }
    };
    if let Some(before_out) = a.get("--before-out") {
        if matches!(&result.before, Value::Map(d) if !d.is_empty()) {
            if let Err(e) = files::write_text(
                Path::new(before_out),
                &pyjson::dumps(&result.before, Style::default().indent(2).ensure_ascii(false)),
            ) {
                let e = Error::from(e);
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    for line in result.problems.iter().chain(&result.notes) {
        let _ = writeln!(out, "{line}");
    }
    if !result.problems.is_empty() {
        say(
            out,
            &format!(
                "{} problem(s). Do not install this build over that profile.",
                result.problems.len()
            ),
        );
        if let Some(log) = log.as_ref().filter(|l| l.exists()) {
            say(
                out,
                &format!("the new build's own log is kept for a look: {}", log.display()),
            );
        }
        return 1;
    }
    if let Some(log) = &log {
        let _ = fs::remove_file(log);
    }
    say(
        out,
        "the new build kept everything (1:1 on every checked item); the copy is deleted",
    );
    0
}

/// `rehearse` with its lines printed as `profile rehearsal: ...` as they come.
#[allow(clippy::too_many_arguments)]
fn rehearse_printing(
    h: &Hooks,
    browser: &Path,
    user_data: &Path,
    work: &Path,
    seconds: i64,
    headless: bool,
    close_timeout: i64,
    runner: &mut Runner,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> std::result::Result<Rehearsal, Stop> {
    let mut say = |text: &str| {
        let _ = writeln!(out, "profile rehearsal: {text}");
        let _ = out.flush();
    };
    rehearse(
        h,
        browser,
        user_data,
        work,
        seconds,
        headless,
        close_timeout,
        runner,
        &mut say,
        err,
    )
}
