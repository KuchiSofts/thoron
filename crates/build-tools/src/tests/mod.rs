// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/build/tests (test_buildinfo.py, test_pipeline.py, test_patch_edit.py, test_rebase_merge.py,
//! test_rebase_report.py, test_release_args.py, test_rust_crates.py, test_source_tree.py, test_wslconfig.py) under
//! the same names, and the ones for what the Rust programs do themselves (Python's text, JSON and arguments).

mod buildinfo;
mod patch_edit;
mod pipeline;
mod py;
mod rebase_merge;
mod rebase_report;
mod release_args;
mod rust_crates;
mod setup;
mod source_tree;
mod win_env;
mod wslconfig;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::py::{mkdtemp, remove_tree};

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(prefix: &str) -> Temp {
        Temp(mkdtemp(prefix, &std::env::temp_dir()).expect("temp"))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        remove_tree(&self.0);
    }
}

pub fn write(path: &Path, data: impl AsRef<[u8]>) {
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    fs::write(path, data).expect("write");
}

/// `Path.read_text(encoding="utf-8")`: universal newlines, as the Python tests read files.
pub fn read(path: &Path) -> String {
    crate::py::universal_newlines(&String::from_utf8(fs::read(path).expect("read")).expect("utf-8"))
}

/// Runs git in `cwd` and gives its output; the test fails when git does.
pub fn git_in(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git").args(args).current_dir(cwd).output().expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// tools/audit/tests/gitfixture.py: a throwaway git repository.
pub struct GitRepo {
    pub path: PathBuf,
}

impl GitRepo {
    pub fn new() -> GitRepo {
        let repo = GitRepo {
            path: mkdtemp("thoron-test-", &std::env::temp_dir()).expect("temp"),
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo
    }

    pub fn git(&self, args: &[&str]) -> String {
        let path = self.path.to_string_lossy().into_owned();
        let mut all = vec![
            "-C",
            &path,
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.org",
            "-c",
            "core.autocrlf=false",
        ];
        all.extend_from_slice(args);
        let out = Command::new("git").args(&all).output().expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        crate::py::strip(&String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")).to_string()
    }

    pub fn file(&self, rel: &str) -> PathBuf {
        rel.split('/').fold(self.path.clone(), |p, part| p.join(part))
    }

    pub fn write(&self, rel: &str, data: &[u8]) {
        write(&self.file(rel), data);
    }

    pub fn remove(&self, rel: &str) {
        fs::remove_file(self.file(rel)).expect("remove");
    }

    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// Stages a blob directly in the index (allows names and modes the file system cannot hold).
    pub fn add_entry(&self, path: &str, data: &[u8], mode: &str) {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&self.path).args(["hash-object", "-w", "--stdin"]);
        let out = crate::py::run(cmd, Some(data)).expect("hash-object");
        let sha = String::from_utf8_lossy(&out.stdout).trim().to_string();
        self.git(&["update-index", "--add", "--cacheinfo", &format!("{mode},{sha},{path}")]);
    }

    /// Commits exactly what is staged (no `add -A`, which would drop index-only entries).
    pub fn commit_index(&self, message: &str) -> String {
        self.git(&["commit", "-q", "-m", message]);
        self.git(&["rev-parse", "HEAD"])
    }
}

impl Drop for GitRepo {
    fn drop(&mut self) {
        remove_tree(&self.path);
    }
}

/// test_rebase_merge.repo: a git repository holding `files`, committed.
pub fn repo(path: &Path, files: &[(&str, &str)]) -> PathBuf {
    fs::create_dir_all(path).expect("mkdir");
    for (name, text) in files {
        fs::write(path.join(name), text).expect("write");
    }
    git_in(path, &["init", "-q"]);
    git_in(path, &["add", "-A"]);
    git_in(
        path,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.org",
            "commit",
            "-q",
            "-m",
            "base",
        ],
    );
    path.to_path_buf()
}

/// test_rebase_merge.patch_of: a git diff of one file, made by git itself.
pub fn patch_of(before: &str, after: &str, name: &str) -> String {
    let t = Temp::new("patch-of-");
    let (a, b) = (t.path().join("a").join(name), t.path().join("b").join(name));
    write(&a, before);
    write(&b, after);
    let out = Command::new("git")
        .args([
            "diff",
            "--no-index",
            "--no-prefix",
            &format!("a/{name}"),
            &format!("b/{name}"),
        ])
        .current_dir(t.path())
        .output()
        .expect("git diff");
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

pub fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
