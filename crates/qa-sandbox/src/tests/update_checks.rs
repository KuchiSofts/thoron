// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of what the update checks share (`update_checks`), and the helpers their tests share.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::Error;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::update_checks::*;

/// out\results.json as a logon command left it, as the findings the PC reads.
pub fn results(system: &FakeSystem) -> Map {
    let text = system.text(r"C:\ThoronTest\out\results.json").expect("results.json");
    let text = text.trim_start_matches('\u{feff}').trim_end();
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    value.into_object().unwrap()
}

/// A --tools folder that holds each program (empty files: nothing runs them here).
pub fn tools(temp: &Path, programs: &[(&str, &str)]) -> PathBuf {
    let folder = temp.join("tools");
    fs::create_dir_all(&folder).unwrap();
    for (name, _) in programs {
        fs::write(folder.join(format!("{name}.exe")), b"").unwrap();
    }
    folder
}

/// Hooks with a Sandbox program that is there (a file in `temp`) and none running, that count starts and closes.
pub struct Calls {
    pub start: Cell<usize>,
    pub close: Cell<usize>,
}

impl Calls {
    pub fn new() -> Calls {
        Calls {
            start: Cell::new(0),
            close: Cell::new(0),
        }
    }
}

/// The Sandbox's program: a file in `temp`.
pub fn sandbox(temp: &Path) -> PathBuf {
    let file = temp.join("WindowsSandbox.exe");
    fs::write(&file, b"").unwrap();
    file
}

#[test]
fn the_events_of_update_log_are_its_second_words() {
    let text = "20261218T093600Z start_crashed running=160.0.8195.1900 crashed=1\r\n\
                20261218T093700Z start_fell_back running=160.0.8195.1900 crashed=3 back=159.0.8154.3405\n\
                \n";
    assert_eq!(log_events(text), ["start_crashed", "start_fell_back"]);
    assert!(log_events("").is_empty());
}

#[test]
fn a_package_is_found_in_its_folder_or_one_below() {
    let system = FakeSystem::sandbox();
    system.put(r"C:\t\a\Thoron.exe", b"");
    system.put(r"C:\t\b\x\Thoron.exe", b"");
    system
        .dirs
        .borrow_mut()
        .extend([r"C:\t\b".to_string(), r"C:\t\b\x".to_string()]);
    assert_eq!(holding(&system, r"C:\t\a", "Thoron.exe").as_deref(), Some(r"C:\t\a"));
    assert_eq!(holding(&system, r"C:\t\b", "Thoron.exe").as_deref(), Some(r"C:\t\b\x"));
    assert_eq!(holding(&system, r"C:\t\c", "Thoron.exe"), None);
}

#[test]
fn current_names_the_version_that_starts_then_the_one_before() {
    let system = FakeSystem::sandbox();
    system.put(r"C:\p\Application\current", b"160.0.8195.1900\r\n 159.0.8154.3405 \n\n");
    assert_eq!(current(&system, r"C:\p"), ["160.0.8195.1900", "159.0.8154.3405"]);
    assert!(current(&system, r"C:\q").is_empty());
}

#[test]
fn only_dmp_files_are_crash_reports() {
    let system = FakeSystem::sandbox();
    for name in ["a.dmp", "b.DMP", "c.meta", "settings.dat"] {
        system.put(&format!(r"C:\r\{name}"), b"");
    }
    assert_eq!(crash_reports(&system, r"C:\r"), 2);
    assert_eq!(crash_reports(&system, r"C:\none"), 0);
}

#[test]
fn the_running_versions_are_those_of_the_copy() {
    let system = FakeSystem::sandbox();
    system.listed.borrow_mut().extend([
        (1, r"C:\P\Application\159.0.8154.3405\thoron.exe".to_string()),
        (2, r"C:\p\application\159.0.8154.3405\THORON.EXE".to_string()),
        (3, r"C:\other\Application\160.0.8195.1900\thoron.exe".to_string()),
        (4, r"C:\p\Application\160.0.8195.1900\thoron_update.exe".to_string()),
    ]);
    assert_eq!(running_versions(&system, r"C:\p"), ["159.0.8154.3405"]);
}

#[test]
fn a_package_is_brought_in_as_a_zip_or_a_folder() {
    let temp = Temp::new("uc-bring");
    let work = temp.path().join("work");
    fs::create_dir_all(work.join("in")).unwrap();
    let zip = temp.path().join("p.zip");
    fs::write(&zip, b"PK").unwrap();
    bring_in(&zip, &work, "--portable", "portable").unwrap();
    assert!(work.join("in").join("portable.zip").is_file());
    let folder = temp.path().join("pkg");
    fs::create_dir_all(folder.join("Application")).unwrap();
    fs::write(folder.join("Thoron.exe"), b"MZ").unwrap();
    bring_in(&folder, &work, "--previous", "previous").unwrap();
    assert!(work.join("in").join("previous").join("Thoron.exe").is_file());
    let other = temp.path().join("p.txt");
    fs::write(&other, b"").unwrap();
    match bring_in(&other, &work, "--crashing", "crashing") {
        Err(Error::Value(text)) => assert!(text.contains("neither a folder nor a .zip"), "{text}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_work_folder_with_more_in_it_is_refused_before_anything_is_deleted() {
    let temp = Temp::new("uc-work");
    let work = temp.path().join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("keep.txt"), b"mine").unwrap();
    let programs = [("thoron-qa-sandbox-inside", "thoron-qa-sandbox")];
    let tools = tools(temp.path(), &programs);
    match prepare_work(&work, &tools, &programs) {
        Err(Error::Value(text)) => assert!(text.contains("keep.txt"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(work.join("keep.txt").is_file());
    match prepare_work(&work, &temp.path().join("none"), &programs) {
        Err(Error::Value(text)) => assert!(text.contains("cargo build --release -p thoron-qa-sandbox"), "{text}"),
        other => panic!("{other:?}"),
    }
    fs::remove_file(work.join("keep.txt")).unwrap();
    prepare_work(&work, &tools, &programs).unwrap();
    assert!(work
        .join("in")
        .join("tools")
        .join("thoron-qa-sandbox-inside.exe")
        .is_file());
    assert!(work.join("out").is_dir());
}

#[test]
fn no_sandbox_is_started_without_its_program_or_beside_another() {
    let temp = Temp::new("uc-refuse");
    let calls = Calls::new();
    let start = |_: &Path| -> io::Result<()> {
        calls.start.set(calls.start.get() + 1);
        Ok(())
    };
    let close = || calls.close.set(calls.close.get() + 1);
    let hooks = Hooks {
        sandbox: temp.path().join("missing.exe"),
        sandbox_running: &|| false,
        start: &start,
        close: &close,
    };
    assert_eq!(sandbox_refusal(&hooks).as_deref(), Some("Windows Sandbox is not on"));
    let found = run(&hooks, temp.path(), "x.wsb", "<Configuration/>", 1.0);
    assert_eq!(found["error"], json!("Windows Sandbox is not on"));
    let hooks = Hooks {
        sandbox: sandbox(temp.path()),
        sandbox_running: &|| true,
        start: &start,
        close: &close,
    };
    assert!(sandbox_refusal(&hooks).unwrap().contains("already runs"));
    assert_eq!(calls.start.get(), 0);
}

#[test]
fn a_run_that_never_ends_says_how_far_it_got() {
    let temp = Temp::new("uc-run");
    fs::create_dir_all(temp.path().join("out")).unwrap();
    fs::write(
        temp.path().join("out").join("results.json"),
        "{\"reached\": \"own start\"}",
    )
    .unwrap();
    let calls = Calls::new();
    let start = |_: &Path| -> io::Result<()> {
        calls.start.set(calls.start.get() + 1);
        Ok(())
    };
    let close = || calls.close.set(calls.close.get() + 1);
    let hooks = Hooks {
        sandbox: sandbox(temp.path()),
        sandbox_running: &|| false,
        start: &start,
        close: &close,
    };
    let found = run(&hooks, temp.path(), "x.wsb", "<Configuration/>", 0.0);
    assert_eq!(found["error"], json!("no end within 0 s; it got as far as: own start"));
    assert_eq!((calls.start.get(), calls.close.get()), (1, 1));
    assert!(temp.path().join("x.wsb").is_file());
}

#[test]
fn a_step_field_is_read_as_the_run_saved_it() {
    let r = json!({"a": {"yes": true, "no": false, "n": 0, "list": ["x", "y"], "one": "z"}})
        .into_object()
        .unwrap();
    assert!(yes(&r, "a", "yes"));
    assert!(!yes(&r, "a", "no"));
    assert!(!yes(&r, "b", "yes"));
    assert_eq!(text(&r, "a", "n"), "0");
    assert_eq!(texts(&r, "a", "list"), ["x", "y"]);
    assert_eq!(texts(&r, "a", "one"), ["z"]);
    assert!(texts(&r, "a", "none").is_empty());
    assert_eq!(verdict(&[]), ("PASSED".to_string(), 0));
    assert_eq!(verdict(&["x".into()]), ("FAILED (1 problem(s))".to_string(), 1));
}
