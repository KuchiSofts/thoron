// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-docs publish-wiki`. Nothing here goes to the network: the wiki is a local bare repository.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{git, Temp};
use crate::wiki::*;

// SyncTests

struct Sync {
    _tmp: Temp,
    source: PathBuf,
    clone: PathBuf,
}

impl Sync {
    fn new() -> Sync {
        let tmp = Temp::new();
        let (source, clone) = (tmp.root().join("docs-wiki"), tmp.root().join("clone"));
        fs::create_dir(&source).unwrap();
        fs::create_dir_all(clone.join(".git")).unwrap();
        tmp.write("clone/.git/config", "[core]\n");
        tmp.write("docs-wiki/Home.md", "# Thoron\n");
        tmp.write("docs-wiki/Install.md", "# Install\n");
        Sync {
            _tmp: tmp,
            source,
            clone,
        }
    }

    fn pages(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.clone)
            .unwrap()
            .flatten()
            .filter(|e| e.path().is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

fn read_text(path: &Path) -> String {
    thoron_common::python::read_text(path).unwrap()
}

#[test]
fn test_pages_are_copied() {
    let s = Sync::new();
    assert_eq!(sync(&s.source, &s.clone).unwrap(), ["Home.md", "Install.md"]);
    assert_eq!(s.pages(), ["Home.md", "Install.md"]);
    assert_eq!(read_text(&s.clone.join("Install.md")), "# Install\n");
}

#[test]
fn test_a_page_that_is_gone_from_the_source_is_removed() {
    let s = Sync::new();
    fs::write(s.clone.join("Old.md"), "# Old\n").unwrap();
    assert_eq!(sync(&s.source, &s.clone).unwrap(), ["Home.md", "Install.md", "Old.md"]);
    assert_eq!(s.pages(), ["Home.md", "Install.md"]);
}

#[test]
fn test_an_unchanged_page_is_not_reported() {
    let s = Sync::new();
    sync(&s.source, &s.clone).unwrap();
    thoron_common::python::write_text(&s.source.join("Install.md"), "# Install, again\n").unwrap();
    assert_eq!(sync(&s.source, &s.clone).unwrap(), ["Install.md"]);
}

#[test]
fn test_pages_are_published_with_unix_line_ends_whatever_the_checkout_has() {
    let s = Sync::new();
    fs::write(s.source.join("Install.md"), b"# Install\r\n\r\ntext\r\n").unwrap();
    sync(&s.source, &s.clone).unwrap();
    assert_eq!(fs::read(s.clone.join("Install.md")).unwrap(), b"# Install\n\ntext\n");
    assert_eq!(sync(&s.source, &s.clone).unwrap(), Vec::<String>::new());
}

#[test]
fn test_the_clone_itself_is_left_alone() {
    let s = Sync::new();
    sync(&s.source, &s.clone).unwrap();
    assert_eq!(read_text(&s.clone.join(".git").join("config")), "[core]\n");
}

#[test]
fn test_a_source_without_a_home_page_is_refused() {
    let s = Sync::new();
    fs::remove_file(s.source.join("Home.md")).unwrap();
    assert!(sync(&s.source, &s.clone).is_err());
    assert_eq!(s.pages(), Vec::<String>::new());
}

#[test]
fn test_only_pages_are_published() {
    let s = Sync::new();
    fs::write(s.source.join("notes.txt"), "not a page\n").unwrap();
    fs::create_dir(s.source.join("drafts")).unwrap();
    fs::write(s.source.join("drafts").join("Later.md"), "# Later\n").unwrap();
    sync(&s.source, &s.clone).unwrap();
    assert_eq!(s.pages(), ["Home.md", "Install.md"]);
}

// PublishTests: against a local bare repository standing in for the wiki on GitHub.

const IDENTITY: (&str, &str) = ("t", "t@users.noreply.github.com");

struct Publish {
    _tmp: Temp,
    remote: PathBuf,
    source: PathBuf,
}

impl Publish {
    fn new() -> Publish {
        let tmp = Temp::new();
        let remote = tmp.root().join("wiki.git");
        let seed = tmp.root().join("seed");
        let status = Command::new("git")
            .args(["init", "-q", "-b", "master"])
            .arg(&seed)
            .status()
            .unwrap();
        assert!(status.success());
        fs::write(seed.join("Home.md"), b"first page\n").unwrap();
        git(&seed, &["add", "-A"]);
        git(
            &seed,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@users.noreply.github.com",
                "commit",
                "-q",
                "-m",
                "first page",
            ],
        );
        let status = Command::new("git")
            .args(["clone", "-q", "--bare"])
            .arg(&seed)
            .arg(&remote)
            .status()
            .unwrap();
        assert!(status.success());
        let source = tmp.root().join("docs-wiki");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("Home.md"), b"# Thoron\n\nline two\n").unwrap();
        fs::write(source.join("Install.md"), b"# Install\n").unwrap();
        Publish {
            _tmp: tmp,
            remote,
            source,
        }
    }

    fn url(&self) -> String {
        self.remote.to_string_lossy().into_owned()
    }

    fn show(&self, name: &str) -> Vec<u8> {
        Command::new("git")
            .arg("-C")
            .arg(&self.remote)
            .args(["show", &format!("master:{name}")])
            .output()
            .unwrap()
            .stdout
    }
}

#[test]
fn test_publishes_then_has_nothing_left_to_do() {
    let p = Publish::new();
    let first = publish("o/r", &p.source, false, Some(&p.url()), Some(IDENTITY)).unwrap();
    assert_eq!(first, ["Home.md", "Install.md"]);
    assert_eq!(p.show("Home.md"), b"# Thoron\n\nline two\n");
    assert_eq!(
        publish("o/r", &p.source, false, Some(&p.url()), Some(IDENTITY)).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_a_dry_run_publishes_nothing() {
    let p = Publish::new();
    assert_eq!(
        publish("o/r", &p.source, true, Some(&p.url()), Some(IDENTITY)).unwrap(),
        ["Home.md", "Install.md"]
    );
    assert_eq!(p.show("Home.md"), b"first page\n");
}

#[test]
fn test_commits_carry_utc_time_stamps() {
    let p = Publish::new();
    publish("o/r", &p.source, false, Some(&p.url()), Some(IDENTITY)).unwrap();
    let out = Command::new("git")
        .arg("-C")
        .arg(&p.remote)
        .args(["log", "-1", "--format=%ad %cd", "--date=format:%z"])
        .output()
        .unwrap();
    let offsets: Vec<String> = String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect();
    assert_eq!(offsets, ["+0000", "+0000"]);
}

#[test]
fn test_an_identity_that_is_not_a_noreply_address_publishes_nothing() {
    let p = Publish::new();
    assert!(publish(
        "o/r",
        &p.source,
        false,
        Some(&p.url()),
        Some(("t", "someone@example.com"))
    )
    .is_err());
    assert_eq!(p.show("Home.md"), b"first page\n");
}

// --- what the Rust program does itself -----------------------------------------------------

#[test]
fn the_summary_reads_as_the_python_tool_s() {
    let two = ["Home.md".to_string(), "Install.md".to_string()];
    assert_eq!(summary(&two, false), "wiki: published 2 page(s): Home.md, Install.md");
    assert_eq!(summary(&two, true), "wiki: would change 2 page(s): Home.md, Install.md");
    assert_eq!(summary(&[], false), "wiki: published 0 page(s) (already current)");
}

#[test]
fn a_wiki_that_cannot_be_cloned_is_named_with_git_s_words() {
    let t = Temp::new();
    let missing = t.root().join("no-such-wiki.git");
    let Failure::Wiki(err) =
        publish("o/r", t.root(), false, Some(&missing.to_string_lossy()), Some(IDENTITY)).unwrap_err()
    else {
        panic!("not a WikiError");
    };
    assert!(
        err.0.starts_with(
            "the wiki of o/r cannot be cloned. If it has no page yet, save a first page once on the \
         website (Wiki tab), then run this again. git said: "
        ),
        "{err}"
    );
    let said = err.0.split("git said: ").nth(1).unwrap();
    assert!(!said.is_empty() && said.chars().count() <= 200);
}

/// What Python's WikiError did not cover ended the Python tool with a traceback; the program prints its last line
/// instead of "wiki: ...": here a page that cannot be written because a folder has its name.
#[test]
fn an_error_python_did_not_catch_is_not_a_wiki_error() {
    let s = Sync::new();
    fs::create_dir(s.clone.join("Home.md")).unwrap();
    let Failure::Crash(text) = sync(&s.source, &s.clone).unwrap_err() else {
        panic!("a WikiError");
    };
    let expected = if cfg!(windows) {
        "PermissionError: [Errno 13] Permission denied: '"
    } else {
        "IsADirectoryError: [Errno 21] Is a directory: '"
    };
    assert!(text.starts_with(expected), "{text}");
    assert!(sync(&s.source, &s.source.join("missing")).is_err());
}
