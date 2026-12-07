// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Rehearsal of a browser update on a copy of the profile: the Python tests of `thoron-qa-portable profile-rehearsal`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use thoron_common::pyjson::{json, Value as Json};
use thoron_common::sha256;
use thoron_common::sqlite::Connection;
use thoron_qa::error::{Error, Result};

use super::{args, text, Temp};
use crate::profile_rehearsal::{self as pr, Browser, Calls, CopyError, Hooks, MainHooks, Rehearsal, RunHooks, Stop};
use crate::util;

fn rec(cmd: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = ((payload.len() + 1) as u16).to_le_bytes().to_vec();
    out.push(cmd);
    out.extend_from_slice(payload);
    out
}

fn snss(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"SNSS".to_vec();
    out.extend(3i32.to_le_bytes());
    for r in records {
        out.extend(r);
    }
    out
}

fn tab_window(window: i32, tab: i32) -> Vec<u8> {
    rec(0, &[window.to_le_bytes(), tab.to_le_bytes()].concat())
}

fn session() -> Vec<u8> {
    snss(&[tab_window(1, 1), tab_window(1, 2)])
}

fn sqlite(path: &Path, sql: &str) {
    let con = Connection::open(path, false).unwrap();
    con.execute(sql).unwrap();
}

/// A small closed `User Data` folder: 2 bookmarks, 3 passwords, 2 cookies, 1 extension, 2 open tabs. It continues
/// where it left off, unless `startup` says otherwise (5: a new tab page).
fn make_user_data(root: &Path, startup: i64) -> PathBuf {
    let ud = root.join("User Data");
    let prof = ud.join("Default");
    fs::create_dir_all(prof.join("Sessions")).unwrap();
    fs::create_dir_all(prof.join("Network")).unwrap();
    let state = json!({"os_crypt": {"encrypted_key": "a2V5"},
                       "profile": {"info_cache": {"Default": {}}, "last_active_profiles": ["Default"]}});
    fs::write(ud.join("Local State"), thoron_qa::py::compact(&state)).unwrap();
    write_bookmarks(&ud, 2);
    sqlite(
        &prof.join("Login Data"),
        "CREATE TABLE logins (origin_url TEXT, password_value BLOB); \
         INSERT INTO logins VALUES ('https://a/', X'7631307878'); \
         INSERT INTO logins VALUES ('https://a/', X'7631307878'); \
         INSERT INTO logins VALUES ('https://a/', X'7631307878');",
    );
    sqlite(
        &prof.join("Network").join("Cookies"),
        "CREATE TABLE cookies (host_key TEXT, encrypted_value BLOB); \
         INSERT INTO cookies VALUES ('a', X'763130616263'); INSERT INTO cookies VALUES ('b', X'763130646566');",
    );
    let secure = json!({"session": {"restore_on_startup": startup},
                        "extensions": {"settings": {"aaaa": {"disable_reasons": []}}}});
    fs::write(prof.join("Secure Preferences"), thoron_qa::py::compact(&secure)).unwrap();
    fs::write(prof.join("Preferences"), "{}").unwrap();
    let file = prof.join("Sessions").join("Session_100");
    fs::write(&file, session()).unwrap();
    rest(&ud);
    util::utime(&file, 1_000_000.0).unwrap();
    ud
}

/// As if the browser had been closed an hour ago: nothing in the folder was written since.
fn rest(user_data: &Path) {
    let hour_ago = util::now() - 3600.0;
    for path in util::rglob_files(user_data).unwrap() {
        util::utime(&path, hour_ago).unwrap();
    }
}

fn write_bookmarks(user_data: &Path, count: usize) {
    let children: Vec<Json> = (0..count)
        .map(|i| json!({"type": "url", "url": format!("https://{i}.example/")}))
        .collect();
    let bookmarks = json!({"roots": {"bookmark_bar": {"type": "folder", "children": children}}});
    fs::write(
        user_data.join("Default").join("Bookmarks"),
        thoron_qa::py::compact(&bookmarks),
    )
    .unwrap();
}

/// What a browser with a window does on the copy: it writes a newer session with the same tabs.
fn new_session(copy: &Path) {
    fs::write(copy.join("Default").join("Sessions").join("Session_200"), session()).unwrap();
}

fn fingerprint(folder: &Path) -> BTreeMap<String, String> {
    util::rglob_files(folder)
        .unwrap()
        .into_iter()
        .map(|p| {
            (
                util::posix(&p, folder),
                sha256::hex(&sha256::digest(&fs::read(&p).unwrap())),
            )
        })
        .collect()
}

struct Scratch {
    tmp: Temp,
    ud: PathBuf,
    work: PathBuf,
    browser: PathBuf,
}

impl Scratch {
    fn new() -> Option<Scratch> {
        if !thoron_common::sqlite::available() {
            return None; // no SQLite of the system to make and count the databases with
        }
        let tmp = Temp::new("rehearsal");
        let ud = make_user_data(&tmp.path().join("install"), 1);
        let work = tmp.path().join("work");
        fs::create_dir(&work).unwrap();
        let browser = tmp.path().join("thoron.exe");
        fs::write(&browser, b"").unwrap();
        Some(Scratch { tmp, ud, work, browser })
    }

    fn refusal(&self, browser: &Path, ud: &Path, work: &Path) -> Option<String> {
        pr::refusal(&pr::Machine::default(), browser, ud, work).unwrap()
    }

    fn work_is_empty(&self) -> bool {
        fs::read_dir(&self.work).unwrap().next().is_none()
    }
}

// --- ArgumentsTests ---------------------------------------------------------------------------------------------

#[test]
fn test_the_copy_is_opened_fully_offline() {
    let out = Path::new("out").join("thoron.exe");
    let copy = Path::new("work").join("User Data");
    let args = pr::launch_arguments(&out, &copy, false, None);
    assert_eq!(args[0], out.display().to_string());
    assert!(args.contains(&format!("--user-data-dir={}", copy.display())));
    for flag in [
        "--disable-sync",
        "--disable-background-networking",
        "--disable-component-update",
        "--proxy-server=http://127.0.0.1:9",
        "--proxy-bypass-list=<-loopback>",
        "--host-resolver-rules=MAP * ~NOTFOUND",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        "--no-first-run",
        "--no-default-browser-check",
    ] {
        assert!(args.iter().any(|a| a == flag), "{flag}");
    }
}

#[test]
fn test_devtools_listens_on_this_machine_only() {
    let args = pr::launch_arguments(Path::new("thoron.exe"), Path::new("copy"), false, None);
    assert!(args.iter().any(|a| a == "--remote-debugging-address=127.0.0.1"));
    assert!(args.iter().any(|a| a == "--remote-debugging-port=0"));
}

#[test]
fn test_the_new_build_s_own_log_only_when_asked() {
    let plain = pr::launch_arguments(Path::new("b"), Path::new("c"), false, None);
    assert!(!plain.iter().any(|a| a.contains("log")));
    let log = Path::new("work").join("chrome.log");
    let args = pr::launch_arguments(Path::new("b"), Path::new("c"), false, Some(&log));
    assert!(args.iter().any(|a| a == "--enable-logging"));
    assert!(args.contains(&format!("--log-file={}", log.display())));
}

#[test]
fn test_a_window_unless_asked_otherwise() {
    let plain = pr::launch_arguments(Path::new("b"), Path::new("c"), false, None);
    assert!(!plain.iter().any(|a| a.starts_with("--headless")));
    let headless = pr::launch_arguments(Path::new("b"), Path::new("c"), true, None);
    assert!(headless.iter().any(|a| a == "--headless=new"));
}

#[derive(Default)]
struct WindowsSeen {
    calls: Vec<(String, Json)>,
    closed: bool,
    pages: Vec<Json>,
}

struct FakeBrowserSocket(Rc<RefCell<WindowsSeen>>);

impl Calls for FakeBrowserSocket {
    fn call(&mut self, method: &str, params: Json) -> Result<Json> {
        let mut seen = self.0.borrow_mut();
        seen.calls.push((method.to_string(), params.clone()));
        match method {
            "Target.getTargets" => {
                let pages = if seen.pages.len() > 1 {
                    seen.pages.remove(0)
                } else {
                    seen.pages[0].clone()
                };
                Ok(json!({"targetInfos": pages}))
            }
            "Browser.getWindowForTarget" => {
                if params["targetId"] == "b" {
                    return Err(Error::Runtime("no window yet".into()));
                }
                Ok(json!({"windowId": 7}))
            }
            _ => Ok(json!({})),
        }
    }

    fn close(&mut self) {
        self.0.borrow_mut().closed = true;
    }
}

#[test]
fn test_minimized_windows_are_minimized_once_each_as_they_appear() {
    let seen = Rc::new(RefCell::new(WindowsSeen {
        pages: vec![
            json!([{"type": "page", "targetId": "a"}]),
            json!([{"type": "page", "targetId": "a"}, {"type": "page", "targetId": "b"},
                   {"type": "service_worker", "targetId": "c"}]),
        ],
        ..WindowsSeen::default()
    }));
    let shared = seen.clone();
    let connect = move |_port: u16| -> Result<Box<dyn Calls>> { Ok(Box::new(FakeBrowserSocket(shared.clone()))) };
    let mut clock = (0..100).map(f64::from);
    let count = pr::minimize_windows(9, 3.0, &connect, &mut || clock.next().unwrap(), &|_| {}).unwrap();
    assert_eq!(count, 1);
    let minimized: Vec<Json> = seen
        .borrow()
        .calls
        .iter()
        .filter(|(m, _)| m == "Browser.setWindowBounds")
        .map(|(_, p)| p.clone())
        .collect();
    assert_eq!(
        minimized,
        [json!({"windowId": 7, "bounds": {"windowState": "minimized"}})]
    );
    assert!(seen.borrow().closed);
}

// --- RefusalTests -----------------------------------------------------------------------------------------------

#[test]
fn test_a_closed_profile_and_a_plain_work_folder_are_accepted() {
    let Some(s) = Scratch::new() else { return };
    assert_eq!(s.refusal(&s.browser, &s.ud, &s.work), None);
}

#[test]
fn test_a_missing_browser() {
    let Some(s) = Scratch::new() else { return };
    assert!(s
        .refusal(&s.tmp.path().join("nothing.exe"), &s.ud, &s.work)
        .unwrap()
        .contains("no browser"));
}

#[test]
fn test_a_folder_that_is_not_user_data() {
    let Some(s) = Scratch::new() else { return };
    assert!(s
        .refusal(&s.browser, &s.ud.join("Default"), &s.work)
        .unwrap()
        .contains("Local State"));
}

#[test]
fn test_a_running_browser_is_never_copied() {
    let Some(s) = Scratch::new() else { return };
    fs::write(s.ud.join("lockfile"), b"").unwrap();
    assert!(s.refusal(&s.browser, &s.ud, &s.work).unwrap().contains("running"));
}

#[test]
fn test_a_clock_a_little_ahead_still_counts_as_a_moment_ago() {
    let Some(s) = Scratch::new() else { return };
    rest(&s.ud);
    let ahead = util::now() + 1.0; // the file system's clock runs ahead of this one
    util::utime(&s.ud.join("Local State"), ahead).unwrap();
    assert!(s.refusal(&s.browser, &s.ud, &s.work).unwrap().contains("still"));
    let far = util::now() + 3600.0; // a date really in the future is left aside
    util::utime(&s.ud.join("Local State"), far).unwrap();
    assert_eq!(s.refusal(&s.browser, &s.ud, &s.work), None);
}

#[test]
fn test_a_profile_that_was_written_a_moment_ago_is_not_copied_yet() {
    let Some(s) = Scratch::new() else { return };
    write_bookmarks(&s.ud, 2); // its browser may still be closing
    let why = s.refusal(&s.browser, &s.ud, &s.work).unwrap();
    assert!(why.contains("still"));
    assert!(why.contains("Bookmarks"));
    rest(&s.ud);
    assert_eq!(s.refusal(&s.browser, &s.ud, &s.work), None);
}

#[test]
fn test_a_file_dated_in_the_future_does_not_block_for_ever() {
    let Some(s) = Scratch::new() else { return };
    let future = util::now() + 86400.0;
    util::utime(&s.ud.join("Default").join("Bookmarks"), future).unwrap();
    assert_eq!(s.refusal(&s.browser, &s.ud, &s.work), None);
}

#[test]
fn test_a_work_folder_inside_the_profile() {
    let Some(s) = Scratch::new() else { return };
    let inside = s.ud.join("work");
    fs::create_dir(&inside).unwrap();
    assert!(s.refusal(&s.browser, &s.ud, &inside).unwrap().contains("inside"));
    assert!(s.refusal(&s.browser, &s.ud, &s.ud).unwrap().contains("inside"));
}

#[test]
fn test_a_work_folder_in_a_repository() {
    let Some(s) = Scratch::new() else { return };
    fs::create_dir(s.tmp.path().join(".git")).unwrap();
    assert!(s.refusal(&s.browser, &s.ud, &s.work).unwrap().contains("repository"));
}

#[test]
fn test_a_work_folder_that_looks_cloud_synced() {
    let Some(s) = Scratch::new() else { return };
    for name in ["Google Drive", "OneDrive - Work", "Dropbox", "My Drive", "iCloudDrive"] {
        let synced = s.tmp.path().join(name).join("work");
        fs::create_dir_all(&synced).unwrap();
        assert!(
            s.refusal(&s.browser, &s.ud, &synced).unwrap().contains("cloud"),
            "{name}"
        );
    }
}

#[test]
fn test_too_little_room_for_the_copy() {
    let Some(s) = Scratch::new() else { return };
    let machine = pr::Machine { disk_free: &|_| Ok(10) };
    assert!(pr::refusal(&machine, &s.browser, &s.ud, &s.work)
        .unwrap()
        .unwrap()
        .contains("room"));
}

// --- RunTests ---------------------------------------------------------------------------------------------------

#[derive(Default)]
struct ProcessState {
    returncode: Option<i64>,
    closes_when_asked: bool,
    asked: bool,
    stopped: bool,
}

struct FakeProcess(Rc<RefCell<ProcessState>>);

impl Browser for FakeProcess {
    fn poll(&mut self) -> Option<i64> {
        self.0.borrow().returncode
    }

    fn wait_timeout(&mut self, seconds: f64) -> Result<i64> {
        let mut state = self.0.borrow_mut();
        if state.returncode.is_none() {
            if !(state.asked && state.closes_when_asked) {
                return Err(crate::winsys::expired(4242, Some(seconds)));
            }
            state.returncode = Some(0);
        }
        Ok(state.returncode.unwrap_or(0))
    }

    fn pid(&self) -> u32 {
        4242
    }

    fn kill(&mut self) {}
}

fn process(ended: Option<i64>, closes_when_asked: bool) -> Rc<RefCell<ProcessState>> {
    Rc::new(RefCell::new(ProcessState {
        returncode: ended,
        closes_when_asked,
        ..ProcessState::default()
    }))
}

type PortOf<'a> = &'a dyn Fn(&Path, &mut dyn Browser, f64) -> Result<u16>;

struct Ran {
    problem: Option<String>,
    started: Vec<Vec<String>>,
    asked_port: Option<u16>,
}

fn run_with(
    s: &Scratch,
    proc: &Rc<RefCell<ProcessState>>,
    port_of: Option<PortOf>,
    ask: Option<&dyn Fn(u16) -> Result<()>>,
    hide: Option<&dyn Fn(u16) -> Result<usize>>,
    close_timeout: i64,
) -> Ran {
    let started = RefCell::new(Vec::new());
    let asked_port = RefCell::new(None);
    let shared = proc.clone();
    let mut start = |args: &[String]| -> Result<Box<dyn Browser>> {
        started.borrow_mut().push(args.to_vec());
        Ok(Box::new(FakeProcess(shared.clone())))
    };
    let default_port = |_: &Path, _: &mut dyn Browser, _: f64| -> Result<u16> { Ok(9222) };
    let asking = |port: u16| -> Result<()> {
        *asked_port.borrow_mut() = Some(port);
        proc.borrow_mut().asked = true;
        Ok(())
    };
    let stop = |p: &mut dyn Browser| {
        let _ = p.pid();
        proc.borrow_mut().stopped = true;
    };
    let mut hooks = RunHooks {
        start: &mut start,
        port_of: port_of.unwrap_or(&default_port),
        ask_to_close: ask.unwrap_or(&asking),
        sleep: &|_| {},
        stop: &stop,
        hide,
        log: None,
    };
    let problem = pr::run_with(&mut hooks, &s.browser, &s.ud, 60, false, close_timeout).unwrap();
    let started = started.borrow().clone();
    let asked_port = *asked_port.borrow();
    Ran {
        problem,
        started,
        asked_port,
    }
}

#[test]
fn test_runs_and_closes_when_asked() {
    let Some(s) = Scratch::new() else { return };
    let proc = process(None, true);
    let ran = run_with(&s, &proc, None, None, None, pr::CLOSE_TIMEOUT);
    assert_eq!(ran.problem, None);
    assert_eq!(ran.started, [pr::launch_arguments(&s.browser, &s.ud, false, None)]);
    assert_eq!(ran.asked_port, Some(9222));
    assert!(!proc.borrow().stopped);
}

#[test]
fn test_a_minimized_run_hides_the_windows_once_it_has_a_port() {
    let Some(s) = Scratch::new() else { return };
    let seen = RefCell::new(Vec::new());
    let hide = |port: u16| -> Result<usize> {
        seen.borrow_mut().push(port);
        Ok(0)
    };
    assert_eq!(
        run_with(&s, &process(None, true), None, None, Some(&hide), pr::CLOSE_TIMEOUT).problem,
        None
    );
    assert_eq!(*seen.borrow(), [9222]);
    // a window that cannot be minimized is no reason to stop
    let fails = |_: u16| -> Result<usize> { Err(Error::Runtime("no window".into())) };
    assert_eq!(
        run_with(&s, &process(None, true), None, None, Some(&fails), pr::CLOSE_TIMEOUT).problem,
        None
    );
}

#[test]
fn test_a_stale_devtools_port_is_removed_first() {
    let Some(s) = Scratch::new() else { return };
    fs::write(s.ud.join("DevToolsActivePort"), "1\n").unwrap();
    run_with(&s, &process(None, true), None, None, None, pr::CLOSE_TIMEOUT);
    assert!(!s.ud.join("DevToolsActivePort").exists());
}

#[test]
fn test_a_browser_that_does_not_start() {
    let Some(s) = Scratch::new() else { return };
    let no_port =
        |_: &Path, _: &mut dyn Browser, _: f64| -> Result<u16> { Err(Error::Runtime("DevTools did not start".into())) };
    let proc = process(None, true);
    let ran = run_with(&s, &proc, Some(&no_port), None, None, pr::CLOSE_TIMEOUT);
    assert!(ran.problem.unwrap().contains("did not start"));
    assert!(proc.borrow().stopped);
}

#[test]
fn test_a_browser_that_ends_by_itself() {
    let Some(s) = Scratch::new() else { return };
    let problem = run_with(&s, &process(Some(3), true), None, None, None, pr::CLOSE_TIMEOUT)
        .problem
        .unwrap();
    assert!(problem.contains("ended by itself"));
    assert!(problem.contains('3'));
}

#[test]
fn test_a_browser_that_does_not_close_is_a_failure_not_a_pass() {
    let Some(s) = Scratch::new() else { return };
    let proc = process(None, false);
    let problem = run_with(&s, &proc, None, None, None, 5).problem.unwrap();
    assert!(problem.contains("did not close"));
    assert!(proc.borrow().stopped); // a copy may be stopped by force, but it does not count
}

#[test]
fn test_a_browser_that_cannot_be_asked() {
    let Some(s) = Scratch::new() else { return };
    let proc = process(None, true);
    let broken = |_: u16| -> Result<()> { Err(Error::Os("refused".into())) };
    let one = |_: &Path, _: &mut dyn Browser, _: f64| -> Result<u16> { Ok(1) };
    let problem = run_with(&s, &proc, Some(&one), Some(&broken), None, pr::CLOSE_TIMEOUT)
        .problem
        .unwrap();
    assert!(problem.contains("could not be asked"));
    assert!(proc.borrow().stopped);
}

// --- RehearseTests ----------------------------------------------------------------------------------------------

fn rehearse_with(
    s: &Scratch,
    hooks: &Hooks,
    runner: &mut pr::Runner,
    seconds: i64,
    headless: bool,
) -> std::result::Result<Rehearsal, Stop> {
    pr::rehearse(
        hooks,
        &s.browser,
        &s.ud,
        &s.work,
        seconds,
        headless,
        pr::CLOSE_TIMEOUT,
        runner,
        &mut |_| {},
        &mut Vec::new(),
    )
}

fn rehearse(s: &Scratch, runner: &mut pr::Runner) -> Rehearsal {
    rehearse_with(s, &Hooks::default(), runner, 60, false).unwrap()
}

#[test]
fn test_a_build_that_keeps_everything() {
    let Some(s) = Scratch::new() else { return };
    let source = fingerprint(&s.ud);
    let mut seen = Vec::new();
    let mut runner = |browser: &Path, copy: &Path, seconds: i64, headless: bool, _: i64| -> Result<Option<String>> {
        seen.push((browser.to_path_buf(), copy.to_path_buf(), seconds, headless));
        assert_ne!(
            thoron_common::paths::resolve(copy),
            thoron_common::paths::resolve(&s.ud)
        );
        assert_eq!(fingerprint(copy), source); // a complete copy
        new_session(copy);
        Ok(None)
    };
    let result = rehearse_with(&s, &Hooks::default(), &mut runner, 7, false).unwrap();
    assert!(result.problems.is_empty(), "{:?}", result.problems);
    assert_eq!(seen[0].0, s.browser);
    assert_eq!((seen[0].2, seen[0].3), (7, false));
    assert!(seen[0].1.starts_with(thoron_common::paths::resolve(&s.work)));
    assert!(s.work_is_empty()); // the copy is gone
    assert_eq!(fingerprint(&s.ud), source); // the real folder was only read
    let count = |snapshot: &thoron_common::pyjson::Value, key: &str| {
        snapshot
            .get("profiles")
            .and_then(|p| p.get("Default"))
            .and_then(|d| d.get(key))
            .map(|v| v.py_str())
    };
    assert_eq!(count(&result.before, "bookmarks").as_deref(), Some("2"));
    assert_eq!(count(result.after.as_ref().unwrap(), "passwords").as_deref(), Some("3"));
}

#[test]
fn test_a_loss_is_reported_and_the_copy_still_deleted() {
    let Some(s) = Scratch::new() else { return };
    let result = rehearse(&s, &mut |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        new_session(copy);
        write_bookmarks(copy, 1);
        Ok(None)
    });
    assert_eq!(result.problems, ["Default: bookmarks 2 -> 1"]);
    assert!(s.work_is_empty());
}

#[test]
fn test_a_browser_problem_is_reported_and_nothing_compared() {
    let Some(s) = Scratch::new() else { return };
    let result = rehearse(&s, &mut |_: &Path, _: &Path, _: i64, _: bool, _: i64| {
        Ok(Some("the new build did not close".into()))
    });
    assert_eq!(result.problems, ["the new build did not close"]);
    assert!(result.after.is_none());
    assert!(s.work_is_empty());
}

#[test]
fn test_the_copy_is_deleted_even_when_the_run_breaks() {
    let Some(s) = Scratch::new() else { return };
    let mut runner =
        |_: &Path, _: &Path, _: i64, _: bool, _: i64| -> Result<Option<String>> { Err(Error::Runtime("boom".into())) };
    let stopped = rehearse_with(&s, &Hooks::default(), &mut runner, 60, false).unwrap_err();
    assert!(
        matches!(stopped, Stop::Crash(ref text) if text == "RuntimeError: boom"),
        "{stopped:?}"
    );
    assert!(s.work_is_empty());
}

#[test]
fn test_a_window_that_restores_nothing_is_a_problem() {
    let Some(s) = Scratch::new() else { return };
    // no newer session was written
    let result = rehearse(&s, &mut |_: &Path, _: &Path, _: i64, _: bool, _: i64| Ok(None));
    assert_eq!(result.problems.len(), 1);
    assert!(result.problems[0].contains("did not write a session"));
}

#[test]
fn test_a_profile_that_starts_with_a_new_tab_page_is_not_a_false_alarm() {
    let Some(mut s) = Scratch::new() else { return };
    fs::remove_dir_all(s.ud.parent().unwrap()).unwrap();
    s.ud = make_user_data(&s.tmp.path().join("install"), 5);
    let result = rehearse(&s, &mut |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        // one new tab
        fs::write(
            copy.join("Default").join("Sessions").join("Session_200"),
            snss(&[tab_window(1, 1)]),
        )
        .unwrap();
        Ok(None)
    });
    assert!(result.problems.is_empty(), "{:?}", result.problems);
    assert!(result
        .notes
        .iter()
        .any(|n| n.contains("Default") && n.contains("not compared")));
}

#[test]
fn test_without_a_window_tabs_are_said_to_be_unchecked() {
    let Some(s) = Scratch::new() else { return };
    let mut runner = |_: &Path, _: &Path, _: i64, _: bool, _: i64| Ok(None);
    let result = rehearse_with(&s, &Hooks::default(), &mut runner, 60, true).unwrap();
    assert!(result.problems.is_empty());
    assert!(result
        .notes
        .iter()
        .any(|n| n.contains("tabs") && n.contains("not checked")));
}

#[test]
fn test_a_profile_that_cannot_be_copied_completely_is_a_problem_not_a_crash() {
    let Some(s) = Scratch::new() else { return };
    let cookies = s.ud.join("Default").join("Cookies").display().to_string();
    let failed = CopyError::Many(vec![
        (cookies, "x".into(), "in use".into()),
        ("y".into(), "z".into(), "in use".into()),
    ]);
    let copytree = move |_: &Path, _: &Path| Err(failed.clone());
    let hooks = Hooks {
        copytree: &copytree,
        ..Hooks::default()
    };
    let mut started = Vec::new();
    let mut runner = |_: &Path, _: &Path, _: i64, _: bool, _: i64| {
        started.push(());
        Ok(None)
    };
    let result = rehearse_with(&s, &hooks, &mut runner, 60, false).unwrap();
    assert!(started.is_empty()); // no browser on half a copy
    assert_eq!(result.problems.len(), 1);
    assert!(result.problems[0].contains("2 file(s) could not be copied"));
    assert!(result.problems[0].contains("in use"));
    assert!(s.work_is_empty());
}

#[test]
fn test_paths_longer_than_260_characters_are_copied_counted_and_deleted() {
    let Some(s) = Scratch::new() else { return };
    let deep = s.ud.join("Default").join("d".repeat(120)).join("e".repeat(120));
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("data.bin"), vec![b'x'; 5000]).unwrap();
    util::utime(&deep.join("data.bin"), util::now() - 3600.0).unwrap();
    assert!(deep.display().to_string().len() > 260);
    assert!(pr::size(&s.ud) >= 5000);
    let relative = deep.strip_prefix(&s.ud).unwrap().to_path_buf();
    let mut seen = Vec::new();
    let result = rehearse(&s, &mut |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        new_session(copy);
        seen.push(fs::read(copy.join(&relative).join("data.bin")).unwrap().len());
        Ok(None)
    });
    assert_eq!((result.problems, seen), (Vec::<String>::new(), vec![5000]));
    assert!(s.work_is_empty());
    fs::remove_dir_all(s.ud.join("Default").join("d".repeat(120))).unwrap(); // so that the rest can go
}

#[test]
fn test_without_a_window_every_other_loss_still_counts() {
    let Some(s) = Scratch::new() else { return };
    let mut runner = |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        write_bookmarks(copy, 1);
        Ok(None)
    };
    let result = rehearse_with(&s, &Hooks::default(), &mut runner, 60, true).unwrap();
    assert_eq!(result.problems, ["Default: bookmarks 2 -> 1"]);
}

#[test]
fn test_a_copy_that_cannot_be_deleted_is_a_problem_that_names_it() {
    let Some(s) = Scratch::new() else { return };
    let hooks = Hooks {
        rmtree: &|_| Err(std::io::Error::other("in use")),
        sleep: &|_| {},
        ..Hooks::default()
    };
    let mut copy_seen = None;
    let mut runner = |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        new_session(copy);
        copy_seen = Some(copy.to_path_buf());
        Ok(None)
    };
    let result = rehearse_with(&s, &hooks, &mut runner, 60, false).unwrap();
    assert_eq!(result.problems.len(), 1);
    assert!(result.problems[0].contains("delete it yourself"));
    let root = copy_seen.unwrap().parent().unwrap().display().to_string();
    assert!(result.problems[0].contains(&root));
}

#[test]
fn test_a_copy_still_locked_after_the_run_is_a_problem() {
    let Some(s) = Scratch::new() else { return };
    let hooks = Hooks {
        sleep: &|_| {},
        ..Hooks::default()
    };
    let mut runner = |_: &Path, copy: &Path, _: i64, _: bool, _: i64| {
        new_session(copy);
        fs::write(copy.join("lockfile"), b"").unwrap();
        Ok(None)
    };
    let result = rehearse_with(&s, &hooks, &mut runner, 60, false).unwrap();
    assert_eq!(result.problems.len(), 1);
    assert!(result.problems[0].contains("running"));
    assert!(s.work_is_empty());
}

// --- MainTests --------------------------------------------------------------------------------------------------

fn keeps(_: &Path, copy: &Path, _: i64, _: bool, _: i64, _: bool, _: Option<&Path>) -> Result<Option<String>> {
    new_session(copy);
    Ok(None)
}

fn main_of(s: &Scratch, more: &[&str], run: &pr::RunFn) -> (u8, String) {
    let hooks = MainHooks {
        run,
        ..MainHooks::default()
    };
    let browser = s.browser.display().to_string();
    let ud = s.ud.display().to_string();
    let work = s.work.display().to_string();
    let mut argv = args(&["--browser", &browser, "--user-data", &ud, "--work", &work]);
    argv.extend(args(more));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = pr::main_with(&hooks, &argv, &mut out, &mut err);
    (code, text(&out))
}

#[test]
fn test_kept_everything() {
    let Some(s) = Scratch::new() else { return };
    let (code, said) = main_of(&s, &[], &keeps);
    assert_eq!(code, 0, "{said}");
    assert!(said.contains("2 bookmarks, 3 passwords"));
    assert!(said.contains("kept everything"));
    assert!(s.work_is_empty());
}

#[test]
fn test_a_browser_log_outside_the_work_folder_is_refused() {
    let Some(s) = Scratch::new() else { return };
    let elsewhere = s.tmp.path().join("elsewhere.log").display().to_string();
    let (code, said) = main_of(&s, &["--browser-log", &elsewhere], &keeps);
    assert_eq!(code, 2);
    assert!(said.contains("inside the work folder"));
}

#[test]
fn test_a_browser_log_is_deleted_when_the_rehearsal_passes() {
    let Some(s) = Scratch::new() else { return };
    let log = s.work.join("chrome.log");
    let shown = log.display().to_string();
    let logged = log.clone();
    let keeps_and_logs = move |_: &Path, copy: &Path, _: i64, _: bool, _: i64, _: bool, _: Option<&Path>| {
        fs::write(&logged, "a line").unwrap();
        new_session(copy);
        Ok(None)
    };
    let (code, _) = main_of(&s, &["--browser-log", &shown], &keeps_and_logs);
    assert_eq!(code, 0);
    assert!(!log.exists());
}

#[test]
fn test_a_browser_log_is_kept_when_the_rehearsal_fails() {
    let Some(s) = Scratch::new() else { return };
    let log = s.work.join("chrome.log");
    let shown = log.display().to_string();
    let logged = log.clone();
    let loses_and_logs = move |_: &Path, copy: &Path, _: i64, _: bool, _: i64, _: bool, _: Option<&Path>| {
        fs::write(&logged, "a line").unwrap();
        new_session(copy);
        write_bookmarks(copy, 0);
        Ok(None)
    };
    let (code, said) = main_of(&s, &["--browser-log", &shown], &loses_and_logs);
    assert_eq!(code, 1);
    assert!(log.exists());
    assert!(said.contains("kept for a look"));
}

#[test]
fn test_the_snapshot_from_before_can_be_kept() {
    let Some(s) = Scratch::new() else { return };
    let before = s.tmp.path().join("before.json");
    let (code, _) = main_of(&s, &["--before-out", &before.display().to_string()], &keeps);
    assert_eq!(code, 0);
    let kept: Json = thoron_common::pyjson::loads(&fs::read_to_string(&before).unwrap()).unwrap();
    assert_eq!(kept["profiles"]["Default"]["passwords"], 3);
}

#[test]
fn test_a_loss_gives_exit_status_1() {
    let Some(s) = Scratch::new() else { return };
    let loses = |_: &Path, copy: &Path, _: i64, _: bool, _: i64, _: bool, _: Option<&Path>| {
        new_session(copy);
        write_bookmarks(copy, 0);
        Ok(None)
    };
    let (code, said) = main_of(&s, &[], &loses);
    assert_eq!(code, 1);
    assert!(said.contains("bookmarks 2 -> 0"));
    assert!(said.contains("Do not install"));
}

#[test]
fn test_a_refusal_gives_exit_status_2_and_copies_nothing() {
    let Some(s) = Scratch::new() else { return };
    fs::write(s.ud.join("lockfile"), b"").unwrap();
    let (code, said) = main_of(&s, &[], &keeps);
    assert_eq!(code, 2);
    assert!(said.contains("refused"));
    assert!(s.work_is_empty());
}

#[test]
fn test_output_holds_no_address_and_no_secret() {
    let Some(s) = Scratch::new() else { return };
    let (_, said) = main_of(&s, &[], &keeps);
    assert!(!said.contains("example"));
    assert!(!said.contains("a2V5"));
}
