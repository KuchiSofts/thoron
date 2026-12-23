// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-profile-question-check`: the parts of the check that run without
//! Windows Sandbox.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::Error;
use thoron_qa::py;

use super::fake_system::FakeSystem;
use super::update_checks::{results, tools};
use super::{object, Temp};
use crate::sandbox_profile_question_check::*;
use crate::update_checks::Hooks;

const NEW: &str = "160.0.8195.1900";
const OLD: &str = "159.0.8154.3405";
const TEMP: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp"; // privacy-check: allow (Windows Sandbox's own account)

/// What a start or a click does in the fake.
type Doing = Box<dyn Fn(&FakeSystem)>;

fn root(case: &str) -> String {
    format!(r"{TEMP}\question-test\{case}\ThoronPortable")
}

fn update(case: &str, name: &str) -> String {
    format!(r"{}\Application\Update\{name}", root(case))
}

fn bookmarks(case: &str) -> String {
    format!(r"{}\User Data\Default\Bookmarks", root(case))
}

fn local_state(case: &str) -> String {
    format!(r"{}\User Data\Local State", root(case))
}

fn event(s: &FakeSystem, case: &str, body: &str) {
    let path = update(case, "update.log");
    let mut text = s.text(&path).unwrap_or_default();
    text.push_str("20261218T093600Z ");
    text.push_str(body);
    text.push('\n');
    s.put(&path, text.as_bytes());
}

fn asked(s: &FakeSystem, case: &str, reason: &str) {
    event(
        s,
        case,
        &format!("start_asked running={NEW} crashed=3 back={OLD} reason={reason}"),
    );
}

fn fell_back(s: &FakeSystem, case: &str) {
    event(s, case, &format!("start_fell_back running={NEW} crashed=3 back={OLD}"));
}

/// A click on 100 or 101: the old version runs, and `put_profile` puts the snapshot's `Bookmarks` and `Local
/// State` back.
fn back(s: &FakeSystem, case: &str, dialog: isize, reason: &str, put_profile: bool) {
    asked(s, case, reason);
    fell_back(s, case);
    if put_profile {
        event(s, case, &format!("local_state_put_back running={NEW} crashed=0"));
        s.put(&bookmarks(case), BEFORE.as_bytes());
        s.put(&local_state(case), b"{}");
    }
    s.put(&update(case, "passed-over"), NEW.as_bytes());
    let root = root(case);
    s.put(
        &format!(r"{root}\Application\current"),
        format!("{OLD}\n{NEW}\n").as_bytes(),
    );
    *s.listed.borrow_mut() = vec![(4000, format!(r"{root}\Application\{OLD}\thoron.exe"))];
    s.dialogs.borrow_mut().retain(|(_, d)| *d != dialog);
    if s.windows.borrow().is_empty() {
        s.windows.borrow_mut().push(9000);
        s.browsers.set(2);
    }
}

/// After 102 on the crashing start: it crashes once more.
fn retry_crash(s: &FakeSystem, case: &str, dialog: isize) {
    asked(s, case, "try_again");
    s.dialogs.borrow_mut().retain(|(_, d)| *d != dialog);
    let root = root(case);
    s.put(&format!(r"{root}\User Data\Crashpad\reports\retry-4.dmp"), b"MDMP");
    event(s, case, &format!("start_crashed running={NEW} crashed=4"));
    s.browsers.set(0);
    s.windows.borrow_mut().clear();
    s.listed.borrow_mut().clear();
}

/// After 102 on the start without the crash switch: the new version runs.
fn retry_good(s: &FakeSystem, case: &str, dialog: isize) {
    asked(s, case, "try_again");
    event(s, case, &format!("start_good running={NEW} crashed=0"));
    s.dialogs.borrow_mut().retain(|(_, d)| *d != dialog);
    let root = root(case);
    *s.listed.borrow_mut() = vec![(4000, format!(r"{root}\Application\{NEW}\thoron.exe"))];
    if s.windows.borrow().is_empty() {
        s.windows.borrow_mut().push(9000);
        s.browsers.set(2);
    }
}

/// After the question is closed: the browser ends and leaves `start-guard` alone.
fn close_question(s: &FakeSystem, case: &str, dialog: isize) {
    asked(s, case, "closed");
    s.dialogs.borrow_mut().retain(|(_, d)| *d != dialog);
    s.browsers.set(0);
    s.windows.borrow_mut().clear();
    s.listed.borrow_mut().clear();
}

/// The four starts that make one case ready: the old version's first start, then three crashed starts.
fn add_ready_starts(on_start: &mut Vec<(usize, Doing)>, base: usize, case: &'static str) {
    on_start.push((
        base,
        Box::new(move |s: &FakeSystem| {
            s.listed.borrow_mut().clear();
            s.put(&local_state(case), br#"{"profile": {}}"#);
        }),
    ));
    for n in 1..=3usize {
        on_start.push((
            base + n,
            Box::new(move |s: &FakeSystem| {
                let root = root(case);
                s.put(&format!(r"{root}\User Data\Crashpad\reports\crash-{n}.dmp"), b"MDMP");
                s.browsers.set(0);
                s.windows.borrow_mut().clear();
                s.listed.borrow_mut().clear();
                event(s, case, &format!("start_crashed running={NEW} crashed={n}"));
                s.put(
                    &update(case, "start-guard"),
                    format!("{NEW} {} starting {}\n", n - 1, 100 + n).as_bytes(),
                );
                if n == 1 {
                    let snapshot = format!(r"{root}\Snapshots\before-{NEW}");
                    s.put(&format!(r"{snapshot}\snapshot.json"), b"{}");
                    s.put(&format!(r"{snapshot}\Default\Bookmarks"), BEFORE.as_bytes());
                }
            }),
        ));
    }
}

fn on_case_start(s: &FakeSystem, pid: u32, dialog: isize) {
    s.listed.borrow_mut().clear();
    *s.dialogs.borrow_mut() = vec![(pid, dialog)];
}

/// The Sandbox with both packages and every case answered well: the starts are, in order, the four starts that
/// make each case ready and then the starts of the case itself (put-back 4, keep 9, try-again 14 and 15, closed 20
/// and 21, damaged 26
/// and 27).
fn good_sandbox() -> FakeSystem {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"160.0.8195.1900\n"),
        ("ThoronPortable/Application/160.0.8195.1900/thoron.exe", b"MZ"),
    ];
    system.put(r"C:\ThoronTest\in\previous\Thoron.exe", b"MZ");
    system.put(
        r"C:\ThoronTest\in\previous\Application\current",
        format!("{OLD}\n").as_bytes(),
    );
    system.put(
        &format!(r"C:\ThoronTest\in\previous\Application\{OLD}\thoron.exe"),
        b"MZ old",
    );

    let mut on_start: Vec<(usize, Doing)> = Vec::new();
    add_ready_starts(&mut on_start, 0, "put-back");
    on_start.push((4, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7000))));
    add_ready_starts(&mut on_start, 5, "keep");
    on_start.push((9, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7010))));
    add_ready_starts(&mut on_start, 10, "try-again");
    on_start.push((14, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7020))));
    on_start.push((15, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7021))));
    add_ready_starts(&mut on_start, 16, "closed");
    on_start.push((20, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7030))));
    on_start.push((21, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7031))));
    add_ready_starts(&mut on_start, 22, "damaged");
    on_start.push((26, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7040))));
    on_start.push((27, Box::new(|s: &FakeSystem| on_case_start(s, 4000, 7041))));
    system.on_start = on_start;

    system.on_click = vec![
        (
            7000,
            BUTTON_PUT_BACK,
            Box::new(|s: &FakeSystem| back(s, "put-back", 7000, "put_back", true)),
        ),
        (
            7010,
            BUTTON_KEEP,
            Box::new(|s: &FakeSystem| back(s, "keep", 7010, "keep", false)),
        ),
        (
            7020,
            BUTTON_TRY_AGAIN,
            Box::new(|s: &FakeSystem| retry_crash(s, "try-again", 7020)),
        ),
        (
            7021,
            BUTTON_TRY_AGAIN,
            Box::new(|s: &FakeSystem| retry_good(s, "try-again", 7021)),
        ),
        (
            7031,
            BUTTON_KEEP,
            Box::new(|s: &FakeSystem| back(s, "closed", 7031, "keep", false)),
        ),
        (
            7040,
            BUTTON_PUT_BACK,
            Box::new(|s: &FakeSystem| close_question(s, "damaged", 7040)),
        ),
        (
            7041,
            BUTTON_KEEP,
            Box::new(|s: &FakeSystem| back(s, "damaged", 7041, "keep", false)),
        ),
    ];
    system.on_close = vec![(7030, Box::new(|s: &FakeSystem| close_question(s, "closed", 7030)))];
    system
}

fn good() -> Map {
    let starts = json!([
        {"report": true, "ended": true},
        {"report": true, "ended": true},
        {"report": true, "ended": true}
    ]);
    let kept = format!("{{\"{MARK_AFTER_UPDATE}\": true}}");
    let guard = format!("{NEW} 2 starting 0");
    object(json!({
        "done": true,
        "new": NEW,
        "old": OLD,
        "put-back": {
            "first_window": true, "snapshot": true, "starts": starts.clone(), "dialogs": 1,
            "window": true, "current": [OLD, NEW], "passed_over": NEW, "running": [OLD],
            "events": ["start_crashed", "start_crashed", "start_crashed", "start_asked", "start_fell_back",
                       "local_state_put_back"],
            "asked": ["put_back"], "start_guard": guard.clone(),
            "bookmarks": BEFORE, "local_state": "{}"
        },
        "keep": {
            "first_window": true, "snapshot": true, "starts": starts.clone(), "dialogs": 1,
            "window": true, "current": [OLD, NEW], "passed_over": NEW, "running": [OLD],
            "events": ["start_crashed", "start_crashed", "start_crashed", "start_asked", "start_fell_back"],
            "asked": ["keep"], "start_guard": guard.clone(),
            "bookmarks": after(), "local_state": kept.clone()
        },
        "try-again": {
            "first_window": true, "snapshot": true, "starts": starts.clone(), "dialogs": 2,
            "window": true, "current": [NEW, OLD], "passed_over": "", "running": [NEW],
            "events": ["start_crashed", "start_crashed", "start_crashed", "start_asked", "start_crashed",
                       "start_asked", "start_good"],
            "asked": ["try_again", "try_again"], "start_guard": guard.clone(),
            "bookmarks": after(), "local_state": kept.clone()
        },
        "closed": {
            "first_window": true, "snapshot": true, "starts": starts.clone(), "dialogs": 2,
            "window": true, "current": [OLD, NEW], "passed_over": NEW, "running": [OLD],
            "events": ["start_crashed", "start_crashed", "start_crashed", "start_asked", "start_asked",
                       "start_fell_back"],
            "asked": ["closed", "keep"], "start_guard": guard.clone(),
            "start_guard_after_close": guard.clone(), "ended_after_close": true,
            "bookmarks": after(), "local_state": kept.clone()
        },
        "damaged": {
            "first_window": true, "snapshot": true, "starts": starts, "dialogs": 2,
            "window": true, "current": [OLD, NEW], "passed_over": NEW, "running": [OLD],
            "events": ["start_crashed", "start_crashed", "start_crashed", "start_asked", "start_asked",
                       "start_fell_back"],
            "asked": ["closed", "keep"], "start_guard": guard, "bookmarks": after(),
            "local_state": kept.clone()
        }
    }))
}

fn changed(case: &str, key: &str, value: Value) -> Vec<String> {
    let mut r = good();
    r.get_mut(case).unwrap()[key] = value;
    problems(&r)
}

#[test]
fn all_well_gives_no_problem_and_presses_the_buttons_in_order() {
    let system = good_sandbox();
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = results(&system);
    assert_eq!(problems(&r), Vec::<String>::new(), "{r:?}");
    let done = system.done.borrow();
    let clicks: Vec<&str> = done
        .iter()
        .filter(|line| line.starts_with("click "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        clicks,
        [
            "click 7000 100",
            "click 7010 101",
            "click 7020 102",
            "click 7021 102",
            "click 7031 101",
            "click 7040 100",
            "click 7041 101",
        ]
    );
    assert!(done.iter().any(|line| line == "close 7030"));
    let pictures: Vec<&str> = done.iter().filter_map(|line| line.strip_prefix("picture ")).collect();
    assert_eq!(
        pictures,
        [
            r"7000 C:\ThoronTest\out\question-put-back.png",
            r"7010 C:\ThoronTest\out\question-keep.png",
            r"7020 C:\ThoronTest\out\question-try-again.png",
            r"7021 C:\ThoronTest\out\question-try-again.png",
            r"7030 C:\ThoronTest\out\question-closed.png",
            r"7031 C:\ThoronTest\out\question-closed.png",
            r"7040 C:\ThoronTest\out\question-damaged.png",
            r"7041 C:\ThoronTest\out\question-damaged.png",
        ]
    );
    assert_eq!(done.last().map(String::as_str), Some("Stop-Computer -Force"));
    assert_eq!(
        done.iter()
            .filter(|line| line.starts_with("start ") && line.contains(TEST_CRASH))
            .count(),
        CASES.len() * STARTS + 1
    );
    let damaged_snapshot = format!(r"{}\Snapshots\before-{NEW}\Default\Bookmarks", root("damaged"));
    assert_eq!(system.text(&damaged_snapshot).unwrap().len(), BEFORE.len() + 1);
}

#[test]
fn a_local_state_that_does_not_start_with_a_brace_stops_the_run() {
    let mut system = good_sandbox();
    system.on_start.retain(|(start, _)| *start != 0);
    system.on_start.push((
        0,
        Box::new(|s: &FakeSystem| {
            s.put(&local_state("put-back"), b"[]");
        }),
    ));
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert_eq!(r["done"], json!(true));
    let error = py::str_of(r.get("error"));
    assert!(error.contains("does not start with {"), "{error}");
}

#[test]
fn outside_the_sandbox_nothing_runs() {
    let system = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 2);
    assert!(system.done.borrow().is_empty());
}

#[test]
fn a_package_whose_versions_are_one_major_stops_the_run() {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"160.0.8195.1900\n"),
        ("ThoronPortable/Application/160.0.8195.1900/thoron.exe", b"MZ"),
    ];
    system.put(r"C:\ThoronTest\in\previous\Thoron.exe", b"MZ");
    system.put(r"C:\ThoronTest\in\previous\Application\current", b"160.0.8000.1000\n");
    system.put(
        r"C:\ThoronTest\in\previous\Application\160.0.8000.1000\thoron.exe",
        b"MZ",
    );
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert_eq!(r["done"], json!(true));
    let error = py::str_of(r.get("error"));
    assert!(
        error.contains("higher major") && error.contains(NEW) && error.contains("160.0.8000.1000"),
        "{error}"
    );
    assert!(!system.done.borrow().iter().any(|line| line.starts_with("start ")));
}

#[test]
fn a_case_whose_dialog_never_comes_does_not_stop_the_others() {
    let mut system = good_sandbox();
    // the put-back start shows no dialog
    system.on_start.retain(|(start, _)| *start != 4);
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    let found = problems(&r);
    assert!(
        found.iter().any(|p| p == "put-back: the dialog did not come"),
        "{found:?}"
    );
    assert!(
        !found.iter().any(|p| p.starts_with("keep")
            || p.starts_with("try-again")
            || p.starts_with("closed")
            || p.starts_with("damaged")),
        "{found:?}"
    );
    assert_eq!(r["keep"]["dialogs"], json!(1));
    assert_eq!(r["try-again"]["asked"], json!(["try_again", "try_again"]));
    assert_eq!(r["damaged"]["asked"], json!(["closed", "keep"]));
}

#[test]
fn every_case_needs_its_first_window() {
    for case in CASES {
        let found = changed(case, "first_window", json!(false));
        assert!(
            found
                .iter()
                .any(|p| p.starts_with(&format!("{case}: no window came up"))),
            "{case}: {found:?}"
        );
    }
}

#[test]
fn every_case_needs_a_window_after_its_last_answer() {
    for case in CASES {
        let found = changed(case, "window", json!(false));
        assert_eq!(
            found,
            [format!("{case}: no window of Thoron came up after the last answer")]
        );
    }
}

/// The question is a window of the browser: while it closes, it must not count as the window that comes after it.
#[test]
fn a_question_that_stays_is_not_the_window_after_the_answer() {
    let mut system = good_sandbox();
    system.on_click.retain(|(dialog, _, _)| *dialog != 7010);
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert_eq!(r["keep"]["dialogs"], json!(1));
    assert_eq!(r["keep"]["window"], json!(false));
    assert_eq!(r["try-again"]["window"], json!(true));
}

#[test]
fn every_case_needs_the_snapshot_taken() {
    for case in CASES {
        let found = changed(case, "snapshot", json!(false));
        assert!(
            found
                .iter()
                .any(|p| p.starts_with(&format!("{case}: the snapshot was not taken"))),
            "{case}: {found:?}"
        );
    }
}

#[test]
fn every_crashed_start_needs_a_report() {
    let mut r = good();
    r.get_mut("keep").unwrap()["starts"][1]["report"] = json!(false);
    let found = problems(&r);
    assert!(
        found.contains(&"keep: start 2 left no new crash report".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_dialog_that_does_not_come_or_comes_too_often_is_named() {
    let found = changed("put-back", "dialogs", json!(0));
    assert!(
        found.contains(&"put-back: the dialog did not come".to_string()),
        "{found:?}"
    );
    let found = changed("try-again", "dialogs", json!(1));
    assert!(
        found.contains(&"try-again: the dialog came 1 time(s), not 2".to_string()),
        "{found:?}"
    );
}

#[test]
fn the_answers_asked_must_be_the_cases_own_in_order() {
    let found = changed("put-back", "asked", json!(["keep"]));
    assert!(
        found.contains(&"put-back: asked is [keep], not [put_back]".to_string()),
        "{found:?}"
    );
}

#[test]
fn put_back_needs_the_old_version_first_and_passed_over() {
    let found = changed("put-back", "current", json!([NEW, OLD]));
    assert!(
        found.iter().any(|p| p.starts_with("put-back: current names")),
        "{found:?}"
    );
    let found = changed("put-back", "passed_over", json!(""));
    assert!(
        found.contains(&"put-back: passed-over is \"\", not the new version (160.0.8195.1900)".to_string()),
        "{found:?}"
    );
}

#[test]
fn put_back_needs_the_old_version_alone() {
    let found = changed("put-back", "running", json!([OLD, NEW]));
    assert!(
        found.iter().any(|p| p.starts_with("put-back: the browser runs")),
        "{found:?}"
    );
}

#[test]
fn put_back_needs_the_bookmarks_from_before_and_the_marker_gone() {
    let found = changed("put-back", "bookmarks", json!(after()));
    assert!(
        found.iter().any(|p| p.starts_with("put-back: Bookmarks does not hold")),
        "{found:?}"
    );
    let found = changed(
        "put-back",
        "local_state",
        json!(r#"{"thoron_check_after_update": true}"#),
    );
    assert!(
        found.contains(&"put-back: Local State holds thoron_check_after_update".to_string()),
        "{found:?}"
    );
}

#[test]
fn put_back_needs_both_fallback_events() {
    let mut r = good();
    r.get_mut("put-back").unwrap()["events"] = json!(["start_crashed", "start_crashed", "start_crashed"]);
    let found = problems(&r);
    assert!(
        found.contains(&"put-back: update.log has no start_fell_back".to_string()),
        "{found:?}"
    );
    assert!(
        found.contains(&"put-back: update.log has no local_state_put_back".to_string()),
        "{found:?}"
    );
}

#[test]
fn keep_needs_the_newer_bookmarks_and_no_local_state_put_back() {
    let found = changed("keep", "bookmarks", json!(BEFORE));
    assert!(
        found.contains(&"keep: Bookmarks does not hold https://example.com/after".to_string()),
        "{found:?}"
    );
    let mut r = good();
    r.get_mut("keep").unwrap()["events"]
        .as_array_mut()
        .unwrap()
        .push(json!("local_state_put_back"));
    let found = problems(&r);
    assert!(
        found.contains(&"keep: update.log shows local_state_put_back".to_string()),
        "{found:?}"
    );
}

#[test]
fn try_again_keeps_the_new_version_without_fallback() {
    let found = changed("try-again", "current", json!([OLD, NEW]));
    assert!(
        found.iter().any(|p| p.starts_with("try-again: current names")),
        "{found:?}"
    );
    let found = changed("try-again", "passed_over", json!(NEW));
    assert!(
        found.contains(&"try-again: 160.0.8195.1900 was passed over".to_string()),
        "{found:?}"
    );
    let found = changed("try-again", "running", json!([OLD]));
    assert!(
        found.iter().any(|p| p.starts_with("try-again: the browser runs")),
        "{found:?}"
    );
}

#[test]
fn try_again_needs_four_crashes_one_good_start_and_no_fallback() {
    let mut r = good();
    r.get_mut("try-again").unwrap()["events"] = json!([
        "start_crashed",
        "start_crashed",
        "start_crashed",
        "start_asked",
        "start_asked",
        "start_good"
    ]);
    let found = problems(&r);
    assert!(
        found.contains(&"try-again: update.log shows start_crashed 3 time(s), not 4".to_string()),
        "{found:?}"
    );
    let mut r = good();
    r.get_mut("try-again").unwrap()["events"] =
        json!(["start_crashed", "start_crashed", "start_crashed", "start_crashed"]);
    let found = problems(&r);
    assert!(
        found.contains(&"try-again: update.log shows no start_good".to_string()),
        "{found:?}"
    );
    let mut r = good();
    r.get_mut("try-again").unwrap()["events"]
        .as_array_mut()
        .unwrap()
        .push(json!("start_fell_back"));
    let found = problems(&r);
    assert!(
        found.contains(&"try-again: update.log shows start_fell_back".to_string()),
        "{found:?}"
    );
}

#[test]
fn closed_needs_the_process_to_end_by_itself_and_start_guard_as_left() {
    let found = changed("closed", "ended_after_close", json!(false));
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("closed: the browser did not end by itself")),
        "{found:?}"
    );
    let found = changed("closed", "start_guard_after_close", json!(format!("{NEW} 0 good 0\n")));
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("closed: start-guard after the question was closed says")),
        "{found:?}"
    );
}

#[test]
fn closed_after_the_second_question_is_as_keep() {
    let found = changed("closed", "bookmarks", json!(BEFORE));
    assert!(
        found.contains(&"closed: Bookmarks does not hold https://example.com/after".to_string()),
        "{found:?}"
    );
    let mut r = good();
    r.get_mut("closed").unwrap()["events"]
        .as_array_mut()
        .unwrap()
        .push(json!("local_state_put_back"));
    let found = problems(&r);
    assert!(
        found.contains(&"closed: update.log shows local_state_put_back".to_string()),
        "{found:?}"
    );
}

#[test]
fn damaged_is_not_offered_and_keeps_the_profile() {
    let found = changed("damaged", "asked", json!(["put_back"]));
    assert!(found.iter().any(|p| p.starts_with("damaged: asked is")), "{found:?}");
    let found = changed("damaged", "bookmarks", json!(BEFORE));
    assert!(
        found.contains(&"damaged: Bookmarks does not hold https://example.com/after".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_file_that_cannot_be_read_is_a_problem_never_a_pass() {
    let found = changed("put-back", "bookmarks", Value::Null);
    assert!(
        found.contains(&"put-back: Bookmarks could not be read".to_string()),
        "{found:?}"
    );
    let found = changed("put-back", "local_state", Value::Null);
    assert!(
        found.contains(&"put-back: Local State could not be read".to_string()),
        "{found:?}"
    );
    let found = changed("keep", "local_state", json!("{}"));
    assert_eq!(found, [format!("keep: Local State does not hold {MARK_AFTER_UPDATE}")]);
    let mut hung = good();
    hung.get_mut("keep").unwrap()["starts"][1]["ended"] = json!(false);
    assert_eq!(problems(&hung), ["keep: start 2 crashed and did not end"]);
    let found = changed("keep", "passed_over", Value::Null);
    assert!(
        found.contains(&"keep: passed-over could not be read".to_string()),
        "{found:?}"
    );
    let found = changed("closed", "start_guard_after_close", Value::Null);
    assert!(
        found.contains(&"closed: start-guard could not be read after the question was closed".to_string()),
        "{found:?}"
    );
    let found = changed("keep", "start_guard", Value::Null);
    assert!(
        found.contains(&"keep: start-guard could not be read".to_string()),
        "{found:?}"
    );
}

#[test]
fn prepare_refuses_missing_inputs_before_deleting_work() {
    let temp = Temp::new("question-prepare");
    let work = temp.path().join("work");
    let tools = tools(temp.path(), &PROGRAMS);
    let zip = temp.path().join("portable.zip");
    fs::write(&zip, b"PK").unwrap();
    let previous = temp.path().join("previous");
    fs::create_dir_all(&previous).unwrap();
    let missing = temp.path().join("none");
    match prepare(&work, &zip, &missing, &tools) {
        Err(Error::Value(text)) => assert!(text.starts_with("--previous "), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(!work.exists());
    match prepare(&work, &missing, &previous, &tools) {
        Err(Error::Value(text)) => assert!(text.starts_with("--portable "), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(!work.exists());
    prepare(&work, &zip, &previous, &tools).unwrap();
    assert!(work.join("in").join("portable.zip").is_file());
    assert!(work.join("in").join("previous").is_dir());
    assert!(work
        .join("in")
        .join("tools")
        .join("thoron-qa-sandbox-inside.exe")
        .is_file());
}

#[test]
fn main_refuses_before_anything_starts() {
    let temp = Temp::new("question-main");
    let started = Cell::new(0);
    let start = |_: &Path| -> io::Result<()> {
        started.set(started.get() + 1);
        Ok(())
    };
    let hooks = Hooks {
        sandbox: temp.path().join("missing-sandbox.exe"),
        sandbox_running: &|| false,
        start: &start,
        close: &|| {},
    };
    let work = temp.path().join("work");
    let portable = temp.path().join("portable.zip");
    fs::write(&portable, b"PK").unwrap();
    let previous = temp.path().join("previous");
    fs::create_dir_all(&previous).unwrap();
    let argv: Vec<String> = [
        "--portable",
        &portable.display().to_string(),
        "--previous",
        &previous.display().to_string(),
        "--work",
        &work.display().to_string(),
        "--tools",
        &tools(temp.path(), &PROGRAMS).display().to_string(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &argv, &mut out, &mut err), 2);
    let said = String::from_utf8(out).unwrap();
    assert!(
        said.starts_with("PROFILE QUESTION CHECK: refused (Windows Sandbox is not on)"),
        "{said}"
    );
    assert_eq!(started.get(), 0);
}
