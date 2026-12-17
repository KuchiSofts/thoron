// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tool's tests, one module per test file and one per class, under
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

/// What upstream's string step calls ChromeOS.
pub const UPSTREAM_OS: &str = "ThoriumOS";

/// One half of the messages `rel` holds twice, as the file has them: a message without the system's name first.
fn os_half(rel: &str, expr: &str, names: &[&str], os: &str) -> String {
    let mut out = format!(
        "<if expr=\"{expr}\">\n  <message name=\"IDS_OTHER\" desc=\"Another one.\">\n    Other\n  </message>\n"
    );
    for (_, name, _, before, after) in crate::OS_MESSAGES.iter().filter(|m| m.0 == rel && names.contains(&m.1)) {
        out += &format!(
            "  <message name=\"{name}\" desc=\"About {UPSTREAM_OS}.\">\n    {before}{os}{after}\n  </message>\n"
        );
    }
    out + "</if>\n"
}

/// A string file with every message of `rel` in the tool's table ([`crate::OS_MESSAGES`]), laid out as upstream's
/// file is: a message the file holds twice has its half for ChromeOS Flex first (the first such message in a pair of
/// blocks of its own, the others together), and the notes for translators name the system as upstream does. `flex`
/// and `desktop` are the system's name in the texts of the Flex halves and of all the others.
pub fn os_strings(rel: &str, flex: &str, desktop: &str) -> String {
    let twice: Vec<&str> = crate::OS_MESSAGES
        .iter()
        .filter(|m| m.0 == rel && m.2)
        .map(|m| m.1)
        .collect();
    let mut out = String::from("<message name=\"IDS_FIRST\" desc=\"The first one.\">\n  First\n</message>\n");
    for names in [&twice[..twice.len().min(1)], &twice[twice.len().min(1)..]] {
        if !names.is_empty() {
            out += &os_half(rel, "reven", names, flex);
            out += &os_half(rel, "not reven", names, desktop);
        }
    }
    for (_, name, _, before, after) in crate::OS_MESSAGES.iter().filter(|m| m.0 == rel && !m.2) {
        out += &format!(
            "<message name=\"{name}\" desc=\"About {UPSTREAM_OS}.\">\n  {before}{desktop}{after}<ph \
             name=\"LINK\">$1<ex>Settings</ex></ph>.\n</message>\n"
        );
    }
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
