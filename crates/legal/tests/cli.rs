// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The program itself, as a person runs it: its commands, what they print where, and their exit status.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use thoron_common::python::TempDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_thoron-legal");

fn run(args: &[&str]) -> Output {
    Command::new(PROGRAM).args(args).output().unwrap()
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// test_patch_licenses.py's test_runs_as_a_script: it runs, and it does not stop on a patch that is missing.
#[test]
fn test_runs_as_a_script() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let root = tmp.path();
    write(root, "patch_scripts/series/series", "[raspi] other/a.patch\n");
    write(root, "docs/PATCHES.md", "| Patch | Source |\n|---|---|\n");
    write(root, "credits.md", "| Project | Link | Licence |\n");
    let (tree, credits, out) = (root.to_string_lossy(), root.join("credits.md"), root.join("out.md"));
    let output = run(&[
        "patch-licenses",
        "--tree",
        &tree,
        "--credits",
        &credits.to_string_lossy(),
        "--out",
        &out.to_string_lossy(),
    ]);
    assert!(!String::from_utf8_lossy(&output.stderr).contains("panicked"));
    assert!(matches!(output.status.code(), Some(0 | 1)));
    let shown = thoron_common::paths::display(&out);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("1 patches; 1 UNKNOWN; 0 NOT STATED -> {shown}\n")
    );
    assert!(fs::read_to_string(&out)
        .unwrap()
        .contains("| `a.patch` | unknown | **UNKNOWN** | patch file missing |"));
}

/// test_unlicensed_patches.py's test_check_names_a_missing_record_and_main_reports, as the program prints it.
#[test]
fn test_check_names_a_missing_record_and_main_reports() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let output = run(&["unlicensed-patches", "check", "--repo", &tmp.path().to_string_lossy()]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "unlicensed patches: 0 without a licence, 1 problem(s)\n"
    );
    assert!(String::from_utf8_lossy(&output.stderr)
        .contains("unlicensed_patches: docs/legal/PATCH_LICENSES.md is not in the repository"));
}

#[test]
fn lint_names_problems_on_stderr_and_counts_them_on_stdout() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let root = tmp.path();
    write(root, "patch_scripts/series/series", "other/a.patch\nother/gone.patch\n");
    write(
        root,
        "other/a.patch",
        "Origin: x\nAuthor: x\nLicense: MIT\n\ndiff --git a/x b/x\n",
    );
    write(
        root,
        "origins.tsv",
        "patch\torigin\tlicense\tevidence\na.patch\tx\tBSD-3-Clause\te\n",
    );
    let research = root.join("origins.tsv");
    let output = run(&[
        "patch-headers",
        "lint",
        "--tree",
        &root.to_string_lossy(),
        "--research",
        &research.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "patch headers: 2 problem(s)\n");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "patch_headers: other/a.patch: header licence MIT differs from the research (BSD-3-Clause)\n\
         patch_headers: other/gone.patch: missing file\n"
    );
}

#[test]
fn a_research_file_that_breaks_the_rules_stops_it() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let root = tmp.path();
    write(root, "patch_scripts/series/series", "");
    write(
        root,
        "origins.tsv",
        "patch\torigin\tlicense\tevidence\na.patch\tx\tPublic-ish\te\n",
    );
    let research = root.join("origins.tsv");
    let output = run(&[
        "patch-headers",
        "lint",
        "--tree",
        &root.to_string_lossy(),
        "--research",
        &research.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("research line 2: licence 'Public-ish' is not an allowed id")
    );
}

#[test]
fn wrong_arguments_are_refused_with_status_2() {
    assert_eq!(run(&[]).status.code(), Some(2));
    assert_eq!(run(&["patch-headers"]).status.code(), Some(2));
    assert_eq!(run(&["patch-headers", "fix"]).status.code(), Some(2));
    assert_eq!(
        run(&["patch-headers", "add", "--tree", "t", "--research", "r"])
            .status
            .code(),
        Some(2)
    );
    assert_eq!(run(&["patch-licenses", "--tree", "t"]).status.code(), Some(2));
    assert_eq!(run(&["unlicensed-patches"]).status.code(), Some(2));
    assert_eq!(run(&["unlicensed-patches", "check", "--bogus"]).status.code(), Some(2));
}
