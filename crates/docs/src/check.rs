// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Docs and privacy linter - part of the definition of done for every change.
//!
//! Checks: relative links (inline, reference-style, nested badges, HTML href/src) resolve to files that exist with
//! exact case, inside the repository and not git-ignored; CHANGELOG has [Unreleased], well-formed releases and the
//! short form (one line per change under Added, Changed, Fixed, Removed and Security); the wiki pages in docs/wiki
//! have a home page and link only to pages that exist; ROADMAP has its date, legend and unique task IDs; the
//! README's Chromium badge names the Chromium of source/UPSTREAM.json and its release lines the newest release of
//! the CHANGELOG; with
//! `--private`, every text file we author contains no personal paths, personal e-mails or entries from the owner's
//! private-strings list (never echoed), and nothing that describes one particular PC: no path on a drive other than
//! C: (examples use the C: drive or a `<placeholder>`) and no exact CPU or GPU model (a build note names the class:
//! cores and memory). A line containing "privacy-check: allow" is skipped (test fixtures only).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use regex::{Captures, Regex};
use thoron_common::paths::{
    as_posix, display, glob, home, os_join, os_normpath, os_relpath, same_name, sort_key, sort_paths, stem,
};
use thoron_common::paths::{plain, resolve};
use thoron_common::python::{
    captures_where, char_before, is_word, lstrip, read_text, read_text_lossy, search_where, splitlines, strip, unquote,
    SPACE,
};

use crate::changelog::short_changelog;
use crate::roadmap;

/// A line holding this is not checked for private data (test fixtures only).
pub const ALLOW_MARKER: &str = "privacy-check: allow";
/// Account names a home folder path may have: examples, and the plain account of the throwaway Linux test
/// machines `thoron-qa wsl-test-vm` makes.
pub const HOME_ALLOWED: [&str; 3] = ["user", "alex", "tester"];
const LEGEND_SYMBOLS: [&str; 4] = ["\u{2b1c}", "\u{1f504}", "\u{2705}", "\u{26d4}"];

/// Files we author. Upstream docs are reference material: they legitimately contain upstream maintainers' public
/// paths and e-mails and some pre-existing broken links (tracked in ROADMAP D.3).
pub const OWNED_DOC_GLOBS: [&str; 14] = [
    "README.md",
    "ROADMAP.md",
    "CHANGELOG.md",
    "CREDITS.md",
    "SECURITY.md",
    "CONTRIBUTING.md",
    "SUPPORT.md",
    ".github/**/*.md",
    "docs/design/**/*.md",
    "docs/legal/**/*.md",
    "docs/build/**/*.md",
    "source/*.md",
    "tools/**/*.md",
    "branding/**/*.md",
];
const OWNED_PRIVATE_EXTRA: [&str; 13] = [
    "NOTICE",
    ".gitignore",
    ".github/**/*.yml",
    "Cargo.toml",
    ".cargo/*.toml",
    "crates/**/*.rs",
    "crates/**/*.toml",
    "tools/**/*.py",
    "tools/**/*.ps1",
    "tools/**/*.sh",
    "docs/**/*.md",
    "branding/**/*.svg",
    "branding/**/*.html",
];
/// Reference copies of upstream's docs.
pub const NOT_OURS: &str = "docs/upstream/";
const LINK_EXTRA: [&str; 1] = ["docs/upstream/**/*.md"];

pub const WIKI_DIR: &str = "docs/wiki";
pub const WIKI_HOME: &str = "Home.md";

/// The files whose links are checked.
pub fn link_globs() -> Vec<&'static str> {
    OWNED_DOC_GLOBS.iter().chain(&LINK_EXTRA).copied().collect()
}

/// The patches of the browser source: other people's text too, so only what nobody sees is refused in them.
const HIDDEN_EXTRA: [&str; 1] = ["source/**/*.patch"];

/// The files we author, checked for long dashes, damage, characters nobody sees and private data.
pub fn owned_private_globs() -> Vec<&'static str> {
    OWNED_DOC_GLOBS.iter().chain(&OWNED_PRIVATE_EXTRA).copied().collect()
}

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

// The patterns of the Python docs check. Python's `\s` is SPACE here; a look-behind, a look-ahead or a `\b` that
// the regex crate does not have is checked in code where the pattern is used.
pattern!(inline_link_re, || format!(
    r#"\]\([{SPACE}]*<?([^){SPACE}>]+)>?(?:[{SPACE}]+"[^"]*")?[{SPACE}]*\)"#
));
pattern!(reference_def_re, || format!(
    r"^[{SPACE}]{{0,3}}\[[^\]]+\]:[{SPACE}]*<?([^{SPACE}>]+)>?"
));
// `\b(?:href|src)...`: the `\b` is checked in code
pattern!(html_attr_re, || format!(
    r#"(?i)(?:href|src)[{SPACE}]*=[{SPACE}]*["']([^"']+)["']"#
));
pattern!(inline_code_re, || r"`[^`]*`".to_string());
pattern!(external_re, || r"(?i)^(?:[a-z][a-z0-9+.-]*:|#|//)".to_string());
// `^## \[(?!Unreleased\])...`: the look-ahead is checked in code
pattern!(release_heading_re, || r"^## \[[^\]]+\]".to_string());
pattern!(valid_release_re, || format!(
    r"^## \[\d+(?:\.\d+)+[^\]]*\] - \d{{4}}-\d{{2}}-\d{{2}}[{SPACE}]*$"
));
pattern!(iso_date_re, || r"\b\d{4}-\d{2}-\d{2}\b".to_string());
pattern!(last_updated_re, || format!(
    r"Last updated:?\**[{SPACE}]*(\d{{4}}-\d{{2}}-\d{{2}})"
));
pattern!(task_line_re, || format!(r"^[{SPACE}]*- \[[ xX]\]"));
pattern!(task_done_re, || format!(r"^[{SPACE}]*- \[[xX]\]"));
pattern!(task_id_re, || format!(
    r"^[{SPACE}]*- \[[ xX]\] \*\*((?:P\d+b?|S|Q|D|L|B|R)\.\d+)\*\*"
));
pattern!(any_task_id_re, || r"\b((?:P\d+b?|S|Q|D|L|B|R)\.\d+)\b".to_string());
pattern!(phase_link_re, || r"^\[(P\d+b?)\]\(".to_string());
pattern!(md_heading_re, || format!(
    r"^[{SPACE}]{{0,3}}#{{1,6}}[{SPACE}]+(.*?)[{SPACE}]*#*[{SPACE}]*$"
));
// `\b(?:id|name)...`: the `\b` is checked in code
pattern!(html_anchor_re, || format!(
    r#"(?i)(?:id|name)[{SPACE}]*=[{SPACE}]*["']([^"']+)["']"#
));

// USER_PATH_RE: C:\Users\x, c:/users/x, /c/Users/x (Git Bash), /mnt/c/Users/x (WSL), /Users/x (macOS); not URLs.  privacy-check: allow
// Its three ways in, each with the look-around of its start checked in code. `(?![<%{$])[^\\/\s]+` after the
// separators is the same as one character that is none of those.
pattern!(user_path_drive_re, || format!(
    r"(?i)[a-z]:[\\/]+users[\\/]+[^<%{{$\\/{SPACE}]"
));
pattern!(user_path_wsl_re, || format!(
    r"(?i)/mnt/[a-z]/users[\\/]+[^<%{{$\\/{SPACE}]"
));
pattern!(user_path_root_re, || format!(
    r"(?i)/(?:[a-z]/)?users[\\/]+[^<%{{$\\/{SPACE}]"
));
// HOME_RE `(?<![\w.~])/home/([^/\s]+)`: the look-behind is checked in code  privacy-check: allow
pattern!(home_re, || format!(r"(?i)/home/([^/{SPACE}]+)")); // privacy-check: allow
pattern!(email_re, || r"[A-Za-z0-9._%+-]+@([A-Za-z0-9-]+\.)+[A-Za-z]{2,}"
    .to_string());
pattern!(email_allowed_re, || {
    r"(?i)(@users\.noreply\.github\.com|@chromium\.org|@example\.(com|org|net)|^git@github\.com|^alex313031@gmail\.com)$"
        .to_string()
});
// A Windows path on a drive other than C: is somebody's own disk layout. OTHER_DRIVE_RE
// `(?<![A-Za-z0-9])[ABD-Zabd-z]:[\\/]+(?=[A-Za-z0-9_.])`: the look-behind is checked in code.
pattern!(other_drive_re, || r"[ABD-Zabd-z]:[\\/]+[A-Za-z0-9_.]".to_string());
// An exact CPU or GPU model describes one PC. HARDWARE_RE starts with `\b`, checked in code, and its first way in
// ends with one too.
pattern!(hardware_ryzen_re, || format!(r"(?i)ryzen[{SPACE}]+[3579]"));
pattern!(hardware_re, || {
    let ways = [
        "threadripper", // privacy-check: allow
        r"core S+i[3579]-?\d",
        r"core S+ultra S+\d",
        r"xeon S+[a-z]?\d",
        r"epyc S+\d",
        "geforce", // privacy-check: allow
        r"[rg]tx S?\d{3,4}",
        r"radeon S+rx",
        r"arc S+a\d{3}",
    ];
    format!("(?i)(?:{})", ways.join("|").replace(" S", &format!("[{SPACE}]")))
});

fn word_starts(text: &str, caps: &Captures) -> bool {
    char_before(text, caps.get(0).map_or(0, |m| m.start())).is_none_or(|c| !is_word(c))
}

fn not_after(text: &str, caps: &Captures, refused: impl Fn(char) -> bool) -> bool {
    char_before(text, caps.get(0).map_or(0, |m| m.start())).is_none_or(|c| !refused(c))
}

fn word_ends(text: &str, caps: &Captures) -> bool {
    text[caps.get(0).map_or(0, |m| m.end())..]
        .chars()
        .next()
        .is_none_or(|c| !is_word(c))
}

/// `path.resolve()`: in one step for a path that exists, else name by name.
fn real_path(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(real) => plain(real),
        Err(_) => resolve(path),
    }
}

/// The path of `path` inside `root`, with `/` (Python's `_rel`); the path as it is when it is not inside.
pub fn rel(root: &Path, path: &Path) -> String {
    let names = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    };
    let (real, base) = (names(&real_path(path)), names(&real_path(root)));
    if real.len() >= base.len() && real.iter().zip(&base).all(|(a, b)| same_name(a, b)) {
        let tail = &real[base.len()..];
        return if tail.is_empty() {
            ".".to_string()
        } else {
            tail.join("/")
        };
    }
    as_posix(&path.to_string_lossy())
}

/// The lines outside fenced code blocks, with their numbers and without inline code.
fn prose_lines(path: &Path) -> io::Result<Vec<(usize, String)>> {
    let text = read_text_lossy(path)?;
    let mut fenced = false;
    let mut out = Vec::new();
    for (index, line) in splitlines(&text).into_iter().enumerate() {
        let trimmed = lstrip(line);
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if !fenced {
            out.push((index + 1, inline_code_re().replace_all(line, "").into_owned()));
        }
    }
    Ok(out)
}

/// Tracked and untracked-but-not-ignored files (git), or None outside a git repository.
fn visible_files(root: &Path) -> Option<BTreeSet<String>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let files = output.stdout.split(|&b| b == 0).filter(|p| !p.is_empty());
    Some(files.map(|p| String::from_utf8_lossy(p).into_owned()).collect())
}

/// Whether `rel` names a file or folder below `root`, with the exact case of every name.
fn exists_exact(root: &Path, rel: &str) -> bool {
    let mut current = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        let Ok(listing) = fs::read_dir(&current) else {
            return false;
        };
        if !listing
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy() == part)
        {
            return false;
        }
        current.push(part);
    }
    true
}

fn link_targets(text: &str) -> Vec<String> {
    let mut out: Vec<String> = inline_link_re().captures_iter(text).map(|c| c[1].to_string()).collect();
    out.extend(reference_def_re().captures_iter(text).map(|c| c[1].to_string()));
    out.extend(
        captures_where(html_attr_re(), text, |c| word_starts(text, c))
            .iter()
            .map(|c| c[1].to_string()),
    );
    out
}

/// The anchors GitHub makes for a Markdown file: heading slugs (with -1, -2 for repeats) and HTML ids.
fn anchors<'c>(path: &Path, cache: &'c mut HashMap<PathBuf, HashSet<String>>) -> &'c HashSet<String> {
    cache.entry(path.to_path_buf()).or_insert_with(|| {
        let mut found = HashSet::new();
        // Python stops on a file it cannot read; nothing is found in it here
        let text = read_text_lossy(path).unwrap_or_default();
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut fenced = false;
        for line in splitlines(&text) {
            let trimmed = lstrip(line);
            if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                fenced = !fenced;
                continue;
            }
            if fenced {
                continue;
            }
            if let Some(heading) = md_heading_re().captures(line) {
                let slug = roadmap::github_slug(&heading[1]);
                let n = counts.get(&slug).copied().unwrap_or(0);
                found.insert(if n == 0 { slug.clone() } else { format!("{slug}-{n}") });
                counts.insert(slug, n + 1);
            }
        }
        for caps in captures_where(html_anchor_re(), &text, |c| word_starts(&text, c)) {
            found.insert(caps[1].to_lowercase());
        }
        found
    })
}

/// Broken relative links and anchors in `files`.
pub fn check_links(root: &Path, files: &[PathBuf]) -> io::Result<Vec<String>> {
    let root = real_path(root);
    let root_text = root.to_string_lossy().into_owned();
    let visible = visible_files(&root);
    let mut cache = HashMap::new();
    let mut problems = Vec::new();
    for path in files {
        let lines = prose_lines(path)?;
        let shown = rel(&root, path);
        let folder = real_path(path)
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        for (number, text) in lines {
            for target in link_targets(&text) {
                if target.starts_with('#') && target.len() > 1 {
                    if !anchors(path, &mut cache).contains(&unquote(&target[1..]).to_lowercase()) {
                        problems.push(format!("{shown}:{number}: broken anchor -> {target}"));
                    }
                    continue;
                }
                if external_re().is_match(&target) {
                    continue;
                }
                let before_hash = target.split('#').next().unwrap_or_default();
                let clean = unquote(before_hash.split('?').next().unwrap_or_default());
                if clean.is_empty() {
                    continue;
                }
                let fragment = target.split_once('#').map(|(_, f)| unquote(f)).unwrap_or_default();
                let base = if clean.starts_with('/') {
                    root_text.clone()
                } else {
                    folder.clone()
                };
                let resolved = os_normpath(&os_join(&base, clean.trim_start_matches('/')));
                // Python stops when the target is on another drive; it is a broken link here
                let relative = os_relpath(&resolved, &root_text).map(|r| as_posix(&r));
                let ok = match &relative {
                    None => false,
                    Some(r) if r == ".." || r.starts_with("../") => false,
                    Some(r) => match &visible {
                        Some(visible) => {
                            let folder = format!("{}/", r.trim_end_matches('/'));
                            visible.contains(r)
                                || visible
                                    .range(folder.clone()..)
                                    .next()
                                    .is_some_and(|v| v.starts_with(&folder))
                        }
                        None => exists_exact(&root, r),
                    },
                };
                if !ok {
                    problems.push(format!("{shown}:{number}: broken link -> {target}"));
                } else if !fragment.is_empty()
                    && resolved.to_lowercase().ends_with(".md")
                    && !anchors(Path::new(&resolved), &mut cache).contains(&fragment.to_lowercase())
                {
                    problems.push(format!("{shown}:{number}: broken anchor -> {target}"));
                }
            }
        }
    }
    Ok(problems)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// CHANGELOG.md: an [Unreleased] section, release headings `## [X.Y.Z] - YYYY-MM-DD`, and the short form.
pub fn check_changelog(path: &Path) -> io::Result<Vec<String>> {
    let text = read_text_lossy(path)?;
    let lines = splitlines(&text);
    let name = file_name(path);
    let mut problems = Vec::new();
    if !lines.iter().any(|line| strip(line) == "## [Unreleased]") {
        problems.push(format!("{name}: missing '## [Unreleased]' section"));
    }
    for (index, line) in lines.iter().enumerate() {
        let heading = release_heading_re().is_match(line) && !line[4..].starts_with("Unreleased]");
        if heading && !valid_release_re().is_match(line) {
            problems.push(format!(
                "{name}:{}: release heading must be '## [X.Y.Z] - YYYY-MM-DD'",
                index + 1
            ));
        }
    }
    // the short form, as the release notes read it (ROADMAP D.10)
    let (_, short) = short_changelog(&lines.join("\n"));
    problems.extend(
        short
            .into_iter()
            .map(|(number, what)| format!("{name}:{number}: {what}")),
    );
    Ok(problems)
}

/// The README's version facts, so the page people land on never names an older build (owner, 2026-12-20): every
/// Chromium badge names the Chromium of `source/UPSTREAM.json`, and every "**Thoron X is out**" and
/// "**Available**: X" names the newest release of CHANGELOG.md.
pub fn check_readme_versions(root: &Path) -> io::Result<Vec<String>> {
    let readme = read_text_lossy(&root.join("README.md"))?;
    let mut problems = Vec::new();
    let upstream = root.join("source").join("UPSTREAM.json");
    if upstream.is_file() {
        let json = read_text_lossy(&upstream)?;
        if let Some(chromium) = Regex::new(r#""chromium"\s*:\s*"([^"]+)""#).unwrap().captures(&json) {
            for badge in Regex::new(r"badge/Chromium-([0-9.]+)-").unwrap().captures_iter(&readme) {
                if badge[1] != chromium[1] {
                    problems.push(format!(
                        "README.md: the Chromium badge says {}, source/UPSTREAM.json says {}",
                        &badge[1], &chromium[1]
                    ));
                }
            }
        }
    }
    let changelog = root.join("CHANGELOG.md");
    if changelog.is_file() {
        let text = read_text_lossy(&changelog)?;
        if let Some(newest) = Regex::new(r"(?m)^## \[(\d+\.\d+\.\d+)\] - ").unwrap().captures(&text) {
            let said = Regex::new(r"\*\*Thoron (\d+\.\d+\.\d+) is out\*\*|\*\*Available\*\*: (\d+\.\d+\.\d+)").unwrap();
            for line in said.captures_iter(&readme) {
                let version = line.get(1).or_else(|| line.get(2)).map_or("", |m| m.as_str());
                if version != &newest[1] {
                    problems.push(format!(
                        "README.md: says {version} is the release that is out, the newest in CHANGELOG.md is {}",
                        &newest[1]
                    ));
                }
            }
        }
    }
    Ok(problems)
}

/// The wiki's pages (ROADMAP D.9; `thoron-docs publish-wiki` copies them to the wiki as they are): there is a home
/// page, and a link from one page to another names a page that exists, by its name without `.md`, and a heading on
/// it. Long dashes and private data are checked with the other files we author.
pub fn check_wiki(root: &Path) -> io::Result<Vec<String>> {
    let folder = root.join(WIKI_DIR);
    let mut found = glob(&folder, "*.md");
    sort_paths(&mut found);
    let mut pages: Vec<(String, PathBuf)> = Vec::new();
    for path in found.into_iter().filter(|p| p.is_file()) {
        let name = stem(&path.to_string_lossy());
        match pages.iter_mut().find(|(n, _)| *n == name) {
            Some(page) => page.1 = path,
            None => pages.push((name, path)),
        }
    }
    let home = &WIKI_HOME[..WIKI_HOME.len() - 3];
    let mut problems = Vec::new();
    if !pages.iter().any(|(n, _)| n == home) {
        problems.push(format!("{WIKI_DIR}: no {WIKI_HOME}; a wiki needs its home page"));
    }
    let mut cache = HashMap::new();
    for (own, path) in &pages {
        let shown = rel(root, path);
        for (number, text) in prose_lines(path)? {
            for target in link_targets(&text) {
                let (name, fragment) = if let Some(rest) = target.strip_prefix('#') {
                    (own.clone(), unquote(rest))
                } else if external_re().is_match(&target) {
                    continue;
                } else {
                    let whole = unquote(&target);
                    match whole.split_once('#') {
                        Some((name, fragment)) => (name.to_string(), fragment.to_string()),
                        None => (whole, String::new()),
                    }
                };
                match pages.iter().find(|(n, _)| *n == name) {
                    None => problems.push(format!("{shown}:{number}: no wiki page -> {target}")),
                    Some((_, page)) => {
                        if !fragment.is_empty() && !anchors(page, &mut cache).contains(&fragment.to_lowercase()) {
                            problems.push(format!("{shown}:{number}: broken anchor -> {target}"));
                        }
                    }
                }
            }
        }
    }
    Ok(problems)
}

/// ROADMAP.md: its date, its status legend, and an ID on every task, each ID once.
pub fn check_roadmap(path: &Path) -> io::Result<Vec<String>> {
    let text = read_text_lossy(path)?;
    let lines = splitlines(&text);
    let name = file_name(path);
    let mut problems = Vec::new();
    let updated = lines
        .iter()
        .find_map(|line| last_updated_re().captures(line).map(|c| c[1].to_string()));
    match &updated {
        None => problems.push(format!("{name}: missing 'Last updated: YYYY-MM-DD'")),
        // a task's newest dated note is the roadmap's last change: its date must not be older
        Some(updated) => {
            let newest = lines
                .iter()
                .filter(|line| task_line_re().is_match(line))
                .flat_map(|line| iso_date_re().find_iter(line).map(|m| m.as_str()))
                .max();
            if let Some(newest) = newest.filter(|newest| *newest > updated.as_str()) {
                problems.push(format!(
                    "{name}: 'Last updated: {updated}' is older than its newest task note ({newest})"
                ));
            }
        }
    }
    if !lines.iter().any(|line| LEGEND_SYMBOLS.iter().all(|s| line.contains(s))) {
        problems.push(format!(
            "{name}: missing status legend line ({})",
            LEGEND_SYMBOLS.join(" ")
        ));
    }
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut statuses: HashMap<String, &'static str> = HashMap::new();
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        if !task_line_re().is_match(line) {
            continue;
        }
        match task_id_re().captures(line) {
            None => problems.push(format!(
                "{name}:{number}: task line needs an ID like **P1.2** / **S.3**"
            )),
            Some(id) => match seen.get(&id[1]) {
                Some(first) => problems.push(format!(
                    "{name}:{number}: duplicate task ID {} (first at line {first})",
                    &id[1]
                )),
                None => {
                    let status = task_status(line);
                    seen.insert(id[1].to_string(), number);
                    statuses.insert(id[1].to_string(), status);
                }
            },
        }
    }
    check_roadmap_tables(&lines, &name, &statuses, &mut problems);
    Ok(problems)
}

fn task_status(line: &str) -> &'static str {
    if task_done_re().is_match(line) {
        "\u{2705}"
    } else if line.contains("\u{26d4}") {
        "\u{26d4}"
    } else if line.contains("\u{1f504}") {
        "\u{1f504}"
    } else {
        "\u{2b1c}"
    }
}

fn combined_status(items: &[&str]) -> &'static str {
    if !items.is_empty() && items.iter().all(|&s| s == "\u{2705}") {
        "\u{2705}"
    } else if items.iter().any(|&s| s == "\u{2705}" || s == "\u{1f504}") {
        "\u{1f504}"
    } else if !items.is_empty() && items.iter().all(|&s| s == "\u{26d4}") {
        "\u{26d4}"
    } else {
        "\u{2b1c}"
    }
}

fn table_cells(line: &str) -> Option<Vec<&str>> {
    let row = strip(line).strip_prefix('|')?.strip_suffix('|')?;
    let cells: Vec<&str> = row.split('|').map(strip).collect();
    if cells.is_empty()
        || cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| ch == '-' || ch == ':'))
    {
        return None;
    }
    Some(cells)
}

/// One task or a range in the same track, such as P2b.4 - P2b.5.
fn task_span(item: &str) -> Option<(&str, std::ops::RangeInclusive<u32>)> {
    fn parts(id: &str) -> Option<(&str, u32)> {
        let id = strip(id);
        if any_task_id_re().find(id)?.as_str() != id {
            return None;
        }
        let (track, number) = id.split_once('.')?;
        let n = number.parse::<u32>().ok()?;
        (number == n.to_string()).then_some((track, n))
    }
    let (first, last) = item.split_once('-').unwrap_or((item, item));
    let (track, start) = parts(first)?;
    let (other, end) = parts(last)?;
    (track == other && start <= end).then_some((track, start..=end))
}

/// Checks the tasks of one row of Now, Next or Later: each item is a task ID or a range in one track, and every
/// task it names exists and is open. Returns the statuses of its tasks when the row has no such problem.
fn check_plan_tasks(
    section: &str,
    cell: &str,
    location: &str,
    statuses: &HashMap<String, &'static str>,
    problems: &mut Vec<String>,
) -> Option<Vec<&'static str>> {
    let mut found = Vec::new();
    let mut clean = true;
    for item in cell.split(',') {
        let Some((track, numbers)) = task_span(item) else {
            problems.push(format!(
                "{location}: {section} needs a task ID or a range in one track, not '{}'",
                strip(item)
            ));
            clean = false;
            continue;
        };
        for number in numbers {
            let id = format!("{track}.{number}");
            match statuses.get(&id) {
                Some(&"\u{2705}") => {
                    problems.push(format!("{location}: {section} lists completed task {id}"));
                    clean = false;
                }
                Some(&status) => found.push(status),
                None => {
                    problems.push(format!("{location}: {section} names unknown task {id}"));
                    clean = false;
                    // Stop at the first gap so even a huge range costs at most one pass over the tasks.
                    break;
                }
            }
        }
    }
    clean.then_some(found)
}

fn check_roadmap_tables(
    lines: &[&str],
    name: &str,
    statuses: &HashMap<String, &'static str>,
    problems: &mut Vec<String>,
) {
    let mut section = "";
    for (index, line) in lines.iter().enumerate() {
        let number = index + 1;
        let trimmed = strip(line);
        if let Some(heading) = trimmed.strip_prefix("## ") {
            section = strip(heading);
            continue;
        }
        let Some(cells) = table_cells(line) else {
            continue;
        };
        if matches!(section, "Now" | "Next" | "Later") && cells.len() >= 3 {
            // The work description can contain escaped pipes. Tasks are always in the last column.
            let tasks = cells[cells.len() - 1];
            if tasks != "Tasks" {
                let location = format!("{name}:{number}");
                if let Some(found) = check_plan_tasks(section, tasks, &location, statuses, problems) {
                    let expected = combined_status(&found);
                    if cells[0] != expected {
                        problems.push(format!(
                            "{location}: {section} status is {}, but its tasks are {expected}",
                            cells[0]
                        ));
                    }
                }
            }
        } else if section == "Phase summary" && cells.len() >= 3 {
            if let Some(cap) = phase_link_re().captures(cells[0]) {
                let phase = &cap[1];
                let prefix = format!("{phase}.");
                let phase_statuses: Vec<&str> = statuses
                    .iter()
                    .filter(|(id, _)| id.starts_with(&prefix))
                    .map(|(_, &s)| s)
                    .collect();
                if !phase_statuses.is_empty() {
                    let expected = combined_status(&phase_statuses);
                    let actual = cells[2];
                    if actual != expected {
                        problems.push(format!(
                            "{name}:{number}: Phase summary status for {phase} is {actual}, but its tasks are {expected}"
                        ));
                    }
                }
            }
        } else if section == "Upstream issue map" && cells.len() >= 4 {
            let ids: Vec<&str> = any_task_id_re()
                .captures_iter(cells[2])
                .filter_map(|c| c.get(1).map(|m| m.as_str()))
                .collect();
            if ids.is_empty() {
                continue;
            }
            let mut found = Vec::new();
            let mut unknown = false;
            for id in &ids {
                match statuses.get(*id) {
                    Some(&s) => found.push(s),
                    None => {
                        problems.push(format!("{name}:{number}: Upstream issue map names unknown task {id}"));
                        unknown = true;
                    }
                }
            }
            if !unknown {
                let expected = combined_status(&found);
                let actual = cells[3];
                if actual != expected {
                    problems.push(format!(
                        "{name}:{number}: Upstream issue map status for {} is {actual}, but its task(s) are {expected}",
                        cells[2]
                    ));
                }
            }
        }
    }
}

/// Where the owner's list of private strings is kept: outside every repository.
pub fn private_strings_file() -> PathBuf {
    home().join(".githooks").join("private-strings.txt")
}

fn load_private(list: Option<&Path>) -> Vec<String> {
    let Some(list) = list.filter(|l| l.is_file()) else {
        return Vec::new();
    };
    let Ok(raw) = fs::read(list) else { return Vec::new() };
    let text = if raw.starts_with(b"\xff\xfe") || raw.starts_with(b"\xfe\xff") {
        let big = raw.starts_with(b"\xfe\xff");
        let units: Vec<u16> = raw[2..]
            .chunks(2)
            .map(|pair| {
                let pair = [pair[0], *pair.get(1).unwrap_or(&0)];
                if big {
                    u16::from_be_bytes(pair)
                } else {
                    u16::from_le_bytes(pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw)).into_owned()
    };
    splitlines(&text)
        .into_iter()
        .filter(|e| !strip(e).is_empty())
        .map(|e| strip(e).to_lowercase())
        .collect()
}

/// Personal data in `files`: what kind and where, never the data itself.
pub fn check_private(root: &Path, files: &[PathBuf], private_list: Option<&Path>) -> io::Result<Vec<String>> {
    let secrets = load_private(private_list);
    let mut problems = Vec::new();
    for path in files {
        let text = read_text_lossy(path)?;
        let shown = rel(root, path);
        for (index, line) in splitlines(&text).into_iter().enumerate() {
            if line.contains(ALLOW_MARKER) {
                continue;
            }
            let mut kinds = Vec::new();
            let user_path = search_where(user_path_drive_re(), line, |c| word_starts(line, c))
                || user_path_wsl_re().is_match(line)
                || search_where(user_path_root_re(), line, |c| {
                    not_after(line, c, |p| is_word(p) || p == '.' || p == '~')
                });
            if user_path {
                kinds.push("user directory path");
            }
            let homes = captures_where(home_re(), line, |c| {
                not_after(line, c, |p| is_word(p) || p == '.' || p == '~')
            });
            if homes
                .iter()
                .any(|m| !HOME_ALLOWED.contains(&m[1].to_lowercase().as_str()))
            {
                kinds.push("home directory path");
            }
            if email_re()
                .find_iter(line)
                .any(|m| !email_allowed_re().is_match(m.as_str()))
            {
                kinds.push("email address");
            }
            let lowered = line.to_lowercase();
            if secrets.iter().any(|s| lowered.contains(s.as_str())) {
                kinds.push("private-strings entry");
            }
            if search_where(other_drive_re(), line, |c| {
                not_after(line, c, |p| p.is_ascii_alphanumeric())
            }) {
                kinds.push("path on a drive other than C: (use C:\\ or a <placeholder>)");
            }
            let hardware = search_where(hardware_ryzen_re(), line, |c| {
                word_starts(line, c) && word_ends(line, c)
            }) || search_where(hardware_re(), line, |c| word_starts(line, c));
            if hardware {
                kinds.push("hardware model (name the class, not the model)");
            }
            for kind in kinds {
                problems.push(format!("{shown}:{}: private data ({kind})", index + 1));
            }
        }
    }
    Ok(problems)
}

/// Long dashes (en and em dash): the house style uses `-` only.
pub fn check_dashes(root: &Path, files: &[PathBuf]) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    for path in files {
        let text = read_text_lossy(path)?;
        // the shown path costs two real-path lookups: made only for a file that has a problem
        let mut shown: Option<String> = None;
        for (index, line) in splitlines(&text).into_iter().enumerate() {
            if line.contains(['\u{2013}', '\u{2014}']) {
                let shown = shown.get_or_insert_with(|| rel(root, path));
                problems.push(format!("{shown}:{}: long dash, use '-' (house style)", index + 1));
            }
        }
    }
    Ok(problems)
}

/// Python's repr of a one-byte `bytes`.
fn bytes_repr(byte: u8) -> String {
    match byte {
        b'\t' => "b'\\t'".to_string(),
        b'\n' => "b'\\n'".to_string(),
        b'\r' => "b'\\r'".to_string(),
        _ => format!("b'\\x{byte:02x}'"),
    }
}

/// A control character in a text file is almost always damage: an edit that turned `\r` in a Windows path into a
/// carriage return (`tools\release` became `tools`, CR, `elease`), or `\t`, `\b`, `\f` the same way.
pub fn check_control_chars(root: &Path, files: &[PathBuf]) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    for path in files {
        let data = fs::read(path)?;
        let mut shown: Option<String> = None;
        let mut line = 1;
        for (i, &byte) in data.iter().enumerate() {
            let damaged = match byte {
                0x00..=0x08 | 0x0b | 0x0c | 0x0e..=0x1f | 0x7f => true,
                b'\r' => data.get(i + 1) != Some(&b'\n'),
                _ => false,
            };
            if damaged {
                let shown = shown.get_or_insert_with(|| rel(root, path));
                problems.push(format!(
                    "{shown}:{line}: control character {} (a damaged backslash in a path?)",
                    bytes_repr(byte)
                ));
            }
            if byte == b'\n' {
                line += 1;
            }
        }
    }
    Ok(problems)
}

/// What a character that draws nothing is, or `None` for one a reader sees. The set is Unicode's
/// Default_Ignorable_Code_Point list and the two separators that break a line without a line break.
pub(crate) fn hidden_kind(c: char) -> Option<&'static str> {
    match c {
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{206f}' | '\u{200e}' | '\u{200f}' | '\u{061c}' => {
            Some("a text direction control")
        }
        '\u{200b}'..='\u{200d}'
        | '\u{2060}'..='\u{2065}'
        | '\u{feff}'
        | '\u{00ad}'
        | '\u{034f}'
        | '\u{17b4}'
        | '\u{17b5}'
        | '\u{180b}'..='\u{180f}'
        | '\u{fff0}'..='\u{fff8}'
        | '\u{1bca0}'..='\u{1bca3}'
        | '\u{1d173}'..='\u{1d17a}' => Some("a zero-width character"),
        '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' => Some("an invisible filler"),
        '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}' => Some("a variation selector"),
        '\u{e0000}'..='\u{e00ff}' | '\u{e01f0}'..='\u{e0fff}' => Some("a tag character"),
        '\u{2028}' | '\u{2029}' => Some("a line separator"),
        '\u{fff9}'..='\u{fffb}' => Some("an interlinear annotation control"),
        '\u{13430}'..='\u{1343f}' => Some("a hieroglyph format control"),
        _ => None,
    }
}

/// Whether `c` is a sign that a picture selector (U+FE0F) may follow: the symbol blocks emoji come from.
fn takes_picture_selector(c: char) -> bool {
    matches!(
        c,
        '\u{203c}' | '\u{2049}' | '\u{2100}'..='\u{2bff}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
            | '\u{1f000}'..='\u{1faff}'
    )
}

/// What the invisible character `c` is, or `None` when it draws something or is allowed where it stands:
/// a byte order mark at the very start (`i` is 0), a picture selector after a sign that takes one.
pub(crate) fn hidden_here(i: usize, c: char, before: char) -> Option<&'static str> {
    let allowed = (i == 0 && c == '\u{feff}') || (c == '\u{fe0f}' && takes_picture_selector(before));
    hidden_kind(c).filter(|_| !allowed)
}

/// The first `at_most` invisible characters in one text, with their lines, as `shown` names the file, and how
/// many more there were.
pub(crate) fn hidden_in_text(shown: &str, text: &str, at_most: usize) -> (Vec<String>, usize) {
    let mut problems = Vec::new();
    let mut more = 0usize;
    let mut line = 1;
    let mut before = '\0';
    for (i, c) in text.char_indices() {
        let found = hidden_here(i, c, before);
        before = c;
        if c == '\n' {
            line += 1;
        } else if let Some(kind) = found {
            if problems.len() < at_most {
                problems.push(format!(
                    "{shown}:{line}: invisible character U+{:04X} ({kind}): a reader does not see it",
                    c as u32
                ));
            } else {
                more += 1;
            }
        }
    }
    (problems, more)
}

/// A character that draws nothing lets a file say one thing to a person and another to a program: text direction
/// controls reorder what is shown, zero-width characters split or join words unseen, and tag characters carry a
/// whole message no editor shows, and a run of variation selectors or fillers carries data the same way. None of
/// them has a use in our files. Two are left alone: a byte order mark at the very start of a file, which is only
/// an encoding mark, and the selector that asks for the picture form of the sign right before it (U+FE0F after a
/// symbol). A file that is not UTF-8 cannot be read for them, so it is a problem of its own.
pub fn check_hidden_chars(root: &Path, files: &[PathBuf]) -> io::Result<Vec<String>> {
    let mut problems = Vec::new();
    for path in files {
        let data = fs::read(path)?;
        let shown = rel(root, path);
        match std::str::from_utf8(&data) {
            Ok(text) => {
                let (found, _) = hidden_in_text(&shown, text, usize::MAX);
                problems.extend(found);
            }
            Err(e) => {
                let line = 1 + data[..e.valid_up_to()].iter().filter(|&&b| b == b'\n').count();
                problems.push(format!(
                    "{shown}:{line}: not UTF-8 text: it cannot be read for invisible characters"
                ));
            }
        }
    }
    Ok(problems)
}

/// The files below `root` that the patterns name, each once, in Python's order.
pub fn glob_files(root: &Path, patterns: &[&str]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut seen = HashSet::new();
    for pattern in patterns {
        for path in glob(root, pattern) {
            if path.is_file() && seen.insert(sort_key(&path)) {
                found.push(path);
            }
        }
    }
    sort_paths(&mut found);
    found
}

/// An error that stopped the check, as the last line of the traceback the Python tool ended with (a README.md
/// that is not UTF-8: `UnicodeDecodeError: 'utf-8' codec can't decode ...`).
pub fn exception(e: &io::Error) -> String {
    if thoron_common::python::is_decode_error(e) {
        format!("UnicodeDecodeError: {e}")
    } else {
        format!("OSError: {}", thoron_common::python::system_text(e))
    }
}

/// What `thoron-docs check` does, its output written to `out`; returns the exit status (0 clean, 1 problems, 2 no
/// README). `private_list` is the owner's list of private strings (`private_strings_file()`).
pub fn run(root: &Path, private: bool, private_list: &Path, out: &mut dyn Write) -> io::Result<u8> {
    if !root.join("README.md").is_file() {
        writeln!(
            out,
            "check_docs: {} has no README.md; pass --root <repository root>",
            display(root)
        )?;
        return Ok(2);
    }
    let mut problems = check_links(root, &glob_files(root, &link_globs()))?;
    if root.join("CHANGELOG.md").is_file() {
        problems.extend(check_changelog(&root.join("CHANGELOG.md"))?);
    }
    if root.join("ROADMAP.md").is_file() {
        problems.extend(check_roadmap(&root.join("ROADMAP.md"))?);
    }
    if root.join(WIKI_DIR).is_dir() {
        problems.extend(check_wiki(root)?);
    }
    problems.extend(check_readme_versions(root)?);
    let owned = glob_files(root, &owned_private_globs());
    problems.extend(check_dashes(root, &owned)?);
    problems.extend(check_control_chars(root, &owned)?);
    problems.extend(check_hidden_chars(root, &owned)?);
    problems.extend(check_hidden_chars(root, &glob_files(root, &HIDDEN_EXTRA))?);
    if root.join("ROADMAP.md").is_file() {
        let readme = read_text(&root.join("README.md"))?;
        // as in Python, a ROADMAP.md that is not UTF-8 counts as missing markers (its error is a ValueError)
        let stale = match (roadmap::build_block(root), roadmap::build_badge(root)) {
            (Ok(block), Ok(badge)) => roadmap::is_stale(&readme, &block, Some(&badge)).map_err(|_| ()),
            (Err(e), _) | (_, Err(e)) if e.kind() != io::ErrorKind::InvalidData => return Err(e),
            _ => Err(()),
        };
        match stale {
            Ok(true) => problems.push("README.md: roadmap section is out of date; run thoron-docs roadmap".to_string()),
            Ok(false) => {}
            Err(()) => problems.push(
                "README.md: missing <!-- roadmap:start/end --> markers for the generated roadmap section".to_string(),
            ),
        }
    }
    if private {
        if !private_list.is_file() {
            writeln!(
                out,
                "note: no private-strings list at {}; only built-in patterns are checked",
                display(private_list)
            )?;
        }
        let ours: Vec<PathBuf> = owned
            .into_iter()
            .filter(|f| !rel(root, f).starts_with(NOT_OURS))
            .collect();
        problems.extend(check_private(root, &ours, Some(private_list))?);
    }
    for problem in &problems {
        writeln!(out, "{problem}")?;
    }
    writeln!(out, "check_docs: {} problem(s)", problems.len())?;
    Ok(u8::from(!problems.is_empty()))
}
