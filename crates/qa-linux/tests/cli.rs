// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program as a person runs it: its commands, their help, and the refusals that come before a test machine is
//! touched (no machine and no browser is ever started here).

use std::process::{Command, Output};

use thoron_common::python::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-qa-linux");

const CHECKS: [(&str, &str); 17] = [
    (
        "linux-about-updater-check",
        "The About page and the updater of a Linux copy",
    ),
    (
        "linux-apparmor-vm-check",
        "Thoron's sandbox under AppArmor on a real Ubuntu kernel",
    ),
    ("linux-apt-repo-check", "Thoron's signed APT repository with apt itself"),
    ("linux-arm64-smoke-check", "The Linux ARM64 package run under emulation"),
    ("linux-browser-update-check", "A Linux copy that updates itself"),
    ("linux-dark-mode-check", "follows the desktop's light and dark style"),
    (
        "linux-keyring-check",
        "Saved passwords on Linux with GNOME's keyring or KDE's KWallet",
    ),
    ("linux-per-user-install-check", "Thoron installed for one Linux user"),
    (
        "linux-portable-check",
        "The Linux portable package on a clean Ubuntu machine",
    ),
    (
        "linux-portable-lock-check",
        "A Linux portable copy locked with a passphrase",
    ),
    (
        "linux-portable-lock-edges-check",
        "A locked Linux portable copy when something goes wrong",
    ),
    ("linux-portable-update", "The update of a Linux portable copy"),
    (
        "linux-settings-import-check",
        "Settings' import from another browser of the Chromium family",
    ),
    (
        "linux-sse4-smoke-check",
        "The Linux SSE4 package on an emulated processor without AVX",
    ),
    (
        "netlog-hosts",
        "Which outside hosts a fresh profile contacts on its own",
    ),
    (
        "crash-no-upload",
        "Verify that a deliberate renderer crash writes a local minidump and uploads nothing",
    ),
    (
        "widevine-check",
        "Widevine is not shipped and still works when a site needs it",
    ),
];

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn every_check_is_a_command_with_its_docstring_as_help() {
    let listed = text(&run(&["--help"]).stdout);
    assert!(!listed.contains(".py"), "{listed}");
    for (command, words) in CHECKS {
        assert!(listed.contains(command), "{command}");
        let out = run(&[command, "-h"]);
        assert_eq!(out.status.code(), Some(0), "{command}");
        let help = text(&out.stdout);
        assert!(help.contains(words), "{command}: {help}");
        assert!(
            !help.contains("py -3 -I tools/qa/"),
            "{command}: its command lines name this program"
        );
        assert!(help.contains(&format!("    thoron-qa-linux {command} ")), "{command}");
    }
    // the help of thoron-qa-mail's check, with this program's name
    let help = text(&run(&["about-updater-check", "-h"]).stdout);
    assert!(
        help.starts_with("usage: thoron-qa-linux about-updater-check [-h]"),
        "{help}"
    );
    assert!(
        help.contains("\n    thoron-qa-linux about-updater-check --browser "),
        "{help}"
    );
    assert!(!help.contains("thoron-qa-mail"), "{help}");
}

#[test]
fn a_python_file_name_is_its_command() {
    let out = run(&["linux_arm64_smoke_check.py", "-h"]);
    assert_eq!(out.status.code(), Some(0));
    let out = run(&["no-such-check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).starts_with("thoron-qa-linux: unknown command no-such-check"));
}

#[test]
fn required_arguments_are_asked_for_as_argparse_asks() {
    let out = run(&["linux-arm64-smoke-check", "--deb", "a.deb"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with(
        "thoron-qa-linux linux-arm64-smoke-check: error: the following arguments are required: --root, --work\n"
    ));
    let out = run(&[
        "linux-portable-check",
        "--archive",
        "a",
        "--deb",
        "b",
        "--root",
        "c",
        "--work",
        "d",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("error: the following arguments are required: --linux-tools\n"));
    let out = run(&["linux-portable-check", "--machine", "Ubuntu"]);
    assert!(text(&out.stderr)
        .contains("argument --machine: invalid choice: 'Ubuntu' (choose from thoron-test-2404, thoron-test-2604)"));
}

#[test]
fn a_check_with_a_probe_needs_its_own_options() {
    let out = run(&["linux-keyring-check", "--deb", "a.deb"]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(
        said.starts_with("usage: thoron-qa-linux linux-keyring-check [-h]"),
        "{said}"
    );
    assert!(said.contains("{probe} ..."), "{said}");
    assert!(said.ends_with("error: --deb, --upstream, --root, --work and --linux-tools are needed\n"));
    let out = run(&["linux-keyring-check", "probe", "--out", "x.json"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with(
        "thoron-qa-linux linux-keyring-check probe: error: the following arguments are required: --tools\n"
    ));
}

#[test]
fn the_refusals_of_the_checks_come_first() {
    let out = run(&[
        "linux-browser-update-check",
        "--archive",
        "a",
        "--deb",
        "b",
        "--root",
        "c",
        "--work",
        "d",
        "--linux-tools",
        "e",
        "--scheduled",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).ends_with("error: --scheduled needs --per-user: only the per-user install has the timer\n")
    );
    // evidence without --previous is of the build's own update: no refusal, the package is read next
    let out = run(&[
        "linux-browser-update-check",
        "--archive",
        "a",
        "--deb",
        "b",
        "--root",
        "c",
        "--work",
        "d",
        "--linux-tools",
        "e",
        "--evidence",
        "no such file",
    ]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    let last = said.trim_end().lines().last().unwrap_or_default();
    assert!(
        last.starts_with("thoron-qa-linux linux-browser-update-check: error: ") && !last.contains("--evidence"),
        "{said}"
    );
    // the badge (P3.33), two browsers at once (P3.36), crashed starts (P3.30), the profile question (P3.52)
    // and the About page's way back (P3.27) are runs of their own
    let runs = [
        "--per-user",
        "--badge",
        "--two-at-once",
        "--crashed-starts",
        "--profile-question",
        "--go-back",
    ];
    for (i, first) in runs.iter().enumerate() {
        for second in &runs[i + 1..] {
            let out = run(&[
                "linux-browser-update-check",
                "--archive",
                "a",
                "--deb",
                "b",
                "--root",
                "c",
                "--work",
                "d",
                "--linux-tools",
                "e",
                first,
                second,
            ]);
            assert_eq!(out.status.code(), Some(2), "{first} {second}");
            assert!(text(&out.stderr).ends_with(
                "error: --per-user, --badge, --two-at-once, --crashed-starts, --profile-question and --go-back are \
                 runs of their own: give one of them\n"
            ));
        }
    }
    let out = run(&["linux-apt-repo-check", "--deb", "avx512=a.deb"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("error: argument --deb: --deb is avx2=<path>, sse4=<path> or arm64=<path>\n"));
    let out = run(&[
        "linux-apt-repo-check",
        "--deb",
        "sse4=a.deb",
        "--root",
        "r",
        "--work",
        "w",
        "--linux-tools",
        "t",
        "--key",
        "ABC",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("error: --gnupg-home and --key go together\n"));
    let out = run(&["netlog-hosts", "--browser", "b", "--work", "w", "--pref", "no-value"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("error: argument --pref: 'no-value' is not NAME=VALUE\n"));
}

#[test]
fn the_age_helper_prints_the_old_and_new_record() {
    let tmp = TempDir::new("thoron-qa-linux-age-ok-").unwrap();
    let path = tmp.path().join("Local State");
    std::fs::write(
        &path,
        r#"{"thoron_update":{"last_verified":"verified 1\n"},"browser":{"x":1}}"#,
    )
    .unwrap();
    let out = run(&["linux-browser-update-check", "age", path.to_str().unwrap(), "20"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    assert!(said.contains("old:") && said.contains("verified 1"), "{said}");
    assert!(said.contains("new:") && said.contains("verified "), "{said}");
    let saved = thoron_common::pyjson::loads(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["browser"]["x"].as_int(), Some(1));
}

#[test]
fn the_age_helper_refuses_a_file_without_the_record() {
    let tmp = TempDir::new("thoron-qa-linux-age-").unwrap();
    let path = tmp.path().join("Local State");
    let original = r#"{"thoron_update":{"other":"x"}}"#;
    std::fs::write(&path, original).unwrap();
    let out = run(&["linux-browser-update-check", "age", path.to_str().unwrap(), "20"]);
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    assert!(said.contains("thoron_update.last_verified"), "{said}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    let out = run(&["linux-browser-update-check", "age"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).ends_with("usage: thoron-qa-linux linux-browser-update-check age <Local State> <days>\n"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn the_browser_update_help_names_the_profile_question() {
    let out = run(&["linux-browser-update-check", "-h"]);
    assert_eq!(out.status.code(), Some(0));
    let help = text(&out.stdout);
    assert!(help.contains("--profile-question"), "{help}");
    assert!(help.contains("--crashed-starts"), "{help}");
    assert!(help.contains("--go-back"), "{help}");
    assert!(help.contains("one Chromium major version higher"), "{help}");
}

/// argparse's subparsers: a word that is not `probe` is an invalid choice, and a probe's `--deb` is checked by its
/// type as it is read, before the required options are looked for.
#[test]
fn a_probe_is_argparses_subcommand() {
    for check in [
        "linux-apt-repo-check",
        "linux-dark-mode-check",
        "linux-keyring-check",
        "linux-portable-lock-check",
        "linux-portable-lock-edges-check",
        "linux-settings-import-check",
    ] {
        let out = run(&[check, "bad"]);
        assert_eq!(out.status.code(), Some(2), "{check}");
        let said = text(&out.stderr);
        assert!(said.contains("[--linux-tools LINUX_TOOLS]"), "{said}");
        assert!(
            said.ends_with(&format!(
                "thoron-qa-linux {check}: error: argument command: invalid choice: 'bad' (choose from probe)\n"
            )),
            "{said}"
        );
    }
    let out = run(&["linux-apt-repo-check", "probe", "--deb", "x"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with(
        "thoron-qa-linux linux-apt-repo-check probe: error: argument --deb: --deb is avx2=<path>, sse4=<path> or \
         arm64=<path>\n"
    ));
    let out = run(&["linux-dark-mode-check", "-h"]);
    assert!(text(&out.stdout).contains("\npositional arguments:\n  {probe}\n    probe               inside a test"));
}

/// The Python netlog hosts check's metavars, and its `--pref` checked as argparse reads it (before the required
/// options).
#[test]
fn the_netlog_options_are_named_as_in_python() {
    let out = run(&["netlog-hosts", "--pref", "x"]);
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(
        said.contains("[--pref NAME=VALUE]") && said.contains("[--absent HOST]"),
        "{said}"
    );
    assert!(said.ends_with("thoron-qa-linux netlog-hosts: error: argument --pref: 'x' is not NAME=VALUE\n"));
    let help = text(&run(&["netlog-hosts", "-h"]).stdout);
    assert!(
        help.contains("\n  --switch SWITCH       one more browser switch"),
        "{help}"
    );
}
