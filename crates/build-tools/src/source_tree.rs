// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The browser's source as an overlay on one pinned upstream commit (ROADMAP P2.25): `export` writes
//! source/UPSTREAM.json, source/overlay/ and source/REMOVED.txt from a work tree, `verify` puts the overlay on the
//! pinned commit in a private index and compares the tree hash on record, `materialize` writes the build tree.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::py::{self, Failure, Result};
use crate::setup;
use thoron_common::pyargs::{self, Opt, Parser};
use thoron_common::pyjson::{self, Style, Text, Value};

pub const DESCRIPTION: &str = "\
The browser's source as an overlay on one pinned upstream commit (ROADMAP P2.25).

Thoron's changes to the browser are a patch series on top of upstream's. `main` keeps them as

    source/UPSTREAM.json   the upstream repository, the pinned commit, the Chromium version, and the
                           git tree hash of the finished build tree
    source/overlay/        every file Thoron adds or changes on top of that commit, byte for byte
    source/REMOVED.txt     the upstream files Thoron leaves out, one path per line

so the repository holds everything a release is built from without copying upstream's files into it.

    export       write those three from a work tree whose HEAD is the build tree (nothing uncommitted)
    verify       put the overlay on the pinned commit in memory and compare the tree hash on record
    materialize  verify, then write the build tree into a new, empty folder

    thoron-build source-tree export --tree <work tree> --base <upstream commit> --out source \\
        --chromium 158.0.8127.30 --repository https://github.com/<owner>/<repo>
    thoron-build source-tree verify --upstream <clone of upstream> --source source
    thoron-build source-tree materialize --upstream <clone of upstream> --source source --out <folder>

A file of ours that must not be published (it holds credentials that are not Thoron's) can be withheld:
`export --withhold <path>` leaves it out of the overlay and records only its git blob hash, so the tree
hash still verifies. `materialize` then works only where that content exists (the build machine) and
says which file is missing anywhere else.

`verify` and `materialize` need a clone that has the pinned commit. They use a private index file and
leave that clone's own index, HEAD and files alone. Files are compared and written as raw bytes: no line
ending is converted. A path that is absolute or leaves the tree is refused.
Exit status: 0 done, 1 the source does not verify or cannot be used.";

pub const OVERLAY: &str = "overlay";
pub const REMOVED: &str = "REMOVED.txt";
pub const UPSTREAM: &str = "UPSTREAM.json";

fn source_error(message: impl Into<String>) -> Failure {
    Failure::new("SourceError", message)
}

/// `git -C <repo> -c core.autocrlf=false -c core.fileMode=false <args>`; SourceError when it fails.
fn git(repo: &Path, args: &[&str], env: &[(&str, OsString)], data: Option<&[u8]>) -> Result<Vec<u8>> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(py::show(repo));
    cmd.args(["-c", "core.autocrlf=false", "-c", "core.fileMode=false"])
        .args(args);
    for (key, value) in env {
        cmd.env(key, value);
    }
    let out = py::run(cmd, data)?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(source_error(format!(
            "git {} failed: {}",
            args.iter().take(2).copied().collect::<Vec<_>>().join(" "),
            py::head(py::strip(&stderr), 300)
        )));
    }
    Ok(out.stdout)
}

fn text(repo: &Path, args: &[&str], env: &[(&str, OsString)]) -> Result<String> {
    Ok(py::strip(&String::from_utf8_lossy(&git(repo, args, env, None)?)).to_string())
}

fn utf8(data: &[u8]) -> Result<String> {
    crate::rebase_merge::decode(data)
}

/// Thoron's setup is `thoron-build setup`, written from one setup.py of upstream. A source folder that leaves
/// upstream's setup.py out is only good on a commit that carries that very file: another one means upstream changed
/// its setup, and the change is carried into crates/build-tools/src/setup.rs before the pin moves.
fn check_setup_script(repo: &Path, commit: &str, removed: &[String]) -> Result<()> {
    if !removed.iter().any(|path| path == setup::UPSTREAM_SCRIPT) {
        return Ok(());
    }
    // "<mode> blob <hash>	<path>", or nothing when the commit has no such file
    let listed = text(repo, &["ls-tree", commit, "--", setup::UPSTREAM_SCRIPT], &[])?;
    let blob = py::split(&listed).get(2).copied();
    match setup::upstream_script_problem(blob) {
        Some(problem) => Err(source_error(problem)),
        None => Ok(()),
    }
}

/// A path inside the tree, in git's form; anything else is refused.
pub fn safe(path: &str) -> Result<String> {
    let pure = py::posix_path_str(path);
    let parts: Vec<&str> = {
        let mut parts: Vec<&str> = Vec::new();
        if pure.starts_with('/') {
            parts.push("/");
        }
        parts.extend(pure.split('/').filter(|p| !p.is_empty() && *p != "."));
        parts
    };
    let refused = path.is_empty() || path != pure || pure.starts_with('/') || parts.contains(&"..");
    if refused {
        return Err(source_error(format!("not a path inside the tree: {}", py::repr(path))));
    }
    let Some(first) = parts.first() else {
        return Err(Failure::new("IndexError", "tuple index out of range"));
    };
    if first.contains(':') || path.contains('\\') {
        return Err(source_error(format!("not a path inside the tree: {}", py::repr(path))));
    }
    Ok(path.to_string())
}

/// What `export` wrote to UPSTREAM.json.
pub type Info = Value;

/// Writes the overlay, the list of removed files and UPSTREAM.json from the work tree's HEAD.
pub fn export(
    tree: &Path,
    base: &str,
    out: &Path,
    chromium: &str,
    repository: &str,
    withhold: &[String],
) -> Result<Info> {
    if !text(tree, &["status", "--porcelain"], &[])?.is_empty() {
        return Err(source_error(format!(
            "{} has uncommitted changes; commit them first, the overlay is made from HEAD",
            py::show(tree)
        )));
    }
    let commit = text(tree, &["rev-parse", "--verify", &format!("{base}^{{commit}}")], &[])?;
    let changed = utf8(&git(
        tree,
        &["diff", "--no-renames", "--name-status", "-z", &commit, "HEAD"],
        &[],
        None,
    )?)?;
    let changed: Vec<&str> = changed.split('\0').collect();
    let (mut ours, mut removed) = (Vec::new(), Vec::new());
    for pair in changed.chunks_exact(2) {
        let (status, path) = (pair[0], pair[1]);
        if status == "D" {
            removed.push(safe(path)?);
        } else {
            ours.push(safe(path)?);
        }
    }
    check_setup_script(tree, &commit, &removed)?;
    let mut modes: Vec<(String, String)> = Vec::new();
    let listing = utf8(&git(tree, &["ls-tree", "-r", "-z", "HEAD"], &[], None)?)?;
    for entry in listing.split('\0').filter(|e| !e.is_empty()) {
        let Some((meta, path)) = entry.split_once('\t') else {
            return Err(Failure::new(
                "ValueError",
                "not enough values to unpack (expected 2, got 1)",
            ));
        };
        let mode = py::split(meta).first().map(|s| s.to_string()).unwrap_or_default();
        match modes.iter_mut().find(|(p, _)| p == path) {
            Some(pair) => pair.1 = mode,
            None => modes.push((path.to_string(), mode)),
        }
    }
    let mode_of = |path: &str| -> Result<String> {
        modes
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, m)| m.clone())
            .ok_or_else(|| Failure::new("KeyError", py::repr(path)))
    };
    let mut withheld: Vec<(Text, Value)> = Vec::new();
    let mut sorted_withhold = withhold.to_vec();
    sorted_withhold.sort();
    for path in &sorted_withhold {
        if !ours.contains(path) {
            return Err(source_error(format!(
                "{path} cannot be withheld: it is not a file we add or change"
            )));
        }
        let blob = text(tree, &["rev-parse", &format!("HEAD:{path}")], &[])?;
        match withheld.iter_mut().find(|(p, _)| *p == path.as_str()) {
            Some(pair) => pair.1 = Value::from(blob),
            None => withheld.push((Text::from(path), Value::from(blob))),
        }
    }
    let is_withheld = |p: &str| withheld.iter().any(|(w, _)| *w == p);
    let overlay = out.join(OVERLAY);
    if overlay.exists() {
        // drop what is no longer ours, file by file
        let mut found = py::rglob(&overlay);
        found.sort_by(|a, b| py::path_order(&b.0, &a.0));
        for (old, is_file) in found {
            let rel = py::relative_to(&old, &overlay)
                .map(|r| py::as_posix(&r))
                .unwrap_or_default();
            if is_file && !(ours.contains(&rel) && !is_withheld(&rel)) {
                fs::remove_file(&old).map_err(|e| py::os_call_error(&e, &old))?;
            } else if old.is_dir() {
                // only when empty; a folder still in use stays
                let _ = fs::remove_dir(&old);
            }
        }
    }
    for path in &ours {
        if is_withheld(path) {
            continue; // never written: only its hash goes on record
        }
        let mode = mode_of(path)?;
        if mode != "100644" && mode != "100755" {
            return Err(source_error(format!(
                "{path}: only plain files can be in the overlay (mode {mode})"
            )));
        }
        let target = path.split('/').fold(overlay.clone(), |p, part| p.join(part));
        if let Some(parent) = target.parent() {
            py::mkdirs(parent)?;
        }
        py::write_bytes(
            &target,
            &git(tree, &["cat-file", "blob", &format!("HEAD:{path}")], &[], None)?,
        )?;
    }
    let mut removed_sorted = removed.clone();
    removed_sorted.sort();
    let listed: String = removed_sorted.iter().map(|p| format!("{p}\n")).collect();
    py::write_bytes(&out.join(REMOVED), listed.as_bytes())?;
    let mut executable = Vec::new();
    for p in &ours {
        if mode_of(p)? == "100755" {
            executable.push(p.clone());
        }
    }
    executable.sort();
    let info = Value::Map(
        vec![
            ("repository".into(), Value::str(repository)),
            ("commit".into(), Value::str(&commit)),
            ("chromium".into(), Value::str(chromium)),
            (
                "tree".into(),
                Value::from(text(tree, &["rev-parse", "HEAD^{tree}"], &[])?),
            ),
            (
                "executable".into(),
                Value::List(executable.into_iter().map(Value::from).collect()),
            ),
            ("withheld".into(), Value::Map(withheld.into())),
            ("changed".into(), Value::from(ours.len())),
            ("removed".into(), Value::from(removed.len())),
        ]
        .into(),
    );
    py::write_bytes(
        &out.join(UPSTREAM),
        (pyjson::dumps(&info, Style::default().indent(2)) + "\n").as_bytes(),
    )?;
    Ok(info)
}

/// `key in value`, as Python answers it for whatever json.loads gave.
fn contains(value: &Value, key: &str) -> Result<bool> {
    match value {
        Value::Map(pairs) => Ok(pairs.iter().any(|(k, _)| *k == key)),
        Value::List(items) => Ok(items.iter().any(|i| i.as_str() == Some(key))),
        Value::Str(s) => Ok(key.is_empty() || s.as_bytes().windows(key.len()).any(|w| w == key.as_bytes())),
        other => Err(Failure::new(
            "TypeError",
            format!("argument of type '{}' is not iterable", other.type_name()),
        )),
    }
}

fn index<'a>(value: &'a Value, key: &str) -> Result<&'a Value> {
    match value {
        Value::Map(_) => value.get(key).ok_or_else(|| Failure::new("KeyError", py::repr(key))),
        Value::List(_) => Err(Failure::new(
            "TypeError",
            "list indices must be integers or slices, not str",
        )),
        Value::Str(_) => Err(Failure::new("TypeError", "string indices must be integers, not 'str'")),
        other => Err(Failure::new(
            "TypeError",
            format!("'{}' object is not subscriptable", other.type_name()),
        )),
    }
}

/// The strings a Python `for` over the value gives (a list of strings, or the characters of a string).
fn strings(value: &Value) -> Result<Vec<String>> {
    match value {
        Value::List(items) => items
            .iter()
            .map(|i| match i {
                Value::Str(s) => Ok(s.to_string_lossy()),
                other => Err(Failure::new(
                    "TypeError",
                    format!(
                        "argument should be a str or an os.PathLike object where __fspath__ returns a str, not '{}'",
                        other.type_name()
                    ),
                )),
            })
            .collect(),
        Value::Str(s) => Ok(s.to_string_lossy().chars().map(String::from).collect()),
        Value::Map(pairs) => Ok(pairs.iter().map(|(k, _)| k.to_string_lossy()).collect()),
        other => Err(Failure::new(
            "TypeError",
            format!("'{}' object is not iterable", other.type_name()),
        )),
    }
}

/// The record, the overlay's files and the removed files of a source folder.
pub fn read(source: &Path) -> Result<(Info, Vec<String>, Vec<String>)> {
    let not_source = |failure: Failure| -> Failure {
        if failure.is_os() || failure.is_value() {
            source_error(format!("{} is not a source folder: {failure}", py::show(source)))
        } else {
            failure
        }
    };
    let mut info = py::read_text(&source.join(UPSTREAM))
        .and_then(|t| Ok(pyjson::loads(&t)?))
        .map_err(not_source)?;
    let removed_text = py::read_text(&source.join(REMOVED)).map_err(not_source)?;
    let mut removed = Vec::new();
    for line in py::splitlines(&removed_text) {
        if !py::strip(line).is_empty() {
            removed.push(safe(py::strip(line))?);
        }
    }
    let overlay = source.join(OVERLAY);
    let mut ours = Vec::new();
    for (p, is_file) in py::rglob(&overlay) {
        if is_file {
            let rel = py::relative_to(&p, &overlay)
                .map(|r| py::as_posix(&r))
                .unwrap_or_default();
            ours.push(safe(&rel)?);
        }
    }
    ours.sort();
    let record = py::show(&source.join(UPSTREAM));
    for key in ["commit", "tree", "executable"] {
        if !contains(&info, key)? {
            return Err(source_error(format!("{record} has no '{key}'")));
        }
    }
    for path in strings(index(&info, "executable")?)? {
        safe(&path)?;
    }
    if !contains(&info, "withheld")? {
        info.set("withheld", Value::Map(Default::default()));
    }
    let withheld = index(&info, "withheld")?;
    let Value::Map(pairs) = withheld else {
        return Err(Failure::new(
            "AttributeError",
            format!("'{}' object has no attribute 'items'", withheld.type_name()),
        ));
    };
    for (path, blob) in pairs {
        let path = &path.to_string_lossy();
        let hex_ok = blob_hash_ok(blob)?;
        if !hex_ok {
            return Err(source_error(format!(
                "{record}: the hash on record for {} is not a git blob hash",
                safe(path)?
            )));
        }
        if ours.contains(path) {
            return Err(source_error(format!(
                "{path} is withheld and must not be in the overlay"
            )));
        }
    }
    Ok((info, ours, removed))
}

/// `len(blob) != 40 or any(c not in "0123456789abcdef" for c in blob)`, negated, for whatever the record holds.
fn blob_hash_ok(blob: &Value) -> Result<bool> {
    const HEX: &str = "0123456789abcdef";
    let in_hex = |item: &Value| match item {
        Value::Str(s) => Ok(HEX.contains(&*s.to_string_lossy())),
        other => Err(Failure::new(
            "TypeError",
            format!(
                "'in <string>' requires string as left operand, not {}",
                other.type_name()
            ),
        )),
    };
    match blob {
        Value::Str(s) => Ok(s.len() == 40
            && s.code_points()
                .all(|c| char::from_u32(c).is_some_and(|c| HEX.contains(c)))),
        Value::List(items) => {
            if items.len() != 40 {
                return Ok(false);
            }
            for item in items {
                if !in_hex(item)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::Map(pairs) => Ok(pairs.len() == 40 && pairs.iter().all(|(k, _)| HEX.contains(&*k.to_string_lossy()))),
        other => Err(Failure::new(
            "TypeError",
            format!("object of type '{}' has no len()", other.type_name()),
        )),
    }
}

fn withheld_pairs(info: &Info) -> Vec<(String, String)> {
    info.get("withheld")
        .and_then(Value::as_map)
        .map(|pairs| pairs.iter().map(|(k, v)| (k.to_string_lossy(), v.py_str())).collect())
        .unwrap_or_default()
}

/// Puts the pinned commit plus the overlay into a private index; returns the record and the tree hash.
pub fn build_index(upstream: &Path, source: &Path, index_file: &Path) -> Result<(Info, String)> {
    let (info, ours, removed) = read(source)?;
    let env = [("GIT_INDEX_FILE", OsString::from(py::show(index_file)))];
    let commit = index(&info, "commit")?.py_str();
    if let Err(failure) = git(
        upstream,
        &["cat-file", "-e", &format!("{commit}^{{commit}}")],
        &[],
        None,
    ) {
        if !failure.is("SourceError") {
            return Err(failure);
        }
        let shown = match index(&info, "commit")? {
            Value::Str(s) => py::head(&s.to_string_lossy(), 12).to_string(),
            Value::List(items) => Value::List(items.iter().take(12).cloned().collect()).py_str(),
            other => {
                return Err(Failure::new(
                    "TypeError",
                    format!("'{}' object is not subscriptable", other.type_name()),
                ))
            }
        };
        let from = info
            .get("repository")
            .map(Value::py_str)
            .unwrap_or_else(|| "the upstream repository".into());
        return Err(source_error(format!(
            "{} does not have the pinned upstream commit {}; fetch it from {from}",
            py::show(upstream),
            shown
        )));
    }
    check_setup_script(upstream, &commit, &removed)?;
    git(upstream, &["read-tree", &commit], &env, None)?;
    for path in &removed {
        git(upstream, &["update-index", "--force-remove", "--", path], &env, None)?;
    }
    let executable = strings(index(&info, "executable")?)?;
    for path in &ours {
        let file = path.split('/').fold(source.join(OVERLAY), |p, part| p.join(part));
        let data = py::read_bytes(&file)?;
        let blob = utf8(&git(
            upstream,
            &["hash-object", "-w", "--no-filters", "--stdin"],
            &[],
            Some(&data),
        )?)?;
        let mode = if executable.contains(path) { "100755" } else { "100644" };
        git(
            upstream,
            &[
                "update-index",
                "--add",
                "--cacheinfo",
                &format!("{mode},{},{path}", py::strip(&blob)),
            ],
            &env,
            None,
        )?;
    }
    for (path, blob) in withheld_pairs(&info) {
        // known by hash only; the content may not be here
        let mode = if executable.contains(&path) { "100755" } else { "100644" };
        git(
            upstream,
            &["update-index", "--add", "--cacheinfo", &format!("{mode},{blob},{path}")],
            &env,
            None,
        )?;
    }
    let tree = text(upstream, &["write-tree", "--missing-ok"], &env)?;
    Ok((info, tree))
}

fn recorded_tree(info: &Info) -> Result<Value> {
    Ok(index(info, "tree")?.clone())
}

/// The tree hash of pinned commit + overlay, checked against the one on record.
pub fn verify(upstream: &Path, source: &Path) -> Result<String> {
    let (info, tree) = {
        let scratch = py::temp_dir("thoron-index-")?;
        build_index(upstream, source, &scratch.path().join("index"))?
    };
    let on_record = recorded_tree(&info)?;
    if on_record != Value::str(&tree) {
        return Err(source_error(format!(
            "the source does not match its record: it makes tree {tree}, {UPSTREAM} says {}",
            on_record.py_str()
        )));
    }
    Ok(tree)
}

/// Verifies, then writes the build tree into `out`, which must be new or empty.
pub fn materialize(upstream: &Path, source: &Path, out: &Path) -> Result<String> {
    if out.exists() {
        let mut entries = fs::read_dir(out).map_err(|e| py::os_call_error(&e, out))?;
        if entries.next().is_some() {
            return Err(source_error(format!(
                "{} is not empty; the build tree is only written into a new or empty folder",
                py::show(out)
            )));
        }
    }
    let scratch = py::temp_dir("thoron-index-")?;
    let index_file = scratch.path().join("index");
    let (info, tree) = build_index(upstream, source, &index_file)?;
    let on_record = recorded_tree(&info)?;
    if on_record != Value::str(&tree) {
        return Err(source_error(format!(
            "the source does not match its record: it makes tree {tree}, {UPSTREAM} says {}; nothing was written",
            on_record.py_str()
        )));
    }
    let mut pairs = withheld_pairs(&info);
    pairs.sort();
    let mut missing = Vec::new();
    for (path, blob) in pairs {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(py::show(upstream)).args(["cat-file", "-e", &blob]);
        if !py::run(cmd, None)?.status.success() {
            missing.push(path);
        }
    }
    if !missing.is_empty() {
        return Err(source_error(format!(
            "the content of {} withheld file(s) is not in {}: {}; nothing was written",
            missing.len(),
            py::show(upstream),
            missing.join(", ")
        )));
    }
    py::mkdirs(out)?;
    let work_tree = format!("--work-tree={}", py::show(out));
    let prefix = format!("--prefix={}/", py::show(out).replace('\\', "/"));
    let env = [("GIT_INDEX_FILE", OsString::from(py::show(&index_file)))];
    git(
        upstream,
        &[&work_tree, "checkout-index", "--all", "--force", &prefix],
        &env,
        None,
    )?;
    Ok(tree)
}

fn short(value: Option<&Value>) -> String {
    match value {
        Some(Value::Str(s)) => py::head(&s.to_string_lossy(), 12).to_string(),
        Some(other) => other.py_str(),
        None => String::new(),
    }
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let options = |command: &str| match command {
        "export" => vec![
            Opt::value("--tree").required(),
            Opt::value("--base")
                .required()
                .help("the upstream commit the work tree is built on"),
            Opt::value("--out").required(),
            Opt::value("--chromium").required(),
            Opt::value("--repository")
                .required()
                .help("where the upstream commit can be fetched from"),
            Opt::append("--withhold")
                .metavar("PATH")
                .help("a file of ours that is recorded by hash only and never written (repeatable)"),
        ],
        "verify" => vec![
            Opt::value("--upstream")
                .required()
                .help("a clone that has the pinned commit"),
            Opt::value("--source").required(),
        ],
        _ => vec![
            Opt::value("--upstream")
                .required()
                .help("a clone that has the pinned commit"),
            Opt::value("--source").required(),
            Opt::value("--out").required(),
        ],
    };
    let commands = ["export", "verify", "materialize"]
        .iter()
        .map(|name| pyargs::Command {
            name,
            help: None,
            parser: Parser::new(format!("{prog} {name}"), "", options(name)),
        })
        .collect();
    let parser = Parser::new(prog, DESCRIPTION, Vec::new()).commands(Some("cmd"), true, commands);
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let command = a.get("cmd").unwrap_or_default();
    let path = |name: &str| PathBuf::from(py::path_str(a.get(name).unwrap_or("")));
    let done = match command {
        "export" => export(
            &path("--tree"),
            a.get("--base").unwrap_or(""),
            &path("--out"),
            a.get("--chromium").unwrap_or(""),
            a.get("--repository").unwrap_or(""),
            &a.list("--withhold"),
        )
        .map(|info| {
            let count = |key: &str| info.get(key).map(Value::py_str).unwrap_or_default();
            let withheld = info.get("withheld").and_then(Value::as_map).map_or(0, <[_]>::len);
            format!(
                "source tree: {} files of ours ({withheld} withheld), {} removed, on upstream {}; tree {}",
                count("changed"),
                count("removed"),
                short(info.get("commit")),
                count("tree")
            )
        }),
        "verify" => {
            verify(&path("--upstream"), &path("--source")).map(|tree| format!("source tree: verified, tree {tree}"))
        }
        _ => materialize(&path("--upstream"), &path("--source"), &path("--out"))
            .map(|tree| format!("source tree: written to {}, tree {tree}", py::show(&path("--out")))),
    };
    match done {
        Ok(line) => {
            println!("{line}");
            0
        }
        Err(failure) if failure.is("SourceError") => {
            println!("source tree: {failure}");
            1
        }
        Err(failure) => crate::crash(&failure),
    }
}
