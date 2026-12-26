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
    let output = run(&[
        "wordmark",
        "--svg",
        "a.svg",
        "--small-svg",
        "b.svg",
        "--out",
        "o",
        "--sizes",
        "22",
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("unrecognized arguments: --sizes 22"));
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
    // wordmark asks the browser it is given too, not one it finds
    let out = tmp.path().join("wordmark");
    let small = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../branding/thoron/thoron-logo-small.svg"
    );
    let output = run(&[
        "wordmark",
        "--svg",
        logo,
        "--small-svg",
        small,
        "--out",
        &out.to_string_lossy(),
        "--browser",
        &missing.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(out.is_dir() && !out.join("thoron_wordmark.png").exists());
}

#[test]
fn help_shows_what_each_command_does() {
    let output = run(&["wordmark", "--help"]);
    assert_eq!(output.status.code(), Some(0));
    let help = String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    // argparse's help: the usage, then the Python tool's docstring
    assert!(help.starts_with(
        "usage: thoron-branding wordmark [-h] --svg SVG --small-svg SMALL_SVG --out OUT\n                                [--browser BROWSER]\n\nThoron wordmark (logo + \"thoron\")"
    ));
}

/// The errors end the program as the Python tools' tracebacks did: their last line, exit status 1.
#[test]
fn errors_are_python_s_last_traceback_lines() {
    let tmp = TempDir::new("thoron-branding-cli-").unwrap();
    let logo = tmp.path().join("logo.svg");
    std::fs::write(&logo, "<svg viewBox=\"0 0 10 10\"></svg>").unwrap();
    let missing = tmp.path().join("no-browser.exe");
    let out = tmp.path().join("out");
    let (logo, missing, out) = (logo.to_string_lossy(), missing.to_string_lossy(), out.to_string_lossy());
    let output = run(&["social", "--svg", &logo, "--out", &out, "--browser", &missing]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "ValueError: the logo SVG must have viewBox 0 0 512 512\n"
    );
    let output = run(&[
        "social",
        "--svg",
        &format!("{logo}.gone"),
        "--out",
        &out,
        "--browser",
        &missing,
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr)
        .starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"));
}
