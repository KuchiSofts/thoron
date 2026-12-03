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

/// The help of each tool, word for word what its Python's argparse printed (the command lines now this
/// program's).
#[test]
fn test_help_is_the_python_help() {
    let cases: [(&[&str], &str); 6] = [
        (
            &["patch-licenses", "--help"],
            concat!(
                "usage: thoron-legal patch-licenses [-h] --tree TREE --credits CREDITS --out\n",
                "                                   OUT [--source SOURCE] [--research RESEARCH]\n",
                "\n",
                "Licence inventory of every patch in an upstream patch series (ROADMAP L.1).\n",
                "\n",
                "Priority: `Origin:` / `License:` header lines in the patch; otherwise our audited research row\n",
                "(`--research`, a TSV: patch, origin, license, evidence); otherwise the patch's row in\n",
                "`docs/PATCHES.md`, matched against the project/licence table in `CREDITS.md`; otherwise UNKNOWN.\n",
                "A patch that draws on a project whose licence is not yet confirmed stays UNKNOWN (never guessed);\n",
                "one whose author publishes no licence at all is NOT STATED.\n",
                "    thoron-legal patch-licenses --tree <upstream tree> --credits CREDITS.md         --research tools/legal/patch_origins.tsv --out docs/legal/PATCH_LICENSES.md\n",
                "Exit status 1 while any patch is UNKNOWN or NOT STATED, or a research row names a patch not in the series.\n",
                "\n",
                "options:\n",
                "  -h, --help           show this help message and exit\n",
                "  --tree TREE\n",
                "  --credits CREDITS\n",
                "  --out OUT\n",
                "  --source SOURCE\n",
                "  --research RESEARCH  audited origins TSV (tools/legal/patch_origins.tsv)\n",
            ),
        ),
        (
            &["patch-headers", "--help"],
            concat!(
                "usage: thoron-legal patch-headers [-h] {lint,add} ...\n",
                "\n",
                "Origin, Author and License lines in every patch of the series (ROADMAP S.7).\n",
                "\n",
                "`lint` names every patch whose text before the first diff lacks one of the three lines, and every\n",
                "header whose licence differs from the audited research. `add` writes the lines into patches that have\n",
                "none, from the research in tools/legal/patch_origins.tsv (via patch_licenses.classify); an existing\n",
                "header is never changed.\n",
                "    thoron-legal patch-headers lint --tree <upstream tree> --research tools/legal/patch_origins.tsv\n",
                "    thoron-legal patch-headers add --tree <upstream tree> --credits CREDITS.md --research tools/legal/patch_origins.tsv\n",
                "\n",
                "positional arguments:\n",
                "  {lint,add}\n",
                "\n",
                "options:\n",
                "  -h, --help  show this help message and exit\n",
            ),
        ),
        (
            &["patch-headers", "lint", "--help"],
            concat!(
                "usage: thoron-legal patch-headers lint [-h] --tree TREE --research RESEARCH\n",
                "\n",
                "options:\n",
                "  -h, --help           show this help message and exit\n",
                "  --tree TREE\n",
                "  --research RESEARCH\n",
            ),
        ),
        (
            &["patch-headers", "add", "--help"],
            concat!(
                "usage: thoron-legal patch-headers add [-h] --tree TREE --research RESEARCH\n",
                "                                      --credits CREDITS\n",
                "\n",
                "options:\n",
                "  -h, --help           show this help message and exit\n",
                "  --tree TREE\n",
                "  --research RESEARCH\n",
                "  --credits CREDITS\n",
            ),
        ),
        (
            &["unlicensed-patches", "--help"],
            concat!(
                "usage: thoron-legal unlicensed-patches [-h] {check} ...\n",
                "\n",
                "The patches whose authors publish no licence stay out of the published source (ROADMAP L.1).\n",
                "\n",
                "Four records must agree, and `check` names every place where they do not:\n",
                "    docs/legal/PATCH_LICENSES.md       the inventory: its rows marked NOT STATED are the patches without a licence\n",
                "    tools/legal/patch_origins.tsv      the research: NOT STATED there and in the inventory for the same patches\n",
                "    source/UPSTREAM.json, overlay/     each of them is withheld (recorded by hash only) and not in the overlay;\n",
                "                                       nothing else is withheld except the files in OTHER_WITHHELD\n",
                "    docs/legal/UNLICENSED_PATCHES.md   each of them has a section with the decision\n",
                "A row marked UNKNOWN is a problem too. With `--tree` the patch series is read as well: every patch has a row\n",
                "in the inventory, and a patch header says NOT STATED for exactly these patches. With `--release` a patch that\n",
                "still has no licence is itself a problem, because a release may not carry it.\n",
                "    thoron-legal unlicensed-patches check [--repo <repository>] [--tree <series tree>] [--release]\n",
                "Exit status: 0 the records agree, 1 they do not.\n",
                "\n",
                "positional arguments:\n",
                "  {check}\n",
                "\n",
                "options:\n",
                "  -h, --help  show this help message and exit\n",
            ),
        ),
        (
            &["unlicensed-patches", "check", "--help"],
            concat!(
                "usage: thoron-legal unlicensed-patches check [-h] [--repo REPO] [--tree TREE]\n",
                "                                             [--release]\n",
                "\n",
                "options:\n",
                "  -h, --help   show this help message and exit\n",
                "  --repo REPO\n",
                "  --tree TREE  the patch series' tree; its patches and headers are read too\n",
                "  --release    a patch that still has no licence is a problem\n",
            ),
        ),
    ];
    for (args, expected) in cases {
        let output = Command::new(PROGRAM).args(args).env_remove("COLUMNS").output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            expected,
            "{args:?}"
        );
    }
    let output = Command::new(PROGRAM).arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("usage: thoron-legal [-h]"));
}

/// What stops a tool ends as Python's traceback ended: the exception's class and words, exit status 1. The JSON
/// that check cannot read is its one problem, in Python's json words.
#[test]
fn test_failures_as_python() {
    let tmp = TempDir::new("thoron-test-").unwrap();
    let root = tmp.path();
    write(root, "research.tsv", "x\ty\n");
    let research = root.join("research.tsv").to_string_lossy().into_owned();
    let tree = root.to_string_lossy().into_owned();
    let output = run(&["patch-headers", "lint", "--tree", &tree, "--research", &research]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "ValueError: research line 1: expected 4 tab-separated cells\n"
    );
    for (rel, text) in [
        ("docs/legal/PATCH_LICENSES.md", ""),
        ("tools/legal/patch_origins.tsv", ""),
        ("source/UPSTREAM.json", "{bad"),
        ("docs/legal/UNLICENSED_PATCHES.md", ""),
    ] {
        write(root, rel, text);
    }
    let output = run(&["unlicensed-patches", "check", "--repo", &tree]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n"),
        "unlicensed_patches: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)\n"
    );
}
