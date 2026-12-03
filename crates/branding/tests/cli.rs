// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program's arguments. No browser is started here: a browser that is not there is named instead.

use std::process::{Command, Output};

use thoron_common::python::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-branding");

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

#[test]
fn wrong_arguments_are_refused_with_status_2() {
    assert_eq!(run(&[]).status.code(), Some(2));
    assert_eq!(run(&["paint"]).status.code(), Some(2));
    let output = run(&["export-icons", "--svg", "a.svg"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("the following arguments are required: --out"));
    let output = run(&["export-icons", "--svg", "a.svg", "--out", "o", "--sizes", "big"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("argument --sizes: invalid int value: 'big'"));
    assert_eq!(run(&["wordmark", "--browser", "b.exe"]).status.code(), Some(2));
    // wordmark takes no --browser
}

#[test]
fn a_browser_that_is_not_there_stops_it_before_anything_is_drawn() {
    let tmp = TempDir::new("thoron-branding-cli-").unwrap();
    let out = tmp.path().join("out");
    let missing = tmp.path().join("no-browser.exe");
    let logo = concat!(env!("CARGO_MANIFEST_DIR"), "/../../branding/thoron/thoron-logo.svg");
    let output = run(&[
        "social",
        "--svg",
        logo,
        "--out",
        &out.to_string_lossy(),
        "--browser",
        &missing.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    // the SVG is written before the browser is asked for its PNG, as the Python tool did
    assert!(out.join("thoron-social-preview.svg").is_file());
    assert!(!out.join("thoron-social-preview.png").exists());
}

#[test]
fn help_shows_what_each_command_does() {
    let output = run(&["wordmark", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("Thoron wordmark (logo + \"thoron\")"));
}
