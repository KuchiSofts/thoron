// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! CHANGELOG.md read in its short form (ROADMAP D.10), as `short_changelog` in `thoron-release changelog` reads it
//! for the release notes; the docs check holds the file to it.

use std::sync::OnceLock;

use regex::Regex;
use thoron_common::python::{rstrip, splitlines, strip, SPACE};

/// The sections of the short changelog, in their order.
pub const SECTIONS: [&str; 5] = ["Added", "Changed", "Fixed", "Removed", "Security"];

fn re(cell: &'static OnceLock<Regex>, pattern: impl FnOnce() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pattern()).expect("a valid pattern"))
}

fn version_heading() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, || r"^## \[([^\]]+)\]".to_string())
}

fn item() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, || format!(r"^- [^{SPACE}]"))
}

fn list_mark() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, || format!(r"^(?:[-*+]|\d+[.)])(?:[{SPACE}]|$)"))
}

fn link_definition() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, || format!(r"^\[[^\]]+\]:[{SPACE}]+[^{SPACE}]"))
}

/// The changes of one version, by section, in the order they came.
pub type Version = Vec<(String, Vec<String>)>;
/// The versions by name, in the order they came.
pub type Versions = Vec<(String, Version)>;
/// The lines that are not in the short form: their numbers and what is wrong.
pub type Problems = Vec<(usize, String)>;

/// Per version (and for what waits under [Unreleased]), one line per change under Added, Changed, Fixed, Removed
/// and Security. Returns the changes by version and section, and every line that is not in that form, with its
/// number. A change wrapped onto indented lines that follow it is still one change. What stands before the first
/// version, and between a version's heading and its first section, is free text.
pub fn short_changelog(text: &str) -> (Versions, Problems) {
    let mut versions: Vec<(String, Version)> = Vec::new();
    let mut problems = Vec::new();
    let mut version: Option<usize> = None;
    // the section being read: one of the version's, or None, or one whose lines are kept nowhere
    enum Here {
        Nowhere,
        Kept(usize),
        Dropped(Vec<String>),
    }
    let mut section = Here::Nowhere;
    let mut in_change = false;
    for (index, raw) in splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        let line = rstrip(raw);
        let wrapped =
            in_change && (line.starts_with(' ') || line.starts_with('\t')) && !list_mark().is_match(strip(line));
        in_change = false;
        if line.is_empty() {
            continue;
        }
        if line.starts_with("## ") {
            let found = version_heading().captures(line);
            let name = found
                .as_ref()
                .map_or_else(|| strip(&line[3..]).to_string(), |m| m[1].to_string());
            if found.is_none() {
                problems.push((
                    number,
                    "a version heading is `## [0.1.1] - YYYY-MM-DD` or `## [Unreleased]`".into(),
                ));
            } else if versions.iter().any(|(n, _)| *n == name) {
                problems.push((number, format!("[{name}] is there twice")));
            }
            let at = versions.iter().position(|(n, _)| *n == name).unwrap_or_else(|| {
                versions.push((name, Vec::new()));
                versions.len() - 1
            });
            version = Some(at);
            section = Here::Nowhere;
            continue;
        }
        let Some(v) = version else { continue };
        if let Some(rest) = line.strip_prefix("### ") {
            let name = strip(rest).to_string();
            if !SECTIONS.contains(&name.as_str()) {
                problems.push((
                    number,
                    format!("`### {name}`: the sections are {}", SECTIONS.join(", ")),
                ));
                section = Here::Dropped(Vec::new());
            } else {
                let changes = &mut versions[v].1;
                if changes.iter().any(|(n, _)| *n == name) {
                    problems.push((number, format!("`### {name}` is there twice under one version")));
                }
                let at = changes.iter().position(|(n, _)| *n == name).unwrap_or_else(|| {
                    changes.push((name, Vec::new()));
                    changes.len() - 1
                });
                section = Here::Kept(at);
            }
        } else if item().is_match(line) {
            let change = strip(&line[2..]).to_string();
            match &mut section {
                Here::Nowhere => problems.push((number, format!("a change outside {}", SECTIONS.join(", ")))),
                Here::Kept(at) => versions[v].1[*at].1.push(change),
                Here::Dropped(lines) => lines.push(change),
            }
            in_change = true;
        } else if wrapped {
            let lines = match &mut section {
                Here::Nowhere => None,
                Here::Kept(at) => Some(&mut versions[v].1[*at].1),
                Here::Dropped(lines) => Some(lines),
            };
            if let Some(last) = lines.and_then(|l| l.last_mut()) {
                last.push(' ');
                last.push_str(strip(line));
            }
            in_change = true;
        } else if !matches!(section, Here::Nowhere) && !link_definition().is_match(line) {
            problems.push((
                number,
                "not a change (`- text`, one line per change) and not a section heading".into(),
            ));
        }
    }
    (versions, problems)
}
