// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-docs names`: every line of the repository that still says Thorium (ROADMAP B.8). The product, the code
//! and the docs are Thoron; the name stays only where the law or a fact needs it, and those places are kept here:
//! the licence and credits files (and the legal folders), the copyright lines and the Origin and Author headers of inherited patches, links
//! to the upstream repositories code came from, and the released entries of the changelog (history). CI runs it
//! with `--at-most`, the count of the last stage, so the number can only go down.

use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

/// Files and folders that exist to name where code came from and under which licence.
const KEPT_FILES: [&str; 3] = ["CREDITS.md", "NOTICE", "LICENSE"];
const KEPT_FOLDERS: [&str; 2] = ["docs/legal/", "tools/legal/"];

fn kept_file(path: &str) -> bool {
    KEPT_FILES.contains(&path) || KEPT_FOLDERS.iter().any(|f| path.starts_with(f))
}

/// One line that says Thorium.
#[derive(Debug, PartialEq, Eq)]
pub struct Hit {
    pub path: String,
    pub line: usize,
    pub text: String,
}

/// Whether a line may keep the name: it credits, licenses or links to the code's origin.
pub fn kept_line(text: &str) -> bool {
    let t = text
        .trim_start_matches(['+', '-', ' ', '#', '/', '*', '<', '!'])
        .trim_start();
    t.starts_with("Origin:")
        || t.starts_with("Author:")
        || t.contains("Copyright")
        || t.contains("github.com/Alex313031/")
        || t.contains("github.com/gz83/")
}

/// The lines of one file that say Thorium and are not kept.
pub fn hits_in(path: &str, text: &str) -> Vec<Hit> {
    if kept_file(path) {
        return Vec::new();
    }
    let mut released = false;
    let mut releases_seen = 0;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if path == "CHANGELOG.md" && line.starts_with("## [") {
            releases_seen += 1;
            // the first heading is [Unreleased]; what follows is the record of past releases
            released = releases_seen > 1;
        }
        if released || !line.to_lowercase().contains("thorium") || kept_line(line) {
            continue;
        }
        out.push(Hit {
            path: path.to_string(),
            line: i + 1,
            text: line.trim().chars().take(160).collect(),
        });
    }
    out
}

/// Every tracked text file's hits, and the tracked file names that say Thorium.
pub fn scan(root: &Path) -> io::Result<(Vec<Hit>, Vec<String>)> {
    let listed = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z"])
        .output()?;
    if !listed.status.success() {
        return Err(io::Error::other("git ls-files failed"));
    }
    let mut hits = Vec::new();
    let mut names = Vec::new();
    for path in String::from_utf8_lossy(&listed.stdout)
        .split('\0')
        .filter(|p| !p.is_empty())
    {
        if path.to_lowercase().contains("thorium") && !kept_file(path) {
            names.push(path.to_string());
        }
        // a binary or a file deleted in the working tree is not text to read
        let Ok(bytes) = std::fs::read(root.join(path)) else {
            continue;
        };
        let Ok(text) = String::from_utf8(bytes) else { continue };
        hits.extend(hits_in(path, &text));
    }
    Ok((hits, names))
}

/// Print the count per top folder (or every line with `list`); exit 1 past `at_most`.
pub fn run(root: &Path, at_most: Option<usize>, list: bool, out: &mut impl Write) -> io::Result<u8> {
    let (hits, names) = scan(root)?;
    if list {
        for h in &hits {
            writeln!(out, "{}:{}: {}", h.path, h.line, h.text)?;
        }
        for n in &names {
            writeln!(out, "file name: {n}")?;
        }
    } else {
        let mut per: BTreeMap<String, usize> = BTreeMap::new();
        for h in &hits {
            let top = h.path.split('/').take(2).collect::<Vec<_>>().join("/");
            *per.entry(top).or_default() += 1;
        }
        let mut per: Vec<_> = per.into_iter().collect();
        per.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (top, n) in per.iter().take(15) {
            writeln!(out, "{n:6}  {top}")?;
        }
    }
    let total = hits.len() + names.len();
    writeln!(
        out,
        "names: {total} place(s) still say Thorium ({} line(s), {} file name(s))",
        hits.len(),
        names.len()
    )?;
    Ok(match at_most {
        Some(limit) if total > limit => {
            writeln!(
                out,
                "names: more than the {limit} allowed: a new Thorium came in; say Thoron"
            )?;
            1
        }
        _ => 0,
    })
}
