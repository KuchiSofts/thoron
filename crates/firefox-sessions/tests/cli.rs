// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The programs themselves, as a person runs them: their arguments, what they print and their exit codes.

use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-firefox-sessions");
const FUZZER: &str = env!("CARGO_BIN_EXE_thoron-fuzz-firefox-sessions");

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/migrate/tests/data/sessions/firefox")
}

fn run(program: &str, args: &[&str]) -> (Option<i32>, String, String) {
    let out = Command::new(program).args(args).output().unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into(),
        String::from_utf8_lossy(&out.stderr).into(),
    )
}

#[test]
fn read_prints_what_the_python_tool_printed() {
    // firefox_sessions.py read: json.dumps(reading, ensure_ascii=False, indent=1), which expected.json holds
    let file = golden().join("sessionstore.jsonlz4");
    let (code, out, err) = run(PROGRAM, &["read", "--file", &file.to_string_lossy()]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    let expected = std::fs::read_to_string(golden().join("expected.json")).unwrap();
    assert_eq!(out.trim_end(), expected.trim_end());
}

#[test]
fn what_is_not_a_session_and_wrong_arguments_are_said() {
    let (code, _, err) = run(PROGRAM, &["read", "--file", "nowhere"]);
    assert_eq!(code, Some(1));
    assert!(err.starts_with("firefox session: nowhere cannot be read ("), "{err}");
    let (code, _, err) = run(PROGRAM, &["read"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("the following arguments are required: --file"), "{err}");
    let (code, _, err) = run(PROGRAM, &["import", "--from", "nowhere", "--to", "nowhere either"]);
    assert_eq!(code, Some(1));
    assert!(
        err.starts_with("firefox session import: ") && err.contains("not a Firefox profile folder"),
        "{err}"
    );
    let (code, out, _) = run(PROGRAM, &["-h"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("thoron-firefox-sessions read --file"), "{out}");
}

#[test]
fn the_fuzzer_repeats_an_input_as_the_python_fuzzer_made_it() {
    // fuzz_firefox_sessions.py --repeat 20261117 printed these two lines
    let (code, out, _) = run(FUZZER, &["--repeat", "20261117"]);
    assert_eq!(code, Some(0));
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        ["fuzz: seed 20261117, 6622 bytes", "fuzz: no crash"]
    );
    let (code, out, _) = run(FUZZER, &["--minutes=0.002", "--seed=9"]);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.starts_with("fuzz: seed 9, 4 sessions to start from, 0.002 minute(s)\n"),
        "{out}"
    );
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
            "usage: thoron-firefox-sessions [-h] {read,import} ...\n\nOpen windows, tabs and tab groups of a Firefox \
             profile, and the same in a Thoron profile (ROADMAP P4.8).\n"
        ),
        "{text}"
    );
    assert!(
        text.ends_with(
            "\npositional arguments:\n  {read,import}\n    read         print what a Firefox session file holds, as \
             JSON\n    import       write Firefox's session into a Thoron profile\n\noptions:\n  -h, --help     show \
             this help message and exit\n"
        ),
        "{text}"
    );
    let text = help(FUZZER, &["-h"]);
    // argparse's usage, wrapped under the program's name
    let indent = " ".repeat("usage: thoron-fuzz-firefox-sessions ".len());
    let usage = format!(
        "usage: thoron-fuzz-firefox-sessions [-h] [--minutes MINUTES] [--seed SEED]\n{indent}[--out OUT] [--slow \
         SLOW]\n{indent}[--repeat REPEAT]\n\nFuzzing of the Firefox session reader"
    );
    assert!(text.starts_with(&usage), "{text}");
}
