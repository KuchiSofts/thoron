// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/package_audit.txt")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

use crate::elf_check::rglob;
use crate::{py, run};
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/package_audit.txt");

pub const PLATFORMS: &[&str] = &["win", "linux"];

fn re(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).unwrap())
}

fn widevine(p: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, "(?i)widevine").is_match(&py::ignorecase(p))
}

fn thorium(p: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, "(?i)thorium").is_match(&py::ignorecase(p))
}

fn text_ok(p: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(&R, r"(?i)(credits|licen[cs]e|notice|copying)[^/]*\n?\z").is_match(&py::ignorecase(p))
}

fn upstream_only(p: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"(?i)(^|/)(thor_ver|pak|pak\.exe|content_shell\.pak|shell_resources\.pak)\n?\z",
    )
    .is_match(&py::ignorecase(p))
}

/// The content shell's resources, which only test builds make (ROADMAP P2.33); the Linux package needs
/// `ui_resources_100_percent.pak`, so they are refused on Windows only.
fn windows_test_only(p: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    re(
        &R,
        r"(?i)(^|/)(content_resources|ui_resources_100_percent|ui_test)\.pak\n?\z",
    )
    .is_match(&py::ignorecase(p))
}

fn program(platform: &str, p: &str) -> bool {
    static WIN: OnceLock<Regex> = OnceLock::new();
    static LINUX: OnceLock<Regex> = OnceLock::new();
    if platform == "win" {
        re(&WIN, r"(?i)(^|/)thoron\.exe\n?\z").is_match(p)
    } else {
        re(&LINUX, r"(^|/)opt/kuchisofts/thoron/thoron\n?\z").is_match(p)
    }
}

/// A packaged path as the audit reads it: `/` between its parts, no white space around it, no `.` or `/` at
/// its start.
pub fn norm(path: &str) -> String {
    let path = path.replace('\\', "/");
    py::strip(&path).trim_start_matches(['.', '/']).to_string()
}

/// Problems with a package's file list (empty when it is fine).
pub fn audit<S: AsRef<str>>(names: &[S], platform: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let paths: Vec<String> = names
        .iter()
        .map(|n| n.as_ref())
        .filter(|n| !py::strip(n).is_empty())
        .map(norm)
        .collect();
    for p in &paths {
        if widevine(p) {
            problems.push(format!("Widevine must not be bundled: {p}"));
        } else if upstream_only(p) {
            problems.push(format!("upstream-only file: {p}"));
        } else if platform == "win" && windows_test_only(p) {
            problems.push(format!("test-only file: {p}"));
        } else if thorium(p) && !text_ok(p) {
            problems.push(format!("named after Thorium: {p}"));
        }
    }
    if !paths.iter().any(|p| program(platform, p)) {
        let want = if platform == "win" {
            "thoron.exe"
        } else {
            "opt/kuchisofts/thoron/thoron"
        };
        problems.push(format!("the program {want} is missing"));
    }
    problems
}

/// Files of another version in a browser folder or in an installer's archive (empty when there are none): a folder
/// named like a build version that is not `version`, or a `<four numbers>.manifest` of another version. An out
/// folder used for one release after the other keeps each build's `<version>.manifest`, and the installer's file
/// list takes every one of them.
pub fn other_versions<S: AsRef<str>>(names: &[S], version: &str) -> Vec<String> {
    const REMEDY: &str = "delete the *.manifest of other versions from the out folder, delete chrome.7z there, and \
                          build mini_installer again";
    let mut folders: Vec<String> = Vec::new();
    let mut manifests = Vec::new();
    for name in names {
        let path = norm(name.as_ref());
        let parts: Vec<&str> = path.split('/').collect();
        let Some((last, above)) = parts.split_last() else {
            continue;
        };
        for (at, part) in above.iter().enumerate() {
            if crate::delta::is_version(part) && *part != version {
                let folder = parts[..=at].join("/");
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
        }
        let lower = last.to_ascii_lowercase();
        if let Some(other) = lower
            .strip_suffix(".manifest")
            .filter(|v| crate::delta::is_version(v) && *v != version)
        {
            manifests.push(format!(
                "{path} is the manifest of another version ({other}; this build is {version}): {REMEDY}"
            ));
        }
    }
    folders
        .into_iter()
        .map(|folder| format!("{folder}/ is the folder of another version (this build is {version}): {REMEDY}"))
        .chain(manifests)
        .collect()
}

/// [`audit`], with Python's refusal of a platform that is not in [`PLATFORMS`] (a ValueError there; `audit`
/// takes any other platform as Linux).
pub fn audit_checked<S: AsRef<str>>(names: &[S], platform: &str) -> Result<Vec<String>, String> {
    if !PLATFORMS.contains(&platform) {
        return Err(format!("unknown platform {}", thoron_common::python::repr(platform)));
    }
    Ok(audit(names, platform))
}

/// Paths from `7z l -slt` output (the archive's own header block comes before the ---------- line).
pub fn parse_7z_listing(text: &str) -> Result<Vec<String>, String> {
    let text = text.replace("\r\n", "\n");
    let Some((_, body)) = text.split_once("\n----------\n") else {
        return Err("not a 7z technical listing".into());
    };
    Ok(py::splitlines(body)
        .into_iter()
        .filter_map(|l| l.strip_prefix("Path = "))
        .map(|p| py::strip(p).replace('\\', "/"))
        .collect())
}

pub fn list_archive(archive: &Path, sevenzip: &str) -> Result<Vec<String>, String> {
    let command = vec![sevenzip.to_string(), "l".into(), "-slt".into(), py::path_str(archive)];
    let done = run::output(&command, None)?;
    if !done.ok() {
        return Err(format!(
            "7-Zip could not list {}: {}",
            py::path_str(archive),
            failure_text(&done.stderr)
        ));
    }
    parse_7z_listing(&py::universal_newlines(&run::text(&done.stdout)))
}

/// `out.stderr.strip()[:200]` of 7-Zip run with text=True: its line ends made `\n` before the first 200
/// characters are taken.
pub fn failure_text(stderr: &[u8]) -> String {
    let said = py::universal_newlines(&run::text(stderr));
    py::strip(&said).chars().take(200).collect()
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut parser = Parser::new(
        "thoron-release package-audit",
        DOC,
        vec![
            Opt::value("--dir").help("an extracted package"),
            Opt::value("--list").help("a text file with one packaged path per line"),
            Opt::value("--archive").help("a .7z archive (the Windows installer's chrome.7z)"),
            Opt::value("--sevenzip").help("7-Zip program for --archive"),
            Opt::value("--platform").required().choices(PLATFORMS),
        ],
    );
    parser.exclusive.push((vec!["--dir", "--list", "--archive"], true));
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let names: Vec<String> = if let Some(dir) = a.get("--dir") {
        let root = PathBuf::from(dir);
        rglob(&root)
            .iter()
            .map(|p| py::path_str(p.strip_prefix(&root).unwrap_or(p)))
            .collect()
    } else if let Some(archive) = a.get("--archive") {
        match list_archive(Path::new(archive), a.get("--sevenzip").unwrap_or("7z")) {
            Ok(names) => names,
            Err(text) => {
                let _ = writeln!(err, "package_audit: {text}");
                return 2;
            }
        }
    } else {
        let path = PathBuf::from(a.get("--list").unwrap_or_default());
        match py::read_text(&path, false) {
            Ok(text) => py::splitlines(&text).into_iter().map(String::from).collect(),
            Err(e) => {
                let kind = match e {
                    py::ReadError::Os(_) => "FileNotFoundError",
                    py::ReadError::Decode(_) => "UnicodeDecodeError",
                };
                let _ = writeln!(err, "{kind}: {e}");
                return 1;
            }
        }
    };
    let platform = a.get("--platform").unwrap_or_default();
    let problems = audit(&names, platform);
    for p in &problems {
        let _ = writeln!(err, "package_audit: {p}");
    }
    let verdict = if problems.is_empty() {
        "OK".to_string()
    } else {
        format!("{} problem(s)", problems.len())
    };
    let _ = writeln!(out, "package audit: {verdict} ({} entries)", names.len());
    if problems.is_empty() {
        0
    } else {
        1
    }
}
