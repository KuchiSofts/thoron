// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-audit patch-delta`, ported from the Python tool's.

use thoron_common::json::Json;

use super::gitfixture::GitRepo;
use crate::patch_delta::{self, Entry};

const PATCH: &str = "diff --git a/ui/menu.cc b/ui/menu.cc
index 1111111..2222222 100644
--- a/ui/menu.cc
+++ b/ui/menu.cc
@@ -10,3 +10,3 @@ void Show() {
   int a = 1;
-  int delay = 400;
+  int delay = 1;
   int b = 2;
";
/// The same change after upstream moved to a newer Chromium: other offsets, index line and context.
const REFRESHED: &str = "diff --git a/ui/menu.cc b/ui/menu.cc
index 3333333..4444444 100644
--- a/ui/menu.cc
+++ b/ui/menu.cc
@@ -42,3 +42,3 @@ void ShowMenu() {
   int first = 1;
-  int delay = 400;
+  int delay = 1;
   int b = 2;
";

fn changed() -> String {
    REFRESHED.replace("+  int delay = 1;", "+  int delay = 0;")
}

struct Case {
    repo: GitRepo,
    base: String,
}

fn set_up() -> Case {
    let repo = GitRepo::new();
    repo.write("other/menu.patch", PATCH.as_bytes());
    repo.write("README.md", b"text\n");
    let base = repo.commit("base");
    Case { repo, base }
}

impl Case {
    fn delta_of(&self, base: Option<&str>, target: &str, paths: &[&str]) -> Result<Vec<Entry>, crate::py::PyError> {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        patch_delta::compare(&self.repo.dir, base.unwrap_or(&self.base), target, &paths)
    }

    fn delta(&self) -> Vec<Entry> {
        self.delta_of(None, "HEAD", &[]).unwrap()
    }
}

fn pair(inner: &str, line: &str) -> (String, String) {
    (inner.to_string(), line.to_string())
}

#[test]
fn test_refreshed_patch_is_the_same_change() {
    let t = set_up();
    t.repo.write("other/menu.patch", REFRESHED.as_bytes());
    t.repo.write("README.md", b"other text\n"); // not a patch: not listed
    t.repo.commit("refresh");
    assert_eq!(
        t.delta(),
        [Entry {
            path: "other/menu.patch".into(),
            state: "same".into(),
            gained: vec![],
            lost: vec![],
        }]
    );
}

#[test]
fn test_changed_inner_line_is_reported_with_its_file() {
    let t = set_up();
    t.repo.write("other/menu.patch", changed().as_bytes());
    t.repo.commit("change");
    let entries = t.delta();
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.state, "changed");
    assert_eq!(entry.gained, [pair("ui/menu.cc", "+  int delay = 0;")]);
    assert_eq!(entry.lost, [pair("ui/menu.cc", "+  int delay = 1;")]);
}

#[test]
fn test_added_and_deleted_patches_are_listed() {
    let t = set_up();
    t.repo.remove("other/menu.patch");
    t.repo.write("other/new.patch", PATCH.as_bytes());
    t.repo.commit("swap");
    let states: Vec<(String, String)> = t.delta().into_iter().map(|e| (e.path, e.state)).collect();
    assert_eq!(
        states,
        [pair("other/menu.patch", "deleted"), pair("other/new.patch", "added")]
    );
}

#[test]
fn test_header_like_line_inside_a_hunk_does_not_hide_a_change() {
    // An added line "++ b/x" shows as "+++ b/x" and a removed "-- a/x" as "--- a/x"; both are content.
    let t = set_up();
    let body = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,2 @@\n keep\n--- a/old\n+++ b/evil\n";
    t.repo.write("other/tricky.patch", body.as_bytes());
    let base2 = t.repo.commit("tricky");
    t.repo.write(
        "other/tricky.patch",
        body.replace("+++ b/evil", "+++ b/evil2").as_bytes(),
    );
    t.repo.commit("tricky changed");
    let entries = t.delta_of(Some(&base2), "HEAD", &[]).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "changed");
    assert_eq!(entries[0].gained, [pair("a.txt", "+++ b/evil2")]);
}

#[test]
fn test_change_outside_the_hunks_is_not_called_the_same() {
    // A binary patch has no hunks; its payload must still count.
    let t = set_up();
    let binary = "diff --git a/x.bin b/x.bin\nindex 1111111..2222222 100644\nGIT binary patch\nliteral 4\nLc${NkWMxY\n";
    t.repo.write("other/bin.patch", binary.as_bytes());
    let base2 = t.repo.commit("binary patch");
    t.repo
        .write("other/bin.patch", binary.replace("Lc${NkWMxY", "Lc${NkWMxZ").as_bytes());
    t.repo.commit("binary patch changed");
    let entries = t.delta_of(Some(&base2), "HEAD", &[]).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "changed");
    assert_eq!(entries[0].gained, [pair("x.bin", "Lc${NkWMxZ")]);
    assert_eq!(entries[0].lost, [pair("x.bin", "Lc${NkWMxY")]);
}

#[test]
fn test_crlf_patch_compares_like_lf() {
    let t = set_up();
    t.repo
        .write("other/menu.patch", REFRESHED.replace('\n', "\r\n").as_bytes());
    t.repo.commit("crlf refresh");
    assert_eq!(t.delta()[0].state, "same");
}

#[test]
fn test_trees_and_path_filter_compare_an_overlay_with_upstream() {
    let t = set_up();
    t.repo.write("source/overlay/other/menu.patch", changed().as_bytes());
    t.repo.write("source/overlay/other/ours.patch", PATCH.as_bytes());
    t.repo.commit("overlay");
    let entries = t.delta_of(None, "HEAD:source/overlay", &["other/menu.patch"]).unwrap();
    let states: Vec<(String, String)> = entries.into_iter().map(|e| (e.path, e.state)).collect();
    assert_eq!(states, [pair("other/menu.patch", "changed")]);
}

#[test]
fn test_option_like_revision_is_refused() {
    let t = set_up();
    assert_eq!(t.delta_of(None, "--output=x", &[]).unwrap_err().kind, "ValueError");
}

#[test]
fn test_main_prints_a_summary_and_json() {
    let t = set_up();
    t.repo.write("other/menu.patch", changed().as_bytes());
    t.repo.write("other/new.patch", PATCH.as_bytes());
    t.repo.commit("change and add");
    let run = |extra: &str| {
        let argv = vec![
            t.repo.dir.clone(),
            t.base.clone(),
            "HEAD".to_string(),
            extra.to_string(),
        ];
        let mut out = Vec::new();
        let code = patch_delta::main(&argv, &mut out, &mut Vec::new());
        (code, String::from_utf8(out).unwrap())
    };
    let (code, text) = run("--show");
    assert_eq!(code, 0);
    assert!(text.contains("changed  other/menu.patch"));
    assert!(text.contains("gained [ui/menu.cc] +  int delay = 0;"));
    assert!(text.contains("2 patch file(s): 0 same, 1 changed, 1 added, 0 deleted"));
    let (_, json) = run("--json");
    let parsed = Json::parse(&json).unwrap();
    let states: Vec<bool> = parsed
        .root()
        .items()
        .iter()
        .map(|e| e.get("state").is_some_and(|s| s.is_text("changed")))
        .collect();
    assert_eq!(states, [true, false]);
    let added: Vec<bool> = parsed
        .root()
        .items()
        .iter()
        .map(|e| e.get("state").is_some_and(|s| s.is_text("added")))
        .collect();
    assert_eq!(added, [false, true]);
}
