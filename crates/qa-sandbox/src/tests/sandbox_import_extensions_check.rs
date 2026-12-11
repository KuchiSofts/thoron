// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-import-extensions-check`: what the check makes of the Sandbox's results (I5
//! of the threat model). Its test of the data script (Python run in the Sandbox) is a test of `extensions-data` here.

use std::cell::Cell;
use std::fs;
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::uia::fake::{Node, World};

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon::{self, System};
use crate::sandbox_import_extensions_check::*;

fn good() -> Results {
    object(json!({
        "installed": true, "done": true,
        "thorium_before": thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": null, "state": 1})),
        "status": "succeeded",
        "report": thoron_qa::py::compact(&json!({"format": 1, "source": "Thorium", "imported": {"extensions_to_install_from_the_store": 1},
                         "left_out": {}})),
        "extension": thoron_qa::py::compact(&json!([{"name": "Dark Reader", "state": "DISABLED", "location": "FROM_STORE"}])),
        "thoron_after": thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": [REMOTE_INSTALL], "state": null})),
        "menu": ["Dark Reader was added remotely"], "bubble": [],
        "thorium_after": thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": null, "state": 1})),
    }))
}

fn failures(changes: Value) -> Vec<String> {
    problems(&merge(&[&good(), &object(changes)]))
        .unwrap()
        .into_iter()
        .flat_map(|(_, issues)| issues)
        .collect()
}

#[test]
fn test_a_good_run_passes() {
    assert_eq!(failures(json!({})), Vec::<String>::new());
}

#[test]
fn test_an_extension_that_is_on_fails() {
    let found =
        failures(json!({"extension": thoron_qa::py::compact(&json!([{"name": "Dark Reader", "state": "ENABLED"}]))}));
    assert!(found.iter().any(|f| f.contains("not off")), "{found:?}");
}

#[test]
fn test_another_disable_reason_is_not_enough() {
    let found = failures(
        json!({"thoron_after": thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": [1 << 2]}))}),
    );
    assert!(found.iter().any(|f| f.contains("remote install")), "{found:?}");
}

#[test]
fn test_the_menu_must_name_the_extension() {
    let found = failures(json!({"menu": ["Other was added remotely"], "bubble": "Settings"}));
    assert!(
        found.iter().any(|f| f.contains("no menu entry names 'Dark Reader'")),
        "{found:?}"
    );
    assert_eq!(
        failures(json!({"menu": [], "bubble": "Dark Reader was added remotely"})),
        Vec::<String>::new()
    );
}

#[test]
fn test_no_extension_from_the_store_and_no_count_fail() {
    let found = failures(json!({"extension": "[]", "report": thoron_qa::py::compact(&json!({"imported": {}}))}));
    assert!(
        found.iter().any(|f| f.contains("did not come from the store")),
        "{found:?}"
    );
    assert!(found.iter().any(|f| f.contains("counts no extension")), "{found:?}");
}

#[test]
fn test_the_source_must_keep_it() {
    let found = failures(json!({"thorium_after": thoron_qa::py::compact(&json!({"listed": false}))}));
    assert!(
        found.iter().any(|f| f.contains("Thorium's profile no longer lists")),
        "{found:?}"
    );
}

#[test]
fn test_the_steps_name_the_extension_and_run_extensions_data_not_python() {
    // the data script is the inside program's extensions-data now
    assert_eq!(INSIDE[0].0, "extensions-data");
    assert_eq!(INSIDE[1].0, LOGON);
    assert!(extension_info().contains(&format!("e.id === '{EXTENSION}'")));
}

fn data(argv: &[&str]) -> (u8, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let mut out = Vec::new();
    let code = extensions_data_to(&argv, &mut out, &mut Vec::new());
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn test_the_entry_is_written_and_read_as_data_py_did() {
    let temp = Temp::new("extensions-data");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    // nothing there yet: not listed
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": false, \"disable_reasons\": null, \"state\": null}\n".to_string()
        )
    );
    fs::write(profile.join("Preferences"), r#"{"browser": {"x": 1}}"#).unwrap();
    assert_eq!(data(&["write", &root]), (0, "written\n".to_string()));
    let written = fs::read_to_string(profile.join("Preferences")).unwrap();
    assert_eq!(
        written,
        format!(
            "{{\"browser\": {{\"x\": 1}}, \"extensions\": {{\"settings\": {{\"{EXTENSION}\": {{\"location\": 1, \
             \"from_webstore\": true, \"state\": 1, \"was_installed_by_default\": false, \"creation_flags\": 9, \
             \"path\": \"{EXTENSION}/4.9.0_0\"}}}}}}}}"
        )
    );
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": null, \"state\": 1}\n".to_string()
        )
    );
    // Secure Preferences comes first, where Chromium keeps the entry on Windows
    let secure = json!({"extensions": {"settings": {EXTENSION: {"disable_reasons": [REMOTE_INSTALL], "state": 0}}}});
    fs::write(profile.join("Secure Preferences"), thoron_qa::py::compact(&secure)).unwrap();
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": [2048], \"state\": 0}\n".to_string()
        )
    );
    assert_eq!(data(&["read"]).0, 2);
}

fn data_err(argv: &[&str]) -> (u8, String, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = extensions_data_to(&argv, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_the_preferences_keep_what_python_kept_and_fail_where_it_failed() {
    let temp = Temp::new("extensions-data-python");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    // json.loads and json.dumps of the data script: integers of any size, NaN, lone surrogates kept as they were
    fs::write(
        profile.join("Preferences"),
        r#"{"b": 123456789012345678901234567890, "n": NaN, "s": "\ud800", "e": 1e100}"#,
    )
    .unwrap();
    assert_eq!(data(&["write", &root]), (0, "written\n".to_string()));
    let written = fs::read_to_string(profile.join("Preferences")).unwrap();
    assert!(
        written.starts_with(r#"{"b": 123456789012345678901234567890, "n": NaN, "s": "\ud800", "e": 1e+100, "#),
        "{written}"
    );
    // where the data script stopped with a traceback: its last line, exit status 1
    let cases = [
        (
            "[1]",
            "write",
            "AttributeError: 'list' object has no attribute 'setdefault'",
        ),
        (
            r#"{"extensions": null}"#,
            "write",
            "AttributeError: 'NoneType' object has no attribute 'setdefault'",
        ),
        (
            r#"{"extensions": {"settings": [1]}}"#,
            "write",
            "TypeError: list indices must be integers or slices, not str",
        ),
        (
            r#"{"extensions": {"settings": "x"}}"#,
            "write",
            "TypeError: 'str' object does not support item assignment",
        ),
        ("[1]", "read", "AttributeError: 'list' object has no attribute 'get'"),
        (
            r#"{"extensions": 5}"#,
            "read",
            "AttributeError: 'int' object has no attribute 'get'",
        ),
        (
            &format!(r#"{{"extensions": {{"settings": {{"{EXTENSION}": [1]}}}}}}"#),
            "read",
            "AttributeError: 'list' object has no attribute 'get'",
        ),
        (
            "{nope",
            "read",
            "json.decoder.JSONDecodeError: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
    ];
    for (text, mode, last) in cases {
        fs::write(profile.join("Preferences"), text).unwrap();
        assert_eq!(
            data_err(&[mode, &root]),
            (1, String::new(), format!("{last}\n")),
            "{text}"
        );
    }
    // a falsy entry is listed, with nothing known of it
    fs::write(
        profile.join("Preferences"),
        format!(r#"{{"extensions": {{"settings": {{"{EXTENSION}": 0}}}}}}"#),
    )
    .unwrap();
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": null, \"state\": null}\n".to_string()
        )
    );
    // no profile folder: the file cannot be written
    let (code, _, err) = data_err(&["write", &temp.path().join("none").display().to_string()]);
    assert_eq!(code, 1);
    assert!(
        err.starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"),
        "{err}"
    );
}

#[test]
fn test_the_menu_entries_are_printed_as_python_printed_them() {
    // `_names()` keeps what it is given (a dict as its keys), and the problem prints them as Python's list did
    let found = failures(json!({"menu": {"Other": 1}, "bubble": ["More"]}));
    assert!(
        found.contains(&"no menu entry names 'Dark Reader' as added remotely: ['Other', 'More']".to_string()),
        "{found:?}"
    );
    // `name in s` of an entry that is a number: Python 3.12's TypeError ends the check
    let r = merge(&[&good(), &object(json!({"menu": {"Other": 1}, "bubble": [1, null]}))]);
    assert_eq!(
        problems(&r).map(|_| ()).map_err(|e| e.0),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        failures(json!({"menu": {"Dark Reader was added remotely": 1}, "bubble": []})),
        Vec::<String>::new()
    );
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const WINDOW: i32 = 50032;
const MENU_ITEM: i32 = 50011;
const ADDED_REMOTELY: &str = "Dark Reader was added remotely";

fn thorium_reading() -> Vec<u8> {
    thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": null, "state": 1})).into_bytes()
}

/// DevTools' answer to Runtime.evaluate, as Chrome sends it.
fn answer(value: Value) -> String {
    thoron_qa::py::compact(&json!({"id": 1, "result": {"result": {"type": "string", "value": value}}}))
}

/// The Sandbox after the installer: Thoron's program, a browser on the import's profile and one on another,
/// the pages DevTools lists (Settings once the first tab is sent there, chrome://extensions once it is opened),
/// and what extensions-data prints.
fn sandbox() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    s.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    s.put(&format!(r"{local}\Thoron\Application\thoron.exe"), b"MZ");
    let report = json!({"format": 1, "source": "Thorium", "imported": {"extensions_to_install_from_the_store": 1},
                        "left_out": {}});
    s.put(
        &format!(r"{local}\Thoron\Import test\Default\Thoron import report.json"),
        thoron_qa::py::compact(&report).as_bytes(),
    );
    s.window_programs = vec![r"Application\thoron.exe"];
    s.statuses = vec![(STORE_URL, 200)];
    s.merged = vec![
        ("write", b"written\n".to_vec()),
        (r"Thorium\User Data", thorium_reading()),
        (
            "Import test",
            thoron_qa::py::compact(&json!({"listed": true, "disable_reasons": [REMOTE_INSTALL], "state": null}))
                .into_bytes(),
        ),
    ];
    *s.command_lines.borrow_mut() = vec![
        (
            "thoron.exe",
            4100,
            format!(r#""{local}\Thoron\Application\thoron.exe" --user-data-dir="{local}\Thorium\User Data""#),
        ),
        (
            "thoron.exe",
            4000,
            format!(r#""{local}\Thoron\Application\thoron.exe" --user-data-dir="{local}\Thoron\Import test""#),
        ),
    ];
    let settings = Cell::new(false);
    s.rest = Some(Box::new(move |s: &FakeSystem, _: &str| {
        if !s.running("thoron") {
            return Err("Unable to connect to the remote server".into());
        }
        if s.done.borrow().iter().any(|l| l.contains("make-believe: settings")) {
            settings.set(true);
        }
        let first = if settings.get() {
            "chrome://settings/importData"
        } else {
            "chrome://newtab/"
        };
        let mut tabs =
            vec![json!({"type": "page", "url": first, "webSocketDebuggerUrl": "ws://127.0.0.1:9334/devtools/page/1"})];
        if s.done
            .borrow()
            .iter()
            .any(|l| l.starts_with("PUT http://127.0.0.1:9334/json/new?chrome://extensions/"))
        {
            tabs.push(json!({"type": "page", "url": "chrome://extensions/",
                             "webSocketDebuggerUrl": "ws://127.0.0.1:9334/devtools/page/2"}));
        }
        Ok(Value::List(tabs))
    }));
    let (dialog_asked, status_asked, info_asked) = (Cell::new(0), Cell::new(0), Cell::new(0));
    s.devtools = Some(Box::new(move |s: &FakeSystem, _: &str, message: &str| {
        let message: Value = thoron_common::pyjson::loads(message).unwrap();
        assert_eq!(message["params"]["awaitPromise"], json!(true));
        let expression = message["params"]["expression"].as_str().unwrap().to_string();
        Ok(if expression == GO {
            s.done.borrow_mut().push("make-believe: settings".into());
            answer(json!("going"))
        } else if expression == dialog_there() {
            dialog_asked.set(dialog_asked.get() + 1);
            answer(json!(dialog_asked.get() > 1))
        } else if expression == choose() {
            answer(json!(1))
        } else if expression == tick_boxes() {
            answer(json!("[\"import-dialog-history\",\"import-dialog-extensions\"]"))
        } else if expression == press_import() {
            answer(json!("pressed"))
        } else if expression == import_status() {
            status_asked.set(status_asked.get() + 1);
            answer(json!(if status_asked.get() < 3 {
                "inProgress"
            } else {
                "succeeded"
            }))
        } else if expression == extension_info() {
            info_asked.set(info_asked.get() + 1);
            if info_asked.get() < 2 {
                answer(json!("[]"))
            } else {
                answer(json!(thoron_qa::py::compact(
                    &json!([{"name": "Dark Reader", "state": "DISABLED", "location": "FROM_STORE"}])
                )))
            }
        } else {
            panic!("unexpected {expression}")
        })
    }));
    s
}

/// Thoron's window and its menu (both the import's browser), and another browser's window.
fn desktop() -> World {
    World::new(vec![
        Node::new("")
            .pid(4100)
            .named("Thorium")
            .kind(WINDOW)
            .with(vec![Node::new("").pid(4100).named("Other added remotely")]),
        Node::new("")
            .pid(4000)
            .named("New Tab - Thoron")
            .kind(WINDOW)
            .focusable()
            .with(vec![
                Node::new("").pid(4000).named(ADDED_REMOTELY).kind(MENU_ITEM),
                Node::new("").pid(4000).named("Settings"),
            ]),
        Node::new("").pid(4000).kind(WINDOW).with(vec![
            Node::new("").pid(4000).named(ADDED_REMOTELY).kind(MENU_ITEM),
            Node::new("")
                .pid(4000)
                .named("dark reader WAS ADDED REMOTELY")
                .kind(MENU_ITEM),
        ]),
    ])
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

#[test]
fn test_the_import_the_store_and_the_menu_are_followed() {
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
            "store_reachable",
            "written",
            "thorium_before",
            "chosen",
            "boxes",
            "import_pressed",
            "status",
            "extension",
            "bubble",
            "menu",
            "report",
            "thoron_after",
            "thorium_after",
            "done"
        ]
    );
    assert_eq!(found["store_reachable"], json!(200));
    assert_eq!(found["written"], json!("written"));
    assert_eq!(found["chosen"], json!(1));
    assert_eq!(found["status"], json!("succeeded"));
    // each name once, a different case kept apart, and never another browser's
    let names = json!([ADDED_REMOTELY, "dark reader WAS ADDED REMOTELY"]);
    assert_eq!(found["bubble"], names);
    assert_eq!(found["menu"], names);
    // and the check finds nothing wrong
    let issues: Vec<String> = problems(&found).unwrap().into_iter().flat_map(|(_, v)| v).collect();
    assert_eq!(issues, Vec::<String>::new());

    let done = s.done.borrow();
    let inside = logon::inside_program();
    let local = s.env("LOCALAPPDATA");
    let lines: Vec<&String> = done
        .iter()
        .filter(|l| {
            l.starts_with(&inside) || l.starts_with("SendWait") || l.starts_with("PUT") || l.starts_with("status")
        })
        .collect();
    assert_eq!(
        lines,
        [
            &format!("status {STORE_URL} -TimeoutSec 20"),
            &format!(r#"{inside} extensions-data write "{local}\Thorium\User Data" 2>&1"#),
            &format!(r#"{inside} extensions-data read "{local}\Thorium\User Data" 2>&1"#),
            &"PUT http://127.0.0.1:9334/json/new?chrome://extensions/ -TimeoutSec 10".to_string(),
            &"SendWait %f".to_string(),
            &"SendWait {ESC}".to_string(),
            &format!(r#"{inside} extensions-data read "{local}\Thoron\Import test" 2>&1"#),
            &format!(r#"{inside} extensions-data read "{local}\Thorium\User Data" 2>&1"#),
        ]
    );
    // the dialog was waited for once, the status asked until it ended, the store until the extension came
    let asked = |part: &str| {
        done.iter()
            .filter(|l| l.starts_with("send ") && l.contains(part))
            .count()
    };
    assert_eq!(asked("return !!d;"), 2);
    assert_eq!(asked("String(d.importStatus_)"), 3);
    assert_eq!(asked("getExtensionsInfo"), 2);
    assert!(world.log().iter().any(|l| l.contains("focus")), "{:?}", world.log());
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // the program for extensions-data is not there
    let mut s = sandbox();
    s.not_starting = vec![logon::inside_program()];
    assert_eq!(logon(&s, &desktop(), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["reached"], json!("a Thorium profile with a store extension"));
    assert!(
        found["error"].as_str().unwrap().contains("is not recognized"),
        "{:?}",
        found["error"]
    );
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");

    // UI Automation could not be had
    let s = sandbox();
    let world = World::new(Vec::new()).without_root();
    assert_eq!(logon(&s, &world, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["reached"], json!("the menu"));
    assert!(found.contains_key("error"));
    assert!(!found.contains_key("bubble"));

    // no answer from the store: why, in words
    let mut s = sandbox();
    s.statuses = vec![(STORE_URL, 404)];
    assert_eq!(
        store_reachable(&s),
        Ps::from("The remote server returned an error: (404) Not Found.")
    );
    s.statuses = Vec::new();
    assert_eq!(store_reachable(&s), Ps::from("Unable to connect to the remote server"));
}

#[test]
fn test_answers_are_read_as_convertfrom_json_reads_them() {
    assert_eq!(logon::answer_value(&answer(json!("x"))), Ps::from("x"));
    assert_eq!(
        logon::answer_value(r#"{"id":1,"result":{"result":{"type":"number","value":-2}}}"#),
        Ps::Int(-2)
    );
    // no value (a promise that threw) is $null, a text that is not JSON is kept, and an empty one is $null
    assert_eq!(
        logon::answer_value(r#"{"id":1,"result":{"result":{"type":"object"}}}"#),
        Ps::Null
    );
    assert_eq!(logon::answer_value("{\"id\":1,\"res"), Ps::from("{\"id\":1,\"res"));
    assert_eq!(logon::answer_value(""), Ps::Null);
}

#[test]
fn test_keys_are_typed_as_sendkeys_types_them() {
    let alt_f = logon::key_strokes("%f").unwrap();
    assert_eq!(alt_f, [(0x12, false), (0x46, false), (0x46, true), (0x12, true)]);
    assert_eq!(logon::key_strokes("{ESC}").unwrap(), [(0x1B, false), (0x1B, true)]);
    assert_eq!(logon::key_strokes("{ENTER}").unwrap(), logon::key_strokes("~").unwrap());
    assert_eq!(
        logon::key_strokes("A").unwrap(),
        [(0x10, false), (0x41, false), (0x41, true), (0x10, true)]
    );
    assert!(logon::key_strokes("{F13}").is_err());
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    assert_eq!(logon(&s, &World::new(Vec::new()), &mut Vec::new()), 2);
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_its_network_on() {
    let wsb = crate::sandbox_import_extensions_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe import-extensions-logon</Command>"),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}

/// A report or a page answer of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let ended = |r: Value| problems(&object(r)).map(|_| ()).map_err(|e| e.0);
    assert_eq!(
        ended(json!({"report": "[1]"})),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(json!({"extension": r#"["x"]"#})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(json!({"extension": r#"[{"name": 5, "state": "DISABLED"}]"#, "menu": ["x added remotely"]})),
        Err("TypeError: 'in <string>' requires string as left operand, not int".into())
    );
    assert_eq!(
        ended(json!({"report": r#"{"imported": {"extensions_to_install_from_the_store": null}}"#})),
        Err("TypeError: '>=' not supported between instances of 'NoneType' and 'int'".into())
    );
}
