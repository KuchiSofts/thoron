// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/changelog.txt")]

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::{py, run};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Value};

pub const DOC: &str = include_str!("doc/changelog.txt");

pub const PREFIXES: &[(&str, &str)] = &[
    ("sec", "Security"),
    ("perf", "Performance"),
    ("fix", "Fixes"),
    ("ui", "User interface"),
    ("build", "Build"),
    ("docs", "Documentation"),
];
pub const CATEGORIES: &[&str] = &[
    "Security",
    "Performance",
    "Fixes",
    "User interface",
    "Build",
    "Documentation",
    "Other changes",
];
pub const SEVERITIES: &[&str] = &["Critical", "High", "Medium", "Low"];
pub const CHROME_RELEASES: &str = "https://chromereleases.googleblog.com/";
/// of the short changelog, in its order
pub const SECTIONS: &[&str] = &["Added", "Changed", "Fixed", "Removed", "Security"];
pub const UNRELEASED: &str = "Unreleased";
pub const AUDIT_GLOB: &str = "docs/security/UPSTREAM_AUDIT_*.md";
/// Entries of the short changelog for the people who build and check Thoron rather than use it, by their label
/// ("- **QA tools:** ..."): the notes keep them, folded into a closed block under the others.
pub const BEHIND_THE_SCENES: &[&str] = &[
    "QA tools",
    "QA",
    "Docs",
    "Release",
    "Release tools",
    "Releases",
    "Build",
    "Quality",
    "Legal",
    "Repository",
    "Tools",
    "Guides",
    "Checks",
];
/// Security lines are never folded: a removed key or binary is news for everyone who runs Thoron.
pub const NEVER_FOLDED: &[&str] = &["Security"];
/// A label with more lines than this in one section is folded into a block of its own, named after it.
pub const MOST_SHOWN_PER_LABEL: usize = 8;

/// A refusal of the notes.
#[derive(Debug, PartialEq, Eq)]
pub struct NotesError(pub String);

impl std::fmt::Display for NotesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap())
}

fn prefix_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^(\w+):\s*(.+)\n?\z")
}

fn merge_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^Merge (pull request|branch|remote-tracking branch)\b")
}

fn issue_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"(?i)\b(?:fix(?:es|ed)?|close[sd]?|resolve[sd]?)[\s\x1c-\x1f]+#(\d+)",
    )
}

fn version_heading_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^## \[([^\]]+)\]")
}

fn item_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^- \S")
}

fn list_mark_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^(?:[-*+]|\d+[.)])(?:\s|\n?\z)")
}

fn link_definition_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^\[[^\]]+\]:\s+\S")
}

fn label_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"^\*\*([^*:]+):?\*\*")
}

/// The changes of one version of the short changelog, by section, in the order the sections came.
pub type Sections = Vec<(String, Vec<String>)>;

/// Every version of the short changelog with its sections, in the file's order.
pub type Versions = Vec<(String, Sections)>;

/// A line of the changelog that is not in the short form: its number and what is wrong with it.
pub type Problems = Vec<(usize, String)>;

fn section<'a>(sections: &'a Sections, name: &str) -> Option<&'a Vec<String>> {
    sections.iter().find(|(n, _)| n == name).map(|(_, l)| l)
}

/// Where the lines being read go.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    /// a section that is not one of SECTIONS: its lines are read and kept nowhere
    Nowhere,
    At(usize, usize),
}

/// CHANGELOG.md read in its short form (ROADMAP D.10): per version, and for what waits under [Unreleased], one
/// line per change under Added, Changed, Fixed, Removed and Security.
///
/// Returns the changes by version and section, and every line that is not in that form, with its number. A
/// change wrapped onto indented lines that follow it is still one change. What stands before the first version,
/// and between a version's heading and its first section, is free text.
pub fn short_changelog(text: &str) -> (Versions, Problems) {
    let mut versions: Versions = Vec::new();
    let mut problems: Problems = Vec::new();
    let mut version: Option<usize> = None;
    let mut target: Option<Target> = None;
    let mut in_change = false;
    for (index, raw) in py::splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        let line = raw.trim_end_matches(py::is_space);
        let wrapped =
            in_change && (line.starts_with(' ') || line.starts_with('\t')) && !list_mark_re().is_match(py::strip(line));
        in_change = false;
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("## ") {
            let found = version_heading_re().captures(line);
            let name = match &found {
                Some(c) => c[1].to_string(),
                None => py::strip(rest).to_string(),
            };
            if found.is_none() {
                problems.push((
                    number,
                    "a version heading is `## [0.1.1] - YYYY-MM-DD` or `## [Unreleased]`".into(),
                ));
            } else if versions.iter().any(|(n, _)| *n == name) {
                problems.push((number, format!("[{name}] is there twice")));
            }
            let at = match versions.iter().position(|(n, _)| *n == name) {
                Some(at) => at,
                None => {
                    versions.push((name, Vec::new()));
                    versions.len() - 1
                }
            };
            version = Some(at);
            target = None;
        } else if version.is_none() {
            continue;
        } else if let Some(rest) = line.strip_prefix("### ") {
            let name = py::strip(rest).to_string();
            let v = version.unwrap_or(0);
            if !SECTIONS.contains(&name.as_str()) {
                problems.push((
                    number,
                    format!("`### {name}`: the sections are {}", SECTIONS.join(", ")),
                ));
                target = Some(Target::Nowhere);
            } else {
                let sections = &mut versions[v].1;
                let at = match sections.iter().position(|(n, _)| *n == name) {
                    Some(at) => {
                        problems.push((number, format!("`### {name}` is there twice under one version")));
                        at
                    }
                    None => {
                        sections.push((name, Vec::new()));
                        sections.len() - 1
                    }
                };
                target = Some(Target::At(v, at));
            }
        } else if item_re().is_match(line) {
            match target {
                None => problems.push((number, format!("a change outside {}", SECTIONS.join(", ")))),
                Some(Target::Nowhere) => {}
                Some(Target::At(v, s)) => versions[v].1[s].1.push(py::strip(&line[2..]).to_string()),
            }
            in_change = true;
        } else if wrapped {
            if let Some(Target::At(v, s)) = target {
                if let Some(last) = versions[v].1[s].1.last_mut() {
                    last.push(' ');
                    last.push_str(py::strip(line));
                }
            }
            in_change = true;
        } else if target.is_some() && !link_definition_re().is_match(line) {
            problems.push((
                number,
                "not a change (`- text`, one line per change) and not a section heading".into(),
            ));
        }
    }
    (versions, problems)
}

/// The changes of one release from the short changelog: the section of `version` (Thoron's own, such as 0.1.2)
/// when the file has one, else what waits under [Unreleased]. Returns the section taken and its changes;
/// NotesError when the file is not in its short form or that section lists no change.
pub fn release_changes(text: &str, version: Option<&str>) -> Result<(String, Sections), NotesError> {
    let (versions, problems) = short_changelog(text);
    if !problems.is_empty() {
        let shown: Vec<String> = problems
            .iter()
            .take(5)
            .map(|(n, what)| format!("line {n}: {what}"))
            .collect();
        let more = if problems.len() > 5 {
            format!("; and {} more", problems.len() - 5)
        } else {
            String::new()
        };
        return Err(NotesError(format!(
            "the changelog is not in its short form: {}{more}",
            shown.join("; ")
        )));
    }
    let name = match version {
        Some(v) if versions.iter().any(|(n, _)| n == v) => v.to_string(),
        _ => UNRELEASED.to_string(),
    };
    let Some((_, sections)) = versions.into_iter().find(|(n, _)| *n == name) else {
        return Err(NotesError(format!("the changelog has no [{UNRELEASED}] section")));
    };
    if !sections.iter().any(|(_, lines)| !lines.is_empty()) {
        return Err(NotesError(format!(
            "the changelog lists no change under [{name}]: the notes of a release are its lines there"
        )));
    }
    Ok((name, sections))
}

/// No long dash, no white space around.
fn clean(text: &str) -> String {
    py::strip(&text.replace(['\u{2013}', '\u{2014}'], "-")).to_string()
}

pub fn group_commits(subjects: &[String]) -> Vec<(String, Vec<String>)> {
    let mut groups: Vec<(String, Vec<String>)> = CATEGORIES.iter().map(|c| (c.to_string(), Vec::new())).collect();
    let mut add = |category: &str, text: String| {
        if let Some((_, list)) = groups.iter_mut().find(|(c, _)| c == category) {
            list.push(text);
        }
    };
    for s in subjects {
        let s = py::strip(s);
        if s.is_empty() || merge_re().is_match(s) {
            continue;
        }
        let category = prefix_re().captures(s).and_then(|m| {
            let key = m[1].to_lowercase();
            PREFIXES
                .iter()
                .find(|(p, _)| *p == key)
                .map(|(_, c)| (*c, m[2].to_string()))
        });
        match category {
            Some((c, rest)) => add(c, clean(&rest)),
            None => add("Other changes", clean(s)),
        }
    }
    groups
}

/// The issue numbers the messages fix, in order, each once: `sorted({int(n) ...})` of Python, whose `\d` is a
/// digit of any script and whose int has no limit, so the numbers are kept as decimal text.
pub fn issues<S: AsRef<str>>(messages: &[S]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for m in messages {
        let text = py::ignorecase(m.as_ref());
        for c in issue_re().captures_iter(&text) {
            let digits: String = c[1]
                .chars()
                .filter_map(|ch| thoron_common::python::digit(ch).and_then(|d| char::from_digit(d, 10)))
                .collect();
            let digits = digits.trim_start_matches('0');
            let digits = if digits.is_empty() { "0" } else { digits };
            found.insert((digits.len(), digits.to_string()));
        }
    }
    found.into_iter().map(|(_, n)| n).collect()
}

/// `Path(p).name`.
fn name_of(path: &str) -> String {
    let parts = if cfg!(windows) {
        path.rsplit(['/', '\\']).next()
    } else {
        path.rsplit('/').next()
    };
    parts.unwrap_or("").to_string()
}

/// The patches added, removed and refreshed between two series (path: text).
pub fn series_changes(old: &[(String, String)], new: &[(String, String)]) -> [(String, Vec<String>); 3] {
    let has = |list: &[(String, String)], p: &str| list.iter().find(|(k, _)| k == p).map(|(_, v)| v.clone());
    let mut added: Vec<String> = new
        .iter()
        .filter(|(p, _)| has(old, p).is_none())
        .map(|(p, _)| name_of(p))
        .collect();
    let mut removed: Vec<String> = old
        .iter()
        .filter(|(p, _)| has(new, p).is_none())
        .map(|(p, _)| name_of(p))
        .collect();
    let mut refreshed: Vec<String> = new
        .iter()
        .filter(|(p, text)| has(old, p).is_some_and(|o| o != *text))
        .map(|(p, _)| name_of(p))
        .collect();
    added.sort();
    removed.sort();
    refreshed.sort();
    [
        ("added".into(), added),
        ("removed".into(), removed),
        ("refreshed".into(), refreshed),
    ]
}

/// Python's `str()` of a JSON value.
fn shown(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".into(),
        Some(Value::Str(s)) => s.to_string_lossy(),
        Some(Value::Bool(b)) => (if *b { "True" } else { "False" }).into(),
        Some(other) => pyjson::dumps(other, pyjson::Style::default()),
    }
}

/// Python's `repr()` of a JSON value.
fn represented(value: Option<&Value>) -> String {
    match value {
        Some(Value::Str(s)) => s.repr(),
        other => shown(other),
    }
}

pub fn sort_security(fixes: &[Value]) -> Result<Vec<Value>, NotesError> {
    for f in fixes {
        let severity = f.get("severity");
        if !severity
            .and_then(Value::as_str)
            .is_some_and(|s| SEVERITIES.contains(&s))
        {
            return Err(NotesError(format!(
                "unknown severity {} for {}",
                represented(severity),
                shown(f.get("cve"))
            )));
        }
    }
    let mut sorted = fixes.to_vec();
    sorted.sort_by_key(|f| {
        let severity = f.get("severity").and_then(Value::as_str).unwrap_or("");
        (
            SEVERITIES.iter().position(|s| *s == severity),
            f.get("cve").and_then(Value::as_str).unwrap_or("").to_string(),
        )
    });
    Ok(sorted)
}

/// Why `fixes` is not a security list (the content of security.json); empty when it is one.
pub fn security_problems(fixes: &Value) -> Vec<String> {
    let Some(list) = fixes.as_list().filter(|l| !l.is_empty()) else {
        return vec!["a security list is a JSON list of at least one fix (leave it out when there is none)".into()];
    };
    let mut out = Vec::new();
    for (index, fix) in list.iter().enumerate() {
        let number = index + 1;
        if !matches!(fix, Value::Map(_)) {
            out.push(format!("fix {number}: must be an object with cve, severity and title"));
            continue;
        }
        for key in ["cve", "severity", "title"] {
            match fix.get(key).and_then(Value::as_str) {
                Some(value) if !py::strip(value).is_empty() && !value.contains('\n') && !value.contains('\r') => {
                    if key == "severity" && !SEVERITIES.contains(&value) {
                        out.push(format!(
                            "fix {number}: severity must be one of {}",
                            SEVERITIES.join(", ")
                        ));
                    }
                }
                _ => out.push(format!("fix {number}: {key} must be one line of text")),
            }
        }
    }
    out
}

/// The security list of a file (security.json): the system's error, or NotesError naming everything wrong.
pub fn read_security(path: &Path) -> Result<Result<Vec<Value>, NotesError>, String> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = match py::read_text(path, true) {
        Ok(text) => text,
        Err(py::ReadError::Os(e)) => return Err(e),
        Err(py::ReadError::Decode(e)) => return Ok(Err(NotesError(format!("{name} is not JSON: {e}")))),
    };
    let fixes = match pyjson::loads(&text) {
        Ok(fixes) => fixes,
        Err(e) => return Ok(Err(NotesError(format!("{name} is not JSON: {e}")))),
    };
    let found = security_problems(&fixes);
    if !found.is_empty() {
        return Ok(Err(NotesError(format!("{name}: {}", found.join("; ")))));
    }
    Ok(Ok(fixes.as_list().map(<[Value]>::to_vec).unwrap_or_default()))
}

/// One commit: its author's name, subject and body.
#[derive(Clone, Debug)]
pub struct Commit {
    pub author: String,
    pub subject: String,
    pub body: String,
}

/// The commits of `repo` since the tag `since`, oldest first (git log).
pub fn log(repo: &Path, since: &str) -> Result<Vec<Commit>, String> {
    let command: Vec<String> = [
        "git",
        "-C",
        &py::path_str(repo),
        "log",
        "--no-merges",
        "--reverse",
        "--format=%an%x1f%s%x1f%b%x1e",
        &format!("{since}..HEAD"),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let out = run::checked(&command)?;
    let mut entries = Vec::new();
    for rec in out.split('\u{1e}') {
        let rec = rec.trim_matches('\n');
        if rec.is_empty() {
            continue;
        }
        let mut parts: Vec<&str> = rec.split('\u{1f}').collect();
        parts.extend(["", ""]);
        entries.push(Commit {
            author: py::strip(parts[0]).to_string(),
            subject: py::strip(parts[1]).to_string(),
            body: py::strip(parts[2]).to_string(),
        });
    }
    Ok(entries)
}

/// `git -C <repo> <args>`: what it printed.
fn git(repo: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = vec!["git".to_string(), "-C".into(), py::path_str(repo)];
    command.extend(args.iter().map(|a| a.to_string()));
    run::checked(&command)
}

/// The patches the build applies that were added and removed between the tag `since` and HEAD (the series of
/// both), and those of both whose file changed (git diff). A patch taken out of the series counts as removed though
/// its file stays; what is not committed does not count.
pub fn overlay_changes(repo: &Path, since: &str) -> Result<[(String, Vec<String>); 3], String> {
    let series = |rev: &str| -> Result<BTreeSet<String>, String> {
        let text = git(
            repo,
            &["show", &format!("{rev}:source/overlay/patch_scripts/series/series")],
        )?;
        Ok(series_of(&text).into_iter().collect())
    };
    let (old, new) = (series(since)?, series("HEAD")?);
    let changed = git(
        repo,
        &[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            since,
            "HEAD",
            "--",
            "source/overlay",
        ],
    )?;
    let changed: BTreeSet<&str> = changed
        .split('\0')
        .filter_map(|path| path.strip_prefix("source/overlay/"))
        .collect();
    let names = |patches: Vec<&String>| patches.into_iter().map(|p| name_of(p)).collect::<Vec<_>>();
    Ok([
        ("added".into(), names(new.difference(&old).collect())),
        ("removed".into(), names(old.difference(&new).collect())),
        (
            "refreshed".into(),
            names(
                new.intersection(&old)
                    .filter(|p| changed.contains(p.as_str()))
                    .collect(),
            ),
        ),
    ])
}

/// The newest upstream audit (ROADMAP P2.2) and its lines for the release notes: the list items of its section
/// "For the release notes", each joined onto one line. (None, []) when there is none.
pub fn audit_lines(repo: &Path) -> Result<(Option<String>, Vec<String>), String> {
    let folder = repo.join("docs").join("security");
    let mut docs: Vec<(usize, String)> = fs::read_dir(&folder)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("UPSTREAM_AUDIT_") && n.ends_with(".md"))
                .map(|n| {
                    let stem = n.trim_end_matches(".md").to_string();
                    (stem.chars().count(), n)
                })
                .collect()
        })
        .unwrap_or_default();
    docs.sort_by(|a, b| (a.0, a.1.trim_end_matches(".md")).cmp(&(b.0, b.1.trim_end_matches(".md"))));
    let Some((_, newest)) = docs.last() else {
        return Ok((None, Vec::new()));
    };
    let path = folder.join(newest);
    let data = fs::read(&path).map_err(|e| py::open_error(&e, &path))?;
    let text = py::decode(&data)?.replace("\r\n", "\n");
    static SECTION: OnceLock<Regex> = OnceLock::new();
    let section = re(&SECTION, r"(?ms)^## \d+\. For the release notes\n(.*?)(?:^## |\z)");
    let Some(found) = section.captures(&text) else {
        return Ok((Some(newest.clone()), Vec::new()));
    };
    let mut items: Vec<String> = Vec::new();
    let mut current = false;
    for line in py::splitlines(&found[1]) {
        if let Some(rest) = line.strip_prefix("- ") {
            items.push(py::strip(rest).to_string());
            current = true;
        } else if line.starts_with("  ") && current && !py::strip(line).is_empty() {
            if let Some(last) = items.last_mut() {
                last.push(' ');
                last.push_str(py::strip(line));
            }
        } else if py::strip(line).is_empty() {
            current = false;
        }
    }
    Ok((Some(newest.clone()), items))
}

/// Every patch path of a tree's series, conditional ones included (the parser of `thoron-build rebase-report`).
pub fn series_patches(tree: &Path) -> Result<Vec<String>, String> {
    let path = tree.join("patch_scripts").join("series").join("series");
    let text = py::read_text(&path, false).map_err(|e| e.to_string())?;
    Ok(series_of(&text))
}

/// The patch paths of a series' text.
fn series_of(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in py::splitlines(text) {
        let mut line = py::strip(raw).to_string();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        while line.starts_with('[') && line.contains(']') {
            let close = line.find(']').unwrap_or(0);
            line = py::strip(&line[close + 1..]).to_string();
        }
        let patch = match line.split_once(':') {
            Some((_, patch)) => py::strip(patch).to_string(),
            None => line,
        };
        out.push(patch);
    }
    out
}

/// The text of every patch of a tree's series that is there (path: text).
pub fn series_files(tree: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out: Vec<(String, String)> = Vec::new();
    for rel in series_patches(tree)? {
        let path = tree.join(&rel);
        if path.is_file() {
            let data = fs::read(&path).map_err(|e| py::open_error(&e, &path))?;
            let text = py::universal_newlines(&String::from_utf8_lossy(&data));
            match out.iter_mut().find(|(k, _)| *k == rel) {
                Some(pair) => pair.1 = text,
                None => out.push((rel, text)),
            }
        }
    }
    Ok(out)
}

pub fn label_of(line: &str) -> String {
    label_re()
        .captures(py::strip(line))
        .map(|c| py::strip(&c[1]).to_string())
        .unwrap_or_default()
}

/// A section's lines as the notes show them: in their order, but a label with more than MOST_SHOWN_PER_LABEL
/// lines folded into a closed block of its own, where the label's first line stood.
pub fn section_lines(lines: &[String]) -> Vec<String> {
    let count = |label: &str| lines.iter().filter(|s| label_of(s) == label).count();
    let mut out = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for s in lines {
        let label = label_of(s);
        if label.is_empty() || count(&label) <= MOST_SHOWN_PER_LABEL {
            out.push(format!("- {}", clean(s)));
        } else if !done.contains(&label) {
            done.push(label.clone());
            let group: Vec<String> = lines
                .iter()
                .filter(|x| label_of(x) == label)
                .map(|x| format!("- {}", clean(x)))
                .collect();
            out.extend([
                "".into(),
                "<details>".into(),
                format!("<summary>{} ({} changes)</summary>", clean(&label), group.len()),
                "".into(),
            ]);
            out.extend(group);
            out.extend(["".into(), "</details>".into(), "".into()]);
        }
    }
    out
}

/// Whether a line of the short changelog is for those who build and check Thoron (its label says so).
pub fn behind_the_scenes(line: &str) -> bool {
    label_re().captures(py::strip(line)).is_some_and(|c| {
        let label = py::casefold(py::strip(&c[1]));
        BEHIND_THE_SCENES.iter().any(|b| py::casefold(b) == label)
    })
}

/// The before-and-after speed report of a release (ROADMAP Q.9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PerfReport {
    /// Repository-relative POSIX path inside `docs/perf/` (for example `docs/perf/2026-12-11-0.1.1-to-0.1.2.md`).
    pub path: String,
    /// Optional full URL (for example on GitHub at the release's tag); falls back to `path` when None.
    pub url: Option<String>,
    /// Bullet lines from the report's `## Summary` section, if any.
    pub summary: Vec<String>,
}

/// Reads and validates a Q.9 before-and-after performance report inside `<repo>/docs/perf/`.
pub fn read_perf_report(repo: &Path, report_path: &Path, url: Option<String>) -> Result<PerfReport, NotesError> {
    let perf_dir = repo.join("docs").join("perf");
    let perf_canon = fs::canonicalize(&perf_dir)
        .map_err(|_| NotesError(format!("docs/perf does not exist in {}", py::path_str(repo))))?;
    let candidate = if report_path.is_absolute() || report_path.is_file() {
        report_path.to_path_buf()
    } else {
        repo.join(report_path)
    };
    let canon = fs::canonicalize(&candidate)
        .map_err(|_| NotesError(format!("performance report not found: {}", py::path_str(report_path))))?;
    if !canon.is_file() {
        return Err(NotesError(format!(
            "performance report is not a file: {}",
            py::path_str(report_path)
        )));
    }
    let rel_in_perf = canon.strip_prefix(&perf_canon).map_err(|_| {
        NotesError(format!(
            "performance report must live inside docs/perf/: {}",
            py::path_str(report_path)
        ))
    })?;
    let is_md = canon
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("md"));
    if !is_md {
        return Err(NotesError(format!(
            "performance report must be a .md file: {}",
            py::path_str(report_path)
        )));
    }
    let data = fs::read(&canon).map_err(|e| NotesError(py::open_error(&e, &canon)))?;
    let text = py::decode(&data).map_err(NotesError)?.replace("\r\n", "\n");
    let trimmed = py::strip(text.strip_prefix('\u{feff}').unwrap_or(&text));
    if trimmed.is_empty() {
        return Err(NotesError(format!(
            "{} is empty: leave --perf-report out when there is no report",
            py::path_str(report_path)
        )));
    }
    static SUMMARY_SECTION: OnceLock<Regex> = OnceLock::new();
    let summary_re = re(&SUMMARY_SECTION, r"(?ms)^## Summary\n(.*?)(?:^## |\z)");
    let mut summary = Vec::new();
    if let Some(cap) = summary_re.captures(trimmed) {
        for line in py::splitlines(&cap[1]) {
            if let Some(rest) = line.strip_prefix("- ") {
                let item = clean(py::strip(rest));
                if !item.is_empty() {
                    summary.push(item);
                }
            }
        }
    }
    let rel_posix = rel_in_perf
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/");
    Ok(PerfReport {
        path: format!("docs/perf/{rel_posix}"),
        url,
        summary,
    })
}

/// The tag, the commit, the Chromium tag, the licence bundle and the banner of a release (L.2, B.4).
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub tag: String,
    pub commit: String,
    pub chromium_tag: String,
    pub licences: String,
    pub banner: Option<String>,
}

/// What the notes of a release are made of; `version` is the build number, `thoron_version` the one people see.
#[derive(Clone, Debug, Default)]
pub struct Release {
    pub version: String,
    pub chromium_old: String,
    pub chromium_new: String,
    pub repo: PathBuf,
    pub since: String,
    pub upstream: Option<PathBuf>,
    pub upstream_since: Option<String>,
    pub series: Option<[(String, Vec<String>); 3]>,
    pub security: Option<Vec<Value>>,
    pub artifacts: Option<Vec<String>>,
    pub highlights: Option<String>,
    /// The release's lines of the short changelog (release_changes); without them the commits are grouped by
    /// prefix.
    pub changes: Option<Sections>,
    pub thoron_version: Option<String>,
    pub source: Option<Source>,
    pub audit: Option<(String, Vec<String>)>,
    pub perf_report: Option<PerfReport>,
}

/// Why notes could not be made: a refusal, or an error of git, a file or a value (Python's other errors).
#[derive(Debug)]
pub enum RenderError {
    Notes(NotesError),
    Other(String),
}

impl From<NotesError> for RenderError {
    fn from(e: NotesError) -> RenderError {
        RenderError::Notes(e)
    }
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Notes(e) => f.write_str(&e.0),
            RenderError::Other(text) => f.write_str(text),
        }
    }
}

pub fn render(r: &Release) -> Result<String, RenderError> {
    render_with(r, &log)
}

/// What reads the commits of a repository since a tag (git log); the release program's tests give their own.
pub type Log<'a> = &'a dyn Fn(&Path, &str) -> Result<Vec<Commit>, String>;

/// `render`, with the commits read by `log`.
pub fn render_with(r: &Release, log: Log) -> Result<String, RenderError> {
    let thoron_version = r.thoron_version.as_deref().filter(|v| !v.is_empty());
    let built = match thoron_version {
        Some(t) => format!("Thoron {t} (build {})", r.version),
        None => format!("Thoron {}", r.version),
    };
    let mut out: Vec<String> = Vec::new();
    // ROADMAP B.4: the release banner, from the release's own tag (branding/thoron/social/)
    if let Some(banner) = r
        .source
        .as_ref()
        .and_then(|s| s.banner.as_deref())
        .filter(|b| !b.is_empty())
    {
        out.extend([format!("![Thoron]({banner})"), String::new()]);
    }
    out.extend([
        format!("# Thoron {}", thoron_version.unwrap_or(&r.version)),
        String::new(),
        format!(
            "{built} is based on Chromium {} and the Thorium patch series.",
            r.chromium_new
        ),
        String::new(),
    ]);
    if let Some(highlights) = r.highlights.as_deref().filter(|h| !h.is_empty()) {
        out.extend(["## Highlights".into(), String::new(), clean(highlights), String::new()]);
    }
    out.extend(["## Chromium".into(), String::new()]);
    if r.chromium_old == r.chromium_new {
        out.push(format!(
            "Chromium {}, unchanged since the last release.",
            r.chromium_new
        ));
    } else {
        out.push(format!(
            "Chromium {} to {}. Details: [Chrome Releases]({CHROME_RELEASES}).",
            r.chromium_old, r.chromium_new
        ));
    }
    if let Some(security) = r.security.as_ref().filter(|s| !s.is_empty()) {
        out.extend([String::new(), "### Security fixes".into(), String::new()]);
        for f in sort_security(security)? {
            out.push(format!(
                "- {} ({}): {}",
                shown(f.get("cve")),
                shown(f.get("severity")),
                clean(&shown(f.get("title")))
            ));
        }
    }
    let entries = log(&r.repo, &r.since).map_err(RenderError::Other)?;
    let subjects: Vec<String> = entries.iter().map(|e| e.subject.clone()).collect();
    let groups = group_commits(&subjects);
    out.extend([String::new(), "## Thoron changes".into()]);
    let listed: Vec<(String, Vec<String>)> = match &r.changes {
        Some(changes) => SECTIONS
            .iter()
            .map(|n| (n.to_string(), section(changes, n).cloned().unwrap_or_default()))
            .collect(),
        None => groups.clone(),
    };
    let mut folded: Vec<(String, String)> = Vec::new();
    for (title, lines) in &listed {
        let foldable = r.changes.is_some() && !NEVER_FOLDED.contains(&title.as_str());
        let shown_lines: Vec<String> = lines
            .iter()
            .filter(|s| !(foldable && behind_the_scenes(s)))
            .cloned()
            .collect();
        folded.extend(
            lines
                .iter()
                .filter(|s| foldable && behind_the_scenes(s))
                .map(|s| (title.clone(), s.clone())),
        );
        if !shown_lines.is_empty() {
            out.extend([String::new(), format!("### {title}"), String::new()]);
            if r.changes.is_some() {
                out.extend(section_lines(&shown_lines));
            } else {
                out.extend(shown_lines.iter().map(|s| format!("- {}", clean(s))));
            }
        }
    }
    if !folded.is_empty() {
        // every line stays in the notes; those for the people who build and check Thoron are folded away
        let n = folded.len();
        out.extend([
            String::new(),
            "<details>".into(),
            format!(
                "<summary>Behind the scenes: {n} change{} to how Thoron is built, checked and documented</summary>",
                if n != 1 { "s" } else { "" }
            ),
            String::new(),
        ]);
        for title in SECTIONS {
            let lines: Vec<&String> = folded
                .iter()
                .filter(|(name, _)| name == title)
                .map(|(_, s)| s)
                .collect();
            if !lines.is_empty() {
                out.extend([format!("**{title}**"), String::new()]);
                out.extend(lines.iter().map(|s| format!("- {}", clean(s))));
                out.push(String::new());
            }
        }
        out.push("</details>".into());
    }
    if !listed.iter().any(|(_, lines)| !lines.is_empty()) {
        out.extend([String::new(), "No changes of our own.".into()]);
    }
    out.extend([String::new(), "## Upstream Thorium".into(), String::new()]);
    match (&r.upstream, r.upstream_since.as_deref().filter(|s| !s.is_empty())) {
        (Some(upstream), Some(since)) => {
            let up: Vec<Commit> = log(upstream, since)
                .map_err(RenderError::Other)?
                .into_iter()
                .filter(|e| !merge_re().is_match(&e.subject))
                .collect();
            if up.is_empty() {
                out.push("No new upstream commits.".into());
            } else {
                out.extend(up.iter().map(|e| format!("- {} ({})", clean(&e.subject), e.author)));
                let mut counts: Vec<(String, usize)> = Vec::new();
                for e in &up {
                    match counts.iter_mut().find(|(a, _)| *a == e.author) {
                        Some(c) => c.1 += 1,
                        None => counts.push((e.author.clone(), 1)),
                    }
                }
                counts.sort_by_key(|c| std::cmp::Reverse(c.1));
                let thanks: Vec<String> = counts
                    .iter()
                    .map(|(a, n)| format!("{a} ({n} commit{})", if *n != 1 { "s" } else { "" }))
                    .collect();
                out.extend([String::new(), format!("Thanks to: {}.", thanks.join(", "))]);
            }
        }
        _ => out.push("No new upstream commits.".into()),
    }
    if let Some((name, lines)) = r.audit.as_ref().filter(|(_, l)| !l.is_empty()) {
        out.extend([
            String::new(),
            "## Upstream audit".into(),
            String::new(),
            format!("Every change taken from upstream was audited before this release (`docs/security/{name}`):"),
            String::new(),
        ]);
        out.extend(lines.iter().map(|l| format!("- {}", clean(l))));
    }
    // two releases that were not compared get no section: "none" would say that no patch changed
    if let Some(series) = &r.series {
        out.extend([String::new(), "## Patches".into(), String::new()]);
        for (key, title) in [("added", "Added"), ("removed", "Removed"), ("refreshed", "Refreshed")] {
            let names: Vec<String> = series
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap_or_default();
            let shown_names = if names.is_empty() {
                "none".to_string()
            } else {
                names.iter().map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ")
            };
            out.push(format!("- {title}: {shown_names}"));
        }
    }
    let messages: Vec<String> = entries.iter().map(|e| format!("{}\n{}", e.subject, e.body)).collect();
    let fixed = issues(&messages);
    out.extend([String::new(), "## Fixed issues".into(), String::new()]);
    out.push(if fixed.is_empty() {
        "None reported.".into()
    } else {
        fixed.iter().map(|n| format!("#{n}")).collect::<Vec<_>>().join(", ")
    });
    if let Some(perf) = &r.perf_report {
        let target = perf.url.as_deref().filter(|u| !u.is_empty()).unwrap_or(&perf.path);
        out.extend([
            String::new(),
            "## Performance".into(),
            String::new(),
            format!(
                "Before-and-after speed test (ROADMAP Q.9): [`{}`]({target}).",
                perf.path
            ),
        ]);
        if !perf.summary.is_empty() {
            out.push(String::new());
            out.extend(perf.summary.iter().map(|s| format!("- {}", clean(s))));
        }
    }
    out.extend([String::new(), "## Downloads".into(), String::new()]);
    let mut rows = Vec::new();
    for l in r.artifacts.iter().flatten() {
        if py::strip(l).is_empty() {
            continue;
        }
        // `l.split(None, 1)`: a hash followed only by white space is one part too, which Python could not unpack
        let trimmed = l.trim_start_matches(py::is_space);
        let split = trimmed
            .find(py::is_space)
            .map(|at| (&trimmed[..at], trimmed[at..].trim_start_matches(py::is_space)))
            .filter(|(_, rest)| !rest.is_empty());
        let Some((h, rest)) = split else {
            return Err(RenderError::Other(
                "not enough values to unpack (expected 2, got 1)".into(),
            ));
        };
        rows.push((h.to_string(), py::strip(rest).trim_start_matches('*').to_string()));
    }
    if rows.is_empty() {
        out.push("The files are attached to this release with `SHA256SUMS` and its signature.".into());
    } else {
        out.extend(["| File | SHA-256 |".into(), "|---|---|".into()]);
        out.extend(rows.iter().map(|(h, n)| format!("| `{n}` | `{h}` |")));
        out.extend([
            String::new(),
            "Check the files against `SHA256SUMS` and its signature, as described in the README (Verifying downloads)."
                .into(),
        ]);
    }
    if let Some(source) = &r.source {
        out.extend([
            String::new(),
            "## Source and licences".into(),
            String::new(),
            format!(
                "The source of this release is the tag `{}` of this repository (commit `{}`), applied to Chromium at \
                 its tag `{}`. Parts of Thoron are under the GNU General Public License version 3; `NOTICE` says \
                 which. Its text and the other licence texts are in `{}`, and in the browser at `chrome://credits`.",
                source.tag, source.commit, source.chromium_tag, source.licences
            ),
        ]);
    }
    out.extend([
        String::new(),
        "## Credits".into(),
        String::new(),
        "Thoron is based on [Thorium](https://github.com/Alex313031/thorium) by Alex313031 and gz83, and on Chromium \
         by The Chromium Authors. Every contributor and patch source is credited in [CREDITS.md](CREDITS.md)."
            .into(),
        String::new(),
    ]);
    let text = out.join("\n");
    if text.contains(['\u{2013}', '\u{2014}']) {
        return Err(NotesError("long dash left in the notes".into()).into());
    }
    Ok(text)
}

fn opts() -> Vec<Opt> {
    vec![
        Opt::value("--version").required(),
        Opt::value("--chromium-old").required(),
        Opt::value("--chromium-new").required(),
        Opt::value("--repo").required(),
        Opt::value("--since").required(),
        Opt::value("--upstream"),
        Opt::value("--upstream-since"),
        Opt::value("--series-old"),
        Opt::value("--series-new"),
        Opt::value("--security"),
        Opt::value("--sha256sums"),
        Opt::value("--highlights"),
        Opt::value("--perf-report")
            .help("before-and-after speed report in docs/perf/ linked from the notes (ROADMAP Q.9)"),
        Opt::value("--changelog").help("CHANGELOG.md in its short form: Thoron's changes come from it"),
        Opt::value("--thoron-version").help(
            "Thoron's own version, such as 0.1.2: the notes' title, and the changelog section taken when there is one",
        ),
        Opt::value("--out").required(),
    ]
}

/// A file's text as `read_text(encoding="utf-8")` reads it, both of its errors (OSError, ValueError) caught.
fn text_of(path: &Path, sig: bool) -> Result<String, String> {
    py::read_text(path, sig).map_err(|e| e.to_string())
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parser = Parser::new("thoron-release changelog", DOC, opts());
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let path = |name: &str| a.get(name).map(PathBuf::from);
    let made = (|| -> Result<String, String> {
        let series = match (path("--series-old"), path("--series-new")) {
            (Some(old), Some(new)) => Some(series_changes(&series_files(&old)?, &series_files(&new)?)),
            _ => None,
        };
        let changes = match path("--changelog") {
            Some(changelog) => {
                let text = text_of(&changelog, true)?;
                Some(release_changes(&text, a.get("--thoron-version")).map_err(|e| e.0)?.1)
            }
            None => None,
        };
        let security = match path("--security") {
            Some(file) => Some(read_security(&file)?.map_err(|e| e.0)?),
            None => None,
        };
        let artifacts = match path("--sha256sums") {
            Some(file) => Some(
                py::splitlines(&text_of(&file, false)?)
                    .into_iter()
                    .map(String::from)
                    .collect(),
            ),
            None => None,
        };
        let highlights = match path("--highlights") {
            Some(file) => Some(text_of(&file, false)?),
            None => None,
        };
        let repo = path("--repo").unwrap_or_default();
        let perf_report = match path("--perf-report") {
            Some(file) => Some(read_perf_report(&repo, &file, None).map_err(|e| e.0)?),
            None => None,
        };
        let release = Release {
            version: a.get("--version").unwrap_or_default().into(),
            chromium_old: a.get("--chromium-old").unwrap_or_default().into(),
            chromium_new: a.get("--chromium-new").unwrap_or_default().into(),
            repo,
            since: a.get("--since").unwrap_or_default().into(),
            upstream: path("--upstream"),
            upstream_since: a.get("--upstream-since").map(String::from),
            series,
            security,
            artifacts,
            highlights,
            changes,
            thoron_version: a.get("--thoron-version").map(String::from),
            source: None,
            audit: None,
            perf_report,
        };
        render(&release).map_err(|e| e.to_string())
    })();
    let text = match made {
        Ok(text) => text,
        Err(text) => {
            let _ = writeln!(err, "changelog: {text}");
            return 2;
        }
    };
    let target = path("--out").unwrap_or_default();
    if let Err(e) = fs::write(&target, text.as_bytes()) {
        // an uncaught OSError: its class (FileNotFoundError, PermissionError, ...) and its text
        let _ = writeln!(err, "{}", thoron_common::python::open_error(&e, &py::path_str(&target)));
        return 1;
    }
    let _ = writeln!(out, "wrote {}", py::path_str(&target));
    0
}
