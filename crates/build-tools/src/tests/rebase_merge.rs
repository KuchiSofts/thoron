// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build rebase-merge`: moving the series to a newer Chromium (ROADMAP P2.28): applied, merged,
//! conflict and its resolution, deferred, a file the newer Chromium removed, and a file the patch must now change
//! too. Small git repositories stand in for the two Chromium checkouts.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use super::{patch_of, read, repo, write, Temp};
use crate::rebase_merge as rm;

const OLD_A: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\n";
const OLD_GONE: &str = "x\n";
const NEW_A: &str = "zero\none\ntwo\nthree\nfour\nfive\nsix\nseven\neight\n";

struct Merge {
    root: Temp,
    old: PathBuf,
    new: PathBuf,
    tree: PathBuf,
    out: PathBuf,
}

impl Merge {
    fn new() -> Merge {
        let root = Temp::new("rebase-merge-");
        let old = repo(&root.path().join("old"), &[("a.txt", OLD_A), ("gone.txt", OLD_GONE)]);
        let new = repo(&root.path().join("new"), &[("a.txt", NEW_A), ("b.txt", "b\n")]);
        let tree = root.path().join("tree");
        fs::create_dir_all(tree.join("patch_scripts").join("series")).unwrap();
        fs::create_dir_all(tree.join("other")).unwrap();
        let out = root.path().join("out");
        Merge {
            root,
            old,
            new,
            tree,
            out,
        }
    }

    fn series(&self, patches: &[(&str, String)]) {
        for (name, text) in patches {
            write(&self.tree.join("other").join(name), format!("Origin: test\n\n{text}"));
        }
        let listed: String = patches.iter().map(|(n, _)| format!("other/{n}\n")).collect();
        write(
            &self.tree.join("patch_scripts").join("series").join("series"),
            crate::py::platform_newlines(&listed),
        );
    }

    fn run_merge(&self) -> Vec<rm::Row> {
        rm::run(&self.tree, &self.old, &self.new, &self.out, &BTreeSet::new()).expect("merge")
    }
}

#[test]
fn test_an_exact_patch_and_one_that_needs_a_merge() {
    let m = Merge::new();
    let exact = patch_of(OLD_A, &OLD_A.replace("four", "FOUR"), "a.txt");
    m.series(&[("1.patch", exact)]);
    let rows = m.run_merge();
    assert!(["applied", "fuzz"].contains(&rows[0].status.as_str()));
    let refreshed = read(&m.out.join("series").join("other").join("1.patch"));
    assert!(refreshed.starts_with("Origin: test\n\n"));
    assert!(refreshed.contains("+FOUR"));
    assert!(m
        .out
        .join("series")
        .join("patch_scripts")
        .join("series")
        .join("series")
        .is_file());
}

#[test]
fn test_a_conflict_stops_and_its_resolution_goes_on() {
    // the newer Chromium changed the very line the patch changes
    let mut m = Merge::new();
    let new = m.root.path().join("new2");
    repo(
        &new,
        &[("a.txt", &NEW_A.replace("four", "four (newer)")), ("b.txt", "b\n")],
    );
    m.new = new;
    m.series(&[("1.patch", patch_of(OLD_A, &OLD_A.replace("four", "FOUR"), "a.txt"))]);
    let rows = m.run_merge();
    assert_eq!(rows.last().unwrap().status, "conflict");
    let marked = read(&m.out.join("conflicts").join("1").join("a.txt"));
    assert!(marked.contains("<<<<<<< newer Chromium"));
    let resolved = m.out.join("resolved").join("1").join("a.txt");
    write(&resolved, NEW_A.replace("four", "FOUR (newer)"));
    let rows = m.run_merge();
    assert_eq!(rows.last().unwrap().status, "resolved");
    assert!(read(&m.out.join("series").join("other").join("1.patch")).contains("+FOUR (newer)"));
}

#[test]
fn test_new_content_keeps_the_file_mode() {
    // a merged or resolved script stays runnable (a Linux package's wrapper and maintainer scripts)
    let m = Merge::new();
    let tmp = m.root.path().join("scratch");
    fs::create_dir(&tmp).unwrap();
    let scratch = rm::Scratch::new(&m.old, &tmp, "t", None).expect("scratch");
    assert_eq!(scratch.mode("a.txt").unwrap().as_deref(), Some("100644"));
    scratch.git(&["update-index", "--chmod=+x", "a.txt"], None).unwrap();
    scratch.put("a.txt", Some(b"changed\n"), None).unwrap();
    assert_eq!(scratch.mode("a.txt").unwrap().as_deref(), Some("100755"));
    scratch.put("new.txt", Some(b"new\n"), None).unwrap();
    assert_eq!(scratch.mode("new.txt").unwrap().as_deref(), Some("100644"));
    scratch.put("tool.sh", Some(b"#!/bin/sh\n"), Some("100755")).unwrap();
    assert_eq!(scratch.mode("tool.sh").unwrap().as_deref(), Some("100755"));
}

#[test]
fn test_a_deferred_patch_is_left_out_and_the_rest_goes_on() {
    let m = Merge::new();
    m.series(&[
        ("1.patch", patch_of(OLD_A, &OLD_A.replace("two", "TWO"), "a.txt")),
        ("2.patch", patch_of(OLD_A, &OLD_A.replace("six", "SIX"), "a.txt")),
    ]);
    fs::create_dir(&m.out).unwrap();
    write(
        &m.out.join("DEFERRED"),
        crate::py::platform_newlines("other/1.patch\tported later\n"),
    );
    let rows = m.run_merge();
    assert_eq!(rows[0].status, "deferred");
    assert!(["applied", "fuzz", "merged"].contains(&rows[1].status.as_str()));
    assert!(!m.out.join("series").join("other").join("1.patch").exists());
}

#[test]
fn test_a_file_the_newer_chromium_removed_can_stay_removed() {
    let m = Merge::new();
    m.series(&[("1.patch", patch_of(OLD_GONE, "y\n", "gone.txt"))]);
    let rows = m.run_merge();
    assert_eq!(rows.last().unwrap().status, "conflict");
    fs::create_dir_all(m.out.join("resolved").join("1")).unwrap();
    fs::write(m.out.join("resolved").join("1").join("gone.txt.ABSENT"), b"").unwrap();
    let rows = m.run_merge();
    assert_eq!(rows.last().unwrap().status, "resolved");
}

#[test]
fn test_an_extra_file_goes_into_the_refreshed_patch() {
    let m = Merge::new();
    m.series(&[("1.patch", patch_of(OLD_A, &OLD_A.replace("two", "TWO"), "a.txt"))]);
    write(&m.out.join("extra").join("1").join("b.txt"), "b moved here\n");
    m.run_merge();
    let refreshed = read(&m.out.join("series").join("other").join("1.patch"));
    assert!(refreshed.contains("+b moved here"));
    assert!(refreshed.contains("+TWO"));
}
