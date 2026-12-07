// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-build patch-edit`: carrying an edit of a built tree into its patch (ROADMAP P2.28): the edit
//! goes into the named patch and nothing else does (not a later patch's change, not a later step's), a later patch
//! that would no longer apply stops it, a new file goes in, and a file only a later patch makes is refused. A small
//! git repository stands in for Chromium.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use super::{git_in, patch_of, read, repo, strings, write, Temp};
use crate::patch_edit as pe;

fn lines() -> String {
    "one two three four five six seven eight nine ten eleven twelve"
        .split(' ')
        .map(|w| format!("{w}\n"))
        .collect()
}

struct Edit {
    _root: Temp,
    src: PathBuf,
    tree: PathBuf,
}

impl Edit {
    fn new() -> Edit {
        let root = Temp::new("patch-edit-");
        let src = repo(&root.path().join("src"), &[("a.txt", &lines()), ("b.txt", "b\n")]);
        let tree = root.path().join("tree");
        fs::create_dir_all(tree.join("patch_scripts").join("series")).unwrap();
        fs::create_dir_all(tree.join("other")).unwrap();
        let after1 = lines().replace("two\n", "TWO\n");
        let patches = [
            ("1.patch", patch_of(&lines(), &after1, "a.txt")),
            (
                "2.patch",
                patch_of(&after1, &after1.replace("nine\n", "NINE\n"), "a.txt")
                    + "diff --git a/d.txt b/d.txt\nnew file mode 100644\n--- /dev/null\n+++ b/d.txt\n@@ -0,0 +1 @@\n+made by patch 2\n",
            ),
        ];
        for (name, text) in &patches {
            write(&tree.join("other").join(name), format!("Origin: test\n\n{text}"));
        }
        write(
            &tree.join("patch_scripts").join("series").join("series"),
            crate::py::platform_newlines("other/1.patch\nother/2.patch\n"),
        );
        for (name, _) in &patches {
            git_in(&src, &["apply", &tree.join("other").join(name).to_string_lossy()]);
        }
        // a later step (as Thoron's identity step) changes the same file
        let a = src.join("a.txt");
        write(&a, read(&a).replace("twelve\n", "TWELVE\n"));
        pe::snapshot(&src, "built").expect("snapshot");
        Edit { _root: root, src, tree }
    }

    fn edit(&self, old: &str, new: &str, name: &str) {
        let f = self.src.join(name);
        write(&f, read(&f).replace(old, new));
    }

    fn patch1(&self) -> String {
        read(&self.tree.join("other").join("1.patch"))
    }

    fn push(&self, patch: &str, name: &str, only: &[&str], dry_run: bool) -> crate::py::Result<pe::Pushed> {
        pe::push(
            &self.src,
            &self.tree,
            patch,
            name,
            &strings(only),
            &BTreeSet::new(),
            dry_run,
        )
    }
}

#[test]
fn test_the_edit_goes_into_its_patch_and_nothing_else() {
    let e = Edit::new();
    e.edit("four\n", "FOUR\n", "a.txt");
    let before2 = fs::read(e.tree.join("other").join("2.patch")).unwrap();
    let r = e.push("other/1.patch", "built", &[], false).expect("push");
    assert_eq!(r.files, strings(&["a.txt"]));
    let text = e.patch1();
    assert!(text.starts_with("Origin: test\n\n"));
    assert!(text.contains("+TWO"));
    assert!(text.contains("+FOUR"));
    assert!(!text.contains("NINE"));
    assert!(!text.contains("TWELVE"));
    assert_eq!(fs::read(e.tree.join("other").join("2.patch")).unwrap(), before2);
    // the snapshot moved: nothing is left to push
    assert!(e
        .push("other/1.patch", "built", &[], false)
        .is_err_and(|f| f.is("EditError")));
}

#[test]
fn test_an_edit_not_pushed_stays_an_edit() {
    // two files edited, one pushed with --file: the other is still there to push, into another patch
    let e = Edit::new();
    e.edit("four\n", "FOUR\n", "a.txt");
    e.edit("b\n", "b, edited\n", "b.txt");
    e.push("other/1.patch", "built", &["a.txt"], false).expect("push a");
    assert!(!e.patch1().contains("b, edited"));
    let r = e.push("other/1.patch", "built", &["b.txt"], false).expect("push b");
    assert_eq!(r.files, strings(&["b.txt"]));
    assert!(e.patch1().contains("+b, edited"));
    assert!(e.patch1().contains("+FOUR"));
}

#[test]
fn test_a_dry_run_writes_nothing() {
    let e = Edit::new();
    e.edit("four\n", "FOUR\n", "a.txt");
    let before = e.patch1();
    let r = e.push("other/1.patch", "built", &[], true).expect("dry run");
    assert!(!r.written);
    assert_eq!(e.patch1(), before);
}

#[test]
fn test_an_edit_a_later_patch_cannot_take_is_refused() {
    let e = Edit::new();
    e.edit("six\n", "SIX\n", "a.txt"); // merges into patch 1, but it is patch 2's context
    let before = e.patch1();
    let failure = e.push("other/1.patch", "built", &[], false).expect_err("refused");
    assert!(failure.is("EditError"));
    assert!(failure.message.contains("other/2.patch"));
    assert_eq!(e.patch1(), before);
}

#[test]
fn test_a_new_file_goes_into_the_patch() {
    let e = Edit::new();
    write(&e.src.join("c.txt"), "new\n");
    e.push("other/1.patch", "built", &["c.txt"], false).expect("push");
    assert!(e.patch1().contains("+++ b/c.txt"));
}

#[test]
fn test_a_file_only_a_later_patch_makes_is_refused() {
    let e = Edit::new();
    e.edit("made by patch 2\n", "changed\n", "d.txt");
    let failure = e.push("other/1.patch", "built", &[], false).expect_err("refused");
    assert!(failure.is("EditError"));
    assert!(failure.message.contains("d.txt"));
}

#[test]
fn test_it_needs_a_snapshot_and_a_patch_of_the_series() {
    let e = Edit::new();
    e.edit("four\n", "FOUR\n", "a.txt");
    assert!(e
        .push("other/1.patch", "other-name", &[], false)
        .is_err_and(|f| f.is("EditError")));
    assert!(e
        .push("other/3.patch", "built", &[], false)
        .is_err_and(|f| f.is("EditError")));
    assert!(pe::ref_of("bad name").is_err_and(|f| f.is("EditError")));
}

#[test]
fn test_command_line_snapshot_and_push() {
    // the program's own words: what the lead reads after each step
    let e = Edit::new();
    let src = e.src.to_string_lossy().into_owned();
    assert_eq!(
        pe::main(
            "thoron-build patch-edit",
            &strings(&["snapshot", "--src", &src, "--name", "again"])
        ),
        0
    );
    e.edit("four\n", "FOUR\n", "a.txt");
    let tree = e.tree.to_string_lossy().into_owned();
    let push = strings(&[
        "push",
        "--src",
        &src,
        "--tree",
        &tree,
        "--patch",
        "other/1.patch",
        "--name",
        "again",
        "--dry-run",
    ]);
    assert_eq!(pe::main("thoron-build patch-edit", &push), 0);
    let wrong = strings(&["push", "--src", &src, "--tree", &tree, "--patch", "other/9.patch"]);
    assert_eq!(pe::main("thoron-build patch-edit", &wrong), 1);
    assert_eq!(
        pe::main("thoron-build patch-edit", &strings(&["push", "--src", &src])),
        2
    );
}
