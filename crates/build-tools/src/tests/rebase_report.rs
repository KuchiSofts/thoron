// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build rebase-report`.

use std::collections::BTreeSet;
use std::path::Path;

use super::{read, strings, GitRepo};
use crate::rebase_report as rr;

fn base() -> String {
    (1..=30).map(|i| format!("line {i}\n")).collect()
}

fn lines_with(changes: &[(usize, &str)]) -> String {
    (1..=30)
        .map(|i| {
            let line = changes
                .iter()
                .find(|(n, _)| *n == i)
                .map(|(_, t)| t.to_string())
                .unwrap_or(format!("line {i}"));
            format!("{line}\n")
        })
        .collect()
}

#[test]
fn test_parse_series_roots_conditions_and_comments() {
    let entries =
        rr::parse_series("# comment\n\nother/a.patch\nv8: other/b.patch\n[raspi] third_party/x: other/c.patch\n");
    let got: Vec<(String, String, Vec<String>)> =
        entries.into_iter().map(|e| (e.root, e.patch, e.conditions)).collect();
    assert_eq!(
        got,
        vec![
            (".".into(), "other/a.patch".into(), vec![]),
            ("v8".into(), "other/b.patch".into(), vec![]),
            ("third_party/x".into(), "other/c.patch".into(), strings(&["raspi"])),
        ]
    );
}

#[test]
fn test_selected_honours_conditions() {
    let entries = rr::parse_series("other/a.patch\n[raspi] other/c.patch\n");
    let names = |enabled: &[&str]| -> Vec<String> {
        let set: BTreeSet<String> = enabled.iter().map(|s| s.to_string()).collect();
        rr::select(&entries, &set).into_iter().map(|e| e.patch).collect()
    };
    assert_eq!(names(&[]), strings(&["other/a.patch"]));
    assert_eq!(names(&["raspi"]), strings(&["other/a.patch", "other/c.patch"]));
}

struct Report {
    src: GitRepo,
    tree: GitRepo,
}

impl Report {
    fn new() -> Report {
        let src = GitRepo::new(); // stands in for the Chromium checkout
        let tree = GitRepo::new(); // stands in for the upstream Thorium tree
        src.write("f.txt", base().as_bytes());
        src.write("g.txt", base().as_bytes());
        src.commit("base");
        Report { src, tree }
    }

    /// A git patch turning `before` into `after`, created in a scratch commit and then undone.
    fn make_patch(&self, name: &str, rel: &str, before: &str, after: &str) -> String {
        self.src.write(rel, before.as_bytes());
        self.src.git(&["add", "-A"]);
        self.src.git(&["commit", "-q", "--allow-empty", "-m", "scratch before"]);
        self.src.write(rel, after.as_bytes());
        let patch = self.src.git(&["diff"]) + "\n";
        self.src.git(&["reset", "-q", "--hard", "HEAD~1"]);
        self.tree.write(&format!("other/{name}"), patch.as_bytes());
        format!("other/{name}")
    }

    fn run_report(&self, series_text: &str) -> Vec<rr::Row> {
        self.tree.write("patch_scripts/series/series", series_text.as_bytes());
        rr::check_series(&self.tree.path, &self.src.path, &BTreeSet::new()).expect("report")
    }
}

fn statuses(rows: &[rr::Row]) -> Vec<String> {
    rows.iter().map(|r| r.status.clone()).collect()
}

#[test]
fn test_statuses_applied_fuzz_rejected_and_already_applied() {
    let r = Report::new();
    let clean = r.make_patch("clean.patch", "f.txt", &base(), &lines_with(&[(5, "changed 5")]));
    // made against a tree whose line 13 differed; line 13 is outer context for a change at line 15
    let fuzz = r.make_patch(
        "fuzz.patch",
        "g.txt",
        &lines_with(&[(13, "old 13")]),
        &lines_with(&[(13, "old 13"), (15, "changed 15")]),
    );
    let rejected = r.make_patch(
        "rejected.patch",
        "f.txt",
        &lines_with(&[(25, "something else")]),
        &lines_with(&[(25, "new 25")]),
    );
    let already = r.make_patch("already.patch", "g.txt", &lines_with(&[(28, "x")]), &base());
    let rows = r.run_report(&([clean, fuzz, rejected, already].join("\n") + "\n"));
    assert_eq!(
        statuses(&rows),
        strings(&["applied", "fuzz", "rejected", "already applied"])
    );
    assert!(rows[2].detail.contains("f.txt"));
}

#[test]
fn test_patches_can_change_upstream_overlay_files() {
    // setup.py copies <tree>/src/<component>/... into the checkout before the series runs
    let r = Report::new();
    let overlay = "chrome/browser/overlay_only.h";
    r.tree.write(&format!("src/{overlay}"), base().as_bytes());
    let patch = r.make_patch("overlay.patch", overlay, &base(), &lines_with(&[(5, "changed 5")]));
    let rows = r.run_report(&(patch + "\n"));
    assert_eq!(rows[0].status, "applied", "{}", rows[0].detail);
    assert!(!r.src.file(overlay).exists()); // still nothing written to the checkout
}

#[test]
fn test_report_writes_no_objects_into_the_checkout() {
    let r = Report::new();
    let before = r.src.git(&["count-objects", "-v"]);
    let clean = r.make_patch("clean.patch", "f.txt", &base(), &lines_with(&[(5, "changed 5")]));
    let after_make = r.src.git(&["count-objects", "-v"]);
    r.run_report(&(clean + "\n"));
    assert_eq!(r.src.git(&["count-objects", "-v"]), after_make);
    assert!(!before.is_empty());
}

#[test]
fn test_series_applies_cumulatively() {
    let r = Report::new();
    let first = r.make_patch("first.patch", "f.txt", &base(), &lines_with(&[(10, "first")]));
    let second = r.make_patch(
        "second.patch",
        "f.txt",
        &lines_with(&[(10, "first")]),
        &lines_with(&[(10, "second")]),
    );
    let rows = r.run_report(&format!("{first}\n{second}\n"));
    assert_eq!(statuses(&rows), strings(&["applied", "applied"]));
}

#[test]
fn test_report_never_touches_the_working_tree() {
    let r = Report::new();
    let clean = r.make_patch("clean.patch", "f.txt", &base(), &lines_with(&[(5, "changed 5")]));
    r.run_report(&(clean + "\n"));
    assert_eq!(read(&r.src.file("f.txt")), base());
    assert_eq!(r.src.git(&["status", "--porcelain"]), "");
}

#[test]
fn test_missing_patch_and_missing_root_are_reported() {
    let r = Report::new();
    let rows = r.run_report("other/nope.patch\nno_such_dir: other/nope2.patch\n");
    assert_eq!(statuses(&rows), strings(&["missing", "missing"]));
}

#[test]
fn test_render_summarises_and_lists_every_patch() {
    let row = |patch: &str, root: &str, status: &str, detail: &str| rr::Row {
        patch: patch.into(),
        root: root.into(),
        status: status.into(),
        detail: detail.into(),
    };
    let rows = vec![
        row("other/a.patch", ".", "applied", ""),
        row("other/b.patch", "v8", "rejected", "error: patch failed: x.cc:3"),
    ];
    let text = rr::render(&rows, "Thorium M156 series", "158.0.8127.30");
    assert!(text.contains("applied: 1"));
    assert!(text.contains("rejected: 1"));
    assert!(text.contains("`other/b.patch`"));
    assert!(text.contains("158.0.8127.30"));
}

#[test]
fn test_main_writes_report_and_exit_code() {
    let r = Report::new();
    let clean = r.make_patch("clean.patch", "f.txt", &base(), &lines_with(&[(5, "changed 5")]));
    r.tree.write("patch_scripts/series/series", (clean + "\n").as_bytes());
    let out = r.tree.path.join("report.md");
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let args = strings(&[
        "--tree",
        &path(&r.tree.path),
        "--src",
        &path(&r.src.path),
        "--out",
        &path(&out),
        "--chromium",
        "1.2.3.4",
    ]);
    assert_eq!(rr::main("thoron-build rebase-report", &args), 0);
    assert!(read(&out).contains("other/clean.patch"));
}
