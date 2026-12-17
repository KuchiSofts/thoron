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
fn hidden_checks_a_list_and_fails_on_a_problem() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    let list = tmp.path().join("files.list");
    let list_arg = list.to_string_lossy().into_owned();
    fs::write(tmp.path().join("ok.txt"), "fine\n").unwrap();
    fs::write(tmp.path().join("bad.txt"), "pass\u{200b}word\n").unwrap();
    fs::write(&list, "ok.txt\n").unwrap();
    let output = run(&["hidden", "--root", &root, "--files-from", &list_arg]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output).lines().last(),
        Some("hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)")
    );
    fs::write(&list, "ok.txt\nbad.txt\n").unwrap();
    let output = run(&["hidden", &format!("--root={root}"), &format!("--files-from={list_arg}")]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output).lines().last(),
        Some("hidden: 2 file(s) read, 0 not text, 0 not read, 1 problem(s)")
    );
}

#[test]
fn hidden_requires_files_from_and_reports_a_list_error() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    let output = run(&["hidden", "--root", &root]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--files-from"));
    let missing = tmp.path().join("missing.list");
    let missing_arg = missing.to_string_lossy().into_owned();
    let output = run(&["hidden", "--root", &root, "--files-from", &missing_arg]);
    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(stderr.contains("missing.list"), "{stderr}");
}

#[test]
fn hidden_allow_missing_reports_a_missing_path() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    let list = tmp.path().join("files.list");
    let list_arg = list.to_string_lossy().into_owned();
    fs::write(&list, "gone.txt\n").unwrap();
    let output = run(&["hidden", "--root", &root, "--files-from", &list_arg]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stdout(&output),
        "problem: gone.txt: no such file\nhidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"
    );
    let output = run(&["hidden", "--root", &root, "--files-from", &list_arg, "--allow-missing"]);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        stdout(&output),
        "not read: gone.txt: no such file\nhidden: 0 file(s) read, 0 not text, 1 not read, 0 problem(s)\n"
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
    // argparse's help, as the Python tool printed it: the usage, the docstring, the options
    let help = stdout(&help).replace("\r\n", "\n");
    assert!(help.starts_with(
        "usage: thoron-docs publish-wiki [-h] --repo REPO [--source SOURCE] [--dry-run]\n\nPublish the project wiki"
    ));
    assert!(help.ends_with(
        "options:\n  -h, --help       show this help message and exit\n  --repo REPO      <owner>/<name> on GitHub\n  \
         --source SOURCE\n  --dry-run        show what would change; publish nothing\n"
    ));
}

/// What stops roadmap is the last line of the traceback the Python tool ended with, on stderr, exit status 1.
#[test]
fn roadmap_errors_are_python_s_last_traceback_lines() {
    let tmp = TempDir::new("thoron-docs-cli-").unwrap();
    let root = tmp.path().to_string_lossy().into_owned();
    fs::write(tmp.path().join("ROADMAP.md"), "## P0 - x\n- [ ] **P0.1** one\n").unwrap();
    fs::write(tmp.path().join("README.md"), "no markers\n").unwrap();
    let output = run(&["roadmap", "--root", &root]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "ValueError: README markers <!-- roadmap:start --> ... <!-- roadmap:end --> not found\n"
    );
    fs::write(
        tmp.path().join("README.md"),
        b"<!-- roadmap:start -->\xff<!-- roadmap:end -->",
    )
    .unwrap();
    let output = run(&["roadmap", "--root", &root, "--check"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "UnicodeDecodeError: 'utf-8' codec can't decode byte 0xff in position 22: invalid start byte\n"
    );
    fs::remove_file(tmp.path().join("README.md")).unwrap();
    let output = run(&["roadmap", "--root", &root]);
    assert!(String::from_utf8_lossy(&output.stderr)
        .starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"));
}
