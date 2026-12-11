// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-import-tabs-check`: open tabs and extensions in Settings' import (ROADMAP
//! P3.22, P3.14): the browsers made for the Sandbox, the comparison of their windows with Thoron's session, and the
//! reading of the results; and the page server handed in, not Python.

use std::cell::Cell;
use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::FakeSystem;
use super::{object, Temp};
use crate::logon::{self, System};
use crate::sandbox_import_extensions_check::{choose_browser, dialog_there, press_import};
use crate::sandbox_import_guide_check::Steps;
use crate::sandbox_import_tabs_check::*;

fn read_json(path: &std::path::Path) -> Value {
    thoron_common::pyjson::loads(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Thoron's session after all six imports, as the session reader reads it: every source window, with new ids for
/// windows, tabs and groups, the Settings window besides.
fn thoron_session() -> Value {
    let mut windows = Vec::new();
    for (_, name, _, _) in SOURCES {
        let reading = read_json(&golden().join(name).join("expected.json"));
        for w in reading["session"]["windows"].as_array().unwrap() {
            let mut w = w.clone();
            let mut renewed = Map::new();
            for (i, g) in w["groups"].as_array().unwrap().iter().enumerate() {
                renewed.insert(py_key(&g["id"]).into(), json!(format!("{:032x}", i + 99)));
            }
            for g in w["groups"].as_array_mut().unwrap() {
                g["id"] = renewed[&py_key(&g["id"])].clone();
            }
            for t in w["tabs"].as_array_mut().unwrap() {
                let group = renewed.get(&py_key(&t["group"])).cloned().unwrap_or(Value::Null);
                t["group"] = group;
            }
            w["show_state"] = json!("normal");
            windows.push(w);
        }
    }
    let settings = json!({"type": "normal", "selected_tab": 0, "groups": [], "tabs": [
        {"pinned": false, "group": null, "current": 0,
         "navigations": [{"index": 0, "url": "chrome://settings/importData", "title": "Settings"}]}]});
    windows.insert(0, settings);
    json!({"session": {"windows": windows}})
}

/// A group id as a key of `renewed` (None for a tab without a group, which is never one of the groups' ids).
fn py_key(id: &Value) -> String {
    match id {
        Value::Null => "\u{0}none".to_string(),
        other => thoron_qa::py::compact(other),
    }
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_each_browser_keeps_its_profile_where_it_does() {
    let temp = Temp::new("sources");
    let d = temp.path();
    let listed = make_sources(d).unwrap();
    let names: Vec<&str> = listed.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, SOURCES.iter().map(|s| s.0).collect::<Vec<_>>());
    assert_eq!(listed.last().unwrap()["name"], "Chrome");
    let chrome = d.join("chrome");
    let state = read_json(&chrome.join("Local State"));
    assert!(state["profile"]["info_cache"].get("Default").is_some());
    let sessions = |folder: &std::path::Path, prefix: &str| {
        fs::read_dir(folder)
            .map(|entries| {
                entries
                    .filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with(prefix))
                    .count()
            })
            .unwrap_or(0)
    };
    assert!(sessions(&chrome.join("Default/Sessions"), "Session_") > 0);
    let prefs = read_json(&chrome.join("Default/Preferences"));
    let settings = &prefs["extensions"]["settings"];
    assert_eq!(settings[STORE_EXTENSION]["from_webstore"], true);
    assert_eq!(settings[UNPACKED_EXTENSION]["location"], 4);
    let opera = d.join("opera"); // its only profile is the folder itself
    assert!(opera.join("Preferences").is_file() && sessions(&opera.join("Sessions"), "Session_") > 0);
    assert_eq!(sessions(&d.join("edge/Default/Sessions"), "Tabs_"), 0);
}

#[test]
fn test_every_source_window_with_new_ids_passes() {
    let reading = thoron_qa::py::compact(&thoron_session());
    assert_eq!(
        compare_tabs(&expected_windows().unwrap(), &reading),
        Vec::<String>::new()
    );
    assert_eq!(expected_windows().unwrap().len(), 10);
}

#[test]
fn test_what_did_not_come_over_as_it_was_is_found() {
    type Change = fn(&mut Value);
    let cases: [(&str, Change); 10] = [
        ("a window", |s| {
            s["session"]["windows"].as_array_mut().unwrap().pop();
        }),
        ("order", |s| {
            s["session"]["windows"][1]["tabs"].as_array_mut().unwrap().reverse()
        }),
        ("pinned", |s| {
            s["session"]["windows"][1]["tabs"][0]["pinned"] = json!(false)
        }),
        ("colour", |s| {
            s["session"]["windows"][1]["groups"][0]["color"] = json!("pink")
        }),
        ("collapsed", |s| {
            s["session"]["windows"][1]["groups"][1]["collapsed"] = json!(false)
        }),
        ("group name", |s| {
            s["session"]["windows"][1]["groups"][0]["title"] = json!("Other")
        }),
        ("history", |s| {
            s["session"]["windows"][1]["tabs"][1]["navigations"]
                .as_array_mut()
                .unwrap()
                .pop();
        }),
        ("current", |s| {
            s["session"]["windows"][1]["tabs"][1]["current"] = json!(0)
        }),
        ("selected", |s| s["session"]["windows"][1]["selected_tab"] = json!(0)),
        ("no group", |s| {
            s["session"]["windows"][1]["tabs"][1]["group"] = Value::Null
        }),
    ];
    for (name, change) in cases {
        let mut session = thoron_session();
        change(&mut session);
        assert_ne!(
            compare_tabs(&expected_windows().unwrap(), &thoron_qa::py::compact(&session)),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn test_an_extra_window_of_the_test_pages_is_found() {
    let mut session = thoron_session();
    let copy = session["session"]["windows"][1].clone();
    session["session"]["windows"].as_array_mut().unwrap().push(copy);
    assert_eq!(
        compare_tabs(&expected_windows().unwrap(), &thoron_qa::py::compact(&session)).len(),
        1
    );
    assert_eq!(compare_tabs(&expected_windows().unwrap(), "not json").len(), 1);
}

fn found() -> Results {
    let imports: Map = SOURCES
        .iter()
        .map(|s| (s.0.to_string(), json!({"status": "succeeded"})))
        .collect();
    object(json!({
        "installed": true, "done": true,
        "imports": imports,
        "session": thoron_qa::py::compact(&thoron_session()),
        "extensions": thoron_qa::py::compact(&json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE",
                              "reasons": {"suspiciousInstall": false, "blockedByPolicy": false}}])),
        "report": py_dumps(&json!({"format": 1, "imported": {"open_tabs": 7, "extensions_to_install_from_the_store": 1},
                                   "left_out": {"extensions_not_from_the_store": 1}})),
    }))
}

fn py_dumps(value: &Value) -> String {
    thoron_qa::py::dumps(value)
}

#[test]
fn test_a_good_run_passes() {
    let found = problems(&found()).unwrap();
    assert!(found.iter().all(|(_, v)| v.is_empty()), "{found:?}");
}

#[test]
fn test_each_failure_is_named() {
    let mut opera_failed = found();
    opera_failed.get_mut("imports").unwrap()["Opera"]["status"] = json!("failed");
    let mut no_extensions = found();
    no_extensions.insert("extensions".into(), json!("[]"));
    let mut report_short = found();
    report_short.insert("report".into(), json!(py_dumps(&json!({"imported": {"open_tabs": 2}}))));
    for (name, case) in [
        ("imported", opera_failed),
        ("extensions", no_extensions),
        ("the report", report_short),
    ] {
        assert!(!step(&problems(&case).unwrap(), name).is_empty(), "{name}");
    }
    let mut both = found();
    both.insert(
        "extensions".into(),
        json!(thoron_qa::py::compact(
            &json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE",
                      "reasons": {"blockedByPolicy": true}},
                     {"id": UNPACKED_EXTENSION, "state": "ENABLED", "location": "UNPACKED"}])
        )),
    );
    assert_eq!(step(&problems(&both).unwrap(), "extensions").len(), 2);
    let mut named = found();
    let report = named["report"]
        .as_str()
        .unwrap()
        .replace(r#""format": 1"#, r#""format": 1, "x": "http://127.0.0.1:47615/p/a""#);
    named.insert("report".into(), json!(report));
    assert!(!step(&problems(&named).unwrap(), "the report").is_empty());
}

#[test]
fn test_a_window_is_printed_as_python_prints_its_tuple() {
    let window = json!({"selected_tab": 1, "groups": [{"id": "g", "title": "Work", "color": "blue", "collapsed": true}],
        "tabs": [{"pinned": true, "group": "g", "current": 0, "navigations": [{"url": "http://127.0.0.1:1/p/a"}]},
                 {"pinned": false, "group": null, "current": 1,
                  "navigations": [{"url": "http://127.0.0.1:1/p/b"}, {"url": "http://127.0.0.1:1/p/c"}]}]});
    assert_eq!(
        shape(&window).repr(),
        "(1, ((True, ('Work', 'blue', True), 0, ('http://127.0.0.1:1/p/a',)), \
         (False, None, 1, ('http://127.0.0.1:1/p/b', 'http://127.0.0.1:1/p/c'))))"
    );
    assert!(is_source_window(&window));
    assert!(!is_source_window(
        &json!({"tabs": [{"navigations": [{"url": "chrome://newtab/"}]}]})
    ));
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const SOURCES_IN: &str = r"C:\ThoronTest\in\sources";

/// The Sandbox after the installer: Thoron's program, the browsers' folders as the PC side hands them in (and
/// Edge's own folder already there), the page that DevTools lists going where it is sent, the import's answers,
/// and the session reader's reading.
fn sandbox() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    s.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    s.put(&format!(r"{local}\Thoron\Application\thoron.exe"), b"MZ");
    let listed: Vec<Value> = SOURCES
        .iter()
        .map(|(name, folder, user_data, _)| json!({"name": name, "folder": folder, "user_data": user_data}))
        .collect();
    s.put(
        r"C:\ThoronTest\in\sources.json",
        thoron_qa::py::compact(&Value::List(listed)).as_bytes(),
    );
    for (_, folder, _, single) in SOURCES {
        let profile = if single { String::new() } else { r"\Default".to_string() };
        s.put(&format!(r"{SOURCES_IN}\{folder}\Local State"), b"{}");
        s.put(&format!(r"{SOURCES_IN}\{folder}{profile}\Preferences"), b"new");
        s.put(&format!(r"{SOURCES_IN}\{folder}{profile}\Sessions\Session_2"), b"s");
        s.put(&format!(r"{SOURCES_IN}\{folder}{profile}\Sessions\Session_13"), b"s");
    }
    // Edge makes its own folder in a new Windows
    s.put(
        &format!(r"{local}\Microsoft\Edge\User Data\Default\Preferences"),
        b"old",
    );
    s.put(&format!(r"{local}\Microsoft\Edge\User Data\Default\Old"), b"kept");
    let report = json!({"format": 1, "imported": {"open_tabs": 7, "extensions_to_install_from_the_store": 1},
                        "left_out": {"extensions_not_from_the_store": 1}});
    s.put(
        &format!(r"{local}\Thoron\Import tabs test\Default\Thoron import report.json"),
        thoron_qa::py::compact(&report).as_bytes(),
    );
    s.window_programs = vec![r"Application\thoron.exe"];
    s.unresolved.set(2);
    // the installer, the page server, Thoron, then the session reader
    s.printed_by_start = vec![(3, thoron_qa::py::compact(&thoron_session()).into_bytes(), Vec::new())];
    s.rest = Some(Box::new(|s: &FakeSystem, url: &str| {
        if !s.running("thoron") {
            return Err("Unable to connect to the remote server".into());
        }
        if url.ends_with("/json/version") {
            return Ok(json!({"Browser": "Thoron", "webSocketDebuggerUrl": "ws://127.0.0.1:9334/devtools/browser/b"}));
        }
        let sent = s.done.borrow();
        let last = sent.iter().rev().find(|l| l.contains("\"Page.navigate\""));
        let url = match last {
            Some(line) if line.contains("chrome://extensions/") => "chrome://extensions/",
            Some(_) => "chrome://settings/importData",
            None => "chrome://newtab/",
        };
        Ok(json!([
            {"type": "service_worker", "url": "chrome-extension://x/sw.js", "webSocketDebuggerUrl": "ws://w"},
            {"type": "page", "url": url, "webSocketDebuggerUrl": "ws://127.0.0.1:9334/devtools/page/1"},
        ]))
    }));
    let (dialog_asked, status_asked) = (Cell::new(0), Cell::new(0));
    s.devtools = Some(Box::new(move |s: &FakeSystem, _: &str, message: &str| {
        let message: Value = thoron_common::pyjson::loads(message).unwrap();
        let answer = |value: Value| {
            thoron_qa::py::compact(&json!({"id": 1, "result": {"result": {"type": "string", "value": value}}}))
        };
        match message["method"].as_str().unwrap() {
            "Page.navigate" => return Ok(thoron_qa::py::compact(&json!({"id": 1, "result": {"frameId": "1"}}))),
            "Browser.close" => {
                s.browsers.set(0);
                return Ok(thoron_qa::py::compact(&json!({"id": 1, "result": {}})));
            }
            _ => {}
        }
        assert_eq!(message["params"]["awaitPromise"], json!(true));
        let expression = message["params"]["expression"].as_str().unwrap();
        if let Some(i) = SOURCES.iter().position(|(name, ..)| expression == choose_browser(name)) {
            return Ok(answer(json!(i)));
        }
        if let Some((name, ..)) = SOURCES.iter().find(|(name, ..)| expression == tick_boxes(name)) {
            let ticked = if *name == "Chrome" {
                "[\"importDialogOpenTabs\",\"importDialogExtensions\"]"
            } else {
                "[\"importDialogOpenTabs\"]"
            };
            return Ok(answer(json!(ticked)));
        }
        Ok(if expression == dialog_there() {
            dialog_asked.set(dialog_asked.get() + 1);
            answer(json!(dialog_asked.get() > 1))
        } else if expression == press_import() {
            answer(json!("pressed"))
        } else if expression == import_status() {
            status_asked.set(status_asked.get() + 1);
            answer(json!(if status_asked.get() % 2 == 1 {
                "inProgress"
            } else {
                "succeeded"
            }))
        } else if expression == EXTENSIONS_READY {
            answer(json!(true))
        } else if expression == EXTENSIONS_INFO {
            let listed = json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE",
                                 "reasons": {"suspiciousInstall": false, "blockedByPolicy": false}}]);
            answer(json!(thoron_qa::py::compact(&listed)))
        } else {
            panic!("unexpected {expression}")
        })
    }));
    s
}

fn results(s: &FakeSystem) -> Map {
    object(thoron_common::pyjson::loads(s.text(RESULTS).unwrap().trim_start_matches('\u{feff}')).unwrap())
}

#[test]
fn test_every_browser_is_imported_and_the_session_read() {
    let s = sandbox();
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    let keys: Vec<String> = found.keys().map(|k| k.to_string_lossy()).collect();
    assert_eq!(
        keys,
        [
            "reached",
            "installed",
            "made_thorium",
            "made_edge",
            "made_brave",
            "made_vivaldi",
            "made_opera",
            "made_chrome",
            "made",
            "imports",
            "extensions",
            "thoron_left_running",
            "session_exit",
            "session",
            "session_errors",
            "report",
            "done"
        ]
    );
    // a folder's files first, then its folders'; capitals' order
    assert_eq!(
        found["made_thorium"],
        json!([r"\Default\Sessions\Session_13", r"\Default\Sessions\Session_2"])
    );
    assert_eq!(
        found["made_opera"],
        json!([r"\Sessions\Session_13", r"\Sessions\Session_2"])
    );
    assert_eq!(found["made"], json!([true, true, true, true, true, true]));
    let imports = found["imports"].as_object().unwrap();
    assert_eq!(
        imports.keys().collect::<Vec<_>>(),
        SOURCES.iter().map(|s| s.0).collect::<Vec<_>>()
    );
    assert_eq!(
        imports["Chrome"],
        json!({"chosen": 5, "boxes": "[\"importDialogOpenTabs\",\"importDialogExtensions\"]", "pressed": "pressed",
               "status": "succeeded", "pages_after": 1})
    );
    assert_eq!(found["thoron_left_running"], json!(false));
    assert_eq!(found["session_exit"], json!(0));
    assert_eq!(found["session_errors"], json!(""));
    // and the check finds nothing wrong
    let steps = problems(&found).unwrap();
    assert!(steps.iter().all(|(_, v)| v.is_empty()), "{steps:?}");

    // Edge's own folder is taken into, not replaced
    let local = s.env("LOCALAPPDATA");
    let edge = format!(r"{local}\Microsoft\Edge\User Data\Default");
    assert_eq!(s.text(&format!(r"{edge}\Preferences")).unwrap(), "new");
    assert_eq!(s.text(&format!(r"{edge}\Old")).unwrap(), "kept");

    let done = s.done.borrow();
    let temp = s.env("TEMP");
    let inside = logon::inside_program();
    for line in [
        format!("start {inside} serve-pages 47615 47640 -WindowStyle Hidden"),
        format!(
            r#"start {local}\Thoron\Application\thoron.exe --user-data-dir="{local}\Thoron\Import tabs test" --no-first-run --remote-debugging-port=9334"#
        ),
        format!(
            r#"start C:\ThoronTest\in\thoron-sessions.exe read --profile "{local}\Thoron\Import tabs test\Default" -NoNewWindow > {temp}\tool-out.txt 2> {temp}\tool-err.txt"#
        ),
        "kill 1".to_string(),
    ] {
        assert!(done.contains(&line), "{line}\n{done:#?}");
    }
    // the name was looked up until it was found
    assert_eq!(done.iter().filter(|l| *l == "resolve clients2.google.com").count(), 3);
    // the dialog was waited for once, the status asked twice for each browser
    let asked = |part: &str| {
        done.iter()
            .filter(|l| l.starts_with("send ") && l.contains(part))
            .count()
    };
    assert_eq!(asked("return !!d;"), 7);
    assert_eq!(asked("String(d.importStatus_)"), 12);
    assert_eq!(asked("\"Browser.close\""), 1);
    assert_eq!(done.last().unwrap(), "shutdown.exe /s /t 0");
}

#[test]
fn test_what_throws_ends_the_steps_with_its_words() {
    // the page server could not start
    let mut s = sandbox();
    s.not_starting = vec![logon::inside_program()];
    assert_eq!(logon(&s, &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(found["reached"], json!("the pages"));
    // the system's own words for a missing program
    let missing = if cfg!(windows) {
        "cannot find the file"
    } else {
        "No such file or directory"
    };
    assert!(
        found["error"].as_str().unwrap().contains(missing),
        "{:?}",
        found["error"]
    );

    // no sources.json: `$null | ForEach-Object` ran once, and ExpandEnvironmentVariables threw
    let s = sandbox();
    s.files.borrow_mut().remove(r"C:\ThoronTest\in\sources.json");
    logon(&s, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["reached"], json!("the browsers"));
    assert_eq!(found["error"], json!(EXPAND_NULL));
    assert!(!found.contains_key("made"));

    // DevTools' socket would not open
    let mut s = sandbox();
    s.devtools = None;
    logon(&s, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["reached"], json!("Settings import"));
    assert_eq!(found["error"], json!(logon::SOCKET_FAILED));
    assert_eq!(found["imports"], json!({}));
}

#[test]
fn test_a_session_reader_that_never_ends_leaves_no_errors() {
    let mut s = sandbox();
    s.hanging = vec![r"C:\ThoronTest\in\thoron-sessions.exe".to_string()];
    logon(&s, &mut Vec::new());
    let found = results(&s);
    assert_eq!(found["session_exit"], json!("timeout"));
    assert_eq!(found["session"], json!(""));
    assert_eq!(found["session_errors"], Value::Null);
    assert!(!found.contains_key("error"));
}

#[test]
fn test_outside_the_sandbox_it_stops_at_once() {
    let s = FakeSystem::elsewhere();
    assert_eq!(logon(&s, &mut Vec::new()), 2);
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_and_the_pages_are_handed_in() {
    let wsb = crate::sandbox_import_tabs_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe import-tabs-logon</Command>"),
        "{wsb}"
    );
    assert!(wsb.contains("<Networking>Enable</Networking>"));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    assert_eq!(PORTS, [47615, 47640]);
}

#[test]
fn test_chrome_alone_has_its_extensions_ticked() {
    assert!(tick_boxes("Chrome").contains("const want = ['importDialogOpenTabs', 'importDialogExtensions'];"));
    assert!(tick_boxes("chrome").contains("'importDialogExtensions'"));
    assert!(tick_boxes("Edge").contains("const want = ['importDialogOpenTabs'];"));
    assert!(choose_browser("Opera").contains("startsWith('Opera')"));
}

/// An extension list or an import report of another shape ends the check as Python 3.12 ended it (its words
/// recorded; Python's traceback ends with the same line).
#[test]
fn test_a_list_or_report_of_another_shape_ends_as_python_ended() {
    let ended = |key: &str, value: Value| {
        let mut f = found();
        f.insert(key.into(), value);
        problems(&f).map(|_| ()).map_err(|e| e.0)
    };
    let store = |reasons: Value| json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE", "reasons": reasons}]);
    assert_eq!(
        ended("extensions", json!("null")),
        Err("TypeError: 'NoneType' object is not iterable".into())
    );
    assert_eq!(
        ended("extensions", json!(5)),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        ended("extensions", json!([{"id": [1]}])),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(
        ended("extensions", json!([{"id": null}, {"id": "b"}])),
        Err("TypeError: '<' not supported between instances of 'str' and 'NoneType'".into())
    );
    assert_eq!(
        ended("extensions", store(json!([1]))),
        Err("AttributeError: 'list' object has no attribute 'values'".into())
    );
    assert_eq!(
        ended("report", json!("[1]")),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended("report", json!({"imported": 3})),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    // a report that is not JSON is no report: its counts are None
    let mut f = found();
    f.insert("report".into(), json!("not json"));
    let steps = problems(&f).unwrap();
    let report = &steps.iter().find(|(name, _)| name == "the report").unwrap().1;
    assert_eq!(report[0], "open tabs counted None, not 7");
}
