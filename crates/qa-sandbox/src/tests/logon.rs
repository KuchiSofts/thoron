// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the logon commands share: the configuration that starts the program inside where PowerShell ran run.ps1,
//! the refusal outside the Sandbox, the system's steps as PowerShell's cmdlets took them, and PowerShell's own
//! conversions.

use std::cmp::Ordering;
use std::fs;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::logon::{self, Start, System};

#[test]
fn test_the_configuration_starts_the_program_inside_in_place_of_powershell() {
    let wsb = thoron_qa::sandbox_install_check::wsb(std::path::Path::new(r"C:\work"));
    assert!(wsb.contains(&format!("<Command>{}</Command>", logon::powershell_logon())));
    let ours = logon::with_logon(&wsb, "a-logon");
    assert_eq!(
        ours,
        wsb.replace(
            r"powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\ThoronTest\in\run.ps1",
            r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe a-logon"
        )
    );
    assert_eq!(
        logon::inside_path(&["out", "inside.txt"]),
        r"C:\ThoronTest\out\inside.txt"
    );
}

#[test]
fn test_only_the_sandbox_account_goes_on() {
    let who = |user: &str| FakeSystem {
        user: user.into(),
        ..FakeSystem::sandbox()
    };
    // PowerShell's -ne compares without case
    for user in ["WDAGUtilityAccount", "wdagutilityaccount"] {
        let mut out = Vec::new();
        assert_eq!(logon::outside_sandbox(&who(user), &mut out), None);
        assert!(out.is_empty());
    }
    for user in ["someone", ""] {
        let mut out = Vec::new();
        let system = who(user);
        assert_eq!(logon::outside_sandbox(&system, &mut out), Some(2));
        assert_eq!(out, b"only inside Windows Sandbox\n");
        assert!(system.done.borrow().is_empty());
    }
}

#[test]
fn test_a_program_run_keeps_all_it_writes_in_its_log() {
    let temp = Temp::new("logon-log");
    let log = temp.path().join("inside.txt");
    fs::write(&log, "an older run\n").unwrap();
    let log_text = log.to_string_lossy().into_owned();
    let (program, args): (&str, &[&str]) = if cfg!(windows) {
        ("cmd.exe", &["/d", "/c", "echo out& 1>&2 echo err& exit 3"])
    } else {
        ("sh", &["-c", "echo out; echo err 1>&2; exit 3"])
    };
    assert_eq!(logon::Real::default().run_logged(program, args, &log_text).unwrap(), 3);
    let text = fs::read_to_string(&log).unwrap().replace("\r\n", "\n");
    // *> replaced the file; stdout and stderr in the order they came
    assert_eq!(text, "out\nerr\n");

    // a program that cannot start: the error is in the log, as PowerShell wrote it there and went on
    let missing = temp.path().join("missing.exe").to_string_lossy().into_owned();
    assert!(logon::Real::default().run_logged(&missing, &[], &log_text).is_err());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.starts_with(&format!("{missing} : ")), "{text}");
}

#[test]
fn test_numbers_convert_as_powershell_5_converts_them() {
    // each as [int]'<text>' came out in Windows PowerShell 5.1
    for (text, value) in [
        ("", 0),
        ("240", 240),
        ("30\r\n", 30),
        (" 7 ", 7),
        ("+5", 5),
        ("-5", -5),
        ("2.5", 2),
        ("3.5", 4),
        (".5", 0),
        ("-0.5", 0),
        ("1e3", 1000),
        ("1.5e9", 1_500_000_000),
        ("1,000", 1000),
        ("0x10", 16),
        ("0x7FFFFFFF", i32::MAX),
        ("0xFFFFFFFF", -1),
    ] {
        assert_eq!(logon::to_int(text), Ok(value), "{text:?}");
    }
    let error = |text: &str, why: &str| {
        Err(format!(
            "Cannot convert value \"{text}\" to type \"System.Int32\". Error: \"{why}\""
        ))
    };
    assert_eq!(
        logon::to_int("x"),
        error("x", "Input string was not in a correct format.")
    );
    assert_eq!(
        logon::to_int("  "),
        error("  ", "Index was outside the bounds of the array.")
    );
    assert_eq!(
        logon::to_int("2147483648"),
        error("2147483648", "Value was either too large or too small for an Int32.")
    );
    assert_eq!(
        logon::to_int("NaN"),
        error("NaN", "Input string was not in a correct format.")
    );
}

#[test]
fn test_names_sort_as_get_member_sorts_them() {
    // the order Get-Member gave these registry value names in Windows PowerShell 5.1
    let mut names = [
        "zeta",
        "Alpha",
        "beta_2",
        "Beta1",
        "MetricsReportingEnabled",
        "_under",
        "a-b",
        "A_c",
    ];
    names.sort_by(|a, b| logon::ordinal_ignore_case(a, b));
    assert_eq!(
        names,
        [
            "a-b",
            "Alpha",
            "A_c",
            "Beta1",
            "beta_2",
            "MetricsReportingEnabled",
            "zeta",
            "_under"
        ]
    );
    assert_eq!(logon::ordinal_ignore_case("abc", "ABC"), Ordering::Equal);
}

#[test]
fn test_paths_lines_and_added_lines() {
    assert_eq!(logon::join(r"C:\a\", r"\b"), r"C:\a\b");
    assert_eq!(logon::join(r"C:\a", "b"), r"C:\a\b");
    let system = FakeSystem::sandbox();
    system.put(r"C:\in\a.txt", b"\xef\xbb\xbfone\r\ntwo\nthree\rfour\n");
    assert_eq!(
        logon::read_lines(&system, r"C:\in\a.txt").unwrap(),
        ["one", "two", "three", "four"]
    );
    assert_eq!(logon::read_text(&system, r"C:\in\none.txt"), None);

    // Add-Content -Encoding utf8: a BOM only when it makes the file
    let temp = Temp::new("logon-add-line");
    let file = temp.path().join("trace.txt").to_string_lossy().into_owned();
    logon::add_line(&file, "12:00:00 install").unwrap();
    logon::add_line(&file, "12:00:01 done").unwrap();
    assert_eq!(
        fs::read(&file).unwrap(),
        b"\xef\xbb\xbf12:00:00 install\r\n12:00:01 done\r\n"
    );
}

#[test]
fn test_a_folder_lists_folders_first_then_files_by_capitals() {
    let temp = Temp::new("logon-list");
    for file in ["b.exe", "A.exe", "c.txt"] {
        fs::write(temp.path().join(file), b"").unwrap();
    }
    fs::create_dir(temp.path().join("tools")).unwrap();
    let folder = temp.path().to_string_lossy().into_owned();
    let listed = logon::Real::default().list(&folder).unwrap();
    let names: Vec<(&str, bool)> = listed.iter().map(|(n, f)| (n.as_str(), *f)).collect();
    assert_eq!(
        names,
        [("tools", true), ("A.exe", false), ("b.exe", false), ("c.txt", false)]
    );
}

#[test]
fn test_a_started_program_is_waited_for_and_ended_as_stop_process_ends_it() {
    let system = logon::Real::default();
    let shell = |script: &str| -> (String, Vec<String>) {
        if cfg!(windows) {
            ("cmd.exe".into(), ["/d", "/c", script].map(String::from).to_vec())
        } else {
            ("sh".into(), ["-c", script].map(String::from).to_vec())
        }
    };
    let quick = Start {
        no_new_window: true,
        ..Start::default()
    };
    let (program, args) = shell("exit 3");
    let p = system.start(&program, &args, &quick).unwrap();
    assert!(system.wait(p, None));
    assert_eq!(system.exit_code(p), Some(3));

    let (program, args) = shell(if cfg!(windows) {
        "ping -n 30 127.0.0.1 >nul"
    } else {
        "sleep 30"
    });
    let p = system.start(&program, &args, &quick).unwrap();
    assert!(!system.wait(p, Some(100)));
    // a program still running has no exit code yet ($null)
    assert_eq!(system.exit_code(p), None);
    system.kill(p);
    let killed = if cfg!(windows) { Some(-1) } else { None };
    assert_eq!(system.exit_code(p).filter(|_| cfg!(windows)), killed);

    // a program that is not there: Start-Process threw, with Windows' own words
    let missing = Temp::new("logon-start")
        .path()
        .join("none.exe")
        .to_string_lossy()
        .into_owned();
    let error = system.start(&missing, &[], &quick).unwrap_err();
    let message = logon::start_failed(&error);
    assert!(
        message.starts_with("This command cannot be run due to the error: "),
        "{message}"
    );
    assert!(message.ends_with('.') && !message.contains("os error"), "{message}");
}
