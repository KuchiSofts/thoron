// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The installer check's steps inside the Sandbox (`install-logon`), run on the fake Sandbox: what they do, in the
//! script's order, and findings the check on the PC passes or fails as it did the script's.

use thoron_common::pyjson::{Map, Value};
use thoron_qa::sandbox_install_check::{delta_problems, problems, update_problems, Problems, FILE_TYPES};

use super::fake_system::{FakeSystem, SID};
use crate::install_logon::*;
use crate::logon::{self, System};

const INSTALLER: &str = r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe";
const NEWER: &str = r"C:\ThoronTest\in\update\thoron_AVX2_mini_installer.exe";
const OLD: &str = "158.0.8127.3010";
const NEW: &str = "158.0.8127.6500";
const UNINSTALL_KEY: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn temp(s: &FakeSystem) -> String {
    s.env("TEMP")
}

fn app(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\Application", s.env("LOCALAPPDATA"))
}

fn data(s: &FakeSystem) -> String {
    format!(r"{}\Thoron\User Data", s.env("LOCALAPPDATA"))
}

fn task_name() -> String {
    format!("{TASK}{SID}")
}

/// The task as `schtasks /Query /XML` prints it, running a version's ThoronSetup.
fn task_xml(app: &str, version: &str, enabled: bool) -> Vec<u8> {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<Task>\r\n  <Principals><Principal id=\"Author\">\
         <LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>\r\n  \
         <Settings><StartWhenAvailable>true</StartWhenAvailable><Enabled>{enabled}</Enabled></Settings>\r\n  \
         <Actions Context=\"Author\"><Exec><Command>{app}\\{version}\\ThoronSetup.exe</Command>\
         <Arguments>--scheduled --variant=win-x64-avx2</Arguments></Exec></Actions>\r\n</Task>\r\n"
    )
    .into_bytes()
}

/// What the installer registers for the file types with an icon of their own (B.5), under HKCU: or HKLM:. A
/// per-user install's ProgIDs carry the user's suffix.
fn register_file_types(s: &FakeSystem, root: &str, app: &str) {
    let suffix = if root == "HKCU:" {
        ".ABCDEFGHIJKLMNOPQRSTUVWXYZ"
    } else {
        ""
    };
    for (extension, prog_id, index) in FILE_TYPES {
        let prog_id = format!("{prog_id}{suffix}");
        s.texts.borrow_mut().push((
            format!(r"{root}\Software\Classes\{prog_id}\DefaultIcon"),
            String::new(),
            format!(r"{app}\thoron.exe,{index}"),
        ));
        s.registry.borrow_mut().insert(
            format!(r"{root}\Software\Classes\{extension}\OpenWithProgids"),
            vec![(prog_id, 0)],
        );
    }
}

/// What the installer leaves: the program, a version folder with setup.exe, its entry, the task and the file
/// types.
fn install(s: &FakeSystem, version: &str) {
    let app = app(s);
    register_file_types(s, "HKCU:", &app);
    s.put(&format!(r"{app}\thoron.exe"), b"MZ");
    s.put(&format!(r"{app}\{version}\Installer\setup.exe"), b"MZ");
    s.put(&format!(r"{app}\{version}\ThoronSetup.exe"), b"MZ");
    let key = format!(r"{UNINSTALL_KEY}\Thoron");
    let mut texts = s.texts.borrow_mut();
    texts.push((key.clone(), "DisplayName".into(), "Thoron".into()));
    texts.push((key, "DisplayVersion".into(), "0.1.1".into()));
    s.tasks.borrow_mut().push(task_name());
}

/// What the uninstaller takes away: the program, its entry, the task and the file types (the profile stays).
fn uninstall(s: &FakeSystem) {
    let app = format!(r"{}\", app(s));
    s.files.borrow_mut().retain(|path, _| !path.starts_with(&app));
    s.texts.borrow_mut().clear();
    s.registry
        .borrow_mut()
        .retain(|key, _| !key.ends_with("OpenWithProgids"));
    s.tasks.borrow_mut().clear();
}

/// A Sandbox where a per-user install works. Its starts, by number: 0 the installer, 1 schtasks /Query, 2 schtasks
/// /Run, 3 the task's state, 4 ThoronSetup --scheduled, 5 the installer again, 6 schtasks /Query, 7 Thoron, 8 the
/// uninstaller, 9 schtasks /Query.
fn installed() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.put(INSTALLER, b"MZ installer");
    s.put(&format!(r"{}\thoron_installer.log", temp(&s)), b"log");
    s.window_starts = vec![r"\thoron.exe"];
    let app = app(&s);
    let state = "\"PC\",\"\\ThoronUpdateTaskUser\",\"N/A\",\"Queued\",\"Interactive only\",\"11/30/1999 12:00:00 AM\",\
                 \"267011\",\"KuchiSofts\"\r\n";
    s.printed = vec![("/XML", task_xml(&app, OLD, true)), ("CSV", state.as_bytes().to_vec())];
    s.printed_by_start = vec![(6, task_xml(&app, OLD, false), Vec::new())];
    s.exit_by_start = vec![(4, 4), (8, 19), (9, 1)];
    s.task_info = Some((267011, "11/30/1999 00:00:00"));
    let local_state = format!(r"{}\Local State", data(&s));
    s.on_start = vec![
        (0, Box::new(|s: &FakeSystem| install(s, OLD))),
        (7, Box::new(move |s: &FakeSystem| s.put(&local_state, b"{}"))),
        (8, Box::new(uninstall)),
    ];
    s
}

fn results_text(s: &FakeSystem) -> String {
    s.text(r"C:\ThoronTest\out\results.json")
        .unwrap()
        .trim_start_matches('\u{feff}')
        .to_string()
}

fn results(s: &FakeSystem) -> Map {
    thoron_common::pyjson::loads(&results_text(s))
        .unwrap()
        .try_object()
        .unwrap_or_else(|other| panic!("{other:?}"))
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, issues)| issues.len()).sum()
}

fn trace(s: &FakeSystem) -> Vec<String> {
    s.text(r"C:\ThoronTest\out\trace.txt")
        .unwrap_or_default()
        .trim_start_matches('\u{feff}')
        .lines()
        .map(|line| line.trim_start_matches("12:34:56 ").to_string())
        .collect()
}

fn starts(s: &FakeSystem) -> Vec<String> {
    s.done
        .borrow()
        .iter()
        .filter(|line| line.starts_with("start "))
        .cloned()
        .collect()
}

fn run(s: &FakeSystem) -> u8 {
    let mut out = Vec::new();
    logon(s, &mut out)
}

#[test]
fn test_a_prog_id_counts_alone_or_with_a_user_s_suffix() {
    assert!(is_prog_id("ThoronSVG", "ThoronSVG"));
    assert!(is_prog_id("thoronsvg.ABC", "ThoronSVG"));
    assert!(!is_prog_id("ThoronSVG.", "ThoronSVG"));
    assert!(!is_prog_id("ThoronSVGX", "ThoronSVG"));
    assert!(!is_prog_id("ThoronSV", "ThoronSVG"));
    assert!(!is_prog_id("ThoronHTM.ABC", "ThoronSVG"));
}

#[test]
fn test_an_install_that_works_passes_the_check() {
    let s = installed();
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    assert_eq!(found["install_exit"], 0);
    assert_eq!(found["version_folders"], thoron_common::py_json!([OLD]));
    assert_eq!(found["entry_name"], "Thoron");
    assert_eq!(found["entry_version"], "0.1.1");
    assert_eq!(found["task"]["Arguments"], "--scheduled --variant=win-x64-avx2");
    assert_eq!(found["task_run"]["status"], "Queued");
    assert_eq!(found["task_run"]["last_result"], "267011");
    assert_eq!(found["task_run"]["last_task_result"], 267011);
    assert_eq!(found["task_run"]["last_run"], "11/30/1999 00:00:00");
    assert_eq!(found["task_direct"], 4);
    assert_eq!(found["task_switched_off"], 0);
    assert_eq!(found["task_again"]["Enabled"], "false");
    assert_eq!(found["uninstall_exit"], 19);
    assert_eq!(found["task_after"], false);
    assert_eq!(found["done"], true);
    // the findings in the script's order
    let text = results_text(&s);
    let keys = [
        "system_level",
        "reached",
        "install_exit",
        "program",
        "version_folders",
        "entry",
        "entry_name",
        "entry_version",
        "task",
        "task_run",
        "task_direct",
        "task_switched_off",
        "task_install_again",
        "task_again",
        "started",
        "window",
        "closed_by_itself",
        "profile",
        "setup_found",
        "uninstall_exit",
        "program_after",
        "entry_after",
        "profile_after",
        "local_state_after",
        "snapshots_after",
        "task_after",
        "temp_listing",
        "done",
    ];
    let at: Vec<usize> = keys
        .iter()
        .map(|key| {
            text.find(&format!("\"{key}\":"))
                .unwrap_or_else(|| panic!("{key}: {text}"))
        })
        .collect();
    assert!(at.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    assert_eq!(found["reached"], "uninstall");
}

#[test]
fn test_the_steps_are_saved_and_traced_as_they_are_reached() {
    let s = installed();
    run(&s);
    let steps: Vec<String> = trace(&s)
        .into_iter()
        .filter(|line| line.starts_with("step: "))
        .collect();
    assert_eq!(
        steps,
        [
            "step: install",
            "step: task",
            "step: task: switched off, installed again",
            "step: start",
            "step: close",
            "step: uninstall"
        ]
    );
    let lines = trace(&s);
    let copy = format!(r"{}\install-thoron_AVX2_mini_installer.exe", temp(&s));
    assert_eq!(lines[1], "copy thoron_AVX2_mini_installer.exe to the Sandbox's disk");
    assert_eq!(
        lines[2],
        format!("run {copy} --silent --do-not-launch-chrome --verbose-logging")
    );
    assert_eq!(lines[3], "ended with 0");
    assert!(lines.contains(&"task: query (install)".to_string()));
    assert!(lines.contains(&"task: Queued, last result 267011, 267011".to_string()));
    // the findings are written before each step and once more at the end
    let saves = s
        .done
        .borrow()
        .iter()
        .filter(|line| line.contains("results.json"))
        .count();
    assert!(saves >= 7, "{saves}");
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");
}

#[test]
fn test_the_installer_runs_silently_from_the_sandbox_disk_and_the_task_is_only_read_and_started() {
    let s = installed();
    run(&s);
    let starts = starts(&s);
    let temp = temp(&s);
    let app = app(&s);
    let name = task_name();
    assert!(s.done.borrow().contains(&format!(
        r"copy {INSTALLER} {temp}\install-thoron_AVX2_mini_installer.exe"
    )));
    let expected = [
        format!(
            r"start {temp}\install-thoron_AVX2_mini_installer.exe --silent --do-not-launch-chrome --verbose-logging"
        ),
        format!(
            r"start schtasks.exe /Query /TN {name} /XML -NoNewWindow > C:\ThoronTest\out\schtasks-install.txt 2> C:\ThoronTest\out\schtasks-install-error.txt"
        ),
        format!(
            r"start schtasks.exe /Run /TN {name} -NoNewWindow > C:\ThoronTest\out\schtasks-run.txt 2> C:\ThoronTest\out\schtasks-run-error.txt"
        ),
        format!(
            r"start schtasks.exe /Query /TN {name} /V /FO CSV /NH -NoNewWindow > C:\ThoronTest\out\schtasks-state.txt 2> C:\ThoronTest\out\schtasks-state-error.txt"
        ),
        format!(r"start {app}\{OLD}\ThoronSetup.exe --scheduled --variant=win-x64-avx2"),
        format!(
            r"start {temp}\install-thoron_AVX2_mini_installer.exe --silent --do-not-launch-chrome --verbose-logging"
        ),
        format!(
            r"start schtasks.exe /Query /TN {name} /XML -NoNewWindow > C:\ThoronTest\out\schtasks-again.txt 2> C:\ThoronTest\out\schtasks-again-error.txt"
        ),
        format!(r"start {app}\thoron.exe --no-first-run about:blank"),
        format!(r"start {app}\{OLD}\Installer\setup.exe --uninstall --force-uninstall --verbose-logging"),
        format!(
            r"start schtasks.exe /Query /TN {name} /XML -NoNewWindow > C:\ThoronTest\out\schtasks-uninstall.txt 2> C:\ThoronTest\out\schtasks-uninstall-error.txt"
        ),
    ];
    assert_eq!(starts, expected);
    // a person switches the task off; nothing here registers or deletes one
    assert!(s
        .done
        .borrow()
        .contains(&format!(r"switch off {name} C:\Windows\System32\where.exe")));
    assert!(!starts
        .iter()
        .any(|line| line.contains("/Create") || line.contains("/Delete")));
    assert!(!starts
        .iter()
        .any(|line| line.contains("--headless") || line.contains("--delete-profile")));
    // the profile marked so the uninstall can be seen to keep it
    let marker = format!(r"{}\Default\sandbox-marker.txt", data(&s));
    assert_eq!(s.files.borrow()[&marker], b"kept\r\n");
    // and a snapshot next to it, which the uninstall without --delete-profile keeps (ROADMAP S.27)
    let snapshot = format!(
        r"{}\Thoron\Snapshots\sandbox-check\snapshot.json",
        s.env("LOCALAPPDATA")
    );
    assert_eq!(s.files.borrow()[&snapshot], b"{}\r\n");
    assert_eq!(results(&s)["snapshots_after"], true);
    // the installer's log and what TEMP holds
    assert_eq!(
        s.text(r"C:\ThoronTest\out\log-thoron_installer.log").as_deref(),
        Some("log")
    );
    let found = results(&s);
    let listing = found["temp_listing"].as_array().unwrap();
    assert!(listing.contains(&Value::from("thoron_installer.log 3")), "{listing:?}");
    assert!(
        listing.contains(&Value::from("install-thoron_AVX2_mini_installer.exe 12")),
        "{listing:?}"
    );
}

#[test]
fn test_an_install_for_every_user_runs_with_system_level_and_has_no_task() {
    let mut s = installed();
    s.env.push(("ProgramFiles", r"C:\Program Files".into()));
    s.put(r"C:\ThoronTest\in\system-level", b"");
    let app = r"C:\Program Files\Thoron\Application";
    let key = r"HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Thoron";
    let local_state = format!(r"{}\Local State", data(&s));
    s.printed_by_start = Vec::new();
    s.exit_by_start = vec![(1, 1), (3, 19), (4, 1)];
    s.on_start = vec![
        (
            0,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{app}\thoron.exe"), b"MZ");
                s.put(&format!(r"{app}\{OLD}\Installer\setup.exe"), b"MZ");
                register_file_types(s, "HKLM:", app);
                s.texts
                    .borrow_mut()
                    .push((key.into(), "DisplayName".into(), "Thoron".into()));
            }),
        ),
        (2, Box::new(move |s: &FakeSystem| s.put(&local_state, b"{}"))),
        (
            3,
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().retain(|path, _| !path.starts_with(app));
                s.texts.borrow_mut().clear();
                s.registry
                    .borrow_mut()
                    .retain(|key, _| !key.ends_with("OpenWithProgids"));
            }),
        ),
    ];
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(found["system_level"], true);
    assert_eq!(found["entry"], true);
    assert_eq!(found["task"]["found"], false);
    assert!(!found.contains_key("task_run"));
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    let starts = starts(&s);
    let temp = temp(&s);
    assert_eq!(
        starts[0],
        format!(
            r"start {temp}\install-thoron_AVX2_mini_installer.exe --silent --do-not-launch-chrome --verbose-logging --system-level"
        )
    );
    assert_eq!(
        starts[3],
        format!(
            r"start {app}\{OLD}\Installer\setup.exe --uninstall --force-uninstall --verbose-logging --system-level"
        )
    );
}

#[test]
fn test_an_update_over_the_running_browser_is_followed_and_passes() {
    let mut s = installed();
    s.put(NEWER, b"MZ newer");
    let app = app(&s);
    s.modules = std::cell::RefCell::new(vec![
        format!(r"{app}\thoron.exe"),
        format!(r"{app}\{OLD}\thoron_elf.dll"),
    ]);
    let status = b"\r\nHKEY_CURRENT_USER\\Software\\Thoron\r\n    InstallerError    REG_DWORD    0x1e\r\n\r\n".to_vec();
    s.printed.push(("/reg:64", status));
    // starts after Thoron's first one (7): 8 Thoron, 9 the newer installer, 10 reg.exe, 11 Thoron again, 12
    // schtasks /Query, 13 the uninstaller, 14 schtasks /Query
    s.printed_by_start.push((12, task_xml(&app, NEW, false), Vec::new()));
    s.exit_by_start = vec![(4, 4), (13, 19), (14, 1)];
    let local_state = format!(r"{}\Local State", data(&s));
    let (newer, restarted) = (app.clone(), app.clone());
    s.on_start = vec![
        (0, Box::new(|s: &FakeSystem| install(s, OLD))),
        (7, Box::new(move |s: &FakeSystem| s.put(&local_state, b"{}"))),
        (
            9,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{newer}\{NEW}\Installer\setup.exe"), b"MZ");
                s.put(&format!(r"{newer}\new_thoron.exe"), b"MZ");
            }),
        ),
        (
            11,
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().remove(&format!(r"{restarted}\new_thoron.exe"));
                *s.modules.borrow_mut() = vec![format!(r"{restarted}\{NEW}\thoron_elf.dll")];
            }),
        ),
        (13, Box::new(uninstall)),
    ];
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(update_problems(&found), Vec::<String>::new(), "{found:?}");
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    assert_eq!(found["update_from"], OLD);
    assert_eq!(found["update_to"], NEW);
    assert_eq!(found["update_status"], 30);
    assert_eq!(found["update_browser_before"], 1);
    assert_eq!(found["update_browser_after"], 1);
    assert_eq!(found["update_exit_type"], Value::Null);
    assert_eq!(found["update_new_exe_while_running"], true);
    assert_eq!(
        found["update_folders_while_running"],
        thoron_common::py_json!([OLD, NEW])
    );
    assert_eq!(found["update_new_exe_after"], false);
    let lines = trace(&s);
    assert!(lines.contains(&r"status: reg query HKCU\Software\Thoron /reg:64".to_string()));
    assert!(lines.contains(&"status: InstallerError    REG_DWORD    0x1e".to_string()));
    assert!(!lines.iter().any(|line| line.contains("/reg:32")));
    let steps: Vec<&String> = lines.iter().filter(|line| line.starts_with("step: update")).collect();
    assert_eq!(steps.len(), 5, "{steps:?}");
    let reg = format!(
        r"start reg.exe query HKCU\Software\Thoron /s /v InstallerError /reg:64 -NoNewWindow > {}\statusreg64.txt",
        temp(&s)
    );
    assert!(starts(&s).contains(&reg));
}

/// ROADMAP P3.54: Windows refuses the update the task the first install made with administrator rights, so the
/// update makes one of its own, which is off as the first was, and runs once it is switched on.
#[test]
fn test_an_update_without_administrator_rights_makes_a_task_of_its_own() {
    let mut s = installed();
    s.put(NEWER, b"MZ newer");
    s.put(r"C:\ThoronTest\in\update-without-admin", b"");
    let app = app(&s);
    s.modules = std::cell::RefCell::new(vec![format!(r"{app}\{OLD}\thoron_elf.dll")]);
    let status = b"\r\n    InstallerError    REG_DWORD    0x1e\r\n".to_vec();
    s.printed.push(("/reg:64", status));
    // starts after Thoron's first one (7): 8 Thoron, 9 the newer installer, 10 reg.exe, 11 Thoron again, 12 and 13
    // schtasks /Query of the two tasks, 14 /Change (on), 15 /Run, 16 the state, 17 the own task's program, 18 /Change
    // (off), 19 the installer and 20 /Query of the own task, 21 the installer with administrator rights and 22 and
    // 23 /Query of both, 24 the installer without them and 25 and 26 /Query of both, 27 the uninstaller, 28 and 29
    // /Query of both
    for start in [13, 20, 22, 25] {
        s.printed_by_start.push((start, task_xml(&app, NEW, false), Vec::new()));
    }
    s.exit_by_start = vec![(4, 4), (17, 4), (23, 1), (26, 1), (27, 19), (28, 1), (29, 1)];
    let local_state = format!(r"{}\Local State", data(&s));
    let log = format!(r"{}\Thoron\Update\update.log", s.env("LOCALAPPDATA"));
    let (newer, restarted) = (app.clone(), app.clone());
    s.on_start = vec![
        (0, Box::new(|s: &FakeSystem| install(s, OLD))),
        (7, Box::new(move |s: &FakeSystem| s.put(&local_state, b"{}"))),
        (
            9,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{newer}\{NEW}\Installer\setup.exe"), b"MZ");
                s.put(&format!(r"{newer}\new_thoron.exe"), b"MZ");
                s.put(
                    &log,
                    b"20261226T000000Z look_started asked=yes\n\
                      20261226T000001Z daily_task state=second_name code=80070005\n\
                      20261226T000101Z daily_task state=second_name code=80070005\n",
                );
            }),
        ),
        (
            11,
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().remove(&format!(r"{restarted}\new_thoron.exe"));
                *s.modules.borrow_mut() = vec![format!(r"{restarted}\{NEW}\thoron_elf.dll")];
            }),
        ),
        (27, Box::new(uninstall)),
    ];
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    let starts = starts(&s);
    let own = format!("{}-own", task_name());
    assert_eq!(
        starts[9],
        format!(
            r"start C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe without-admin {}\update-thoron_AVX2_mini_installer.exe --silent --do-not-launch-chrome --verbose-logging",
            temp(&s)
        )
    );
    // the updates of a person and their uninstall go without the Sandbox's rights, every other install with them
    let without: Vec<usize> = (0..starts.len())
        .filter(|&i| starts[i].contains(" without-admin "))
        .collect();
    assert_eq!(without, [9, 19, 24, 27]);
    assert!(starts[27].contains(r"\setup.exe --uninstall"));
    assert!(starts[21].contains(r"\update-thoron_AVX2_mini_installer.exe --silent"));
    assert!(starts[14].starts_with(&format!("start schtasks.exe /Change /TN {own} /ENABLE")));
    assert!(starts[15].starts_with(&format!("start schtasks.exe /Run /TN {own} ")));
    assert!(starts[17].contains(&format!(r"\{NEW}\ThoronSetup.exe --scheduled")));
    assert!(starts[18].starts_with(&format!("start schtasks.exe /Change /TN {own} /DISABLE")));
    for query in [13, 20, 23, 26, 29] {
        assert!(
            starts[query].starts_with(&format!("start schtasks.exe /Query /TN {own} /XML")),
            "{query}"
        );
    }
    assert_eq!(found["task_after"], false);
}

#[test]
fn test_an_installed_delta_is_applied_with_the_updater() {
    let mut s = installed();
    s.put(
        r"C:\ThoronTest\in\delta\158.0.8127.3010-158.0.8127.6500.delta",
        b"delta",
    );
    s.put(r"C:\ThoronTest\in\delta\thoron_update.exe", b"MZ");
    s.put(r"C:\ThoronTest\in\delta\to.txt", format!("{NEW}\r\n").as_bytes());
    let app = app(&s);
    // starts after Thoron's first one (7): 8 the updater, 9 Thoron, 10 schtasks /Query, 11 the uninstaller, 12
    // schtasks /Query
    s.printed_by_start.push((10, task_xml(&app, NEW, false), Vec::new()));
    s.exit_by_start = vec![(4, 4), (11, 19), (12, 1)];
    let local_state = format!(r"{}\Local State", data(&s));
    let made = app.clone();
    s.on_start = vec![
        (0, Box::new(|s: &FakeSystem| install(s, OLD))),
        (7, Box::new(move |s: &FakeSystem| s.put(&local_state, b"{}"))),
        (
            8,
            Box::new(move |s: &FakeSystem| {
                s.put(&format!(r"{made}\{NEW}\Installer\setup.exe"), b"MZ");
                *s.modules.borrow_mut() = vec![format!(r"{made}\{NEW}\chrome.dll")];
            }),
        ),
        (11, Box::new(uninstall)),
    ];
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(delta_problems(&found), Vec::<String>::new(), "{found:?}");
    assert_eq!(count(&problems(&found)), 0, "{found:?}");
    let temp = temp(&s);
    let updater = format!(
        r"start {temp}\thoron_update.exe --root={app} --apply-installed-delta={temp}\158.0.8127.3010-158.0.8127.6500.delta --from={OLD} --version={NEW}"
    );
    assert!(starts(&s).contains(&updater), "{:?}", starts(&s));
    assert_eq!(found["delta_from"], OLD);
    assert_eq!(found["delta_to"], NEW);
    assert_eq!(found["delta_runs"], NEW);
    assert_eq!(found["delta_staging_left"], false);
}

#[test]
fn test_a_step_that_throws_ends_the_steps_but_the_findings_are_still_saved() {
    let s = FakeSystem::sandbox();
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(found["error"], logon::NULL_PATH);
    assert_eq!(found["reached"], "install");
    assert_eq!(found["done"], true);
    assert!(found.contains_key("temp_listing"));
    assert!(problems(&found)[0].1[0].starts_with("the script stopped: Cannot bind argument"));
    assert_eq!(s.done.borrow().last().unwrap(), "Stop-Computer -Force");
}

#[test]
fn test_an_installer_that_hangs_is_stopped_after_its_time() {
    let mut s = installed();
    let copy = format!(r"{}\install-thoron_AVX2_mini_installer.exe", temp(&s));
    s.hanging = vec![copy];
    s.command_lines
        .borrow_mut()
        .push(("installer.exe", 77, "installer.exe --silent".into()));
    assert_eq!(run(&s), 0);
    let found = results(&s);
    assert_eq!(found["install_exit"], "timeout");
    let lines = trace(&s);
    assert!(lines.contains(&"still running: 77 installer.exe installer.exe --silent".to_string()));
    assert!(lines.contains(&"stopped after 300 s: 77 installer.exe installer.exe --silent".to_string()));
    assert!(s.done.borrow().contains(&"kill 0".to_string()));
    assert!(problems(&found)[0]
        .1
        .contains(&"the installer ended with timeout".to_string()));
}

#[test]
fn test_a_task_that_cannot_be_switched_off_says_why() {
    let mut s = installed();
    s.switch_error = Some("Access is denied.".into());
    run(&s);
    let found = results(&s);
    assert_eq!(found["task_switched_off"], "Access is denied.");
    let found = problems(&found);
    let task = found.iter().find(|(step, _)| step == "task").unwrap();
    assert!(task.1[0].contains("could not switch the task off"), "{task:?}");
}

/// An uninstall without "Also delete browsing data" that takes the profile snapshots is found (ROADMAP S.27).
#[test]
fn test_an_uninstall_that_takes_the_snapshots_is_found() {
    let mut s = installed();
    s.on_start.retain(|(at, _)| *at != 8);
    s.on_start.push((
        8,
        Box::new(|s: &FakeSystem| {
            uninstall(s);
            let snapshots = format!(r"{}\Thoron\Snapshots\", s.env("LOCALAPPDATA"));
            s.files.borrow_mut().retain(|path, _| !path.starts_with(&snapshots));
        }),
    ));
    run(&s);
    let found = results(&s);
    assert_eq!(found["snapshots_after"], false);
    assert_eq!(found["profile_after"], true);
    let found = problems(&found);
    let step = found.iter().find(|(step, _)| step == "uninstall").unwrap();
    assert_eq!(step.1.len(), 1, "{step:?}");
    assert!(step.1[0].contains("snapshots were not kept"), "{step:?}");
}

#[test]
fn test_outside_the_sandbox_nothing_is_done() {
    let s = FakeSystem::elsewhere();
    let mut out = Vec::new();
    assert_eq!(logon(&s, &mut out), 2);
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
    assert!(s.done.borrow().is_empty());
}

#[test]
fn test_the_scripts_patterns() {
    assert!(version_name(OLD));
    assert!(version_name("1.2.3.4\n"));
    assert!(!version_name("1.2.3"));
    assert!(!version_name("1.2.3.4.5"));
    assert!(!version_name("Installer"));
    assert_eq!(
        module_version(r"C:\x\thoron\application\158.0.1.2\chrome.dll").as_deref(),
        Some("158.0.1.2")
    );
    assert_eq!(module_version(r"C:\x\Application\thoron.exe"), None);
    assert_eq!(
        module_version(r"C:\Application\x\Application\1.2.3.4\a.dll").as_deref(),
        Some("1.2.3.4")
    );
    assert_eq!(
        xml_field("<a><command>x y</command><Command>z</Command>", "Command").as_deref(),
        Some("x y")
    );
    assert_eq!(
        xml_field("<Enabled>true</Disabled><Enabled>false</Enabled>", "Enabled").as_deref(),
        Some("false")
    );
    assert_eq!(xml_field("<Enabled/>", "Enabled"), None);
    assert_eq!(
        status_digits("    InstallerError    REG_DWORD    0x1E").as_deref(),
        Some("1E")
    );
    assert_eq!(status_digits("installererror\treg_dword 0X7").as_deref(), Some("7"));
    assert_eq!(status_digits("    InstallerError    REG_SZ    0x1"), None);
    assert_eq!(convert_hex("1e"), Ok(30));
    assert_eq!(convert_hex("ffffffff"), Ok(-1));
    assert_eq!(convert_hex("000000001"), Ok(1));
    assert_eq!(
        convert_hex("100000000").unwrap_err(),
        "Exception calling \"ToInt32\" with \"2\" argument(s): \"Value was either too large or too small for a UInt32.\""
    );
    assert_eq!(
        csv_fields("\"a\",\"b\",\"c\"\r\n"),
        vec!["a".to_string(), "b".into(), "c".into()]
    );
    assert_eq!(csv_fields(""), vec![String::new()]);
}

#[test]
fn test_the_logon_command_is_the_one_the_check_writes() {
    assert_eq!(
        logon::logon_command(LOGON),
        r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe install-logon"
    );
    assert!(thoron_qa::sandbox_install_check::install_wsb(std::path::Path::new("w"))
        .contains(&format!("<Command>{}</Command>", logon::logon_command(LOGON))));
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
}
