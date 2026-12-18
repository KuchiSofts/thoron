// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-start-guard-check`: the parts of the check that run without Windows
//! Sandbox.

use std::fs;

use thoron_common::pyjson::json;
use thoron_qa::error::Error;

use super::fake_system::FakeSystem;
use super::update_checks::{results, tools};
use super::Temp;
use crate::sandbox_start_guard_check::*;

const NEW: &str = "160.0.8195.1900";
const OLD: &str = "159.0.8154.3405";
const TEMP: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp"; // privacy-check: allow (Windows Sandbox's own account)

fn root(case: &str) -> String {
    format!(r"{TEMP}\guard-test\{case}\ThoronPortable")
}

fn update(case: &str, name: &str) -> String {
    format!(r"{}\Application\Update\{name}", root(case))
}

/// What the fake does at a start.
type OnStart = Box<dyn Fn(&FakeSystem)>;

/// A line added to a file of the fake.
fn append(s: &FakeSystem, path: &str, line: &str) {
    let mut text = s.text(path).unwrap_or_default();
    text.push_str(line);
    text.push('\n');
    s.put(path, text.as_bytes());
}

fn event(s: &FakeSystem, case: &str, name: &str) {
    append(
        s,
        &update(case, "update.log"),
        &format!("20261218T093600Z {name} running={NEW} crashed=0"),
    );
}

/// The Sandbox with a package of both versions and a crashing build. The starts, in their order: 0 to 2 the
/// crashing version, 3 the fourth start of that case; 4 to 6 the starts ended from outside, 7 the fourth start
/// of that case; 8 to 10 the starts closed by hand. `falls_back` says whether the crashing case goes back as the
/// browser does.
fn sandbox_with_packages(falls_back: bool) -> FakeSystem {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        (
            "ThoronPortable/Application/current",
            b"160.0.8195.1900\n159.0.8154.3405\n",
        ),
        ("ThoronPortable/Application/160.0.8195.1900/thoron.exe", b"MZ"),
        ("ThoronPortable/Application/159.0.8154.3405/thoron.exe", b"MZ"),
    ];
    system.put(r"C:\ThoronTest\in\crashing\thoron.exe", b"MZ crash");
    system.versions.borrow_mut().push((
        format!(r"{TEMP}\guard-test\crashing-build\crashing\thoron.exe"),
        NEW.to_string(),
    ));
    let mut on_start: Vec<(usize, OnStart)> = Vec::new();
    for i in 0..3 {
        on_start.push((
            i,
            Box::new(move |s: &FakeSystem| {
                s.put(
                    &format!(r"{}\User Data\Crashpad\reports\{i}.dmp", root("crash")),
                    b"MDMP",
                );
                if i > 0 {
                    event(s, "crash", "start_crashed");
                }
            }),
        ));
    }
    on_start.push((
        3,
        Box::new(move |s: &FakeSystem| {
            if falls_back {
                event(s, "crash", "start_crashed");
                event(s, "crash", "start_fell_back");
                s.put(&update("crash", "passed-over"), NEW.as_bytes());
                s.put(
                    &format!(r"{}\Application\current", root("crash")),
                    format!("{OLD}\n{NEW}\n").as_bytes(),
                );
                s.listed
                    .borrow_mut()
                    .push((77, format!(r"{}\Application\{OLD}\thoron.exe", root("crash"))));
                event(s, "crash", "start_good");
            } else {
                s.listed
                    .borrow_mut()
                    .push((77, format!(r"{}\Application\{NEW}\thoron.exe", root("crash"))));
            }
        }),
    ));
    for i in 4..8 {
        on_start.push((
            i,
            Box::new(move |s: &FakeSystem| {
                if i > 4 {
                    event(s, "kill", "start_ended_outside");
                }
                let phase = if i == 7 { "good" } else { "starting" };
                s.put(
                    &update("kill", "start-guard"),
                    format!("{NEW} 0 {phase} 0\n").as_bytes(),
                );
            }),
        ));
    }
    on_start.push((
        8,
        Box::new(|s: &FakeSystem| {
            s.put(&update("close", "start-guard"), format!("{NEW} 0 good 0\n").as_bytes());
            event(s, "close", "start_good");
        }),
    ));
    system.on_start = on_start;
    system
}

#[test]
fn a_build_version_is_four_numbers() {
    assert_eq!(version_numbers(NEW), Some([160, 0, 8195, 1900]));
    assert!(version_numbers(OLD) < version_numbers(NEW));
    assert_eq!(version_numbers("160.0.8195"), None);
    assert_eq!(version_numbers("160.0.8195.x"), None);
    assert_eq!(version_numbers("160.0..1"), None);
}

#[test]
fn the_record_says_starting_only_for_its_version() {
    assert!(says_starting("160.0.8195.1900 2 starting 133789\n", NEW));
    assert!(!says_starting("160.0.8195.1900 0 good 0", NEW));
    assert!(!says_starting("159.0.8154.3405 0 starting 0", NEW));
    assert!(!says_starting("", NEW));
    assert_eq!(
        guard_events(&["look_start".into(), "start_good".into(), "snapshot_taken".into()]),
        ["start_good"]
    );
}

#[test]
fn a_copy_that_falls_back_and_stays_passes() {
    let system = sandbox_with_packages(true);
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = results(&system);
    assert_eq!(r["new"], json!(NEW));
    assert_eq!(r["old"], json!(OLD));
    assert_eq!(problems(&r), Vec::<String>::new(), "{r:?}");
    let done = system.done.borrow();
    // each case has its own copy, the crashing build in the new version's folder of the first
    for case in CASES {
        assert!(done.iter().any(|l| l.starts_with(&format!(
            r"Expand-Archive C:\ThoronTest\in\portable.zip {TEMP}\guard-test\{case}"
        ))));
    }
    assert!(done
        .iter()
        .any(|l| l == &format!(r"Remove-Item {}\Application\{NEW} -Recurse", root("crash"))));
    assert_eq!(
        done.iter()
            .filter(|l| l.as_str() == "taskkill.exe /f /im thoron.exe")
            .count(),
        STARTS
    );
    assert_eq!(done.last().map(String::as_str), Some("Stop-Computer -Force"));
}

#[test]
fn a_copy_that_keeps_the_crashing_version_fails() {
    let system = sandbox_with_packages(false);
    let mut out = Vec::new();
    logon(&system, &mut out);
    let found = problems(&results(&system));
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("crash: current names 160.0.8195.1900")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|p| p.starts_with("crash: passed-over is")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("crash: the browser runs 160.0.8195.1900")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|p| p.starts_with("crash: update.log shows start_crashed, start_crashed,")),
        "{found:?}"
    );
    assert!(
        !found.iter().any(|p| p.starts_with("kill") || p.starts_with("close")),
        "{found:?}"
    );
}

#[test]
fn a_crashing_build_of_another_version_stops_the_run() {
    let system = sandbox_with_packages(true);
    system.versions.borrow_mut().push((
        format!(r"{TEMP}\guard-test\crashing-build\crashing\thoron.exe"),
        "160.0.8195.1800".into(),
    ));
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert_eq!(
        r["error"],
        json!("the crashing build is 160.0.8195.1800, not the new version 160.0.8195.1900")
    );
    assert!(!system.done.borrow().iter().any(|l| l.contains("Remove-Item")));
}

#[test]
fn a_package_without_the_version_before_stops_the_run() {
    let mut system = sandbox_with_packages(true);
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"160.0.8195.1900\n"),
        ("ThoronPortable/Application/160.0.8195.1900/thoron.exe", b"MZ"),
    ];
    let mut out = Vec::new();
    logon(&system, &mut out);
    assert_eq!(
        results(&system)["error"],
        json!(r"Application\current names 1 version(s), not the new one and the one before")
    );
}

#[test]
fn the_version_before_comes_from_previous_when_given() {
    let system = sandbox_with_packages(true);
    // the package of the version before, as a folder
    system.put(r"C:\ThoronTest\in\previous\Thoron.exe", b"MZ");
    system.put(
        r"C:\ThoronTest\in\previous\Application\current",
        format!("{OLD}\n").as_bytes(),
    );
    system.put(
        &format!(r"C:\ThoronTest\in\previous\Application\{OLD}\thoron.exe"),
        b"MZ old",
    );
    let mut out = Vec::new();
    logon(&system, &mut out);
    let current = system.text(&format!(r"{}\Application\current", root("kill"))).unwrap();
    assert_eq!(current, format!("{NEW}\n{OLD}\n"));
    assert_eq!(
        system
            .text(&format!(r"{}\Application\{OLD}\thoron.exe", root("close")))
            .as_deref(),
        Some("MZ old")
    );
}

#[test]
fn starts_not_ended_while_starting_are_not_proven() {
    let r = super::object(json!({"done": true, "new": NEW, "old": OLD,
        "kill": {"starts": [{"killed_starting": true}, {"killed_starting": false}, {"killed_starting": true}],
                 "window": true, "current": [NEW, OLD], "passed_over": "", "running": [NEW],
                 "events": ["start_ended_outside", "start_ended_outside"]}}));
    let found = problems(&r);
    assert!(
        found.contains(&"kill: start 2 was not ended while start-guard said starting (not proven)".to_string()),
        "{found:?}"
    );
    assert!(
        found.contains(&"kill: update.log shows start_ended_outside 2 time(s), not 3".to_string()),
        "{found:?}"
    );
}

#[test]
fn prepare_refuses_inputs_that_are_not_there() {
    let temp = Temp::new("guard-prepare");
    let work = temp.path().join("work");
    let tools = tools(temp.path(), &PROGRAMS);
    let zip = temp.path().join("p.zip");
    fs::write(&zip, b"PK").unwrap();
    let crashing = temp.path().join("160.0.8195.1900");
    fs::create_dir_all(&crashing).unwrap();
    fs::write(crashing.join("thoron.exe"), b"MZ").unwrap();
    match prepare(&work, &zip, Some(&temp.path().join("none")), &crashing, &tools) {
        Err(Error::Value(text)) => assert!(text.starts_with("--previous "), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(!work.exists());
    prepare(&work, &zip, None, &crashing, &tools).unwrap();
    assert!(work.join("in").join("portable.zip").is_file());
    assert!(work.join("in").join("crashing").join("thoron.exe").is_file());
    assert!(!work.join("in").join("previous").exists());
}

#[test]
fn a_close_case_without_an_early_close_is_noted_not_failed() {
    let r = super::object(json!({"close": {"starts": [{"window": true, "closed": true}],
                                           "events": ["start_good"]}}));
    assert_eq!(
        notes(&r),
        ["close: no start was closed before its first idle moment (no start_ended in update.log)"]
    );
    let r = super::object(json!({"close": {"events": ["start_ended", "start_good"]}}));
    assert!(notes(&r).is_empty());
    let r = super::object(json!({"close": {"starts": [{"window": true, "closed": false}]}}));
    assert!(problems(&r).contains(&"close: start 1 did not end when its window was closed".to_string()));
}
