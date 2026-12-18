// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-start-snapshot-check`: the parts of the check that run without Windows
//! Sandbox.

use std::fs;
use std::io;
use std::path::Path;

use thoron_common::pyjson::json;
use thoron_qa::error::Error;

use super::fake_system::FakeSystem;
use super::update_checks::{results, sandbox, tools};
use super::{object, Temp};
use crate::sandbox_start_snapshot_check::*;
use crate::update_checks::Hooks;

const NEW: &str = "160.0.8195.1900";
const ROOT: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp\snapshot-test\ThoronPortable"; // privacy-check: allow (Windows Sandbox's own account)

fn update(name: &str) -> String {
    format!(r"{ROOT}\Application\Update\{name}")
}

fn snapshot_record() -> String {
    format!(r"{ROOT}\Snapshots\before-{NEW}\snapshot.json")
}

/// The Sandbox with the package brought in as a zip. The starts, in their order: 0 the launcher, 1 the first
/// snapshot, 2 the browser with another profile folder, 3 the launcher again, 4 the second snapshot, 5 the
/// comparison. `takes` says whether the third start takes the snapshot as the browser does.
fn sandbox_with_package(takes: bool) -> FakeSystem {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        (
            "ThoronPortable/Application/current",
            b"160.0.8195.1900\n159.0.8154.3405\n",
        ),
        ("ThoronPortable/Application/160.0.8195.1900/thoron.exe", b"MZ"),
    ];
    system.dirs.borrow_mut().push(
        r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp\snapshot-test\ThoronPortable".into(), // privacy-check: allow
    );
    system.window_programs = vec![r"Application\160.0.8195.1900\thoron.exe"];
    system.spawns = vec![("other-profile", 4001)];
    system.on_start = vec![
        (
            0,
            Box::new(|s: &FakeSystem| s.put(&format!(r"{ROOT}\User Data\Local State"), b"{}")),
        ),
        (
            3,
            Box::new(move |s: &FakeSystem| {
                if takes {
                    s.files.borrow_mut().remove(&update("pending-snapshot"));
                    s.put(&snapshot_record(), b"{}");
                    s.put(
                        &update("update.log"),
                        b"20261218T093600Z snapshot_taken before=159.0.0.0 running=160.0.8195.1900 profiles=1\n",
                    );
                }
            }),
        ),
    ];
    system
}

#[test]
fn the_marker_names_the_major_version_before() {
    assert_eq!(older_major(NEW).as_deref(), Some("159.0.0.0"));
    assert_eq!(older_major("1.2.3.4").as_deref(), Some("0.0.0.0"));
    assert_eq!(older_major("0.1.2.3"), None);
    assert_eq!(older_major("160.0.8195"), None);
    assert_eq!(older_major("160.0.x.1"), None);
    assert_eq!(label(NEW), "before-160.0.8195.1900");
}

#[test]
fn a_snapshot_taken_at_the_own_start_passes() {
    let system = sandbox_with_package(true);
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = results(&system);
    assert_eq!(r["running"], json!(NEW));
    assert_eq!(r["before"], json!("159.0.0.0"));
    assert_eq!(problems(&r), Vec::<String>::new(), "{r:?}");
    // the marker as the updater writes it: the version alone
    let done = system.done.borrow();
    assert!(done
        .iter()
        .any(|l| l == &format!("write {}", update("pending-snapshot"))));
    // the other profile folder is one argument without quotes, and the browser of the version is started
    assert!(done.iter().any(|l| l.starts_with(&format!(
        r"start {ROOT}\Application\{NEW}\thoron.exe --user-data-dir=C:\Users\WDAGUtilityAccount\AppData\Local\Temp\other-profile --no-first-run" // privacy-check: allow
    ))));
    assert_eq!(done.last().map(String::as_str), Some("Stop-Computer -Force"));
}

#[test]
fn no_snapshot_at_the_own_start_fails_with_each_reason() {
    let system = sandbox_with_package(false);
    let mut out = Vec::new();
    logon(&system, &mut out);
    let found = problems(&results(&system));
    assert!(
        found.iter().any(|p| p.contains(r"no Snapshots\before-160.0.8195.1900")),
        "{found:?}"
    );
    assert!(
        found.iter().any(|p| p.contains("pending-snapshot is still there")),
        "{found:?}"
    );
    assert!(found.iter().any(|p| p.contains("no snapshot_taken")), "{found:?}");
}

#[test]
fn a_start_with_another_folder_that_takes_the_marker_fails() {
    let mut system = sandbox_with_package(true);
    system.on_start.push((
        2,
        Box::new(|s: &FakeSystem| {
            s.files.borrow_mut().remove(&update("pending-snapshot"));
        }),
    ));
    let mut out = Vec::new();
    logon(&system, &mut out);
    let found = problems(&results(&system));
    assert!(
        found.contains(&"other folder: a start with another profile folder took the marker".to_string()),
        "{found:?}"
    );
}

#[test]
fn a_package_without_current_stops_the_run() {
    let mut system = sandbox_with_package(true);
    system.archive.retain(|(name, _)| !name.ends_with("current"));
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert_eq!(r["error"], json!(r"the package's Application\current names no version"));
    assert_eq!(r["done"], json!(true));
    assert!(!problems(&r).is_empty());
}

#[test]
fn outside_the_sandbox_nothing_runs() {
    let system = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 2);
    assert!(system.done.borrow().is_empty());
}

#[test]
fn a_profile_that_changed_is_named() {
    let r = object(json!({"done": true, "running": NEW, "before": "159.0.0.0",
        "first": {"window": true, "profile_made": true, "snapshot": 0},
        "marker_written": true,
        "other": {"window": true, "folder_used": true, "marker_kept": true, "snapshot_taken": false},
        "own": {"window": true, "snapshot_folder": true, "snapshot_record": true, "marker_left": false,
                "try_left": false, "events": "snapshot_taken"},
        "profile": {"snapshot": 0, "compare_exit": 1, "compare": "Bookmarks: 1 left\r\n"}}));
    assert_eq!(
        problems(&r),
        ["profile: thoron-profile-check found a difference: Bookmarks: 1 left"]
    );
}

#[test]
fn prepare_puts_the_package_and_the_programs_in() {
    let temp = Temp::new("snapshot-prepare");
    let work = temp.path().join("work");
    let tools = tools(temp.path(), &PROGRAMS);
    let zip = temp.path().join("thoron-portable.zip");
    fs::write(&zip, b"PK").unwrap();
    prepare(&work, &zip, &tools).unwrap();
    assert!(work.join("in").join("portable.zip").is_file());
    assert!(work.join("in").join("tools").join("thoron-profile-check.exe").is_file());
    match prepare(&work, &temp.path().join("none.zip"), &tools) {
        Err(Error::Value(text)) => assert!(text.contains("is not there"), "{text}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn main_refuses_before_anything_starts() {
    let temp = Temp::new("snapshot-main");
    let started = std::cell::Cell::new(0);
    let start = |_: &Path| -> io::Result<()> {
        started.set(started.get() + 1);
        Ok(())
    };
    let hooks = Hooks {
        sandbox: sandbox(temp.path()),
        sandbox_running: &|| false,
        start: &start,
        close: &|| {},
    };
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--portable",
        &temp.path().join("none.zip").display().to_string(),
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
    assert!(said.starts_with("START SNAPSHOT CHECK: refused (--portable "), "{said}");
    assert_eq!(started.get(), 0);
}
