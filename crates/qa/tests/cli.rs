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

/// Each command's help as a fixed width prints it: its length in bytes and its FNV-1a hash.
const HELP: [(&str, usize, u64); 5] = [
    ("cdp", 960, 0x324b351eb0a46f27),
    ("bench", 6760, 0x0cef24f74c64143f),
    ("sandbox-install-check", 4490, 0x2b3b0f676ba2f625),
    ("wsl-test-vm", 1281, 0xc0b8f0ab7a764c93),
    ("linux-package-check", 3953, 0xa0962dcd211081b8),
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
    for command in [
        "cdp",
        "bench",
        "sandbox-install-check",
        "wsl-test-vm",
        "linux-package-check",
    ] {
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
fn different_sites_needs_tabs() {
    let out = run(&[
        "bench",
        "--browser",
        "b.exe",
        "--work",
        "w",
        "--out",
        "o.json",
        "--different-sites",
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).ends_with("thoron-qa bench: --different-sites needs --tabs\n"));
}

#[test]
fn busy_tabs_is_checked_before_anything_starts() {
    let base = ["bench", "--browser", "b.exe", "--work", "w", "--out", "o.json"];
    for (more, said) in [
        (vec!["--busy-tabs", "0"], "thoron-qa bench: --busy-tabs is 1 or more\n"),
        (
            vec!["--busy-tabs", "2", "--tabs", "20"],
            "thoron-qa bench: --busy-tabs measures only the CPU: give it alone\n",
        ),
        (
            vec!["--busy-tabs", "2", "--profile-windows"],
            "thoron-qa bench: --busy-tabs measures only the CPU: give it alone\n",
        ),
        (
            vec!["--busy-tabs", "2", "--profiles"],
            "thoron-qa bench: --busy-tabs measures only the CPU: give it alone\n",
        ),
    ] {
        let out = run(&[&base[..], &more[..]].concat());
        assert_eq!(out.status.code(), Some(2), "{more:?}");
        assert_eq!(text(&out.stderr), said, "{more:?}");
    }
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

#[test]
fn a_setting_under_test_and_a_count_of_tabs_are_checked_before_anything_starts() {
    let dir = std::env::temp_dir().join(format!("thoron-qa-cli-setting-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("bad.json");
    std::fs::write(
        &file,
        r#"{"name": "bad", "switches": ["--user-data-dir=C:\\elsewhere"]}"#,
    )
    .unwrap();
    let work = dir.join("work");
    let base = [
        "bench",
        "--browser",
        "b.exe",
        "--work",
        work.to_str().unwrap(),
        "--out",
        "o.json",
    ];
    for (more, said) in [
        (
            vec!["--setting", file.to_str().unwrap()],
            "the harness gives --user-data-dir itself",
        ),
        (
            vec!["--browser-arg=--user-data-dir=x"],
            "the harness gives --user-data-dir itself",
        ),
        (vec!["--tabs", "1"], "--tabs is 2 or more"),
        (
            vec!["--tabs", "50", "--profile-windows"],
            "give it without --profile-windows",
        ),
        (
            vec!["--browser-arg=--no-first-run=0"],
            "would be given --no-first-run twice",
        ),
    ] {
        let out = run(&[&base[..], &more[..]].concat());
        assert_eq!(out.status.code(), Some(2), "{more:?}");
        assert!(text(&out.stderr).contains(said), "{more:?}: {}", text(&out.stderr));
    }
    assert!(!work.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_flags_file_the_browser_would_read_stops_the_benchmark() {
    let dir = std::env::temp_dir().join(format!("thoron-qa-cli-flags-{}", std::process::id()));
    let app = dir.join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(dir.join("config").join("thoron")).unwrap();
    let browser = app.join("thoron.exe");
    let work = dir.join("work");
    let bench = |env_dir: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_thoron-qa"))
            .args(["bench", "--browser", browser.to_str().unwrap(), "--work"])
            .arg(&work)
            .args(["--out", "o.json"])
            .env("APPDATA", env_dir.join("appdata"))
            .env("XDG_CONFIG_HOME", env_dir.join("config"))
            .output()
            .unwrap()
    };
    // beside the program on Windows; in $XDG_CONFIG_HOME/thoron on Linux
    let file = if cfg!(windows) {
        app.join("thoron-flags.conf")
    } else {
        dir.join("config").join("thoron").join("thoron-flags.conf")
    };
    std::fs::write(&file, "--no-sandbox\n").unwrap();
    let out = bench(&dir);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains(&format!("{} exists", file.display())),
        "{}",
        text(&out.stderr)
    );
    assert!(!work.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
