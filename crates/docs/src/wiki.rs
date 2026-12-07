// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Publish the project wiki from `docs/wiki/` (ROADMAP D.9).
//!
//! The wiki's pages live in the repository, so they are reviewed, linted and versioned with everything else. This
//! copies them to the wiki of the GitHub repository: every `*.md` directly in `docs/wiki/` becomes a page, and a page
//! that is gone from there is removed. It is a step of every release.
//!
//! It clones the wiki into a temporary folder, copies, commits with time stamps in UTC and pushes. GitHub creates a
//! wiki's repository only when its first page is saved on the website; until then this says so. Exit status: 0
//! published or nothing to do, 1 it could not publish.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use thoron_common::paths::{display, glob};
use thoron_common::python::TempDir;
use thoron_common::python::{head, open_error, os_error, spawn_error, strip, universal_newlines};

/// Why the wiki was not published (Python's WikiError).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiError(pub String);

impl std::fmt::Display for WikiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why publishing stopped: a WikiError (the program says `wiki: ...`), or an error the Python tool did not catch
/// (it ended with a traceback; this is its last line, such as `FileNotFoundError: [WinError 2] ...`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Wiki(WikiError),
    Crash(String),
}

impl From<WikiError> for Failure {
    fn from(e: WikiError) -> Failure {
        Failure::Wiki(e)
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Wiki(e) => write!(f, "{e}"),
            Failure::Crash(text) => f.write_str(text),
        }
    }
}

/// An error of a file read or written as Python's `open()` raises it.
fn file_error(e: &std::io::Error, path: &Path) -> Failure {
    Failure::Crash(open_error(e, &display(path)).to_string())
}

/// git that could not be started, as subprocess raises it.
fn start_error(e: &std::io::Error) -> Failure {
    Failure::Crash(spawn_error(e, "git").to_string())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Make the clone's pages equal to the source's. Returns the names that were added, changed or removed.
pub fn sync(source: &Path, clone: &Path) -> Result<Vec<String>, Failure> {
    let pages: Vec<(String, std::path::PathBuf)> = glob(source, "*.md")
        .into_iter()
        .filter(|p| p.is_file())
        .map(|p| (file_name(&p), p))
        .collect();
    if !pages.iter().any(|(name, _)| name == "Home.md") {
        return Err(WikiError(format!(
            "{} has no Home.md; a wiki needs its home page",
            display(source)
        ))
        .into());
    }
    let mut touched = Vec::new();
    for old in glob(clone, "*.md") {
        let name = file_name(&old);
        if !pages.iter().any(|(n, _)| *n == name) {
            fs::remove_file(&old).map_err(|e| Failure::Crash(os_error(&e, &display(&old)).to_string()))?;
            touched.push(name);
        }
    }
    for (name, page) in &pages {
        // a Windows checkout may hold CRLF; the wiki gets LF
        let raw = fs::read(page).map_err(|e| file_error(&e, page))?;
        let mut data = Vec::with_capacity(raw.len());
        let mut i = 0;
        while i < raw.len() {
            if raw[i] == b'\r' && raw.get(i + 1) == Some(&b'\n') {
                i += 1;
                continue;
            }
            data.push(raw[i]);
            i += 1;
        }
        let target = clone.join(name);
        if !target.is_file() || fs::read(&target).map_err(|e| file_error(&e, &target))? != data {
            fs::write(&target, &data).map_err(|e| file_error(&e, &target))?;
            touched.push(name.clone());
        }
    }
    touched.sort();
    Ok(touched)
}

/// git's error output as Python's text mode reads it, stripped and cut to 200 characters.
fn said(output: &Output) -> String {
    let text = universal_newlines(&String::from_utf8_lossy(&output.stderr));
    head(strip(&text), 200).to_string()
}

fn git(folder: &Path, args: &[String]) -> Result<Output, Failure> {
    Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "core.autocrlf=false"])
        .args(args)
        .env("TZ", "UTC0")
        .output()
        .map_err(|e| start_error(&e))
}

/// The commit identity of the place this runs in: `git config user.name` and `user.email`.
fn configured_identity() -> Result<(String, String), Failure> {
    let get = |key: &str| -> Result<String, Failure> {
        let output = Command::new("git")
            .args(["config", key])
            .output()
            .map_err(|e| start_error(&e))?;
        Ok(strip(&universal_newlines(&String::from_utf8_lossy(&output.stdout))).to_string())
    };
    Ok((get("user.name")?, get("user.email")?))
}

/// Copy the pages of `source` to the wiki of `repo` (or to `url`), commit as `identity` (default: git's own
/// configuration) and push. With `dry_run` nothing is committed. Returns the pages that changed.
pub fn publish(
    repo: &str,
    source: &Path,
    dry_run: bool,
    url: Option<&str>,
    identity: Option<(&str, &str)>,
) -> Result<Vec<String>, Failure> {
    let url = url.map_or_else(|| format!("https://github.com/{repo}.wiki.git"), str::to_string);
    let scratch = TempDir::new("thoron-wiki-").map_err(|e| Failure::Crash(format!("OSError: {e}")))?;
    let clone = scratch.path().join("wiki");
    // no line ending conversion: pages are compared and stored byte for byte
    let got = Command::new("git")
        .args(["clone", "-q", "-c", "core.autocrlf=false", &url])
        .arg(&clone)
        .output()
        .map_err(|e| start_error(&e))?;
    if !got.status.success() {
        return Err(Failure::Wiki(WikiError(format!(
            "the wiki of {repo} cannot be cloned. If it has no page yet, save a first page once on the website (Wiki \
             tab), then run this again. git said: {}",
            said(&got)
        ))));
    }
    let touched = sync(source, &clone)?;
    if touched.is_empty() || dry_run {
        return Ok(touched);
    }
    let (name, mail) = match identity {
        Some((name, mail)) => (name.to_string(), mail.to_string()),
        None => configured_identity()?,
    };
    if !mail.ends_with("@users.noreply.github.com") {
        return Err(
            WikiError("the commit identity is not a GitHub noreply address; nothing was published".into()).into(),
        );
    }
    let steps: [Vec<String>; 3] = [
        vec!["add".into(), "-A".into()],
        vec![
            "-c".into(),
            format!("user.name={name}"),
            "-c".into(),
            format!("user.email={mail}"),
            "commit".into(),
            "-q".into(),
            "-m".into(),
            "Update the wiki from docs/wiki".into(),
        ],
        vec!["push".into(), "-q".into(), "origin".into(), "HEAD".into()],
    ];
    for step in &steps {
        let done = git(&clone, step)?;
        if !done.status.success() {
            // as the Python tool names a step: the commit step is named by its third word from the end
            let named = if step[0] == "-c" {
                &step[step.len() - 3]
            } else {
                &step[0]
            };
            return Err(WikiError(format!("git {named} failed: {}", said(&done))).into());
        }
    }
    Ok(touched)
}

/// The line `thoron-docs publish-wiki` prints after it published (or would publish) `touched`.
pub fn summary(touched: &[String], dry_run: bool) -> String {
    let done = if dry_run { "would change" } else { "published" };
    let what = if touched.is_empty() {
        " (already current)".to_string()
    } else {
        format!(": {}", touched.join(", "))
    };
    format!("wiki: {done} {} page(s){what}", touched.len())
}
