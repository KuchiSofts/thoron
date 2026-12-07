// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Licence inventory of every patch in an upstream patch series (ROADMAP L.1), as the Python patch-licenses tool
//! made it.
//!
//! Priority: `Origin:` / `License:` header lines in the patch; otherwise our audited research row (`--research`, a
//! TSV: patch, origin, license, evidence); otherwise the patch's row in `docs/PATCHES.md`, matched against the
//! project/licence table in `CREDITS.md`; otherwise UNKNOWN. A patch that draws on a project whose licence is not
//! yet confirmed stays UNKNOWN (never guessed); one whose author publishes no licence at all is NOT STATED. Exit
//! status 1 while any patch is UNKNOWN or NOT STATED, or a research row names a patch not in the series.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::paths::{display, name as path_name};
use thoron_common::python::{self as py, repr};
use thoron_common::python::{
    char_before, char_count, head, is_word, lstrip, read_text, read_text_lossy, search_where, splitlines, strip, SPACE,
};

use crate::series::parse_series;

pub const NOT_STATED: &str = "NOT STATED";
pub const UNKNOWN: &str = "UNKNOWN";
pub const BLOCKING: [&str; 2] = [UNKNOWN, NOT_STATED];
pub const LICENCE_IDS: [&str; 11] = [
    "BSD-2-Clause",
    "BSD-3-Clause",
    "MIT",
    "Apache-2.0",
    "MPL-2.0",
    "GPL-2.0-only",
    "GPL-3.0",
    "LGPL-2.1",
    "ISC",
    "Unlicense",
    "public domain",
];
const LONG_DASHES: [char; 2] = ['\u{2013}', '\u{2014}'];

/// One patch's licence: where it comes from, under which licence, and why we say so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub patch: String,
    pub origin: String,
    pub license: String,
    pub evidence: String,
}

impl Row {
    pub fn new(patch: &str, origin: &str, license: &str, evidence: &str) -> Row {
        Row {
            patch: patch.into(),
            origin: origin.into(),
            license: license.into(),
            evidence: evidence.into(),
        }
    }
}

/// A project of CREDITS.md: its link (lower case, no trailing `/`) and its licence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub link: String,
    pub license: String,
}

/// The projects of CREDITS.md in their order (a name given twice keeps its first place and its last row).
pub type Projects = Vec<(String, Project)>;
/// The audited research rows, by patch.
pub type Research = BTreeMap<String, Row>;

fn compile(cell: &'static OnceLock<Regex>, pattern: impl FnOnce() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pattern()).expect("a valid pattern"))
}

macro_rules! pattern {
    ($name:ident, $make:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            compile(&R, $make)
        }
    };
}

pattern!(header_re, || format!(
    r"(?im)^(Origin|Author|License):[{SPACE}]*(.+?)[{SPACE}]*$"
));
pattern!(link_re, || r"\[([^\]]*)\]\([^)]*\)".to_string());
pattern!(not_stated_re, || r"(?i)not stated".to_string());
pattern!(pending_re, || r"(?i)inventory|pending|unknown".to_string());
pattern!(chromium_re, || r"(?i)crrev\.com|chromium-review|chromium\.googlesource"
    .to_string());
pattern!(backport_re, || r"(?i)backport".to_string());
pattern!(thorium_re, || r"Thorium".to_string());
pattern!(brackets_re, || r"\([^)]*\)".to_string());
pattern!(idea_from_re, || format!(r"(?i)^idea from[{SPACE}]+"));

/// The cells of a Markdown table row: `line.strip().strip("|").split("|")`, each stripped.
fn cells(line: &str) -> Vec<String> {
    strip(line)
        .trim_matches('|')
        .split('|')
        .map(|c| strip(c).to_string())
        .collect()
}

/// The projects and their licences from CREDITS.md's table (Project | Link | Licence).
pub fn load_projects(credits_md: &str) -> Projects {
    let mut projects: Projects = Vec::new();
    for line in splitlines(credits_md) {
        let cells = cells(line);
        if cells.len() != 3 || !cells[1].starts_with("http") {
            continue;
        }
        let mut license = cells[2].clone();
        if not_stated_re().is_match(&license) {
            license = NOT_STATED.to_string();
        } else if pending_re().is_match(&license) {
            license = UNKNOWN.to_string();
        }
        let project = Project {
            link: cells[1].trim_end_matches('/').to_lowercase(),
            license,
        };
        match projects.iter_mut().find(|(name, _)| *name == cells[0]) {
            Some(entry) => entry.1 = project,
            None => projects.push((cells[0].clone(), project)),
        }
    }
    projects
}

/// Audited origin rows. Every licence is an allowed id (joined by ` AND `) or NOT STATED; Err (Python's
/// ValueError) names the first line that is not.
pub fn load_research(tsv: &str) -> Result<Research, String> {
    let mut rows = Research::new();
    for (index, line) in splitlines(tsv).into_iter().enumerate() {
        let number = index + 1;
        if strip(line).is_empty() || line.starts_with('#') || line.starts_with("patch\t") {
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 4 || !parts.iter().all(|c| !strip(c).is_empty()) {
            return Err(format!("research line {number}: expected 4 tab-separated cells"));
        }
        let [patch, origin, licence, evidence] = [0, 1, 2, 3].map(|i| strip(parts[i]));
        if line.contains(LONG_DASHES) {
            return Err(format!("research line {number}: long dash"));
        }
        if licence != NOT_STATED && !licence.split(" AND ").all(|part| LICENCE_IDS.contains(&part)) {
            return Err(format!(
                "research line {number}: licence {} is not an allowed id",
                repr(licence)
            ));
        }
        if rows.contains_key(patch) {
            return Err(format!("research line {number}: duplicate row for {patch}"));
        }
        rows.insert(patch.to_string(), Row::new(patch, origin, licence, evidence));
    }
    Ok(rows)
}

fn row_for<'a>(patches_md: &'a str, name: &str) -> Option<&'a str> {
    let quoted = format!("`{name}`");
    splitlines(patches_md)
        .into_iter()
        .find(|l| lstrip(l).starts_with('|') && l.contains(&quoted))
}

/// A cell's text: links as their words, long dashes as `-`, `|` as `/`, at most `limit` characters.
fn clean(text: &str, limit: usize) -> String {
    let words = link_re().replace_all(text, "$1");
    let text = words.replace(LONG_DASHES, "-").replace('|', "/");
    let text = strip(&text);
    if char_count(text) <= limit {
        text.to_string()
    } else {
        format!("{}...", head(text, limit - 3))
    }
}

fn word_or_dash(c: char) -> bool {
    is_word(c) || c == '-'
}

/// Whether `row` names `core` as a whole word (`(?i)(?<![\w-])core(?![\w-])`).
fn names_project(row: &str, core: &str) -> bool {
    thread_local! {
        static CACHE: RefCell<HashMap<String, Regex>> = RefCell::new(HashMap::new());
    }
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let re = cache.entry(core.to_string()).or_insert_with(|| {
            Regex::new(&format!("(?i){}", regex::escape(core))).expect("an escaped pattern is valid")
        });
        search_where(re, row, |c| {
            let whole = c.get(0).expect("group 0 always matches");
            let before = char_before(row, whole.start()).is_none_or(|p| !word_or_dash(p));
            let after = row[whole.end()..].chars().next().is_none_or(|n| !word_or_dash(n));
            before && after
        })
    })
}

/// The fallbacks, used only when no third-party project matched: Thorium, then Chromium.
fn fallback(row: &str) -> Option<(&'static str, &'static str)> {
    let thorium = search_where(thorium_re(), row, |c| {
        let whole = c.get(0).expect("group 0 always matches");
        char_before(row, whole.start()).is_none_or(|p| !is_word(p))
            && row[whole.end()..].chars().next().is_none_or(|n| !is_word(n))
    });
    if thorium {
        return Some(("Thorium", "BSD-3-Clause"));
    }
    let backport = search_where(backport_re(), row, |c| {
        char_before(row, c.get(0).expect("group 0 always matches").start()).is_none_or(|p| !is_word(p))
    });
    if chromium_re().is_match(row) || backport {
        return Some(("Chromium", "BSD-3-Clause"));
    }
    None
}

/// The header lines of a patch (before its first file): `origin`, `author` and `license`, the last of each.
fn header_fields(patch_text: &str) -> BTreeMap<String, String> {
    // the header is everything before the first file of the patch, however long its description is
    let head = patch_text.split("\ndiff --git ").next().unwrap_or_default();
    header_re()
        .captures_iter(head)
        .map(|c| (c[1].to_lowercase(), c[2].to_string()))
        .collect()
}

/// One patch's licence row.
pub fn classify(
    patch_text: &str,
    patches_md: &str,
    name: &str,
    projects: &Projects,
    research: Option<&Research>,
) -> Row {
    let fields = header_fields(patch_text);
    if let Some(license) = fields.get("license") {
        // a header that agrees with the research or PATCHES.md (for example one written from them by
        // patch-headers) keeps their evidence; otherwise the header wins
        let without = classify("", patches_md, name, projects, research);
        if without.license == *license {
            return without;
        }
        let origin = fields.get("origin").map_or("unstated", String::as_str);
        return Row::new(name, origin, license, "patch header");
    }
    if let Some(found) = research.and_then(|r| r.get(name)) {
        return Row::new(
            name,
            &found.origin,
            &found.license,
            &format!("research: {}", clean(&found.evidence, 220)),
        );
    }
    let Some(row) = row_for(patches_md, name) else {
        return Row::new(name, "unknown", UNKNOWN, "not listed in docs/PATCHES.md");
    };
    let description = strip(row)
        .trim_matches('|')
        .split('|')
        .skip(1)
        .collect::<Vec<_>>()
        .join("|");
    let lowered = row.to_lowercase();
    let mut matched: Vec<(String, String)> = Vec::new();
    for (project, info) in projects {
        let core = project.split(" (").next().unwrap_or_default();
        if lowered.contains(&info.link) || names_project(row, core) {
            matched.push((core.to_string(), info.license.clone()));
        }
    }
    if matched.is_empty() {
        if let Some((origin, licence)) = fallback(row) {
            matched.push((origin.to_string(), licence.to_string()));
        }
    }
    if matched.is_empty() {
        return Row::new(name, "unknown", UNKNOWN, &clean(&description, 160));
    }
    let licences: BTreeSet<&str> = matched.iter().map(|(_, l)| l.as_str()).collect();
    let blocking: Vec<&str> = BLOCKING.iter().copied().filter(|b| licences.contains(b)).collect();
    let licence = match blocking.first() {
        Some(first) => first.to_string(),
        None => licences.into_iter().collect::<Vec<_>>().join(" AND "),
    };
    let origin = matched.iter().map(|(o, _)| o.as_str()).collect::<Vec<_>>().join(", ");
    Row::new(name, &origin, &licence, &clean(&description, 160))
}

/// The inventory as Markdown: the blocking rows first, a summary, one row per patch.
pub fn render_table(rows: &[Row], source: &str) -> String {
    let mut rows: Vec<&Row> = rows.iter().collect();
    rows.sort_by_cached_key(|r| {
        (
            !BLOCKING.contains(&r.license.as_str()),
            r.license != UNKNOWN,
            r.patch.to_lowercase(),
        )
    });
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &rows {
        *counts.entry(r.license.as_str()).or_default() += 1;
    }
    let summary: Vec<String> = counts.iter().map(|(lic, n)| format!("{lic}: {n}")).collect();
    let mut out = vec![
        "# Patch licence inventory".to_string(),
        String::new(),
        format!("Generated by `thoron-legal patch-licenses` from {source}: each patch's header, else our audited"),
        "research in `tools/legal/patch_origins.tsv` (method: `docs/legal/PATCH_ORIGINS.md`), else its row in"
            .to_string(),
        "the upstream `docs/PATCHES.md`, matched against the project licences in `CREDITS.md`. Rows marked".to_string(),
        "**UNKNOWN** need research and rows marked **NOT STATED** need the author's permission (or a rewrite)"
            .to_string(),
        "before the first release (ROADMAP **L.1**).".to_string(),
        String::new(),
        format!("Summary: {} (total {})", summary.join(", "), rows.len()),
        String::new(),
        "| Patch | Origin | Licence | Evidence |".to_string(),
        "|---|---|---|---|".to_string(),
    ];
    for r in rows {
        let licence = if BLOCKING.contains(&r.license.as_str()) {
            format!("**{}**", r.license)
        } else {
            r.license.clone()
        };
        out.push(format!("| `{}` | {} | {licence} | {} |", r.patch, r.origin, r.evidence));
    }
    out.join("\n") + "\n"
}

/// The rows of an inventory as render_table wrote it (the release script reads them, ROADMAP L.3).
pub fn read_table(markdown: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in splitlines(markdown) {
        let cells = cells(line);
        if cells.len() == 4 && char_count(&cells[0]) > 2 && cells[0].starts_with('`') && cells[0].ends_with('`') {
            rows.push(Row::new(
                cells[0].trim_matches('`'),
                &cells[1],
                cells[2].trim_matches('*'),
                &cells[3],
            ));
        }
    }
    rows
}

/// The projects and people an Origin cell names, without what stands in brackets:
/// `Thorium (Alex313031, gz83); idea from Iridium` names Thorium and Iridium.
pub fn origin_names(origin: &str) -> Vec<String> {
    let bare = brackets_re().replace_all(origin, "");
    bare.split([',', ';'])
        .map(|part| strip(&idea_from_re().replace(strip(part), "")).to_string())
        .filter(|name| !name.is_empty())
        .collect()
}

/// The last line of the traceback of what Python raised reading or writing `path` (`open`, `Path.read_text`):
/// `FileNotFoundError: [Errno 2] No such file or directory: '...'`, or the UnicodeDecodeError.
pub fn file_error(error: &io::Error, path: &Path) -> String {
    if py::is_decode_error(error) {
        return format!("UnicodeDecodeError: {error}");
    }
    let e = py::open_error(error, &display(path));
    format!("{}: {}", e.class, e.message)
}

/// The same for Python's `os` functions (`Path.mkdir`): `FileExistsError: [WinError 183] ...: '...'`.
pub fn os_error(error: &io::Error, path: &Path) -> String {
    let e = py::os_error(error, &display(path));
    format!("{}: {}", e.class, e.message)
}

/// Every patch path in the series, conditional ones included (the rebase report's parser). Err: what Python raised.
pub fn series_patches(tree: &Path) -> Result<Vec<String>, String> {
    let path = tree.join("patch_scripts").join("series").join("series");
    let text = read_text(&path).map_err(|e| file_error(&e, &path))?;
    Ok(parse_series(&text))
}

/// What `thoron-legal patch-licenses` does: the inventory written to `out`. Returns the lines it prints and its exit
/// status; Err for what stops it.
pub fn run(
    tree: &Path,
    credits: &Path,
    out: &Path,
    source: &str,
    research: Option<&Path>,
) -> Result<(Vec<String>, u8), String> {
    let read = |path: &Path| read_text(path).map_err(|e| file_error(&e, path));
    let projects = load_projects(&read(credits)?);
    let research = match research {
        Some(path) => load_research(&read(path)?).map_err(|m| format!("ValueError: {m}"))?,
        None => Research::new(),
    };
    let patches_md_path = tree.join("docs").join("PATCHES.md");
    let patches_md = read_text_lossy(&patches_md_path).map_err(|e| file_error(&e, &patches_md_path))?;
    let mut rows = Vec::new();
    for rel in series_patches(tree)? {
        let path = tree.join(&rel);
        let name = path_name(&rel);
        if !path.is_file() {
            rows.push(Row::new(&name, "unknown", UNKNOWN, "patch file missing"));
            continue;
        }
        let text = read_text_lossy(&path).map_err(|e| file_error(&e, &path))?;
        rows.push(classify(&text, &patches_md, &name, &projects, Some(&research)));
    }
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| os_error(&e, parent))?;
    }
    fs::write(out, render_table(&rows, source)).map_err(|e| file_error(&e, out))?;
    let unknown = rows.iter().filter(|r| r.license == UNKNOWN).count();
    let not_stated = rows.iter().filter(|r| r.license == NOT_STATED).count();
    let in_series: BTreeSet<&str> = rows.iter().map(|r| r.patch.as_str()).collect();
    let stale: Vec<&String> = research
        .keys()
        .filter(|name| !in_series.contains(name.as_str()))
        .collect();
    let mut lines = vec![format!(
        "{} patches; {unknown} UNKNOWN; {not_stated} NOT STATED -> {}",
        rows.len(),
        display(out)
    )];
    lines.extend(
        stale
            .iter()
            .map(|name| format!("stale research row (patch not in the series): {name}")),
    );
    let failed = unknown > 0 || not_stated > 0 || !stale.is_empty();
    Ok((lines, u8::from(failed)))
}
