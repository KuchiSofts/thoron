// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Move the patch series to a newer Chromium (ROADMAP P2.28; the method of P2.1, docs/build/M158_REBASE.md).
//!
//! The series applies exactly to the older Chromium. Each patch, in series order, goes onto the newer Chromium on
//! a temporary git index, so neither checkout's working tree or real index is touched.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::py::{self, Failure, Result};
use crate::rebase_report::{self as rr, strs, Env};
use thoron_common::pyargs::{Opt, Parser};

pub const DESCRIPTION: &str = "\
Move the patch series to a newer Chromium (ROADMAP P2.28; the method of P2.1, docs/build/M158_REBASE.md).

The series applies exactly to the older Chromium (`--old-src`). Each patch, in series order, goes onto the newer
Chromium (`--new-src`) on a temporary git index, so neither checkout's working tree or real index is touched:

    applied      it applies exactly
    fuzz         it applies with less context (git apply -C1)
    merged       it does not apply, but a three-way merge of each of its files does: the file in the older
                 Chromium before the patch (the base), after it (theirs), and in the newer Chromium so far (ours)
    conflict     a merge leaves conflicts: the file with conflict markers is written to <out>/conflicts/<n>/, and
                 the run stops there; once the file is resolved (in <out>/resolved/<n>/, the same path), the next
                 run takes it and goes on

A patch listed in <out>/DEFERRED (one series path a line, with the reason after a tab) is left out of the newer
Chromium for now (status \"deferred\") and the run goes on; it is to be ported before the series is used for what it
builds. A patch whose files Chromium moved or rewrote is ported by hand: <out>/override/<patch path> is then what goes
on the newer Chromium (status \"ported\"), while the original still goes on the older one. An empty
<out>/resolved/<n>/<path>.ABSENT says a file the newer Chromium removed stays removed, and
<out>/extra/<n>/<path> is a file the patch must now change as well, because Chromium moved that code there.

Every patch that went on is written again for the newer Chromium to <out>/series/ (its header kept, the diff
made from the newer Chromium's index before and after it), with the series file, so <out>/series replaces the
tree's `other/` patches. A report of every patch is <out>/REPORT.md.

    thoron-build rebase-merge --tree <series tree> --old-src <older chromium src>
        --new-src <newer chromium src> --out <work folder> [--condition raspi]
Exit status 0 when every patch went on, 1 at the first conflict or a missing file.";

/// A temporary index of a repository's HEAD, with new objects in a scratch store.
pub struct Scratch {
    pub repo: PathBuf,
    env: Env,
}

impl Scratch {
    pub fn new(repo: &Path, tmp: &Path, name: &str, tree: Option<&Path>) -> Result<Scratch> {
        let git_dir = py::strip(&rr::git(&strs(&["rev-parse", "--absolute-git-dir"]), repo, None)?.stdout).to_string();
        let objects = tmp.join(format!("objects-{name}"));
        fs::create_dir(&objects).map_err(|e| py::os_call_error(&e, &objects))?;
        let scratch = Scratch {
            repo: repo.to_path_buf(),
            env: rr::scratch_env(tmp, name, &git_dir),
        };
        if !scratch.git(&["read-tree", "HEAD"], None)?.status.success() {
            return Err(Failure::new(
                "RuntimeError",
                format!("cannot read HEAD of {}", py::show(repo)),
            ));
        }
        if let Some(tree) = tree {
            rr::add_overlay(tree, repo, &scratch.env)?;
        }
        Ok(scratch)
    }

    /// `git <args>` in the repository on the scratch index, output as bytes.
    pub fn git<S: AsRef<str>>(&self, args: &[S], data: Option<&[u8]>) -> Result<Output> {
        let mut cmd = Command::new("git");
        cmd.args(args.iter().map(|a| a.as_ref())).current_dir(&self.repo);
        for (key, value) in &self.env {
            cmd.env(key, value);
        }
        py::run(cmd, data)
    }

    pub fn apply(&self, patch: &Path, rel: &str, extra: &[&str]) -> Result<bool> {
        let mut args = strs(&["apply", "--cached"]);
        args.extend(strs(extra));
        if rel != "." {
            args.push(format!("--directory={rel}"));
        }
        args.push(py::show(patch));
        Ok(self.git(&args, None)?.status.success())
    }

    pub fn check(&self, patch: &Path, rel: &str, extra: &[&str]) -> Result<bool> {
        let mut all = vec!["--check"];
        all.extend_from_slice(extra);
        self.apply(patch, rel, &all)
    }

    /// The file in the index, or None when it is not there.
    pub fn blob(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let out = self.git(&["rev-parse", "--verify", "--quiet", &format!(":{path}")], None)?;
        let sha = py::strip(&decode(&out.stdout)?).to_string();
        if sha.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.git(&["cat-file", "blob", &sha], None)?.stdout))
    }

    /// The file's mode in the index (100644, or 100755 for a program), or None when it is not there.
    pub fn mode(&self, path: &str) -> Result<Option<String>> {
        let out = self.git(&["ls-files", "-s", "--", path], None)?;
        Ok(py::split(&decode(&out.stdout)?).first().map(|s| s.to_string()))
    }

    /// A file's new content; it keeps its mode (a script stays runnable) unless one is given.
    pub fn put(&self, path: &str, content: Option<&[u8]>, mode: Option<&str>) -> Result<()> {
        let Some(content) = content else {
            self.git(&["update-index", "--force-remove", "--", path], None)?;
            return Ok(());
        };
        let mode = match mode.filter(|m| !m.is_empty()) {
            Some(m) => m.to_string(),
            None => self
                .mode(path)?
                .filter(|m| !m.is_empty())
                .unwrap_or_else(|| "100644".into()),
        };
        let out = self.git(&["hash-object", "-w", "--no-filters", "--stdin"], Some(content))?;
        let sha = py::strip(&decode(&out.stdout)?).to_string();
        self.git(
            &["update-index", "--add", "--cacheinfo", &format!("{mode},{sha},{path}")],
            None,
        )?;
        Ok(())
    }

    pub fn write_tree(&self) -> Result<String> {
        Ok(py::strip(&decode(&self.git(&["write-tree"], None)?.stdout)?).to_string())
    }
}

/// `bytes.decode()`: UTF-8 or Python's UnicodeDecodeError.
pub fn decode(data: &[u8]) -> Result<String> {
    match py::decode_error(data) {
        Some(failure) => Err(failure),
        None => Ok(String::from_utf8_lossy(data).into_owned()),
    }
}

/// The repository paths a patch touches (its own paths, under `rel` when it applies in a subfolder).
pub fn patch_files(text: &str, rel: &str) -> Vec<String> {
    let diff_path = regex::Regex::new(r"(?m)^diff --git a/([^\s\x1c-\x1f]+) b/([^\s\x1c-\x1f]+)$").expect("diff path");
    let mut paths: Vec<String> = Vec::new();
    for caps in diff_path.captures_iter(text) {
        for p in [&caps[1], &caps[2]] {
            let full = if rel == "." {
                p.to_string()
            } else {
                format!("{rel}/{p}")
            };
            if p != "/dev/null" && !paths.contains(&full) {
                paths.push(full);
            }
        }
    }
    paths
}

/// Runs `git merge-file -p` with three labels on three versions of a file: (the merged file, whether it is clean).
pub fn merge_file(labels: [&str; 3], versions: [(&str, &[u8]); 3], tmp: &Path) -> Result<(Vec<u8>, bool)> {
    let mut files = Vec::new();
    for (name, content) in versions {
        let f = tmp.join(name);
        py::write_bytes(&f, content)?;
        files.push(py::show(&f));
    }
    let mut cmd = Command::new("git");
    cmd.args(["merge-file", "-p", "-L", labels[0], "-L", labels[1], "-L", labels[2]])
        .args(&files);
    let out = py::run(cmd, None)?;
    Ok((out.stdout, out.status.code() == Some(0)))
}

/// git merge-file: (the merged file, whether it is clean). A file the patch adds or removes merges when ours is what
/// theirs is, or (for an add) when ours is absent.
pub fn merge(
    base: Option<&[u8]>,
    theirs: Option<&[u8]>,
    ours: Option<&[u8]>,
    tmp: &Path,
) -> Result<(Option<Vec<u8>>, bool)> {
    if base.is_none() && ours.is_none() {
        return Ok((theirs.map(<[u8]>::to_vec), true));
    }
    let Some(theirs) = theirs else {
        return Ok(if ours == base {
            (None, true)
        } else {
            (ours.map(<[u8]>::to_vec), false)
        });
    };
    let Some(ours) = ours else {
        return Ok((Some(theirs.to_vec()), false));
    };
    let (merged, clean) = merge_file(
        ["newer Chromium", "older Chromium", "the patch"],
        [
            ("merge-ours", ours),
            ("merge-base", base.unwrap_or(b"")),
            ("merge-theirs", theirs),
        ],
        tmp,
    )?;
    Ok((Some(merged), clean))
}

/// The lines before the first diff: Thoron's Origin, Author, License and Source lines.
pub fn header(text: &str) -> &str {
    match text.find("diff --git") {
        Some(i) if i > 0 => &text[..i],
        _ => "",
    }
}

/// One patch's line of the report.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub n: usize,
    pub patch: String,
    pub root: String,
    pub status: String,
    pub detail: String,
}

pub fn run(tree: &Path, old_src: &Path, new_src: &Path, out: &Path, conditions: &BTreeSet<String>) -> Result<Vec<Row>> {
    let (tree, old_src, new_src, out) = (
        py::resolve(tree),
        py::resolve(old_src),
        py::resolve(new_src),
        py::resolve(out),
    );
    let enabled: BTreeSet<String> = conditions.iter().map(|c| c.to_lowercase()).collect();
    let series_file = tree.join("patch_scripts").join("series").join("series");
    let entries = rr::select(&rr::parse_series(&py::read_text(&series_file)?), &enabled);
    py::mkdirs(&out.join("series"))?;
    let mut rows: Vec<Row> = Vec::new();
    {
        let tmp_dir = py::temp_dir("thoron-rebase-merge-")?;
        let tmp = tmp_dir.path();
        let mut scratch: HashMap<(String, String), Scratch> = HashMap::new();
        let index_of = |scratch: &mut HashMap<(String, String), Scratch>,
                        side: &str,
                        src: &Path,
                        root: &str|
         -> Result<((String, String), String)> {
            let apply_dir = src.join(root);
            let top =
                py::strip(&rr::git(&strs(&["rev-parse", "--show-toplevel"]), &apply_dir, None)?.stdout).to_string();
            let repo = py::resolve(Path::new(&py::path_str(&top)));
            let key = (side.to_string(), py::show(&repo));
            if !scratch.contains_key(&key) {
                let name = format!("{side}-{}", scratch.len());
                let overlay = if py::same_path(&repo, src) {
                    Some(tree.as_path())
                } else {
                    None
                };
                let made = Scratch::new(&repo, tmp, &name, overlay)?;
                scratch.insert(key.clone(), made);
            }
            let resolved = py::resolve(&apply_dir);
            let rel = py::relative_to(&resolved, &repo).ok_or_else(|| {
                Failure::new(
                    "ValueError",
                    format!(
                        "{} is not in the subpath of {}",
                        py::repr(&py::show(&resolved)),
                        py::repr(&py::show(&repo))
                    ),
                )
            })?;
            Ok((key, py::as_posix(&rel)))
        };
        let deferred_file = out.join("DEFERRED");
        let mut deferred: Vec<(String, String)> = Vec::new();
        if deferred_file.is_file() {
            for line in py::splitlines(&py::read_text(&deferred_file)?) {
                if py::strip(line).is_empty() {
                    continue;
                }
                let (key, reason) = line.split_once('\t').unwrap_or((line, ""));
                match deferred.iter_mut().find(|(k, _)| k == key) {
                    Some(pair) => pair.1 = reason.to_string(),
                    None => deferred.push((key.to_string(), reason.to_string())),
                }
            }
        }
        for (n, e) in entries.iter().enumerate().map(|(i, e)| (i + 1, e)) {
            rows.push(Row {
                n,
                patch: e.patch.clone(),
                root: e.root.clone(),
                status: String::new(),
                detail: String::new(),
            });
            let row = rows.last_mut().expect("row");
            let patch = tree.join(&e.patch);
            if !patch.is_file() || !old_src.join(&e.root).is_dir() || !new_src.join(&e.root).is_dir() {
                row.status = "missing".into();
                row.detail = "the patch or the folder it applies in is not there".into();
                break;
            }
            let mut text = py::read_text_lossy(&patch)?;
            let (old_key, rel) = index_of(&mut scratch, "old", &old_src, &e.root)?;
            let (new_key, new_rel) = index_of(&mut scratch, "new", &new_src, &e.root)?;
            let (old, new) = (&scratch[&old_key], &scratch[&new_key]);
            let files = patch_files(&text, &rel);
            let mut before_old = Vec::new();
            for f in &files {
                before_old.push(old.blob(f)?);
            }
            if !old.apply(&patch, &rel, &[])? {
                row.status = "missing".into();
                row.detail = "it does not apply to the older Chromium either".into();
                break;
            }
            let mut after_old = Vec::new();
            for f in &files {
                after_old.push(old.blob(f)?);
            }
            if let Some((_, reason)) = deferred.iter().find(|(k, _)| *k == e.patch) {
                row.status = "deferred".into();
                row.detail = reason.clone();
                continue;
            }
            let tree_before = new.write_tree()?;
            let override_file = out.join("override").join(&e.patch);
            if override_file.is_file() {
                if !new.apply(&override_file, &new_rel, &[])? {
                    row.status = "conflict".into();
                    row.detail = format!("the override {} does not apply", py::name_of(&override_file));
                    break;
                }
                row.status = "ported".into();
                text = py::read_text_lossy(&override_file)?;
            } else if new.apply(&patch, &new_rel, &[])? {
                row.status = "applied".into();
            } else if new.apply(&patch, &new_rel, &["-C1"])? {
                row.status = "fuzz".into();
            } else {
                let resolved_dir = out.join("resolved").join(n.to_string());
                let mut conflicts = Vec::new();
                for (i, f) in files.iter().enumerate() {
                    let ours = new.blob(f)?;
                    let resolved = resolved_dir.join(f);
                    if resolved.is_file() {
                        new.put(f, Some(&py::read_bytes(&resolved)?), None)?;
                        continue;
                    }
                    if resolved_dir.join(format!("{f}.ABSENT")).is_file() {
                        // the newer Chromium removed it: nothing to change
                        new.put(f, None, None)?;
                        continue;
                    }
                    let (merged, clean) =
                        merge(before_old[i].as_deref(), after_old[i].as_deref(), ours.as_deref(), tmp)?;
                    if clean {
                        new.put(f, merged.as_deref(), None)?;
                    } else {
                        conflicts.push(f.clone());
                        let target = out.join("conflicts").join(n.to_string()).join(f);
                        if let Some(parent) = target.parent() {
                            py::mkdirs(parent)?;
                        }
                        py::write_bytes(&target, merged.as_deref().unwrap_or(b""))?;
                    }
                }
                if !conflicts.is_empty() {
                    row.status = "conflict".into();
                    row.detail = conflicts.join(", ");
                    break;
                }
                row.status = if resolved_dir.is_dir() { "resolved" } else { "merged" }.into();
            }
            // files the patch must now change too (Chromium moved the code there)
            let extra_dir = out.join("extra").join(n.to_string());
            if extra_dir.is_dir() {
                for f in py::files_below(&extra_dir) {
                    let rel_path = py::relative_to(&f, &extra_dir)
                        .map(|r| py::as_posix(&r))
                        .unwrap_or_default();
                    new.put(&rel_path, Some(&py::read_bytes(&f)?), None)?;
                }
            }
            let tree_after = new.write_tree()?;
            let mut diff = new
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
            if new_rel != "." {
                diff = replace_bytes(&diff, format!("a/{new_rel}/").as_bytes(), b"a/");
                diff = replace_bytes(&diff, format!("b/{new_rel}/").as_bytes(), b"b/");
            }
            let target = out.join("series").join(&e.patch);
            if let Some(parent) = target.parent() {
                py::mkdirs(parent)?;
            }
            let mut bytes = header(&text).as_bytes().to_vec();
            bytes.extend_from_slice(&diff);
            py::write_bytes(&target, &bytes)?;
        }
    }
    py::write_bytes(&out.join("REPORT.md"), render(&rows, entries.len()).as_bytes())?;
    let series_copy = out.join("series").join("patch_scripts").join("series").join("series");
    if let Some(parent) = series_copy.parent() {
        py::mkdirs(parent)?;
    }
    py::copy2(&series_file, &series_copy)?;
    Ok(rows)
}

/// `bytes.replace(old, new)`.
pub fn replace_bytes(data: &[u8], old: &[u8], new: &[u8]) -> Vec<u8> {
    if old.is_empty() {
        return data.to_vec();
    }
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

fn counts(rows: &[Row]) -> String {
    let mut order: Vec<(&str, usize)> = Vec::new();
    for r in rows {
        match order.iter_mut().find(|(s, _)| *s == r.status) {
            Some(pair) => pair.1 += 1,
            None => order.push((&r.status, 1)),
        }
    }
    order
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn render(rows: &[Row], total: usize) -> String {
    let mut lines = vec![
        "# Rebase merge".to_string(),
        String::new(),
        format!("Summary: {} ({} of {total} reached)", counts(rows), rows.len()),
        String::new(),
        "| # | Patch | Status | Detail |".into(),
        "|---|---|---|---|".into(),
    ];
    for r in rows {
        lines.push(format!(
            "| {} | `{}` | {} | {} |",
            r.n,
            r.patch,
            r.status,
            py::head(&r.detail, 200)
        ));
    }
    lines.join("\n") + "\n"
}

pub fn parser(prog: &str) -> Parser {
    Parser::new(
        prog,
        DESCRIPTION,
        vec![
            Opt::value("--tree").required(),
            Opt::value("--old-src").required(),
            Opt::value("--new-src").required(),
            Opt::value("--out").required(),
            Opt::append("--condition"),
        ],
    )
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let a = match parser(prog).parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let get = |name: &str| PathBuf::from(a.get(name).unwrap_or(""));
    let conditions: BTreeSet<String> = a.list("--condition").into_iter().collect();
    let rows = match run(
        &get("--tree"),
        &get("--old-src"),
        &get("--new-src"),
        &get("--out"),
        &conditions,
    ) {
        Ok(rows) => rows,
        Err(failure) => return crate::crash(&failure),
    };
    let report = py::join(a.get("--out").unwrap_or(""), "REPORT.md");
    println!("rebase merge: {} -> {report}", counts(&rows));
    match rows.last() {
        Some(last) if last.status == "conflict" || last.status == "missing" => {
            println!("stopped at {} {}: {} {}", last.n, last.patch, last.status, last.detail);
            1
        }
        _ => 0,
    }
}
