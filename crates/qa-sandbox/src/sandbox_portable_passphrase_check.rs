// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-portable-passphrase-check`: a portable copy locked with a passphrase on this PC, opened
//! on another PC, Windows Sandbox (ROADMAP P4.9, P3.12). Its whole description is [`DOC`], its help.
//!
//! The portable package is made with thoron-release's library (`portable::build`, the code of `thoron-release
//! portable`), where the Python check ran the Python tool as a program. What the script run.ps1 did in the Sandbox
//! at logon is now [`logon`], the command `portable-passphrase-logon` of `thoron-qa-sandbox-inside`, which the check
//! copies in from `--tools`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_common::powershell::{self, Ps};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::portable_passphrase_check::{CookieServer, Session, KEY_FILE, PAGE_URL, PASSPHRASE};
use thoron_qa::process::Process;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb as sandbox_wsb};

use crate::logon::{self, Start, System};
use crate::sandbox_portable_traces::make_package;
use crate::sandbox_thoron_setup_check::NULL_CALL;
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"A portable copy locked with a passphrase on this PC, opened on another PC (ROADMAP P4.9, P3.12). Windows only.

P4.9 is done when its round trip passes: encrypt, move to a "new PC" with a fresh system key store, decrypt.
Windows Sandbox is that PC: a clean Windows with its own machine identity and its own DPAPI keys, gone when it
closes, networking off. The steps:

    here      the portable package of the build is made and unpacked; started through its launcher, a page sets a
              cookie (which the profile key encrypts), Settings gets a home page and startup pages (settings
              Chromium protects with a signature), and chrome://thoron-portable locks the copy with "Remember this
              PC" ticked; the browser is closed as a person closes it
    asked     in the Sandbox the copy asks for its passphrase: this PC's remembered lock does not open there
    cookie    after the passphrase, the cookie is sent to a page in the Sandbox: the profile key opened on the
              new PC
    settings  the home page and the startup pages are still the ones set here, and no settings were reset
    removed   the same copy after its lock was removed here: its values have no key the Sandbox's account opens, so
              the first start there asks whether to start without them; Yes starts it and the next start asks nothing.
              Its home page and startup pages are the ones set here
    never     the same copy from before its lock: no start in the Sandbox asks anything, and its home page and startup
              pages are the ones set here

    thoron-qa-sandbox sandbox-portable-passphrase-check --chrome-bin <release>\Chrome-bin
        --launcher <out>\thoron_launcher.exe --updater <out>\thoron_update.exe --work <scratch>
        [--tools <target>\release]
Exit status 0 only when every step passes.
"#;

/// The home page set here.
pub const HOME: &str = r#"https://example.com/thoron-home"#;
/// The startup pages set here.
pub const STARTUP: [&str; 2] = [
    r#"https://example.com/thoron-start-1"#,
    r#"https://example.com/thoron-start-2"#,
];
/// The port of the page in the Sandbox that shows the cookie it gets.
pub const SANDBOX_PORT: u16 = 8123;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "portable-passphrase-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program copied into the Sandbox from `--tools`, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The unlock window's passphrase field, and its OK button.
pub const PASSPHRASE_FIELD: i32 = 102;
pub const IDOK: i32 = 1;
/// The Yes button of the question a start asks about a missing key file.
pub const IDYES: i32 = 6;
/// The User Data folders that go into the Sandbox beside the locked copy: that copy once its lock was removed here,
/// and as it was before the lock; with whether its first start there has to ask about the missing key file.
pub const MOVED: [(&str, bool); 2] = [("removed", true), ("never", false)];

/// `portable-passphrase-logon`, what the Sandbox runs at logon (run.ps1 was): the portable copy put into
/// Documents and started; its unlock window (when it asks) given the passphrase; once it runs, a page of the
/// Sandbox opened in it to see the cookie it sends; the profile's settings files copied out. Each step is saved as
/// `reached` in out\results.json; a step that threw in the script ends the steps with its message as `error`;
/// then the PC is shut down. Under any other account than the Sandbox's it stops at once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    system.sleep(2000);
    // `shutdown.exe /s /t 0`, a line of the script: one that does not start was an error it wrote
    if let Err(e) = system.run_quiet("shutdown.exe", &["/s", "/t", "0"]) {
        eprintln!("{}", logon::not_run("shutdown.exe", &e));
    }
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
}

/// The script's `Trace`: the step reached, saved.
fn trace(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
}

/// What the check wrote into in\expect.json, as the script used it: `$settings.passphrase` and `$settings.port`
/// in a text. An empty file or none gave `$settings = $null` (measured: ConvertFrom-Json wrote an error and went
/// on), so both are "". Err: a file that is not JSON (Python's json words, where ConvertFrom-Json threw
/// JavaScriptSerializer's; the check writes it with json.dumps, so it always is JSON).
pub fn expected(system: &dyn System, path: &str) -> std::result::Result<(String, String), String> {
    let text = logon::read_text(system, path).unwrap_or_default();
    if text.is_empty() {
        return Ok((String::new(), String::new()));
    }
    let value = powershell::convert_from_json(&text)?;
    // as PowerShell puts each into a text
    let text_of = |key: &str| value.get(key).map(Ps::text).unwrap_or_default();
    Ok((text_of("passphrase"), text_of("port")))
}

/// `[uri]::EscapeDataString(<text>)` in Windows PowerShell 5.1 (measured): every byte of its UTF-8 as `%XX`
/// but letters, digits and `-_.!~*'()`.
pub fn escape_data_string(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps) -> std::result::Result<(), String> {
    let input = logon::inside_path(&["in"]);
    let out = logon::inside_path(&["out"]);
    let (passphrase, page_port) = expected(system, &logon::join(&input, "expect.json"))?;
    let documents = system.special_folder("MyDocuments");
    if documents.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let copy = logon::join(&documents, "ThoronPortable");
    trace(system, r, "copy");
    let source = logon::join(&input, "ThoronPortable");
    if let Err(e) = system.copy_tree(&source, &copy) {
        match e.kind() {
            io::ErrorKind::NotFound => eprintln!("Copy-Item : Cannot find path '{source}' because it does not exist."),
            _ => eprintln!("Copy-Item : {}", logon::system_message(&e)),
        }
    }
    let data = logon::join(&copy, "User Data");
    let port_file = logon::join(&data, "DevToolsActivePort");
    // a port file left by the start on the other PC says nothing about this one
    system.remove_file(&port_file);
    // a page here that writes down the cookies it gets (on a port it can use)
    let cookie_file = logon::join(&out, "cookie.txt");
    if let Ok(port) = page_port.parse::<u16>() {
        system.record_cookies(port, &cookie_file);
    }
    system.sleep(3000);
    trace(system, r, "start");
    let window = start_copy(system, &copy, &port_file, PASSPHRASE_FIELD)?;
    r.set("asked", Ps::Bool(window.is_some()));
    if let Some(window) = window {
        trace(system, r, "unlock");
        system.set_item_text(window, PASSPHRASE_FIELD, &passphrase);
        system.press(window, IDOK);
    }
    let started = wait_started(system, &port_file);
    r.set("started", Ps::Bool(started));
    if started {
        trace(system, r, "cookie");
        system.sleep(3000);
        // (Get-Content <file> | Select-Object -First 1).Trim(): no line is a method called on $null
        let first = logon::read_text_default(system, &port_file)
            .and_then(|text| logon::lines_of(&text).into_iter().next())
            .ok_or(NULL_CALL)?;
        let port = first.trim();
        let page = escape_data_string(&format!("http://127.0.0.1:{page_port}/get"));
        // Invoke-WebRequest's own time limit: 100 s
        system.http_put(&format!("http://127.0.0.1:{port}/json/new?{page}"), 100.0)?;
        let end = system.now_ms() + 30_000;
        while !system.exists(&cookie_file) && system.now_ms() < end {
            system.sleep(500);
        }
        let cookie = if system.exists(&cookie_file) {
            // Get-Content -Raw of an empty file is $null, and .Trim() of it threw
            match logon::read_text(system, &cookie_file) {
                Some(text) if !text.is_empty() => text.trim().to_string(),
                _ => return Err(NULL_CALL.into()),
            }
        } else {
            String::new()
        };
        r.set("cookie", Ps::Str(cookie));
        trace(system, r, "settings");
        // the profile writes its settings a few seconds after a change (a reset is one)
        system.sleep(20_000);
        save_settings(system, &data, &out);
    }
    system.kill_named("thoron");
    system.stop_pages();
    for (name, _) in MOVED {
        let source = logon::join(&input, name);
        if !system.exists(&source) {
            continue;
        }
        trace(system, r, name);
        system.sleep(3000);
        system.remove_tree(&data);
        if system.exists(&data) {
            return Err(format!("{name}: the profile before it could not be removed"));
        }
        system
            .copy_tree(&source, &data)
            .map_err(|e| logon::system_message(&e))?;
        for start in ["first", "second"] {
            system.remove_file(&port_file);
            let question = start_copy(system, &copy, &port_file, IDYES)?;
            if let Some(question) = question {
                system.press(question, IDYES);
            }
            r.set(format!("{name}_{start}_asked"), Ps::Bool(question.is_some()));
            let started = wait_started(system, &port_file);
            r.set(format!("{name}_{start}_started"), Ps::Bool(started));
            // Local State is written a few seconds after a change (the new key is one)
            system.sleep(20_000);
            system.kill_named("thoron");
            system.sleep(3000);
            if start == "first" {
                save_settings(system, &data, &logon::join(&out, name));
            }
            if !started {
                // the next start would only wait as long again, and the run has a time limit
                break;
            }
        }
    }
    Ok(())
}

/// The profile's two settings files, copied to the folder `to`, which is there.
fn save_settings(system: &dyn System, data: &str, to: &str) {
    for name in ["Preferences", "Secure Preferences"] {
        let file = logon::join(data, &format!(r"Default\{name}"));
        if system.exists(&file) {
            let to = logon::join(to, &format!("{}.json", name.replace(' ', "-")));
            if let Err(e) = system.copy(&file, &to) {
                eprintln!("Copy-Item : {}", logon::system_message(&e));
            }
        }
    }
}

/// The copy started through its launcher, and its window that has control `item` once it shows one; None when the
/// browser runs without one, or neither came in 90 s. Err: what threw.
fn start_copy(
    system: &dyn System,
    copy: &str,
    port_file: &str,
    item: i32,
) -> std::result::Result<Option<isize>, String> {
    let args = [
        "--headless=new",
        "--no-first-run",
        "--no-default-browser-check",
        "--remote-debugging-address=127.0.0.1",
        "--remote-debugging-port=0",
        "about:blank",
    ]
    .map(String::from);
    system
        .start(&logon::join(copy, "Thoron.exe"), &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let mut window = None;
    let end = system.now_ms() + 90_000;
    while window.is_none() && system.now_ms() < end && !system.exists(port_file) {
        let pids = system.pids("thoron");
        if !pids.is_empty() {
            window = system.find_dialog_with(&pids, item);
        }
        system.sleep(300);
    }
    Ok(window)
}

/// Whether the browser runs (its port file is there), waited for up to 90 s.
fn wait_started(system: &dyn System, port_file: &str) -> bool {
    let end = system.now_ms() + 90_000;
    while !system.exists(port_file) && system.now_ms() < end {
        system.sleep(500);
    }
    system.exists(port_file)
}

const SET_PREF: &str = r#"new Promise((ok) => chrome.settingsPrivate.setPref({name}, {value}, '', () => ok(1)))"#;

/// A text as `json.dumps` writes it.
fn dumps(value: Value) -> String {
    py::dumps(&value)
}

/// The last `n` characters of a text (`text[-n:]`).
fn last(text: &str, n: usize) -> String {
    crate::sandbox_portable_traces::tail(text, n)
}

/// The unpacked package started through its launcher.
fn start_here(package: &Path) -> Result<Session> {
    let user_data = package.join("User Data");
    let _ = fs::remove_file(user_data.join("DevToolsActivePort"));
    let proc = Process::spawn(
        Command::new(package.join("Thoron.exe"))
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0",
                "about:blank",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )?;
    Session::new(proc, &user_data)
}

/// The copy closed, and its browser gone: the launcher ends before the browser does, which holds `lockfile` in the
/// profile until its own end. A copy of the profile made earlier misses files that go away meanwhile.
fn close_here(session: &mut Session, package: &Path) -> Result<()> {
    session.close()?;
    let lockfile = package.join("User Data").join("lockfile");
    let end = py::monotonic() + 60.0;
    while lockfile.exists() {
        if py::monotonic() >= end {
            return Err(Error::Runtime("the browser of the copy did not end in 60 s".into()));
        }
        py::sleep(0.3);
    }
    Ok(())
}

/// Waits up to 60 s for `expression` to be `true` in the page (a script that throws on a page not drawn yet is no
/// answer).
fn wait_true(session: &mut Session, expression: &str) -> Result<()> {
    let end = py::monotonic() + 60.0;
    while py::monotonic() < end {
        if matches!(session.run(expression), Ok(Value::Bool(true))) {
            return Ok(());
        }
        py::sleep(0.3);
    }
    Err(Error::Runtime(format!("the page did not get to: {expression}")))
}

/// The copy's lock page, once its script shows whether the copy is locked: what is typed or pressed before that is
/// lost.
fn lock_page(session: &mut Session) -> Result<()> {
    session.go(PAGE_URL, 0.0)?;
    wait_true(
        session,
        "document.readyState === 'complete' && (!document.getElementById('unlocked').hidden || \
         !document.getElementById('locked').hidden)",
    )
}

/// The lock of the copy, which this PC opens by itself, removed on its page after a start that moved its values to
/// the lock's key; closed. Its problems.
pub fn remove_here(package: &Path) -> Result<Vec<String>> {
    let mut session = start_here(package)?;
    let mut steps = || -> Result<Value> {
        lock_page(&mut session)?;
        session.page(&format!(
            "document.getElementById('check-pass').value = {};
                         document.getElementById('remove').click();",
            dumps(json!(PASSPHRASE))
        ))?;
        session.wait_text("message", "removed", 90.0)
    };
    let done = steps();
    let closed = close_here(&mut session, package);
    let said = done?;
    closed?;
    let mut problems = Vec::new();
    if !py::in_of("removed", &said)? {
        problems.push(format!("removed: the page said {}", py::repr(&said)));
    }
    if package.join("User Data").join(KEY_FILE).exists() {
        problems.push("removed: the key file is still there".into());
    }
    Ok(problems)
}

/// Starts the unpacked package through its launcher, sets the cookie and the settings, keeps its User Data as it is
/// before the lock in `never_locked`, locks the copy with "Remember this PC", and closes it. Returns its problems
/// and the cookie's value.
pub fn lock_here(package: &Path, cookies: &CookieServer, never_locked: &Path) -> Result<(Vec<String>, String)> {
    let user_data = package.join("User Data");
    let mut problems = Vec::new();
    let mut session = start_here(package)?;
    let mut steps = || -> Result<()> {
        session.body(&cookies.url("/set"))?;
        session.go("chrome://settings/", 4.0)?;
        let prefs = [
            ("homepage", json!(HOME)),
            ("homepage_is_newtabpage", json!(false)),
            ("browser.show_home_button", json!(true)),
            ("session.restore_on_startup", json!(4)),
            ("session.startup_urls", json!(STARTUP)),
        ];
        for (name, value) in prefs {
            session.run(
                &SET_PREF
                    .replace("{name}", &dumps(json!(name)))
                    .replace("{value}", &dumps(value)),
            )?;
        }
        Ok(())
    };
    let done = steps();
    let closed = close_here(&mut session, package);
    done?;
    closed?;
    copytree_ignoring(&user_data, never_locked, &["DevToolsActivePort"])?;
    let mut session = start_here(package)?;
    let mut steps = || -> Result<()> {
        lock_page(&mut session)?;
        let passphrase = dumps(json!(PASSPHRASE));
        session.page(&format!(
            "document.getElementById('pass').value = {passphrase};
                         document.getElementById('repeat').value = {passphrase};
                         document.getElementById('with-recovery').checked = true;
                         document.getElementById('remember').checked = true;
                         document.getElementById('next').click();"
        ))?;
        wait_true(
            &mut session,
            "document.getElementById('recovery-key').textContent.trim() !== ''",
        )?;
        let recovery = session.run("document.getElementById('recovery-key').textContent")?;
        let recovery = if py::truthy(&recovery) {
            py::str(&recovery)
        } else {
            String::new()
        };
        session.page(&format!(
            "document.getElementById('last-group').value = {};
                         document.getElementById('lock').click();",
            dumps(json!(last(&recovery, 4)))
        ))?;
        let said = session.wait_text("message", "locked with your passphrase", 90.0)?;
        // `"locked" not in said`, `{said!r}`: Python's in and repr on what the page gave
        if !py::in_of("locked", &said)? {
            problems.push(format!("here: the page said {}", py::repr(&said)));
        }
        Ok(())
    };
    let done = steps();
    // finally: the browser closed; an error there is the one Python raises
    let closed = close_here(&mut session, package);
    done?;
    closed?;
    if !user_data.join(KEY_FILE).is_file() {
        problems.push("here: no key file".into());
    }
    Ok((problems, cookies.value.clone()))
}

/// `(object or {}).get(key)`, with Python's get on what the profile saved.
fn field<'a>(object: Option<&'a Value>, key: &str) -> Result<Option<&'a Value>> {
    match object {
        Some(o) if py::truthy(o) => py::get_of(o, key),
        _ => Ok(None),
    }
}

/// What is wrong with the two starts of the copy `name` in the Sandbox: the first has to ask about the missing key
/// file when `asks`, the second never, and both have to start the browser.
pub fn moved_problems(found: &Map, name: &str, asks: bool) -> Vec<String> {
    let mut problems = Vec::new();
    for (start, expected) in [("first", asks), ("second", false)] {
        let asked = found.get(&format!("{name}_{start}_asked"));
        if asked.is_none() {
            problems.push(format!("{name}: the {start} start was not made"));
            continue;
        }
        if asked != Some(&json!(expected)) {
            let word = if expected { "did not ask" } else { "asked" };
            problems.push(format!(
                "{name}: the {start} start {word} about the key file ({})",
                py::repr_of(asked)
            ));
        }
        if found.get(&format!("{name}_{start}_started")) != Some(&json!(true)) {
            problems.push(format!("{name}: the {start} start did not get to the browser"));
        }
    }
    problems
}

/// The home page and startup pages set here are still there in the Sandbox, and nothing was reset.
pub fn settings_problems(out: &Path) -> Result<Vec<String>> {
    let mut merged: Map = Map::new();
    for name in ["Preferences.json", "Secure-Preferences.json"] {
        let path = out.join(name);
        if !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path)?;
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        let text = String::from_utf8(body.to_vec()).map_err(|e| thoron_qa::Error::Value(e.to_string()))?;
        // `data.items()`: a file that is no dict has none
        let loaded = py::loads(&files::universal_newlines(&text))?;
        if !loaded.is_object() {
            return Err(thoron_qa::Error::Attribute(format!(
                "'{}' object has no attribute 'items'",
                loaded.type_name()
            )));
        }
        let data = loaded.into_object().unwrap_or_default();
        for (key, value) in data {
            match merged.get_mut(&key) {
                Some(old) if old.is_object() && value.is_object() => {
                    // {**merged[key], **value}
                    if let (Some(old), Some(value)) = (old.as_object_mut(), value.into_object()) {
                        for (k, v) in value {
                            old.insert(k, v);
                        }
                    }
                }
                None => {
                    merged.insert(key, value);
                }
                // setdefault: the first file's value stays
                Some(_) => {}
            }
        }
    }
    if merged.is_empty() {
        return Ok(vec![
            "settings: the profile's settings were not saved in the Sandbox".into()
        ]);
    }
    let mut problems = Vec::new();
    if !py::eq_of(merged.get("homepage"), &json!(HOME)) {
        problems.push(format!(
            "settings: the home page is {}, not the one set",
            py::repr_of(merged.get("homepage"))
        ));
    }
    let urls = field(merged.get("session"), "startup_urls")?;
    if !py::eq_of(urls, &json!(STARTUP)) {
        problems.push(format!("settings: the startup pages are {}", py::repr_of(urls)));
    }
    if py::truthy_of(field(merged.get("prefs"), "preference_reset_time")?) {
        problems.push("settings: Thoron reset protected settings on the new PC".into());
    }
    Ok(problems)
}

/// `shutil.copytree(source, dest, ignore=shutil.ignore_patterns(*ignore))`: a new folder with the same files and
/// folders (links followed), without the names `ignore` lists, at any depth (without regard to case on Windows).
pub fn copytree_ignoring(source: &Path, dest: &Path, ignore: &[&str]) -> Result<()> {
    let left_out = |n: &str| {
        ignore.iter().any(|name| {
            if cfg!(windows) {
                n.eq_ignore_ascii_case(name)
            } else {
                n == *name
            }
        })
    };
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if left_out(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if fs::metadata(&from)?.is_dir() {
            copytree_ignoring(&from, &to, ignore)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    let times = fs::FileTimes::new().set_modified(fs::metadata(source)?.modified()?);
    // copystat of a folder; a system that cannot set a folder's times keeps the copy as it is
    let _ = fs::File::open(dest).and_then(|f| f.set_times(times));
    Ok(())
}

/// The whole check: the copy locked here, then opened in the Sandbox (with the program inside from `tools`, under
/// in\tools). Each step's verdict printed as it is known; the problems.
pub fn run(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    tools: &Path,
    timeout: f64,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("in"))?;
    fs::create_dir(work.join("out"))?;
    for (name, _) in MOVED {
        fs::create_dir(work.join("out").join(name))?;
    }
    if let Err(why) = make_package(chrome_bin, launcher, updater, &work.join("dist"), false) {
        return Ok(vec![why]);
    }
    let package = work.join("dist").join("ThoronPortable");
    let mut cookies = CookieServer::start()?;
    let locked = lock_here(&package, &cookies, &work.join("in").join("never"));
    cookies.close();
    let (mut problems, value) = locked?;
    let _ = writeln!(
        out,
        "{}  here: locked with this PC remembered",
        if problems.is_empty() { "PASS" } else { "FAIL" }
    );
    if !problems.is_empty() {
        return Ok(problems);
    }
    copytree_ignoring(
        &package,
        &work.join("in").join("ThoronPortable"),
        &["DevToolsActivePort"],
    )?;
    problems.extend(remove_here(&package)?);
    if !problems.is_empty() {
        return Ok(problems);
    }
    copytree_ignoring(
        &package.join("User Data"),
        &work.join("in").join("removed"),
        &["DevToolsActivePort"],
    )?;
    fs::write(
        work.join("in").join("expect.json"),
        dumps(json!({"passphrase": PASSPHRASE, "port": SANDBOX_PORT})),
    )?;
    fs::create_dir_all(work.join("in").join("tools"))?;
    for (name, _) in PROGRAMS {
        let file = format!("{name}.exe");
        files::copy2(&tools.join(&file), &work.join("in").join("tools").join(&file))?;
    }
    let config = work.join("thoron-portable-passphrase.wsb");
    fs::write(&config, wsb(work))?;
    shared::start(&config)?;
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    if !py::truthy_of(found.get("done")) {
        let reached = found.get("reached").map(py::str).unwrap_or_else(|| "nothing".into());
        return Ok(vec![format!(
            "the Sandbox run did not end; it got as far as: {reached}"
        )]);
    }
    if py::truthy_of(found.get("error")) {
        return Ok(vec![format!(
            "the Sandbox run failed: {}",
            py::str_of(found.get("error"))
        )]);
    }
    let cookie = found
        .get("cookie")
        .filter(|c| py::truthy(c))
        .map(py::str)
        .unwrap_or_default();
    let steps = [
        (
            "asked",
            if py::truthy_of(found.get("asked")) {
                Vec::new()
            } else {
                vec!["asked: the copy opened on the new PC without its passphrase".to_string()]
            },
        ),
        (
            "cookie",
            if cookie.contains(&format!("thoronportable={value}")) {
                Vec::new()
            } else {
                vec![format!("cookie: the new PC sent {}", py::repr_of(found.get("cookie")))]
            },
        ),
        ("settings", settings_problems(&work.join("out"))?),
    ];
    let mut steps = Vec::from(steps);
    for (name, asks) in MOVED {
        let mut of_copy = moved_problems(&found, name, asks);
        of_copy.extend(
            settings_problems(&work.join("out").join(name))?
                .into_iter()
                .map(|problem| format!("{name}: {problem}")),
        );
        steps.push((name, of_copy));
    }
    for (name, found_problems) in steps {
        let _ = writeln!(
            out,
            "{}  {name}",
            if found_problems.is_empty() { "PASS" } else { "FAIL" }
        );
        problems.extend(found_problems);
    }
    Ok(problems)
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-portable-passphrase-check";
    let help = DOC;
    let a = match shared::parse(command, help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let tools = shared::tools_folder(&a);
    if let Err(stop) = shared::check_tools(&tools, &PROGRAMS) {
        return stop.exit(err);
    }
    let problems = match run(
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work"),
        &tools,
        a.float("--timeout").unwrap_or(900.0),
        out,
    ) {
        Ok(problems) => problems,
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            return 1;
        }
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "SANDBOX PORTABLE PASSPHRASE: PASSED");
        0
    } else {
        let _ = writeln!(
            out,
            "SANDBOX PORTABLE PASSPHRASE: FAILED ({} problem(s))",
            problems.len()
        );
        1
    }
}
