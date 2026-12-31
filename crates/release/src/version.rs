// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/version.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::py::{self, repr};
use crate::run;
use thoron_common::pyargs::{Command, Opt, Parser};

pub const DOC: &str = include_str!("doc/version.txt");

pub const MAX_PART: u32 = 65535;
pub const REBUILDS: i64 = 100;
pub const FIRST_THORON: &str = "0.1.1";

/// A version that is not one, or a change of chrome/VERSION that is refused.
#[derive(Debug, PartialEq, Eq)]
pub struct VersionError(pub String);

impl std::fmt::Display for VersionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(text: impl Into<String>) -> Result<T, VersionError> {
    Err(VersionError(text.into()))
}

/// `count` numbers of 1 to `digits` digits joined by dots, as a Python pattern `^...$` matches them (which takes
/// one line feed at the end too) and `int()` reads them: `\d` is a decimal digit of any script.
pub fn numbers(text: &str, count: usize, digits: usize) -> Option<Vec<u32>> {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != count {
        return None;
    }
    parts
        .iter()
        .map(|p| {
            if p.is_empty() || p.chars().count() > digits {
                return None;
            }
            p.chars()
                .try_fold(0u32, |n, c| thoron_common::python::digit(c).map(|d| n * 10 + d))
        })
        .collect()
}

/// The four numbers of a build version, to compare.
pub fn key(version: &str) -> Result<[u32; 4], VersionError> {
    let Some(parts) = numbers(version, 4, 5) else {
        return err(format!("not a four-part version: {}", repr(version)));
    };
    if parts.iter().any(|p| *p > MAX_PART) {
        return err(format!("{version}: each part must be at most {MAX_PART}"));
    }
    Ok([parts[0], parts[1], parts[2], parts[3]])
}

pub fn thoron_version(chromium: &str, rebuild: i64) -> Result<String, VersionError> {
    let [major, minor, build, patch] = key(chromium)?;
    if !(0..REBUILDS).contains(&rebuild) {
        return err(format!("rebuild must be 0-{}, got {rebuild}", REBUILDS - 1));
    }
    let wide = patch as i64 * REBUILDS + rebuild;
    if wide > MAX_PART as i64 {
        return err(format!("Chromium patch {patch} is too high: {wide} exceeds {MAX_PART}"));
    }
    Ok(format!("{major}.{minor}.{build}.{wide}"))
}

/// (Chromium version, rebuild) of a Thoron version.
pub fn split(thoron: &str) -> Result<(String, u32), VersionError> {
    let [major, minor, build, wide] = key(thoron)?;
    Ok((format!("{major}.{minor}.{build}.{}", wide / 100), wide % 100))
}

pub fn thoron_key(version: &str) -> Result<[u32; 3], VersionError> {
    match numbers(version, 3, 4) {
        Some(p) => Ok([p[0], p[1], p[2]]),
        None => err(format!("not a Thoron version of three numbers: {}", repr(version))),
    }
}

/// Problems with publishing Thoron `new` after `previous` (empty when it is fine).
pub fn check_thoron(new: &str, previous: &str) -> Vec<String> {
    match (thoron_key(new), thoron_key(previous)) {
        (Ok(a), Ok(b)) if a <= b => vec![format!(
            "Thoron {new} is not higher than the previous release {previous}"
        )],
        (Ok(_), Ok(_)) => Vec::new(),
        (Err(e), _) | (_, Err(e)) => vec![e.0],
    }
}

/// The tags of a repository that begin like a release tag, as git lists them.
pub fn release_tags(repo: &Path) -> Result<Vec<String>, String> {
    let command = vec![
        "git".to_string(),
        "-C".into(),
        py::path_str(repo),
        "tag".into(),
        "--list".into(),
        "v*".into(),
    ];
    let out = run::checked(&command)?;
    Ok(py::split(&out).into_iter().map(String::from).collect())
}

/// How many releases `published_tags` asks GitHub for. An answer of that many may have been cut short.
const PUBLISHED_LIMIT: usize = 1000;

/// The command that asks GitHub for the tags of the releases it lists as published for `gh_repo`. Drafts are left
/// out, and the limit is given: gh lists 30 releases unless it is told, and a list cut short would hide a release.
pub fn published_command(gh_repo: &str) -> Vec<String> {
    let limit = PUBLISHED_LIMIT.to_string();
    [
        "gh",
        "release",
        "list",
        "--repo",
        gh_repo,
        "--exclude-drafts",
        "--limit",
        &limit,
        "--json",
        "tagName",
        "--jq",
        ".[].tagName",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// The tags in gh's answer to `published_command`, one a line. An answer of as many tags as were asked for may
/// have been cut short, and is no answer.
pub fn published_answer(out: &str) -> Result<Vec<String>, String> {
    let tags: Vec<String> = py::split(out).into_iter().map(String::from).collect();
    if tags.len() >= PUBLISHED_LIMIT {
        return Err(format!(
            "gh listed {} releases, as many as it was asked for: the list may have been cut short",
            tags.len()
        ));
    }
    Ok(tags)
}

/// Why gh gave no list: its status, and the last line it wrote to its error output, which says what went wrong
/// (not logged in, no network, no such repository). The line is cut to 200 characters and loses its control
/// characters: it is another program's text on its way to the terminal.
pub fn published_failure(returncode: i64, stderr: &str) -> String {
    let said = stderr.lines().map(str::trim).rfind(|line| !line.is_empty());
    match said {
        Some(line) => {
            let line: String = line.chars().filter(|c| !c.is_control()).take(200).collect();
            format!("gh ended with status {returncode}: {line}")
        }
        None => format!("gh ended with status {returncode}"),
    }
}

/// The tags of the releases GitHub lists as published for `gh_repo` (gh, read only), drafts left out. The tags of
/// a checkout cannot stand in for them: a checkout that is behind the releases has the tags it had then.
pub fn published_tags(gh_repo: &str) -> Result<Vec<String>, String> {
    let done =
        run::output(&published_command(gh_repo), None).map_err(|why| format!("gh could not be started: {why}"))?;
    if !done.ok() {
        return Err(published_failure(done.returncode(), &run::text(&done.stderr)));
    }
    published_answer(&py::universal_newlines(&run::text(&done.stdout)))
}

fn release_tag(tag: &str) -> Option<&str> {
    let version = tag.strip_prefix('v')?;
    numbers(version, 3, 4).map(|_| version.strip_suffix('\n').unwrap_or(version))
}

/// The highest Thoron version among release tags (`v0.1.1`); None while no release is tagged. A tag of another
/// form is not a release.
pub fn latest_thoron(tags: &[String]) -> Option<String> {
    let mut best: Option<(&str, [u32; 3])> = None;
    for version in tags.iter().filter_map(|t| release_tag(t)) {
        let Ok(k) = thoron_key(version) else { continue };
        if best.is_none_or(|(_, b)| k > b) {
            best = Some((version, k));
        }
    }
    best.map(|(v, _)| v.to_string())
}

/// The Thoron versions that are released: the release tags among `tags`, lowest first, each once.
pub fn released(tags: &[String]) -> Vec<String> {
    let mut found: Vec<([u32; 3], &str)> = tags
        .iter()
        .filter_map(|t| release_tag(t))
        .filter_map(|version| thoron_key(version).ok().map(|key| (key, version)))
        .collect();
    found.sort();
    found.dedup_by_key(|(key, _)| *key);
    found.into_iter().map(|(_, version)| version.to_string()).collect()
}

/// Why the tree whose Thoron version is `current` may not be raised (None when it may): the version and the build
/// number rise once for each release, right after the release before is published (the owner's rule of
/// 2026-12-17). A tree whose version is no release tag yet was raised already, and everything finished until that
/// release ships under it. A tree without a Thoron version was not raised at all. Nothing here lowers a version:
/// a raise that was withdrawn is undone by hand, in chrome/VERSION.
pub fn raise_problem(current: Option<&str>, tags: &[String]) -> Option<String> {
    let current = current.map(py::strip).filter(|c| !c.is_empty())?;
    let key = thoron_key(current).ok();
    let is_released = key.is_some()
        && tags
            .iter()
            .filter_map(|t| release_tag(t))
            .any(|version| thoron_key(version).ok() == key);
    if is_released {
        return None;
    }
    Some(format!(
        "Thoron {current} is not released yet (the repository has no tag v{current}; fetch the tags first): the \
         version and the build number rise once for each release, right after the release before is published, and \
         this tree was raised already. Everything finished until then ships as Thoron {current}. A raise that was \
         withdrawn is undone by hand, in chrome/VERSION"
    ))
}

/// Why `to` is not the version a tree is raised to (None when it is): the one right after the newest release among
/// `tags`, as `next_thoron` gives it (the next PATCH, or the next MINOR with PATCH 0; with no release yet, the
/// first version). A tree whose chrome/VERSION a new Chromium replaced takes the same one again.
pub fn next_problem(to: &str, tags: &[String]) -> Option<String> {
    let latest = latest_thoron(tags);
    let next = match next_thoron(latest.as_deref()) {
        Ok(next) => next,
        Err(e) => return Some(e.0),
    };
    if next.iter().any(|n| n == to) {
        return None;
    }
    Some(match latest {
        Some(latest) => format!(
            "Thoron {to} does not follow the newest release {latest}: a tree is raised to {} (the repository's tags \
             are the releases; fetch them first)",
            next.join(" or ")
        ),
        None => format!(
            "Thoron {to} is not the first version: with no release yet a tree takes {}",
            next.join(" or ")
        ),
    })
}

/// The versions that may follow the release `previous`, the usual one first: the next PATCH, or the next MINOR
/// with PATCH 0. With no release yet, only the first one.
pub fn next_thoron(previous: Option<&str>) -> Result<Vec<String>, VersionError> {
    let Some(previous) = previous else {
        return Ok(vec![FIRST_THORON.to_string()]);
    };
    let [major, minor, patch] = thoron_key(previous)?;
    Ok(vec![
        format!("{major}.{minor}.{}", patch + 1),
        format!("{major}.{}.0", minor + 1),
    ])
}

/// Problems with releasing Thoron `new` after the last release `previous` (empty when it may be released). It must
/// be higher than the last release, or with none at least the first version, and written as plain numbers (its tag
/// is `v<new>`). It may skip numbers: from 2026-12-11 to 2026-12-17 every finished stage raised the version, and
/// the next MINOR skips the PATCH numbers left. Since then a tree is raised once for each release
/// (`raise_problem`).
pub fn check_next_thoron(new: &str, previous: Option<&str>) -> Vec<String> {
    let key = match thoron_key(new) {
        Ok(key) => key,
        Err(e) => return vec![e.0],
    };
    if format!("{}.{}.{}", key[0], key[1], key[2]) != new {
        return vec![format!(
            "Thoron {new} is not written as plain numbers ({}.{}.{})",
            key[0], key[1], key[2]
        )];
    }
    match previous {
        None => match thoron_key(FIRST_THORON) {
            Ok(first) if key < first => vec![format!(
                "Thoron {new} is below the first version: no release is tagged yet, and the first is {FIRST_THORON}"
            )],
            Ok(_) => Vec::new(),
            Err(e) => vec![e.0],
        },
        Some(previous) => match thoron_key(previous) {
            Ok(last) if key <= last => vec![format!(
                "Thoron {new} is not higher than the last release {previous}: the next is {}",
                next_thoron(Some(previous)).map(|n| n.join(" or ")).unwrap_or_default()
            )],
            Ok(_) => Vec::new(),
            Err(e) => vec![e.0],
        },
    }
}

/// The values of chrome/VERSION as `dict(l.split("=", 1) ...)` reads them: a later line wins.
pub fn values(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in py::splitlines(text) {
        if let Some((name, value)) = line.split_once('=') {
            match out.iter_mut().find(|(n, _)| n == name) {
                Some(pair) => pair.1 = value.to_string(),
                None => out.push((name.to_string(), value.to_string())),
            }
        }
    }
    out
}

fn value<'a>(values: &'a [(String, String)], name: &str) -> Option<&'a str> {
    values.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
}

fn line_end(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// Write Thoron's own version into a converted chrome/VERSION; it may only go up.
pub fn thoron_version_file(text: &str, version: &str) -> Result<String, VersionError> {
    let nl = line_end(text);
    let values = values(text);
    if value(&values, "THORON_REBUILD").is_none() {
        return err("chrome/VERSION is not converted yet: use `set` first");
    }
    thoron_key(version)?;
    let mut lines: Vec<String> = py::splitlines(text).into_iter().map(String::from).collect();
    if let Some(current) = value(&values, "THORON_VERSION") {
        if let Some(problem) = check_thoron(version, current).into_iter().next() {
            return err(problem);
        }
        for line in &mut lines {
            if line.starts_with("THORON_VERSION=") {
                *line = format!("THORON_VERSION={version}");
            }
        }
    } else {
        lines.push(format!("THORON_VERSION={version}"));
    }
    Ok(lines.join(nl) + nl)
}

/// Problems with releasing `new` after `previous` (empty when it is fine).
pub fn check_new(new: &str, previous: &str) -> Vec<String> {
    match (key(new), key(previous)) {
        (Ok(a), Ok(b)) if a <= b => vec![format!("{new} is not higher than the previous release {previous}")],
        (Ok(_), Ok(_)) => Vec::new(),
        (Err(e), _) | (_, Err(e)) => vec![e.0],
    }
}

/// Rewrite chrome/VERSION for a Thoron build; refuses a file that is already converted.
pub fn set_version_file(text: &str, rebuild: i64) -> Result<String, VersionError> {
    let nl = line_end(text);
    let values = values(text);
    if value(&values, "THORON_REBUILD").is_some() {
        return err("chrome/VERSION already carries a Thoron version (THORON_REBUILD is set)");
    }
    let mut parts = Vec::new();
    for name in ["MAJOR", "MINOR", "BUILD", "PATCH"] {
        match value(&values, name) {
            Some(v) => parts.push(v),
            None => return err(format!("chrome/VERSION has no {name}")),
        }
    }
    let made = thoron_version(&parts.join("."), rebuild)?;
    let wide = made.rsplit_once('.').map(|(_, w)| w).unwrap_or("");
    let mut lines: Vec<String> = py::splitlines(text)
        .into_iter()
        .map(|l| {
            if l.starts_with("PATCH=") {
                format!("PATCH={wide}")
            } else {
                l.to_string()
            }
        })
        .collect();
    lines.push(format!("THORON_REBUILD={rebuild}"));
    Ok(lines.join(nl) + nl)
}

/// Move a converted chrome/VERSION on to a later rebuild of the same Chromium; never back.
pub fn rebuild_version_file(text: &str, rebuild: i64) -> Result<String, VersionError> {
    let nl = line_end(text);
    let values = values(text);
    if value(&values, "THORON_REBUILD").is_none() {
        return err("chrome/VERSION is not converted yet: use `set` first");
    }
    let read = |name| value(&values, name).and_then(thoron_common::python::int64);
    let (Some(wide), Some(current)) = (read("PATCH"), read("THORON_REBUILD")) else {
        return err("chrome/VERSION has no readable PATCH and THORON_REBUILD");
    };
    if wide.rem_euclid(REBUILDS) != current {
        return err(format!(
            "PATCH={wide} and THORON_REBUILD={current} disagree; the file was changed by hand"
        ));
    }
    if !(0..REBUILDS).contains(&rebuild) {
        return err(format!("rebuild must be 0-{}, got {rebuild}", REBUILDS - 1));
    }
    if rebuild <= current {
        return err(format!(
            "rebuild {rebuild} is not higher than the current one ({current})"
        ));
    }
    let new_wide = wide - current + rebuild;
    let lines: Vec<String> = py::splitlines(text)
        .into_iter()
        .map(|l| {
            if l.starts_with("PATCH=") {
                format!("PATCH={new_wide}")
            } else if l.starts_with("THORON_REBUILD=") {
                format!("THORON_REBUILD={rebuild}")
            } else {
                l.to_string()
            }
        })
        .collect();
    Ok(lines.join(nl) + nl)
}

/// Raise a converted chrome/VERSION for the next release, in one step: Thoron's own version and the build's
/// rebuild number. A tree that has a Thoron version is of the Chromium the release before was built on, so its
/// rebuild number must rise: a version raised over the same build number could not be released, and could not
/// be raised again either. Only a tree without a Thoron version (a new Chromium, fresh from `set`, which raised
/// the build number already) keeps the rebuild number it has. Nothing is changed when either is refused.
pub fn raised_version_file(text: &str, version: &str, rebuild: i64) -> Result<String, VersionError> {
    let held = values(text);
    let current = value(&held, "THORON_REBUILD").and_then(thoron_common::python::int64);
    let fresh = value(&held, "THORON_VERSION").is_none();
    let moved = if fresh && current == Some(rebuild) {
        text.to_string()
    } else {
        rebuild_version_file(text, rebuild)?
    };
    thoron_version_file(&moved, version)
}

/// What `rebuild` says: the build number no longer rises on its own.
const REBUILD_ALONE: &str = "`rebuild` raises nothing on its own any more: the build number rises with Thoron's \
                             version, once for each release, in one step: thoron-release version thoron --src \
                             <chromium src> --to <x.y.z> --rebuild <n> --repo <repository>";

const COMMANDS: &[(&str, &str)] = &[
    ("set", "convert chrome/VERSION of a Chromium tree to the Thoron version"),
    (
        "rebuild",
        "refused: the build number rises with Thoron's version (thoron --rebuild)",
    ),
    (
        "thoron",
        "raise Thoron's own version and the build's rebuild number, once for each release",
    ),
    ("next", "print the Thoron version the next release gets"),
    ("check", "a new release must be higher than the previous one"),
];

/// The repository whose tags are the releases: `next` reads the newest one, and `thoron` raises a tree only when
/// its version is one of them.
fn repo_option() -> Opt {
    Opt::value("--repo")
        .required()
        .help("the repository whose tags are the releases")
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let prog = "thoron-release version";
    let opts = |cmd: &str| match cmd {
        "set" => vec![Opt::value("--src").required(), Opt::value("--rebuild").required().int()],
        // every older command line of it gets the one answer
        "rebuild" => vec![Opt::value("--src"), Opt::value("--to"), Opt::value("--repo")],
        "thoron" => vec![
            Opt::value("--src").required(),
            Opt::value("--to")
                .required()
                .help("the version right after the newest release (thoron-release version next)"),
            Opt::value("--rebuild").required().int().help(
                "the build's rebuild number, 0-99: higher than the tree's for a release on the same Chromium; the \
                 one `set` gave it for a tree without a Thoron version (a new Chromium)",
            ),
            repo_option(),
        ],
        "next" => vec![repo_option()],
        _ => vec![
            Opt::value("--new"),
            Opt::value("--previous"),
            Opt::value("--new-thoron"),
            Opt::value("--previous-thoron"),
        ],
    };
    // a command's help line is listed under the commands only, as add_parser(help=...) does: no description
    let commands = COMMANDS
        .iter()
        .map(|(name, help)| Command::new(prog, name, help, opts(name)))
        .collect();
    let parser = Parser::new(prog, DOC, Vec::new()).commands(Some("cmd"), true, commands);
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let cmd = a.get("cmd").unwrap_or_default().to_string();
    let fail = |err: &mut dyn Write, text: &str| {
        let _ = writeln!(err, "version: {text}");
        2
    };
    if cmd == "next" {
        let repo = PathBuf::from(a.get("--repo").unwrap_or_default());
        let tags = match release_tags(&repo) {
            Ok(tags) => tags,
            Err(text) => return fail(err, &text),
        };
        return match next_thoron(latest_thoron(&tags).as_deref()) {
            Ok(next) => {
                let _ = writeln!(out, "{}", next[0]);
                0
            }
            Err(e) => fail(err, &e.0),
        };
    }
    if cmd == "rebuild" {
        return fail(err, REBUILD_ALONE);
    }
    if matches!(cmd.as_str(), "set" | "thoron") {
        let path = PathBuf::from(a.get("--src").unwrap_or_default())
            .join("chrome")
            .join("VERSION");
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(e) => return fail(err, &py::open_error(&e, &path)),
        };
        let text = match py::decode(&data) {
            Ok(text) => text,
            Err(text) => {
                let _ = writeln!(err, "UnicodeDecodeError: {text}");
                return 1;
            }
        };
        let to = a.get("--to").unwrap_or_default();
        if cmd == "thoron" {
            // one version for each release: a tree that was raised and not released is not raised again, and a
            // raise goes to the version right after the newest release
            let repo = PathBuf::from(a.get("--repo").unwrap_or_default());
            let tags = match release_tags(&repo) {
                Ok(tags) => tags,
                Err(text) => return fail(err, &text),
            };
            let refused =
                raise_problem(value(&values(&text), "THORON_VERSION"), &tags).or_else(|| next_problem(to, &tags));
            if let Some(problem) = refused {
                return fail(err, &problem);
            }
        }
        let made = match cmd.as_str() {
            "set" => set_version_file(&text, a.int("--rebuild").unwrap_or(0)),
            _ => raised_version_file(&text, to, a.int("--rebuild").unwrap_or(0)),
        };
        let new = match made {
            Ok(new) => new,
            Err(e) => return fail(err, &e.0),
        };
        if let Err(e) = fs::write(&path, new.as_bytes()) {
            return fail(err, &py::open_error(&e, &path));
        }
        let values = values(&new);
        let mut build = Vec::new();
        for name in ["MAJOR", "MINOR", "BUILD", "PATCH"] {
            match value(&values, name) {
                Some(v) => build.push(v),
                None => {
                    let _ = writeln!(err, "KeyError: {}", repr(name));
                    return 1;
                }
            }
        }
        let build = build.join(".");
        let _ = match value(&values, "THORON_VERSION") {
            Some(thoron) => writeln!(out, "Thoron {thoron} (build {build})"),
            None => writeln!(out, "Thoron {build}"),
        };
        return 0;
    }
    let given = |name: &str| a.get(name).filter(|v| !v.is_empty());
    let mut problems = Vec::new();
    if given("--new").is_some() || given("--previous").is_some() {
        let (Some(new), Some(previous)) = (given("--new"), given("--previous")) else {
            return fail(err, "--new and --previous go together");
        };
        problems.extend(check_new(new, previous));
    }
    if given("--new-thoron").is_some() || given("--previous-thoron").is_some() {
        let (Some(new), Some(previous)) = (given("--new-thoron"), given("--previous-thoron")) else {
            return fail(err, "--new-thoron and --previous-thoron go together");
        };
        problems.extend(check_thoron(new, previous));
    }
    for p in &problems {
        let _ = writeln!(err, "version: {p}");
    }
    let _ = writeln!(
        out,
        "{}",
        if problems.is_empty() {
            "version: OK"
        } else {
            "version: refused"
        }
    );
    if problems.is_empty() {
        0
    } else {
        1
    }
}
