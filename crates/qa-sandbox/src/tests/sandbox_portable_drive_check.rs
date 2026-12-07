// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-portable-drive-check`: the parts of the check that run without Windows
//! Sandbox. The Python tests there of the drive events tool (the events refused outside the Sandbox, the disks,
//! the pull, the processes held) go with that tool, now `thoron-qa-portable
//! portable-drive-events`, which runs inside the Sandbox.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::sandbox_install_check::read_results;

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::sandbox_portable_drive_check::*;

fn passed() -> Map {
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

fn changed(change: Value) -> Map {
    merge(&[&passed(), &object(change)])
}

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
fn test_the_logon_never_reads_diskparts_words() {
    // diskpart's exit code and the file system Windows reports, never its output (in Windows' language)
    let (system, _) = logged_on(&FakeSystem::sandbox, |_| {});
    let found = results(&system);
    assert_eq!(found.get("exfat_disk"), Some(&Ps::from("0")));
    assert_eq!(found.get("exfat_fs"), Some(&Ps::from("exFAT")));
    assert!(system
        .done
        .borrow()
        .contains(&r"diskpart /s C:\dp-exfat.txt".to_string()));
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
        fs::write(root.join("release").join("thoron-qa-sandbox-inside.exe"), b"inside").unwrap();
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

    /// The Python test checked that Python was copied in; now the programs that run inside are.
    fn prepare(&self) -> Result<(), Stop> {
        prepare(&self.parts())?;
        let tools = self.work.join("in").join("tools");
        assert_eq!(fs::read(tools.join("thoron-qa-portable.exe")).unwrap(), b"program");
        assert_eq!(fs::read(tools.join("thoron-qa-sandbox-inside.exe")).unwrap(), b"inside");
        Ok(())
    }
}

#[test]
fn test_the_logon_stops_outside_the_sandbox_account() {
    // as the script's first line did: if ($env:USERNAME -ne 'WDAGUtilityAccount') { ...; exit 2 }
    let (system, code) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!(code, 2);
    assert!(system.done.borrow().is_empty());
    let setup = Setup::new();
    setup.prepare().unwrap();
    assert!(!setup.work.join("in").join("run.ps1").exists());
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
    fs::remove_file(setup.root().join("release").join("thoron-qa-sandbox-inside.exe")).unwrap();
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

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const PORTABLE: &str = r"C:\ThoronTest\in\tools\thoron-qa-portable.exe";
const RESULTS: &str = r"C:\ThoronTest\out\results.json";

/// A Sandbox in which diskpart makes both disks and every check passes; `change` changes it before the logon runs.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8) {
    let mut system = make();
    system.run_codes.push(("diskpart", 0));
    system.drives = vec![("U", "exFAT"), ("V", "FAT32")];
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    (system, code)
}

fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').unwrap().strip_suffix("\r\n").unwrap();
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    let ps = ps_of(&value);
    // the text ConvertTo-Json -Depth 5 writes for it
    assert_eq!(powershell::convert_to_json(&ps, 5), text);
    ps
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Null => Ps::Null,
        Value::Bool(b) => Ps::Bool(*b),
        n @ (Value::Int(_) | Value::Float(_)) => n.as_i64().map_or_else(|| Ps::Double(n.as_f64().unwrap()), Ps::Int),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        Value::List(items) => Ps::List(items.iter().map(ps_of).collect()),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
    }
}

fn check(command: &str, work: &str, log: &str) -> String {
    [
        format!(r"start {PORTABLE} {command} --chrome-bin C:\ThoronTest\in\Chrome-bin"),
        r"--launcher C:\ThoronTest\in\thoron_launcher.exe --updater C:\ThoronTest\in\thoron_update.exe".into(),
        format!(r"--work {work} -NoNewWindow > C:\ThoronTest\out\{log}.txt 2> C:\ThoronTest\out\{log}-err.txt"),
    ]
    .join(" ")
}

#[test]
fn test_the_logon_makes_each_disk_and_runs_the_checks_on_it() {
    let (system, code) = logged_on(&FakeSystem::sandbox, |_| {});
    assert_eq!(code, 0);
    let mut steps = Vec::new();
    for (index, (fs, letter)) in DRIVES.iter().enumerate() {
        steps.push(format!(r"write C:\dp-{fs}.txt"));
        steps.push(format!(r"diskpart /s C:\dp-{fs}.txt"));
        steps.push(format!("Set-Content {RESULTS}"));
        for (i, (name, command, _)) in CHECKS.iter().enumerate() {
            steps.push(check(command, &format!(r"{letter}:\{name}"), &format!("{name}-{fs}")));
            steps.push(format!("wait {} 2400000", index * 2 + i));
            steps.push(format!("Set-Content {RESULTS}"));
        }
    }
    steps.push(check("portable-drive-events", r"C:\events", "events"));
    steps.push("wait 4 2400000".into());
    steps.push(format!("Set-Content {RESULTS}"));
    steps.push(format!("Set-Content {RESULTS}"));
    steps.push("Stop-Computer -Force".into());
    assert_eq!(*system.done.borrow(), steps);

    let expected = Ps::ordered(
        [
            ("exfat_disk", "0"),
            ("exfat_fs", "exFAT"),
            ("exfat_letter", ""),
            ("portable_exfat", "0"),
            ("update_exfat", "0"),
            ("fat32_disk", "0"),
            ("fat32_fs", "FAT32"),
            ("fat32_letter", ""),
            ("portable_fat32", "0"),
            ("update_fat32", "0"),
            ("events", "0"),
        ]
        .map(|(k, v)| {
            (
                k,
                if k.ends_with("_letter") {
                    Ps::Bool(true)
                } else {
                    Ps::from(v)
                },
            )
        }),
    );
    let mut expected = expected;
    expected.set("done", Ps::Bool(true));
    assert_eq!(results(&system), expected);
    assert_eq!(
        system.text(r"C:\ThoronTest\out\trace.txt").unwrap(),
        "\u{feff}12:34:56 exfat disk on U: True, file system exFAT\r\n12:34:56 portable on exfat exit 0\r\n\
         12:34:56 update on exfat exit 0\r\n12:34:56 fat32 disk on V: True, file system FAT32\r\n\
         12:34:56 portable on fat32 exit 0\r\n12:34:56 update on fat32 exit 0\r\n12:34:56 events exit 0\r\n\
         12:34:56 done\r\n"
    );
    // diskpart's orders: ASCII, the script's own CRLF and Set-Content's after it
    assert_eq!(
        system.text(r"C:\dp-fat32.txt").unwrap(),
        "create vdisk file=C:\\usb-fat32.vhdx maximum=8000 type=expandable\r\nattach vdisk\r\n\
         create partition primary\r\nformat fs=fat32 quick label=THORONUSB\r\nassign letter=V\r\n\r\n"
    );
}

#[test]
fn test_the_check_reads_what_the_logon_writes() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |_| {});
    let found = results(&system);
    assert_eq!(found.get("exfat_letter"), Some(&Ps::Bool(true)));
    let work = Temp::new("drive-results");
    let path = work.path().join("results.json");
    fs::write(&path, system.files.borrow()[RESULTS].clone()).unwrap();
    let read = read_results(&path);
    assert_eq!(problems(&read, &logs()), Vec::<String>::new());
}

#[test]
fn test_a_disk_not_made_and_a_check_that_does_not_end() {
    // no V: at all: DriveFormat gave $null, Test-Path $false, and the checks still ran on it
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.drives = vec![("U", "exFAT")];
        s.hanging.push(PORTABLE.to_string());
    });
    let found = results(&system);
    assert_eq!(found.get("fat32_fs"), Some(&Ps::Null));
    assert_eq!(found.get("fat32_letter"), Some(&Ps::Bool(false)));
    for key in ["portable_exfat", "update_fat32", "events"] {
        assert_eq!(found.get(key), Some(&Ps::from("timeout")), "{key}");
    }
    assert!(system.done.borrow().contains(&"kill 0".to_string()));
    let work = Temp::new("drive-none");
    let path = work.path().join("results.json");
    fs::write(&path, system.files.borrow()[RESULTS].clone()).unwrap();
    let found = problems(&read_results(&path), &logs());
    assert!(found.contains(&"fat32: the virtual disk was not made on V: (diskpart '0', file system none)".to_string()));
}

#[test]
fn test_a_step_that_threw_ends_the_logon_with_its_message() {
    // diskpart not there: PowerShell's "not recognized" was thrown before any result
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting.push("diskpart".into()));
    let found = results(&system);
    let missing = std::io::Error::from_raw_os_error(2);
    let error = crate::logon::not_run("diskpart", &missing);
    assert_eq!(
        found,
        Ps::ordered([("error", Ps::Str(error)), ("done", Ps::Bool(true))])
    );

    // the checks' program not there: Start-Process threw after the first disk was made
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting.push(PORTABLE.into()));
    let found = results(&system);
    assert_eq!(found.get("exfat_fs"), Some(&Ps::from("exFAT")));
    assert!(found.get("portable_exfat").is_none());
    assert_eq!(found.get("error"), Some(&Ps::Str(crate::logon::start_failed(&missing))));
    assert_eq!(system.done.borrow().last().unwrap(), "Stop-Computer -Force");
}
