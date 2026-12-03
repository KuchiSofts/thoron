// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_portable_drive_check.py: the parts of the check that run without Windows Sandbox.
//! The tests there of tools/qa/portable_drive_events.py (the events refused outside the Sandbox, the disks, the
//! pull, the processes held) go with that tool, which runs inside the Sandbox as `thoron-qa-portable
//! portable-drive-events`.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{merge, object, Temp};
use crate::sandbox_portable_drive_check::*;

fn passed() -> Map<String, Value> {
    object(
        json!({"done": true, "exfat_disk": "0", "exfat_fs": "exFAT", "exfat_letter": true, "portable_exfat": "0",
        "update_exfat": "0", "fat32_disk": "0", "fat32_fs": "FAT32", "fat32_letter": true,
        "portable_fat32": "0", "update_fat32": "0", "events": "0"}),
    )
}

fn logs() -> Logs {
    [
        ("portable-exfat", "...\nPORTABLE CHECK: PASSED\n"),
        ("update-exfat", "PORTABLE UPDATE CHECK: PASSED"),
        ("portable-fat32", "PORTABLE CHECK: PASSED"),
        ("update-fat32", "PORTABLE UPDATE CHECK: PASSED"),
        ("events", "PASS  first: ...\nPORTABLE DRIVE EVENTS: PASSED"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

fn with_log(name: &str, text: &str) -> Logs {
    let mut logs = logs();
    logs.insert(name.into(), text.into());
    logs
}

fn changed(change: Value) -> Map<String, Value> {
    merge(&[&passed(), &object(change)])
}

const THE_GUARD: &str = "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }";
const ARGS: [&str; 8] = ["--chrome-bin", "c", "--launcher", "l", "--updater", "u", "--work", "w"];

fn args() -> Vec<String> {
    ARGS.iter().map(|a| a.to_string()).collect()
}

#[test]
fn test_both_checks_on_both_drives_pass() {
    assert_eq!(problems(&passed(), &logs()), Vec::<String>::new());
}

#[test]
fn test_a_failed_check_is_named_with_its_last_lines() {
    let logs = with_log(
        "update-fat32",
        "rollback: the profile differs\nPORTABLE UPDATE CHECK: FAILED (1 problem(s))",
    );
    let found = problems(&changed(json!({"update_fat32": "1"})), &logs);
    assert_eq!(found.len(), 1);
    assert!(found[0].starts_with("update on fat32: exit 1; rollback: the profile differs"));
}

#[test]
fn test_a_disk_that_was_not_made_skips_its_checks() {
    let found = problems(&changed(json!({"exfat_disk": "1", "exfat_fs": ""})), &logs());
    assert_eq!(
        found,
        vec!["exfat: the virtual disk was not made on U: (diskpart '1', file system none)"]
    );
}

#[test]
fn test_a_disk_needs_the_file_system_asked_for_not_only_diskparts_exit_0() {
    let found = problems(&changed(json!({"fat32_fs": "NTFS"})), &logs());
    assert_eq!(
        found,
        vec!["fat32: the virtual disk was not made on V: (diskpart '0', file system NTFS)"]
    );
}

#[test]
fn test_the_sandbox_script_never_reads_diskparts_words() {
    assert!(!RUN.contains("successfully"));
    assert!(!RUN.contains("Out-String"));
    assert!(RUN.contains("$r[\"${fs}_disk\"] = \"$LASTEXITCODE\""));
    assert!(RUN.contains("(New-Object System.IO.DriveInfo $letter).DriveFormat"));
}

#[test]
fn test_an_exit_0_without_the_pass_line_is_not_a_pass() {
    let found = problems(
        &passed(),
        &with_log("portable-exfat", "PORTABLE CHECK: does not apply here"),
    );
    assert_eq!(found.len(), 1);
}

/// PrepareTests' setUp: a build's parts and the folder of the programs, made up.
struct Setup {
    temp: Temp,
    work: PathBuf,
}

impl Setup {
    fn new() -> Setup {
        let temp = Temp::new("drive-prepare");
        let root = temp.path().to_path_buf();
        fs::create_dir(root.join("Chrome-bin")).unwrap();
        fs::write(root.join("Chrome-bin").join("thoron.exe"), b"browser").unwrap();
        fs::create_dir_all(root.join("release")).unwrap();
        fs::write(root.join("release").join("thoron-qa-portable.exe"), b"program").unwrap();
        for name in ["thoron_launcher.exe", "thoron_update.exe"] {
            fs::write(root.join(name), b"program").unwrap();
        }
        Setup {
            work: root.join("work"),
            temp,
        }
    }

    fn root(&self) -> &Path {
        self.temp.path()
    }

    fn parts(&self) -> Parts {
        Parts {
            chrome_bin: self.root().join("Chrome-bin"),
            launcher: self.root().join("thoron_launcher.exe"),
            updater: self.root().join("thoron_update.exe"),
            tools: self.root().join("release"),
            work: self.work.clone(),
        }
    }

    /// The Python test checked that Python was copied in; now the program that runs the checks inside is.
    fn prepare(&self) -> Result<(), Stop> {
        prepare(&self.parts())?;
        assert_eq!(
            fs::read(self.work.join("in").join("tools").join("thoron-qa-portable.exe")).unwrap(),
            b"program"
        );
        Ok(())
    }
}

#[test]
fn test_the_sandbox_script_stops_outside_the_sandbox_account() {
    let setup = Setup::new();
    setup.prepare().unwrap();
    let bytes = fs::read(setup.work.join("in").join("run.ps1")).unwrap();
    let script = String::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap().to_vec()).unwrap();
    assert_eq!(thoron_qa::py::splitlines(&script)[0], THE_GUARD);
}

#[test]
fn test_a_work_folder_with_other_files_is_not_deleted() {
    let setup = Setup::new();
    fs::create_dir_all(setup.work.join("out")).unwrap();
    fs::create_dir(setup.work.join("photos")).unwrap();
    fs::create_dir(setup.work.join("old.wsb")).unwrap(); // named as the check's file, but a folder
    match setup.prepare() {
        Err(Stop::Refused(why)) => {
            assert!(
                why.contains("holds more than this check writes there (old.wsb, photos)"),
                "{why}"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(setup.work.join("photos").is_dir());
}

#[test]
fn test_a_work_folder_of_an_earlier_run_is_made_again() {
    let setup = Setup::new();
    fs::create_dir_all(setup.work.join("in").join("Chrome-bin")).unwrap();
    fs::create_dir(setup.work.join("out")).unwrap();
    fs::write(setup.work.join("out").join("events.txt"), "old").unwrap();
    fs::write(setup.work.join("portable-drives.wsb"), "<Configuration/>").unwrap();
    setup.prepare().unwrap();
    let mut names: Vec<String> = fs::read_dir(&setup.work)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["in", "out"]);
    assert_eq!(fs::read_dir(setup.work.join("out")).unwrap().count(), 0);
    assert!(setup.work.join("in").join("Chrome-bin").join("thoron.exe").is_file());
}

#[test]
fn test_a_missing_program_is_refused_before_anything_is_deleted() {
    let setup = Setup::new();
    fs::remove_file(setup.root().join("release").join("thoron-qa-portable.exe")).unwrap();
    fs::create_dir_all(setup.work.join("out")).unwrap();
    fs::write(setup.work.join("out").join("events.txt"), "old").unwrap();
    match prepare(&setup.parts()) {
        Err(Stop::Refused(why)) => assert!(
            why.contains("has no thoron-qa-portable.exe (cargo build --release -p thoron-qa-portable builds it)"),
            "{why}"
        ),
        other => panic!("{other:?}"),
    }
    assert!(setup.work.join("out").join("events.txt").is_file());
}

/// SandboxGuardTests: what the hooks were asked to do.
#[derive(Default)]
struct Seen {
    prepared: Cell<usize>,
    started: Cell<usize>,
    closed: Cell<usize>,
    refusals: Cell<usize>,
}

fn guarded(refusal: Option<&str>, prepared: Option<&str>, seen: &Seen) -> (u8, String, Option<String>) {
    let refusal = refusal.map(String::from);
    let refuse = || {
        seen.refusals.set(seen.refusals.get() + 1);
        refusal.clone()
    };
    let prepare = |_: &Parts| {
        seen.prepared.set(seen.prepared.get() + 1);
        match prepared {
            Some(why) => Err(Stop::Refused(why.into())),
            None => Ok(()),
        }
    };
    let start = |_: &Path| {
        seen.started.set(seen.started.get() + 1);
        Ok(())
    };
    let close = || seen.closed.set(seen.closed.get() + 1);
    let hooks = Hooks {
        sandbox_refusal: &refuse,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = main_with(&hooks, &args(), &mut out, &mut err);
    let temp = Temp::new("drive-guard");
    let ran = RefCell::new(None);
    if refusal.is_some() {
        let found = run(&hooks, temp.path(), 1.0).unwrap();
        *ran.borrow_mut() = found.get("error").map(thoron_qa::py::str);
    }
    (code, String::from_utf8(out).unwrap(), ran.into_inner())
}

#[test]
fn test_a_sandbox_that_already_runs_is_not_touched() {
    let seen = Seen::default();
    let already = "a Windows Sandbox already runs; only one can, and this check closes its own at the end";
    let (code, said, ran) = guarded(Some(already), None, &seen);
    assert_eq!(code, 2);
    assert!(ran.unwrap().contains("already runs"));
    assert_eq!(seen.prepared.get(), 0);
    assert_eq!(seen.started.get(), 0);
    assert_eq!(seen.closed.get(), 0);
    assert!(said
        .lines()
        .next()
        .unwrap()
        .starts_with("PORTABLE DRIVE CHECK: refused (a Windows Sandbox"));
}

#[test]
fn test_nothing_starts_without_windows_sandbox() {
    // whether a Sandbox already runs is asked only when Windows Sandbox is on: thoron-qa's sandbox_refusal()
    let seen = Seen::default();
    let (code, said, _) = guarded(Some("Windows Sandbox is not on"), None, &seen);
    assert_eq!(code, 2);
    assert_eq!(seen.prepared.get(), 0);
    assert_eq!(said, "PORTABLE DRIVE CHECK: refused (Windows Sandbox is not on)\n");
}

#[test]
fn test_a_refused_work_folder_ends_the_check() {
    let seen = Seen::default();
    let (code, said, _) = guarded(None, Some("--work w holds more"), &seen);
    assert_eq!(code, 2);
    assert_eq!(seen.started.get(), 0);
    assert_eq!(said, "PORTABLE DRIVE CHECK: refused (--work w holds more)\n");
}

#[test]
fn test_a_failed_event_is_named() {
    let logs = with_log(
        "events",
        "FAIL  protected: a browser ran on a profile it cannot write\nPORTABLE DRIVE EVENTS: FAILED",
    );
    assert_eq!(
        problems(&changed(json!({"events": "1"})), &logs),
        vec!["events: protected: a browser ran on a profile it cannot write"]
    );
}
