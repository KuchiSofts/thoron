// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The programs themselves, as a person runs them: their arguments, what they print and their exit codes.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-sessions");
const FUZZER: &str = env!("CARGO_BIN_EXE_thoron-fuzz-sessions");

fn golden(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/migrate/tests/data/sessions")
        .join(name)
}

fn run(program: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(program).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

fn digest(text: &str) -> String {
    let d = thoron_common::sha256::digest(text.as_bytes());
    thoron_common::sha256::hex(&d)[..16].to_string()
}

#[test]
fn read_prints_what_the_python_tool_printed() {
    // the Python tool's read --file <the golden file>: json.dumps(reading, indent=2, ensure_ascii=False) (here with
    // \n line ends, where Python's print wrote \r\n on Windows)
    for (name, want) in [
        ("chrome/Session_13439326313952943", "d39baf5ba6b2ea4c"),
        ("chrome/Tabs_13439326329253375", "c03e6764ea4ebe28"),
    ] {
        let path = golden(name);
        let (code, out, err) = run(PROGRAM, &["read", "--file", &path.to_string_lossy()]);
        assert_eq!((code, err.as_str()), (Some(0), ""));
        assert_eq!(digest(&out), want, "{name}");
    }
}

#[test]
fn what_is_not_a_session_and_wrong_arguments_are_said() {
    let (code, _, err) = run(PROGRAM, &["read", "--file", "nowhere"]);
    assert_eq!(code, Some(2));
    assert!(err.starts_with("sessions: nowhere cannot be read ("), "{err}");
    let (code, _, err) = run(PROGRAM, &[]);
    assert_eq!(code, Some(2));
    assert!(err.contains("the following arguments are required: command"), "{err}");
    let (code, _, err) = run(PROGRAM, &["read"]);
    assert_eq!(code, Some(2));
    assert!(
        err.contains("one of the arguments --profile --file is required"),
        "{err}"
    );
    let (code, _, err) = run(PROGRAM, &["import", "--from", "x"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("required: --to"), "{err}");
    let (code, out, _) = run(PROGRAM, &["--help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("thoron-sessions read --profile"), "{out}");
    let (code, out, _) = run(PROGRAM, &["import", "--from", "nowhere", "--to", "nowhere either"]);
    assert_eq!(code, Some(1));
    assert!(
        out.starts_with("sessions: ") && out.contains("is not a profile folder"),
        "{out}"
    );
}

#[test]
fn the_fuzzer_repeats_an_input_and_runs() {
    let (code, out, _) = run(FUZZER, &["--repeat", "1"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        ["fuzz: seed 1, 17898 bytes", "fuzz: no crash"]
    );
    let (code, out, _) = run(FUZZER, &["--minutes", "0.002", "--seed", "5"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("fuzz: seed 5, 14 inputs to start from, 0.002 minute(s)\n"),
        "{out}"
    );
    assert!(
        out.contains("fuzz: done, ") && out.contains(" inputs from seed 5, 0 crash(es), 0 hang(s)"),
        "{out}"
    );
    let (code, _, err) = run(FUZZER, &["--seed", "x"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("invalid int value: 'x'"), "{err}");
}

/// The program's help for a terminal 80 wide, as argparse wraps it.
fn help(program: &str, args: &[&str]) -> String {
    let out = Command::new(program).args(args).env("COLUMNS", "80").output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_help_is_the_python_tool_s_argparse_help() {
    let text = help(PROGRAM, &["--help"]);
    assert!(
        text.starts_with(
            "usage: thoron-sessions [-h] {read,import} ...\n\nOpen windows, tabs and tab groups of a \
             Chromium-family profile, read from its session files (ROADMAP P3.15).\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("\n    thoron-sessions read --profile \"<User Data>\\Default\""),
        "{text}"
    );
    assert!(
        text.ends_with(
            "\npositional arguments:\n  {read,import}\n    read         print what a profile's session files hold, \
             as JSON\n    import       copy a profile's session into a Thoron profile\n\noptions:\n  -h, --help     \
             show this help message and exit\n"
        ),
        "{text}"
    );
    assert_eq!(
        help(PROGRAM, &["read", "-h"]),
        "usage: thoron-sessions read [-h] (--profile PROFILE | --file FILE)\n\noptions:\n  -h, --help         show \
         this help message and exit\n  --profile PROFILE  a profile folder, such as <User Data>\\Default\n  --file \
         FILE        one Session_ or Tabs_ file\n"
    );
    let text = help(FUZZER, &["--help"]);
    // argparse's usage, wrapped under the program's name
    let indent = " ".repeat("usage: thoron-fuzz-sessions ".len());
    let usage = format!(
        "usage: thoron-fuzz-sessions [-h] [--minutes MINUTES] [--seed SEED] [--out OUT]\n{indent}[--slow SLOW] \
         [--repeat REPEAT]\n\nFuzzing of the session reader (ROADMAP P3.15)"
    );
    assert!(text.starts_with(&usage), "{text}");
    let indent = " ".repeat(21);
    assert!(
        text.ends_with(&format!(
            "  --repeat REPEAT    run the input of this one seed again and show what\n{indent}happens\n"
        )),
        "{text}"
    );
}
