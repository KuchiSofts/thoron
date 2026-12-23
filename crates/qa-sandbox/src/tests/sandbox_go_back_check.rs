// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-go-back-check`: the parts of the check that run without Windows Sandbox.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::error::Error;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::way_back_page::{as_wanted, Act, Expected};

use super::fake_system::FakeSystem;
use super::update_checks::{results, tools};
use super::Temp;
use crate::logon::System;
use crate::sandbox_go_back_check::*;
use crate::sandbox_profile_question_check::{after, BEFORE};
use crate::update_checks::Hooks;

const NEW: &str = "161.0.8300.4501";
const OLD: &str = "160.0.8195.4505";
const OLD_SAME: &str = "161.0.8200.1234";
const TEMP: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local\Temp"; // privacy-check: allow

fn root(case: &str) -> String {
    format!(r"{TEMP}\go-back-test\{case}\ThoronPortable")
}

fn event(s: &FakeSystem, root: &str, body: &str) {
    let path = format!(r"{root}\Application\Update\update.log");
    let mut text = s.text(&path).unwrap_or_default();
    text.push_str("20261218T093600Z ");
    text.push_str(body);
    text.push('\n');
    s.put(&path, text.as_bytes());
}

fn old_version(major: bool) -> &'static str {
    if major {
        OLD
    } else {
        OLD_SAME
    }
}

/// The browser's way back as the drive's process does it.
fn simulate_drive(s: &FakeSystem, case: &str, root: &str, new: &str, old: &str, major: bool) {
    let going_back = matches!(case, "go-back" | "put-back" | "damaged" | "no-copy");
    if going_back {
        s.put(
            &format!(r"{root}\Application\current"),
            format!("{old}\n{new}\n").as_bytes(),
        );
        s.put(&format!(r"{root}\Application\Update\passed-over"), new.as_bytes());
        *s.listed.borrow_mut() = vec![(4000, format!(r"{root}\Application\{old}\thoron.exe"))];
        let reason = if case == "put-back" { "put_back" } else { "keep" };
        event(
            s,
            root,
            &format!("went_back_as_asked running={new} crashed=0 back={old} reason={reason}"),
        );
        if case == "put-back" {
            event(s, root, &format!("local_state_put_back running={new} crashed=0"));
            s.put(&format!(r"{root}\User Data\Default\Bookmarks"), BEFORE.as_bytes());
            s.put(&format!(r"{root}\User Data\Local State"), b"{}");
        } else {
            s.put(&format!(r"{root}\User Data\Default\Bookmarks"), after().as_bytes());
            s.put(
                &format!(r"{root}\User Data\Local State"),
                br#"{"thoron_check_after_update": true}"#,
            );
        }
    } else {
        event(s, root, &format!("start_good running={new} crashed=0"));
        s.put(
            &format!(r"{root}\Application\current"),
            format!("{new}\n{old}\n").as_bytes(),
        );
        s.files
            .borrow_mut()
            .remove(&format!(r"{root}\Application\Update\passed-over"));
        *s.listed.borrow_mut() = vec![(4000, format!(r"{root}\Application\{new}\thoron.exe"))];
        s.put(&format!(r"{root}\User Data\Default\Bookmarks"), after().as_bytes());
        s.put(
            &format!(r"{root}\User Data\Local State"),
            br#"{"thoron_check_after_update": true}"#,
        );
    }
    let act = match case {
        "called-off" => Act::CalledOff,
        "damaged" | "no-copy" => Act::GoBackAnyway,
        _ => Act::GoBack,
    };
    let seen = as_wanted(&Expected {
        act,
        new,
        old,
        major,
        no_copy: case == "no-copy",
    });
    let file = format!(r"C:\ThoronTest\out\drive-{case}.json");
    s.put(&file, py::compact(&seen).as_bytes());
}

/// A Sandbox where either kind of pair does everything well.
fn good_sandbox(major: bool) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let (new, old) = (NEW, old_version(major));
    s.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    s.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"161.0.8300.4501\n"),
        ("ThoronPortable/Application/161.0.8300.4501/thoron.exe", b"MZ"),
    ];
    s.put(r"C:\ThoronTest\in\previous\Thoron.exe", b"MZ");
    s.put(
        r"C:\ThoronTest\in\previous\Application\current",
        format!("{old}\n").as_bytes(),
    );
    s.put(
        &format!(r"C:\ThoronTest\in\previous\Application\{old}\thoron.exe"),
        b"MZ old",
    );
    s.rest = Some(Box::new(|s: &FakeSystem, _url: &str| {
        if s.running("thoron") {
            Ok(json!([{"type": "page", "url": "about:blank"}]))
        } else {
            Err("Unable to connect to the remote server".into())
        }
    }));
    let cases: &[&'static str] = if major { &HIGHER_MAJOR } else { &ONE_MAJOR };
    let mut on_start = std::mem::take(&mut s.on_start);
    for (i, &case) in cases.iter().enumerate() {
        let base = i * 4;
        let r = root(case);
        let r0 = r.clone();
        on_start.push((
            base,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{r0}\User Data\Local State"), b"{}");
            }),
        ));
        let r1 = r.clone();
        let snap = format!(r"{r}\Snapshots\before-{new}");
        on_start.push((
            base + 1,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{r1}\User Data\Local State"), b"{}");
                if major {
                    s.put(&format!(r"{snap}\snapshot.json"), b"{}");
                    s.put(&format!(r"{snap}\Default\Bookmarks"), BEFORE.as_bytes());
                    s.put(&format!(r"{snap}\Local State"), b"{}");
                }
            }),
        ));
        let r3 = r;
        let case_text = case.to_string();
        let new_text = new.to_string();
        let old_text = old.to_string();
        on_start.push((
            base + 3,
            Box::new(move |s: &FakeSystem| {
                simulate_drive(s, &case_text, &r3, &new_text, &old_text, major);
            }),
        ));
    }
    s.on_start = on_start;
    s
}

fn good(major: bool) -> Results {
    let system = good_sandbox(major);
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = results(&system);
    assert_eq!(problems(&r), Vec::<String>::new(), "{r:?}");
    r
}

#[test]
fn both_kinds_of_pair_pass_and_list_the_cases_they_ran() {
    for major in [false, true] {
        let system = good_sandbox(major);
        assert_eq!(logon(&system, &mut Vec::new()), 0);
        let r = results(&system);
        assert_eq!(problems(&r), Vec::<String>::new(), "{r:?}");
        let want = if major {
            HIGHER_MAJOR.to_vec()
        } else {
            ONE_MAJOR.to_vec()
        };
        let got: Vec<String> = r["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        assert_eq!(got, want);
        if major {
            let damaged = format!(r"{}\Snapshots\before-{NEW}\Default\Bookmarks", root("damaged"));
            assert_eq!(system.text(&damaged).unwrap().len(), BEFORE.len() + 1);
            let snapshot = format!(r"{}\Snapshots\before-{NEW}", root("no-copy"));
            assert!(!system.exists(&snapshot));
        }
    }
}

fn refused_system(old: &str) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(r"C:\ThoronTest\in\portable.zip", b"PK");
    s.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/Application/current", b"161.0.8300.4501\n"),
        ("ThoronPortable/Application/161.0.8300.4501/thoron.exe", b"MZ"),
    ];
    s.put(r"C:\ThoronTest\in\previous\Thoron.exe", b"MZ");
    s.put(
        r"C:\ThoronTest\in\previous\Application\current",
        format!("{old}\n").as_bytes(),
    );
    s.put(
        &format!(r"C:\ThoronTest\in\previous\Application\{old}\thoron.exe"),
        b"MZ old",
    );
    s
}

#[test]
fn a_pair_of_other_major_versions_ends_the_run_with_an_error() {
    for old in ["162.0.1.1", "not-a-version"] {
        let system = refused_system(old);
        let mut out = Vec::new();
        assert_eq!(logon(&system, &mut out), 0);
        let r = results(&system);
        let error = py::str_of(r.get("error"));
        assert!(
            error.contains("major") && error.contains(NEW) && error.contains(old),
            "{error}"
        );
        assert!(!system.done.borrow().iter().any(|line| line.starts_with("start ")));
    }
}

#[test]
fn a_run_that_left_a_case_out_fails() {
    for (major, ran) in [
        (false, json!([])),
        (false, json!(["go-back"])),
        (true, json!(["put-back", "called-off"])),
    ] {
        let mut r = good(major);
        r.insert("cases".into(), ran);
        let found = problems(&r);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("the cases ["), "{found:?}");
    }
    let mut r = good(true);
    r.remove("no-copy");
    assert!(problems(&r).contains(&"no-copy: the page's run wrote nothing".to_string()));
}

/// Each field of the results is judged, and one thing wrong is one sentence with its case's name.
#[test]
fn each_thing_wrong_is_named() {
    let old = OLD_SAME;
    for (case, key, value, said) in [
        (
            "go-back",
            "first_window",
            json!(false),
            "no window came up at the old version's first start".to_string(),
        ),
        (
            "go-back",
            "second_window",
            json!(false),
            "no window came up at the new version's first start".into(),
        ),
        (
            "go-back",
            "devtools",
            json!(false),
            "no page came up in DevTools".into(),
        ),
        (
            "put-back",
            "snapshot",
            json!(false),
            "the new version's first start took no snapshot".into(),
        ),
        (
            "damaged",
            "snapshot",
            Value::Null,
            "the new version's first start took no snapshot".into(),
        ),
        ("go-back", "page", Value::Null, "the page's run wrote nothing".into()),
        (
            "go-back",
            "current",
            json!([NEW, old]),
            format!("current names [{NEW:?}, {old:?}], not {old} first"),
        ),
        (
            "called-off",
            "running",
            json!([OLD]),
            format!("[{OLD:?}] runs, not {NEW} alone"),
        ),
        (
            "put-back",
            "passed_over",
            Value::Null,
            format!("passed-over is None, not {NEW:?}"),
        ),
        ("called-off", "log", Value::Null, "update.log could not be read".into()),
        (
            "no-copy",
            "bookmarks",
            Value::Null,
            "Bookmarks could not be read".into(),
        ),
        (
            "put-back",
            "local_state",
            Value::Null,
            "Local State could not be read".into(),
        ),
    ] {
        let mut r = good(case != "go-back");
        r.get_mut(case).unwrap()[key] = value;
        assert_eq!(problems(&r), [format!("{case}: {said}")], "{case} {key}");
    }
}

/// What the page's own judge says carries the case's name; the case without a snapshot is judged as one.
#[test]
fn what_the_page_did_wrong_is_named_with_its_case() {
    let mut r = good(true);
    r.get_mut("put-back").unwrap()["page"]["after"] = json!(NEW);
    r.get_mut("no-copy").unwrap()["page"]["page"]["no_copy"] = json!("");
    let found = problems(&r);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("put-back: after: "), "{found:?}");
    assert!(found[1].starts_with("no-copy: page: no_copy is"), "{found:?}");
}

#[test]
fn each_drive_command_line_has_its_act_and_case() {
    for major in [false, true] {
        let system = good_sandbox(major);
        let mut out = Vec::new();
        assert_eq!(logon(&system, &mut out), 0);
        let cases: &[&str] = if major { &HIGHER_MAJOR } else { &ONE_MAJOR };
        let done = system.done.borrow();
        for (i, &case) in cases.iter().enumerate() {
            let act = match case {
                "go-back" | "put-back" => "go-back",
                "damaged" | "no-copy" => "go-back-anyway",
                _ => "called-off",
            };
            let start = [
                r#"start C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe go-back-drive "#,
                act,
                r#" 9335 "C:\ThoronTest\out\drive-"#,
                case,
                r#".json" -NoNewWindow 2> C:\ThoronTest\out\drive-"#,
                case,
                "-err.txt",
            ]
            .join("");
            assert!(done.iter().any(|line| line == &start), "{start}");
            let wait = format!("wait {} 600000", i * 4 + 3);
            assert!(done.iter().any(|line| line == &wait), "{wait}");
        }
    }
}

#[test]
fn the_devtools_start_has_the_language_and_port() {
    let system = good_sandbox(false);
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = root("go-back");
    let start = format!(
        "start {r}\\Thoron.exe --no-first-run --no-default-browser-check about:blank \
         --lang=en-US --remote-debugging-port=9335"
    );
    assert!(system.done.borrow().iter().any(|line| line == &start), "{start}");
}

#[test]
fn prepare_refuses_missing_inputs_before_deleting_work() {
    let temp = Temp::new("go-back-prepare");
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
    let temp = Temp::new("go-back-main");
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
        said.starts_with("GO BACK CHECK: refused (Windows Sandbox is not on)"),
        "{said}"
    );
    assert_eq!(started.get(), 0);
}

#[test]
fn outside_the_sandbox_nothing_runs() {
    let system = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 2);
    assert!(system.done.borrow().is_empty());
}

#[test]
fn the_help_and_commands_are_registered() {
    assert!(crate::CHECKS.iter().any(|(name, ..)| *name == "sandbox-go-back-check"));
    assert!(DOC.contains("thoron-qa-sandbox sandbox-go-back-check "));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == DRIVE));
}
