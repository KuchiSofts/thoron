// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and the refusals that come before anything is
//! started (no browser, Sandbox or WSL machine is ever started here).

use std::process::{Command, Output};

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa");

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn without_a_command_it_says_what_there_is() {
    let out = run(&[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for command in [
        "cdp",
        "bench",
        "sandbox-install-check",
        "wsl-test-vm",
        "linux-package-check",
    ] {
        assert!(usage.contains(&format!("    {command} ")), "{command}");
    }
    assert_eq!(run(&["nothing"]).status.code(), Some(2));
    assert_eq!(run(&["--help"]).status.code(), Some(0));
}

#[test]
fn each_command_has_the_python_tools_help() {
    for (command, words) in [
        ("cdp", "Minimal DevTools client for checking WebUI pages"),
        ("bench", "Offline benchmark harness (ROADMAP Q.1)"),
        (
            "sandbox-install-check",
            "Thoron's installer on a clean Windows, in Windows Sandbox",
        ),
        (
            "wsl-test-vm",
            "Ubuntu test machines that go back to a clean state in one step",
        ),
        ("linux-package-check", "Thoron's Linux package on clean Ubuntu machines"),
    ] {
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        assert!(help.contains(words), "{command}: {help}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(help.contains(&format!("thoron-qa {command}")), "{command}");
    }
}

#[test]
fn required_arguments_are_asked_for_as_argparse_asks() {
    let out = run(&["bench", "--browser", "b.exe"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).ends_with("thoron-qa bench: error: the following arguments are required: --work, --out\n")
    );
    let out = run(&[
        "linux-package-check",
        "--deb",
        "a",
        "--upstream",
        "b",
        "--root",
        "c",
        "--work",
        "d",
        "--machine",
        "Ubuntu",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr)
        .contains("argument --machine: invalid choice: 'Ubuntu' (choose from thoron-test-2404, thoron-test-2604)"));
}

#[test]
fn cdp_checks_only_chrome_and_about_pages() {
    let out = run(&[
        "cdp",
        "--browser",
        "b.exe",
        "--work",
        "w",
        "--page",
        "https://example.com/",
        "--png",
        "p.png",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(text(&out.stderr), "cdp: only chrome:// and about: pages are checked\n");
}

#[test]
fn wsl_test_vm_never_names_a_persons_distribution() {
    let out = run(&["wsl-test-vm", "restore", "--root", "vm", "--name", "Ubuntu"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        text(&out.stdout),
        "error: 'Ubuntu' is not a test machine (its name must start with 'thoron-test-')\n"
    );
    let out = run(&[
        "wsl-test-vm",
        "run",
        "--root",
        "vm",
        "--name",
        "docker-desktop",
        "--",
        "id",
    ]);
    assert_eq!(out.status.code(), Some(1));
    let out = run(&["wsl-test-vm", "start"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        // Python 3.12's words: the choices without quotes
        text(&out.stderr).contains("argument action: invalid choice: 'start' (choose from list, restore, run)")
    );
}

#[test]
fn wsl_test_vm_sets_an_unknown_option_aside_as_argparse_does() {
    // argparse keeps "--bogus" for the end; the action is still missing
    let out = run(&["wsl-test-vm", "--bogus"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        text(&out.stderr),
        "usage: thoron-qa wsl-test-vm [-h] {list,restore,run} ...\n\
         thoron-qa wsl-test-vm: error: the following arguments are required: action\n"
    );
}
