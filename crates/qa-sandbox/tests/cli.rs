// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The programs as a person (or a Sandbox's script) runs them: their commands, their help, and the refusals
//! that come before anything is started (no Sandbox or browser is ever started here).

use std::process::{Command, Output};

use thoron_qa_sandbox::CHECKS;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-sandbox");
const INSIDE: &str = env!("CARGO_BIN_EXE_thoron-qa-sandbox-inside");

fn run(program: &str, args: &[&str]) -> Output {
    Command::new(program).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The usage at the top of a help, as one line: argparse wraps it at the terminal's width.
fn one_line_usage(help: &str) -> String {
    let usage = help.split("\n\n").next().unwrap_or("");
    usage.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn without_a_command_it_says_what_there_is() {
    let out = run(PROGRAM, &[]);
    assert_eq!(out.status.code(), Some(2));
    let usage = text(&out.stderr);
    for (command, ..) in CHECKS {
        assert!(usage.contains(&format!("    {command} ")), "{command}");
    }
    assert_eq!(run(PROGRAM, &["nothing"]).status.code(), Some(2));
    assert_eq!(run(PROGRAM, &["--help"]).status.code(), Some(0));
}

#[test]
fn each_check_has_its_docstring_as_help() {
    for (command, doc, _) in CHECKS {
        let out = run(PROGRAM, &[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        // the usage as one line: argparse wraps it at the terminal's width
        let usage = one_line_usage(&help);
        assert!(
            usage.starts_with(&format!("usage: thoron-qa-sandbox {command} ")),
            "{command}: {help}"
        );
        let first = doc.lines().next().unwrap();
        assert!(help.contains(first), "{command}");
        assert!(!help.contains(".py"), "{command} names a Python script");
        // the name of the Python script it was works as the command too
        let script = format!("{}.py", command.replace('-', "_"));
        assert_eq!(
            run(PROGRAM, &[script.as_str(), "-h"]).status.code(),
            Some(0),
            "{script}"
        );
    }
}

#[test]
fn a_check_without_its_arguments_ends_with_2() {
    for (command, ..) in CHECKS {
        let out = run(PROGRAM, &[command, "--no-such-option"]);
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert!(text(&out.stderr).contains("error:"), "{command}");
    }
}

#[test]
fn the_program_inside_the_sandbox_has_its_commands() {
    let out = run(INSIDE, &["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let usage = text(&out.stdout);
    for (command, _) in thoron_qa_sandbox::inside_commands() {
        assert!(usage.contains(command), "{command}: {usage}");
    }
    assert_eq!(run(INSIDE, &[]).status.code(), Some(2));
    assert_eq!(run(INSIDE, &["nothing"]).status.code(), Some(2));
    // a command without its arguments says how it is used
    assert_eq!(run(INSIDE, &["drive"]).status.code(), Some(2));
    assert_eq!(run(INSIDE, &["serve-github"]).status.code(), Some(2));
}

#[test]
fn the_logon_commands_refuse_outside_the_sandbox() {
    // they end browsers, change the registry and shut the PC down: anywhere but in Windows Sandbox they say so and
    // stop with 2, as the scripts' first line did
    for command in [
        "import-guide-logon",
        "native-messaging-logon",
        "policy-netlog-logon",
        "portable-drive-logon",
        "portable-passphrase-logon",
        "portable-traces-logon",
        "smartscreen-logon",
        "first-run-logon",
        "import-chrome-firefox-logon",
        "import-extensions-logon",
        "import-tabs-logon",
        "vivaldi-opera-logon",
        "settings-import-logon",
        "browser-update-logon",
        "guides-logon",
        "install-logon",
        "thoron-setup-logon",
    ] {
        let out = Command::new(INSIDE)
            .arg(command)
            .env("USERNAME", "someone")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{command}");
        assert_eq!(text(&out.stdout).trim_end(), "only inside Windows Sandbox", "{command}");
    }
}

#[test]
fn the_commands_of_the_passwords_guide_refuse_outside_the_sandbox() {
    // they install Chrome, set the account's password, press buttons and shut the PC down: anywhere but in
    // Windows Sandbox they stop before anything is read or started
    let refused = |args: &[&str]| {
        Command::new(INSIDE)
            .args(args)
            .env("USERNAME", "someone")
            .output()
            .unwrap()
    };
    let logon = refused(&["guide-logon"]);
    assert_eq!(logon.status.code(), Some(1));
    assert_eq!(text(&logon.stdout).trim_end(), "only inside Windows Sandbox");
    for args in [
        &["guide-run"][..],
        &[
            "guide-click",
            "-Process",
            "chrome",
            "-Id",
            "exportPasswordsButton",
            "-Seconds",
            "90",
        ],
        &["guide-setpw", "-Password", "pw"],
    ] {
        let out = refused(args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(text(&out.stderr).trim_end(), "only inside Windows Sandbox", "{args:?}");
        assert!(out.stdout.is_empty(), "{args:?}");
    }
}
