// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Carry an edit made in a built Chromium tree into the patch of the series it belongs to (ROADMAP P2.28).
//!
//! `snapshot` records the tree as it is under refs/thoron/<name>; `push` merges what changed since into the file as
//! the series has it right after the patch, checks that every later patch still applies, writes the patch again and
//! moves the snapshot on for those files only.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::args::{self, Arg, Parser};
use crate::py::{self, Failure, Result};
use crate::rebase_merge::{self as rm, decode, Scratch};
use crate::rebase_report as rr;

pub const DESCRIPTION: &str = "\
Carry an edit made in a built Chromium tree into the patch of the series it belongs to (ROADMAP P2.28).

A built tree carries the whole series, Thoron's identity step and the vendored crates, so one patch cannot be made
again from the tree alone: a file can hold the changes of several patches and of the identity step. Instead:

    snapshot   records the tree as it is (every file git does not ignore, tracked or new) under
               refs/thoron/<name>; HEAD, the index and the working tree are not touched
    push       takes what changed in the tree since the snapshot (or only the --file paths), merges that change
               into each file as the series has it right after --patch (three ways: the file in the snapshot,
               in the tree now, and after the patch), checks that every later patch of the series still applies,
               then writes the patch again (its header kept) and moves the snapshot on for those files only
               (another edit, not pushed yet, stays one)

Only a patch that applies in the Chromium checkout itself is handled (not one for v8 or ffmpeg), and the series
state is made as `thoron-build rebase-merge` makes it (upstream's overlay files, then the patches in order), on
temporary indexes. A file that is not there right after the patch (a later patch or step makes it) is refused.

    thoron-build patch-edit snapshot --src <chromium src> [--name built]
    thoron-build patch-edit push --src <chromium src> --tree <series tree> --patch <series path>
        [--file <path>]... [--name built] [--condition raspi] [--dry-run]
Exit status 0 when the patch was written (or, with --dry-run, would be); 1 when nothing was written.";

/// The bytes on disk, whatever this PC's git says (Git for Windows turns core.autocrlf on).
const RAW: [&str; 4] = ["-c", "core.autocrlf=false", "-c", "core.safecrlf=false"];

fn edit_error(message: impl Into<String>) -> Failure {
    Failure::new("EditError", message)
}

/// `git -c core.autocrlf=false -c core.safecrlf=false <args>` in `src`; EditError when it fails.
fn git<S: AsRef<str>>(src: &Path, args: &[S], env: &[(&str, OsString)], data: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.args(RAW).args(args.iter().map(|a| a.as_ref())).current_dir(src);
    for (key, value) in env {
        cmd.env(key, value);
    }
    let out = py::run(cmd, data)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let first = args.first().map(|a| a.as_ref().to_string()).unwrap_or_default();
        return Err(edit_error(format!(
            "git {first}: {}",
            py::head(py::strip(&stderr), 300)
        )));
    }
    Ok(out.stdout)
}

fn git_text<S: AsRef<str>>(src: &Path, args: &[S], env: &[(&str, OsString)]) -> Result<String> {
    Ok(py::strip(&decode(&git(src, args, env, None)?)?).to_string())
}

/// `git <args>` in `src` without the RAW settings, its output whatever the exit status.
fn plain_git(src: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.args(args).current_dir(src);
    Ok(py::run(cmd, None)?.stdout)
}

pub fn ref_of(name: &str) -> Result<String> {
    if name.is_empty() || name.chars().any(|c| " ~^:?*[\\".contains(c)) || name.starts_with('-') {
        return Err(edit_error(format!("not a usable name: {}", py::repr(name))));
    }
    Ok(format!("refs/thoron/{name}"))
}

/// A git tree of the working tree as it is: a copy of the real index (for its file times, so only changed files are
/// read), then every change and new file added to the copy.
pub fn tree_state(src: &Path, tmp: &Path) -> Result<String> {
    let git_dir = PathBuf::from(git_text(src, &["rev-parse", "--absolute-git-dir"], &[])?);
    let index = tmp.join("index-state");
    if git_dir.join("index").is_file() {
        // the copy keeps the index file's time: git re-reads every entry written in the same second as the index,
        // and a newer time would make it trust a same-size change of that second (racy git)
        py::copy2(&git_dir.join("index"), &index)?;
    }
    let env = [("GIT_INDEX_FILE", OsString::from(py::show(&index)))];
    if !index.is_file() {
        git(src, &["read-tree", "HEAD"], &env, None)?;
    }
    git(src, &["add", "-A", "--", "."], &env, None)?;
    git_text(src, &["write-tree"], &env)
}

pub fn record(src: &Path, name: &str, tree: &str) -> Result<String> {
    let who = |v: &str| OsString::from(v);
    let env = [
        ("GIT_AUTHOR_NAME", who("thoron")),
        ("GIT_AUTHOR_EMAIL", who("thoron@example.org")),
        ("GIT_COMMITTER_NAME", who("thoron")),
        ("GIT_COMMITTER_EMAIL", who("thoron@example.org")),
    ];
    let message = format!("Thoron patch_edit snapshot {name}");
    let commit = git_text(src, &["commit-tree", tree, "-p", "HEAD", "-m", &message], &env)?;
    git(src, &["update-ref", &ref_of(name)?, &commit], &[], None)?;
    Ok(commit)
}

pub fn snapshot(src: &Path, name: &str) -> Result<String> {
    let tree = {
        let tmp = py::TempDir::new("thoron-patch-edit-")?;
        tree_state(src, tmp.path())?
    };
    record(src, name, &tree)
}

/// The snapshot with only `paths` as they are now: an edit that was not pushed stays an edit.
pub fn moved_snapshot(src: &Path, before: &str, now: &str, paths: &[String], tmp: &Path) -> Result<String> {
    let env = [("GIT_INDEX_FILE", OsString::from(py::show(&tmp.join("index-moved"))))];
    git(src, &["read-tree", before], &env, None)?;
    for path in paths {
        let listed = decode(&git(src, &["ls-tree", now, "--", path], &[], None)?)?;
        let listed = py::split(&listed);
        if listed.len() >= 3 {
            let info = format!("{},{},{path}", listed[0], listed[2]);
            git(src, &["update-index", "--add", "--cacheinfo", &info], &env, None)?;
        } else if !listed.is_empty() {
            return Err(Failure::new("IndexError", "list index out of range"));
        } else {
            git(src, &["update-index", "--force-remove", "--", path], &env, None)?;
        }
    }
    git_text(src, &["write-tree"], &env)
}

pub fn blob_at(src: &Path, tree: &str, path: &str) -> Result<Option<Vec<u8>>> {
    let out = plain_git(src, &["rev-parse", "--verify", "--quiet", &format!("{tree}:{path}")])?;
    let sha = py::strip(&decode(&out)?).to_string();
    if sha.is_empty() {
        return Ok(None);
    }
    Ok(Some(git(src, &["cat-file", "blob", &sha], &[], None)?))
}

pub fn mode_at(src: &Path, tree: &str, path: &str) -> Result<Option<String>> {
    let listed = decode(&git(src, &["ls-tree", tree, "--", path], &[], None)?)?;
    Ok(py::split(&listed).first().map(|s| s.to_string()))
}

pub fn changed_paths(src: &Path, before: &str, after: &str) -> Result<Vec<String>> {
    let out = git(
        src,
        &["diff-tree", "-r", "-z", "--no-renames", "--name-only", before, after],
        &[],
        None,
    )?;
    let text = decode(&out)?;
    let mut paths: Vec<String> = text.split('\0').filter(|p| !p.is_empty()).map(str::to_string).collect();
    paths.sort();
    Ok(paths)
}

/// The edit (base -> edited) put on the series' file: (the result, whether it is clean).
pub fn merge_edit(
    base: Option<&[u8]>,
    edited: Option<&[u8]>,
    series: Option<&[u8]>,
    tmp: &Path,
) -> Result<(Option<Vec<u8>>, bool)> {
    if edited == base {
        return Ok((series.map(<[u8]>::to_vec), true));
    }
    let Some(base) = base else {
        // a file the edit adds
        return Ok((edited.map(<[u8]>::to_vec), series.is_none() || series == edited));
    };
    let Some(edited) = edited else {
        // a file the edit removes
        return Ok((None, series == Some(base)));
    };
    let Some(series) = series else {
        return Ok((None, false));
    };
    let (merged, clean) = rm::merge_file(
        ["the series", "the snapshot", "the tree"],
        [("edit-series", series), ("edit-base", base), ("edit-edited", edited)],
        tmp,
    )?;
    Ok((Some(merged), clean))
}

/// What a push did.
#[derive(Debug, Clone, PartialEq)]
pub struct Pushed {
    pub patch: String,
    pub files: Vec<String>,
    pub sections: usize,
    pub written: bool,
}

pub fn push(
    src: &Path,
    tree: &Path,
    patch: &str,
    name: &str,
    only: &[String],
    conditions: &BTreeSet<String>,
    dry_run: bool,
) -> Result<Pushed> {
    let (src, tree) = (py::resolve(src), py::resolve(tree));
    let reference = ref_of(name)?;
    let before = plain_git(
        &src,
        &["rev-parse", "--verify", "--quiet", &format!("{reference}^{{tree}}")],
    )?;
    let before = py::strip(&decode(&before)?).to_string();
    if before.is_empty() {
        return Err(edit_error(format!(
            "there is no snapshot {}: run `snapshot` before editing the tree",
            py::repr(name)
        )));
    }
    let enabled: BTreeSet<String> = conditions.iter().map(|c| c.to_lowercase()).collect();
    let series = py::read_text(&tree.join("patch_scripts").join("series").join("series"))?;
    let entries = rr::select(&rr::parse_series(&series), &enabled);
    let Some(position) = entries.iter().position(|e| e.patch == patch) else {
        return Err(edit_error(format!("{patch} is not in the series")));
    };
    if entries[position].root != "." {
        return Err(edit_error(format!(
            "{patch} applies in {}, another repository: not handled",
            entries[position].root
        )));
    }
    let tmp_dir = py::TempDir::new("thoron-patch-edit-")?;
    let tmp = tmp_dir.path();
    let now = tree_state(&src, tmp)?;
    let mut paths = changed_paths(&src, &before, &now)?;
    if !only.is_empty() {
        let wanted: Vec<String> = only
            .iter()
            .map(|p| p.replace('\\', "/").trim_matches('/').to_string())
            .collect();
        let missing: Vec<&str> = wanted
            .iter()
            .filter(|p| !paths.contains(p))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() {
            return Err(edit_error(format!(
                "not changed since the snapshot: {}",
                missing.join(", ")
            )));
        }
        paths = wanted;
    }
    if paths.is_empty() {
        return Err(edit_error("nothing changed since the snapshot"));
    }
    let scratch = Scratch::new(&src, tmp, "series", Some(&tree))?;
    for e in &entries[..position] {
        if e.root == "." && !scratch.apply(&tree.join(&e.patch), ".", &[])? {
            return Err(edit_error(format!(
                "{}, before {patch}, does not apply: the series is not this tree's",
                e.patch
            )));
        }
    }
    let tree_before = scratch.write_tree()?;
    let text = py::read_text_lossy(&tree.join(patch))?;
    if !scratch.apply(&tree.join(patch), ".", &[])? {
        return Err(edit_error(format!("{patch} does not apply where the series has it")));
    }
    let (mut conflicts, mut missing_after) = (Vec::new(), Vec::new());
    for path in &paths {
        let series = scratch.blob(path)?;
        let (base, edited) = (blob_at(&src, &before, path)?, blob_at(&src, &now, path)?);
        if series.is_none() && base.is_some() {
            missing_after.push(path.clone());
            continue;
        }
        let (merged, clean) = merge_edit(base.as_deref(), edited.as_deref(), series.as_deref(), tmp)?;
        if !clean {
            conflicts.push(path.clone());
            continue;
        }
        // a file the edit adds takes its mode from the tree; one the series has keeps the series' mode
        let mode = if series.is_some() {
            None
        } else {
            mode_at(&src, &now, path)?
        };
        scratch.put(path, merged.as_deref(), mode.as_deref())?;
    }
    if !missing_after.is_empty() {
        return Err(edit_error(format!(
            "not there right after {patch} (a later patch or step makes it): {}",
            missing_after.join(", ")
        )));
    }
    if !conflicts.is_empty() {
        return Err(edit_error(format!(
            "the edit does not merge into {patch}: {}",
            conflicts.join(", ")
        )));
    }
    let tree_after = scratch.write_tree()?;
    let mut later = Vec::new();
    for e in &entries[position + 1..] {
        if e.root == "." && !scratch.apply(&tree.join(&e.patch), ".", &[])? {
            later.push(e.patch.clone());
        }
    }
    if !later.is_empty() {
        return Err(edit_error(format!(
            "a later patch no longer applies: {}",
            later.join(", ")
        )));
    }
    let diff = scratch
        .git(
            &[
                "diff-tree",
                "-p",
                "--full-index",
                "--no-renames",
                &tree_before,
                &tree_after,
            ],
            None,
        )?
        .stdout;
    let mut new_text = rm::header(&text).as_bytes().to_vec();
    new_text.extend_from_slice(&diff);
    if !dry_run {
        py::write_bytes(&tree.join(patch), &new_text)?;
        let moved = moved_snapshot(&src, &before, &now, &paths, tmp)?;
        record(&src, name, &moved)?;
    }
    let sections = count_bytes(&new_text, b"\ndiff --git ") + usize::from(new_text.starts_with(b"diff --git "));
    Ok(Pushed {
        patch: patch.to_string(),
        files: paths,
        sections,
        written: !dry_run,
    })
}

/// `bytes.count(needle)`: non-overlapping.
fn count_bytes(data: &[u8], needle: &[u8]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i + needle.len() <= data.len() {
        if &data[i..i + needle.len()] == needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

pub fn parser(prog: &str) -> Parser {
    Parser {
        commands: &["snapshot", "push"],
        ..Parser::new(prog, DESCRIPTION, Vec::new())
    }
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let top = parser(prog);
    let (command, rest) = match args::subcommand(&top, "command", argv) {
        Ok(found) => found,
        Err(stop) => return stop.finish(),
    };
    let sub = if command == "snapshot" {
        Parser::new(
            &format!("{prog} snapshot"),
            DESCRIPTION,
            vec![Arg::required("--src"), Arg::opt("--name")],
        )
    } else {
        Parser::new(
            &format!("{prog} push"),
            DESCRIPTION,
            vec![
                Arg::required("--src"),
                Arg::required("--tree"),
                Arg::required("--patch")
                    .help("the patch's path in the series, e.g. other/ks-native-adblock-hook.patch"),
                Arg::append("--file").help("only this changed file (repeatable)"),
                Arg::opt("--name"),
                Arg::append("--condition"),
                Arg::flag("--dry-run"),
            ],
        )
    };
    let a = match sub.parse(rest) {
        Ok(a) => a,
        Err(stop) => return stop.finish(),
    };
    let name = a.get("--name").unwrap_or("built").to_string();
    let src = PathBuf::from(a.get("--src").unwrap_or(""));
    let caught = |failure: Failure| -> u8 {
        if failure.is("EditError") || failure.is("RuntimeError") || failure.is_os() {
            println!("patch edit: nothing written: {failure}");
            1
        } else {
            crate::crash(&failure)
        }
    };
    if command == "snapshot" {
        return match snapshot(&py::resolve(&src), &name) {
            Ok(commit) => {
                println!("patch edit: snapshot {name} recorded ({})", py::head(&commit, 12));
                0
            }
            Err(failure) => caught(failure),
        };
    }
    let conditions: BTreeSet<String> = a.all("--condition").into_iter().collect();
    let tree = PathBuf::from(a.get("--tree").unwrap_or(""));
    match push(
        &src,
        &tree,
        a.get("--patch").unwrap_or(""),
        &name,
        &a.all("--file"),
        &conditions,
        a.flag("--dry-run"),
    ) {
        Ok(r) => {
            println!(
                "patch edit: {} {} ({} file(s) of the edit, {} file section(s) in the patch)",
                r.patch,
                if r.written { "written" } else { "would be written" },
                r.files.len(),
                r.sections
            );
            0
        }
        Err(failure) => caught(failure),
    }
}
