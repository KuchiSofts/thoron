// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-backup-check`: native ad blocking, back up to a file, reset and restore from the
//! file, checked end to end and offline (ROADMAP P5.40), with cloud storage (P5.67) and uBlock Origin's own backup file
//! (P5.1). A few settings, rules, an allowed site, switches and a list are changed on chrome://adblock; each must
//! be in the backup, gone after a reset and back after a restore. The steps and the command line:
//! [`crate::texts::BACKUP_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{http, py};

use crate::adblock_trust_check::finish_run;
use crate::common::{self, get, items, Steps};
use crate::texts::{BACKUP_CHANGE as CHANGE, BACKUP_READ as READ};

pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MINE: &str = "||mine-backup.test^\n";
pub const ALLOWED: &str = "allowed-backup.test";
pub const SWITCH_HOST: &str = "switch-backup.test";
pub const SWITCHES: [&str; 2] = ["-fonts", "popups"];
pub const LIST_OFF: &str = "easyprivacy";
pub const TURNED_ON: [&str; 2] = ["block-csp-reports", "default-fonts"];
/// The settings that are on unless changed (P5.46: auto-update, the context menu, the menu's grid).
pub const DEFAULT_ON: [&str; 7] = [
    "badge",
    "auto-update",
    "context-menu",
    "advanced",
    "toolbar-shield",
    "address-shield",
    "cname-uncloak",
];
/// P5.73: the settings with a few named values, and what each is unless chosen (P5.71: the toolbar shield).
pub const CHOICE_DEFAULTS: [(&str, &str); 2] = [("toolbar-position", "extensions"), ("address-position", "icons")];
/// The largest media size unless changed.
pub const DEFAULT_MEDIA_KB: i64 = 50;
pub const MESSAGE: &str = "document.getElementById('message').textContent";

/// uBlock Origin's own filters in its made-up backup.
pub const UBO_FILTERS: &str = "||mine-ubo.test^\nexample.com##.ubo-banner\n";
pub const UBO_TRUSTED: &str = "trusted-ubo.test";
pub const UBO_POPUPS: &str = "popups-ubo.test";

/// uBlock Origin's backup, as its "Back up to file" writes it (src/js/messaging.js, backupUserData): only the
/// settings changed from its defaults, its list names, the trusted sites with its own entries for browser pages.
pub fn ubo_backup() -> Value {
    json!({
        "timeStamp": 1790000000000_i64,
        "version": "1.60.0",
        "userSettings": {"prefetchingDisabled": true, "noRemoteFonts": true, "showIconBadge": false,
                         "largeMediaSize": 80, "uiTheme": "dark"},
        "selectedFilterLists": ["user-filters", "ublock-filters", "ublock-badware", "ublock-privacy",
                                "ublock-unbreak", "ublock-quick-fixes", "easylist", "urlhaus-1", "XYZ-0"],
        "hiddenSettings": {"suspendUntilListsAreLoaded": false},
        "whitelist": ["chrome-extension-scheme", "moz-extension-scheme", UBO_TRUSTED],
        "dynamicFilteringString": "behind-the-scene * * noop\n",
        "urlFilteringString": "",
        "hostnameSwitchesString": format!("no-large-media: behind-the-scene false\nno-popups: {UBO_POPUPS} true\n"),
        "userFilters": UBO_FILTERS,
    })
}

fn object(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| v.is_object())
}

/// Whether `word in pattern` for some pattern of the list.
fn any_contains(list: &[Value], word: &str) -> bool {
    list.iter().any(|p| p.as_str().is_some_and(|p| p.contains(word)))
}

/// `sorted()` of a list of texts, as texts.
fn sorted_texts(list: &[Value]) -> Vec<String> {
    let mut texts: Vec<String> = list.iter().map(py::str).collect();
    texts.sort();
    texts
}

/// What differs from the changed state (`got` as READ gives it, or as the backup file holds it).
pub fn changed_problems(step: &str, got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let settings = object(get(got, "settings")).cloned().unwrap_or(json!({}));
    for name in TURNED_ON {
        if !matches!(get(&settings, name), Some(Value::Bool(true))) {
            out.push(format!("{step}: the setting {name} is not on"));
        }
    }
    if !matches!(get(&settings, "badge"), Some(Value::Bool(true))) {
        out.push(format!("{step}: the badge setting is not on"));
    }
    if !py::eq_of(get(got, "myFilters"), &json!(MINE)) {
        out.push(format!("{step}: own rules are {}", py::repr_of(get(got, "myFilters"))));
    }
    if !any_contains(&items(get(got, "allowed")), ALLOWED) {
        out.push(format!("{step}: {ALLOWED} is not allowed"));
    }
    let switches = object(get(got, "switches")).and_then(|s| get(s, SWITCH_HOST));
    let mut want: Vec<String> = SWITCHES.iter().map(|s| s.to_string()).collect();
    want.sort();
    if sorted_texts(&items(switches)) != want || switches.is_some_and(|s| !s.is_array()) {
        out.push(format!(
            "{step}: the switches of {SWITCH_HOST} are {}",
            py::str_of(switches)
        ));
    }
    if !py::contains(&items(get(got, "disabled")), &json!(LIST_OFF)) {
        out.push(format!("{step}: the list {LIST_OFF} is not off"));
    }
    out
}

/// What differs from the defaults after a reset.
pub fn default_problems(got: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let settings = object(get(got, "settings"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (name, on) in &settings {
        if ["shortcuts", "version", "blocking", "blocking-back"]
            .iter()
            .any(|k| *name == **k)
        {
            // keyboard shortcuts are not settings a reset takes back (in uBlock Origin, the browser's); the
            // browser's version (P5.54, for the troubleshooting info) is no setting; the switch for every site
            // (P5.70) is not in a backup and a reset leaves it as it is, as switching uBlock Origin off is
            continue;
        }
        if name == "media-kb" {
            if !py::eq(on, &json!(DEFAULT_MEDIA_KB)) {
                out.push(format!(
                    "reset: the largest media size is {} kB, not {DEFAULT_MEDIA_KB}",
                    py::str(on)
                ));
            }
        } else if name == "theme" {
            // P5.59: as the system unless chosen
            if !py::eq(on, &json!("auto")) {
                out.push(format!("reset: the theme is {}, not 'auto'", py::repr(on)));
            }
        } else if name == "accent" {
            // P5.69: the pages' own unless chosen
            if !py::eq(on, &json!("")) {
                out.push(format!("reset: the accent colour is {}", py::repr(on)));
            }
        } else if let Some((_, want)) = CHOICE_DEFAULTS.iter().find(|(k, _)| k == name) {
            if !py::eq(on, &json!(want)) {
                out.push(format!(
                    "reset: {name} is {}, not {}",
                    py::repr(on),
                    thoron_common::python::repr(want)
                ));
            }
        } else if !py::eq(on, &json!(DEFAULT_ON.iter().any(|k| *name == **k))) {
            out.push(format!(
                "reset: the setting {name} is {}",
                if py::truthy(on) { "on" } else { "off" }
            ));
        }
    }
    if py::truthy_of(get(got, "myFilters")) {
        out.push(format!(
            "reset: own rules are left: {}",
            py::repr_of(get(got, "myFilters"))
        ));
    }
    if py::truthy_of(get(got, "allowed")) {
        out.push(format!(
            "reset: sites are still allowed: {}",
            py::str_of(get(got, "allowed"))
        ));
    }
    if py::truthy_of(get(got, "switches")) {
        out.push(format!(
            "reset: switches are left: {}",
            py::str_of(get(got, "switches"))
        ));
    }
    if py::truthy_of(get(got, "disabled")) {
        out.push(format!(
            "reset: lists are still off: {}",
            py::str_of(get(got, "disabled"))
        ));
    }
    out
}

/// The backup file in the shape READ gives.
pub fn backup_as_read(backup: &Value) -> Value {
    let lists = object(get(backup, "lists")).cloned().unwrap_or(json!({}));
    let or = |value: Option<&Value>, default: Value| value.cloned().unwrap_or(default);
    json!({
        "disabled": or(get(&lists, "disabled"), json!([])),
        "myFilters": or(get(backup, "myFilters"), Value::Null),
        "allowed": or(get(backup, "allowed"), json!([])),
        "switches": or(get(backup, "switches"), json!({})),
        "settings": or(get(backup, "settings"), json!({})),
    })
}

/// What differs from [`ubo_backup`] brought over (`got` as READ gives it).
pub fn ublock_problems(got: &Value, message: &str) -> Vec<String> {
    let mut out = Vec::new();
    let settings = object(get(got, "settings")).cloned().unwrap_or(json!({}));
    let wanted = [
        ("prefetch", json!(true)),
        ("default-fonts", json!(true)),
        ("badge", json!(false)),
        ("media-kb", json!(80)),
        ("theme", json!("dark")),
    ];
    for (name, want) in wanted {
        if !py::eq_of(get(&settings, name), &want) {
            out.push(format!(
                "ublock: the setting {name} is {}, not {}",
                py::repr_of(get(&settings, name)),
                py::repr(&want)
            ));
        }
    }
    if !py::eq_of(get(got, "myFilters"), &json!(UBO_FILTERS)) {
        out.push(format!(
            "ublock: own filters are {}",
            py::repr_of(get(got, "myFilters"))
        ));
    }
    let disabled = get(got, "disabled");
    if sorted_texts(&items(disabled)) != ["easyprivacy"] || disabled.is_some_and(|d| !d.is_array()) {
        out.push(format!(
            "ublock: the lists off are {}, not only easyprivacy (and never Thoron's phishing list)",
            py::str_of(disabled)
        ));
    }
    let allowed = items(get(got, "allowed"));
    if !any_contains(&allowed, UBO_TRUSTED) {
        out.push(format!("ublock: {UBO_TRUSTED} is not trusted"));
    }
    if any_contains(&allowed, "scheme") {
        out.push(format!(
            "ublock: uBlock Origin's own entries came over: {}",
            py::str(&Value::List(allowed.clone()))
        ));
    }
    let switches = object(get(got, "switches")).and_then(|s| get(s, UBO_POPUPS));
    if !py::contains(&items(switches), &json!("popups")) {
        out.push(format!(
            "ublock: the switches of {UBO_POPUPS} are {}",
            py::str_of(switches)
        ));
    }
    if !message.contains("uBlock Origin was brought over") {
        out.push(format!(
            "ublock: the page said {}",
            thoron_common::python::repr(message)
        ));
    } else if !message.contains("XYZ-0") || !message.contains("1 advanced setting") {
        out.push(format!(
            "ublock: what was left out is not named: {}",
            thoron_common::python::repr(message)
        ));
    }
    out
}

/// `_eval()`: the value of `expression`; [`Error::Runtime`] with the text of what the page threw.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    if let Some(details) = get(&reply, "exceptionDetails") {
        let text = get(details, "text")
            .map(py::str)
            .unwrap_or_else(|| "the page threw".into());
        return Err(Error::Runtime(text));
    }
    Ok(common::result_value(&reply))
}

/// `_wait_message()`: whether the page's message said `words` within `seconds`.
fn wait_message(ws: &mut WebSocket, words: &str, seconds: f64) -> Result<bool> {
    let deadline = py::monotonic() + seconds;
    while py::monotonic() < deadline {
        let value = eval(ws, MESSAGE)?;
        if value.as_str().is_some_and(|text| text.contains(words)) || (words.is_empty() && !py::truthy(&value)) {
            return Ok(true);
        }
        py::sleep(0.5);
    }
    Ok(false)
}

/// `json.loads(value)`: the page's answer read as JSON.
fn loads(value: &Value) -> Result<Value> {
    match value {
        Value::Str(text) => py::loads_text(text),
        other => Err(Error::Type(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            common::type_name(other)
        ))),
    }
}

/// `downloads.glob("*.json")`: the files whose name ends in .json (any case on Windows).
fn json_files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if cfg!(windows) {
                name.to_lowercase().ends_with(".json")
            } else {
                name.ends_with(".json")
            }
        })
        .collect();
    // the order the folder lists them in (by name on NTFS)
    if cfg!(windows) {
        found.sort_by_key(|p| p.to_string_lossy().to_lowercase());
    }
    found
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn wait_files(downloads: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for _ in 0..40 {
        files = json_files(downloads);
        if !files.is_empty() {
            break;
        }
        py::sleep(0.5);
    }
    py::sleep(1.0);
    files
}

/// `#restore-file` given `file`, as a person chooses it.
fn choose_file(page: &mut WebSocket, file: &Path) -> Result<()> {
    let document = page.call("DOM.getDocument", Value::Null)?;
    let root = get(&document, "root")
        .and_then(|r| get(r, "nodeId"))
        .cloned()
        .ok_or_else(|| Error::key("root"))?;
    let found = page.call(
        "DOM.querySelector",
        json!({"nodeId": root, "selector": "#restore-file"}),
    )?;
    let node = get(&found, "nodeId").cloned().ok_or_else(|| Error::key("nodeId"))?;
    page.call(
        "DOM.setFileInputFiles",
        json!({"files": [file.display().to_string()], "nodeId": node}),
    )?;
    Ok(())
}

const RESET: &str = "window.confirm = () => true; document.getElementById('reset').click(); 1";

fn page_steps(page: &mut WebSocket, downloads: &Path, report: &mut Steps) -> Result<()> {
    py::sleep(3.0);
    eval(page, CHANGE)?;
    let got = loads(&eval(page, READ)?)?;
    report.report("change", changed_problems("change", &got), &py::repr(&got));

    eval(page, "document.getElementById('backup').click(); 1")?;
    // the list switched off is still being built in: the backup waits for the browser's answers
    wait_message(page, "saved as a file", 90.0)?;
    let files = wait_files(downloads);
    if files.is_empty() {
        report.report("backup", vec!["backup: no file was saved".into()], "[]");
        return Ok(());
    }
    let backup = py::loads(&common::read_text(&files[0])?)?;
    let mut found = changed_problems("backup", &backup_as_read(&backup));
    if !py::eq_of(get(&backup, "format"), &json!("thoron-adblock-backup"))
        || !py::eq_of(get(&backup, "version"), &json!(1))
    {
        found.push("backup: the file does not say what it is".into());
    }
    report.report("backup", found, &name(&files[0]));

    eval(page, RESET)?;
    if !wait_message(page, "back to its defaults", 90.0)? {
        report.report("reset", vec!["reset: the page never said it was done".into()], "{}");
    }
    let got = loads(&eval(page, READ)?)?;
    report.report("reset", default_problems(&got), &py::repr(&got));

    page.call("DOM.enable", Value::Null)?;
    choose_file(page, &files[0])?;
    if !wait_message(page, "was restored", 90.0)? {
        report.report("restore", vec!["restore: the page never said it was done".into()], "{}");
    }
    let got = loads(&eval(page, READ)?)?;
    report.report("restore", changed_problems("restore", &got), &py::repr(&got));

    // cloud storage: the same backup, in the browser's own (synced) settings
    eval(page, "document.getElementById('cloud-send').click(); 1")?;
    let sent = wait_message(page, "sent to cloud storage", 60.0)?;
    eval(page, RESET)?;
    wait_message(page, "back to its defaults", 90.0)?;
    eval(page, "document.getElementById('cloud-restore').click(); 1")?;
    let restored = wait_message(page, "restored from cloud storage", 90.0)?;
    let got = loads(&eval(page, READ)?)?;
    let mut found = changed_problems("cloud", &got);
    if !sent || !restored {
        found.push(format!(
            "cloud: the page never said it was {}",
            if !sent { "sent" } else { "restored" }
        ));
    }
    report.report("cloud", found, &py::repr(&got));

    // P5.1: uBlock Origin's own backup file
    eval(page, RESET)?;
    wait_message(page, "back to its defaults", 90.0)?;
    let ubo_file = downloads.join("my-ublock-backup_2026-11-17_10.00.00.txt");
    thoron_qa::files::write_text(&ubo_file, &py::dumps_indent(&ubo_backup(), 2))
        .map_err(|e| thoron_qa::files::open_error(&e, &ubo_file))?;
    choose_file(page, &ubo_file)?;
    let brought = wait_message(page, "was brought over", 90.0)?;
    let value = eval(page, MESSAGE)?;
    let message = if py::truthy(&value) {
        py::str(&value)
    } else {
        String::new()
    };
    let got = loads(&eval(page, READ)?)?;
    let mut found = ublock_problems(&got, &message);
    if !brought {
        found.push("ublock: the page never said it was done".into());
    }
    report.report("ublock", found, &py::repr(&got));

    // and round again: a backup made now holds what came over from uBlock Origin
    // the new file has the earlier one's name (the same day): that one goes first
    for old in json_files(downloads) {
        std::fs::remove_file(&old).map_err(|e| common::file_error(&e, &old))?;
    }
    eval(page, "document.getElementById('backup').click(); 1")?;
    wait_message(page, "saved as a file", 90.0)?;
    let again = wait_files(downloads);
    if again.is_empty() {
        report.report("round", vec!["round: no file was saved".into()], "[]");
    } else {
        let kept = backup_as_read(&py::loads(&common::read_text(&again[0])?)?);
        let found = ublock_problems(&kept, "uBlock Origin was brought over XYZ-0 1 advanced setting")
            .into_iter()
            .map(|p| p.replacen("ublock:", "round:", 1))
            .collect();
        report.report("round", found, &name(&again[0]));
    }
    Ok(())
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("backup-", work)?;
    let downloads = common::mkdtemp("backup-files-", work)?;
    // no page is opened; one name keeps the host rules well formed, every other name fails
    let mut proc = launch(browser, &profile, 9, &[ALLOWED], true, &[])?;
    let mut port = None;
    let mut report = Steps::new(out);
    let result = (|| -> Result<()> {
        let p = devtools_port(&profile)?;
        port = Some(p);
        let version = http::get_json(&format!("http://127.0.0.1:{p}/json/version"), 10.0)?;
        let mut browser_ws = WebSocket::new(&common::ws_url(&version)?)?;
        // where downloads go holds only while this connection is open: it stays open for the run
        browser_ws.call(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads.display().to_string(), "eventsEnabled": true}),
        )?;
        let mut page = common::connect(p, SETTINGS_URL)?;
        let result = page_steps(&mut page, &downloads, &mut report);
        page.close();
        browser_ws.close();
        result
    })();
    match &result {
        Err(e) if common::caught_key(e) => report.problems.push(format!("the run failed: {e}")),
        _ => {}
    }
    let closed = finish_run(port, &mut proc, &profile);
    thoron_qa::files::rmtree(&downloads);
    closed?;
    match result {
        // except (OSError, RuntimeError, ValueError, KeyError): a TypeError is not caught
        Err(e) if !common::caught_key(&e) => Err(e),
        _ => Ok(report.problems),
    }
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => common::finish(out, &problems, "BACKUP CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
