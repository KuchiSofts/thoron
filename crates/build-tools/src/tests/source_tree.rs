// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build source-tree`: an upstream repository with three patches; our branch changes one,
//! removes one and adds one.

use std::fs;
use std::path::{Path, PathBuf};

use super::{read, strings, write, GitRepo, Temp};
use crate::py;
use crate::source_tree as st;
use thoron_common::pyjson::{self, Style, Value};

const CRLF: &[u8] = b"line one\r\nline two\r\n";

struct Fixture {
    repo: GitRepo,
    base: String,
    tree: String,
    tmp: Temp,
    source: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let repo = GitRepo::new();
        repo.write("other/keep.patch", b"upstream keeps this\n");
        repo.write("other/change.patch", b"upstream version\n");
        repo.write("other/drop.patch", b"we leave this out\n");
        repo.write("src/overlay.cc", b"int upstream();\n");
        let base = repo.commit("upstream");
        repo.write("other/change.patch", b"our version\n");
        repo.remove("other/drop.patch");
        repo.write("other/ks-new.patch", CRLF);
        repo.git(&["config", "core.fileMode", "false"]); // the mode comes from the index, as on Windows
        repo.write("tools/run.sh", b"#!/bin/sh\n");
        repo.add_entry("tools/run.sh", b"#!/bin/sh\n", "100755");
        repo.git(&["add", "-A", "other"]);
        repo.commit_index("ours");
        let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
        let tmp = Temp::new("thoron-test-");
        let source = tmp.path().join("source");
        Fixture {
            repo,
            base,
            tree,
            tmp,
            source,
        }
    }

    fn export(&self) -> crate::py::Result<Value> {
        st::export(
            &self.repo.path,
            &self.base,
            &self.source,
            "158.0.1.2",
            "https://example.org/upstream.git",
            &[],
        )
    }

    fn export_withholding(&self) -> crate::py::Result<Value> {
        st::export(
            &self.repo.path,
            &self.base,
            &self.source,
            "158.0.1.2",
            "https://example.org/upstream.git",
            &strings(&["other/change.patch"]),
        )
    }

    fn overlay_files(&self) -> Vec<String> {
        files_of(&self.source.join("overlay"))
    }

    fn verify(&self) -> crate::py::Result<String> {
        st::verify(&self.repo.path, &self.source)
    }
}

fn files_of(root: &Path) -> Vec<String> {
    let mut files: Vec<String> = py::rglob(root)
        .into_iter()
        .filter(|(_, f)| *f)
        .map(|(p, _)| py::as_posix(&py::relative_to(&p, root).unwrap()))
        .collect();
    files.sort();
    files
}

fn source_error(result: crate::py::Result<impl std::fmt::Debug>) -> String {
    let failure = result.expect_err("refused");
    assert!(failure.is("SourceError"), "{failure:?}");
    failure.message
}

fn record(source: &Path) -> Value {
    pyjson::loads(&read(&source.join("UPSTREAM.json"))).unwrap()
}

// --- export --------------------------------------------------------------------------------------------------------

#[test]
fn test_export_holds_only_what_we_add_or_change() {
    let f = Fixture::new();
    f.export().unwrap();
    assert_eq!(
        f.overlay_files(),
        strings(&["other/change.patch", "other/ks-new.patch", "tools/run.sh"])
    );
    assert_eq!(
        fs::read(f.source.join("overlay/other/change.patch")).unwrap(),
        b"our version\n"
    );
    assert_eq!(
        py::split(&read(&f.source.join("REMOVED.txt"))),
        vec!["other/drop.patch"]
    );
}

#[test]
fn test_export_keeps_every_byte() {
    let f = Fixture::new();
    f.export().unwrap();
    assert_eq!(fs::read(f.source.join("overlay/other/ks-new.patch")).unwrap(), CRLF);
}

#[test]
fn test_export_records_where_it_came_from_and_what_it_makes() {
    let f = Fixture::new();
    let info = f.export().unwrap();
    let on_disk = record(&f.source);
    assert_eq!(info, on_disk);
    assert_eq!(on_disk.get("commit"), Some(&Value::str(&f.base)));
    assert_eq!(on_disk.get("tree"), Some(&Value::str(&f.tree)));
    assert_eq!(on_disk.get("chromium"), Some(&Value::str("158.0.1.2")));
    assert_eq!(
        on_disk.get("repository"),
        Some(&Value::str("https://example.org/upstream.git"))
    );
    assert_eq!(
        on_disk.get("executable"),
        Some(&Value::List(vec![Value::str("tools/run.sh")]))
    );
}

#[test]
fn test_export_again_drops_what_is_no_longer_ours() {
    let f = Fixture::new();
    f.export().unwrap();
    let stale = f.source.join("overlay/other/old.patch");
    fs::write(&stale, b"left from an earlier export\n").unwrap();
    f.export().unwrap();
    assert!(!stale.exists());
}

#[test]
fn test_export_refuses_uncommitted_changes() {
    let f = Fixture::new();
    f.repo.write("other/keep.patch", b"edited, not committed\n");
    assert!(source_error(f.export()).contains("uncommitted"));
}

#[test]
fn test_export_never_writes_outside_its_folder() {
    let f = Fixture::new();
    fs::create_dir(&f.source).unwrap();
    write(
        &f.source.join("NOTES.md"),
        py::platform_newlines("ours, not the tool's\n"),
    );
    f.export().unwrap();
    assert!(f.source.join("NOTES.md").is_file()); // only overlay/, REMOVED.txt, UPSTREAM.json
}

// --- a file that must not be published (credentials that are not ours) --------------------------------------------

#[test]
fn test_a_withheld_file_is_recorded_by_hash_and_never_written() {
    let f = Fixture::new();
    let info = f.export_withholding().unwrap();
    assert_eq!(f.overlay_files(), strings(&["other/ks-new.patch", "tools/run.sh"]));
    let blob = f.repo.git(&["rev-parse", "HEAD:other/change.patch"]);
    assert_eq!(
        info.get("withheld"),
        Some(&Value::Map(
            vec![("other/change.patch".into(), Value::from(blob))].into()
        ))
    );
    let everything: Vec<u8> = py::rglob(&f.source)
        .into_iter()
        .filter(|(_, file)| *file)
        .flat_map(|(p, _)| fs::read(p).unwrap())
        .collect();
    assert!(!everything.windows(b"our version".len()).any(|w| w == b"our version"));
}

#[test]
fn test_the_tree_still_verifies_with_a_withheld_file() {
    let f = Fixture::new();
    f.export_withholding().unwrap();
    assert_eq!(f.verify().unwrap(), f.tree);
    let mut info = record(&f.source);
    let mut withheld = info.get("withheld").cloned().unwrap();
    withheld.set("other/change.patch", Value::str(&"0".repeat(40)));
    info.set("withheld", withheld);
    write(
        &f.source.join("UPSTREAM.json"),
        pyjson::dumps(&info, Style::default().indent(2)),
    );
    assert!(f.verify().is_err_and(|e| e.is("SourceError")));
}

#[test]
fn test_materialize_writes_a_withheld_file_only_where_its_content_exists() {
    let f = Fixture::new();
    f.export_withholding().unwrap();
    let out = f.tmp.path().join("tree");
    st::materialize(&f.repo.path, &f.source, &out).unwrap(); // this clone has the content
    assert_eq!(fs::read(out.join("other/change.patch")).unwrap(), b"our version\n");
    let elsewhere = GitRepo::new(); // a clone of upstream alone has not
    elsewhere.git(&["fetch", "-q", &f.repo.path.to_string_lossy(), &f.base]);
    let tree2 = f.tmp.path().join("tree2");
    let message = source_error(st::materialize(&elsewhere.path, &f.source, &tree2));
    assert!(message.contains("withheld"));
    assert!(message.contains("other/change.patch"));
    assert!(!(tree2.exists() && fs::read_dir(&tree2).unwrap().next().is_some()));
    assert_eq!(st::verify(&elsewhere.path, &f.source).unwrap(), f.tree); // the record still checks
}

#[test]
fn test_withholding_a_file_that_is_not_ours_is_refused() {
    let f = Fixture::new();
    let result = st::export(
        &f.repo.path,
        &f.base,
        &f.source,
        "1",
        "r",
        &strings(&["other/keep.patch"]),
    );
    source_error(result);
}

// --- verify --------------------------------------------------------------------------------------------------------

#[test]
fn test_verify_accepts_what_export_wrote() {
    let f = Fixture::new();
    f.export().unwrap();
    assert_eq!(f.verify().unwrap(), f.tree);
}

#[test]
fn test_verify_notices_a_changed_overlay_file() {
    let f = Fixture::new();
    f.export().unwrap();
    fs::write(f.source.join("overlay/other/change.patch"), b"tampered\n").unwrap();
    assert!(source_error(f.verify()).contains("does not match"));
}

#[test]
fn test_verify_notices_an_extra_or_a_missing_file() {
    let f = Fixture::new();
    f.export().unwrap();
    fs::write(f.source.join("overlay/other/extra.patch"), b"sneaked in\n").unwrap();
    source_error(f.verify());
    fs::remove_file(f.source.join("overlay/other/extra.patch")).unwrap();
    fs::write(f.source.join("REMOVED.txt"), b"").unwrap();
    source_error(f.verify());
}

#[test]
fn test_verify_compares_raw_bytes_whatever_the_tree_says_about_line_endings() {
    let f = Fixture::new();
    let repo = GitRepo::new(); // upstream asks git to normalise patches
    repo.write(".gitattributes", b"*.patch text eol=lf\n");
    let base = repo.commit("upstream");
    repo.add_entry("other/ks-crlf.patch", CRLF, "100644"); // our patch keeps its CRLF lines: stored as they are
    repo.commit_index("ours");
    let tree = repo.git(&["rev-parse", "HEAD^{tree}"]);
    let source = f.tmp.path().join("by-hand");
    write(&source.join("overlay").join("other").join("ks-crlf.patch"), CRLF);
    fs::write(source.join("REMOVED.txt"), b"").unwrap();
    let record = format!(r#"{{"commit": "{base}", "tree": "{tree}", "executable": []}}"#);
    fs::write(source.join("UPSTREAM.json"), record).unwrap();
    assert_eq!(st::verify(&repo.path, &source).unwrap(), tree);
}

#[test]
fn test_verify_needs_the_pinned_commit() {
    let f = Fixture::new();
    f.export().unwrap();
    let other = GitRepo::new();
    other.write("x", b"x\n");
    other.commit("something else");
    assert!(source_error(st::verify(&other.path, &f.source)).contains("pinned"));
}

#[test]
fn test_paths_that_leave_the_tree_are_refused() {
    let f = Fixture::new();
    f.export().unwrap();
    for bad in ["../outside.txt", "/abs.txt", "other/../../x", "C:/x"] {
        write(
            &f.source.join("REMOVED.txt"),
            py::platform_newlines(&format!("{bad}\n")),
        );
        let message = source_error(f.verify());
        assert!(message.contains("path"), "{bad}: {message}");
    }
}

#[test]
fn test_verify_leaves_the_upstream_checkout_alone() {
    let f = Fixture::new();
    f.export().unwrap();
    let before = (
        f.repo.git(&["status", "--porcelain"]),
        f.repo.git(&["rev-parse", "HEAD"]),
    );
    f.verify().unwrap();
    assert_eq!(
        (
            f.repo.git(&["status", "--porcelain"]),
            f.repo.git(&["rev-parse", "HEAD"])
        ),
        before
    );
}

// --- materialize ---------------------------------------------------------------------------------------------------

#[test]
fn test_materialize_gives_the_exact_tree() {
    let f = Fixture::new();
    f.export().unwrap();
    let out = f.tmp.path().join("tree");
    st::materialize(&f.repo.path, &f.source, &out).unwrap();
    assert_eq!(
        files_of(&out),
        strings(&[
            "other/change.patch",
            "other/keep.patch",
            "other/ks-new.patch",
            "src/overlay.cc",
            "tools/run.sh"
        ])
    );
    assert_eq!(fs::read(out.join("other/change.patch")).unwrap(), b"our version\n");
    assert_eq!(fs::read(out.join("other/ks-new.patch")).unwrap(), CRLF);
    assert_eq!(
        fs::read(out.join("other/keep.patch")).unwrap(),
        b"upstream keeps this\n"
    );
}

#[test]
fn test_materialize_refuses_a_folder_that_holds_something() {
    let f = Fixture::new();
    f.export().unwrap();
    let out = f.tmp.path().join("tree");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("mine.txt"), b"keep\n").unwrap();
    source_error(st::materialize(&f.repo.path, &f.source, &out));
    let names: Vec<String> = fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into())
        .collect();
    assert_eq!(names, strings(&["mine.txt"]));
}

#[test]
fn test_materialize_writes_nothing_when_the_source_does_not_verify() {
    let f = Fixture::new();
    f.export().unwrap();
    fs::write(f.source.join("overlay/other/change.patch"), b"tampered\n").unwrap();
    let out = f.tmp.path().join("tree");
    source_error(st::materialize(&f.repo.path, &f.source, &out));
    assert!(!(out.exists() && fs::read_dir(&out).unwrap().next().is_some()));
}

// --- command line --------------------------------------------------------------------------------------------------

#[test]
fn test_command_line_round_trip() {
    let f = Fixture::new();
    let (repo, source) = (
        f.repo.path.to_string_lossy().into_owned(),
        f.source.to_string_lossy().into_owned(),
    );
    let prog = "thoron-build source-tree";
    let export = strings(&[
        "export",
        "--tree",
        &repo,
        "--base",
        &f.base,
        "--out",
        &source,
        "--chromium",
        "158.0.1.2",
        "--repository",
        "https://example.org/upstream.git",
    ]);
    assert_eq!(st::main(prog, &export), 0);
    let verify = strings(&["verify", "--upstream", &repo, "--source", &source]);
    assert_eq!(st::main(prog, &verify), 0);
    fs::write(f.source.join("overlay/other/change.patch"), b"tampered\n").unwrap();
    assert_eq!(st::main(prog, &verify), 1);
    // the record names the tree it makes (what the program prints for verify)
    assert_eq!(record(&f.source).get("tree"), Some(&Value::str(&f.tree)));
}

#[test]
fn test_safe_paths_as_pathlib_reads_them() {
    for good in ["a", "other/x.patch", "a b/c"] {
        assert_eq!(st::safe(good).unwrap(), good);
    }
    for bad in [
        "", "a/", "a//b", "./a", "a/./b", "/a", "//a", "../a", "a/../b", "C:/x", "a\\b",
    ] {
        assert!(st::safe(bad).is_err_and(|f| f.is("SourceError")), "{bad}");
    }
    assert!(st::safe(".").is_err_and(|f| f.is("IndexError")));
}

// --- upstream's setup.py --------------------------------------------------------------------------------------------

#[test]
fn test_upstreams_setup_py_is_left_out_only_while_it_is_the_one_ours_was_written_from() {
    let repo = GitRepo::new();
    repo.write(
        "setup.py",
        b"print('a setup that upstream changed')
",
    );
    repo.write(
        "keep.txt", b"kept
",
    );
    let base = repo.commit("upstream");
    repo.write(
        "ours.txt", b"ours
",
    );
    repo.commit("ours");
    let tmp = Temp::new("thoron-test-");
    let source = tmp.path().join("source");
    let export = |source: &Path| {
        st::export(
            &repo.path,
            &base,
            source,
            "158.0.1.2",
            "https://example.org/upstream.git",
            &[],
        )
    };
    // kept as upstream has it: there is nothing to check
    export(&source).unwrap();
    st::verify(&repo.path, &source).unwrap();

    // left out in the source folder: the pinned commit carries another setup.py than ours was written from
    write(
        &source.join("REMOVED.txt"),
        "setup.py
",
    );
    let message = source_error(st::verify(&repo.path, &source));
    assert!(
        message.starts_with("upstream's setup.py is not the one thoron-build setup was written from (blob "),
        "{message}"
    );
    assert!(message.contains(crate::setup::UPSTREAM_SETUP_BLOB));
    assert!(message.contains("crates/build-tools/src/setup.rs"));
    let out = tmp.path().join("out");
    source_error(st::materialize(&repo.path, &source, &out));
    assert!(!out.exists() || fs::read_dir(&out).unwrap().next().is_none());

    // left out in the work tree: the export stops before it writes anything
    repo.remove("setup.py");
    repo.commit("ours, without upstream's setup.py");
    let second = tmp.path().join("second");
    let message = source_error(export(&second));
    assert!(message.starts_with("upstream's setup.py is not the one"), "{message}");
    assert!(!second.join("UPSTREAM.json").exists());
}

#[test]
fn test_a_setup_py_that_upstream_no_longer_has_is_noticed() {
    let fixture = Fixture::new();
    fixture.export().unwrap();
    let removed = fixture.source.join("REMOVED.txt");
    write(
        &removed,
        format!(
            "{}setup.py
",
            read(&removed)
        ),
    );
    let message = source_error(fixture.verify());
    assert!(
        message.starts_with("upstream has no setup.py at the pinned commit"),
        "{message}"
    );
}
