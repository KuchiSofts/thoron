// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A delta package applied by the updater itself, with real builds (ROADMAP P4.1).
//!
//! A program folder is made with the older build as its current version (hard links: nothing is copied, and the
//! older files are only read). Then the older version's own updater runs
//!
//! ```text
//! thoron_update --root <folder> --apply-delta <file.delta> --version <newer>
//! ```
//!
//! The version folder it makes must be, file for file and byte for byte, the newer build; `current` must name
//! the newer version and the older one before it, and the older folder must be untouched. A delta for other
//! versions, a damaged delta and an older file that was changed are refused and switch nothing.
//!
//! ```text
//! thoron-delta-apply-check --old <older version folder> --new <newer version folder>
//!     --delta <file.delta> --updater <thoron_update.exe> --work <scratch dir>
//! ```
//!
//! This is the Rust program that replaced `tools/qa/delta_apply_check.py`.

use crate::archive;
use crate::py::{self, Crash};
use crate::{crashed, stop};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Value};
use thoron_common::sha256;

pub const PROG: &str = "thoron-delta-apply-check";
pub const DOC: &str = r"A delta package applied by the updater itself, with real builds (ROADMAP P4.1).

A program folder is made with the older build as its current version (hard links: nothing is copied, and the
older files are only read). Then the older version's own updater runs

    thoron_update --root <folder> --apply-delta <file.delta> --version <newer>

The version folder it makes must be, file for file and byte for byte, the newer build; `current` must name the
newer version and the older one before it, and the older folder must be untouched. A delta for other versions, a
damaged delta and an older file that was changed are refused and switch nothing.
    thoron-delta-apply-check --old <older version folder> --new <newer version folder>
        --delta <file.delta> --updater <thoron_update.exe> --work <scratch dir>
";

fn io_crash(err: std::io::Error, path: &Path) -> Crash {
    py::ReadError::Os(py::os_error(&err, path)).crash()
}

/// Every file under `folder` by its path inside it (with `/`), and its SHA-256.
pub fn tree_hashes(folder: &Path) -> Result<BTreeMap<String, String>, Crash> {
    let mut out = BTreeMap::new();
    for file in py::files_under(folder) {
        let digest = sha256::file(&file).map_err(|e| io_crash(e, &file))?;
        out.insert(py::relative_posix(&file, folder), sha256::hex(&digest));
    }
    Ok(out)
}

/// `target` made as a copy of `source`'s folders, its files hard links to the source's.
pub fn link_tree(source: &Path, target: &Path) -> Result<(), Crash> {
    let mut stack = vec![source.to_path_buf()];
    while let Some(base) = stack.pop() {
        let out = target.join(base.strip_prefix(source).unwrap_or(Path::new("")));
        fs::create_dir_all(&out).map_err(|e| io_crash(e, &out))?;
        let entries = fs::read_dir(&base).map_err(|e| io_crash(e, &base))?;
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(path);
            } else {
                names.push(entry.file_name());
            }
        }
        for name in names {
            fs::hard_link(base.join(&name), out.join(&name)).map_err(|e| io_crash(e, &base.join(&name)))?;
        }
    }
    Ok(())
}

/// A copy of the zip file `delta` at `out`, each entry's data as `change(name, data)` gives it.
pub fn damaged(delta: &Path, out: &Path, change: impl Fn(&str, &[u8]) -> Vec<u8>) -> Result<(), Crash> {
    let data = fs::read(delta).map_err(|e| io_crash(e, delta))?;
    let mut entries = archive::entries(&data)?;
    for (info, data) in &mut entries {
        *data = change(&info.filename, data);
    }
    fs::write(out, archive::write(&entries)?).map_err(|e| io_crash(e, out))
}

fn version_text(listing: &Value, key: &str) -> Result<String, Crash> {
    match listing.get(key) {
        Some(Value::Str(text)) => Ok(text.to_string_lossy()),
        Some(other) => Err(Crash(format!(
            "TypeError: unsupported operand type(s) for /: 'WindowsPath' and '{}'",
            other.type_name()
        ))),
        None => Err(Crash(format!("KeyError: {}", py::repr(key)))),
    }
}

/// Runs the refusals, the apply and the checks in `work` (made afresh), printing a line per step; the problems.
pub fn run(
    old: &Path,
    new: &Path,
    delta: &Path,
    updater: &Path,
    work: &Path,
    out: &mut dyn Write,
) -> Result<Vec<String>, Crash> {
    if work.exists() {
        fs::remove_dir_all(work).map_err(|e| io_crash(e, work))?;
    }
    let data = fs::read(delta).map_err(|e| io_crash(e, delta))?;
    // json.loads of bytes: a byte order mark at the start is no part of the text
    let bytes = archive::read(&data, "delta.json")?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let text = py::utf8(bytes).map_err(|e| Crash(format!("UnicodeDecodeError: {e}")))?;
    let listing = pyjson::loads(text).map_err(|e| Crash(format!("{}: {e}", e.qualified_name())))?;
    let older = version_text(&listing, "from")?;
    let newer = version_text(&listing, "to")?;
    let app = work.join("Application");
    link_tree(old, &app.join(&older))?;
    let tool = work.join("thoron_update.exe");
    py::copy2(updater, &tool).map_err(|e| io_crash(e, updater))?;
    let current = app.join("current");
    py::write_text(&current, &format!("{older}\n")).map_err(|e| io_crash(e, &current))?;
    let old_before = tree_hashes(&app.join(&older))?;
    let mut problems: Vec<String> = Vec::new();

    let mut report = |problems: &mut Vec<String>, step: &str, found: Vec<String>, detail: &str| {
        let _ = writeln!(
            out,
            "{}  {step}: {detail}",
            if found.is_empty() { "PASS" } else { "FAIL" }
        );
        for f in &found {
            let _ = writeln!(out, "      {f}");
        }
        problems.extend(found);
    };
    let call = |args: Vec<String>| crate::process::run(&tool, &args, Duration::from_secs(1800));
    let root = format!("--root={}", app.display());

    // Refused first, so that the folder is still at the older version.
    let (code, text) = call(vec![
        root.clone(),
        format!("--apply-delta={}", delta.display()),
        "--version=158.0.8127.3999".into(),
    ])?;
    let mut found = if code == 13 && text.contains("wrong_version") {
        Vec::new()
    } else {
        vec![format!("another version gave {code} {}", py::repr(py::strip(&text)))]
    };
    let bad = work.join("damaged.delta");
    damaged(delta, &bad, |name, data| {
        if name.starts_with("patch/") {
            let mut changed = data[..data.len().saturating_sub(200)].to_vec();
            changed.extend_from_slice(&[0; 200]);
            changed
        } else {
            data.to_vec()
        }
    })?;
    let (code2, text2) = call(vec![
        root.clone(),
        format!("--apply-delta={}", bad.display()),
        format!("--version={newer}"),
    ])?;
    if code2 != 12 {
        found.push(format!("a damaged delta gave {code2} {}", py::repr(py::strip(&text2))));
    }
    let (_, text3) = call(vec![root.clone(), "--status".into()])?;
    let staging_left = fs::read_dir(&app)
        .map_err(|e| io_crash(e, &app))?
        .flatten()
        .any(|entry| entry.file_name().to_string_lossy().ends_with(".staging"));
    if !text3.contains(&format!("current: {older}\n")) || staging_left {
        found.push("refused: something was switched or left".to_string());
    }
    report(
        &mut problems,
        "refused",
        found,
        &format!("{} / {}", py::strip(&text), py::strip(&text2)),
    );

    let (code, text) = call(vec![
        root.clone(),
        format!("--apply-delta={}", delta.display()),
        format!("--version={newer}"),
    ])?;
    let found = if code == 0 && text.contains("done") {
        Vec::new()
    } else {
        vec![format!(
            "--apply-delta gave {code}: {}",
            py::prefix(py::strip(&text), 200)
        )]
    };
    report(&mut problems, "apply", found, &py::strip(&text).replace('\n', " | "));

    let want = tree_hashes(new)?;
    let made = if app.join(&newer).is_dir() {
        tree_hashes(&app.join(&newer))?
    } else {
        BTreeMap::new()
    };
    let mut found: Vec<String> = want
        .iter()
        .filter(|(name, hash)| made.get(*name) != Some(*hash))
        .map(|(name, _)| format!("{name}: not the newer build's file"))
        .collect();
    let extra: BTreeSet<&String> = made.keys().filter(|name| !want.contains_key(*name)).collect();
    found.extend(extra.iter().map(|name| format!("{name}: not in the newer build")));
    found.truncate(10);
    report(
        &mut problems,
        "byte for byte",
        found,
        &format!("{} files made, {} in the newer build", made.len(), want.len()),
    );

    let (_, text) = call(vec![root, "--status".into()])?;
    let mut found = if text.contains(&format!("current: {newer}\nprevious: {older}\n")) {
        Vec::new()
    } else {
        vec![format!("status: {}", py::repr(py::strip(&text)))]
    };
    if tree_hashes(&app.join(&older))? != old_before {
        found.push("the older version's folder changed".to_string());
    }
    report(&mut problems, "status", found, &py::strip(&text).replace('\n', " | "));
    py::rmtree_quiet(work);
    Ok(problems)
}

/// The program: its command line, the check, the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--old").required(),
            Opt::value("--new").required(),
            Opt::value("--delta").required(),
            Opt::value("--updater").required(),
            Opt::value("--work")
                .required()
                .help("a scratch folder; `delta-apply` is made in it"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let arg = |name: &str| py::path(a.get(name).unwrap_or_default());
    let found = run(
        &arg("old"),
        &arg("new"),
        &arg("delta"),
        &arg("updater"),
        &arg("work").join("delta-apply"),
        out,
    );
    let problems = match found {
        Ok(problems) => problems,
        Err(crash) => return crashed(crash, err),
    };
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    let _ = writeln!(out, "DELTA APPLY CHECK: {verdict}");
    u8::from(!problems.is_empty())
}
