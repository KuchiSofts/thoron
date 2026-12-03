// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its checks, their help, and the refusals that come before anything is
//! started (no browser, launcher, disk or Sandbox is ever started here).

use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-portable");

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn without_a_check_it_says_what_there_is() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for (check, _) in thoron_qa_portable::CHECKS {
        assert!(usage.contains(&format!("    {check} ")), "{check}");
    }
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_check_has_the_python_check_s_help() {
    for (check, words) in [
        (
            "portable-check",
            "The Windows portable package, started for real and offline",
        ),
        (
            "portable-drive-events",
            "What happens to a portable copy on a USB drive",
        ),
        (
            "portable-launcher-check",
            "The portable package's launcher and its update",
        ),
        ("portable-passphrase-check", "A portable copy locked with a passphrase"),
        (
            "passphrase-memory-check",
            "Is a portable copy's passphrase left in the browser's memory",
        ),
        (
            "portable-adopt-check",
            "Taking over an upstream Thorium portable folder",
        ),
        (
            "portable-update-check",
            "A portable copy updated from its release's package",
        ),
        (
            "launcher-variants-check",
            "Which portable package the launcher starts on which processor",
        ),
        (
            "profile-rehearsal",
            "Rehearsal of a browser update on a copy of the profile",
        ),
        ("session-golden", "Golden session files for the session reader"),
        (
            "firefox-session-golden",
            "A golden Firefox session file for the Firefox session reader",
        ),
        (
            "session-import-check",
            "Imported tabs and tab groups come back in Thoron as they were",
        ),
    ] {
        let out = run(&[check, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{check}");
        let help = text(&out.stdout);
        assert!(
            help.starts_with(&format!("usage: thoron-qa-portable {check} [-h]")),
            "{check}: {help}"
        );
        assert!(help.contains(words), "{check}");
        assert!(!help.contains("py -3 -I tools/qa/"), "{check}");
        assert!(!help.contains('\r'), "{check}");
        // the underscore spelling of the Python file names the same check
        assert_eq!(run(&[&check.replace('-', "_"), "-h"]).status.code(), Some(0), "{check}");
    }
}

#[test]
fn a_mistake_in_the_arguments_is_argparse_s() {
    let out = run(&["portable-check", "--chrome-bin", "x"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains(
        "thoron-qa-portable portable-check: error: the following arguments are required: --launcher, --updater, --work"
    ));
    let out = run(&[
        "portable-check",
        "--chrome-bin",
        "x",
        "--launcher",
        "l",
        "--updater",
        "u",
        "--work",
        "w",
        "--case",
        "x",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("invalid choice: 'x' (choose from 'spaces', 'scripts', 'signs')"));
}

#[test]
fn the_drive_events_refuse_outside_windows_sandbox() {
    let out = Command::new(PROGRAM)
        .args([
            "portable-drive-events",
            "--chrome-bin",
            "c",
            "--launcher",
            "l",
            "--updater",
            "u",
            "--work",
            "w",
        ])
        .env("USERNAME", "someone")
        .output()
        .unwrap();
    if cfg!(windows) {
        assert_eq!(out.status.code(), Some(2));
        assert_eq!(
            text(&out.stdout),
            "PORTABLE DRIVE EVENTS: refused, it runs only in Windows Sandbox\n"
        );
    } else {
        assert_eq!(out.status.code(), Some(0));
        assert!(text(&out.stdout).contains("does not apply here"));
    }
}

#[test]
fn the_rehearsal_refuses_what_is_not_there() {
    let out = run(&[
        "profile-rehearsal",
        "--browser",
        "no-such-browser.exe",
        "--user-data",
        "no-such-folder",
        "--work",
        ".",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stdout),
        "profile rehearsal: refused: no browser at no-such-browser.exe\n"
    );
}
