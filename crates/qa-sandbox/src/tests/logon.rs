// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the logon commands share: the configuration that starts the program inside where PowerShell ran run.ps1,
//! the refusal outside the Sandbox, and a program run with its output kept in a log.

use std::fs;

use super::Temp;
use crate::logon::{self, System};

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
    struct Who(&'static str);
    impl System for Who {
        fn user(&self) -> String {
            self.0.to_string()
        }
        fn run_logged(&self, _: &str, _: &[&str], _: &str) -> std::io::Result<i64> {
            unreachable!()
        }
        fn stop_computer(&self) {
            unreachable!()
        }
    }
    // PowerShell's -ne compares without case
    for user in ["WDAGUtilityAccount", "wdagutilityaccount"] {
        let mut out = Vec::new();
        assert_eq!(logon::outside_sandbox(&Who(user), &mut out), None);
        assert!(out.is_empty());
    }
    for user in ["someone", ""] {
        let mut out = Vec::new();
        assert_eq!(logon::outside_sandbox(&Who(user), &mut out), Some(2));
        assert_eq!(out, b"only inside Windows Sandbox\n");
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
    assert_eq!(logon::Real.run_logged(program, args, &log_text).unwrap(), 3);
    let text = fs::read_to_string(&log).unwrap().replace("\r\n", "\n");
    // *> replaced the file; stdout and stderr in the order they came
    assert_eq!(text, "out\nerr\n");

    // a program that cannot start: the error is in the log, as PowerShell wrote it there and went on
    let missing = temp.path().join("missing.exe").to_string_lossy().into_owned();
    assert!(logon::Real.run_logged(&missing, &[], &log_text).is_err());
    let text = fs::read_to_string(&log).unwrap();
    assert!(text.starts_with(&format!("{missing} : ")), "{text}");
}
