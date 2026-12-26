// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, the refusals that come before a browser is started,
//! and the fuzzers' seeds (no browser, ThoronSetup or fuzzer is ever started here).

use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-mail");

const COMMANDS: [&str; 14] = [
    "mail-check",
    "mail-imap-check",
    "mail-bridge-check",
    "mail-manage-check",
    "mail-auto-backup-check",
    "mail-place-check",
    "mail-settings-check",
    "mail-signin-check",
    "mail-xn-check",
    "mail-portable-bind-check",
    "about-updater-check",
    "about-updater-states-check",
    "thoron-setup-check",
    "update-fuzz",
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A folder for one test, removed afterwards.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-qa-mail-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn without_a_command_it_says_what_there_is() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for command in COMMANDS {
        assert!(usage.contains(&format!("    {command} ")), "{command}");
    }
    assert!(!usage.contains(".py"), "{usage}");
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_checks_help() {
    for command in COMMANDS {
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        assert!(
            help.starts_with(&format!("usage: thoron-qa-mail {command} [-h]")),
            "{help}"
        );
        assert!(help.contains(&format!("    thoron-qa-mail {command} ")), "{help}");
        assert!(!help.contains("py -3 -I"), "{help}");
    }
    // the Python name of a check is taken too
    assert_eq!(run(&["mail_check.py", "-h"]).status.code(), Some(0));
}

#[test]
fn the_mail_checks_need_a_browser_and_a_work_folder() {
    for command in &COMMANDS[..10] {
        let out = run(&[command]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert!(text(&out.stderr).ends_with(&format!(
            "thoron-qa-mail {command}: error: the following arguments are required: --browser, --work\n"
        )));
    }
    let out = run(&[
        "about-updater-check",
        "--browser",
        "x.exe",
        "--work",
        "w",
        "--wait",
        "soon",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("argument --wait: invalid float value: 'soon'"));
    let out = run(&["thoron-setup-check", "--setup", "s.exe"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("the following arguments are required: --stand-in, --work"));
}

#[test]
fn the_fuzzers_seeds_are_written() {
    let tmp = Temp::new("seeds");
    let out = run(&["update-fuzz", "seeds", "--out", &tmp.0.display().to_string()]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "{\"manifest\": 49, \"delta_list\": 3}\n");
    assert_eq!(std::fs::read_dir(tmp.0.join("manifest")).unwrap().count(), 49);
    assert_eq!(std::fs::read_dir(tmp.0.join("delta_list")).unwrap().count(), 3);
}

#[test]
fn the_fuzzers_commands_are_seeds_and_run() {
    let out = run(&["update-fuzz"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stderr),
        "usage: thoron-qa-mail update-fuzz [-h] {seeds,run} ...\nthoron-qa-mail update-fuzz: error: the following \
         arguments are required: command\n"
    );
    let out = run(&["update-fuzz", "fuzz"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("argument command: invalid choice: 'fuzz' (choose from seeds, run)\n"));
    // argparse looks for the required command before it names what it did not know
    let out = run(&["update-fuzz", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("error: the following arguments are required: command\n"));
    let out = run(&["update-fuzz", "-h"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out.stdout).ends_with("\noptions:\n  -h, --help   show this help message and exit\n"));
    let out = run(&["update-fuzz", "run", "--fuzzer", "f.exe"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("the following arguments are required: --corpus, --artifacts"));
    let out = run(&["update-fuzz", "seeds", "-h"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(text(&out.stdout).starts_with("usage: thoron-qa-mail update-fuzz seeds [-h] --out OUT\n\noptions:\n"));
}

#[test]
fn a_key_that_cannot_be_read_is_told() {
    let tmp = Temp::new("key");
    let missing = tmp.0.join("no-such.key").display().to_string();
    let work = tmp.0.display().to_string();
    let out = run(&[
        "about-updater-states-check",
        "--chrome-bin",
        &work,
        "--launcher",
        "l.exe",
        "--updater",
        "u.exe",
        "--work",
        &work,
        "--manifest-key",
        &missing,
    ]);
    if cfg!(windows) {
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            text(&out.stdout),
            "ABOUT UPDATER STATES CHECK: the key could not be read (FileNotFoundError)\n"
        );
    } else {
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            text(&out.stdout),
            "ABOUT UPDATER STATES CHECK: not on Windows, nothing to check\n"
        );
    }
}
