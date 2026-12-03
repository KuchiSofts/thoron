// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and the refusals that come before a browser is
//! started (no browser is ever started here).

use std::path::PathBuf;
use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-adblock-engine");

const CHECKS: [&str; 19] = [
    "syntax",
    "cosmetic",
    "redirect",
    "worker",
    "earlyhints",
    "header",
    "uritransform",
    "htmlfilter",
    "cname",
    "fakes",
    "largemedia",
    "urlrules",
    "urlskip",
    "rules",
    "strict",
    "proceed",
    "hosts",
    "handover",
    "site-switch",
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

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
        let root = std::env::temp_dir().join(format!("thoron-qa-adblock-cli-{name}-{}", std::process::id()));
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
    for check in CHECKS {
        assert!(usage.contains(&format!("    adblock-{check}-check ")), "{check}");
    }
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_checks_help() {
    for check in CHECKS {
        let command = format!("adblock-{check}-check");
        let out = run(&[&command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        // the usage as one line: argparse wraps it at the terminal's width
        let usage = one_line_usage(&help);
        assert!(
            usage.starts_with(&format!(
                "usage: thoron-qa-adblock-engine {command} [-h] --browser BROWSER --work WORK"
            )),
            "{help}"
        );
        assert!(help.contains("ROADMAP"), "{command}: {help}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(
            help.contains(&format!(
                "thoron-qa-adblock-engine {command} --browser <out>\\thoron.exe"
            )),
            "{command}"
        );
    }
    // the Python names work too
    assert_eq!(run(&["adblock_syntax_check", "-h"]).status.code(), Some(0));
    let help = text(&run(&["adblock-syntax-check", "-h"]).stdout);
    assert!(one_line_usage(&help).contains("[--lists LISTS] [--runner RUNNER]"));
    assert!(help.contains("  --work WORK        scratch folder for the throwaway profiles"));
}

#[test]
fn the_browser_and_the_scratch_folder_are_required() {
    for check in CHECKS {
        let command = format!("adblock-{check}-check");
        let out = run(&[&command]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert!(
            text(&out.stderr).contains("error: the following arguments are required: --browser, --work"),
            "{command}"
        );
    }
    let out = run(&["adblock-hosts-check", "--browser", "b", "--work", "w", "--lists", "l"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("unrecognized arguments: --lists l"));
}

#[test]
fn lists_without_the_rules_a_check_needs_stop_it_before_a_browser_starts() {
    let tmp = Temp::new("lists");
    let lists = tmp.0.join("lists.txt");
    std::fs::write(&lists, "! thoron-list: easylist\nnews.example##.ad\n").unwrap();
    let browser = tmp.0.join("out").join("Release").join("thoron.exe");
    let work = tmp.0.join("work");
    let (browser, work, lists) = (
        browser.to_str().unwrap(),
        work.to_str().unwrap(),
        lists.to_str().unwrap(),
    );
    let check = |name: &str| run(&[name, "--browser", browser, "--work", work, "--lists", lists]);
    for (name, said) in [
        ("adblock-earlyhints-check", "EARLY HINTS CHECK: FAILED (EasyList holds no plain host rule)\n"),
        ("adblock-rules-check", "RULES CHECK: FAILED (EasyList holds no plain host rule)\n"),
        (
            "adblock-header-check",
            "HEADER CHECK: FAILED (the lists hold no rule the check can use of the kind: name, value, redirect, frame)\n",
        ),
        (
            "adblock-uritransform-check",
            "URITRANSFORM CHECK: FAILED (the lists hold no plain rule of the kind: page, script)\n",
        ),
        (
            "adblock-urlskip-check",
            "URLSKIP CHECK: FAILED (the lists hold no simple rule of the kind: param, base64)\n",
        ),
        (
            "adblock-strict-check",
            "STRICT CHECK: FAILED (the lists hold no plain host rule, or no $doc and $all rule for a host)\n",
        ),
        (
            "adblock-proceed-check",
            "PROCEED CHECK: FAILED (the badware list has no $doc or no $all rule for a host: {})\n",
        ),
    ] {
        let out = check(name);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert_eq!(text(&out.stdout), said, "{name}");
    }
    for (name, said) in [
        ("adblock-syntax-check", "has no rule this check can build a page for"),
        (
            "adblock-cosmetic-check",
            "has no site with both a simple scriptlet rule and a simple hide rule",
        ),
        (
            "adblock-redirect-check",
            "has no `$removeparam=name` rule for every site",
        ),
        ("adblock-worker-check", "has no plain rule for a script's path"),
    ] {
        let out = check(name);
        assert_eq!(out.status.code(), Some(1), "{name}");
        assert_eq!(text(&out.stderr), format!("{lists} {said}\n"), "{name}");
        assert!(text(&out.stdout).is_empty(), "{name}");
    }
    assert!(
        !std::path::Path::new(work).exists(),
        "nothing was made before the refusal"
    );
}

#[test]
fn a_lists_file_that_is_not_there_is_an_error() {
    let tmp = Temp::new("missing");
    let missing = tmp.0.join("none.txt");
    let out = run(&[
        "adblock-rules-check",
        "--browser",
        "thoron.exe",
        "--work",
        tmp.0.join("w").to_str().unwrap(),
        "--lists",
        missing.to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    // Python: FileNotFoundError: [Errno 2] No such file or directory: '...none.txt'
    assert!(
        text(&out.stderr).starts_with("FileNotFoundError: [Errno 2] No such file or directory: "),
        "{}",
        text(&out.stderr)
    );
}
