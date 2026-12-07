// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, from a saved list (never from GitHub here).

use std::fs;
use std::process::Command;

use thoron_common::python::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-credits");

#[test]
fn a_saved_list_is_written_between_the_markers() {
    let tmp = TempDir::new("thoron-credits-cli-").unwrap();
    let credits = tmp.path().join("CREDITS.md");
    fs::write(&credits, "x\n<!-- contributors:start -->\n<!-- contributors:end -->\n").unwrap();
    let data = tmp.path().join("c.json");
    fs::write(&data, r#"[{"type": "User", "login": "a", "contributions": 3}]"#).unwrap();
    let file = credits.to_string_lossy().into_owned();
    let output = Command::new(PROGRAM)
        .args(["--file", &file, "--from-json", &data.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{file}: 1 contributor entries written\n")
    );
    assert_eq!(
        fs::read_to_string(&credits).unwrap(),
        "x\n<!-- contributors:start -->\n- [@a](https://github.com/a) (3 commits)\n<!-- contributors:end -->\n"
    );
}

#[test]
fn a_file_without_markers_is_left_as_it_is() {
    let tmp = TempDir::new("thoron-credits-cli-").unwrap();
    let credits = tmp.path().join("CREDITS.md");
    fs::write(&credits, "hand-written\n").unwrap();
    let data = tmp.path().join("c.json");
    fs::write(&data, "[]").unwrap();
    let output = Command::new(PROGRAM)
        .args([
            "--file",
            &credits.to_string_lossy(),
            "--from-json",
            &data.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("markers <!-- contributors:start --> ... <!-- contributors:end --> not found"));
    assert_eq!(fs::read_to_string(&credits).unwrap(), "hand-written\n");
}

/// `--help` and `-h` print what the Python tool's argparse printed (its command line now thoron-credits').
#[test]
fn test_help_is_the_python_help() {
    let expected = concat!(
        "usage: thoron-credits [-h] [--repo REPO] [--file FILE] [--from-json FROM_JSON]

",
        "Regenerate the upstream-contributor list in CREDITS.md from GitHub.

",
        "Rewrites only the text between <!-- contributors:start --> and <!-- contributors:end -->.
",
        "Anonymous contributors are credited by name only (their e-mail is never written). Bots are excluded.
",
        "    thoron-credits --repo Alex313031/thorium --file CREDITS.md [--from-json FILE]

",
        "options:
",
        "  -h, --help            show this help message and exit
",
        "  --repo REPO
",
        "  --file FILE
",
        "  --from-json FROM_JSON
",
        "                        use a saved contributors JSON instead of calling
",
        "                        GitHub
",
    );
    for flag in ["--help", "-h"] {
        let output = Command::new(PROGRAM).arg(flag).env_remove("COLUMNS").output().unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"), expected);
    }
}

/// A wrong command line ends as argparse ends it: the usage and the error on stderr, exit status 2.
#[test]
fn test_wrong_arguments_as_python() {
    let output = Command::new(PROGRAM)
        .arg("--bogus")
        .env_remove("COLUMNS")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "usage: thoron-credits [-h] [--repo REPO] [--file FILE] [--from-json FROM_JSON]\nthoron-credits: error: \
         unrecognized arguments: --bogus\n"
    );
}
