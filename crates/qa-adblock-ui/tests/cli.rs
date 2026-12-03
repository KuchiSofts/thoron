// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and what they say before a browser would be
//! started (no browser is ever started here).

use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-adblock-ui");

const COMMANDS: &[&str] = &[
    "adblock-menu-check",
    "adblock-options-check",
    "adblock-advanced-check",
    "adblock-settings-check",
    "adblock-settings-link-check",
    "adblock-popup-check",
    "adblock-theme-check",
    "adblock-viewer-check",
    "adblock-logger-check",
    "adblock-grid-check",
    "adblock-tools-check",
    "adblock-shortcuts-check",
    "adblock-strings-check",
    "adblock-switchlines-check",
    "adblock-subscribe-check",
    "adblock-catalog-check",
    "adblock-power-check",
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

/// What the program printed (its lines end with LF on every system).
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The usage at the top of a help, as one line: argparse wraps it at the terminal's width.
fn one_line_usage(help: &str) -> String {
    let usage = help.split("\n\n").next().unwrap_or("");
    usage.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A folder for one test, removed afterwards.
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-qa-adblock-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Temp(root)
    }

    fn file(&self, name: &str, body: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, body).unwrap();
        path.display().to_string()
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
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_checks_help() {
    for command in COMMANDS {
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        // the usage as one line: argparse wraps it at the terminal's width
        let usage = one_line_usage(&help);
        assert!(usage.starts_with(&format!(
            "usage: thoron-qa-adblock-ui {command} [-h] --browser BROWSER --work WORK"
        )));
        assert!(help.contains("Exit status 0 only when every"), "{command}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(
            help.contains(&format!(
                "    thoron-qa-adblock-ui {command} --browser <out>\\thoron.exe --work <scratch dir>"
            )),
            "{command}"
        );
    }
    // the Python names work too
    assert_eq!(run(&["adblock_menu_check", "-h"]).status.code(), Some(0));
    let help = text(&run(&["adblock-menu-check", "-h"]).stdout);
    assert!(help.contains("--lists LISTS"));
    assert!(help.contains("scratch folder for the throwaway profile"));
}

#[test]
fn required_arguments_are_asked_for_as_argparse_asks() {
    let out = run(&["adblock-power-check", "--browser", "b.exe"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr)
        .ends_with("thoron-qa-adblock-ui adblock-power-check: error: the following arguments are required: --work\n"));
    let out = run(&["adblock-tools-check", "--browser", "b", "--work", "w", "--lists", "l"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("error: unrecognized arguments: --lists l"));
}

#[test]
fn a_lists_file_without_what_the_check_needs_ends_it_before_a_browser_starts() {
    let temp = Temp::new("lists");
    let lists = temp.file("lists.txt", "! thoron-list: easyprivacy\n||t.example^\n");
    let browser = temp.0.join("no-browser.exe").display().to_string();
    let work = temp.0.join("work").display().to_string();
    for (command, line) in [
        (
            "adblock-menu-check",
            "MENU CHECK: FAILED (EasyList holds no plain host rule or generic hide rule)",
        ),
        (
            "adblock-options-check",
            "OPTIONS CHECK: FAILED (EasyList holds no generic hide rule)",
        ),
        (
            "adblock-popup-check",
            "POPUP CHECK: FAILED (EasyList holds no plain pop-up host rule)",
        ),
        (
            "adblock-logger-check",
            "LOGGER CHECK: FAILED (EasyList holds no plain host rule)",
        ),
        (
            "adblock-grid-check",
            "GRID CHECK: FAILED (EasyList holds no plain host rule)",
        ),
    ] {
        let out = run(&[command, "--browser", &browser, "--work", &work, "--lists", &lists]);
        assert_eq!(out.status.code(), Some(1), "{command}");
        assert_eq!(text(&out.stdout), format!("{line}\n"), "{command}");
        assert!(
            !out.stdout.contains(&b'\r'),
            "{command}: printed lines end with LF on every system"
        );
    }
    let out = run(&[
        "adblock-settings-check",
        "--browser",
        &browser,
        "--work",
        &work,
        "--lists",
        &lists,
    ]);
    assert_eq!(out.status.code(), Some(1));
    let printed = text(&out.stdout);
    assert!(
        printed.ends_with(" holds no easylist\nSETTINGS CHECK: FAILED (1 problem(s))\n"),
        "{printed}"
    );
    assert!(printed.starts_with(&lists), "{printed}");
    assert!(!temp.0.join("work").exists(), "nothing was made for a run");
}

#[test]
fn a_missing_lists_file_is_an_error_as_in_python() {
    let temp = Temp::new("missing");
    let missing = temp.0.join("missing.txt").display().to_string();
    let out = run(&[
        "adblock-menu-check",
        "--browser",
        "b.exe",
        "--work",
        "w",
        "--lists",
        &missing,
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stdout).is_empty());
    // Python: FileNotFoundError: [Errno 2] No such file or directory: '...none.txt'
    assert!(
        text(&out.stderr).starts_with("FileNotFoundError: [Errno 2] No such file or directory: "),
        "{}",
        text(&out.stderr)
    );
}
