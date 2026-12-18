// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-mini-installer-check`: the parts of the check that run without Windows
//! Sandbox.

use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::error::Error;

use super::fake_system::FakeSystem;
use super::update_checks::{results, tools};
use super::{object, Temp};
use crate::sandbox_mini_installer_check::*;

/// A made-up name for upstream's product.
const UPSTREAM: &str = "Upstream Browser";

fn run(first_install: bool) -> Value {
    json!({"exit": "0", "asked": true, "ok_pressed": true, "close_pressed": false, "setup_seen": true, "no_launch": first_install,
           "browser_before_ok": false, "browser_after_ok": first_install, "from_installer": first_install,
           "key": true, "uninstall_key": true})
}

fn passed() -> Value {
    let mut again = run(false).into_object().unwrap();
    again.insert("exports".into(), json!([0, 0]));
    json!({"done": true, "upstream_name": UPSTREAM, "first": run(true), "update": run(false),
           "upstream": {"exit": "0", "exports": [0, 0]}, "again": Value::Map(again)})
}

/// The exports of upstream's keys as the run left them in `out`.
fn exports(out: &Path, after: [&[u8]; 2]) {
    fs::create_dir_all(out).unwrap();
    for (i, bytes) in after.iter().enumerate() {
        fs::write(out.join(export_name(i, "before")), SAME).unwrap();
        fs::write(out.join(export_name(i, "after")), bytes).unwrap();
    }
}

const SAME: &[u8] = b"\xff\xfeW\x00i\x00n\x00";

#[test]
fn the_keys_are_the_products_own() {
    assert_eq!(
        keys(PRODUCT),
        [
            r"HKCU\Software\Thoron".to_string(),
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Thoron".to_string()
        ]
    );
    assert_eq!(export_name(1, "after"), "upstream-1-after.reg");
}

#[test]
fn upstreams_name_must_be_a_plain_other_name() {
    assert_eq!(name_refusal(UPSTREAM), None);
    assert!(name_refusal("").unwrap().contains("--upstream-name"));
    assert!(name_refusal("thoron").unwrap().contains("Thoron's own"));
    assert!(name_refusal(r"A\B").unwrap().contains("not a plain name"));
    assert_eq!(upstream_name(Some("  Other  "), Path::new("none.exe")), "Other");
    assert_eq!(
        product_of("Upstream Browser Installer\0"),
        "Upstream Browser Installer\0"
    );
    assert_eq!(product_of(" Upstream Browser Installer "), UPSTREAM);
    assert_eq!(product_of("Upstream Browser"), UPSTREAM);
}

#[test]
fn a_first_install_then_updates_beside_upstream_pass() {
    let temp = Temp::new("mini-pass");
    exports(temp.path(), [SAME, SAME]);
    assert_eq!(problems(&object(passed()), temp.path()), Vec::<String>::new());
}

#[test]
fn an_update_taken_for_a_first_install_is_named() {
    let temp = Temp::new("mini-first");
    exports(temp.path(), [SAME, SAME]);
    let mut r = object(passed());
    r.insert("update".into(), run(true));
    let found = problems(&r, temp.path());
    assert_eq!(
        found,
        [
            "update: taken for a first install: setup.exe got --do-not-launch-chrome",
            "update: taken for a first install: the browser started after OK"
        ]
    );
}

#[test]
fn a_first_install_without_the_browser_after_ok_fails() {
    let temp = Temp::new("mini-nobrowser");
    exports(temp.path(), [SAME, SAME]);
    let mut r = object(passed());
    r.insert("first".into(), run(false));
    let found = problems(&r, temp.path());
    assert!(
        found
            .iter()
            .any(|p| p == "first: no browser started after OK on a first install"),
        "{found:?}"
    );
}

#[test]
fn an_upstream_key_changed_by_thorons_run_is_named() {
    let temp = Temp::new("mini-changed");
    exports(temp.path(), [SAME, b"\xff\xfeX\x00"]);
    assert_eq!(
        problems(&object(passed()), temp.path()),
        ["again: upstream's key 2 changed during Thoron's run (8 then 4 bytes)"]
    );
}

#[test]
fn keys_that_were_never_exported_do_not_pass_as_unchanged() {
    let temp = Temp::new("mini-none");
    fs::create_dir_all(temp.path()).unwrap();
    let mut r = object(passed());
    r.insert("upstream".into(), json!({"exit": "0", "exports": [1, 1]}));
    let found = problems(&r, temp.path());
    assert!(found
        .iter()
        .any(|p| p.starts_with("upstream: reg export of upstream's keys ended with 1, 1")));
    assert!(found.iter().any(|p| p == "upstream: upstream's key 1 was not exported"));
    assert!(found.iter().any(|p| p == "again: upstream's key 2 was not exported"));
}

#[test]
fn the_window_is_answered_and_upstreams_keys_written_down() {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\upstream-name.txt", UPSTREAM.as_bytes());
    system.put(r"C:\ThoronTest\in\thoron\mini_installer.exe", b"MZ");
    system.put(r"C:\ThoronTest\in\upstream\upstream_mini_installer.exe", b"MZ");
    // the starts: 0 first, 1 update, 2 upstream's, 3 again; each of Thoron's shows its window
    system.ends_after = vec![("thoron-installer.exe", 300)];
    system
        .dialogs
        .borrow_mut()
        .extend([(1000, 500), (1001, 501), (1003, 503)]);
    system
        .command_lines
        .borrow_mut()
        .push(("setup.exe", 2000, format!(r"setup.exe --install-archive=x {NO_LAUNCH}")));
    system.run_codes = vec![("reg.exe", 0)];
    let mut out = Vec::new();
    assert_eq!(logon(&system, &mut out), 0);
    let r = results(&system);
    assert_eq!(r["upstream_name"], json!(UPSTREAM));
    assert_eq!(r.get("error"), None, "{r:?}");
    for step in THORON_RUNS {
        assert_eq!(r[step]["asked"], json!(true), "{step}");
        assert_eq!(r[step]["ok_pressed"], json!(true), "{step}");
        assert_eq!(r[step]["no_launch"], json!(true), "{step}");
        assert_eq!(r[step]["key"], json!(true), "{step}");
    }
    assert_eq!(r["again"]["exports"], json!([0, 0]));
    let done = system.done.borrow();
    for dialog in [500, 501, 503] {
        assert!(done.iter().any(|l| l == &format!("click {dialog} 6")), "{dialog}");
        assert!(done.iter().any(|l| l == &format!("click {dialog} 1")), "{dialog}");
    }
    // Install is pressed once a run, before OK
    let install = done.iter().position(|l| l == "click 500 6").unwrap();
    let ok = done.iter().position(|l| l == "click 500 1").unwrap();
    assert!(install < ok);
    assert_eq!(done.iter().filter(|l| *l == "click 500 6").count(), 1);
    assert!(done
        .iter()
        .any(|l| l.ends_with(r"upstream-installer.exe --do-not-launch-chrome")));
    assert!(done
        .iter()
        .any(|l| l == r"reg.exe export HKCU\Software\Upstream Browser C:\ThoronTest\out\upstream-0-before.reg /y"));
    assert!(done.iter().any(|l| l
        == r"reg.exe export HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Upstream Browser C:\ThoronTest\out\upstream-1-after.reg /y"));
    assert!(done.iter().any(|l| l == "kill upstream browser"));
    assert_eq!(done.last().map(String::as_str), Some("Stop-Computer -Force"));
}

#[test]
fn a_run_without_upstreams_name_stops_before_any_install() {
    let system = FakeSystem::sandbox();
    let mut out = Vec::new();
    logon(&system, &mut out);
    let r = results(&system);
    assert!(py_str(&r["error"]).contains("--upstream-name"), "{r:?}");
    assert!(!system.done.borrow().iter().any(|l| l.starts_with("start ")));
}

fn py_str(value: &Value) -> String {
    thoron_qa::py::str(value)
}

#[test]
fn prepare_puts_each_installer_and_the_name_in() {
    let temp = Temp::new("mini-prepare");
    let work = temp.path().join("work");
    let tools = tools(temp.path(), &PROGRAMS);
    let ours = temp.path().join("mini_installer.exe");
    let theirs = temp.path().join("upstream_mini_installer.exe");
    fs::write(&ours, b"MZ").unwrap();
    fs::write(&theirs, b"MZ").unwrap();
    match prepare(&work, &ours, &temp.path().join("none.exe"), UPSTREAM, &tools) {
        Err(Error::Value(text)) => assert!(text.starts_with("--upstream "), "{text}"),
        other => panic!("{other:?}"),
    }
    match prepare(&work, &ours, &theirs, "Thoron", &tools) {
        Err(Error::Value(text)) => assert!(text.contains("Thoron's own"), "{text}"),
        other => panic!("{other:?}"),
    }
    assert!(!work.exists());
    prepare(&work, &ours, &theirs, UPSTREAM, &tools).unwrap();
    assert!(work.join("in").join("thoron").join("mini_installer.exe").is_file());
    assert!(work
        .join("in")
        .join("upstream")
        .join("upstream_mini_installer.exe")
        .is_file());
    assert_eq!(
        fs::read_to_string(work.join("in").join("upstream-name.txt")).unwrap(),
        UPSTREAM
    );
}

#[test]
fn a_result_page_that_stays_after_ok_is_named() {
    let temp = Temp::new("mini-close");
    exports(temp.path(), [SAME, SAME]);
    let mut r = object(passed());
    let mut again = run(false).into_object().unwrap();
    again.insert("exports".into(), json!([0, 0]));
    again.insert("close_pressed".into(), json!(true));
    again.insert("exit".into(), json!("12"));
    r.insert("again".into(), Value::Map(again));
    assert_eq!(
        problems(&r, temp.path()),
        [
            "again: the installer ended with '12', not 0",
            "again: the result page stayed after OK and was closed (a failed install's page)"
        ]
    );
}
