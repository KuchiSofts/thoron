// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-settings-import-check`: the parts of the check that do not need Windows
//! Sandbox. Its test of the data script (Python run in the Sandbox) is a test of `settings-data` here.

use std::cell::Cell;
use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::uia::fake::{Node, World};

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_import_extensions_check::{dialog_there, import_status, press_import, tick_boxes, GO};
use crate::sandbox_import_guide_check::Steps;
use crate::sandbox_settings_import_check::*;

const BOTH: &str = r#"{"bookmark": true, "history": true}"#;
const GOOD_REPORT: &str = r#"{"format": 1, "source": "Thorium", "time": "2026-11-18T05:00:00.000Z", "imported": {"bookmarks": 1, "history": 1, "passwords": 0, "cookies": 1}, "left_out": {"passwords_locked_by_chrome": 0}}"#;
const GOOD_SETTINGS: &str = r#"{"home": "https://example.org/thoron-home", "ntp": false, "button": true, "startup": 4, "pages": ["https://example.org/thoron-start"]}"#;
const GOOD_NAMED: &str = r#"{"hidden": false, "items": ["Home page: https://example.org/thoron-home", "At its start, Thoron opens: https://example.org/thoron-start"]}"#;

fn good() -> Results {
    object(json!({"installed": true, "thorium_before": BOTH, "settings_open": true,
        "listed": r#"["Microsoft Edge", "Thorium", "Bookmarks HTML File"]"#, "chosen": 1,
        "windows_before": 1, "windows_with_request": 2, "status_while_running": "inProgress",
        "thorium_still_runs": true, "thorium_closed": true, "status": "succeeded",
        "thoron_after": BOTH, "thorium_after": BOTH, "done": true, "cookie_in_thoron": true,
        "thoron_settings": GOOD_SETTINGS, "named": GOOD_NAMED, "report": GOOD_REPORT}))
}

fn count(found: &Steps) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_an_import_that_did_what_settings_says() {
    let found = problems(&good()).unwrap();
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_step_that_goes_wrong() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"thorium_before": r#"{"bookmark": true, "history": false}"#}),
            "setup",
        ),
        (
            json!({"listed": r#"["Microsoft Edge", "Bookmarks HTML File"]"#}),
            "listed",
        ),
        (json!({"listed": r#"["Thorium", "Thoron"]"#}), "listed"),
        (json!({"windows_with_request": 1}), "running"),
        (json!({"status_while_running": "succeeded"}), "running"),
        (json!({"thorium_still_runs": false}), "running"),
        (json!({"status": "failed"}), "import"),
        (json!({"thorium_closed": false}), "import"),
        (
            json!({"thoron_after": r#"{"bookmark": true, "history": false}"#}),
            "the data",
        ),
        (
            json!({"thorium_after": r#"{"bookmark": false, "history": true}"#}),
            "the data",
        ),
        (json!({"report": ""}), "the report"),
        (
            json!({"report": r#"{"format": 1, "source": "Thorium", "imported": {"bookmarks": 0, "history": 1, "cookies": 1}, "left_out": {}}"#}),
            "the report",
        ),
        (
            json!({"report": GOOD_REPORT.replace(r#""Thorium""#, r#""Thorium https://example.org/x""#)}),
            "the report",
        ),
        (
            json!({"report": GOOD_REPORT.replace(r#""Thorium""#, r#""Thorium came-along""#)}),
            "the report",
        ),
        (json!({"cookie_in_thoron": false}), "the cookie"),
        (
            json!({"thoron_settings": GOOD_SETTINGS.replace(r#""startup": 4"#, r#""startup": 5"#)}),
            "the start",
        ),
        (
            json!({"thoron_settings": GOOD_SETTINGS.replace("thoron-home", "other")}),
            "the start",
        ),
        (json!({"thoron_settings": null}), "the start"),
        (
            json!({"report": GOOD_REPORT.replace(r#""cookies": 1"#, r#""cookies": 0"#)}),
            "the cookie",
        ),
        (json!({"named": "no list"}), "named"),
        (
            json!({"named": GOOD_NAMED.replace(r#""hidden": false"#, r#""hidden": true"#)}),
            "named",
        ),
        (json!({"named": GOOD_NAMED.replace("thoron-start", "other")}), "named"),
    ];
    for (change, name) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())])).unwrap();
        assert_eq!(step(&found, name).len(), 1, "{change:?}: {found:?}");
        assert_eq!(count(&found), 1, "{change:?}: {found:?}");
    }
}

#[test]
fn test_the_data_is_made_up_and_written_by_the_inside_program_not_python() {
    // the data script is the inside program's settings-data now
    assert!(BOOKMARK.contains("example.org/thoron-import-bookmark"));
    assert!(HISTORY.contains("example.org/thoron-import-history"));
    assert_eq!(INSIDE[0].0, "settings-data");
    assert_eq!(INSIDE[1].0, LOGON);
}

#[test]
fn test_the_dialog_is_used_by_its_element_ids() {
    assert!(choose_thorium().contains("getElementById('browserSelect')"));
    assert!(listed().contains("getElementById('browserSelect')"));
    assert!(press_import().contains("getElementById('import').click()"));
    assert!(import_status().contains("importStatus_"));
    assert!(named_settings().contains("getElementById('changedSettings')"));
    assert!(named_settings().contains(".replace(/\\s+/g, ' ')"));
}

fn data(argv: &[&str]) -> (u8, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = settings_data_to(&argv, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap())
}

#[test]
fn test_the_made_up_data_is_written_and_read_as_data_py_did() {
    if !thoron_common::sqlite::available() {
        return;
    }
    let temp = Temp::new("settings-data");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    assert_eq!(
        data(&["read", &root]),
        (0, "{\"bookmark\": false, \"history\": false}\n".to_string())
    );
    {
        let db = thoron_common::sqlite::Connection::open(&profile.join("History"), false).unwrap();
        db.execute(
            "CREATE TABLE urls(id INTEGER PRIMARY KEY AUTOINCREMENT, url LONGVARCHAR, title LONGVARCHAR, \
             visit_count INTEGER DEFAULT 0 NOT NULL, typed_count INTEGER DEFAULT 0 NOT NULL, \
             last_visit_time INTEGER NOT NULL, hidden INTEGER DEFAULT 0 NOT NULL)",
        )
        .unwrap();
    }
    assert_eq!(data(&["write", &root]), (0, "written\n".to_string()));
    assert_eq!(
        data(&["read", &root]),
        (0, "{\"bookmark\": true, \"history\": true}\n".to_string())
    );
    let marks: Value = thoron_common::pyjson::loads(&fs::read_to_string(profile.join("Bookmarks")).unwrap()).unwrap();
    assert_eq!(marks["roots"]["bookmark_bar"]["children"][0]["url"], BOOKMARK);
    assert_eq!(marks["roots"]["synced"]["name"], "Mobile bookmarks");
    let db = thoron_common::sqlite::Connection::open(&profile.join("History"), true).unwrap();
    let rows = db.rows("SELECT last_visit_time FROM urls", &[]).unwrap();
    let visit = rows[0][0].as_integer().unwrap();
    // about an hour ago, in microseconds since 1601
    assert!((an_hour_ago() - visit).abs() < 60_000_000, "{visit}");
    assert_eq!(data(&["write"]).0, 2);
}

#[test]
fn test_the_errors_are_the_last_line_of_python_s_traceback() {
    if !thoron_common::sqlite::available() {
        return;
    }
    let temp = Temp::new("settings-data-errors");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    // a History without Chromium's tables: SQLite's own words, as Python's sqlite3 module gave them
    assert_eq!(
        data(&["write", &root]),
        (1, "sqlite3.OperationalError: no such table: urls\n".to_string())
    );
    assert_eq!(
        data(&["read", &root]),
        (1, "sqlite3.OperationalError: no such table: urls\n".to_string())
    );
    fs::write(
        profile.join("History"),
        "not a database at all, just text that is long enough for a header",
    )
    .unwrap();
    assert_eq!(
        data(&["read", &root]),
        (1, "sqlite3.DatabaseError: file is not a database\n".to_string())
    );
    fs::write(profile.join("Bookmarks"), b"\xff").unwrap();
    assert_eq!(
        data(&["read", &root]),
        (
            1,
            "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 0: invalid start byte\n".to_string()
        )
    );
    let (code, text) = data(&["write", &temp.path().join("none").display().to_string()]);
    assert_eq!(code, 1);
    assert!(
        text.starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"),
        "{text}"
    );
    assert!(text.ends_with("Bookmarks'\n"), "{text}");
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const THORIUM_PID: u32 = 4100;
const THORON_PID: u32 = 4000;

/// The Sandbox after the installer: Thoron's program, each start of it on a profile a process of its own,
/// DevTools' pages on both ports going where they are sent, the dialog's answers (the import done on the ninth
/// question of its state), and what settings-data prints.
fn sandbox() -> FakeSystem {
    sandbox_ending("succeeded")
}

/// The sandbox, with the import ending as `status` once Try again has been pressed twice.
fn sandbox_ending(status: &'static str) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    s.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    s.put(&format!(r"{local}\Thoron\Application\thoron.exe"), b"MZ");
    s.put(
        &format!(r"{local}\Thoron\Import test\Default\Thoron import report.json"),
        GOOD_REPORT.as_bytes(),
    );
    s.window_programs = vec![r"Application\thoron.exe"];
    s.spawns = vec![(r"Thorium\User Data", THORIUM_PID), ("Import test", THORON_PID)];
    s.merged = vec![
        ("write", b"written\r\n".to_vec()),
        (r"Thorium\User Data", BOTH.as_bytes().to_vec()),
        ("Import test", BOTH.as_bytes().to_vec()),
    ];
    s.rest = Some(Box::new(|s: &FakeSystem, url: &str| {
        if !s.running("thoron") {
            return Err("Unable to connect to the remote server".into());
        }
        let sent = s.done.borrow();
        let was_sent = |part: &str| sent.iter().any(|l| l.starts_with("send ") && l.contains(part));
        Ok(if url.contains(":9335/") {
            let url = if was_sent("9335/devtools/page/T {\"method\":\"Page.navigate\"") {
                "chrome://settings/"
            } else {
                "about:blank"
            };
            json!([{"type": "page", "url": url, "webSocketDebuggerUrl": "ws://127.0.0.1:9335/devtools/page/T"}])
        } else {
            // the message escapes ' as \u0027 (JavaScriptSerializer)
            let url = if was_sent(r"\u0027going\u0027") {
                "chrome://settings/importData"
            } else {
                "chrome://newtab/"
            };
            json!([
                {"type": "background_page", "url": "chrome://settings-x", "webSocketDebuggerUrl": "ws://x"},
                {"type": "page", "url": url, "webSocketDebuggerUrl": "ws://127.0.0.1:9334/devtools/page/1"},
            ])
        })
    }));
    let (dialog_asked, status_asked, named_asked) = (Cell::new(0), Cell::new(0), Cell::new(0));
    s.devtools = Some(Box::new(move |_: &FakeSystem, _: &str, message: &str| {
        let message: Value = thoron_common::pyjson::loads(message).unwrap();
        let answer = |value: Value| {
            thoron_qa::py::compact(&json!({"id": 1, "result": {"result": {"type": "string", "value": value}}}))
        };
        match message["method"].as_str().unwrap() {
            "Network.setCookie" => {
                assert_eq!(message["params"]["name"], json!("thoron_import"));
                assert!(message["params"]["expires"].as_i64().unwrap() > 1_764_763_200);
                return Ok(thoron_qa::py::compact(&json!({"id": 1, "result": {}})));
            }
            "Page.navigate" => return Ok(thoron_qa::py::compact(&json!({"id": 1, "result": {"frameId": "F"}}))),
            "Network.getAllCookies" => {
                let jar = json!({"id": 1, "result": {"cookies": [
                    {"name": "thoron_import", "value": "came-along", "domain": ".example.org"}]}});
                return Ok(thoron_qa::py::compact(&jar));
            }
            _ => {}
        }
        let expression = message["params"]["expression"].as_str().unwrap();
        let awaited = message["params"].get("awaitPromise").is_some();
        assert_eq!(
            awaited,
            expression == HOME_SET || expression == THORON_SETTINGS,
            "{expression}"
        );
        Ok(if expression == HOME_SET {
            answer(json!("set"))
        } else if expression == GO {
            answer(json!("going"))
        } else if expression == dialog_there() {
            dialog_asked.set(dialog_asked.get() + 1);
            answer(json!(dialog_asked.get() > 1))
        } else if expression == listed() {
            answer(json!(r#"["Microsoft Edge","Thorium","Bookmarks HTML File"]"#))
        } else if expression == choose_thorium() {
            answer(json!(1))
        } else if expression == tick_boxes() {
            answer(json!(r#"["import-dialog-history","import-dialog-bookmarks"]"#))
        } else if expression == press_import() {
            answer(json!("pressed"))
        } else if expression == import_status() {
            status_asked.set(status_asked.get() + 1);
            answer(json!(if status_asked.get() < 13 { "inProgress" } else { status }))
        } else if expression == named_settings() {
            named_asked.set(named_asked.get() + 1);
            answer(json!(if named_asked.get() < 2 { "no list" } else { GOOD_NAMED }))
        } else if expression == THORON_SETTINGS {
            answer(json!(GOOD_SETTINGS))
        } else {
            panic!("unexpected {expression}")
        })
    }));
    s
}

/// Thoron's window, the request it shows once Import is pressed, and Thorium's window.
fn desktop() -> World {
    World::new(vec![
        Node::new("main").pid(THORON_PID).named("Settings - Thoron"),
        Node::new("thorium").pid(THORIUM_PID).named("about:blank - Thorium"),
        Node::new("request")
            .pid(THORON_PID)
            .named("Thoron")
            .focusable()
            .from(6.0),
    ])
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

#[test]
fn test_the_import_waits_for_thorium_to_close_and_try_again() {
    let s = sandbox();
    let world = desktop();
    assert_eq!(logon(&s, &world, &mut Vec::new()), 0);
    let found = results(&s);
    let keys: Vec<String> = found.keys().map(|k| k.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "reached",
            "installed",
            "cookie_set",
            "thorium_navigate",
            "home_set",
            "data_written",
            "thorium_before",
            "tabs_seen",
            "settings_open",
            "listed",
            "chosen",
            "boxes",
            "windows_before",
            "import_pressed",
            "windows_with_request",
            "status_while_running",
            "thorium_still_runs",
            "thorium_closed",
            "presses",
            "status",
            "named",
            "thoron_settings",
            "cookie_in_thoron",
            "thoron_after",
            "report",
            "thorium_after",
            "done"
        ]
    );
    assert_eq!(found["home_set"], json!("set"));
    assert_eq!(found["data_written"], json!("written"));
    assert_eq!(found["tabs_seen"], json!(["chrome://settings/importData"]));
    assert_eq!(
        (found["windows_before"].clone(), found["windows_with_request"].clone()),
        (json!(1), json!(2))
    );
    // the first press was not taken: it was made once more, 30 s on
    assert_eq!(found["presses"], json!(2));
    assert_eq!(found["named"], json!(GOOD_NAMED));
    let steps = problems(&found).unwrap();
    assert_eq!(count(&steps), 0, "{steps:?}");

    // the request had the focus for each press
    assert_eq!(
        world.log().iter().filter(|l| *l == "focus Thoron").count(),
        2,
        "{:?}",
        world.log()
    );
    let done = s.done.borrow();
    assert_eq!(done.iter().filter(|l| *l == "SendWait {ENTER}").count(), 2);
    // the second press came 30 s after the first: twelve status reads before it (one while the other browser ran)
    let second = done
        .iter()
        .enumerate()
        .filter(|(_, l)| *l == "SendWait {ENTER}")
        .nth(1)
        .unwrap()
        .0;
    let reads = done[..second]
        .iter()
        .filter(|l| l.starts_with("send ") && l.contains("importStatus_"))
        .count();
    assert_eq!(reads, 12);
    // Thorium was closed by its window, twice, and Thoron ended only at the end
    assert_eq!(done.iter().filter(|l| *l == &format!("close {THORIUM_PID}")).count(), 2);
    let killed = done.iter().position(|l| l == "kill thoron").unwrap();
    let cookies = done.iter().position(|l| l.contains("Network.getAllCookies")).unwrap();
    assert!(killed > cookies);
    let local = s.env("LOCALAPPDATA");
    let inside = logon::inside_program();
    for line in [
        format!(
            r#"start {local}\Thoron\Application\thoron.exe --user-data-dir="{local}\Thorium\User Data" --no-first-run --remote-debugging-port=9335 about:blank"#
        ),
        format!(r#"{inside} settings-data write "{local}\Thorium\User Data" 2>&1"#),
        format!(r#"{inside} settings-data read "{local}\Thoron\Import test" 2>&1"#),
    ] {
        assert!(done.contains(&line), "{line}\n{done:#?}");
    }
    assert_eq!(done.last().unwrap(), "Stop-Computer -Force");
}

#[test]
fn test_a_refused_import_ends_the_wait_with_no_press_more() {
    let s = sandbox_ending("refused");
    assert_eq!(logon(&s, &desktop(), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["status"], json!("refused"));
    // the second press came 30 s on; none after the import stopped
    assert_eq!(found["presses"], json!(2));
    assert_eq!(s.done.borrow().iter().filter(|l| *l == "SendWait {ENTER}").count(), 2);
    let steps = problems(&found).unwrap();
    assert!(count(&steps) > 0, "{steps:?}");
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // Thorium's DevTools did not answer: the script did not catch it
    let mut s = sandbox();
    s.rest = Some(Box::new(|_: &FakeSystem, _: &str| {
        Err("Unable to connect to the remote server".into())
    }));
    logon(&s, &desktop(), &mut Vec::new());
    let found = results(&s);
    assert_eq!(
        found["reached"],
        json!("a Thorium profile with a bookmark, a history entry and a cookie")
    );
    assert_eq!(found["error"], json!("Unable to connect to the remote server"));

    // UI Automation could not be had
    let s = sandbox();
    logon(&s, &World::new(Vec::new()).without_root(), &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["reached"], json!("Thorium runs; Settings import"));
    assert!(found.contains_key("error"));
    assert!(!found.contains_key("windows_before"));
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    assert_eq!(logon(&s, &World::new(Vec::new()), &mut Vec::new()), 2);
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_no_network() {
    let wsb = crate::sandbox_settings_import_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe settings-import-logon</Command>"),
        "{wsb}"
    );
    assert!(wsb.contains("<Networking>Disable</Networking>"));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}

/// A report or a dialog reading of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_readings_of_another_shape_end_as_python_ended() {
    let ended = |r: Value| problems(&object(r)).map(|_| ()).map_err(|e| e.0);
    assert_eq!(
        ended(json!({"report": "[1]"})),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(json!({"report": r#"{"imported": "x", "format": 1, "source": "Thorium"}"#})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(json!({"report": r#"{"imported": {"bookmarks": "3"}, "format": 1, "source": "Thorium"}"#})),
        Err("TypeError: '>=' not supported between instances of 'str' and 'int'".into())
    );
    assert_eq!(
        ended(json!({"named": r#"{"items": 5}"#})),
        Err("TypeError: 'int' object is not iterable".into())
    );
}
