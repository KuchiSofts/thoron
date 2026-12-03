// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its commands, their output and exit status. Nothing here goes to the
//! network.

use std::fs;
use std::process::{Command, Output};

use thoron_common::python::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-docs");

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn check_refuses_a_folder_without_a_readme() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    let output = run(&["check", "--root", &root]);
    assert_eq!(output.status.code(), Some(2));
    let shown = thoron_common::paths::path_str(&root);
    assert_eq!(
        stdout(&output),
        format!("check_docs: {shown} has no README.md; pass --root <repository root>\n")
    );
}

#[test]
fn check_counts_the_problems_and_fails_on_one() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    fs::write(tmp.path().join("README.md"), "# ok\n").unwrap();
    let output = run(&["check", "--root", &root]);
    assert_eq!(
        (output.status.code(), stdout(&output)),
        (Some(0), "check_docs: 0 problem(s)\n".to_string())
    );
    fs::write(tmp.path().join("README.md"), "# ok \u{2014} no\n").unwrap();
    let output = run(&["check", &format!("--root={root}")]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "README.md:1: long dash, use '-' (house style)\ncheck_docs: 1 problem(s)\n"
    );
}

#[test]
fn roadmap_checks_and_writes_the_readme() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    fs::write(
        tmp.path().join("ROADMAP.md"),
        "Last updated: 2026-12-01\n## P0 - x\n- [ ] **P0.1** one\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("README.md"),
        "<!-- roadmap:start -->\n<!-- roadmap:end -->\n",
    )
    .unwrap();
    let output = run(&["roadmap", "--root", &root, "--check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "README roadmap section is out of date\n");
    let output = run(&["roadmap", "--root", &root]);
    assert_eq!(
        (output.status.code(), stdout(&output)),
        (Some(0), "README.md roadmap section updated\n".to_string())
    );
    let output = run(&["roadmap", "--root", &root, "--check"]);
    assert_eq!(
        (output.status.code(), stdout(&output)),
        (Some(0), "README roadmap section is current\n".to_string())
    );
}

#[test]
fn a_readme_without_markers_stops_the_roadmap() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    fs::write(tmp.path().join("ROADMAP.md"), "## P0 - x\n- [ ] **P0.1** one\n").unwrap();
    fs::write(tmp.path().join("README.md"), "no markers\n").unwrap();
    let output = run(&["roadmap", "--root", &root]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("README markers <!-- roadmap:start --> ... <!-- roadmap:end --> not found"));
    assert_eq!(
        fs::read_to_string(tmp.path().join("README.md")).unwrap(),
        "no markers\n"
    );
}

#[test]
fn wrong_arguments_are_refused_with_status_2() {
    assert_eq!(run(&[]).status.code(), Some(2));
    assert_eq!(run(&["nonsense"]).status.code(), Some(2));
    assert_eq!(run(&["check", "--nope"]).status.code(), Some(2));
    // publish-wiki needs --repo; without it nothing is cloned
    let output = run(&["publish-wiki", "--dry-run"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("the following arguments are required: --repo"));
    let help = run(&["publish-wiki", "--help"]);
    assert_eq!(help.status.code(), Some(0));
    assert!(stdout(&help).starts_with("Publish the project wiki"));
}
