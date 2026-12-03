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
