// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tool's tests (tools/build/tests/test_thoron_*.py), one module per file and one per class, under
//! the same names, and the tests of what the Rust port adds (MD5, GRIT's IDs, Python's text rules, the GRIT child
//! process).

mod com_ids;
pub mod fake_grit;
pub mod fixtures;
mod identity;
mod linux_names;
mod overlay_edits;
mod port;
mod surface_edits;

use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;

/// The repository's root (its branding/thoron/ icons are what the tool copies).
pub fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// `table[rel]` of a fixture table.
pub fn fixture(table: &[(&'static str, &'static str)], rel: &str) -> &'static str {
    table
        .iter()
        .find(|(name, _)| *name == rel)
        .map(|(_, text)| *text)
        .unwrap_or_else(|| panic!("no fixture {rel}"))
}

/// The names of a fixture table, as a sorted set.
pub fn names(table: &[(&str, &str)]) -> Vec<String> {
    let mut out: Vec<String> = table.iter().map(|(name, _)| name.to_string()).collect();
    out.sort();
    out
}

/// The files of an edit table, as a sorted set.
pub fn edited_names(specs: &crate::Specs) -> Vec<String> {
    let mut out: Vec<String> = crate::keys(specs).into_iter().map(str::to_string).collect();
    out.sort();
    out
}

/// A temporary folder, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        let root = std::env::temp_dir().join(format!("thoron-identity-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `path.write_bytes(text.encode("utf-8"))`, its folder made first.
pub fn write_bytes(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// `path.write_text(text, encoding="utf-8")`: Python's text mode writes "\n" as "\r\n" on Windows.
pub fn write_text(path: &Path, text: &str) {
    let text = if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    };
    fs::write(path, text).unwrap();
}

/// `path.read_text(encoding="utf-8")`: universal newlines.
pub fn read_text(path: &Path) -> String {
    crate::universal_newlines(&fs::read_to_string(path).unwrap())
}

/// `assertRaisesRegex(IdentityError, pattern)`.
pub fn assert_refused<T: Debug>(result: Result<T, crate::IdentityError>, pattern: &str) {
    match result {
        Ok(value) => panic!("not refused: {value:?}"),
        Err(e) => assert!(
            Regex::new(pattern).unwrap().is_match(&e.0),
            "{pattern:?} not in {:?}",
            e.0
        ),
    }
}

/// `re.search(pattern, text)` for a pattern Rust's regex reads as Python does.
pub fn search(pattern: &str, text: &str) -> bool {
    Regex::new(pattern).unwrap().is_match(text)
}
