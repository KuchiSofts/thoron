// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-thoron-setup-check`: the parts of the check that run without Windows
//! Sandbox.

use std::cell::Cell;
use std::fs;
use std::path::Path;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Value};
use thoron_qa::about_updater_states_check as st;
use thoron_qa::error::Error;
use thoron_qa::sandbox_install_check::read_results;
use thoron_update_manifest as mf;

use super::fake_system::FakeSystem;
use super::{object, Temp};
use crate::logon;
use crate::sandbox_thoron_setup_check::*;

const FIRST: &str = "thoron_159.0.8154.3400_AVX2_mini_installer.exe";
const NEXT: &str = "thoron_159.0.8154.3401_AVX2_mini_installer.exe";

fn passed() -> Value {
    json!({"done": true,
        "first": {"exit": "0", "said": "Thoron 0.1.1 is installed.", "folders": "159.0.8154.3400",
                  "temp_left": "0"},
        "profile": {"window": true, "closed": true, "profile_made": true, "marker": false},
        "next": {"exit": "0", "said": "Thoron 0.1.2 is installed.", "folders": "159.0.8154.3401", "temp_left": "0"},
        "start": {"marker": "", "window": true, "closed": true, "snapshots": "", "marker_left": false,
                  "snapshot_log": ""},
        "changed": {"exit": "5", "said": "The download is not the installer Thoron's signed release names, so it \
                                          was deleted and nothing was installed.", "folders": "159.0.8154.3401",
                    "temp_left": "0"},
        "forged": {"exit": "2", "said": "Thoron Setup cannot verify the release (bad_signature).",
                   "folders": "159.0.8154.3401", "temp_left": "0"}})
}

fn versions() -> Versions {
    Versions {
        first: "159.0.8154.3400".into(),
        next: "159.0.8154.3401".into(),
        newer: "159.0.8154.3402".into(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    thoron_common::sha256::hex(&thoron_common::sha256::digest(bytes))
}

// --- StepFolderTests -----------------------------------------------------------------------------------------------

fn load(www: &Path, step: &str) -> (Vec<u8>, Vec<u8>, std::path::PathBuf) {
    let folder = www.join(step);
    let raw = fs::read(folder.join(mf::MANIFEST_NAME)).unwrap();
    let sig = fs::read(folder.join(mf::SIGNATURE_NAME)).unwrap();
    (raw, sig, folder)
}

fn release<'a>(step: &'a str, version: &'a str, thoron: &'a str, installer: &'a [u8], name: &'a str) -> Release<'a> {
    Release {
        step,
        version,
        thoron,
        installer,
        name,
        min_updater: "159.0.8154.3400",
        named: None,
        forge: false,
    }
}

fn full_entry(raw: &[u8]) -> Value {
    let data = thoron_qa::py::loads_bytes(raw).unwrap();
    data["packages"][VARIANT]["installed"]["full"].clone()
}

#[test]
fn test_a_release_names_its_installer_and_holds_its_signature() {
    let temp = Temp::new("setup-first");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &release("first", "159.0.8154.3400", "0.1.1", b"installer A", "a.exe"),
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, folder) = load(www, "first");
    assert!(mf::signature_holds(&raw, &sig, &public));
    let entry = full_entry(&raw);
    assert_eq!(entry["sha256"], json!(sha256_hex(b"installer A")));
    assert_eq!(
        entry["url"],
        json!("https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/a.exe")
    );
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["a.exe", mf::MANIFEST_NAME, mf::SIGNATURE_NAME]);
}

#[test]
fn test_a_changed_installer_differs_from_what_the_signed_manifest_names() {
    let temp = Temp::new("setup-changed");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &Release {
            named: Some(b"installer B."),
            ..release("changed", "159.0.8154.3402", "0.1.3", b"installer B!", "b.exe")
        },
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, folder) = load(www, "changed");
    assert!(mf::signature_holds(&raw, &sig, &public));
    let entry = full_entry(&raw);
    assert_eq!(entry["size"], json!(fs::metadata(folder.join("b.exe")).unwrap().len()));
    assert_ne!(
        entry["sha256"],
        json!(sha256_hex(&fs::read(folder.join("b.exe")).unwrap()))
    );
}

#[test]
fn test_a_forged_manifest_does_not_hold_its_signature() {
    let temp = Temp::new("setup-forged");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &Release {
            forge: true,
            ..release("forged", "159.0.8154.3402", "0.1.3", b"installer B", "b.exe")
        },
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, _) = load(www, "forged");
    assert!(!mf::signature_holds(&raw, &sig, &public));
}

// --- ProblemTests --------------------------------------------------------------------------------------------------

#[test]
fn test_a_run_where_every_step_did_what_it_should_passes() {
    assert_eq!(problems(&object(passed()), &versions()), Vec::<String>::new());
}

#[test]
fn test_each_wrong_outcome_is_named() {
    let mut bad = passed();
    bad["changed"] = json!({"exit": "0", "folders": "159.0.8154.3401,159.0.8154.3402", "said": "is installed",
                            "temp_left": "0"});
    bad["next"] = json!({"exit": "4", "folders": "159.0.8154.3401", "said": "could not reach", "temp_left": "0"});
    bad["forged"]["said"] = json!("something else");
    let found = problems(&object(bad), &versions());
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found.contains(
        &"changed: the version folders are ['159.0.8154.3401', '159.0.8154.3402'], not ['159.0.8154.3401'] as after \
          next"
            .to_string()
    ));
    assert!(found.iter().any(|f| f.contains("could not reach")));
    assert!(found.contains(
        &"forged: Setup's message does not say 'cannot verify the release (bad_signature)': 'something else'"
            .to_string()
    ));
}

#[test]
fn test_forged_needs_a_bad_signature_not_any_failed_verification() {
    let mut bad = passed();
    bad["forged"]["said"] = json!("Thoron Setup cannot verify the release (expired).");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec![
            "forged: Setup's message does not say 'cannot verify the release (bad_signature)': 'Thoron Setup cannot \
             verify the release (expired).'"
        ]
    );
}

#[test]
fn test_changed_and_forged_may_not_remove_a_version_either() {
    let mut bad = passed();
    bad["forged"]["folders"] = json!("");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec!["forged: the version folders are [], not ['159.0.8154.3401'] as after next"]
    );
}

/// A run across a major version (A of 159, B of 160) where everything did what it should: the daily task left the
/// marker holding A, and B's first start took its snapshot.
fn major() -> (Value, Versions) {
    let versions = Versions {
        first: "159.0.8154.3400".into(),
        next: "160.0.8195.4500".into(),
        newer: "160.0.8195.4501".into(),
    };
    let mut r = passed();
    for step in ["next", "changed", "forged"] {
        r[step]["folders"] = json!("160.0.8195.4500");
    }
    r["start"] = json!({"marker": "159.0.8154.3400", "window": true, "closed": true,
        "snapshots": "before-160.0.8195.4500", "marker_left": false,
        "snapshot_log": "snapshot_taken profiles=1 files=9"});
    (r, versions)
}

#[test]
fn test_a_major_update_by_the_daily_task_passes_with_the_snapshot_of_its_first_start() {
    let (r, versions) = major();
    assert_eq!(problems(&object(r), &versions), Vec::<String>::new());
}

#[test]
fn test_a_major_update_without_its_marker_or_its_snapshot_is_named() {
    let (mut r, versions) = major();
    r["start"]["marker"] = json!("");
    r["start"]["snapshots"] = json!("before-159.0.8154.3400");
    r["start"]["marker_left"] = json!(true);
    r["start"]["snapshot_log"] = json!("snapshot_failed reason=not_verified");
    assert_eq!(
        problems(&object(r), &versions),
        vec![
            "start: pending-snapshot is still there after the first start",
            "next: the daily task left no pending-snapshot holding 159.0.8154.3400 ('')",
            "start: no Snapshots\\before-160.0.8195.4500 with its snapshot.json (['before-159.0.8154.3400'])",
            "start: update.log has no snapshot_taken of a profile ('snapshot_failed reason=not_verified')",
        ]
    );
}

#[test]
fn test_a_marker_there_before_the_daily_task_is_named() {
    let (mut r, versions) = major();
    r["profile"]["marker"] = json!(true);
    assert_eq!(
        problems(&object(r), &versions),
        vec!["profile: pending-snapshot was there before the daily task ran, so its marker cannot be told apart"]
    );
}

#[test]
fn test_a_snapshot_of_no_profile_is_named() {
    let (mut r, versions) = major();
    r["start"]["snapshot_log"] = json!("snapshot_taken before=159.0.8154.3400 profiles=0 files=0");
    assert_eq!(
        problems(&object(r), &versions),
        vec![
            "start: update.log has no snapshot_taken of a profile \
              ('snapshot_taken before=159.0.8154.3400 profiles=0 files=0')"
        ]
    );
}

#[test]
fn test_a_minor_update_leaves_no_marker_and_takes_no_snapshot() {
    let mut bad = passed();
    bad["start"]["marker"] = json!("159.0.8154.3400");
    bad["start"]["snapshots"] = json!("before-159.0.8154.3401");
    bad["start"]["window"] = json!(false);
    assert_eq!(
        problems(&object(bad), &versions()),
        vec![
            "start: the new version's first start opened no window",
            "next: the daily task left pending-snapshot for a minor update ('159.0.8154.3400')",
            "start: a minor update took a snapshot (['before-159.0.8154.3401'])",
        ]
    );
    // a run that never got to the first start passes nothing of it
    let mut cut = passed();
    cut.as_object_mut().unwrap().remove("start");
    assert_eq!(
        problems(&object(cut), &versions()),
        vec!["start: the new version's first start opened no window"]
    );
}

#[test]
fn test_a_download_left_in_setups_folder_is_named() {
    let mut bad = passed();
    bad["changed"]["temp_left"] = json!("1");
    bad["forged"].as_object_mut().unwrap().remove("temp_left");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec![
            "changed: Setup left download folders (ThoronSetup*) after it ('1' left)",
            "forged: Setup left download folders (ThoronSetup*) after it (None left)",
        ]
    );
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const HOME: &str = r"C:\Users\WDAGUtilityAccount"; // privacy-check: allow (the Sandbox's account)
const RESULTS: &str = r"C:\ThoronTest\out\results.json";

fn temp() -> String {
    format!(r"{HOME}\AppData\Local\Temp")
}

fn setup() -> String {
    format!(r"{}\thoron_setup_for_tests.exe", temp())
}

/// A Sandbox with Setup in `in`, two version folders installed (beside other names) and what Setup said for the
/// first three steps; `change` changes it before the logon runs.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8) {
    let mut system = make();
    system.put(r"C:\ThoronTest\in\thoron_setup_for_tests.exe", b"MZ");
    let app = format!(r"{HOME}\AppData\Local\Thoron\Application");
    for name in [
        "159.0.8154.3400",
        "159.0.8154.3401",
        "Installer",
        "1.2.3.4",
        "159.0.8154",
    ] {
        system.dirs.borrow_mut().push(format!(r"{app}\{name}"));
    }
    system.put(&format!(r"{app}\thoron.exe"), b"MZ");
    system.put(&format!(r"{app}\9.9.9.9"), b""); // a file, not a folder
    system.hidden.push(format!(r"{app}\1.2.3.4"));
    for (step, said) in [
        ("first", "\u{feff}Thoron 0.1.1 is installed.\r\n"),
        ("next", "Thoron 0.1.2 is installed."),
        ("changed", "\u{feff}  The download is not the installer.\r\n\r\n"),
    ] {
        system.put(&format!(r"C:\ThoronTest\out\message-{step}.txt"), said.as_bytes());
    }
    // A's profile, as its start makes it
    system.put(&format!(r"{HOME}\AppData\Local\Thoron\User Data\Local State"), b"{}");
    // starts: Setup's first, A's start, Setup's next, B's first start, Setup's changed and forged
    system.exit_by_start = vec![(4, 5), (5, 2)];
    system.window_programs = vec![r"Thoron\Application\thoron.exe"];
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    (system, code)
}

/// out\results.json as the logon left it, as a value.
fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').expect("a BOM first");
    let text = text.strip_suffix("\r\n").expect("a CRLF last");
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    // the same text as ConvertTo-Json -Depth 5 writes for the value it holds
    let ps = ps_of(&value);
    assert_eq!(powershell::convert_to_json(&ps, 5), text);
    ps
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Bool(b) => Ps::Bool(*b),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
        other => panic!("not written by the logon: {other:?}"),
    }
}

fn found(exit: &str, said: &str, folders: &str, left: &str) -> Ps {
    Ps::ordered([
        ("exit", Ps::from(exit)),
        ("said", Ps::from(said)),
        ("folders", Ps::from(folders)),
        ("temp_left", Ps::from(left)),
    ])
}

fn thoron() -> String {
    format!(r"{HOME}\AppData\Local\Thoron")
}

/// The steps of a run of Setup that ended before it was first asked; the daily task's after the take-up share 0.
fn quick_step(step: &str, process: usize) -> Vec<String> {
    let mut steps = Vec::new();
    let mut scheduled = String::new();
    if step == SCHEDULED {
        steps.extend([
            format!(r"mkdir {}\Update", thoron()),
            format!(r"write {}\Update\take-up", thoron()),
        ]);
        scheduled = format!(
            r" --scheduled --variant=win-x64-avx2 --program-folder={}\Application",
            thoron()
        );
    }
    steps.extend([
        format!(r"copy C:\ThoronTest\in\thoron_setup_for_tests.exe {}", setup()),
        format!(
            r"start {}{scheduled} --from-folder=C:\ThoronTest\in\www\{step} --message-file=C:\ThoronTest\out\message-{step}.txt{}",
            setup(),
            if step == "first" { " --fail-first-looks=2" } else { "" }
        ),
        format!("wait {process} 0"),
        format!("wait {process} 0"),
        "sleep 8000".into(),
        "kill thoron".into(),
        format!("Set-Content {RESULTS}"),
    ]);
    steps
}

fn browser_start() -> String {
    format!(
        r"start {}\Application\thoron.exe --no-first-run --no-default-browser-check about:blank",
        thoron()
    )
}

/// A's start (the second start, its window 101): ten seconds with its window, then closed.
fn profile_start() -> Vec<String> {
    vec![
        browser_start(),
        "sleep 10000".into(),
        "close 101".into(),
        "kill thoron".into(),
        "sleep 2000".into(),
        format!("Set-Content {RESULTS}"),
    ]
}

/// B's first start (the fourth start, its window 103) when update.log gets no snapshot line: a minute for it,
/// then the browser closed.
fn first_start_without_a_snapshot() -> Vec<String> {
    let mut steps = vec![browser_start()];
    steps.extend(std::iter::repeat_n("sleep 1000".to_string(), 60));
    steps.extend([
        "close 103".into(),
        "kill thoron".into(),
        "sleep 2000".into(),
        format!("Set-Content {RESULTS}"),
    ]);
    steps
}

fn start_found(marker: &str, snapshots: &str, marker_left: bool, log: &str) -> Ps {
    Ps::ordered([
        ("marker", Ps::from(marker)),
        ("window", Ps::Bool(true)),
        ("closed", Ps::Bool(true)),
        ("snapshots", Ps::from(snapshots)),
        ("marker_left", Ps::Bool(marker_left)),
        ("snapshot_log", Ps::from(log)),
    ])
}

#[test]
fn test_the_logon_runs_setup_for_each_step_and_records_what_it_left() {
    let (system, code) = logged_on(&FakeSystem::sandbox, |s| {
        // a download folder left behind in %TEMP%, its file hidden, and one in %windir%\SystemTemp, where base
        // makes it for an administrator without a split token; a folder of another program there is not Setup's
        s.put(&format!(r"{}\ThoronSetup\0123abcd.exe", temp()), b"MZ");
        s.hidden.push(format!(r"{}\ThoronSetup\0123abcd.exe", temp()));
        s.env.push(("SystemRoot", r"C:\Windows".into()));
        s.put(r"C:\Windows\SystemTemp\ThoronSetup4321_99\89abcdef.exe", b"MZ");
        s.put(r"C:\Windows\SystemTemp\Other\x.exe", b"MZ");
    });
    assert_eq!(code, 0);
    // Setup's runs are the starts 0, 2, 4 and 5; A's start is the second, B's first start the fourth
    let mut steps: Vec<String> = Vec::new();
    for (step, process) in STEPS.iter().zip([0, 2, 4, 5]) {
        steps.extend(quick_step(step, process));
        if *step == "first" {
            steps.extend(profile_start());
        }
        if *step == SCHEDULED {
            steps.extend(first_start_without_a_snapshot());
        }
    }
    steps.extend([format!("Set-Content {RESULTS}"), "Stop-Computer -Force".into()]);
    assert_eq!(*system.done.borrow(), steps);
    assert_eq!(
        system.text(&format!(r"{}\Update\take-up", thoron())).unwrap(),
        "share 0\n"
    );
    let folders = "159.0.8154.3400,159.0.8154.3401";
    assert_eq!(
        results(&system),
        Ps::ordered([
            ("first", found("0", "Thoron 0.1.1 is installed.", folders, "2")),
            (
                "profile",
                Ps::ordered([
                    ("window", Ps::Bool(true)),
                    ("closed", Ps::Bool(true)),
                    ("profile_made", Ps::Bool(true)),
                    ("marker", Ps::Bool(false)),
                ])
            ),
            ("next", found("0", "Thoron 0.1.2 is installed.", folders, "2")),
            ("start", start_found("", "", false, "")),
            (
                "changed",
                found("5", "The download is not the installer.", folders, "2")
            ),
            ("forged", found("2", "", folders, "2")),
            ("done", Ps::Bool(true)),
        ])
    );
    let started = format!(r"start {}\Application\thoron.exe", thoron());
    let trace: String = [
        "step first exit 0; folders 159.0.8154.3400,159.0.8154.3401; left in ThoronSetup 2",
        started.as_str(),
        "step next exit 0; folders 159.0.8154.3400,159.0.8154.3401; left in ThoronSetup 2",
        started.as_str(),
        "first start: marker ''; snapshots ''; log ''",
        "step changed exit 5; folders 159.0.8154.3400,159.0.8154.3401; left in ThoronSetup 2",
        "step forged exit 2; folders 159.0.8154.3400,159.0.8154.3401; left in ThoronSetup 2",
        "done",
    ]
    .iter()
    .map(|line| format!("12:34:56 {line}\r\n"))
    .collect();
    assert_eq!(
        system.text(r"C:\ThoronTest\out\trace.txt").unwrap(),
        format!("\u{feff}{trace}")
    );
}

#[test]
fn test_the_first_start_after_the_daily_task_records_the_snapshot_it_took() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        let update = format!(r"{}\Update", thoron());
        let marker = format!(r"{update}\pending-snapshot");
        let snapshots = format!(r"{}\Snapshots", thoron());
        let left = marker.clone();
        // the daily task's Setup (the third start) leaves the marker; B's first start (the fourth) takes the
        // snapshot, removes the marker and logs it; a folder without its record is no snapshot
        s.on_start = vec![
            (2, Box::new(move |s: &FakeSystem| s.put(&left, b"159.0.8154.3400"))),
            (
                3,
                Box::new(move |s: &FakeSystem| {
                    s.files.borrow_mut().remove(&marker);
                    s.put(
                        &format!(r"{update}\update.log"),
                        b"20261219T000000Z setup_ended scheduled=yes exit=0\n\
                          20261219T000001Z snapshot_taken profiles=1 files=9\n",
                    );
                    s.put(&format!(r"{snapshots}\before-160.0.8195.4500\snapshot.json"), b"{}");
                    s.put(&format!(r"{snapshots}\before-1\Local State"), b"{}");
                }),
            ),
        ];
    });
    assert_eq!(
        results(&system).get("start"),
        Some(&start_found(
            "159.0.8154.3400",
            "before-160.0.8195.4500",
            false,
            "snapshot_taken profiles=1 files=9"
        ))
    );
    // the snapshot line was there at once: no minute waited for it
    let done = system.done.borrow();
    let started = done
        .iter()
        .rposition(|s| s.contains(r"Application\thoron.exe"))
        .unwrap();
    assert_eq!(done[started + 1], "close 103");
}

#[test]
fn test_what_the_logon_wrote_is_what_the_check_reads() {
    let temp = Temp::new("setup-logon-read");
    let (system, _) = logged_on(&FakeSystem::sandbox, |_| {});
    let file = temp.path().join("results.json");
    fs::write(&file, system.files.borrow()[RESULTS].clone()).unwrap();
    let read = read_results(&file);
    assert_eq!(read["done"], json!(true));
    assert_eq!(read["changed"]["exit"], json!("5"));
    assert_eq!(read["forged"]["temp_left"], json!("0"));
    let versions = Versions {
        first: "159.0.8154.3400".into(),
        next: "159.0.8154.3401".into(),
        newer: "159.0.8154.3402".into(),
    };
    // every step read as the check reads it: only forged's missing message is named
    assert_eq!(
        problems(&read, &versions),
        ["forged: Setup's message does not say 'cannot verify the release (bad_signature)': ''"]
    );
}

#[test]
fn test_the_installers_dialog_is_answered_install_then_ok() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.ends_after = vec![("thoron_setup_for_tests.exe", 9)];
        let download = |name: &str| format!(r"{}\ThoronSetup\{name}.exe", temp());
        // in Get-Process's order: by name, then by id
        *s.listed.borrow_mut() = vec![
            (30, download("b")),
            (7, format!(r"{HOME}\elsewhere\a.exe")),
            (20, download("a")),
            (10, download("b")),
            (40, download("c")),
        ];
        *s.dialogs.borrow_mut() = vec![(30, 301), (7, 71), (20, 201), (10, 101)];
    });
    let done = system.done.borrow();
    let first: Vec<&str> = done
        .iter()
        .take_while(|s| !s.starts_with("Set-Content"))
        .map(|s| s.as_str())
        .collect();
    let mut want = vec!["wait 0 0"];
    for n in 1..=8 {
        want.push("sleep 1000");
        if n == 1 {
            want.extend(["click 201 6", "click 101 6", "click 301 6"]);
        }
        // a dialog asked more than 5 seconds ago: its result's OK
        if n > 6 {
            want.extend(["click 201 1", "click 101 1", "click 301 1"]);
        }
        want.push("wait 0 0");
    }
    assert_eq!(first[2..first.len() - 3], want[..]);
    assert_eq!(first[first.len() - 3..], ["wait 0 0", "sleep 8000", "kill thoron"]);
    let trace = system.text(r"C:\ThoronTest\out\trace.txt").unwrap();
    assert_eq!(trace.matches("step first installer asked, Install pressed").count(), 3);
}

#[test]
fn test_a_setup_that_does_not_end_is_ended_after_ten_minutes() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.hanging.push(setup());
        s.windows.borrow_mut().extend([501, 502]);
    });
    let done = system.done.borrow();
    let first: Vec<&str> = done
        .iter()
        .take_while(|s| !s.starts_with("Set-Content"))
        .map(|s| s.as_str())
        .collect();
    assert_eq!(first.iter().filter(|s| **s == "sleep 1000").count(), 600);
    // ended with Kill(), then Thoron's windows closed and what is left of it ended
    assert_eq!(
        first[first.len() - 6..],
        [
            "wait 0 0",
            "kill 0",
            "close 501",
            "close 502",
            "sleep 8000",
            "kill thoron"
        ]
    );
    let Some(Ps::Ordered(step)) = results(&system).get("first").cloned() else {
        panic!()
    };
    assert_eq!(step[0], ("exit".to_string(), Ps::from("timeout")));
}

#[test]
fn test_a_step_that_threw_ends_the_steps_with_its_message() {
    // Setup that did not start
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting.push(setup()));
    let missing = std::io::Error::from_raw_os_error(2);
    assert_eq!(
        results(&system),
        Ps::ordered([
            ("error", Ps::Str(logon::start_failed(&missing))),
            ("done", Ps::Bool(true))
        ])
    );
    assert_eq!(system.done.borrow().last().unwrap(), "Stop-Computer -Force");

    // a message file that holds nothing: Get-Content -Raw gives $null and .Trim() throws, after "first" was saved
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(r"C:\ThoronTest\out\message-next.txt", b"\xef\xbb\xbf")
    });
    let r = results(&system);
    assert!(r.get("first").is_some());
    assert!(r.get("next").is_none());
    assert_eq!(r.get("error"), Some(&Ps::from(NULL_CALL)));
    assert_eq!(system.processes.borrow().len(), 3);

    // Setup not copied: Copy-Item's error does not end the step, Setup's start then does
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.files
            .borrow_mut()
            .remove(r"C:\ThoronTest\in\thoron_setup_for_tests.exe");
    });
    assert_eq!(
        results(&system).get("first").and_then(|s| s.get("exit")),
        Some(&Ps::from("0"))
    );
}

#[test]
fn test_the_logon_stops_outside_the_sandbox() {
    let (system, code) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!(code, 2);
    assert!(system.done.borrow().is_empty());
    assert!(system.text(RESULTS).is_none());
}

#[test]
fn test_a_download_of_setup_is_an_exe_under_a_thoronsetup_folder() {
    for path in [
        r"C:\Work\Temp\ThoronSetup\0123abcd.exe",
        r"c:\temp\thoronsetup\0123ABCD.EXE",
        r"C:\ThoronSetup\.exe",
        r"C:\Temp\ThoronSetup\sub\x.exe",
        r"\ThoronSetup\a.exe",
        r"C:\Windows\SystemTemp\ThoronSetup4321_99\0123abcd.exe",
    ] {
        assert!(setup_download(path), "{path}");
    }
    for path in [
        "",
        r"C:\ThoronSetup.exe",
        r"C:\ThoronSetup4321_99.exe",
        r"C:\ThoronSetup\x.exe.txt",
        r"C:\ThoronSetup\exe",
        r"C:\Setup\x.exe",
    ] {
        assert!(!setup_download(path), "{path}");
    }
}

#[test]
fn test_the_version_comes_from_the_installers_name() {
    assert_eq!(
        installer_version(Path::new("thoron_159.0.8154.3401_AVX2_mini_installer.exe")).unwrap(),
        "159.0.8154.3401"
    );
    assert!(matches!(
        installer_version(Path::new("mini_installer.exe")),
        Err(Error::Value(_))
    ));
}

// --- PrepareTests --------------------------------------------------------------------------------------------------

struct Prepared {
    temp: Temp,
}

impl Prepared {
    fn new(name: &str) -> Prepared {
        let temp = Temp::new(name);
        fs::create_dir_all(temp.path().join("release")).unwrap();
        fs::write(
            temp.path().join("release").join("thoron-qa-sandbox-inside.exe"),
            b"inside",
        )
        .unwrap();
        fs::write(temp.path().join("thoron_setup_for_tests.exe"), b"setup").unwrap();
        for name in [FIRST, NEXT] {
            fs::write(temp.path().join(name), format!("installer {name}")).unwrap();
        }
        Prepared { temp }
    }

    fn work(&self) -> std::path::PathBuf {
        self.temp.path().join("work")
    }

    fn prepare(&self, first: &str, nxt: &str) -> thoron_qa::Result<Versions> {
        let root = self.temp.path();
        prepare(
            &self.work(),
            &root.join("thoron_setup_for_tests.exe"),
            &root.join(first),
            &root.join(nxt),
            &root.join("release"),
            &st::test_key(),
        )
    }
}

fn value_error(result: thoron_qa::Result<Versions>) -> String {
    match result {
        Err(Error::Value(text)) => text,
        other => panic!("not a ValueError: {other:?}"),
    }
}

#[test]
fn test_the_program_inside_is_copied_in_and_no_script_is_written() {
    let p = Prepared::new("setup-inside");
    assert_eq!(p.prepare(FIRST, NEXT).unwrap(), versions());
    let copied = p.work().join("in").join("tools").join("thoron-qa-sandbox-inside.exe");
    assert_eq!(fs::read(copied).unwrap(), b"inside");
    assert!(!p.work().join("in").join("run.ps1").exists());
}

#[test]
fn test_a_tools_folder_without_the_program_inside_is_refused_before_anything_is_deleted() {
    let p = Prepared::new("setup-no-tools");
    fs::remove_file(p.temp.path().join("release").join("thoron-qa-sandbox-inside.exe")).unwrap();
    fs::create_dir_all(p.work().join("out")).unwrap();
    fs::write(p.work().join("out").join("results.json"), "{}").unwrap();
    let said = value_error(p.prepare(FIRST, NEXT));
    assert!(said.contains("thoron-qa-sandbox-inside.exe"), "{said}");
    assert!(p.work().join("out").join("results.json").is_file());
}

#[test]
fn test_next_must_be_newer_than_first() {
    let p = Prepared::new("setup-newer");
    fs::create_dir_all(p.work().join("keep")).unwrap();
    for (first, nxt) in [(FIRST, FIRST), (NEXT, FIRST)] {
        assert!(value_error(p.prepare(first, nxt)).contains("is not newer than"));
    }
    assert!(p.work().join("keep").is_dir()); // refused before anything was deleted
}

#[test]
fn test_a_work_folder_with_other_files_is_not_deleted() {
    let p = Prepared::new("setup-others");
    fs::create_dir_all(p.work().join("in")).unwrap();
    fs::write(p.work().join("notes.txt"), "mine").unwrap();
    assert!(value_error(p.prepare(FIRST, NEXT)).contains("holds more than this check writes there (notes.txt)"));
    assert_eq!(fs::read_to_string(p.work().join("notes.txt")).unwrap(), "mine");
}

#[test]
fn test_a_work_folder_that_is_a_file_is_refused() {
    let p = Prepared::new("setup-file");
    fs::write(p.work(), "a file").unwrap();
    assert!(value_error(p.prepare(FIRST, NEXT)).contains("is not a folder"));
    assert!(p.work().is_file());
}

#[test]
fn test_a_work_folder_of_an_earlier_run_is_made_again() {
    let p = Prepared::new("setup-again");
    fs::create_dir_all(p.work().join("out")).unwrap();
    fs::write(p.work().join("out").join("results.json"), "{}").unwrap();
    fs::create_dir_all(p.work().join("in")).unwrap();
    fs::write(p.work().join("thoron-setup.wsb"), "<Configuration/>").unwrap();
    p.prepare(FIRST, NEXT).unwrap();
    let mut names: Vec<String> = fs::read_dir(p.work())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["in", "out"]);
    assert_eq!(fs::read_dir(p.work().join("out")).unwrap().count(), 0);
}

// --- SandboxGuardTests ---------------------------------------------------------------------------------------------

const ARGS: [&str; 8] = ["--setup", "s.exe", "--first", FIRST, "--next", NEXT, "--work", "w"];

fn args() -> Vec<String> {
    ARGS.iter().map(|a| a.to_string()).collect()
}

/// What a test saw: the calls of each hook.
#[derive(Default)]
struct Calls {
    running: Cell<usize>,
    prepare: Cell<usize>,
    start: Cell<usize>,
    close: Cell<usize>,
}

fn bump(cell: &Cell<usize>) {
    cell.set(cell.get() + 1);
}

#[test]
fn test_a_sandbox_that_already_runs_is_not_touched() {
    let temp = Temp::new("setup-running");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let calls = Calls::default();
    let running = || {
        bump(&calls.running);
        true
    };
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        bump(&calls.prepare);
        Ok(versions())
    };
    let start = |_: &Path| -> std::io::Result<()> {
        bump(&calls.start);
        Ok(())
    };
    let close = || bump(&calls.close);
    let hooks = Hooks {
        sandbox,
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(
        run(&hooks, temp.path(), 1.0)["error"],
        json!("a Windows Sandbox already runs; only one can, and this check closes its own at the end")
    );
    assert_eq!(calls.prepare.get(), 0);
    assert_eq!(calls.start.get(), 0);
    assert_eq!(calls.close.get(), 0);
    let said = String::from_utf8(out).unwrap();
    assert!(said.lines().next().unwrap().contains("refused"));
}

#[test]
fn test_nothing_starts_without_windows_sandbox() {
    let temp = Temp::new("setup-off");
    let calls = Calls::default();
    let running = || {
        bump(&calls.running);
        false
    };
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        bump(&calls.prepare);
        Ok(versions())
    };
    let start = |_: &Path| -> std::io::Result<()> { Ok(()) };
    let close = || {};
    let hooks = Hooks {
        sandbox: temp.path().join("missing.exe"),
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(calls.running.get(), 0);
    assert_eq!(calls.prepare.get(), 0);
}

#[test]
fn test_a_refused_work_folder_ends_the_check() {
    let temp = Temp::new("setup-refused");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let calls = Calls::default();
    let running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        Err(Error::Value("--work w holds more".into()))
    };
    let start = |_: &Path| -> std::io::Result<()> {
        bump(&calls.start);
        Ok(())
    };
    let close = || bump(&calls.close);
    let hooks = Hooks {
        sandbox,
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(calls.start.get(), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "THORON SETUP CHECK: refused (--work w holds more)\n"
    );
}

#[test]
fn test_the_sandbox_starts_the_logon_command_of_the_program_inside() {
    let temp = Temp::new("setup-wsb");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let started = std::cell::RefCell::new(String::new());
    let running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> { Ok(versions()) };
    let start = |config: &Path| -> std::io::Result<()> {
        *started.borrow_mut() = fs::read_to_string(config).unwrap();
        Ok(())
    };
    let close = || {};
    let hooks = Hooks {
        sandbox,
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    run(&hooks, temp.path(), 0.0);
    let config = started.borrow();
    let command = logon::logon_command(LOGON);
    assert!(config.contains(&format!("<Command>{command}</Command>")), "{config}");
    assert!(!config.contains("run.ps1"));
}
