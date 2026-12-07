// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-portable-traces`: the parts of the check that do not need Windows Sandbox.

use std::collections::BTreeMap;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::Value;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::logon;
use crate::sandbox_portable_traces::*;

const BEFORE: &str = "Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer]
\"Seen\"=dword:00000001

[HKEY_CURRENT_USER\\Software\\Other]
\"kept\"=\"same\"
";

fn after() -> String {
    BEFORE.replace("\"Seen\"=dword:00000001", "\"Seen\"=dword:00000002")
        + "
[HKEY_CURRENT_USER\\Software\\Thoron]
\"usagestats\"=dword:00000000
\"long\"=hex:01,02,\\
  03,04

[HKEY_CURRENT_USER\\Software\\Thoron\\BLBeacon]
\"state\"=dword:00000000
"
}

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn test_a_registry_export_is_read_with_its_long_values() {
    let entries = reg_entries(&after());
    assert_eq!(
        entries["HKEY_CURRENT_USER\\Software\\Thoron"],
        values(&[("\"usagestats\"", "dword:00000000"), ("\"long\"", "hex:01,02,03,04")])
    );
    assert_eq!(
        entries["HKEY_CURRENT_USER\\Software\\Other"],
        values(&[("\"kept\"", "\"same\"")])
    );
}

#[test]
fn test_new_and_changed_keys_and_values() {
    let changes = reg_changes(&reg_entries(BEFORE), &reg_entries(&after()));
    assert_eq!(
        changes,
        vec![
            "changed value HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer \"Seen\"",
            "new key HKEY_CURRENT_USER\\Software\\Thoron (2 value(s))",
            "new key HKEY_CURRENT_USER\\Software\\Thoron\\BLBeacon (1 value(s))",
        ]
    );
    let thorons: Vec<&String> = changes.iter().filter(|c| !WINDOWS_OWN.is_match(c)).collect();
    assert_eq!(thorons.len(), 2); // Explorer's record is Windows' own
}

#[test]
fn test_tasks_are_compared_by_name() {
    let before = "\"\\Microsoft\\A\",\"18/11/2026 03:05:48\",\"Ready\"\n";
    let after = "\"\\Microsoft\\A\",\"19/11/2026 01:00:00\",\"Ready\"\n\"\\Thoron\\Update\",\"N/A\",\"Ready\"\n";
    assert_eq!(task_changes(before, after), vec!["\\Thoron\\Update"]);
}

#[test]
fn test_the_report() {
    let text = report(&Traces {
        registry: vec!["new key X".into()],
        registry_windows_own: vec!["a".into(), "b".into()],
        tasks: Vec::new(),
        folders: Vec::new(),
    });
    assert!(text.contains("Registry under HKEY_CURRENT_USER: \n- new key X"));
    assert!(text.contains("Scheduled tasks: none"));
    assert!(text.contains("2 registry change(s)"));
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const HOME: &str = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (the Sandbox's account)
const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const TASK: &[u8] = b"\"\\Microsoft\\Windows\\Defrag\",\"N/A\",\"Ready\"\r\n";

/// A Sandbox with the package in `in`, a few names in the profile's folders and one task; `change` changes it
/// before the logon runs.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8) {
    let mut system = make();
    system.put(r"C:\ThoronTest\in\thoron-portable.zip", b"PK");
    system.put(r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe", b"MZ");
    system.archive = vec![
        ("ThoronPortable/Thoron.exe", b"MZ"),
        ("ThoronPortable/User Data/Local State", b"{}"),
    ];
    for file in [
        r"Local\Microsoft\Windows\a.dat",
        r"Local\Temp\t.tmp",
        r"Roaming\b.txt",
        r"Local\Hidden.dat",
    ] {
        system.put(&format!(r"{HOME}\AppData\{file}"), b"");
    }
    system.hidden.push(format!(r"{HOME}\AppData\Local\Hidden.dat"));
    system.outputs.push(("schtasks.exe", TASK.to_vec()));
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    (system, code)
}

fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').unwrap().strip_suffix("\r\n").unwrap();
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    let Some(map) = value.into_object() else {
        panic!("{text}")
    };
    let ps = Ps::Ordered(
        map.iter()
            .map(|(k, v)| {
                let v = match v {
                    Value::Bool(b) => Ps::Bool(*b),
                    n @ (Value::Int(_) | Value::Float(_)) => Ps::Int(n.as_i64().unwrap()),
                    Value::Str(s) => Ps::Str(s.to_string_lossy()),
                    other => panic!("{other:?}"),
                };
                (k.to_string_lossy(), v)
            })
            .collect(),
    );
    // ConvertTo-Json's own text, at its default depth (2)
    assert_eq!(powershell::convert_to_json(&ps, 2), text);
    ps
}

fn snapshot(name: &str) -> Vec<String> {
    vec![
        format!(r"reg.exe export HKCU C:\ThoronTest\out\{name}-hkcu.reg /y"),
        "schtasks.exe /query /fo csv /nh".into(),
        format!(r"write C:\ThoronTest\out\{name}-tasks.csv"),
        format!(r"write C:\ThoronTest\out\{name}-folders.txt"),
    ]
}

#[test]
fn test_the_logon_takes_both_snapshots_around_two_starts() {
    let (system, code) = logged_on(&FakeSystem::sandbox, |_| {});
    assert_eq!(code, 0);
    let unpacked = format!(r"{HOME}\Documents\Portable test");
    let moved = format!(r"{HOME}\Desktop\Thoron moved");
    let mut steps = vec![
        format!("mkdir {unpacked}"),
        format!(r"Expand-Archive C:\ThoronTest\in\thoron-portable.zip {unpacked}"),
    ];
    steps.extend(snapshot("before"));
    steps.extend([
        format!(r"start {unpacked}\ThoronPortable\Thoron.exe --no-first-run about:blank"),
        "sleep 25000".into(),
        "close 100".into(),
        "kill thoron".into(),
        "sleep 3000".into(),
        format!(r"move {unpacked}\ThoronPortable {moved}"),
        format!(r"start {moved}\Thoron.exe --no-first-run about:blank"),
        "sleep 25000".into(),
        "close 101".into(),
        "kill thoron".into(),
        "sleep 3000".into(),
    ]);
    steps.extend(snapshot("after"));
    steps.extend([format!("Set-Content {RESULTS}"), "Stop-Computer -Force".into()]);
    assert_eq!(*system.done.borrow(), steps);
    let expected = Ps::ordered([
        ("unpacked", Ps::Bool(true)),
        ("windows_1", Ps::Int(1)),
        ("windows_2", Ps::Int(1)),
        ("profile", Ps::Bool(true)),
        ("done", Ps::Bool(true)),
    ]);
    assert_eq!(results(&system), expected);
    assert_eq!(
        system.files.borrow()[r"C:\ThoronTest\out\before-tasks.csv"],
        [b"\xef\xbb\xbf".as_slice(), TASK].concat()
    );
    // two levels deep, hidden names left out, Temp listed under Local and as %TEMP%
    let local = format!(r"{HOME}\AppData\Local");
    let folders = [
        format!(r"{local}\Microsoft"),
        format!(r"{local}\Microsoft\Windows"),
        format!(r"{local}\Temp"),
        format!(r"{local}\Temp\t.tmp"),
        format!(r"{local}\Temp\t.tmp"),
        format!(r"{HOME}\AppData\Roaming\b.txt"),
    ];
    let text: String = folders.iter().map(|f| format!("{f}\r\n")).collect();
    assert_eq!(
        system.text(r"C:\ThoronTest\out\after-folders.txt").unwrap(),
        format!("\u{feff}{text}")
    );
    assert_eq!(
        system.text(r"C:\ThoronTest\out\trace.txt").unwrap(),
        "\u{feff}12:34:56 unpack\r\n12:34:56 before\r\n12:34:56 start 1\r\n12:34:56 start 2 after the move\r\n\
         12:34:56 after\r\n12:34:56 done\r\n"
    );
}

#[test]
fn test_a_browser_that_does_not_close_is_given_30_seconds_then_ended() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.closes = false);
    let done = system.done.borrow();
    let first = done.iter().position(|s| s == "close 100").unwrap();
    let waited = done[first + 1..].iter().take_while(|s| *s == "sleep 1000").count();
    assert_eq!(waited, 30);
    assert_eq!(done[first + 31], "kill thoron");
    assert_eq!(results(&system).get("windows_1"), Some(&Ps::Int(1)));

    // a launcher that opens no window: none counted, none closed
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.launches = false);
    assert_eq!(results(&system).get("windows_2"), Some(&Ps::Int(0)));
    assert!(!system.done.borrow().iter().any(|s| s.starts_with("close")));
}

#[test]
fn test_names_under_a_short_temp_are_written_long_as_fullname_wrote_them() {
    let short = r"C:\Users\WDAGUT~1"; // privacy-check: allow (the Sandbox account's short name)
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        for (name, value) in s.env.iter_mut() {
            if *name == "TEMP" {
                *value = format!(r"{short}\AppData\Local\Temp");
            }
        }
        s.long_names.push((short.into(), HOME.into()));
    });
    let folders = system.text(r"C:\ThoronTest\out\before-folders.txt").unwrap();
    assert!(!folders.contains('~'), "{folders}");
    assert_eq!(folders.matches(&format!(r"{HOME}\AppData\Local\Temp\t.tmp")).count(), 2);
}

#[test]
fn test_a_step_that_threw_ends_the_logon_with_its_message() {
    // no package in `in`: Expand-Archive -Path $null
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.files.borrow_mut().remove(r"C:\ThoronTest\in\thoron-portable.zip");
    });
    assert_eq!(
        results(&system),
        Ps::ordered([("error", Ps::from(logon::NULL_PATH)), ("done", Ps::Bool(true))])
    );
    assert_eq!(
        system.text(r"C:\ThoronTest\out\trace.txt").unwrap(),
        "\u{feff}12:34:56 unpack\r\n12:34:56 done\r\n"
    );

    // schtasks not there: PowerShell's "not recognized", after unpacked was set
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting.push("schtasks.exe".into()));
    let missing = std::io::Error::from_raw_os_error(2);
    let found = results(&system);
    assert_eq!(found.get("unpacked"), Some(&Ps::Bool(true)));
    assert_eq!(
        found.get("error"),
        Some(&Ps::Str(logon::not_run("schtasks.exe", &missing)))
    );
    assert!(found.get("windows_1").is_none());
}

#[test]
fn test_the_logon_stops_outside_the_sandbox() {
    let (system, code) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!(code, 2);
    assert!(system.done.borrow().is_empty());
}

#[test]
fn test_a_missing_program_inside_is_refused_before_anything_starts() {
    let temp = Temp::new("traces-tools");
    let work = temp.path().join("work");
    let tools = temp.path().join("release");
    std::fs::create_dir_all(&tools).unwrap();
    let argv: Vec<String> = [
        "--chrome-bin",
        "c",
        "--launcher",
        "l",
        "--updater",
        "u",
        "--work",
        &work.to_string_lossy(),
        "--tools",
        &tools.to_string_lossy(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main(&argv, &mut out, &mut err), 1);
    let said = String::from_utf8(err).unwrap();
    assert!(
        said.contains("has no thoron-qa-sandbox-inside.exe (cargo build --release -p thoron-qa-sandbox"),
        "{said}"
    );
    assert!(!work.exists());
}
