// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_import_tabs_check.py: open tabs and extensions in Settings' import (ROADMAP P3.22,
//! P3.14): the browsers made for the Sandbox, the comparison of their windows with Thoron's session, and the
//! reading of the results; and the page server handed in, not Python.

use std::fs;

use serde_json::{json, Map, Value};

use super::{object, Temp};
use crate::sandbox_import_guide_check::Steps;
use crate::sandbox_import_tabs_check::*;
use thoron_qa::sandbox_install_check::Results;

fn read_json(path: &std::path::Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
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
                renewed.insert(py_key(&g["id"]), json!(format!("{:032x}", i + 99)));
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
        other => other.to_string(),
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
    let reading = thoron_session().to_string();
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
            compare_tabs(&expected_windows().unwrap(), &session.to_string()),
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
        compare_tabs(&expected_windows().unwrap(), &session.to_string()).len(),
        1
    );
    assert_eq!(compare_tabs(&expected_windows().unwrap(), "not json").len(), 1);
}

fn found() -> Results {
    let imports: Map<String, Value> = SOURCES
        .iter()
        .map(|s| (s.0.to_string(), json!({"status": "succeeded"})))
        .collect();
    object(json!({
        "installed": true, "done": true,
        "imports": imports,
        "session": thoron_session().to_string(),
        "extensions": json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE",
                              "reasons": {"suspiciousInstall": false, "blockedByPolicy": false}}]).to_string(),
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
    opera_failed["imports"]["Opera"]["status"] = json!("failed");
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
        json!(
            json!([{"id": STORE_EXTENSION, "state": "DISABLED", "location": "FROM_STORE",
                      "reasons": {"blockedByPolicy": true}},
                     {"id": UNPACKED_EXTENSION, "state": "ENABLED", "location": "UNPACKED"}])
            .to_string()
        ),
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

#[test]
fn test_the_page_server_is_handed_in_not_python() {
    assert!(!RUN.to_lowercase().contains("python"));
    assert!(RUN.contains(
        "'C:\\ThoronTest\\in\\tools\\thoron-qa-sandbox-inside.exe' -ArgumentList 'serve-pages', '47615', '47640'"
    ));
    assert_eq!(PORTS, [47615, 47640]);
}
