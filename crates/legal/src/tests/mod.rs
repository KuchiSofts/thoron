// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-legal` (`patch-headers`, `patch-licenses` and `unlicensed-patches`): the Python tools'
//! tests, under the same names.

mod headers;
mod licenses;
mod unlicensed;

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::python::write_text;
use thoron_common::python::TempDir;

pub const DIFF: &str = "diff --git a/x.cc b/x.cc\nindex 1..2 100644\n--- a/x.cc\n+++ b/x.cc\n@@ -1 +1 @@\n-a\n+b\n";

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
}
