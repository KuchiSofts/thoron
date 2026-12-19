// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and the refusals that come before anything is
//! started (no browser is ever started here).

use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-adblock-lists");

const COMMANDS: [(&str, &str); 12] = [
    (
        "adblock-live-update-check",
        "filter list updates from the real list servers (ROADMAP P5.70)",
    ),
    ("adblock-menulists-check", "the filter lists in the blocker's menu"),
    (
        "adblock-resources-check",
        "Signed updates of Thoron adblock's scriptlets and stand-ins",
    ),
    (
        "adblock-backup-check",
        "back up to a file, reset and restore from the file",
    ),
    (
        "adblock-trust-check",
        "\"Allow custom filters requiring trust\" for My filters",
    ),
    ("adblock-i18n-check", "its pages in the browser's language"),
    ("adblock-icon-check", "its shield in the address bar and in the toolbar"),
    (
        "adblock-context-check",
        "\"Block element...\" in the page's context menu",
    ),
    (
        "windows-security-check",
        "Windows Security prompts brought to the front",
    ),
    ("adblock-proof", "proof measurements (ROADMAP P5.17; design section 9)"),
    (
        "adblock-breakage",
        "breakage on popular sites (ROADMAP P5.17; design section 9)",
    ),
    ("ui-look-check", "Pictures of the hand-ported upstream UI options"),
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("thoron-qa-adblock-lists-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn without_a_command_it_says_what_there_is() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for (command, _) in COMMANDS {
        assert!(usage.contains(&format!("    {command} ")), "{command}");
    }
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_checks_help() {
    for (command, words) in COMMANDS {
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        assert!(help.contains(words), "{command}: {help}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(
            help.contains(&format!("thoron-qa-adblock-lists {command} ")),
            "{command}"
        );
        assert!(
            help.contains('\n') && !help.contains('\r'),
            "{command}: lines end with LF on every system"
        );
    }
    // the Python names of the commands are taken too
    assert_eq!(run(&["adblock_trust_check.py", "-h"]).status.code(), Some(0));
}

/// Each command's help as a fixed width prints it: its length in bytes and its FNV-1a hash.
const HELP: [(&str, usize, u64); 12] = [
    ("adblock-live-update-check", 1475, 0xcbbb06ea9093f75d),
    ("adblock-menulists-check", 1435, 0x2e6c939640310747),
    ("adblock-resources-check", 1955, 0xa65d96a9416d2615),
    ("adblock-backup-check", 1773, 0xb7c2340b3a39c320),
    ("adblock-trust-check", 1130, 0xe3002482531db0ef),
    ("adblock-i18n-check", 1327, 0x7fb86692d985785d),
    ("adblock-icon-check", 4301, 0xebd188a43fdfc52c),
    ("adblock-context-check", 1550, 0xeea37a83adb9504d),
    ("windows-security-check", 1266, 0x57d3b1fbbf61dc57),
    ("adblock-proof", 3484, 0x20d02c3563b1e4ad),
    ("adblock-breakage", 3707, 0xc059f029a7776086),
    ("ui-look-check", 1282, 0x48099115307c22b3),
];

/// FNV-1a (64 bits): the help pinned byte for byte without holding all of it here.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[test]
fn each_commands_help_stays_byte_for_byte_the_same() {
    let mut wrong = Vec::new();
    for (command, _) in COMMANDS {
        let out = Command::new(PROGRAM)
            .args([command, "-h"])
            .env("COLUMNS", "120")
            .output()
            .unwrap();
        let (length, hash) = (out.stdout.len(), fnv1a(&out.stdout));
        if !HELP.contains(&(command, length, hash)) {
            wrong.push(format!("    (\"{command}\", {length}, {hash:#018x}),"));
        }
    }
    assert!(wrong.is_empty(), "the help changed:\n{}", wrong.join("\n"));
}

#[test]
fn a_command_line_without_what_is_needed_is_refused() {
    for (command, _) in COMMANDS {
        if command == "adblock-breakage" {
            continue;
        }
        let out = run(&[command]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert!(
            text(&out.stderr).contains("error: the following arguments are required: --browser"),
            "{command}"
        );
    }
    let out = run(&["adblock-trust-check", "--browser", "b", "--work", "w", "--nothing"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("unrecognized arguments: --nothing"));
    let out = run(&[
        "adblock-proof",
        "--browser",
        "b",
        "--extension",
        "e",
        "--work",
        "w",
        "--out",
        "o",
        "--runs",
        "x",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("argument --runs: invalid int value: 'x'"));
}

#[test]
fn the_breakage_check_takes_one_of_its_four_commands() {
    let out = run(&["adblock-breakage"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("error: the following arguments are required: cmd"));
    let out = run(&["adblock-breakage", "nope"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("argument cmd: invalid choice: 'nope' (choose from list, run, inner, time)"));
    for command in ["list", "run", "inner", "time"] {
        let out = run(&["adblock-breakage", command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        assert!(text(&out.stdout).starts_with(&format!(
            "usage: thoron-qa-adblock-lists adblock-breakage {command} [-h]"
        )));
    }
}

#[test]
fn the_breakage_run_needs_ublock_origin_as_its_reference() {
    let dir = TempDir::new("breakage");
    let sites = dir.0.join("sites.txt");
    std::fs::write(&sites, "# a list\na.example\n").unwrap();
    let work = dir.0.join("work");
    let out = run(&[
        "adblock-breakage",
        "run",
        "--browser",
        "no-browser.exe",
        "--extension",
        "ubo",
        "--sites",
        sites.to_str().unwrap(),
        "--work",
        work.to_str().unwrap(),
        "--modes",
        "native",
        "--out",
        dir.0.join("out.json").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("the uBlock Origin run is the reference and must be included"));
    // as Python's: the scratch folder is made first
    assert!(work.is_dir());
}

#[test]
fn the_ui_check_takes_a_label_for_each_browser() {
    let out = run(&[
        "ui-look-check",
        "--browser",
        "a",
        "--out",
        "b",
        "--work",
        "c",
        "--label",
        "x",
        "--label",
        "y",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("ui-look-check: error: one --label for each --browser"));
}

#[test]
fn the_icon_check_needs_a_plain_host_rule_in_easylist() {
    let dir = TempDir::new("icon");
    let lists = dir.0.join("lists.txt");
    std::fs::write(&lists, "! thoron-list: easylist\n##.ad\n").unwrap();
    let out = run(&[
        "adblock-icon-check",
        "--browser",
        "no-browser.exe",
        "--work",
        dir.0.join("work").to_str().unwrap(),
        "--lists",
        lists.to_str().unwrap(),
    ]);
    if cfg!(windows) {
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(
            text(&out.stdout),
            "ICON CHECK: FAILED (EasyList holds no plain host rule)\n"
        );
    } else {
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(text(&out.stdout), "ICON CHECK: does not apply (Windows only)\n");
    }
}

#[test]
fn a_check_whose_lists_are_missing_ends_as_python_did() {
    let dir = TempDir::new("resources");
    let browser = dir.0.join("thoron.exe");
    let out = run(&[
        "adblock-resources-check",
        "--browser",
        browser.to_str().unwrap(),
        "--work",
        dir.0.join("work").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("No such file or directory"),
        "{}",
        text(&out.stderr)
    );
    assert!(text(&out.stdout).is_empty());
}

#[test]
fn breakage_sets_an_unknown_option_aside_as_argparse_does() {
    // argparse keeps "--bogus" for the end; the command is still missing
    let out = run(&["adblock-breakage", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stderr),
        "usage: thoron-qa-adblock-lists adblock-breakage [-h] {list,run,inner,time} ...\n\
         thoron-qa-adblock-lists adblock-breakage: error: the following arguments are required: cmd\n"
    );
}
