// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_settings_import_check.py: the parts of the check that do not need Windows
//! Sandbox. Its test of data.py (Python run in the Sandbox) is a test of `settings-data` here.

use std::fs;

use serde_json::{json, Value};

use super::{merge, object, Temp};
use crate::sandbox_import_guide_check::Steps;
use crate::sandbox_settings_import_check::*;
use thoron_qa::sandbox_install_check::Results;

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
    let found = problems(&good());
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
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change}: {found:?}");
        assert_eq!(count(&found), 1, "{change}: {found:?}");
    }
}

#[test]
fn test_the_data_script_is_python_and_writes_only_made_up_data() {
    // data.py is the inside program's settings-data now
    assert!(BOOKMARK.contains("example.org/thoron-import-bookmark"));
    assert!(HISTORY.contains("example.org/thoron-import-history"));
    assert!(!RUN.to_lowercase().contains("python"));
    assert_eq!(RUN.matches("Inside @('settings-data', ").count(), 4);
    assert_eq!(INSIDE[0].0, "settings-data");
}

#[test]
fn test_the_dialog_is_used_by_its_element_ids() {
    for element in ["'browserSelect'", "'import'", "importStatus_"] {
        assert!(RUN.contains(element), "{element}");
    }
    assert!(RUN.contains("SendWait('{ENTER}')")); // the request's default button, not its words
}

#[test]
fn test_thorium_is_closed_the_way_a_person_closes_it() {
    assert!(RUN.contains("CloseMainWindow()"));
    let thorium_part = RUN
        .split("Mark 'Thorium closed; Try again'")
        .nth(1)
        .unwrap()
        .split("Mark 'the data'")
        .next()
        .unwrap();
    assert!(!thorium_part.contains("Stop-Process"));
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
    let marks: Value = serde_json::from_str(&fs::read_to_string(profile.join("Bookmarks")).unwrap()).unwrap();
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
