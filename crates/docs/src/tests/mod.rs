// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/docs/tests (test_check_docs.py, test_roadmap_progress.py, test_publish_wiki.py), under the
//! same names.

mod check;
mod roadmap;
mod wiki;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::python::write_text;
use thoron_common::python::TempDir;

/// A folder for one test, removed afterwards.
pub struct Temp(TempDir);

impl Temp {
    pub fn new() -> Temp {
        Temp(TempDir::new("thoron-test-").unwrap())
    }

    pub fn root(&self) -> &Path {
        self.0.path()
    }

    /// `rel` written as Python's `write_text` writes it.
    pub fn write(&self, rel: &str, text: &str) -> PathBuf {
        let path = self.root().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_text(&path, text).unwrap();
        path
    }

    /// A fresh git repository in this folder (tools/audit/tests/gitfixture.py's GitRepo).
    pub fn git_init(&self) {
        git(self.root(), &["init", "-q", "-b", "main"]);
    }
}

/// git run in `folder`; it must succeed.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "core.autocrlf=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}
