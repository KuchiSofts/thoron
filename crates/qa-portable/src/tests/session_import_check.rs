// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tabs import (ROADMAP P3.15): the golden files hold the session that was built, their copies hold nothing of the
//! PC, and the comparison of a source with Thoron's session after the restore finds every difference that
//! matters: the Python tests of `thoron-qa-portable session-import-check`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use thoron_common::pyjson::{json, Value};
use thoron_sessions::{self as sessions, Pickle, PickleWriter};

use crate::session_golden as golden;
use crate::session_import_check as check;

pub fn golden_folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/migrate/tests/data/sessions")
}

fn reading(browser: &str) -> Value {
    let text = fs::read_to_string(golden_folder().join(browser).join("expected.json")).unwrap();
    thoron_common::pyjson::loads(&text).unwrap()
}

#[test]
fn test_every_golden_file_holds_the_session_that_was_built() {
    for browser in ["chrome", "thorium", "thoron"] {
        let found = reading(browser);
        assert_eq!(found["built_with"], "extension", "{browser}");
        let base = format!("http://127.0.0.1:{}/p/", golden::PORT);
        let got = golden::shape(&found["session"], Some(&found["closed"])).unwrap();
        assert_eq!(
            golden::plan_problems(&golden::expected_plan(&base, true), &got),
            Vec::<String>::new(),
            "{browser}"
        );
    }
}

#[test]
fn test_the_plan_check_sees_a_difference() {
    let base = "http://127.0.0.1:1/p/";
    let want = golden::expected_plan(base, true);
    let mut got = want.clone();
    got["closed_windows"] = json!([]);
    assert!(golden::plan_problems(&want, &got).is_empty());
    got["windows"][0]["tabs"][1]["navigations"][1]["title"] = json!("");
    assert!(golden::plan_problems(&want, &got).is_empty()); // an empty title: a page not synced yet
    got["windows"][0]["tabs"][1]["navigations"][1]["title"] = json!("another");
    got["windows"][1]["show_state"] = json!("normal");
    got["closed_windows"] = json!([[["http://127.0.0.1:1/p/elsewhere"]]]);
    assert_eq!(golden::plan_problems(&want, &got).len(), 3);
    let mut one = got.clone();
    one["windows"] = json!([got["windows"][0]]);
    assert_eq!(golden::plan_problems(&want, &one), ["1 windows, not 2"]);
}

fn i32s(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn test_the_copy_has_the_screen_and_the_desktop_taken_out_and_nothing_else() {
    let made = sessions::snss(
        &[
            sessions::command(sessions::S_WINDOW_BOUNDS3, &i32s(&[7, 11, 22, 1920, 1040, 3])),
            sessions::command(
                sessions::S_WORKSPACE2,
                &PickleWriter::new().int(7).string("{a-desktop-id}").done(),
            ),
            sessions::command(sessions::S_PLATFORM_ID, &PickleWriter::new().string("platform").done()),
            sessions::command(sessions::S_WINDOW_TYPE, &i32s(&[7, 0])),
        ],
        true,
        sessions::VERSION,
    );
    let clean = golden::sanitize(&made).unwrap();
    let commands = sessions::raw_commands(&clean).unwrap().0;
    let b = golden::BOUNDS;
    assert_eq!(commands[0].1, i32s(&[7, b[0], b[1], b[2], b[3], 3]));
    let contains = |data: &[u8], word: &[u8]| data.windows(word.len()).any(|w| w == word);
    assert!(!contains(&clean, b"desktop"));
    assert!(!contains(&clean, b"platform"));
    assert_eq!(commands[3..], sessions::raw_commands(&made).unwrap().0[3..]);
    let mut window = PickleWriter::new();
    window
        .int(1)
        .int(0)
        .int(1)
        .i64(5)
        .int(11)
        .int(22)
        .int(1920)
        .int(1040)
        .int(1);
    let closed = sessions::snss(
        &[sessions::command(
            sessions::T_WINDOW,
            &window.string("{a-desktop-id}").int(0).done(),
        )],
        true,
        sessions::VERSION,
    );
    let sanitized = golden::sanitize_closed(&closed).unwrap();
    let entry = sessions::read_closed(&sanitized).unwrap();
    assert!(!contains(&sanitized, b"desktop"));
    let raw = sessions::raw_commands(&sanitized).unwrap().0;
    assert_eq!(raw.last().unwrap().0, sessions::MARKER);
    let mut p = Pickle::new(&raw[0].1);
    let read = [p.int(), p.int(), p.int()].map(|v| i64::from(v.unwrap()));
    let five = p.i64().unwrap();
    let bounds = [p.int(), p.int(), p.int(), p.int()].map(|v| v.unwrap());
    assert_eq!((read, five, bounds), ([1, 0, 1], 5, b));
    assert!(entry.entries.is_empty()); // a window without tabs is not listed
}

// --- CompareTests -----------------------------------------------------------------------------------------------

struct Source {
    source: Value,
    closed: Value,
}

fn chrome() -> Source {
    let found = reading("chrome");
    Source {
        source: found["session"].clone(),
        closed: found["closed"].clone(),
    }
}

fn title(url: &str) -> Option<String> {
    Some(format!("{}{}", golden::TITLE, url.rsplit('/').next().unwrap()))
}

impl Source {
    fn result(&self) -> Value {
        let mut out = self.source.clone();
        for w in out["windows"].as_array_mut().unwrap() {
            // a restore renews every id and the bounds
            w["id"] = json!(w["id"].as_i64().unwrap() + 1000);
            w["bounds"] = json!([0, 0, 1, 1]);
            let mut renewed = BTreeMap::new();
            for (i, g) in w["groups"].as_array().unwrap().iter().enumerate() {
                renewed.insert(g["id"].as_str().unwrap().to_string(), format!("{:032x}", i + 7));
            }
            for g in w["groups"].as_array_mut().unwrap() {
                g["id"] = json!(renewed[g["id"].as_str().unwrap()]);
            }
            for t in w["tabs"].as_array_mut().unwrap() {
                t["id"] = json!(t["id"].as_i64().unwrap() + 1000);
                if let Some(group) = t["group"].as_str() {
                    t["group"] = json!(renewed[group]);
                }
            }
        }
        out
    }

    fn compare(&self, result: &Value) -> Vec<String> {
        check::compare(&self.source, result, &title, None, None, None)
    }

    fn problems(&self, result: &Value, closed: &Value) -> Vec<String> {
        check::compare(&self.source, result, &title, Some(&self.closed), Some(closed), None)
    }
}

#[test]
fn test_the_same_session_with_new_ids_passes() {
    let s = chrome();
    assert!(s.compare(&s.result()).is_empty());
}

/// A change made to Thoron's session in a test.
type Change = Box<dyn Fn(&mut Value)>;

#[test]
fn test_differences_in_windows_tabs_and_groups_are_found() {
    let s = chrome();
    let cases: Vec<(&str, Change)> = vec![
        (
            "order",
            Box::new(|r| r["windows"][0]["tabs"].as_array_mut().unwrap().reverse()),
        ),
        (
            "pinned",
            Box::new(|r| r["windows"][0]["tabs"][0]["pinned"] = json!(false)),
        ),
        (
            "colour",
            Box::new(|r| r["windows"][0]["groups"][0]["color"] = json!("pink")),
        ),
        (
            "collapsed",
            Box::new(|r| r["windows"][0]["groups"][1]["collapsed"] = json!(false)),
        ),
        (
            "title",
            Box::new(|r| r["windows"][0]["groups"][0]["title"] = json!("Other")),
        ),
        (
            "history",
            Box::new(|r| {
                r["windows"][0]["tabs"][1]["navigations"].as_array_mut().unwrap().pop();
            }),
        ),
        (
            "current",
            Box::new(|r| r["windows"][0]["tabs"][1]["current"] = json!(2)),
        ),
        ("chosen tab", Box::new(|r| r["windows"][0]["selected_tab"] = json!(0))),
        ("active window", Box::new(|r| r["active_window"] = json!(1))),
        (
            "a window",
            Box::new(|r| {
                r["windows"].as_array_mut().unwrap().pop();
            }),
        ),
        (
            "a tab",
            Box::new(|r| {
                r["windows"][1]["tabs"].as_array_mut().unwrap().pop();
            }),
        ),
        (
            "show state",
            Box::new(|r| r["windows"][0]["show_state"] = json!("maximized")),
        ),
    ];
    for (name, change) in cases {
        let mut result = s.result();
        change(&mut result);
        assert!(!s.compare(&result).is_empty(), "{name}");
    }
}

#[test]
fn test_titles_must_stay_and_an_empty_one_may_become_the_page_s_title() {
    let s = chrome();
    let mut result = s.result();
    let mut places = Vec::new();
    for (wi, w) in result["windows"].as_array().unwrap().iter().enumerate() {
        for (ti, t) in w["tabs"].as_array().unwrap().iter().enumerate() {
            for (ni, n) in t["navigations"].as_array().unwrap().iter().enumerate() {
                places.push((wi, ti, ni, n["title"] == ""));
            }
        }
    }
    let empty: Vec<_> = places.iter().filter(|p| p.3).collect();
    let saved: Vec<_> = places.iter().filter(|p| !p.3).collect();
    assert!(!empty.is_empty() && !saved.is_empty());
    fn nav<'a>(r: &'a mut Value, p: &(usize, usize, usize, bool)) -> &'a mut Value {
        &mut r["windows"][p.0]["tabs"][p.1]["navigations"][p.2]
    }
    let set = |r: &mut Value, p: &(usize, usize, usize, bool), text: Option<String>| {
        let n = nav(r, p);
        let url = n["url"].as_str().unwrap().to_string();
        n["title"] = json!(text.unwrap_or_else(|| title(&url).unwrap()));
    };
    for p in &empty {
        set(&mut result, p, None);
    }
    assert!(s.compare(&result).is_empty());
    set(&mut result, empty[0], Some("something else".into()));
    assert_eq!(s.compare(&result).len(), 1);
    set(&mut result, empty[0], None);
    set(&mut result, saved[0], Some(String::new()));
    assert_eq!(s.compare(&result).len(), 1);
}

#[test]
fn test_only_a_minimized_window_may_open_as_a_normal_one() {
    let s = chrome();
    let mut result = s.result();
    result["windows"][1]["show_state"] = json!("normal");
    assert!(s.compare(&result).is_empty());
    result["windows"][0]["show_state"] = json!("minimized");
    assert_eq!(s.compare(&result).len(), 1);
}

#[test]
fn test_a_normal_window_saved_as_default_passes_only_while_it_shows_normal() {
    let s = chrome();
    let mut result = s.result();
    result["windows"][0]["show_state"] = json!("default");
    assert_eq!(s.compare(&result).len(), 1);
    let live = [json!("normal"), json!("minimized")];
    assert!(check::compare(&s.source, &result, &title, None, None, Some(&live)).is_empty());
    let live = [json!("minimized"), Value::Null];
    assert_eq!(
        check::compare(&s.source, &result, &title, None, None, Some(&live)).len(),
        1
    );
    assert!(!check::saved_as_default("minimized", "default", Some(&json!("normal"))));
    assert!(!check::saved_as_default("normal", "maximized", Some(&json!("normal"))));
}

#[test]
fn test_the_recently_closed_list_keeps_the_source_s_entries_after_the_exit_s_windows() {
    let s = chrome();
    let result = s.result();
    let entries = s.closed["entries"].as_array().unwrap().clone();
    let extra = entries.iter().find(|e| e["kind"] == "window").unwrap().clone();
    let with = |first: Value| {
        let all: Vec<Value> = [vec![first], entries.clone()].concat();
        json!({"entries": all})
    };
    assert!(s.problems(&result, &with(extra)).is_empty());
    let tab = entries.iter().find(|e| e["kind"] == "tab").unwrap().clone();
    assert_eq!(s.problems(&result, &with(tab)).len(), 1);
    assert_eq!(s.problems(&result, &json!({"entries": entries[1..]})).len(), 1);
    assert_eq!(s.problems(&result, &json!({"entries": []})).len(), 1);
}

#[test]
fn test_the_port_of_the_local_pages() {
    let s = chrome();
    assert_eq!(check::port_of(&s.source).unwrap(), Some(golden::PORT));
    let mut other = s.source.clone();
    other["windows"][0]["tabs"][0]["navigations"][0]["url"] = json!("https://example.com/");
    assert_eq!(check::port_of(&other).unwrap(), None);
    other["windows"][0]["tabs"][0]["navigations"][0]["url"] = json!("http://127.0.0.1:99999999/p/x");
    assert_eq!(check::port_of(&other).unwrap(), None);
    // urlsplit's own ValueError is not caught (Python's check stopped with it)
    other["windows"][0]["tabs"][0]["navigations"][0]["url"] = json!("http://[::1/p/x");
    assert_eq!(check::port_of(&other).unwrap_err().to_string(), "Invalid IPv6 URL");
}

#[test]
fn test_the_live_state_of_each_window_is_found_by_its_chosen_page() {
    let s = chrome();
    let first = &s.source["windows"][0];
    let chosen = &first["tabs"][first["selected_tab"].as_u64().unwrap() as usize];
    let url = chosen["navigations"][chosen["current"].as_u64().unwrap() as usize]["url"]
        .as_str()
        .unwrap()
        .to_string();
    let states = vec![(json!(url), json!("normal"))];
    assert_eq!(
        check::live_show_states(&s.source, &states),
        [json!("normal"), Value::Null]
    );
    // a state DevTools gave as None stays None, as Python keeps it
    assert_eq!(check::states_repr(&[Value::Null, json!(5)]), "[None, 5]");
}

#[test]
fn test_a_closed_key_is_written_as_python_writes_the_tuple() {
    let entry = json!({"kind": "tab", "current": 1, "navigations": [{"url": "a"}, {"url": "b"}]});
    assert_eq!(check::closed_key(&entry).repr(), "('tab', ((1, ('a', 'b')),))");
    let window = json!({"kind": "window", "tabs": [{"current": 0, "navigations": [{"url": "c"}]}]});
    assert_eq!(check::closed_key(&window).repr(), "('window', ((0, ('c',)),))");
}

#[test]
fn test_the_golden_copies_are_already_taken_out_as_this_takes_them_out() {
    let mut checked = 0;
    for browser in ["brave", "chrome", "edge", "opera", "thorium", "thoron", "vivaldi"] {
        let folder = golden_folder().join(browser).join("Sessions");
        let folder = if folder.is_dir() {
            folder
        } else {
            golden_folder().join(browser)
        };
        for file in sessions::session_files(&folder, "Session") {
            let data = fs::read(&file).unwrap();
            assert_eq!(golden::sanitize(&data).unwrap(), data, "{}", file.display());
            checked += 1;
        }
        for file in sessions::session_files(&folder, "Tabs") {
            let data = fs::read(&file).unwrap();
            assert_eq!(golden::sanitize_closed(&data).unwrap(), data, "{}", file.display());
            checked += 1;
        }
    }
    assert!(checked >= 7);
}

#[test]
fn test_a_refused_import_is_a_problem_and_an_uncaught_error_ends_the_check() {
    use thoron_sessions::ImportError;
    let refused = ImportError::Refused("a browser was started during the import; close both and import again".into());
    assert_eq!(
        crate::session_import_check::refused_import(refused).unwrap(),
        ["the import was refused: a browser was started during the import; close both and import again"]
    );
    // the last line of the traceback Python 3.12 printed (measured)
    let words = "'utf-8' codec can't encode character '\\ud800' in position 20: surrogates not allowed";
    let uncaught = ImportError::Uncaught {
        kind: "UnicodeEncodeError".into(),
        text: words.into(),
    };
    let e = crate::session_import_check::refused_import(uncaught).unwrap_err();
    assert_eq!(e.line(), format!("UnicodeEncodeError: {words}"));
    let mut err = Vec::new();
    assert_eq!(crate::crashed(&e, &mut err), 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        format!(
            "UnicodeEncodeError: {words}
"
        )
    );
}

/// A Firefox session file of another shape ends as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_firefox_file_of_another_shape_ends_as_python_ended() {
    let moved = |state: Value| {
        let data = thoron_firefox_sessions::encode_mozlz4(thoron_qa::py::compact(&state).as_bytes());
        check::offscreen_firefox(&data).map(|_| ()).map_err(|e| e.line())
    };
    assert_eq!(
        moved(json!({"windows": {"a": 1}})),
        Err("AttributeError: 'str' object has no attribute 'update'".into())
    );
    assert_eq!(
        moved(json!({"windows": [1]})),
        Err("AttributeError: 'int' object has no attribute 'update'".into())
    );
    assert_eq!(
        moved(json!([1])),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        moved(json!({"windows": 5})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(moved(json!({})), Err("KeyError: 'windows'".into()));
    assert_eq!(moved(json!({"windows": []})), Ok(()));
}
