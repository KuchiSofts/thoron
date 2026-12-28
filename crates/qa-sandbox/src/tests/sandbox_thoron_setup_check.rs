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
use crate::logon::{self, System};
use crate::sandbox_profile_question_check as question;
use crate::sandbox_thoron_setup_check::*;

const FIRST: &str = "thoron_159.0.8154.3400_AVX2_mini_installer.exe";
const NEXT: &str = "thoron_159.0.8154.3401_AVX2_mini_installer.exe";

fn passed() -> Value {
    json!({"done": true,
        "first": {"exit": "0", "said": "Thoron 0.1.1 is installed.", "folders": "159.0.8154.3400",
                  "temp_left": "0"},
        "profile": {"window": true, "closed": true, "profile_made": true, "marker": false},
        "next": {"exit": "0", "said": "Thoron 0.1.2 is installed.", "folders": "159.0.8154.3401", "temp_left": "0",
                 "swap": {"launched_before": false, "write": "refused 32", "rename": "refused 32",
                          "delete": "refused", "folder": "refused 5",
                          "ran": {"from_download": true, "checked_file": true}}},
        "locked": {"exit": "15",
                   "said": "Another update of this Thoron is running. Start Thoron Setup again once it has finished.",
                   "temp_added": "0",
                   "log": "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401"},
        "locked_free": {"exit": "4",
                        "said": "Thoron Setup could not download Thoron 0.1.2. Check the connection and try again.",
                        "temp_added": "0",
                        "log": "setup_ended scheduled=no exit=4 reason=download_failed version=159.0.8154.3401"},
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
fn test_the_oldest_updater_is_the_released_one_and_never_newer_than_the_release() {
    assert_eq!(
        crate::sandbox_thoron_setup_check::oldest_updater("160.0.8195.8001"),
        "159.0.8154.3401"
    );
    assert_eq!(
        crate::sandbox_thoron_setup_check::oldest_updater("159.0.8154.3400"),
        "159.0.8154.3400"
    );
    assert_eq!(
        crate::sandbox_thoron_setup_check::oldest_updater("158.0.8127.3000"),
        "158.0.8127.3000"
    );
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
    bad["next"]["exit"] = json!("4");
    bad["next"]["said"] = json!("could not reach");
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
    r["locked"]["log"] = json!("setup_ended scheduled=no exit=15 reason=busy version=160.0.8195.4500");
    r["locked_free"]["log"] = json!("setup_ended scheduled=no exit=4 reason=download_failed version=160.0.8195.4500");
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
        Value::List(items) => Ps::List(items.iter().map(ps_of).collect()),
        Value::Null => Ps::Null,
        other => match other.as_i64() {
            Some(n) => Ps::Int(n),
            None => panic!("not written by the logon: {other:?}"),
        },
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

/// A run of "next" where Setup ended before its download was seen: no swap was tried.
fn untried(mut step: Ps) -> Ps {
    step.set("swap", Ps::ordered([("tried", Ps::Bool(false))]));
    step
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
            match step {
                "first" => " --fail-first-looks=2".to_string(),
                SCHEDULED => format!(r" --pause-before-launch={}\setup-ready", temp()),
                _ => String::new(),
            }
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
            ("next", untried(found("0", "Thoron 0.1.2 is installed.", folders, "2"))),
            ("locked", Ps::ordered([("tried", Ps::Bool(false))])),
            ("locked_free", Ps::ordered([("tried", Ps::Bool(false))])),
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
    // every step read as the check reads it: only forged's missing message is named, and that no swap or locked
    // hand run was tried
    assert_eq!(
        problems(&read, &versions),
        [
            "forged: Setup's message does not say 'cannot verify the release (bad_signature)': ''",
            "next: no swap was tried (the download was never seen at its full size before the launch)",
            "locked: hand run while the update lock was held was not tried (next's download was never seen at its \
             full size before the launch)",
        ]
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
        run(&hooks, temp.path(), 1.0, "")["error"],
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
    run(&hooks, temp.path(), 0.0, "");
    let config = started.borrow();
    let command = logon::logon_command(LOGON);
    assert!(config.contains(&format!("<Command>{command}</Command>")), "{config}");
    assert!(!config.contains("run.ps1"));
}

// --- P3.35: the swaps between the check and the launch ---------------------------------------------------------

/// A Sandbox whose "next" Setup runs for nine polls with its checked download at full size in a folder of its own
/// (`held`: Setup holds it, as `HoldVerifiedFile` does).
fn swapped(held: bool) -> (FakeSystem, String) {
    let folder = format!(r"{}\ThoronSetup4321_ab", temp());
    let file = format!(r"{folder}\0123456789abcdef.exe");
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(&format!(r"C:\ThoronTest\in\www\next\{NEXT}"), b"MZ the installer of B");
        s.ends_after = vec![("thoron_setup_for_tests.exe", 9)];
        // the download is there only while "next" runs: its Setup is the third start
        let download = file.clone();
        s.on_start = vec![(
            2,
            Box::new(move |s: &FakeSystem| s.put(&download, b"MZ the installer of B")),
        )];
        if held {
            s.held.borrow_mut().push(file.clone());
        }
        // let go on, Setup launches the download
        let ready: &'static str = Box::leak(format!(r"write {}\{READY}", temp()).into_boxed_str());
        let launched = file.clone();
        s.on_args.push((
            ready,
            Box::new(move |s: &FakeSystem| s.listed.borrow_mut().push((4242, launched.clone()))),
        ));
    });
    (system, file)
}

fn swap_of(system: &FakeSystem) -> Ps {
    results(system)
        .get("next")
        .and_then(|n| n.get("swap"))
        .cloned()
        .unwrap()
}

#[test]
fn test_the_checked_installer_cannot_be_swapped_before_its_launch() {
    let (system, file) = swapped(true);
    assert_eq!(
        swap_of(&system),
        Ps::ordered([
            ("launched_before", Ps::Bool(false)),
            ("write", Ps::from("refused 32")),
            ("rename", Ps::from("refused 32")),
            ("delete", Ps::from("refused")),
            ("folder", Ps::from("refused 32")),
            (
                "ran",
                Ps::ordered([("from_download", Ps::Bool(true)), ("checked_file", Ps::Bool(true))])
            ),
        ])
    );
    assert_eq!(system.text(&file).unwrap(), "MZ the installer of B");
    // the swaps after three polls at full size, then Setup let go on
    let done = system.done.borrow();
    let write = done.iter().position(|l| *l == format!("write {file}")).unwrap();
    let ready = done
        .iter()
        .position(|l| *l == format!(r"write {}\setup-ready", temp()))
        .unwrap();
    assert!(write < ready);
    assert_eq!(done[..write].iter().filter(|l| *l == "wait 2 0").count(), 3);
    let mut found = object(
        thoron_common::pyjson::loads(&format!(
            "{{\"next\": {{\"swap\": {}}}}}",
            powershell::convert_to_json(&swap_of(&system), 5)
        ))
        .unwrap(),
    );
    assert_eq!(swap_problems(&found), Vec::<String>::new());
    found.insert("next".into(), json!({"swap": {"tried": false}}));
    assert_eq!(
        swap_problems(&found),
        ["next: no swap was tried (the download was never seen at its full size before the launch)"]
    );
}

#[test]
fn test_a_swap_that_gets_through_is_named() {
    let (system, file) = swapped(false);
    assert_eq!(
        swap_of(&system),
        Ps::ordered([
            ("launched_before", Ps::Bool(false)),
            ("write", Ps::from("done")),
            ("rename", Ps::from("done")),
            ("delete", Ps::from("done")),
            ("folder", Ps::from("done")),
            // what runs from the download's place is not the file Setup checked
            (
                "ran",
                Ps::ordered([("from_download", Ps::Bool(true)), ("checked_file", Ps::Bool(false))])
            ),
        ])
    );
    assert!(system
        .text(&format!(r"{}\ThoronSetup4321_ab-old\0123456789abcdef.exe.old", temp()))
        .is_some());
    assert!(system.text(&file).is_none());
    let mut r = object(passed());
    r.insert(
        "next".into(),
        json!({"swap": {"launched_before": true, "write": "done", "rename": "refused 32", "delete": "refused",
                        "folder": "done"}}),
    );
    assert_eq!(
        swap_problems(&r),
        [
            "next: the installer was already running when the swaps were tried",
            "next: the write swap of the checked installer was not refused ('done')",
            "next: the folder swap of the checked installer was not refused ('done')",
            "next: the installer that ran after the swaps was never seen",
        ]
    );
    let ran = |from: bool, same: bool| json!({"from_download": from, "checked_file": same});
    for (seen, words) in [
        (
            ran(true, false),
            "next: the installer that ran is not the file Setup checked (from the download True, same SHA-256 False)",
        ),
        (
            ran(false, true),
            "next: the installer that ran is not the file Setup checked (from the download False, same SHA-256 True)",
        ),
    ] {
        let mut r = object(passed());
        r.get_mut("next").unwrap()["swap"]["ran"] = seen;
        assert_eq!(swap_problems(&r), [words]);
    }
}

// --- P3.27: the way back ---------------------------------------------------------------------------------------

const A: &str = "159.0.8154.3400";
const B: &str = "159.0.8154.3401";

/// A Sandbox where the way back does what it should. Starts: 0 Setup first, 1 A, 2 the snapshot before, 3 Setup
/// next, 4 B, 5 changed, 6 forged, 7 the way back, 8 the daily task after it, 9 A, 10 the snapshot after, 11 the
/// comparison.
fn went_back(arg: &str, change: impl FnOnce(&mut FakeSystem)) -> FakeSystem {
    let update = format!(r"{}\Update", thoron());
    let exe = format!(r"{}\Application\thoron.exe", thoron());
    let (mut system, _) = (FakeSystem::sandbox(), ());
    system.put(r"C:\ThoronTest\in\thoron_setup_for_tests.exe", b"MZ");
    let app = format!(r"{}\Application", thoron());
    system.dirs.borrow_mut().push(format!(r"{app}\{A}"));
    system.put(&exe, b"MZ");
    for (step, said) in [
        ("first", "Thoron 0.1.1 is installed."),
        ("next", "Thoron 0.1.2 is installed."),
        (
            "changed",
            "The download is not the installer Thoron's signed release names.",
        ),
        ("forged", "Thoron Setup cannot verify the release (bad_signature)."),
        (WAY_BACK, "Thoron 0.1.1 is installed again."),
        (
            PASSED,
            "Thoron 0.1.2 was passed over on this computer; the next release is installed.",
        ),
    ] {
        system.put(&format!(r"C:\ThoronTest\out\message-{step}.txt"), said.as_bytes());
    }
    system.put(&format!(r"{}\User Data\Local State", thoron()), b"{}");
    system.exit_by_start = vec![(5, 5), (6, 2), (8, 8)];
    system.window_programs = vec![r"Thoron\Application\thoron.exe"];
    system.printed_by_start = vec![(11, b"same\r\n".to_vec(), Vec::new())];
    // the installer's key, with the version it writes there
    system
        .registry
        .borrow_mut()
        .insert(DOWNGRADE_KEY.into(), vec![("pv".into(), 0)]);
    // reg.exe puts DowngradeVersion there, as an older installer does
    system.run_codes.push(("reg.exe", 0));
    system.on_args.push((
        "reg.exe add",
        Box::new(|s: &FakeSystem| {
            if let Some(values) = s.registry.borrow_mut().get_mut(DOWNGRADE_KEY) {
                values.push((DOWNGRADE_VALUE.into(), 0));
            }
        }),
    ));
    let (records, back) = (update.clone(), (update, exe.clone(), app));
    let b_runs = exe;
    system.on_start = vec![
        (
            3,
            Box::new(move |s: &FakeSystem| {
                s.put(
                    &format!(r"{records}\installed-release"),
                    format!("{B} 0.1.2 1 ab normal https://x/b.exe\n").as_bytes(),
                );
                s.put(
                    &format!(r"{records}\previous-release"),
                    format!("{A} 0.1.1 1 cd normal https://x/a.exe\n").as_bytes(),
                );
                s.put(&format!(r"{records}\start-guard"), format!("{A} 0 ended\n").as_bytes());
                s.versions.borrow_mut().push((b_runs.clone(), B.into()));
            }),
        ),
        (
            7,
            Box::new(move |s: &FakeSystem| {
                let (update, exe, _) = &back;
                s.files.borrow_mut().remove(&format!(r"{update}\previous-release"));
                s.put(
                    &format!(r"{update}\installed-release"),
                    format!("{A} 0.1.1 1 cd normal https://x/a.exe\n").as_bytes(),
                );
                s.put(&format!(r"{update}\passed-over"), format!("{B}\n").as_bytes());
                s.versions.borrow_mut().push((exe.clone(), A.into()));
                // A's installer and the way back delete DowngradeVersion
                if let Some(values) = s.registry.borrow_mut().get_mut(DOWNGRADE_KEY) {
                    values.retain(|(name, _)| name != DOWNGRADE_VALUE);
                }
                // the way back ends by starting A
                s.windows.borrow_mut().push(700);
                s.browsers.set(2);
            }),
        ),
    ];
    change(&mut system);
    assert_eq!(logon_as(&system, arg, &mut Vec::new()), 0);
    system
}

fn way_back_results(system: &FakeSystem) -> thoron_qa::sandbox_install_check::Results {
    let text = system.text(RESULTS).unwrap();
    object(thoron_common::pyjson::loads(text.trim_start_matches('\u{feff}').trim_end()).unwrap())
}

#[test]
fn test_the_way_back_runs_setup_then_the_daily_task_then_a_with_its_profile() {
    let system = went_back(WAY_BACK, |_| {});
    let r = way_back_results(&system);
    let versions = Versions {
        first: A.into(),
        next: B.into(),
        newer: "159.0.8154.3402".into(),
    };
    assert_eq!(way_back_problems(&r, &versions, None), Vec::<String>::new(), "{r:?}");
    let app = format!(r"{}\Application", thoron());
    let setup_runs: Vec<String> = system
        .done
        .borrow()
        .iter()
        .filter(|l| l.starts_with(&format!("start {}", setup())))
        .cloned()
        .collect();
    let www = r"C:\ThoronTest\in\www";
    let message = |step: &str| format!(r"--message-file=C:\ThoronTest\out\message-{step}.txt");
    // A's release recorded at its install; the way back downloads A again; the daily task is offered B again
    assert_eq!(
        setup_runs[0],
        format!(
            r"start {} --from-folder={www}\first {} --fail-first-looks=2 --program-folder={app}",
            setup(),
            message("first")
        )
    );
    assert_eq!(
        setup_runs[4],
        format!(
            r"start {} --way-back --program-folder={app} --from-folder={www}\first {}",
            setup(),
            message(WAY_BACK)
        )
    );
    assert_eq!(
        setup_runs[5],
        format!(
            r"start {} --scheduled --variant=win-x64-avx2 --program-folder={app} --from-folder={www}\next {}",
            setup(),
            message(PASSED)
        )
    );
    assert_eq!(r[WENT_BACK]["route"], json!(ROUTE));
    assert_eq!(
        r["records_before"]["previous-release"],
        json!(format!("{A} 0.1.1 1 cd normal https://x/a.exe"))
    );
    assert_eq!(r[WENT_BACK]["records"]["previous-release"], json!(""));
    // the marker went into A's profile before B, and was there for A after the way back
    let marker = format!(r"{}\{MARKER}", thoron());
    let done = system.done.borrow();
    assert!(
        done.iter().position(|l| *l == format!("write {marker}")).unwrap()
            < done.iter().position(|l| l.contains(&setup_runs[1])).unwrap()
    );
    assert_eq!(r[BACK_START]["compare"], json!("same"));
    // A, started by the way back, was waited for and closed as a person closes it, before the daily task ran
    assert_eq!(
        (&r[WAY_BACK]["started"], &r[WAY_BACK]["closed"]),
        (&json!(true), &json!(true))
    );
    let closed = done.iter().position(|l| l == "close 700").unwrap();
    assert!(done.iter().position(|l| l.contains(&setup_runs[4])).unwrap() < closed);
    assert!(closed < done.iter().position(|l| l.contains(&setup_runs[5])).unwrap());
}

#[test]
fn test_the_way_back_puts_a_downgrade_value_there_first_and_finds_it_gone() {
    let system = went_back(WAY_BACK, |_| {});
    let r = way_back_results(&system);
    // as an older release's installer writes it: the version gone back from
    let plant = format!(r"reg.exe add HKCU\Software\Thoron /v {DOWNGRADE_VALUE} /t REG_SZ /d {B} /f");
    let done = system.done.borrow();
    let at = |line: &str| done.iter().position(|l| l.contains(line)).unwrap();
    assert!(at(&plant) < at("--way-back --program-folder"));
    drop(done);
    assert_eq!(r[WENT_BACK]["downgrade_planted"], json!(0));
    assert_eq!(r[WENT_BACK]["key_read"], json!("read"));
    assert_eq!(r[WENT_BACK]["key_values"], json!(["pv"]));
    assert_eq!(r[WENT_BACK]["downgrade_version"], json!(false));
}

#[test]
fn test_a_downgrade_read_that_shows_nothing_fails() {
    let versions = Versions {
        first: A.into(),
        next: B.into(),
        newer: "159.0.8154.3402".into(),
    };
    let found = |change: Box<dyn FnOnce(&mut FakeSystem)>| {
        way_back_problems(&way_back_results(&went_back(WAY_BACK, change)), &versions, None)
    };
    // the key cannot be read
    let unread = found(Box::new(|s| {
        s.registry.borrow_mut().clear();
    }));
    assert_eq!(unread.len(), 1, "{unread:?}");
    assert!(
        unread[0].starts_with(r"went_back: HKCU:\Software\Thoron could not be read ("),
        "{unread:?}"
    );
    // the key is not the installer's: no pv in it
    let other = found(Box::new(|s| {
        s.registry.borrow_mut().insert(DOWNGRADE_KEY.into(), Vec::new());
    }));
    assert_eq!(
        other,
        [r"went_back: HKCU:\Software\Thoron holds no pv, the version its installer writes ([])"]
    );
    // reg.exe could not put the value there
    let refused = found(Box::new(|s| {
        s.run_codes.retain(|(program, _)| *program != "reg.exe");
        s.run_codes.push(("reg.exe", 1));
    }));
    assert_eq!(
        refused,
        ["went_back: DowngradeVersion could not be put there before the way back (reg.exe 1)"]
    );
}

#[test]
fn test_what_the_way_back_did_wrong_is_named() {
    let system = went_back(WAY_BACK, |s| {
        // the installer's downgrade value left, the marker lost after B, a way back folder left in %TEMP%
        s.on_start.push((
            7,
            Box::new(|s: &FakeSystem| {
                if let Some(values) = s.registry.borrow_mut().get_mut(DOWNGRADE_KEY) {
                    values.push((DOWNGRADE_VALUE.into(), 0));
                }
            }),
        ));
        s.on_start.push((
            4,
            Box::new(|s: &FakeSystem| {
                s.files.borrow_mut().remove(&format!(r"{}\{MARKER}", thoron()));
            }),
        ));
        s.on_start.push((
            7,
            Box::new(|s: &FakeSystem| s.put(&format!(r"{}\ThoronWayBack1\ThoronSetup.exe", temp()), b"MZ")),
        ));
        s.exit_by_start.push((8, 0));
        // A, started by the way back, never opened a window
        s.on_start.push((
            7,
            Box::new(|s: &FakeSystem| {
                s.windows.borrow_mut().clear();
                s.browsers.set(0);
            }),
        ));
        s.exit_by_start.retain(|(start, code)| *start != 8 || *code == 0);
    });
    let r = way_back_results(&system);
    let versions = Versions {
        first: A.into(),
        next: B.into(),
        newer: "159.0.8154.3402".into(),
    };
    let found = way_back_problems(&r, &versions, None);
    assert!(
        found
            .iter()
            .any(|f| f.starts_with("way-back: Setup left folders in %TEMP%")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|f| f.starts_with("passed: Setup ended with '0', not 8")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|f| f == "went_back: DowngradeVersion is still in the registry"),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|f| f.starts_with("back_start: A opened no window or lost the file")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|f| f.starts_with("way-back: the Thoron Setup starts at its end opened no window")),
        "{found:?}"
    );
}

#[test]
fn test_the_way_back_needs_the_profile_check_and_logs_on_with_its_steps() {
    let temp = Temp::new("setup-back");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let calls = Calls::default();
    let running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        bump(&calls.prepare);
        Ok(versions())
    };
    let start = |_: &Path| -> std::io::Result<()> {
        bump(&calls.start);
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
    // tools without thoron-profile-check: refused before anything is prepared
    fs::write(crate::shared::program(temp.path(), "thoron-qa-sandbox-inside"), b"MZ").unwrap();
    let mut argv = args();
    argv.extend([
        "--way-back".to_string(),
        "--tools".to_string(),
        temp.path().display().to_string(),
    ]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &argv, &mut out, &mut err), 2);
    let said = String::from_utf8(out).unwrap();
    assert!(
        said.contains("refused") && said.contains("thoron-profile-check.exe"),
        "{said}"
    );
    assert_eq!((calls.prepare.get(), calls.start.get()), (0, 0));
    // the Sandbox of --way-back runs the logon with its steps
    let config = wsb(temp.path(), WAY_BACK);
    assert!(
        config.contains(&format!("<Command>{} way-back</Command>", logon::logon_command(LOGON))),
        "{config}"
    );
    assert!(!wsb(temp.path(), "").contains("way-back"));
}

#[test]
fn test_a_way_back_with_b_s_folder_held_leaves_it_and_still_goes_back() {
    let exe = format!(r"{}\Application\thoron.exe", thoron());
    let held = format!(r"{}\Application\{B}\{HELD_FILE}", thoron());
    let versions = Versions {
        first: A.into(),
        next: B.into(),
        newer: "159.0.8154.3402".into(),
    };
    let b_before = exe.clone();
    let system = went_back(WAY_BACK_HELD, move |s| {
        s.versions.borrow_mut().push((b_before, B.into()))
    });
    let r = way_back_results(&system);
    assert_eq!(r["held"], json!({"version": B, "holding": true, "folder_left": true}));
    assert_eq!(way_back_problems(&r, &versions, None), Vec::<String>::new(), "{r:?}");
    // held from before the way back's Setup started until it ended
    let done = system.done.borrow();
    let at = |line: &str| done.iter().position(|l| l.contains(line)).unwrap();
    assert!(at(&format!("hold {held}")) < at("--way-back --program-folder"));
    assert!(at("--way-back --program-folder") < at("let go"));
    assert!(
        at("let go") < at(r"--from-folder=C:\ThoronTest\in\www\next --message-file=C:\ThoronTest\out\message-passed")
    );
    drop(done);

    // the installer removed B's folder anyway: the leftover case was not shown
    let b_before = exe.clone();
    let gone = format!(r"{}\Application\{B}", thoron());
    let system = went_back(WAY_BACK_HELD, move |s| {
        s.versions.borrow_mut().push((b_before, B.into()));
        s.on_start.push((
            7,
            Box::new(move |s: &FakeSystem| crate::logon::System::remove_tree(s, &gone)),
        ));
    });
    let found = way_back_problems(&way_back_results(&system), &versions, None);
    assert_eq!(
        found,
        ["held: B's folder was not held and left through the way back (version '159.0.8154.3401', held True, left False)"]
    );
    // without --hold-newer nothing is held
    assert!(way_back_results(&went_back(WAY_BACK, |_| {})).get("held").is_none());
}

#[test]
fn test_hold_newer_needs_the_way_back() {
    let running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> { Ok(versions()) };
    let start = |_: &Path| -> std::io::Result<()> { Ok(()) };
    let close = || {};
    let hooks = Hooks {
        sandbox: std::path::PathBuf::from("missing.exe"),
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let mut argv = args();
    argv.push("--hold-newer".into());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &argv, &mut out, &mut err), 2);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "error: --hold-newer needs --way-back\n"
    );
}

// --- P3.30: the way back B starts itself after three crashed starts ----------------------------------------------

/// B of [`crashed`] does what it should not.
#[derive(Clone, Copy, PartialEq)]
enum Wrong {
    Nothing,
    /// The second crashed start leaves no report.
    NoReport,
    /// The fourth start opens B's own window and hands nothing off.
    NoHandOff,
    /// A does not remove the copy of Setup that B ran.
    CopyStays,
}

/// A Sandbox where B crashes three times and hands off. Starts: 0 Setup first, 1 A, 2 the snapshot before, 3 Setup
/// next, 4 changed, 5 forged, 6 to 8 B crashing, 9 B handing off, 10 the daily task after it, 11 A, 12 the
/// snapshot after, 13 the comparison.
fn crashed(wrong: Wrong) -> FakeSystem {
    crashed_with(wrong, |_| {})
}

fn crashed_with(wrong: Wrong, more: impl FnOnce(&mut FakeSystem)) -> FakeSystem {
    let app = format!(r"{}\Application", thoron());
    went_back(CRASHED_STARTS, move |s| {
        s.put(&logon::inside_program(), b"MZ inside");
        s.put(&format!(r"{app}\{B}\{STAND_IN}"), b"MZ shipped");
        s.exit_by_start = vec![(4, 5), (5, 2), (10, 8)];
        s.printed_by_start = vec![(13, b"same\r\n".to_vec(), Vec::new())];
        s.on_start.retain(|(start, _)| *start == 3);
        let log = format!(r"{}\Update\update.log", thoron());
        let line = |s: &FakeSystem, log: &str, text: String| {
            let before = s.text(log).unwrap_or_default();
            s.put(log, format!("{before}20261222T093600Z {text}\r\n").as_bytes());
        };
        for n in 0..CRASHES {
            let log = log.clone();
            s.on_start.push((
                6 + n,
                Box::new(move |s: &FakeSystem| {
                    if n > 0 {
                        line(s, &log, format!("start_crashed running={B} crashed={n}"));
                    }
                    if !(n == 1 && wrong == Wrong::NoReport) {
                        s.put(&format!(r"{}\User Data\Crashpad\reports\{n}.dmp", thoron()), b"MDMP");
                    }
                    s.windows.borrow_mut().clear();
                    s.browsers.set(0);
                }),
            ));
        }
        s.on_start.push((
            9,
            Box::new(move |s: &FakeSystem| {
                if wrong == Wrong::NoHandOff {
                    return;
                }
                line(s, &log, format!("start_crashed running={B} crashed={CRASHES}"));
                line(s, &log, format!("start_handed_off running={B} crashed={CRASHES}"));
                line(s, &log, format!("start_good running={A} crashed=0"));
                let copy = format!(r"{}\ThoronWayBack12", temp());
                s.dirs.borrow_mut().push(copy);
                let out = r"C:\ThoronTest\out";
                let args = [
                    &format!(r"{}\ThoronWayBack12\{STAND_IN}", temp()),
                    "--way-back",
                    &format!("--program-folder={app}"),
                    "--without-snapshot",
                    "--crashed-starts",
                ];
                s.put(&format!(r"{out}\{HANDED}"), args.join("\n").as_bytes());
                s.put(&format!(r"{out}\{HANDED_EXIT}"), b"0");
                s.put(
                    &format!(r"{out}\message-{WAY_BACK}.txt"),
                    b"Thoron 0.1.2 did not start three times in a row, so Thoron 0.1.1 is installed again.",
                );
                let update = format!(r"{}\Update", thoron());
                s.files.borrow_mut().remove(&format!(r"{update}\previous-release"));
                s.put(&format!(r"{update}\passed-over"), format!("{B}\n").as_bytes());
                s.versions.borrow_mut().push((format!(r"{app}\thoron.exe"), A.into()));
                if let Some(values) = s.registry.borrow_mut().get_mut(DOWNGRADE_KEY) {
                    values.retain(|(name, _)| name != DOWNGRADE_VALUE);
                }
            }),
        ));
        if wrong != Wrong::CopyStays {
            s.on_start.push((
                11,
                Box::new(|s: &FakeSystem| s.dirs.borrow_mut().retain(|d| !d.contains("ThoronWayBack"))),
            ));
        }
        more(s);
    })
}

const C: &str = "159.0.8154.3403";

/// `--after`: [`crashed`], then C on offer. Starts: 14 the daily task, which installs C or does nothing, 15 the start
/// after it.
fn crashed_then_c(installs: bool) -> FakeSystem {
    crashed_with(Wrong::Nothing, move |s| {
        s.put(r"C:\ThoronTest\in\www\after\update.json", b"{}");
        s.put(r"C:\ThoronTest\out\message-after.txt", b"Thoron 0.1.3 is installed.");
        s.on_start.push((
            14,
            Box::new(move |s: &FakeSystem| {
                if installs {
                    let app = format!(r"{}\Application", thoron());
                    s.dirs.borrow_mut().push(format!(r"{app}\{C}"));
                    s.versions.borrow_mut().push((format!(r"{app}\thoron.exe"), C.into()));
                }
            }),
        ));
    })
}

fn a_and_b() -> Versions {
    Versions {
        first: A.into(),
        next: B.into(),
        newer: "159.0.8154.3402".into(),
    }
}

#[test]
fn test_three_crashed_starts_of_b_hand_off_and_a_runs_again() {
    let system = crashed(Wrong::Nothing);
    let r = way_back_results(&system);
    assert_eq!(way_back_problems(&r, &a_and_b(), None), Vec::<String>::new(), "{r:?}");
    assert_eq!(crashed_problems(&r, &a_and_b(), None), Vec::<String>::new(), "{r:?}");
    // B had no start of its own before the crashes, which would have ended the guard's watch
    assert!(r.get(START).is_none());
    assert_eq!(r[WENT_BACK]["route"], json!(CRASHED_ROUTE));
    let app = format!(r"{}\Application", thoron());
    // the program inside took the place of B's Setup, and only that
    assert_eq!(system.text(&format!(r"{app}\{B}\{STAND_IN}")).unwrap(), "MZ inside");
    let done = system.done.borrow();
    let starts: Vec<bool> = done
        .iter()
        .filter(|l| l.starts_with(&format!(r"start {app}\thoron.exe")))
        .map(|l| l.contains(TEST_CRASH))
        .collect();
    // A, B three times with the switch, the start that hands off as a person starts it, A
    assert_eq!(starts, [false, true, true, true, false, false]);
}

#[test]
fn test_the_release_after_the_one_that_crashed_installs() {
    let system = crashed_then_c(true);
    let r = way_back_results(&system);
    assert_eq!(way_back_problems(&r, &a_and_b(), None), Vec::<String>::new(), "{r:?}");
    assert_eq!(after_problems(&r, C), Vec::<String>::new(), "{r:?}");
    // the daily task is offered C, once A has started
    let done = system.done.borrow();
    let at = |text: &str| done.iter().rposition(|l| l.contains(text)).unwrap();
    let daily = at(r"--from-folder=C:\ThoronTest\in\www\after ");
    assert!(
        done[daily].contains(" --scheduled --variant=win-x64-avx2 "),
        "{}",
        done[daily]
    );
    assert!(at("profile-compare") < daily && daily < at(r"\Application\thoron.exe"));

    // one that is passed over too: neither its folder nor the version that runs is C
    let r = way_back_results(&crashed_then_c(false));
    let found = after_problems(&r, C);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with(&format!("after: {C} is not there (")));
    assert!(found[1].starts_with(&format!("after_start: thoron.exe is '{A}', not {C}")));
    let mut r = way_back_results(&crashed_then_c(true));
    r.get_mut(AFTER).unwrap()["exit"] = json!("8");
    assert_eq!(after_problems(&r, C).len(), 1);
    // without --after there is no such step
    assert!(way_back_results(&crashed(Wrong::Nothing)).get(AFTER).is_none());
}

#[test]
fn test_what_the_crashed_starts_did_wrong_is_named() {
    let found = |wrong| crashed_problems(&way_back_results(&crashed(wrong)), &a_and_b(), None);
    let one = found(Wrong::NoReport);
    assert_eq!(one.len(), 1, "{one:?}");
    assert!(one[0].starts_with("crashed: not every one of the 3 starts left a crash report"));
    // B went on: no hand-off in the log, no switches, no words of Setup's
    let none = found(Wrong::NoHandOff);
    assert_eq!(none.len(), 3, "{none:?}");
    assert!(none[0].starts_with("crashed: update.log's start lines of B are"));
    assert!(
        none[1].starts_with("crashed: the browser did not start a copy of its Setup with the way back's switches (")
    );
    assert!(none[2].starts_with("way-back: Setup's message does not say 'did not start three times in a row'"));

    let good = way_back_results(&crashed(Wrong::Nothing));
    // a start of B that was marked good, or one that was ended from outside
    for line in ["start_good", "start_ended_outside"] {
        let mut r = good.clone();
        let log = r.get_mut(CRASHED).unwrap()["log"].as_array_mut().unwrap();
        log.insert(0, json!(format!("{line} running={B} crashed=0")));
        assert_eq!(crashed_problems(&r, &a_and_b(), None).len(), 1, "{line}");
    }
    // a way back that asks for the snapshot, one that names no copy of Thoron, and Setup run from B's own folder
    let folder = format!("--program-folder={}\\Application\n", thoron());
    for (was, is) in [
        ("--without-snapshot\n", ""),
        (folder.as_str(), ""),
        ("ThoronWayBack12", B),
    ] {
        let mut r = good.clone();
        let handed = r[CRASHED]["handed"].as_str().unwrap().to_string();
        assert!(handed.contains(was), "{handed}");
        r.get_mut(CRASHED).unwrap()["handed"] = json!(handed.replace(was, is));
        assert_eq!(crashed_problems(&r, &a_and_b(), None).len(), 1, "{was}");
    }
    // a start that did not end, and one start too few
    let mut r = good.clone();
    r.get_mut(CRASHED).unwrap()["starts"][1]["ended"] = json!(false);
    assert_eq!(crashed_problems(&r, &a_and_b(), None).len(), 1);
    let mut r = good.clone();
    r.get_mut(CRASHED).unwrap()["starts"].as_array_mut().unwrap().pop();
    assert_eq!(crashed_problems(&r, &a_and_b(), None).len(), 1);
    // B's folder had no Setup to replace
    let mut r = good.clone();
    r.get_mut(CRASHED).unwrap()["shipped_setup"] = json!(false);
    assert_eq!(
        crashed_problems(&r, &a_and_b(), None),
        ["crashed: B's folder holds no ThoronSetup.exe"]
    );
}

#[test]
fn test_the_copy_of_setup_may_stay_until_the_last_start_of_a() {
    let r = way_back_results(&crashed(Wrong::CopyStays));
    let found = way_back_problems(&r, &a_and_b(), None);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("back_start: Setup's folders are still in %TEMP% after A's start"));
    // gone already at the start that ends the way back, or still there after it: both are right; a second folder is
    // one of Setup's own
    let good = way_back_results(&crashed(Wrong::Nothing));
    for (left, problems) in [("0", 0), ("1", 0), ("2", 2)] {
        let mut r = good.clone();
        for step in [WAY_BACK, PASSED] {
            r.get_mut(step).unwrap()["temp_left"] = json!(left);
        }
        assert_eq!(way_back_problems(&r, &a_and_b(), None).len(), problems, "{left}");
    }
}

#[test]
fn test_a_run_with_crashed_starts_is_judged_by_their_rules() {
    let temp = Temp::new("setup-crashed-run");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let (tools, work) = (temp.path().join("tools"), temp.path().join("w"));
    fs::create_dir_all(&tools).unwrap();
    fs::create_dir_all(work.join("out")).unwrap();
    for (name, _) in WAY_BACK_PROGRAMS {
        fs::write(tools.join(format!("{name}.exe")), b"MZ").unwrap();
    }
    let prepared = std::cell::Cell::new(0);
    let run_with = |system: FakeSystem, next: &str, after: Option<&str>| {
        let results = system.text(RESULTS).unwrap();
        let hooks = Hooks {
            sandbox: sandbox.clone(),
            sandbox_running: &|| false,
            prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| {
                prepared.set(prepared.get() + 1);
                let _ = fs::remove_dir_all(work.join("in"));
                Ok(a_and_b())
            },
            start: &|_: &Path| fs::write(work.join("out").join("results.json"), &results),
            close: &|| {},
        };
        let named = |version: &str| format!("thoron_{version}_AVX2_mini_installer.exe");
        let mut argv: Vec<String> = ["--setup", "s", "--first", &named(A), "--next", &named(next)]
            .map(String::from)
            .to_vec();
        argv.extend(["--work".into(), work.display().to_string()]);
        argv.extend(["--tools".into(), tools.display().to_string()]);
        argv.extend(["--way-back", "--crashed-starts"].map(String::from));
        if let Some(after) = after {
            let installer = temp.path().join(named(after));
            fs::write(&installer, b"MZ c").unwrap();
            argv.extend(["--after".into(), installer.display().to_string()]);
        }
        let mut out = Vec::new();
        let code = main_with(&hooks, &argv, &mut out, &mut Vec::new());
        (code, String::from_utf8(out).unwrap())
    };
    let (_, good) = run_with(crashed(Wrong::Nothing), B, None);
    assert!(!good.contains("FAIL  crashed: "), "{good}");
    let (code, bad) = run_with(crashed(Wrong::NoReport), B, None);
    assert_eq!(code, 1);
    assert!(bad.contains("FAIL  crashed: not every one of the 3 starts"), "{bad}");
    // the browser never goes back by itself across a major version: refused before `prepare` empties the work folder
    assert_eq!(prepared.get(), 2);
    let (code, refused) = run_with(crashed(Wrong::Nothing), "999.0.8195.4500", None);
    assert_eq!((code, prepared.get()), (2, 2));
    assert!(
        refused.contains("refused (--crashed-starts needs two releases of one major version"),
        "{refused}"
    );
    // --after: C's signed release is in the Sandbox's input, and what the daily task did with it is judged
    let (_, good) = run_with(crashed_then_c(true), B, Some(C));
    assert!(!good.contains("FAIL  after"), "{good}");
    let (raw, _, _) = load(&work.join("in").join("www"), AFTER);
    assert_eq!(thoron_qa::py::loads_bytes(&raw).unwrap()["version"], json!(C));
    let (code, bad) = run_with(crashed_then_c(false), B, Some(C));
    assert_eq!(code, 1);
    assert!(bad.contains("FAIL  after_start: thoron.exe is "), "{bad}");
    // one that is not newer than B is refused before `prepare` empties the work folder
    assert_eq!(prepared.get(), 4);
    let (code, refused) = run_with(crashed_then_c(true), B, Some(B));
    assert_eq!((code, prepared.get()), (2, 4));
    assert!(
        refused.contains(&format!("refused (--after ({B}) is not newer than --next ({B}))")),
        "{refused}"
    );
}

#[test]
fn test_the_stand_in_runs_the_build_for_tests_with_the_browsers_switches() {
    let own = r"C:\Temp\ThoronWayBack12\ThoronSetup.exe";
    let args = ["--way-back", "--crashed-starts"].map(String::from);
    let system = FakeSystem::sandbox();
    assert_eq!(stand_in(&system, own, &args, &mut Vec::new()), 0);
    assert_eq!(
        system.done.borrow().iter().find(|l| l.starts_with("start ")).unwrap(),
        r"start C:\ThoronTest\in\thoron_setup_for_tests.exe --way-back --crashed-starts --from-folder=C:\ThoronTest\in\www\first --message-file=C:\ThoronTest\out\message-way-back.txt"
    );
    let out = |name: &str| system.text(&format!(r"C:\ThoronTest\out\{name}")).unwrap();
    assert_eq!(
        (out(HANDED), out(HANDED_EXIT)),
        (format!("{own}\n--way-back\n--crashed-starts"), "0".into())
    );
    // Setup's own exit status is kept, and one that could not start is no success
    let mut system = FakeSystem::sandbox();
    system.exit_by_start = vec![(0, 9)];
    assert_eq!(stand_in(&system, own, &args, &mut Vec::new()), 1);
    assert_eq!(system.text(&format!(r"C:\ThoronTest\out\{HANDED_EXIT}")).unwrap(), "9");
    // never on a PC
    let system = FakeSystem::elsewhere();
    assert_eq!(stand_in(&system, own, &args, &mut Vec::new()), 2);
    assert!(system.done.borrow().is_empty());
}

#[test]
fn test_crashed_starts_needs_the_way_back_and_is_a_run_of_its_own() {
    let hooks = Hooks {
        sandbox: std::path::PathBuf::from("missing.exe"),
        sandbox_running: &|| false,
        prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| Ok(versions()),
        start: &|_: &Path| Ok(()),
        close: &|| {},
    };
    for (more, words) in [
        (vec!["--crashed-starts"], "error: --crashed-starts needs --way-back\n"),
        (
            vec!["--way-back", "--hold-newer", "--crashed-starts"],
            "error: --hold-newer and --crashed-starts are two runs\n",
        ),
        (
            vec!["--way-back", "--after", "c.exe"],
            "error: --after needs --way-back --crashed-starts\n",
        ),
    ] {
        let mut argv = args();
        argv.extend(more.into_iter().map(String::from));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(main_with(&hooks, &argv, &mut out, &mut err), 2);
        assert_eq!(String::from_utf8(err).unwrap(), words);
    }
    let temp = Temp::new("setup-crashed");
    let command = logon::logon_command(LOGON);
    assert!(wsb(temp.path(), CRASHED_STARTS).contains(&format!("<Command>{command} crashed-starts</Command>")));
}

// --- P3.52: the question before a way back across a major version ----------------------------------------------

const MAJOR_B: &str = "160.0.8195.4500";

fn major_versions() -> Versions {
    Versions {
        first: A.into(),
        next: MAJOR_B.into(),
        newer: "160.0.8195.4501".into(),
    }
}

fn answered_log(s: &FakeSystem, log: &str, text: &str) {
    let before = s.text(log).unwrap_or_default();
    s.put(log, format!("{before}20261222T093600Z {text}\r\n").as_bytes());
}

/// A Sandbox where B of another major version is answered with `answer` and goes back. Starts: 0 Setup first,
/// 1 A, 2 the snapshot before, 3 Setup next, 4 changed, 5 forged, 6 to 8 B crashing, 9 B asking and handing off,
/// 10 the daily task after it, 11 A, 12 the snapshot after, 13 the comparison.
fn answered(answer: &str, change: impl FnOnce(&mut FakeSystem)) -> FakeSystem {
    let put_back = answer == ANSWER_PUT_BACK;
    let arg = if put_back {
        CRASHED_STARTS_PUT_BACK
    } else {
        CRASHED_STARTS_KEEP
    };
    let app = format!(r"{}\Application", thoron());
    let exe = format!(r"{app}\thoron.exe");
    let update = format!(r"{}\Update", thoron());
    let log = format!(r"{update}\update.log");
    let dialog: isize = 8000;
    let system = went_back(arg, move |s| {
        s.put(&logon::inside_program(), b"MZ inside");
        s.put(&format!(r"{app}\{MAJOR_B}\{STAND_IN}"), b"MZ shipped");
        s.exit_by_start = vec![(4, 5), (5, 2), (10, 8)];
        if !put_back {
            s.exit_by_start.push((13, 1));
        }
        s.printed_by_start = if put_back {
            vec![(13, b"same\r\n".to_vec(), Vec::new())]
        } else {
            vec![(13, b"Default: bookmarks differ\r\n".to_vec(), Vec::new())]
        };
        s.on_start.retain(|(start, _)| *start == 3);
        let (exe_at_3, update_at_3) = (exe.clone(), update.clone());
        s.on_start.push((
            3,
            Box::new(move |s: &FakeSystem| {
                s.put(
                    &format!(r"{update_at_3}\installed-release"),
                    format!("{MAJOR_B} 0.1.2 1 ab normal https://x/b.exe\n").as_bytes(),
                );
                s.put(&format!(r"{update_at_3}\pending-snapshot"), A.as_bytes());
                s.versions.borrow_mut().push((exe_at_3.clone(), MAJOR_B.into()));
            }),
        ));
        let reports = format!(r"{}\User Data\Crashpad\reports", thoron());
        let snapshots = format!(r"{}\Snapshots", thoron());
        let marker = format!(r"{update}\pending-snapshot");
        for n in 0..CRASHES {
            let (log, marker, reports, snapshots) = (log.clone(), marker.clone(), reports.clone(), snapshots.clone());
            s.on_start.push((
                6 + n,
                Box::new(move |s: &FakeSystem| {
                    if n > 0 {
                        answered_log(s, &log, &format!("start_crashed running={MAJOR_B} crashed={n}"));
                    }
                    s.put(&format!(r"{reports}\{n}.dmp"), b"MDMP");
                    if n == 0 {
                        s.files.borrow_mut().remove(&marker);
                        let snapshot = format!(r"{snapshots}\before-{MAJOR_B}");
                        s.put(&format!(r"{snapshot}\snapshot.json"), b"{}");
                        s.put(&format!(r"{snapshot}\Default\Bookmarks"), question::BEFORE.as_bytes());
                    }
                    s.windows.borrow_mut().clear();
                    s.browsers.set(0);
                }),
            ));
        }
        let log_at_9 = log.clone();
        s.on_start.push((
            9,
            Box::new(move |s: &FakeSystem| {
                answered_log(
                    s,
                    &log_at_9,
                    &format!("start_crashed running={MAJOR_B} crashed={CRASHES}"),
                );
                *s.dialogs.borrow_mut() = vec![(4000, dialog)];
            }),
        ));
        let (app_click, exe_click, log_click, update_click) = (app.clone(), exe.clone(), log.clone(), update.clone());
        s.on_click.push((
            dialog,
            if put_back {
                question::BUTTON_PUT_BACK
            } else {
                question::BUTTON_KEEP
            },
            Box::new(move |s: &FakeSystem| {
                let reason = if put_back { "put_back" } else { "keep" };
                answered_log(
                    s,
                    &log_click,
                    &format!("start_asked running={MAJOR_B} crashed={CRASHES} back={A} reason={reason}"),
                );
                answered_log(
                    s,
                    &log_click,
                    &format!("start_handed_off running={MAJOR_B} crashed={CRASHES}"),
                );
                answered_log(s, &log_click, &format!("start_good running={A} crashed=0"));
                let copy = format!(r"{}\ThoronWayBack12", temp());
                s.dirs.borrow_mut().push(copy.clone());
                let mut args = vec![
                    format!(r"{copy}\{STAND_IN}"),
                    "--way-back".to_string(),
                    format!("--program-folder={app_click}"),
                ];
                if !put_back {
                    args.push("--without-snapshot".to_string());
                }
                args.push("--crashed-starts".to_string());
                let out = r"C:\ThoronTest\out";
                s.put(&format!(r"{out}\{HANDED}"), args.join("\n").as_bytes());
                s.put(&format!(r"{out}\{HANDED_EXIT}"), b"0");
                let said = if put_back {
                    "Thoron 0.1.2 did not start three times in a row, so Thoron 0.1.1 is installed again, with \
                     your profile as it was before the update."
                } else {
                    "Thoron 0.1.2 did not start three times in a row, so Thoron 0.1.1 is installed again."
                };
                s.put(&format!(r"{out}\message-{WAY_BACK}.txt"), said.as_bytes());
                s.files
                    .borrow_mut()
                    .remove(&format!(r"{update_click}\previous-release"));
                s.put(
                    &format!(r"{update_click}\passed-over"),
                    format!("{MAJOR_B}\n").as_bytes(),
                );
                s.versions.borrow_mut().push((exe_click.clone(), A.into()));
                if let Some(values) = s.registry.borrow_mut().get_mut(DOWNGRADE_KEY) {
                    values.retain(|(name, _)| name != DOWNGRADE_VALUE);
                }
                if put_back {
                    let data = format!(r"{}\User Data", thoron());
                    s.put(&format!(r"{data}\Default\Bookmarks"), question::BEFORE.as_bytes());
                    s.put(&format!(r"{data}\Local State"), b"{}");
                }
                s.dialogs.borrow_mut().retain(|(_, d)| *d != dialog);
            }),
        ));
        s.on_start.push((
            11,
            Box::new(|s: &FakeSystem| {
                s.dirs.borrow_mut().retain(|d| !d.contains("ThoronWayBack"));
            }),
        ));
        change(s);
    });
    system
}

#[test]
fn test_the_question_of_a_major_version_is_answered_put_back_or_keep() {
    for (answer, button, bookmarks, local_state) in [
        (
            ANSWER_PUT_BACK,
            question::BUTTON_PUT_BACK,
            question::BEFORE.to_string(),
            "{}".to_string(),
        ),
        (
            ANSWER_KEEP,
            question::BUTTON_KEEP,
            question::after(),
            r#"{"thoron_check_after_update": true,}"#.to_string(),
        ),
    ] {
        let system = answered(answer, |_| {});
        let r = way_back_results(&system);
        let versions = major_versions();
        assert_eq!(
            crashed_problems(&r, &versions, Some(answer)),
            Vec::<String>::new(),
            "{answer}: {r:?}"
        );
        assert_eq!(
            way_back_problems(&r, &versions, Some(answer)),
            Vec::<String>::new(),
            "{answer}: {r:?}"
        );
        let snapshot_problems: Vec<String> = problems(&r, &versions)
            .into_iter()
            .filter(|p| p.contains(PENDING_SNAPSHOT) || p.starts_with("profile:"))
            .collect();
        assert_eq!(snapshot_problems, Vec::<String>::new(), "{answer}");
        assert_eq!(r[CRASHED]["question"], json!(true));
        assert_eq!(r[BACK_START]["bookmarks"], json!(bookmarks));
        assert_eq!(r[BACK_START]["local_state"], json!(local_state));
        let done = system.done.borrow();
        let clicks: Vec<String> = done.iter().filter(|line| line.starts_with("click ")).cloned().collect();
        assert_eq!(clicks, [format!("click 8000 {button}")]);
        assert!(done
            .iter()
            .any(|l| *l == r"picture 8000 C:\ThoronTest\out\question-installed.png"));
    }
}

#[test]
fn test_the_question_must_have_come_and_be_logged_before_the_hand_off() {
    let versions = major_versions();
    let good = way_back_results(&answered(ANSWER_PUT_BACK, |_| {}));
    let mut r = good.clone();
    r.get_mut(CRASHED).unwrap()["question"] = json!(false);
    assert_eq!(
        crashed_problems(&r, &versions, Some(ANSWER_PUT_BACK)),
        ["crashed: the question did not come"]
    );
    let mut r = good.clone();
    r.get_mut(CRASHED).unwrap()["log"]
        .as_array_mut()
        .unwrap()
        .retain(|line| !line.as_str().is_some_and(|s| s.starts_with("start_asked")));
    let found = crashed_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("crashed: update.log's start lines of B are"),
        "{found:?}"
    );
    let mut r = good;
    let log = r[CRASHED]["log"].as_array().unwrap().clone();
    let changed: Vec<Value> = log
        .into_iter()
        .map(|line| match line.as_str() {
            Some(s) if s.starts_with("start_asked") => json!(s.replace("reason=put_back", "reason=keep")),
            _ => line,
        })
        .collect();
    r.get_mut(CRASHED).unwrap()["log"] = Value::List(changed);
    assert_eq!(crashed_problems(&r, &versions, Some(ANSWER_PUT_BACK)).len(), 1);
}

#[test]
fn test_the_switches_and_setup_words_follow_the_answer() {
    let versions = major_versions();
    let good = way_back_results(&answered(ANSWER_PUT_BACK, |_| {}));
    let mut r = good.clone();
    let handed = r[CRASHED]["handed"]
        .as_str()
        .unwrap()
        .replace("--crashed-starts", "--without-snapshot\n--crashed-starts");
    r.get_mut(CRASHED).unwrap()["handed"] = json!(handed);
    let found = crashed_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].starts_with("crashed: the browser did not start a copy of its Setup"),
        "{found:?}"
    );
    let mut r = good;
    r.get_mut(WAY_BACK).unwrap()["said"] =
        json!("Thoron 0.1.2 did not start three times in a row, so Thoron 0.1.1 is installed again.");
    let found = crashed_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(PUT_BACK_WORDS), "{found:?}");

    let good_keep = way_back_results(&answered(ANSWER_KEEP, |_| {}));
    let mut r = good_keep.clone();
    r.get_mut(WAY_BACK).unwrap()["said"] = json!(
        "Thoron 0.1.2 did not start three times in a row, so Thoron 0.1.1 is installed again, with your profile as \
         it was before the update."
    );
    let found = crashed_problems(&r, &versions, Some(ANSWER_KEEP));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains(PUT_BACK_WORDS), "{found:?}");
    let mut r = good_keep;
    let handed = r[CRASHED]["handed"]
        .as_str()
        .unwrap()
        .replace("--without-snapshot\n", "");
    r.get_mut(CRASHED).unwrap()["handed"] = json!(handed);
    assert_eq!(crashed_problems(&r, &versions, Some(ANSWER_KEEP)).len(), 1);
}

#[test]
fn test_the_profile_files_after_the_answer_are_judged() {
    let versions = major_versions();
    let good_put_back = way_back_results(&answered(ANSWER_PUT_BACK, |_| {}));
    let good_keep = way_back_results(&answered(ANSWER_KEEP, |_| {}));

    let mut r = good_put_back.clone();
    r.get_mut(BACK_START).unwrap()["bookmarks"] = json!(question::after());
    let found = way_back_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("https://example.com/before"), "{found:?}");
    let mut r = good_put_back.clone();
    r.get_mut(BACK_START).unwrap()["local_state"] = json!(r#"{"thoron_check_after_update": true}"#);
    let found = way_back_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("Local State holds thoron_check_after_update"),
        "{found:?}"
    );
    let mut r = good_put_back.clone();
    r.get_mut(BACK_START).unwrap()["compare_exit"] = json!(1);
    let found = way_back_problems(&r, &versions, Some(ANSWER_PUT_BACK));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("back_start: the profile differs"), "{found:?}");

    let mut r = good_keep.clone();
    r.get_mut(BACK_START).unwrap()["bookmarks"] = json!(question::BEFORE);
    let found = way_back_problems(&r, &versions, Some(ANSWER_KEEP));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("https://example.com/after"), "{found:?}");
    let mut r = good_keep.clone();
    r.get_mut(BACK_START).unwrap()["local_state"] = json!("{}");
    let found = way_back_problems(&r, &versions, Some(ANSWER_KEEP));
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("does not hold thoron_check_after_update"),
        "{found:?}"
    );
    // the comparison of a kept profile is not judged
    let mut r = good_keep.clone();
    r.get_mut(BACK_START).unwrap()["compare_exit"] = json!(0);
    assert_eq!(
        way_back_problems(&r, &versions, Some(ANSWER_KEEP)),
        Vec::<String>::new()
    );

    for (answer, good) in [(ANSWER_PUT_BACK, good_put_back), (ANSWER_KEEP, good_keep)] {
        for (key, message) in [
            ("bookmarks", "back_start: Bookmarks could not be read"),
            ("local_state", "back_start: Local State could not be read"),
        ] {
            let mut r = good.clone();
            r.get_mut(BACK_START).unwrap()[key] = Value::Null;
            assert_eq!(
                way_back_problems(&r, &versions, Some(answer)),
                [message],
                "{answer} {key}"
            );
        }
    }
}

#[test]
fn test_the_daily_tasks_marker_is_needed_with_an_answer() {
    let versions = major_versions();
    let mut r = way_back_results(&answered(ANSWER_PUT_BACK, |_| {}));
    r.get_mut(CRASHED).unwrap()["marker"] = json!("");
    let found: Vec<String> = problems(&r, &versions)
        .into_iter()
        .filter(|p| p.starts_with("next: the daily task left no pending-snapshot"))
        .collect();
    assert_eq!(
        found,
        [format!(
            "next: the daily task left no pending-snapshot holding {} ('')",
            versions.first
        )]
    );
}

#[test]
fn test_answer_is_checked_before_a_run_and_needs_two_major_versions() {
    let hooks = Hooks {
        sandbox: std::path::PathBuf::from("missing.exe"),
        sandbox_running: &|| false,
        prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| Ok(versions()),
        start: &|_: &Path| Ok(()),
        close: &|| {},
    };
    for (more, words) in [
        (
            vec!["--way-back", "--answer", "put-back"],
            "error: --answer needs --way-back --crashed-starts\n",
        ),
        (
            vec!["--way-back", "--crashed-starts", "--answer", "maybe"],
            "error: --answer must be put-back or keep, not maybe\n",
        ),
    ] {
        let mut argv = args();
        argv.extend(more.into_iter().map(String::from));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        assert_eq!(main_with(&hooks, &argv, &mut out, &mut err), 2);
        assert_eq!(String::from_utf8(err).unwrap(), words);
    }

    let temp = Temp::new("setup-answer-refusals");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let (tools, work) = (temp.path().join("tools"), temp.path().join("w"));
    fs::create_dir_all(&tools).unwrap();
    fs::create_dir_all(work.join("out")).unwrap();
    for (name, _) in WAY_BACK_PROGRAMS {
        fs::write(tools.join(format!("{name}.exe")), b"MZ").unwrap();
    }
    let prepared = std::cell::Cell::new(0);
    let named = |version: &str| format!("thoron_{version}_AVX2_mini_installer.exe");
    let run_with = |next: &str, answer: Option<&str>| {
        let hooks = Hooks {
            sandbox: sandbox.clone(),
            sandbox_running: &|| false,
            prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| {
                prepared.set(prepared.get() + 1);
                Ok(major_versions())
            },
            start: &|_: &Path| Ok(()),
            close: &|| {},
        };
        let mut argv: Vec<String> = ["--setup", "s", "--first", &named(A), "--next", &named(next)]
            .map(String::from)
            .to_vec();
        argv.extend(["--work".into(), work.display().to_string()]);
        argv.extend(["--tools".into(), tools.display().to_string()]);
        argv.extend(["--way-back", "--crashed-starts"].map(String::from));
        if let Some(answer) = answer {
            argv.extend(["--answer".into(), answer.into()]);
        }
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with(&hooks, &argv, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    // one major version refuses --answer, and two major versions refuse its absence
    let (code, out, _) = run_with(B, Some(ANSWER_PUT_BACK));
    assert_eq!((code, prepared.get()), (2, 0));
    assert!(
        out.contains("refused (--answer needs two releases of different major versions"),
        "{out}"
    );
    let (code, out, _) = run_with(MAJOR_B, None);
    assert_eq!((code, prepared.get()), (2, 0));
    assert!(
        out.contains("refused (--crashed-starts needs two releases of one major version"),
        "{out}"
    );
}

// --- P3.40: the older version in use while the new major version is put in place --------------------------------

const OLDER_A: &str = "159.0.8154.3400";
const OLDER_B: &str = "160.0.8195.4500";

/// The logon of `--older`: A's thoron.exe names its version; `on_start` is what each start does.
fn older_logon(arg: &str, change: impl FnOnce(&mut FakeSystem)) -> FakeSystem {
    let mut system = FakeSystem::sandbox();
    system.put(r"C:\ThoronTest\in\thoron_setup_for_tests.exe", b"MZ");
    let exe = format!(r"{}\Application\thoron.exe", thoron());
    system.put(&exe, b"MZ");
    system.versions.borrow_mut().push((exe, OLDER_A.into()));
    system.put(&format!(r"{}\User Data\Local State", thoron()), b"{}");
    system.window_programs = vec![r"Thoron\Application\thoron.exe"];
    change(&mut system);
    assert_eq!(logon_as(&system, arg, &mut Vec::new()), 0);
    system
}

fn older_versions() -> Versions {
    Versions {
        first: OLDER_A.into(),
        next: OLDER_B.into(),
        newer: "160.0.8195.4501".into(),
    }
}

/// What the check reads of a logon's results.
fn older_read(system: &FakeSystem) -> thoron_qa::sandbox_install_check::Results {
    let temp = Temp::new("setup-older-read");
    let file = temp.path().join("results.json");
    fs::write(&file, system.files.borrow()[RESULTS].clone()).unwrap();
    read_results(&file)
}

/// The starts of a run where A runs through "next": Setup's first, A's start, A again and left running, Setup's
/// next, B's first start. Setup's next leaves B as new_thoron.exe and the marker; closing A's window puts B in place.
fn runs_through(s: &mut FakeSystem) {
    let app = format!(r"{}\Application", thoron());
    let (exe, waiting) = (format!(r"{app}\thoron.exe"), format!(r"{app}\new_thoron.exe"));
    let marker = format!(r"{}\Update\pending-snapshot", thoron());
    let new = waiting.clone();
    s.on_start = vec![(
        3,
        Box::new(move |s: &FakeSystem| {
            assert!(s.running("thoron"), "A runs when the daily task starts");
            s.put(&new, b"MZ");
            s.versions.borrow_mut().push((new.clone(), OLDER_B.into()));
            s.put(&marker, OLDER_A.as_bytes());
        }),
    )];
    s.on_close = vec![(
        102,
        Box::new(move |s: &FakeSystem| {
            s.files.borrow_mut().remove(&waiting);
            s.versions.borrow_mut().push((exe.clone(), OLDER_B.into()));
        }),
    )];
    s.closes = true;
}

#[test]
fn test_a_runs_through_the_daily_tasks_install_and_is_closed_before_b_starts() {
    let system = older_logon(OLDER_RUNS, runs_through);
    let read = older_read(&system);
    assert_eq!(
        read["older"],
        json!({"ran_through": true, "program": OLDER_A, "waiting": OLDER_B, "closed": true,
            "program_after": OLDER_B, "waiting_after": ""})
    );
    assert_eq!(
        older_problems(&read, &older_versions(), OLDER_RUNS),
        Vec::<String>::new()
    );
    // the marker is read once A is closed
    assert_eq!(read["start"]["marker"], json!(OLDER_A));
    let done = system.done.borrow();
    let starts: Vec<usize> = (0..done.len()).filter(|i| done[*i].starts_with("start ")).collect();
    let closed = done.iter().position(|d| d == "close 102").unwrap();
    assert!(starts[3] < closed && closed < starts[4], "{done:?}");
}

#[test]
fn test_a_ended_as_at_a_shutdown_leaves_b_waiting_for_the_next_start() {
    let system = older_logon(OLDER_SHUTDOWN, runs_through);
    let read = older_read(&system);
    assert_eq!(
        read["older"],
        json!({"ran_through": true, "program": OLDER_A, "waiting": OLDER_B,
            "program_after": OLDER_A, "waiting_after": OLDER_B})
    );
    assert_eq!(
        older_problems(&read, &older_versions(), OLDER_SHUTDOWN),
        Vec::<String>::new()
    );
    assert!(
        !system.done.borrow().contains(&"close 102".to_string()),
        "A is not asked to close"
    );
    // B put in place as A ended is the other way, which "runs" shows
    let mut swapped = json!({"older": {"ran_through": true, "program": OLDER_A, "waiting": OLDER_B,
        "program_after": OLDER_B, "waiting_after": ""}});
    assert_eq!(
        older_problems(&object(swapped.clone()), &older_versions(), OLDER_SHUTDOWN),
        [
            "older: with A ended by Windows, thoron.exe is '160.0.8195.4500', not '159.0.8154.3400'",
            "older: with A ended by Windows, new_thoron.exe is '', not '160.0.8195.4500'",
        ]
    );
    // and "runs" needs A to have ended when it was closed
    swapped["older"]["closed"] = json!(false);
    assert_eq!(
        older_problems(&object(swapped.clone()), &older_versions(), OLDER_RUNS),
        ["older: A did not end when its window was closed"]
    );
}

#[test]
fn test_the_folder_of_a_that_ran_through_may_go_with_b_s_first_start() {
    let (mut r, versions) = major();
    let both = format!("{OLDER_A},{OLDER_B}");
    r["next"]["folders"] = json!(both.as_str());
    r["older"] = json!({"ran_through": true, "program": OLDER_A, "waiting": OLDER_B});
    assert_eq!(problems(&object(r.clone()), &versions), Vec::<String>::new());
    // still there after B's start: Setup's two refused releases changed nothing either
    for step in ["changed", "forged"] {
        r[step]["folders"] = json!(both.as_str());
    }
    assert_eq!(problems(&object(r.clone()), &versions), Vec::<String>::new());
    // B's folder may not go
    r["forged"]["folders"] = json!(OLDER_A);
    assert_eq!(
        problems(&object(r.clone()), &versions),
        [format!(
            "forged: the version folders are ['{OLDER_A}'], not ['{OLDER_A}', '{OLDER_B}'] as after next"
        )]
    );
    // a run where A did not run through "next" has no reason to lose a folder later
    r["forged"]["folders"] = json!(OLDER_B);
    r["older"]["ran_through"] = json!(false);
    assert_eq!(problems(&object(r), &versions).len(), 1);
}

#[test]
fn test_a_that_ended_or_was_replaced_during_the_install_is_named() {
    // the installer ends A and puts B in the place of thoron.exe at once
    let system = older_logon(OLDER_RUNS, |s| {
        let exe = format!(r"{}\Application\thoron.exe", thoron());
        s.on_start = vec![(
            3,
            Box::new(move |s: &FakeSystem| {
                s.kill_named("thoron");
                s.versions.borrow_mut().push((exe.clone(), OLDER_B.into()));
            }),
        )];
    });
    assert_eq!(
        older_problems(&older_read(&system), &older_versions(), OLDER_RUNS),
        [
            "older: A did not run through next",
            "older: with A running, thoron.exe is '160.0.8195.4500', not '159.0.8154.3400'",
            "older: with A running, new_thoron.exe is '', not '160.0.8195.4500'",
        ]
    );
}

#[test]
fn test_a_start_of_a_with_the_marker_left_is_followed_by_what_the_marker_holds() {
    let marker = format!(r"{}\Update\pending-snapshot", thoron());
    // the starts: Setup's first, A's start, A's start with the marker, Setup's next, B's first start
    let kept = older_logon(OLDER_STARTS, |s| {
        let marker = marker.clone();
        s.on_start = vec![(
            2,
            Box::new(move |s: &FakeSystem| assert_eq!(s.text(&marker).as_deref(), Some(OLDER_A))),
        )];
    });
    let read = older_read(&kept);
    assert_eq!(
        read["older"],
        json!({"window": true, "closed": true, "marker": OLDER_A})
    );
    assert_eq!(
        older_problems(&read, &older_versions(), OLDER_STARTS),
        Vec::<String>::new()
    );

    let dropped = older_logon(OLDER_STARTS, |s| {
        s.on_start = vec![(
            2,
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().remove(&marker);
            }),
        )];
    });
    assert_eq!(
        older_problems(&older_read(&dropped), &older_versions(), OLDER_STARTS),
        ["older: after a start of A pending-snapshot holds '', not 159.0.8154.3400"]
    );
    // a run that never got there passes nothing of it
    assert_eq!(
        older_problems(&object(json!({"done": true})), &older_versions(), OLDER_STARTS),
        [
            "older: A opened no window or did not close",
            "older: after a start of A pending-snapshot holds '', not 159.0.8154.3400",
        ]
    );
}

#[test]
fn test_older_needs_a_higher_major_version_and_is_a_run_of_its_own() {
    let temp = Temp::new("setup-older-options");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let work = temp.path().join("w");
    fs::create_dir_all(work.join("out")).unwrap();
    let config = std::cell::RefCell::new(String::new());
    let run_with = |next: &str, more: &[&str]| {
        let hooks = Hooks {
            sandbox: sandbox.clone(),
            sandbox_running: &|| false,
            prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| Ok(older_versions()),
            start: &|file: &Path| {
                *config.borrow_mut() = fs::read_to_string(file).unwrap();
                Ok(())
            },
            close: &|| {},
        };
        let named = |version: &str| format!("thoron_{version}_AVX2_mini_installer.exe");
        let mut argv: Vec<String> = ["--setup", "s", "--first", &named(OLDER_A), "--next", &named(next)]
            .map(String::from)
            .to_vec();
        argv.extend(["--timeout".into(), "0".into()]);
        argv.extend(["--work".into(), work.display().to_string()]);
        argv.extend(more.iter().map(|m| m.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = main_with(&hooks, &argv, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    };
    for (more, words) in [
        (
            vec!["--older", "both"],
            "error: --older must be runs, shutdown or starts, not both\n",
        ),
        (
            vec!["--older", "runs", "--way-back"],
            "error: --older and --way-back are two runs\n",
        ),
    ] {
        let (code, _, err) = run_with(OLDER_B, &more);
        assert_eq!((code, err.as_str()), (2, words));
    }
    let (code, out, _) = run_with("159.0.8154.3401", &["--older", "runs"]);
    assert_eq!(code, 2);
    assert!(
        out.contains("refused (--older needs a --next of a higher major version, not 159.0.8154.3400"),
        "{out}"
    );
    assert_eq!(*config.borrow(), "", "no Sandbox was started for a refused run");
    for (value, step) in [
        ("runs", OLDER_RUNS),
        ("shutdown", OLDER_SHUTDOWN),
        ("starts", OLDER_STARTS),
    ] {
        // the Sandbox says nothing here: not finished, but started with the step's name
        let (code, out, _) = run_with(OLDER_B, &["--older", value]);
        assert_eq!(code, 1, "{out}");
        assert!(out.contains("\"older\": null"), "{out}");
        assert!(
            config.borrow().contains(&format!("{LOGON} {step}")),
            "{}",
            config.borrow()
        );
    }
}

#[test]
fn test_a_finished_run_with_older_is_judged_by_its_own_rules() {
    let temp = Temp::new("setup-older-run");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let work = temp.path().join("w");
    fs::create_dir_all(work.join("out")).unwrap();
    let run_with = |value: &str, older: &Value| {
        let (mut r, _) = major();
        r["older"] = older.clone();
        let results = thoron_qa::py::dumps(&r);
        let hooks = Hooks {
            sandbox: sandbox.clone(),
            sandbox_running: &|| false,
            prepare: &|_: &Path, _: &Path, _: &Path, _: &Path, _: &Path| Ok(older_versions()),
            start: &|_: &Path| fs::write(work.join("out").join("results.json"), &results),
            close: &|| {},
        };
        let named = |version: &str| format!("thoron_{version}_AVX2_mini_installer.exe");
        let mut argv: Vec<String> = ["--setup", "s", "--first", &named(OLDER_A), "--next", &named(OLDER_B)]
            .map(String::from)
            .to_vec();
        argv.extend([
            "--older".into(),
            value.into(),
            "--work".into(),
            work.display().to_string(),
        ]);
        let mut out = Vec::new();
        let code = main_with(&hooks, &argv, &mut out, &mut Vec::new());
        (code, String::from_utf8(out).unwrap())
    };
    let runs = json!({"ran_through": true, "program": OLDER_A, "waiting": OLDER_B, "closed": true,
        "program_after": OLDER_B, "waiting_after": ""});
    let shutdown = json!({"ran_through": true, "program": OLDER_A, "waiting": OLDER_B,
        "program_after": OLDER_A, "waiting_after": OLDER_B});
    let starts = json!({"window": true, "closed": true, "marker": OLDER_A});
    for (value, good, key) in [
        ("runs", &runs, "program_after"),
        ("shutdown", &shutdown, "waiting_after"),
        ("starts", &starts, "marker"),
    ] {
        let (code, out) = run_with(value, good);
        assert_eq!(code, 0, "{value}: {out}");
        let mut bad = good.clone();
        bad[key] = json!("9.9.9.9");
        let (code, out) = run_with(value, &bad);
        assert_eq!(code, 1, "{value}: {out}");
        assert!(out.contains("FAIL  older: "), "{value}: {out}");
    }
}

// --- P3.46: hand run while another update holds the update lock -----------------------------------------------

#[test]
fn test_prepare_makes_locked_release_without_its_installer() {
    let p = Prepared::new("setup-locked-www");
    p.prepare(FIRST, NEXT).unwrap();
    let www = p.work().join("in").join("www");
    let locked = www.join(LOCKED);
    let mut names: Vec<String> = fs::read_dir(&locked)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec![mf::MANIFEST_NAME, mf::SIGNATURE_NAME]);
    for name in [mf::MANIFEST_NAME, mf::SIGNATURE_NAME] {
        assert_eq!(
            fs::read(locked.join(name)).unwrap(),
            fs::read(www.join(SCHEDULED).join(name)).unwrap()
        );
    }
}

#[test]
fn test_a_hand_run_while_next_holds_the_lock_ends_busy_and_logs_it() {
    let folder = format!(r"{}\ThoronSetup4321_ab", temp());
    let file = format!(r"{folder}\0123456789abcdef.exe");
    let update = format!(r"{}\Update", thoron());
    let log_path = format!(r"{update}\update.log");
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(&format!(r"C:\ThoronTest\in\www\next\{NEXT}"), b"MZ the installer of B");
        // earlier line in update.log: only lines added by the locked hand run belong to its log field
        s.put(
            &log_path,
            b"20261221T000000Z setup_ended scheduled=no exit=0 reason=installed\n",
        );
        s.ends_after = vec![("thoron_setup_for_tests.exe", 9)];
        let download = file.clone();
        let locked_log = log_path.clone();
        let free_log = log_path.clone();
        s.on_start = vec![
            (
                2,
                Box::new(move |s: &FakeSystem| s.put(&download, b"MZ the installer of B")),
            ),
            // start 3 is the locked hand run inside Swap::poll (while `next`, start 2, holds the lock)
            (
                3,
                Box::new(move |s: &FakeSystem| {
                    s.put(
                        r"C:\ThoronTest\out\message-locked.txt",
                        b"\xef\xbb\xbfAnother update of this Thoron is running. Start Thoron Setup again once it \
                          has finished.\r\n",
                    );
                    let mut existing = s.text(&locked_log).unwrap_or_default();
                    existing.push_str(
                        "20261221T000005Z setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401\n",
                    );
                    s.put(&locked_log, existing.as_bytes());
                }),
            ),
            // start 4 is the follow-up hand run after `next` returns (before first_start): the lock is free, so
            // Setup gets past the lock and fails to download the missing installer from www\locked (exit 4)
            (
                4,
                Box::new(move |s: &FakeSystem| {
                    s.put(
                        r"C:\ThoronTest\out\message-locked_free.txt",
                        b"\xef\xbb\xbfThoron Setup could not download Thoron 0.1.2. Check the connection and try \
                          again.\r\n",
                    );
                    let mut existing = s.text(&free_log).unwrap_or_default();
                    existing.push_str(
                        "20261221T000010Z setup_ended scheduled=no exit=4 reason=download_failed version=159.0.8154.3401\n",
                    );
                    s.put(&free_log, existing.as_bytes());
                }),
            ),
        ];
        // exit codes: locked (start 3) exits 15, locked_free (start 4) exits 4; changed (6) and forged (7) shift
        s.exit_by_start = vec![(3, 15), (4, 4), (6, 5), (7, 2)];
        s.held.borrow_mut().push(file.clone());
    });
    assert_eq!(
        results(&system).get(LOCKED),
        Some(&Ps::ordered([
            ("exit", Ps::from("15")),
            (
                "said",
                Ps::from("Another update of this Thoron is running. Start Thoron Setup again once it has finished.")
            ),
            ("temp_added", Ps::from("0")),
            (
                "log",
                Ps::from("setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401")
            ),
        ]))
    );
    assert_eq!(
        results(&system).get(LOCKED_FREE),
        Some(&Ps::ordered([
            ("exit", Ps::from("4")),
            (
                "said",
                Ps::from("Thoron Setup could not download Thoron 0.1.2. Check the connection and try again.")
            ),
            ("temp_added", Ps::from("0")),
            (
                "log",
                Ps::from("setup_ended scheduled=no exit=4 reason=download_failed version=159.0.8154.3401")
            ),
        ]))
    );
    // the locked hand run starts with --program-folder and www\locked after the swaps and before setup-ready lets
    // `next` go on; the locked_free hand run starts after `next` finishes and before B's first start
    let app = format!(r"{}\Application", thoron());
    let hand_start = format!(
        r"start {} --program-folder={app} --from-folder=C:\ThoronTest\in\www\{LOCKED} --message-file=C:\ThoronTest\out\message-{LOCKED}.txt",
        setup()
    );
    let free_start = format!(
        r"start {} --program-folder={app} --from-folder=C:\ThoronTest\in\www\{LOCKED} --message-file=C:\ThoronTest\out\message-{LOCKED_FREE}.txt",
        setup()
    );
    let done = system.done.borrow();
    let write = done.iter().position(|l| *l == format!("write {file}")).unwrap();
    let hand = done.iter().position(|l| *l == hand_start).unwrap();
    let ready = done
        .iter()
        .position(|l| *l == format!(r"write {}\{READY}", temp()))
        .unwrap();
    let free = done.iter().position(|l| *l == free_start).unwrap();
    let first_start = done.iter().rposition(|l| *l == browser_start()).unwrap();
    assert!(
        write < hand && hand < ready && ready < free && free < first_start,
        "write={write} hand={hand} ready={ready} free={free} first_start={first_start}"
    );
    drop(done);
    let r = way_back_results(&system);
    assert_eq!(locked_problems(&r, &versions()), Vec::<String>::new());
}

#[test]
fn test_a_hand_run_that_misses_the_lock_or_skips_the_log_is_named() {
    // untried
    let mut r = object(passed());
    r.insert(LOCKED.into(), json!({"tried": false}));
    assert_eq!(
        locked_problems(&r, &versions()),
        [
            "locked: hand run while the update lock was held was not tried (next's download was never seen at its \
             full size before the launch)"
        ]
    );

    // wrong exit code (missed the lock and failed to download from www\locked), extra download folder, wrong log
    let mut bad = object(passed());
    bad.insert(
        LOCKED.into(),
        json!({
            "exit": "4",
            "said": "Thoron Setup could not download Thoron 0.1.2.",
            "temp_added": "1",
            "log": "setup_ended scheduled=no exit=4 reason=download_failed version=159.0.8154.3401",
        }),
    );
    assert_eq!(
        locked_problems(&bad, &versions()),
        [
            "locked: Setup ended with '4', not 15 (Thoron Setup could not download Thoron 0.1.2.)",
            "locked: Setup left download folders (ThoronSetup*) after it ('1' added)",
            "locked: update.log has no busy hand run (setup_ended scheduled=no exit=15 reason=busy \
             version=159.0.8154.3401): 'setup_ended scheduled=no exit=4 reason=download_failed version=159.0.8154.3401'",
        ]
    );

    // right exit 15, wrong message
    let mut wrong_msg = object(passed());
    wrong_msg.insert(
        LOCKED.into(),
        json!({
            "exit": "15",
            "said": "something else",
            "temp_added": "0",
            "log": "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401",
        }),
    );
    assert_eq!(
        locked_problems(&wrong_msg, &versions()),
        ["locked: Setup's message does not say 'Another update of this Thoron is running': 'something else'"]
    );

    // four lines, each with exactly one bad token: each must produce the update.log problem
    for bad_log in [
        "setup_ended scheduled=yes exit=15 reason=busy version=159.0.8154.3401",
        "setup_ended scheduled=no exit=150 reason=busy version=159.0.8154.3401",
        "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3400",
        "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401 installer=6",
    ] {
        let mut one_bad = object(passed());
        one_bad.insert(
            LOCKED.into(),
            json!({
                "exit": "15",
                "said": "Another update of this Thoron is running. Start Thoron Setup again once it has finished.",
                "temp_added": "0",
                "log": bad_log,
            }),
        );
        assert_eq!(
            locked_problems(&one_bad, &versions()),
            [format!(
                "locked: update.log has no busy hand run (setup_ended scheduled=no exit=15 reason=busy \
                 version=159.0.8154.3401): '{bad_log}'"
            )],
            "bad_log={bad_log}"
        );
    }

    // locked_free untried
    let mut free_untried = object(passed());
    free_untried.insert(LOCKED_FREE.into(), json!({"tried": false}));
    assert_eq!(
        locked_problems(&free_untried, &versions()),
        ["locked_free: hand run after next finished was not tried"]
    );

    // locked_free still blocked by a stuck lock (exit 15, busy log)
    let mut still_locked = object(passed());
    still_locked.insert(
        LOCKED_FREE.into(),
        json!({
            "exit": "15",
            "said": "Another update of this Thoron is running.",
            "temp_added": "0",
            "log": "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401",
        }),
    );
    assert_eq!(
        locked_problems(&still_locked, &versions()),
        [
            "locked_free: Setup ended with '15', not 4 (Another update of this Thoron is running.)",
            "locked_free: update.log has no download_failed hand run without busy (setup_ended scheduled=no exit=4 \
             reason=download_failed version=159.0.8154.3401): 'setup_ended scheduled=no exit=15 reason=busy \
             version=159.0.8154.3401'",
        ]
    );

    // locked_free with exit 4 and download_failed, but a stray reason=busy line in its log must still fail
    let mut stray_busy = object(passed());
    stray_busy.insert(
        LOCKED_FREE.into(),
        json!({
            "exit": "4",
            "said": "Thoron Setup could not download Thoron 0.1.2.",
            "temp_added": "0",
            "log": "setup_ended scheduled=no exit=15 reason=busy version=159.0.8154.3401; setup_ended scheduled=no \
                    exit=4 reason=download_failed version=159.0.8154.3401",
        }),
    );
    assert_eq!(locked_problems(&stray_busy, &versions()).len(), 1);
    assert!(locked_problems(&stray_busy, &versions())[0].starts_with("locked_free: update.log"));
}

#[test]
fn test_a_hand_run_that_hangs_is_killed_before_next_goes_on() {
    let folder = format!(r"{}\ThoronSetup4321_ab", temp());
    let file = format!(r"{folder}\0123456789abcdef.exe");
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(&format!(r"C:\ThoronTest\in\www\next\{NEXT}"), b"MZ the installer of B");
        s.ends_after = vec![("thoron_setup_for_tests.exe", 9)];
        let download = file.clone();
        s.on_start = vec![(
            2,
            Box::new(move |s: &FakeSystem| s.put(&download, b"MZ the installer of B")),
        )];
        // make the hand run (start 3) hang so LOCKED_LIMIT must kill it and still write setup-ready
        s.running_starts.push(3);
    });
    let r = way_back_results(&system);
    assert_eq!(r[LOCKED]["exit"], json!("timeout"));
    let done = system.done.borrow();
    let killed = done.iter().position(|l| l == "kill 3").unwrap();
    let ready = done
        .iter()
        .position(|l| *l == format!(r"write {}\{READY}", temp()))
        .unwrap();
    assert!(killed < ready);
}
