// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_check.txt")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check as site;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, http, py};

use crate::util;
use crate::winsys::{self, Started};
use thoron_release::portable as po;

/// A plain setting of the profile, 16 until someone changes it.
pub const SETTING: &str = "webkit.webprefs.default_font_size";
pub const DEFAULT: i64 = 16;
pub const OFFLINE: &str = "MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";
pub const ARGUMENTS: [&str; 8] = [
    "--headless=new",
    "--no-first-run",
    "--disable-background-networking",
    "--disable-component-update",
    "\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"",
    "--remote-debugging-address=127.0.0.1",
    "--remote-debugging-port=0",
    "about:blank",
];
/// Under the current user: where the browser engine keeps a few values.
pub const REAL_KEY: &str = "Software\\Thoron";
pub const LAUNCHER_S: f64 = 30.0;
/// What the launcher's exit status means (components/thoron_update/launcher).
pub const LAUNCHER_EXITS: [(i64, &str); 3] = [
    (2, "no browser in the package"),
    (3, "this processor cannot run the package's variant"),
    (4, "the start failed, or the profile folder could not be made"),
];
/// In the scratch folder: the launcher's message, instead of a window.
pub const SAID: &str = "launcher-said.txt";
/// What chrome://version must have filled in before it is read.
pub const NEEDED: [&str; 2] = ["executable_path", "profile_path"];
pub const VERSION_JS: &str = "JSON.stringify(Object.fromEntries(['executable_path', 'profile_path', 'command_line'].map((id) => [id, ((document.getElementById(id) || {}).textContent || '').trim()])))";
pub const READY_JS: &str = "typeof chrome !== 'undefined' && !!chrome.settingsPrivate";
pub const GET_JS: &str =
    "new Promise((done) => chrome.settingsPrivate.getPref('webkit.webprefs.default_font_size', (pref) => done(pref ? pref.value : null)))";

/// `SET_JS % value`.
pub fn set_js(value: i64) -> String {
    format!(
        "new Promise((done) => chrome.settingsPrivate.setPref('{SETTING}', {value}, '', (ok) => done(ok === true)))"
    )
}

pub fn supported() -> bool {
    cfg!(windows)
}

/// A folder a package is tried in, and moved to.
#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub name: &'static str,
    pub first: String,
    pub second: String,
    pub value: i64,
}

/// The folders a package is tried in, and moved to. Built from code points, so this file stays ASCII.
pub fn cases() -> Vec<Case> {
    let latin = "Caf\u{e9} \u{dc}bung";
    let cyrillic = "\u{41f}\u{440}\u{438}\u{43c}\u{435}\u{440}";
    let cjk = "\u{4f8b}\u{3048} \u{30c6}\u{30b9}\u{30c8} \u{d55c}\u{ae00}";
    vec![
        Case {
            name: "spaces",
            first: "a folder  with spaces".into(),
            second: "another place".into(),
            value: 17,
        },
        Case {
            name: "scripts",
            first: format!("{latin} {cyrillic} {cjk}"),
            second: format!("{cjk} {cyrillic}"),
            value: 19,
        },
        Case {
            name: "signs",
            first: "R&D 100% (new)! a^b %TEMP%".into(),
            second: "50% & more! it's (2) %OS%".into(),
            value: 21,
        },
    ]
}

pub const CASE_NAMES: [&str; 3] = ["spaces", "scripts", "signs"];

/// What a double click on the launcher runs, with the arguments this check needs passed through it.
pub fn start_line(package: &Path) -> String {
    format!("\"{}\" {}", package.join(po::LAUNCHER).display(), ARGUMENTS.join(" "))
}

/// The browser the launcher starts: the one in the version folder `Application\current` names.
pub fn program(package: &Path, version: &str) -> PathBuf {
    package.join(po::BROWSER_DIR).join(version).join(po::PROGRAM)
}

pub fn same(found: Option<&str>, want: &Path) -> bool {
    match found {
        Some(text) if !text.is_empty() => {
            util::normcase(&util::normpath(py::strip(text))) == util::normcase(&want.to_string_lossy())
        }
        _ => false,
    }
}

/// What one start saw (`found` of the Python check): a field it did not get is None.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub error: Option<String>,
    /// The launcher's exit status; None when it had not ended in time.
    pub launcher: Option<i64>,
    pub launcher_s: Option<f64>,
    pub said: Option<String>,
    pub port_file: bool,
    pub process: Option<String>,
    pub executable_path: Option<String>,
    pub profile_path: Option<String>,
    pub command_line: Option<String>,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub left: i64,
    pub local_state: bool,
    pub preferences: bool,
    pub saved: Option<Value>,
    pub key: Option<String>,
}

impl Found {
    /// What a field holds as `str(found.get(key))`.
    pub fn shown(value: &Option<Value>) -> String {
        py::str_of(value.as_ref())
    }

    fn apply(&mut self, facts: DiskFacts) {
        self.local_state = facts.local_state;
        self.preferences = facts.preferences;
        self.saved = facts.saved;
        self.key = Some(facts.key);
    }
}

/// `f"{found.get('launcher_s')}"`.
pub fn seconds_shown(seconds: Option<f64>) -> String {
    seconds.map_or("None".into(), py::float_repr)
}

/// What one start got wrong. `real`: the folder a drive letter stands for, when `package` is its root.
pub fn start_problems(package: &Path, version: &str, found: &Found, real: Option<&Path>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(error) = &found.error {
        out.push(format!("the run failed: {error}"));
    }
    match found.launcher {
        None => out.push(format!(
            "the launcher had not ended after {} s: it waits for the browser",
            py::num(LAUNCHER_S)
        )),
        Some(0) => {}
        Some(code) => {
            let meaning = LAUNCHER_EXITS
                .iter()
                .find(|(c, _)| *c == code)
                .map_or("an exit status it does not give", |(_, m)| m);
            let said = match &found.said {
                Some(said) if !said.is_empty() => format!(", and said: {said}"),
                _ => String::new(),
            };
            out.push(format!("the launcher ended with {code} ({meaning}){said}"));
        }
    }
    let mut homes = vec![package.to_path_buf()];
    homes.extend(real.map(Path::to_path_buf));
    for (value, who) in [(&found.executable_path, "the browser"), (&found.process, "Windows")] {
        if !homes.iter().any(|home| same(value.as_deref(), &program(home, version))) {
            out.push(format!("{who} names a program that is not the one in the folder"));
        }
    }
    if !same(
        found.profile_path.as_deref(),
        &package.join(po::PROFILE_DIR).join("Default"),
    ) {
        out.push("the browser says its profile is not the one in the folder".into());
    }
    if !found.command_line.as_deref().unwrap_or("").contains(OFFLINE) {
        out.push("an argument with spaces did not reach the browser whole".into());
    }
    for (there, what) in [
        (found.port_file, "the DevTools port file"),
        (found.local_state, "Local State"),
        (found.preferences, "Default\\Preferences"),
    ] {
        if !there {
            out.push(format!("{what} is not in the folder's profile"));
        }
    }
    if found.left != 0 {
        out.push(format!(
            "{} browser process(es) did not end and had to be stopped",
            found.left
        ));
    }
    out
}

/// `before`: what the setting must be at the start; `change`: what this start sets it to, if anything.
pub fn setting_problems(found: &Found, before: i64, change: Option<i64>) -> Vec<String> {
    let mut out = Vec::new();
    if !py::eq_of(found.before.as_ref(), &json!(before)) {
        out.push(format!(
            "the setting is {} at the start, not {before}",
            Found::shown(&found.before)
        ));
    }
    if let Some(change) = change {
        if !py::eq_of(found.after.as_ref(), &json!(change)) {
            out.push(format!(
                "the setting is {} after the change, not {change}",
                Found::shown(&found.after)
            ));
        }
    }
    let want = change.unwrap_or(before);
    if !py::eq_of(found.saved.as_ref(), &json!(want)) {
        out.push(format!(
            "the profile on the disk holds {} after the exit, not {want}",
            Found::shown(&found.saved)
        ));
    }
    out
}

fn sorted(names: &[String]) -> Vec<String> {
    let mut out = names.to_vec();
    out.sort();
    out
}

/// What a start may add to the browser's own folder: the updater's record of starts and its log, which a portable
/// copy keeps beside its versions (components/thoron_update: start_guard.h, update_log.h).
pub const UPDATER_FILES: [&str; 2] = ["Update/start-guard", "Update/update.log"];

/// Names only: the package's top, its parent folder, the working directory, the browser's own folder (which may gain
/// [`UPDATER_FILES`] and nothing else).
pub fn folder_problems(
    package: &[String],
    beside: &[String],
    working: &[String],
    browser_before: &[String],
    browser_after: &[String],
) -> Vec<String> {
    let mut out = Vec::new();
    let extra = package
        .iter()
        .any(|n| !po::TOP.contains(&n.as_str()) && n != po::PROFILE_DIR);
    if extra || !package.iter().any(|n| n == po::PROFILE_DIR) {
        out.push(format!("the package's folder holds {}", util::list(&sorted(package))));
    }
    if beside.len() != 1 {
        out.push(format!("beside the package: {}", util::list(&sorted(beside))));
    }
    if !working.is_empty() {
        out.push(format!("in the working directory: {}", util::list(&sorted(working))));
    }
    let known = |n: &&String| !browser_before.contains(n) && UPDATER_FILES.contains(&n.as_str());
    let browser_after: Vec<String> = browser_after.iter().filter(|n| !known(n)).cloned().collect();
    if browser_before != browser_after {
        let mut changed: Vec<String> = browser_before
            .iter()
            .filter(|n| !browser_after.contains(n))
            .chain(browser_after.iter().filter(|n| !browser_before.contains(n)))
            .cloned()
            .collect();
        changed.sort();
        changed.dedup();
        changed.truncate(5);
        out.push(format!("the browser's own folder changed: {}", util::list(&changed)));
    }
    out
}

/// The names in each of the PC's own folders, under a label (None when the folder is not there).
pub type Names = Vec<(String, Option<Vec<String>>)>;

fn lookup<'a>(names: &'a Names, label: &str) -> Option<&'a Vec<String>> {
    names.iter().find(|(l, _)| l == label).and_then(|(_, n)| n.as_ref())
}

/// New names in the PC's own folders (folder -> names, or None when the folder is not there).
pub fn host_problems(before: &Names, after: &Names) -> Vec<String> {
    let mut out = Vec::new();
    for (folder, names) in after {
        let had = lookup(before, folder);
        let mut new: Vec<String> = names
            .iter()
            .flatten()
            .filter(|n| !had.is_some_and(|h| h.contains(n)))
            .cloned()
            .collect();
        new.sort();
        new.dedup();
        if names.is_some() && had.is_none() {
            out.push(format!("{folder} was made"));
        } else if !new.is_empty() {
            out.push(format!("new in {folder}: {}", util::list(&new)));
        }
    }
    out
}

/// Keys below the registry key (name -> time of its last write), in the order they were read.
pub type Keys = Vec<(String, i64)>;

fn key_time(keys: &Keys, name: &str) -> Option<i64> {
    keys.iter().find(|(k, _)| k == name).map(|(_, t)| *t)
}

/// Keys (name -> time of the last write) made or written between two looks; names and times only.
pub fn registry_report(before: Option<&Keys>, after: Option<&Keys>) -> String {
    let Some(after) = after else {
        return "no key".into();
    };
    let Some(before) = before else {
        let mut made: Vec<String> = after.iter().map(|(k, _)| k.clone()).filter(|k| !k.is_empty()).collect();
        made.sort();
        return format!("the key was made, with {}", util::list(&made));
    };
    let mut new: Vec<String> = after
        .iter()
        .filter(|(k, _)| key_time(before, k).is_none())
        .map(|(k, _)| k.clone())
        .collect();
    new.sort();
    let mut written: Vec<String> = after
        .iter()
        .filter(|(k, t)| key_time(before, k).is_some_and(|was| was != *t))
        .map(|(k, _)| {
            if k.is_empty() {
                "(the key itself)".to_string()
            } else {
                k.clone()
            }
        })
        .collect();
    written.sort();
    let shown = |list: &[String]| {
        if list.is_empty() {
            "none".to_string()
        } else {
            util::list(list)
        }
    };
    format!(
        "new keys: {}; written during the runs: {}",
        shown(&new),
        shown(&written)
    )
}

/// Names with their numbers replaced, counted: what kinds of entries a folder holds.
pub fn masked(names: &[String]) -> Vec<(String, i64)> {
    let digits = regex::Regex::new(r"\d+").expect("a fixed pattern");
    let mut out: Vec<(String, i64)> = Vec::new();
    for name in names {
        let kind = digits.replace_all(name, "#").into_owned();
        match out.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => out.push((kind, 1)),
        }
    }
    out.sort();
    out
}

/// `repr()` of what `masked` gives: `{'a.tmp': 1}`.
pub fn masked_repr(kinds: &[(String, i64)]) -> String {
    let mut map = Map::new();
    for (k, n) in kinds {
        map.insert(k.as_str().into(), json!(n));
    }
    py::repr(&Value::Map(map))
}

/// How a profile keeps its key for passwords and cookies: the kind only, never the key.
pub fn key_kind(local_state: &Value) -> Result<String> {
    // `(local_state.get("os_crypt") or {}).get("encrypted_key")`, with Python's get
    let crypt = py::or_else(
        py::get_of(local_state, "os_crypt")?.cloned().unwrap_or(Value::Null),
        json!({}),
    );
    let raw = match py::get_of(&crypt, "encrypted_key")? {
        Some(v) if py::truthy(v) => v.clone(),
        _ => return Ok("no key".into()),
    };
    // `base64.b64decode(raw)`: a text of ASCII only (ValueError otherwise), and nothing but a text
    let raw = match &raw {
        Value::Str(text) => text.to_string(),
        other => {
            return Err(Error::Type(format!(
                "argument should be a bytes-like object or ASCII string, not '{}'",
                other.type_name()
            )))
        }
    };
    if !raw.is_ascii() {
        return Ok("unreadable".into());
    }
    Ok(match util::b64decode(&raw) {
        Err(_) => "unreadable".into(),
        Ok(bytes) if bytes.starts_with(b"DPAPI") => "the Windows account (DPAPI)".into(),
        Ok(_) => "another kind".into(),
    })
}

/// The settings in parsed settings whose text, or whose own name, holds `needle`: a folder the package was
/// moved away from. A setting is told by its dotted name, never by what it holds.
pub fn where_named(node: &Value, needle: &str, at: &str) -> Vec<String> {
    enum Step<'a> {
        Visit(&'a Value, String),
        Found(String),
    }
    let folded = util::casefold(needle);
    let mut out = Vec::new();
    // depth first, in order, through a list of its own so that no nesting can use up the stack
    let mut todo = vec![Step::Visit(node, at.to_string())];
    while let Some(step) = todo.pop() {
        let (node, at) = match step {
            Step::Found(place) => {
                out.push(place);
                continue;
            }
            Step::Visit(node, at) => (node, at),
        };
        match node {
            Value::Map(map) => {
                for (key, value) in map.iter().rev() {
                    let deeper = if at.is_empty() {
                        key.to_string()
                    } else {
                        format!("{at}.{key}")
                    };
                    todo.push(Step::Visit(value, deeper));
                    if util::casefold(&key.to_string_lossy()).contains(&folded) {
                        todo.push(Step::Found(if at.is_empty() {
                            "(a name)".to_string()
                        } else {
                            format!("{at} (a name in it)")
                        }));
                    }
                }
            }
            Value::List(items) => todo.extend(items.iter().rev().map(|v| Step::Visit(v, at.clone()))),
            Value::Str(text) if util::casefold(&text.to_string_lossy()).contains(&folded) => out.push(at),
            _ => {}
        }
    }
    out
}

fn read_json(path: &Path) -> Result<Value> {
    let text = files::read_text(path)?;
    py::loads(&text)
}

pub fn mentions(profile: &Path, needle: &str) -> Vec<String> {
    let mut out = Vec::new();
    for name in ["Local State", "Default/Preferences", "Default/Secure Preferences"] {
        if let Ok(settings) = read_json(&profile.join(name)) {
            out.extend(
                where_named(&settings, needle, "")
                    .into_iter()
                    .map(|w| format!("{name}: {w}")),
            );
        }
    }
    out.sort();
    out.dedup();
    out
}

/// What a start left in the profile folder.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskFacts {
    pub local_state: bool,
    pub preferences: bool,
    pub saved: Option<Value>,
    pub key: String,
}

/// What a start left in the profile folder: which files, the saved setting, how the key is kept.
pub fn disk_facts(profile: &Path) -> Result<DiskFacts> {
    let mut out = DiskFacts {
        local_state: profile.join("Local State").is_file(),
        preferences: profile.join("Default").join("Preferences").is_file(),
        saved: None,
        key: "no key".into(),
    };
    if let Ok(prefs) = read_json(&profile.join("Default").join("Preferences")) {
        // `((prefs.get("webkit") or {}).get("webprefs") or {}).get("default_font_size", DEFAULT)`: Python's get,
        // whose AttributeError the `except (OSError, ValueError)` lets through
        let dig = |v: &Value, key: &str| -> Result<Value> {
            Ok(py::or_else(
                py::get_of(v, key)?.cloned().unwrap_or(Value::Null),
                json!({}),
            ))
        };
        let webprefs = dig(&dig(&prefs, "webkit")?, "webprefs")?;
        out.saved = Some(
            py::get_of(&webprefs, "default_font_size")?
                .cloned()
                .unwrap_or(json!(DEFAULT)),
        );
        if let Ok(state) = read_json(&profile.join("Local State")) {
            out.key = key_kind(&state)?;
        }
    }
    Ok(out)
}

/// The names in each folder (label -> folder), None when it is not there. Nothing is opened.
pub fn names_in(folders: &[(String, PathBuf)]) -> Names {
    folders
        .iter()
        .map(|(label, folder)| (label.clone(), util::listdir(folder).ok()))
        .collect()
}

/// Where an installed Thoron lives on this PC: its folder and its profile folder, under a label to print.
pub fn real_places() -> Vec<(String, PathBuf)> {
    match std::env::var_os("LOCALAPPDATA") {
        Some(local) if !local.is_empty() => {
            let local = PathBuf::from(local);
            vec![
                ("%LOCALAPPDATA%\\Thoron".into(), local.join("Thoron")),
                (
                    format!("%LOCALAPPDATA%\\Thoron\\{}", po::PROFILE_DIR),
                    local.join("Thoron").join(po::PROFILE_DIR),
                ),
            ]
        }
        _ => Vec::new(),
    }
}

/// Every key below `path` of the current user with the time of its last write. Read only, no values.
pub fn registry_keys(path: &str) -> Option<Keys> {
    winsys::registry_keys(path)
}

/// (process, parent) of every running `name` whose program file `belongs` (a test of the file's full name).
///
/// This is how the check tells its own browser copies from any other browser on the PC: by the program file,
/// which for its copies is inside the scratch folder. Other processes are only asked for that name.
pub fn own_processes(belongs: &dyn Fn(&str) -> bool, name: &str) -> Result<Vec<(u32, u32)>> {
    let mut out = Vec::new();
    for (pid, parent, exe) in winsys::processes()? {
        if exe.to_lowercase() == name.to_lowercase() {
            // None: it ended meanwhile, or is not ours to ask
            if let Some(program) = winsys::program_of(pid) {
                if !program.is_empty() && belongs(&program) {
                    out.push((pid, parent));
                }
            }
        }
    }
    Ok(out)
}

/// `bench._stop()` of a held process: its whole tree ended, waited for, and `profile` removed.
fn stop_held(process: &Started, profile: &Path) {
    if cfg!(windows) {
        let _ = thoron_qa::process::run(
            Command::new("taskkill").args(["/T", "/F", "/PID", &process.pid().to_string()]),
            None,
        );
    }
    let _ = process.wait(Some(20.0));
    py::sleep(2.0);
    files::rmtree(profile);
}

/// Wait for this check's own browser processes to end and stop those that do not. How many were stopped.
pub fn stop_own(belongs: &dyn Fn(&str) -> bool, scratch: &Path, patience_s: f64) -> Result<i64> {
    let deadline = py::monotonic() + patience_s;
    while py::monotonic() < deadline {
        if own_processes(belongs, po::PROGRAM)?.is_empty() {
            return Ok(0);
        }
        py::sleep(0.5);
    }
    let left = own_processes(belongs, po::PROGRAM)?;
    let mut stopped = 0;
    for (pid, parent) in &left {
        if left.iter().any(|(p, _)| p == parent) {
            continue; // it ends with its parent
        }
        let Ok(mut process) = Started::new(*pid) else {
            continue;
        };
        // still ours, and the handle keeps the number ours
        if process.program().is_ok_and(|program| belongs(&program)) {
            stop_held(&process, &files::mkdtemp("stopped-", scratch)?);
            stopped += 1;
        }
        process.close();
    }
    Ok(stopped)
}

/// A drive letter nothing uses, from the end of the alphabet.
pub fn free_letter() -> Option<char> {
    let used = winsys::logical_drives();
    "ZYXWVUTSRQPONMLKJIHGFED"
        .chars()
        .find(|letter| used & (1 << (*letter as u32 - 'A' as u32)) == 0)
}

/// The port file in the profile, as the other checks read it, with patience for a program just unpacked.
pub fn devtools_port(profile: &Path, tries: u32) -> Result<u16> {
    for n in 0..tries {
        match site::devtools_port(profile) {
            Ok(port) => return Ok(port),
            Err(e) if e.is_runtime() && n + 1 < tries => {}
            Err(e) => return Err(e),
        }
    }
    Err(Error::Runtime("DevTools did not start".into()))
}

/// `Runtime.evaluate` with a promise awaited: the value, None when there is none.
pub fn evaluate(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "awaitPromise": true, "returnByValue": true}),
    )?;
    py::result_value(&reply)
}

/// The value of `expression` once `good` takes it, asked every 0.3 s for up to `limit_s`.
pub fn wait_for(
    ws: &mut WebSocket,
    expression: &str,
    good: &dyn Fn(&Value) -> Result<bool>,
    limit_s: f64,
) -> Result<Value> {
    let deadline = py::monotonic() + limit_s;
    loop {
        let value = evaluate(ws, expression)?;
        if good(&value)? {
            return Ok(value);
        }
        if py::monotonic() > deadline {
            return Err(Error::Runtime("a page of the browser did not answer".into()));
        }
        py::sleep(0.3);
    }
}

/// Whether chrome://version has filled in what is needed: `v and all(json.loads(v)[k] for k in NEEDED)`.
pub fn version_ready(value: &Value) -> Result<bool> {
    if !py::truthy(value) {
        return Ok(false);
    }
    // `json.loads(v)[k]`: Python's TypeError for what is no text, and for what takes no key
    let told = py::loads_of(value)?;
    for key in NEEDED {
        if !py::truthy(py::index_of(&told, key)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A new tab through DevTools, and a connection to it.
pub fn open_socket(port: u16, url: &str) -> Result<WebSocket> {
    let target = site::open(port, url)?;
    WebSocket::of_target(&target, 30.0)
}

/// `_close_browser()` for a process held by its number: a normal exit through DevTools, and the whole tree ended
/// when DevTools does not answer or the browser does not end within 30 s.
pub fn close_held(port: u16, browser: &Started) -> Result<()> {
    let closed = (|| -> Result<()> {
        let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
        let mut ws = WebSocket::of_target(&version, 30.0)?;
        let called = ws.call("Browser.close", Value::Null);
        ws.close();
        match called {
            Err(e) if !e.is_os() => return Err(e),
            _ => {}
        }
        browser.wait(Some(30.0))?;
        Ok(())
    })();
    match closed {
        Err(e) if e.is_os() || matches!(e, Error::Value(_) | Error::Key(_) | Error::Expired(_)) => {
            if cfg!(windows) {
                let _ = thoron_qa::process::run(
                    Command::new("taskkill").args(["/T", "/F", "/PID", &browser.pid().to_string()]),
                    None,
                );
            }
            browser.wait(Some(20.0))?;
        }
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    py::sleep(2.0);
    Ok(())
}

/// The launcher started as a double click starts it, with the arguments this check needs, its messages going to
/// `said` and its temporary folder to `temp`.
pub fn start_launcher(
    package: &Path,
    working: &Path,
    temp: &Path,
    said: &Path,
    keep_cpu: bool,
) -> Result<thoron_qa::process::Process> {
    let mut command = Command::new(package.join(po::LAUNCHER));
    command
        .current_dir(working)
        .env("TEMP", temp)
        .env("TMP", temp)
        .env("THORON_LAUNCHER_MESSAGE_FILE", said)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if !keep_cpu {
        command.env_remove("THORON_LAUNCHER_ASSUME_CPU"); // the processor is the PC's own
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.raw_arg(ARGUMENTS.join(" ")).creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        command.args(ARGUMENTS);
    }
    thoron_qa::process::Process::spawn(&mut command)
}

/// The launcher's message in its file, as UTF-16 (`errors="replace"`).
pub fn read_said(path: &Path) -> Option<String> {
    if !path.is_file() {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mut units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .collect();
    let mut text = String::from_utf16_lossy(&units);
    if bytes.len() % 2 == 1 {
        text.push('\u{fffd}');
    }
    units.clear();
    Some(text)
}

/// One start through the launcher and a normal exit. What was seen, for the *_problems functions.
pub fn one_start(
    package: &Path,
    working: &Path,
    temp: &Path,
    change: Option<i64>,
    belongs: &dyn Fn(&str) -> bool,
) -> Result<Found> {
    let mut found = Found::default();
    let profile = package.join(po::PROFILE_DIR);
    let _ = std::fs::remove_file(profile.join("DevToolsActivePort")); // one left by the last start names a closed port
    let said = temp.parent().unwrap_or(temp).join(SAID);
    let _ = std::fs::remove_file(&said);
    let began = py::monotonic();
    let mut port: Option<u16> = None;
    let mut browser: Option<Started> = None;
    let mut sockets: Vec<WebSocket> = Vec::new();
    let seen = (|| -> Result<()> {
        let mut launcher = start_launcher(package, working, temp, &said, false)?;
        found.launcher = match launcher.wait_timeout(LAUNCHER_S) {
            Ok(code) => Some(code),
            Err(Error::Expired(_)) => {
                launcher.kill(); // the launcher, started just above
                None
            }
            Err(e) => return Err(e),
        };
        found.launcher_s = Some(py::round(py::monotonic() - began, 1));
        found.said = read_said(&said);
        if found.launcher.is_some_and(|code| code != 0) {
            return Err(Error::Runtime("the launcher started nothing".into()));
        }
        port = Some(devtools_port(&profile, 3)?);
        found.port_file = true;
        let running = own_processes(belongs, po::PROGRAM)?;
        let tops: Vec<u32> = running
            .iter()
            .filter(|(_, parent)| !running.iter().any(|(p, _)| p == parent))
            .map(|(pid, _)| *pid)
            .collect();
        if tops.len() != 1 {
            return Err(Error::Runtime(format!(
                "{} browsers run from the folder, not 1",
                tops.len()
            )));
        }
        let held = Started::new(tops[0])?;
        found.process = Some(held.program()?);
        browser = Some(held);
        let port = port.unwrap_or_default();
        sockets.push(open_socket(port, "chrome://version")?);
        let ws = sockets.last_mut().expect("just pushed");
        let told = wait_for(ws, VERSION_JS, &version_ready, 40.0)?;
        let told = py::loads_of(&told)?;
        let text = |key: &str| told.get(key).map(py::str);
        found.executable_path = text("executable_path");
        found.profile_path = text("profile_path");
        found.command_line = text("command_line");
        sockets.push(open_socket(port, "chrome://settings/")?);
        let ws = sockets.last_mut().expect("just pushed");
        wait_for(ws, READY_JS, &|v| Ok(py::truthy(v)), 40.0)?;
        found.before = Some(evaluate(ws, GET_JS)?);
        if let Some(change) = change {
            evaluate(ws, &set_js(change))?;
            found.after = Some(evaluate(ws, GET_JS)?);
        }
        Ok(())
    })();
    if let Err(e) = seen {
        found.error = Some(e.to_string());
    }
    for ws in sockets {
        ws.close();
    }
    if let (Some(held), Some(port)) = (browser.as_ref(), port) {
        match close_held(port, held) {
            Ok(()) | Err(Error::Expired(_)) => {}
            Err(e) => return Err(e),
        }
    }
    found.left = stop_own(belongs, temp, 15.0)?;
    if let Some(mut held) = browser {
        held.close();
    }
    found.apply(disk_facts(&profile)?);
    Ok(found)
}

/// The .zip unpacked into `place`; why what came out is not the package (empty when it is).
pub fn unpack(archive: &Path, place: &Path, package: &Path) -> Result<Vec<String>> {
    util::extractall(archive, place)?;
    let got = place.join(po::FOLDER);
    let others: Vec<String> = util::iterdir(place)?.into_iter().filter(|n| n != po::FOLDER).collect();
    let mut out = Vec::new();
    if !others.is_empty() {
        out.push(format!("the .zip holds more than one folder: {}", util::list(&others)));
    }
    let portable = |e: po::PortableError| Error::Os(e.0);
    if !got.is_dir() || po::files(&got).map_err(portable)? != po::files(package).map_err(portable)? {
        out.push("the .zip does not unpack to the package's files".into());
        return Ok(out);
    }
    out.extend(
        po::audit(&got, None)
            .map_err(portable)?
            .into_iter()
            .map(|p| format!("unpacked: {p}")),
    );
    Ok(out)
}

/// A test for own_processes: is a process's program file this one?
pub fn only(program: &Path) -> impl Fn(&str) -> bool {
    let wanted = util::normcase(&program.to_string_lossy());
    move |image: &str| util::normcase(image) == wanted
}

/// A step's verdict, printed, and its problems kept under its name.
pub struct Steps<'a> {
    pub out: &'a mut dyn Write,
    pub problems: Vec<String>,
}

impl Steps<'_> {
    pub fn step(&mut self, name: &str, found: &[String], detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let _ = writeln!(self.out, "{verdict}  {name}: {detail}");
        let _ = self.out.flush();
        self.problems.extend(found.iter().map(|p| format!("{name}: {p}")));
    }
}

/// What `po.build` made.
pub struct Made {
    pub version: String,
    pub package: PathBuf,
    pub files: usize,
    pub zip: PathBuf,
}

fn names(folder: &Path) -> Result<Vec<String>> {
    Ok(util::iterdir(folder)?)
}

pub fn run_case(case: &Case, made: &Made, root: &Path, working: &Path, temp: &Path, steps: &mut Steps) -> Result<()> {
    let (name, value, version) = (case.name, case.value, made.version.as_str());
    let place = root.join(&case.first);
    let problems = unpack(&made.zip, &place, &made.package)?;
    let package = place.join(po::FOLDER);
    if !problems.is_empty() {
        steps.step(&format!("{name}/first"), &problems, "nothing was started");
        return Ok(());
    }
    let portable = |e: po::PortableError| Error::Os(e.0);
    let browser_before = po::files(&package.join(po::BROWSER_DIR)).map_err(portable)?;
    let found = one_start(&package, working, temp, Some(value), &only(&program(&package, version)))?;
    let mut problems = start_problems(&package, version, &found, None);
    problems.extend(setting_problems(&found, DEFAULT, Some(value)));
    steps.step(
        &format!("{name}/first"),
        &problems,
        &format!(
            "the launcher ended after {} s; program and profile in the folder; a new profile, setting {} -> {}; its \
             key is kept by {}",
            seconds_shown(found.launcher_s),
            Found::shown(&found.before),
            Found::shown(&found.after),
            found.key.as_deref().unwrap_or("None")
        ),
    );
    let found = one_start(&package, working, temp, None, &only(&program(&package, version)))?;
    let mut problems = start_problems(&package, version, &found, None);
    problems.extend(setting_problems(&found, value, None));
    steps.step(
        &format!("{name}/again"),
        &problems,
        &format!("the setting read back: {}", Found::shown(&found.before)),
    );
    let moved = root.join(&case.second).join(format!("Thoron {name}"));
    std::fs::create_dir(moved.parent().unwrap_or(root))?;
    for attempt in 0..40 {
        // a scanner may still hold a file for a moment
        match std::fs::rename(&package, &moved) {
            Ok(()) => break,
            Err(e) => {
                if attempt == 39 {
                    steps.step(
                        &format!("{name}/moved"),
                        &[format!("the folder could not be moved: {}", strerror(&e))],
                        "",
                    );
                    return Ok(());
                }
                py::sleep(0.5);
            }
        }
    }
    let found = one_start(&moved, working, temp, None, &only(&program(&moved, version)))?;
    let old = mentions(&moved.join(po::PROFILE_DIR), &case.first);
    let mut problems = start_problems(&moved, version, &found, None);
    problems.extend(setting_problems(&found, value, None));
    steps.step(
        &format!("{name}/moved"),
        &problems,
        &format!(
            "the same profile in the new place, setting {}; settings that still name the old place: {}",
            Found::shown(&found.before),
            if old.is_empty() {
                "none".into()
            } else {
                util::list(&old)
            }
        ),
    );
    let mut problems = folder_problems(
        &names(&moved)?,
        &names(moved.parent().unwrap_or(root))?,
        &names(working)?,
        &browser_before,
        &po::files(&moved.join(po::BROWSER_DIR)).map_err(portable)?,
    );
    let left = names(&place)?;
    if !left.is_empty() {
        problems.push(format!("left where the package was: {}", util::list(&left)));
    }
    let mut held = names(&moved)?;
    held.sort();
    steps.step(
        &format!("{name}/folder"),
        &problems,
        &format!(
            "the package holds {}, nothing beside it or in the working directory",
            util::list(&held)
        ),
    );
    files::rmtree(&place);
    files::rmtree(moved.parent().unwrap_or(root));
    Ok(())
}

/// The system's words for an error, without Python's `[WinError n]` before them (`e.strerror`).
pub fn strerror(e: &std::io::Error) -> String {
    let text = thoron_qa::error::os_text(e);
    match text.split_once("] ") {
        Some((head, rest)) if head.starts_with('[') => rest.to_string(),
        _ => text,
    }
}

pub fn run_root(made: &Made, root: &Path, working: &Path, temp: &Path, steps: &mut Steps) -> Result<()> {
    let place = root.join("for a drive letter");
    let problems = unpack(&made.zip, &place, &made.package)?;
    let package = place.join(po::FOLDER);
    let letter = free_letter();
    let Some(letter) = letter.filter(|_| problems.is_empty()) else {
        let problems = if problems.is_empty() {
            vec!["no drive letter is free".to_string()]
        } else {
            problems
        };
        steps.step("root", &problems, "nothing was started");
        return Ok(());
    };
    let drive_name = format!("{letter}:");
    let subst = thoron_qa::process::run(Command::new("subst").arg(&drive_name).arg(&package), None);
    if !subst.is_ok_and(|done| done.code == 0) {
        steps.step(
            "root",
            &["subst could not put a drive letter on the folder".to_string()],
            "nothing was started",
        );
        return Ok(());
    }
    let drive = PathBuf::from(format!("{letter}:\\"));
    let found = (|| {
        let mine = (
            only(&program(&drive, &made.version)),
            only(&program(&package, &made.version)),
        );
        let belongs = |image: &str| mine.0(image) || mine.1(image);
        let found = one_start(&drive, working, temp, Some(23), &belongs)?;
        let mut problems = start_problems(&drive, &made.version, &found, Some(&package));
        problems.extend(setting_problems(&found, DEFAULT, Some(23)));
        Ok::<_, Error>((found, problems))
    })();
    let _ = thoron_qa::process::run(Command::new("subst").args([&drive_name, "/d"]), None);
    let (found, mut problems) = found?;
    if Path::new(&format!("{letter}:\\")).exists() {
        problems.push("the drive letter is still there: remove it with `subst <letter>: /d`".into());
    }
    if !package
        .join(po::PROFILE_DIR)
        .join("Default")
        .join("Preferences")
        .is_file()
    {
        problems.push("the profile is not in the folder the drive letter stood for".into());
    }
    steps.step(
        "root",
        &problems,
        &format!(
            "started as <letter>:\\{}, the launcher ended after {} s; profile at <letter>:\\{}, setting {} -> {}; the \
             letter is removed again",
            po::LAUNCHER,
            seconds_shown(found.launcher_s),
            po::PROFILE_DIR,
            Found::shown(&found.before),
            Found::shown(&found.after)
        ),
    );
    files::rmtree(&place);
    Ok(())
}

/// What `run` is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub updater: PathBuf,
    pub work: PathBuf,
    pub variant: String,
    pub drive_root: bool,
    pub case: Option<String>,
}

pub fn run(a: &Options, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps {
        out,
        problems: Vec::new(),
    };
    let root = files::mkdtemp("portable-", &a.work)?;
    let inside = format!(
        "{}{}",
        util::normcase(&root.to_string_lossy()),
        std::path::MAIN_SEPARATOR
    );
    let ran = run_in(a, &root, &mut steps);
    let left = stop_own(&|image| util::normcase(image).starts_with(&inside), &root, 0.0);
    files::rmtree(&root);
    if root.exists() {
        steps.problems.push("the scratch folder could not be removed".into());
    }
    ran?;
    left?;
    Ok(steps.problems)
}

fn run_in(a: &Options, root: &Path, steps: &mut Steps) -> Result<()> {
    let (working, temp) = (root.join("working directory"), root.join("temp"));
    std::fs::create_dir(&working)?;
    std::fs::create_dir(&temp)?;
    let made = match po::build(
        &a.chrome_bin,
        &root.join("dist"),
        &a.variant,
        &a.launcher,
        &a.updater,
        po::EPOCH,
        true,
    ) {
        Ok(made) => made,
        Err(e) => {
            steps.step("package", &[e.0], "not built");
            return Ok(());
        }
    };
    let made = Made {
        zip: made.zip.clone().unwrap_or_default(),
        version: made.version,
        package: made.package,
        files: made.files,
    };
    let portable = |e: po::PortableError| Error::Os(e.0);
    // as `thoron-release package-audit --dir` lists it
    let browser = made.package.join(po::BROWSER_DIR).join(&made.version);
    let listed: Vec<String> = util::rglob_any(&browser)?
        .iter()
        .map(|p| p.strip_prefix(&browser).unwrap_or(p).to_string_lossy().into_owned())
        .collect();
    let mut audits = po::audit(&made.package, Some(&a.variant)).map_err(portable)?;
    audits.extend(po::audit(&made.zip, None).map_err(portable)?);
    audits.extend(thoron_release::package_audit::audit(&listed, "win"));
    let size = std::fs::metadata(&made.zip)?.len() as f64 / 1e6;
    steps.step(
        "package",
        &audits,
        &format!(
            "{} files, Thoron {} ({}), a .zip of {size:.0} MB; the portable audit of the folder and of the .zip and \
             the package audit pass",
            made.files, made.version, a.variant
        ),
    );
    if !audits.is_empty() {
        return Ok(()); // nothing is started from a package that fails its audit
    }
    let before = (names_in(&real_places()), registry_keys(REAL_KEY));
    for one in cases() {
        if a.case.as_deref().is_none_or(|c| c == one.name) {
            run_case(&one, &made, root, &working, &temp, steps)?;
        }
    }
    if a.drive_root {
        run_root(&made, root, &working, &temp, steps)?;
    }
    let after = (names_in(&real_places()), registry_keys(REAL_KEY));
    let left_names: Vec<String> = names(&temp)?
        .into_iter()
        .filter(|n| !n.starts_with("stopped-"))
        .collect();
    let left = masked(&left_names);
    let count: usize = after.0.iter().map(|(_, n)| n.as_ref().map_or(0, Vec::len)).sum();
    let new = host_problems(&before.0, &after.0);
    steps.step(
        "host",
        &new,
        &format!(
            "{} folders of the PC's own Thoron hold {count} names, {} new; registry key {REAL_KEY}: {}; left in the \
             temporary folder: {}",
            after.0.len(),
            if new.is_empty() { "none" } else { "some" },
            registry_report(before.1.as_ref(), after.1.as_ref()),
            if left.is_empty() {
                "nothing".into()
            } else {
                masked_repr(&left)
            }
        ),
    );
    Ok(())
}

/// The check's run: its problems.
pub type RunFn<'a> = dyn Fn(&Options, &mut dyn Write) -> Result<Vec<String>> + 'a;

/// What `main` uses that tests replace.
pub struct Hooks<'a> {
    pub supported: &'a dyn Fn() -> bool,
    pub run: &'a RunFn<'a>,
}

impl Default for Hooks<'_> {
    fn default() -> Self {
        Hooks {
            supported: &supported,
            run: &run,
        }
    }
}

pub const PROG: &str = "thoron-qa-portable portable-check";

pub fn opts() -> Vec<thoron_common::pyargs::Opt> {
    use thoron_common::pyargs::{Kind, Opt};
    vec![
        Opt::new("--chrome-bin", Kind::Text)
            .required()
            .help("a build's Chrome-bin folder; it is only read"),
        Opt::new("--launcher", Kind::Text)
            .required()
            .help("the build's thoron_launcher.exe"),
        Opt::new("--updater", Kind::Text)
            .required()
            .help("the build's thoron_update.exe"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder; what is made there is removed again"),
        Opt::new("--variant", Kind::Text).choices(po::VARIANTS),
        Opt::new("--drive-root", Kind::Flag).help("also start from the root of a `subst` drive letter"),
        Opt::new("--case", Kind::Text)
            .choices(&CASE_NAMES)
            .help("only this folder"),
    ]
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::default(), argv, out, err)
}

pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let a = match crate::parse(PROG, crate::texts::PORTABLE_CHECK, &opts(), argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !(hooks.supported)() {
        let _ = writeln!(out, "PORTABLE CHECK: does not apply here (the package is for Windows)");
        return 0;
    }
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = std::fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let options = Options {
        chrome_bin: crate::resolve(a.get("--chrome-bin").unwrap_or_default()),
        launcher: crate::resolve(a.get("--launcher").unwrap_or_default()),
        updater: crate::resolve(a.get("--updater").unwrap_or_default()),
        work: crate::resolve(&work.to_string_lossy()),
        variant: a.get("--variant").unwrap_or("win-x64-avx2").to_string(),
        drive_root: a.flag("--drive-root"),
        case: a.get("--case").map(String::from),
    };
    let problems = match (hooks.run)(&options, out) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
