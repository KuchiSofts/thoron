// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-settings-import-check`: Settings' import from another browser of the Chromium family, on
//! a clean Windows (ROADMAP P3.13, P3.14). Its description is [`DOC`], its help.
//!
//! The Python check copied Python into the Sandbox to write the made-up bookmark and history entry into the
//! Thorium profile and to look into both profiles afterwards (its data script); that is
//! `thoron-qa-sandbox-inside settings-data write|read <user data folder>` now ([`settings_data`], with the
//! system's own SQLite), handed in from `--tools`.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `settings-import-logon` of
//! the same program. On purpose unlike the script: it waits for Settings' import dialog to come before it uses it,
//! a DevTools answer that has not come after 15 s is an error (the script waited for ever), and settings-data's
//! error lines are kept as written.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_common::sqlite::{self, Connection};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};
use thoron_qa::uia::{Condition, Desktop, Element, Failure, Scope};

use crate::logon::{self, Start, System};
use crate::sandbox_import_extensions_check::{
    dialog_there, import_status, press_import, tick_boxes, DIALOG, DIALOG_LIMIT, GO,
};
use crate::sandbox_import_guide_check::{
    at_least, check, head, json_of, need, os_error, report, repr, wait_quietly, Steps,
};
use crate::shared::{self, Inside, SystemExit};

/// The made-up bookmark written into the Thorium profile.
pub const BOOKMARK: &str = "https://example.org/thoron-import-bookmark";
/// The made-up history entry written into the Thorium profile.
pub const HISTORY: &str = "https://example.org/thoron-import-history";
/// The program that writes and reads the profiles in the Sandbox, handed in from `--tools`.
pub const PROGRAMS: [(&str, &str); 1] = [("thoron-qa-sandbox-inside", "thoron-qa-sandbox")];

/// What runs inside the Sandbox for this check: `settings-data`.
pub const INSIDE: &[Inside] = &[("settings-data", settings_data), (LOGON, logon_main)];

/// `settings-data write|read <user data folder>`: the data script of the Python check, on stdout and stderr.
pub fn settings_data(argv: &[String]) -> u8 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    settings_data_to(argv, &mut out, &mut err)
}

/// The last line of the traceback of Python's sqlite3 module for an error of opening a database.
fn sql_error(e: sqlite::Error) -> String {
    format!("sqlite3.{}: {}", e.python_name(), sqlite::error_text(e))
}

/// The same for an error of a statement on `db`: SQLite's own words for it ("no such table: urls").
fn statement_error(db: &Connection) -> impl Fn(sqlite::Error) -> String + '_ {
    move |e| match e {
        sqlite::Error::Code(_) => format!("sqlite3.{}: {}", e.python_name(), db.message()),
        other => sql_error(other),
    }
}

/// Chromium's time an hour ago (microseconds since 1601): history keeps visits of the last 90 days only.
pub fn an_hour_ago() -> i64 {
    ((py::time() - 3600.0 + 11644473600.0) * 1000000.0) as i64
}

fn folder_of(name: &str, id: i64, children: Value) -> Value {
    json!({"children": children, "date_added": "13380000000000000", "date_modified": "0", "id": id.to_string(),
           "name": name, "type": "folder"})
}

/// The made-up bookmark and history entry written into a profile (`write`), or whether a profile holds them
/// (`read`: JSON).
pub fn settings_data_to(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let [mode, user_data] = argv else {
        let _ = writeln!(
            err,
            "usage: thoron-qa-sandbox-inside settings-data write|read <user data folder>"
        );
        return 2;
    };
    let folder = Path::new(user_data).join("Default");
    let done = if mode == "write" {
        write_data(&folder).map(|()| "written".to_string())
    } else {
        read_data(&folder).map(|found| py::dumps(&found))
    };
    match done {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}

fn write_data(folder: &Path) -> Result<(), String> {
    let bar = folder_of(
        "Bookmarks bar",
        1,
        json!([{"date_added": "13380000000000000", "id": "4", "name": "Thoron import test", "type": "url",
                "url": BOOKMARK}]),
    );
    let marks = json!({"checksum": "", "version": 1, "roots": {
        "bookmark_bar": bar, "other": folder_of("Other bookmarks", 2, json!([])),
        "synced": folder_of("Mobile bookmarks", 3, json!([]))}});
    let bookmarks = folder.join("Bookmarks");
    std::fs::write(&bookmarks, py::dumps(&marks)).map_err(|e| files::open_error(&e, &bookmarks).line())?;
    let db = Connection::open(&folder.join("History"), false).map_err(sql_error)?;
    db.run(
        "INSERT INTO urls (url, title, visit_count, typed_count, last_visit_time, hidden) \
         VALUES (?, 'Thoron import test', 3, 1, ?, 0)",
        &[
            sqlite::Value::Text(HISTORY.into()),
            sqlite::Value::Integer(an_hour_ago()),
        ],
    )
    .map_err(statement_error(&db))?;
    Ok(())
}

fn read_data(folder: &Path) -> Result<Value, String> {
    let bookmarks = folder.join("Bookmarks");
    let marks = if bookmarks.is_file() {
        files::read_text_py(&bookmarks).map_err(|e| match e {
            thoron_qa::Error::Value(text) => format!("UnicodeDecodeError: {text}"),
            other => other.line(),
        })?
    } else {
        String::new()
    };
    let mut rows = Vec::new();
    let history = folder.join("History");
    if history.is_file() {
        let db = Connection::open(&history, true).map_err(sql_error)?;
        rows = db
            .rows(
                "SELECT url FROM urls WHERE url = ?",
                &[sqlite::Value::Text(HISTORY.into())],
            )
            .map_err(statement_error(&db))?
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .collect();
    }
    let in_history = rows.iter().any(|url| url.as_text() == Some(HISTORY));
    Ok(json!({"bookmark": marks.contains(BOOKMARK), "history": in_history}))
}

/// `_list()`: the names the dialog listed (JSON the page made, or a text of its own).
fn names(value: Option<&Value>) -> Vec<String> {
    let value = match value {
        Some(Value::Str(text)) => match py::loads_text(text) {
            Ok(read) => read,
            Err(_) => return vec![text.to_string_lossy()],
        },
        Some(other) => other.clone(),
        None => Value::Null,
    };
    match &value {
        Value::List(items) => items.iter().map(py::str).collect(),
        Value::Map(map) => map.keys().map(|k| k.to_string_lossy()).collect(),
        Value::Str(text) => text.chars().map(|c| c.to_string_lossy()).collect(),
        _ => Vec::new(),
    }
}

/// `_flags()`: a text read as JSON ({} when it is not JSON), or what the script saved ({} for nothing).
fn flags(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Str(_)) => json_of(value, json!({})),
        Some(other) if py::truthy(other) => other.clone(),
        _ => json!({}),
    }
}

/// `d.get(key)` of a JSON object (None for anything else).
fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

fn list_repr(items: &[String]) -> String {
    py::repr(&Value::List(items.iter().cloned().map(Value::from).collect()))
}

/// `(x or 0)` of a count the script saved.
fn count(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(n @ (Value::Int(_) | Value::Float(_))) => n.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Result<Steps, SystemExit> {
    judged(r).map_err(|e| SystemExit(e.line()))
}

/// [`problems`], with Python's errors for what the report and the probes gave.
fn judged(r: &Results) -> thoron_qa::error::Result<Steps> {
    let mut out = Steps::new();
    let truthy = |key: &str| py::truthy_of(r.get(key));
    let both = json!({"bookmark": true, "history": true});
    if truthy("error") {
        let error = py::str_of(r.get("error"));
        check(&mut out, "script", false, || format!("it stopped: {error}"));
    }
    check(
        &mut out,
        "setup",
        truthy("installed") && py::eq(&flags(r.get("thorium_before")), &both),
        || {
            format!(
                "Thoron was not installed, or the Thorium profile has not the made-up data: {}",
                py::repr_of(r.get("thorium_before"))
            )
        },
    );
    let listed = names(r.get("listed"));
    check(
        &mut out,
        "listed",
        listed.iter().any(|n| n.starts_with("Thorium")),
        || format!("Thorium is not listed: {}", list_repr(&listed)),
    );
    check(
        &mut out,
        "listed",
        !listed.iter().any(|n| n.starts_with("Thoron")),
        || format!("Thoron lists itself: {}", list_repr(&listed)),
    );
    check(
        &mut out,
        "running",
        count(r.get("windows_with_request")) > count(r.get("windows_before")),
        || "no request to close Thorium came up".into(),
    );
    check(
        &mut out,
        "running",
        !py::str_of(r.get("status_while_running")).contains("succeeded"),
        || {
            format!(
                "it imported while Thorium ran ({})",
                py::str_of(r.get("status_while_running"))
            )
        },
    );
    check(&mut out, "running", truthy("thorium_still_runs"), || {
        "Thorium did not keep running (Thoron must never close it)".into()
    });
    check(
        &mut out,
        "import",
        truthy("thorium_closed") && py::str_of(r.get("status")).contains("succeeded"),
        || {
            format!(
                "after Thorium closed and Try again, the import ended with {}",
                py::repr_of(r.get("status"))
            )
        },
    );
    check(
        &mut out,
        "the data",
        py::eq(&flags(r.get("thoron_after")), &both),
        || {
            format!(
                "Thoron's profile does not hold the bookmark and the history entry: {}",
                py::repr_of(r.get("thoron_after"))
            )
        },
    );
    check(
        &mut out,
        "the data",
        py::eq(&flags(r.get("thorium_after")), &both),
        || {
            format!(
                "Thorium's profile lost the data: {}",
                py::repr_of(r.get("thorium_after"))
            )
        },
    );
    // `report.get(...)`, `imported.get(..., 0) >= 1`: Python's get and >= on the report, read in Python's order
    let found_report = flags(r.get("report"));
    let imported = py::or_else(
        py::get_of(&found_report, "imported")?.cloned().unwrap_or(Value::Null),
        json!({}),
    );
    let count =
        |key: &str| -> thoron_qa::error::Result<bool> { at_least(py::get_of(&imported, key)?.unwrap_or(&json!(0)), 1) };
    let counted = py::eq_of(py::get_of(&found_report, "format")?, &json!(1))
        && py::str(py::get_of(&found_report, "source")?.unwrap_or(&json!(""))).starts_with("Thorium")
        && count("bookmarks")?
        && count("history")?
        && py::get_of(&found_report, "left_out")?.is_some_and(Value::is_object);
    check(&mut out, "the report", counted, || {
        format!(
            "no report with the counts of the import: {}",
            repr(&head(&py::str_of(r.get("report")), 200))
        )
    });
    let report_text = py::str_of(r.get("report"));
    check(
        &mut out,
        "the report",
        !report_text.contains("example.org") && !report_text.contains("came-along"),
        || "the report holds an address or a value".into(),
    );
    check(&mut out, "the cookie", truthy("cookie_in_thoron"), || {
        "the cookie Thorium set is not in Thoron's cookie jar".into()
    });
    let start = flags(r.get("thoron_settings"));
    py::get_of(&start, "home")?;
    check(
        &mut out,
        "the start",
        get(&start, "home").is_some_and(|h| h == "https://example.org/thoron-home")
            && matches!(get(&start, "ntp"), Some(Value::Bool(false)))
            && matches!(get(&start, "button"), Some(Value::Bool(true)))
            && py::eq_of(get(&start, "startup"), &json!(4))
            && py::eq_of(get(&start, "pages"), &json!(["https://example.org/thoron-start"])),
        || {
            format!(
                "Thoron's home page and startup pages are not Thorium's: {}",
                py::repr_of(r.get("thoron_settings"))
            )
        },
    );
    let named = flags(r.get("named"));
    // `[str(i) for i in named.get("items") or []]`
    let listed = py::or_else(py::get_of(&named, "items")?.cloned().unwrap_or(Value::Null), json!([]));
    let items: Vec<String> = py::iter_of(&listed)?.iter().map(py::str).collect();
    check(
        &mut out,
        "named",
        matches!(get(&named, "hidden"), Some(Value::Bool(false)))
            && items.len() == 2
            && items.iter().any(|i| i.contains("https://example.org/thoron-home"))
            && items.iter().any(|i| i.contains("https://example.org/thoron-start")),
        || {
            format!(
                "the dialog does not name the home page and the startup page it set: {}",
                py::repr_of(r.get("named"))
            )
        },
    );
    if py::truthy(&imported) {
        // a missing report is the report's own finding
        check(&mut out, "the cookie", count("cookies")?, || {
            "the report counts no cookie".into()
        });
    }
    Ok(out)
}

/// The Sandbox run (networking off), its findings read until it is done or `timeout` seconds have passed.
pub fn run(installer: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
    need(tools, &PROGRAMS)?;
    if work.exists() {
        files::rmtree(work);
    }
    for name in ["in/install", "out"] {
        std::fs::create_dir_all(work.join(name)).map_err(os_error)?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )
    .map_err(os_error)?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools"))?;
    let config = work.join("thoron-settings-import.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(wait_quietly(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-settings-import-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-settings-import-check";
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let found = match run(
        &path("--installer"),
        &shared::tools_folder(&a),
        &path("--work"),
        a.float("--timeout").unwrap_or(1500.0),
    ) {
        Ok(found) => found,
        Err(stop) => return stop.exit(err),
    };
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "SETTINGS IMPORT CHECK: NOT FINISHED (reached {}; {})",
            py::str_of(found.get("reached")),
            found.get("error").map(py::str).unwrap_or_default()
        );
        return 1;
    }
    match problems(&found) {
        Ok(steps) => report(&steps, "SETTINGS IMPORT CHECK", out),
        Err(stop) => stop.exit(err),
    }
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Settings' import from another browser of the Chromium family, on a clean Windows (ROADMAP P3.13, P3.14).
Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking off) Thoron is installed for the user.
There is no other browser of the family in it, so the script makes a Thorium profile the way Thorium would:
Thoron's own program started on `%LOCALAPPDATA%\Thorium\User Data`, then closed; a bookmark and a history
entry, both made up, are written into that profile by thoron-qa-sandbox-inside.exe (handed in from the PC
with `--tools`; it uses the system's own SQLite). Thoron is then started on a profile of its own with its DevTools port
open on 127.0.0.1, and through it the script uses Settings' import dialog as a person would, reading and
pressing it by its element ids, never by its words:

    listed           the dialog lists "Thorium" among the browsers it found, and not Thoron itself
    running          with Thorium running, Import shows Thoron's request to close it (a dialog of its own):
                     nothing is imported, and Thorium keeps running
    import           Thorium closed and the request's default button (Try again) pressed: the import ends
                     with success
    the data         after Thoron is closed, its profile holds the bookmark (in a folder of its own) and the
                     history entry; Thorium's profile still holds both, unchanged
    the cookie       a persistent cookie Thorium set for example.org (secure, HTTP only) is in Thoron's cookie
                     jar with its value, read through DevTools (Thorium encrypted it in its store as it does
                     every cookie; the import decrypts it with Thorium's key, which this Windows account owns)
    the start        the home page and startup pages Thorium was given in its own Settings (a web page as the
                     home page, its button shown, a startup page of its own) are Thoron's, read back from
                     Thoron's Settings
    named            the dialog, once the import has succeeded, names the two settings it changed, each with
                     its address (I5 of docs/security/THREAT_MODEL.md)
    the report       the profile holds `Thoron import report.json`: from Thorium, at least the bookmark, the
                     history entry and the cookie counted, what was left out counted, and no address or other
                     value

    thoron-qa-sandbox sandbox-settings-import-check --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
        [--tools <folder>]
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "settings-import-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}
/// Thoron's DevTools port for the import, and the Thorium profile's while it is made.
pub const PORT: u16 = 9334;
pub const THORIUM_PORT: u16 = 9335;
/// The script's `Cdp` (and `EvaluateAsync`): its buffer and how long it waited for an answer.
pub const CDP_BUFFER: usize = 1_048_576;
/// The script's `Evaluate`: its buffer.
pub const EVALUATE_BUFFER: usize = 262_144;
pub const CDP_SECONDS: f64 = 15.0;
/// The made-up settings Thorium is given: a home page and a page at its start.
pub const HOME_SET: &str = "(async () => { const s = chrome.settingsPrivate; await s.setPref('homepage', \
                            'https://example.org/thoron-home', ''); await s.setPref('homepage_is_newtabpage', false, \
                            ''); await s.setPref('browser.show_home_button', true, ''); await \
                            s.setPref('session.restore_on_startup', 4, ''); await s.setPref('session.startup_urls', \
                            ['https://example.org/thoron-start'], ''); return 'set'; })()";
/// What Thoron's settings hold afterwards, as JSON.
pub const THORON_SETTINGS: &str = "(async () => { const g = n => chrome.settingsPrivate.getPref(n).then(p => \
                                   p.value); return JSON.stringify({ home: await g('homepage'), ntp: await \
                                   g('homepage_is_newtabpage'), button: await g('browser.show_home_button'), \
                                   startup: await g('session.restore_on_startup'), pages: await \
                                   g('session.startup_urls') }); })()";

/// The browsers the dialog lists, as JSON ('no dialog' without one).
pub fn listed() -> String {
    format!(
        "(() => {{ {DIALOG} if (!d) return 'no dialog'; const s = d.shadowRoot.getElementById('browserSelect'); \
         return JSON.stringify(Array.from(s.options).map(o => o.textContent.trim())); }})()"
    )
}

/// Thorium chosen in the dialog's list: its index, -1 when it is not listed (the dialog taken to be there).
pub fn choose_thorium() -> String {
    format!(
        "(() => {{ {DIALOG} const s = d.shadowRoot.getElementById('browserSelect'); const i = \
         Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('Thorium')); if (i < 0) return -1; \
         s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; }})()"
    )
}

/// The settings the import changed, as the dialog names them, as JSON ('no list' without the list).
pub fn named_settings() -> String {
    format!(
        "(() => {{ {DIALOG} const box = d.shadowRoot.getElementById('changedSettings'); if (!box) return 'no \
         list'; return JSON.stringify({{hidden: box.hidden, items: \
         Array.from(box.querySelectorAll('.changed-setting')).map(e => e.textContent.trim().replace(/\\s+/g, ' \
         '))}}); }})()"
    )
}

/// `settings-import-logon`, what the Sandbox runs at logon (run.ps1 was): Thoron installed; a Thorium profile
/// made with a cookie and settings through DevTools, then given the made-up bookmark and history entry
/// (`settings-data write`); Settings' import used through DevTools while Thorium runs, Thorium closed and Try
/// again pressed in the request Thoron shows; both profiles read back. Each step is written to out\results.json
/// as it is reached (its time to out\trace.txt); a step that threw ends the steps with its message as `error`;
/// then the PC is shut down. Under any other account than the Sandbox's it stops at once.
pub fn logon<D: Desktop>(system: &dyn System, desktop: &D, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, desktop, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    logon::trace(system, &logon::inside_path(&["out"]), "done");
    system.stop_computer();
    0
}

#[cfg(windows)]
fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &logon::screen(), &mut io::stdout())
}

/// UI Automation is Windows' own, and so is the Sandbox.
#[cfg(not(windows))]
fn logon_main(_args: &[String]) -> u8 {
    let _ = writeln!(io::stdout(), "only inside Windows Sandbox");
    2
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
}

/// The script's `Mark`: the step reached, saved and traced.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), &format!("step: {step}"));
}

/// The script's `Cdp`: the answer as text.
fn cdp(system: &dyn System, tab: &Value, method: &str, params: Value) -> Result<String, String> {
    logon::cdp(system, tab, method, params, CDP_BUFFER, CDP_SECONDS)
}

/// The script's `EvaluateAsync`: a promise waited for.
fn evaluate_async(system: &dyn System, tab: &Value, expression: &str) -> Result<Ps, String> {
    logon::evaluate(system, tab, expression, CDP_BUFFER, CDP_SECONDS)
}

/// The script's `Evaluate`: Runtime.evaluate with no promise waited for, in a smaller buffer.
fn evaluate(system: &dyn System, tab: &Value, expression: &str) -> Result<Ps, String> {
    let params = json!({"expression": expression, "returnByValue": true});
    let text = logon::cdp(system, tab, "Runtime.evaluate", params, EVALUATE_BUFFER, CDP_SECONDS)?;
    Ok(logon::answer_value(&text))
}

/// The script's `Thoriums`: the browser's processes on the Thorium profile.
fn thoriums(system: &dyn System) -> Vec<u32> {
    logon::command_pids(system, "thoron.exe", r"Thorium\User Data")
}

/// Thorium closed as a person closes it: each of its processes' main window, then up to 30 s for them to end,
/// then 3 s.
fn close_thorium(system: &dyn System) {
    for window in system.main_windows_of(&thoriums(system)) {
        system.close_window(window);
    }
    let end = system.now_ms() + 30_000;
    while !thoriums(system).is_empty() && system.now_ms() < end {
        system.sleep(1000);
    }
    system.sleep(3000);
}

fn uia_failed(failure: Failure) -> String {
    failure.to_string()
}

/// The script's `TopWindows`: the top-level windows of these processes, in the desktop's order.
fn top_windows<D: Desktop>(desktop: &D, ids: &[u32]) -> Result<Vec<D::Element>, String> {
    let root = desktop.root().map_err(uia_failed)?;
    let mut found = Vec::new();
    for top in root.find_all(Scope::Children, Condition::True).map_err(uia_failed)? {
        if ids.contains(&top.process_id().map_err(uia_failed)?) {
            found.push(top);
        }
    }
    Ok(found)
}

/// `$windows | Where-Object { $_.Current.Name -ne ($windows | Select-Object -First 1).Current.Name } |
/// Select-Object -Last 1`, or else the last window: the request, the newest window.
fn the_request<D: Desktop>(windows: &[D::Element]) -> Result<Option<&D::Element>, String> {
    let mut other = None;
    for window in windows {
        let first = windows[0].name().map_err(uia_failed)?;
        // -ne compares texts with case ignored
        if window.name().map_err(uia_failed)?.to_lowercase() != first.to_lowercase() {
            other = Some(window);
        }
    }
    Ok(other.or(windows.last()))
}

/// `try { $request.SetFocus() } catch {}`, half a second, then Enter: the request's default button, Try again.
fn press_enter<E: Element>(system: &dyn System, request: Option<&E>) -> Result<(), String> {
    if let Some(request) = request {
        let _ = request.set_focus();
    }
    system.sleep(500);
    system.send_keys("{ENTER}")
}

/// The script's steps, in its order. Err: what threw.
fn steps<D: Desktop>(system: &dyn System, desktop: &D, r: &mut Ps) -> Result<(), String> {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let browser = logon::join(&app, "thoron.exe");
    let thorium = format!(r"{local}\Thorium\User Data");
    let thoron = logon::join(&local, r"Thoron\Import test");
    let quoted = |path: &str| format!("\"{path}\"");

    mark(system, r, "install");
    let copy = logon::join(&system.env("TEMP"), "installer.exe");
    let installer =
        logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe").ok_or(logon::NULL_PATH)?;
    if let Err(e) = system.copy(&installer, &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let args = ["--silent", "--do-not-launch-chrome"].map(String::from);
    let p = system
        .start(&copy, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(300_000));
    r.set("installed", Ps::Bool(system.exists(&browser)));

    mark(
        system,
        r,
        "a Thorium profile with a bookmark, a history entry and a cookie",
    );
    let args = [
        format!("--user-data-dir={}", quoted(&thorium)),
        "--no-first-run".into(),
        format!("--remote-debugging-port={THORIUM_PORT}"),
        "about:blank".into(),
    ];
    system
        .start(&browser, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(20_000);
    let page = logon::pages_of(logon::targets(system, THORIUM_PORT)?)
        .into_iter()
        .next();
    let expires = system.now_ms().div_euclid(1000) + 30 * 86_400;
    if let Some(page) = page {
        let cookie = json!({"name": "thoron_import", "value": "came-along", "domain": "example.org", "path": "/",
                            "secure": true, "httpOnly": true, "expires": expires});
        r.set("cookie_set", Ps::Str(cdp(system, &page, "Network.setCookie", cookie)?));
        // a navigation the browser makes, as when a person types the address (a page may not open chrome://)
        let navigated = cdp(system, &page, "Page.navigate", json!({"url": "chrome://settings/"}))?;
        r.set("thorium_navigate", Ps::Str(navigated));
        system.sleep(6000);
        let settings = logon::targets(system, THORIUM_PORT)?;
        if let Some(settings) = logon::tab_like(&settings, "chrome://settings") {
            r.set("home_set", evaluate_async(system, settings, HOME_SET)?);
        }
    }
    close_thorium(system);
    let thorium_arg = quoted(&thorium);
    r.set(
        "data_written",
        logon::run_inside(system, &["settings-data", "write", &thorium_arg])?,
    );
    r.set(
        "thorium_before",
        logon::run_inside(system, &["settings-data", "read", &thorium_arg])?,
    );

    mark(system, r, "Thorium runs; Settings import");
    let args = [
        format!("--user-data-dir={}", quoted(&thorium)),
        "--no-first-run".into(),
        "about:blank".into(),
    ];
    system
        .start(&browser, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(15_000);
    let args = [
        format!("--user-data-dir={}", quoted(&thoron)),
        "--no-first-run".into(),
        format!("--remote-debugging-port={PORT}"),
    ];
    system
        .start(&browser, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    // an address on the command line opens no chrome:// page: the first tab goes there, as when a person types it
    if let Some(first) = logon::page_tabs(system, PORT).first() {
        evaluate(system, first, GO)?;
    }
    system.sleep(8000);
    r.set("tabs_seen", logon::tab_urls(&logon::page_tabs(system, PORT)));
    let tabs = logon::page_tabs(system, PORT);
    let tab = logon::tab_like(&tabs, "chrome://settings");
    r.set("settings_open", Ps::Bool(tab.is_some()));
    if let Some(tab) = tab {
        // unlike the script: the dialog may take its time to come (then the steps go on as before)
        let end = system.now_ms() + DIALOG_LIMIT;
        while evaluate(system, tab, &dialog_there())? != Ps::Bool(true) && system.now_ms() < end {
            system.sleep(500);
        }
        r.set("listed", evaluate(system, tab, &listed())?);
        r.set("chosen", evaluate(system, tab, &choose_thorium())?);
        system.sleep(2000);
        r.set("boxes", evaluate(system, tab, &tick_boxes())?);
        let ours = logon::command_pids(system, "thoron.exe", "Import test");
        r.set("windows_before", Ps::Int(top_windows(desktop, &ours)?.len() as i64));
        r.set("import_pressed", evaluate(system, tab, &press_import())?);
        // Start-Sleep -Seconds 6, on UI Automation's clock: the request comes while it runs
        desktop.sleep(6.0);
        let windows = top_windows(desktop, &ours)?;
        r.set("windows_with_request", Ps::Int(windows.len() as i64));
        r.set("status_while_running", evaluate(system, tab, &import_status())?);
        r.set("thorium_still_runs", Ps::Bool(!thoriums(system).is_empty()));

        mark(system, r, "Thorium closed; Try again");
        close_thorium(system);
        r.set("thorium_closed", Ps::Bool(thoriums(system).is_empty()));
        // the request is the newest window: Enter presses its default button, Try again
        let request = the_request::<D>(&windows)?;
        press_enter(system, request)?;
        let end = system.now_ms() + 90_000;
        // 30 s: the import itself waits up to 16 s for the other browser's last writes (THREAT_MODEL I2)
        let mut again = system.now_ms() + 30_000;
        let mut presses = 1;
        r.set("presses", Ps::Int(presses));
        let ended = |status: &Ps| {
            let text = status.text().to_lowercase();
            // a refused import has ended too: Enter would start it again
            text.contains("succeeded") || text.contains("failed") || text.contains("refused")
        };
        let status = loop {
            system.sleep(3000);
            let status = evaluate(system, tab, &import_status())?;
            // a press the request did not get (it was not in front yet) is made again, at most twice more
            if !ended(&status) && system.now_ms() > again && presses < 3 {
                press_enter(system, request)?;
                presses += 1;
                r.set("presses", Ps::Int(presses));
                again = system.now_ms() + 30_000;
            }
            if ended(&status) || system.now_ms() >= end {
                break status;
            }
        };
        r.set("status", status);
        // the settings the import changed, named in the dialog (they show once the changed settings reach the page)
        let end = system.now_ms() + 15_000;
        loop {
            system.sleep(1000);
            let named = evaluate(system, tab, &named_settings())?;
            let shown = named.text().to_lowercase().contains("thoron-start");
            r.set("named", named);
            if shown || system.now_ms() >= end {
                break;
            }
        }
    }

    mark(system, r, "the data");
    if let Some(tab) = tab {
        r.set("thoron_settings", evaluate_async(system, tab, THORON_SETTINGS)?);
        let jar = cdp(system, tab, "Network.getAllCookies", json!({}))?.to_lowercase();
        let came = jar.contains("\"name\":\"thoron_import\"") && jar.contains("\"value\":\"came-along\"");
        r.set("cookie_in_thoron", Ps::Bool(came));
    }
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    let end = system.now_ms() + 30_000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    system.kill_named("thoron");
    system.sleep(3000);
    r.set(
        "thoron_after",
        logon::run_inside(system, &["settings-data", "read", &quoted(&thoron)])?,
    );
    let report = logon::join(&thoron, r"Default\Thoron import report.json");
    r.set(
        "report",
        Ps::Str(logon::read_text_default(system, &report).unwrap_or_default()),
    );
    r.set(
        "thorium_after",
        logon::run_inside(system, &["settings-data", "read", &thorium_arg])?,
    );
    Ok(())
}
