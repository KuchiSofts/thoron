// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Origin, Author and License lines in every patch of the series (ROADMAP S.7), as the Python patch-headers tool
//! wrote and checked them.
//!
//! `lint` names every patch whose text before the first diff lacks one of the three lines, and every header whose
//! licence differs from the audited research. `add` writes the lines into patches that have none, from the research
//! in tools/legal/patch_origins.tsv (via the licence inventory's classify); an existing header is never changed.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::paths::name as path_name;
use thoron_common::python::{read_text, read_text_lossy, strip};

use crate::licenses::{classify, file_error, load_projects, load_research, series_patches, Research, Row, UNKNOWN};

pub const KEYS: [&str; 3] = ["Origin", "Author", "License"];

fn field_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?im)^(Origin|Author|License):[ \t]*(.+?)[ \t]*\r?$").expect("a valid pattern"))
}

fn diff_start_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?m)^(?:diff --git |--- a/|Index: )").expect("a valid pattern"))
}

fn single_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // "Project (people)"
    R.get_or_init(|| Regex::new(r"^[^,;()]+\(([^()]+)\)$").expect("a valid pattern"))
}

/// The text before the patch's first file.
fn prelude(text: &str) -> &str {
    diff_start_re().find(text).map_or(text, |m| &text[..m.start()])
}

/// The header's lines, by lower-case name (the last of a name counts).
pub fn header_fields(text: &str) -> BTreeMap<String, String> {
    field_re()
        .captures_iter(prelude(text))
        .map(|c| (c[1].to_lowercase(), c[2].to_string()))
        .collect()
}

/// The header lines a patch lacks, in KEYS' order.
pub fn missing(text: &str) -> Vec<&'static str> {
    let fields = header_fields(text);
    KEYS.into_iter()
        .filter(|k| !fields.contains_key(&k.to_lowercase()))
        .collect()
}

fn author(origin: &str) -> String {
    let origin = strip(origin);
    single_re()
        .captures(origin)
        .map_or_else(|| origin.to_string(), |c| strip(&c[1]).to_string())
}

/// The text with Origin/Author/License lines from a research row; unchanged if it has all three; Err (Python's
/// HeaderError) for a header with only some of them.
pub fn add_header(text: &str, row: &Row) -> Result<String, String> {
    let gone = missing(text);
    if gone.is_empty() {
        return Ok(text.to_string());
    }
    if gone.len() != KEYS.len() {
        return Err(format!(
            "HeaderError: partial header (missing {}); fix it by hand",
            gone.join(", ")
        ));
    }
    Ok(header(text, row) + text)
}

/// The lines add_header puts before a patch, with the patch's own line ends.
fn header(text: &str, row: &Row) -> String {
    let nl = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let lines = [
        format!("Origin: {}", row.origin),
        format!("Author: {}", author(&row.origin)),
        format!("License: {}", row.license),
        "Source and evidence: Thoron's licence research, docs/legal/PATCH_ORIGINS.md".to_string(),
        String::new(),
        String::new(),
    ];
    lines.join(nl)
}

/// The patches of the series without the three lines, or whose licence differs from the research.
pub fn lint(tree: &Path, research: Option<&Research>) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for rel in series_patches(tree)? {
        let path = tree.join(&rel);
        if !path.is_file() {
            problems.push(format!("{rel}: missing file"));
            continue;
        }
        let text = read_text_lossy(&path).map_err(|e| file_error(&e, &path))?;
        let gone = missing(&text);
        if !gone.is_empty() {
            problems.push(format!("{rel}: no {} line", gone.join(", ")));
            continue;
        }
        if let Some(found) = research.and_then(|r| r.get(&path_name(&rel))) {
            let have = &header_fields(&text)["license"];
            if *have != found.license {
                problems.push(format!(
                    "{rel}: header licence {have} differs from the research ({})",
                    found.license
                ));
            }
        }
    }
    Ok(problems)
}

/// What `thoron-legal patch-headers lint` does: the problems (for stderr), the line for stdout, the exit status.
pub fn run_lint(tree: &Path, research: &Path) -> Result<(Vec<String>, String, u8), String> {
    let research = load_research(&read_text(research).map_err(|e| file_error(&e, research))?)
        .map_err(|m| format!("ValueError: {m}"))?;
    let problems = lint(tree, Some(&research))?;
    let line = if problems.is_empty() {
        "patch headers: OK".to_string()
    } else {
        format!("patch headers: {} problem(s)", problems.len())
    };
    let code = u8::from(!problems.is_empty());
    Ok((
        problems.iter().map(|p| format!("patch_headers: {p}")).collect(),
        line,
        code,
    ))
}

/// What `thoron-legal patch-headers add` does: the headers written, a patch whose licence is unknown named on
/// `said` as it is passed by. Returns the line for stdout.
pub fn run_add(tree: &Path, credits: &Path, research: &Path, said: &mut dyn Write) -> Result<String, String> {
    let read = |path: &Path| read_text(path).map_err(|e| file_error(&e, path));
    let research = load_research(&read(research)?).map_err(|m| format!("ValueError: {m}"))?;
    let projects = load_projects(&read(credits)?);
    let patches_md_path = tree.join("docs").join("PATCHES.md");
    let patches_md = read_text_lossy(&patches_md_path).map_err(|e| file_error(&e, &patches_md_path))?;
    let mut added = 0;
    for rel in series_patches(tree)? {
        let path = tree.join(&rel);
        let raw = fs::read(&path).map_err(|e| file_error(&e, &path))?;
        // the patch's bytes are kept as they are; only what is put before them is new
        let text = String::from_utf8_lossy(&raw);
        if missing(&text).is_empty() {
            continue;
        }
        let row = classify(&text, &patches_md, &path_name(&rel), &projects, Some(&research));
        if row.license == UNKNOWN {
            let _ = writeln!(said, "patch_headers: {rel}: licence unknown, not changed");
            continue;
        }
        add_header(&text, &row)?;
        let mut out = header(&text, &row).into_bytes();
        out.extend_from_slice(&raw);
        fs::write(&path, out).map_err(|e| file_error(&e, &path))?;
        added += 1;
    }
    Ok(format!("patch headers: added to {added} patch(es)"))
}
