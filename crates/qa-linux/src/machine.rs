// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks share on Windows: their results step by step, a machine's folder, wsl.exe as root inside a test
//! machine, the Linux builds of the tools that go into it, and the lines they print.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::Command;

use thoron_common::pyjson::{Text, Value};
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::process::{self, Output};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

/// What failed, step by step, in the order the steps run (Python's dict of lists).
pub type Steps = Vec<(String, Vec<String>)>;

/// A result file's text by name ("" when it is missing): `read(name)` of the checks.
pub type Read<'a> = &'a dyn Fn(&str) -> String;

/// Every step, none failed yet.
pub fn steps(names: &[&str]) -> Steps {
    names.iter().map(|name| (name.to_string(), Vec::new())).collect()
}

/// `out[step].append(issue)`; a step that is not there yet comes last (`setdefault`).
pub fn push(steps: &mut Steps, step: &str, issue: impl Into<String>) {
    match steps.iter_mut().find(|(name, _)| name == step) {
        Some((_, issues)) => issues.push(issue.into()),
        None => steps.push((step.to_string(), vec![issue.into()])),
    }
}

/// `out[step] += issues`.
pub fn extend(steps: &mut Steps, step: &str, issues: Vec<String>) {
    match steps.iter_mut().find(|(name, _)| name == step) {
        Some((_, have)) => have.extend(issues),
        None => steps.push((step.to_string(), issues)),
    }
}

/// The issues of `step` (none when it is not there).
pub fn issues<'a>(steps: &'a Steps, step: &str) -> &'a [String] {
    steps
        .iter()
        .find(|(name, _)| name == step)
        .map(|(_, issues)| issues.as_slice())
        .unwrap_or(&[])
}

/// The steps that failed, in order.
pub fn failed(steps: &Steps) -> Vec<&str> {
    steps
        .iter()
        .filter(|(_, issues)| !issues.is_empty())
        .map(|(name, _)| name.as_str())
        .collect()
}

/// `text[-n:]`, by characters.
pub fn tail(text: &str, n: usize) -> &str {
    if n == 0 {
        return "";
    }
    match text.char_indices().rev().nth(n - 1) {
        Some((at, _)) => &text[at..],
        None => text,
    }
}

/// `text[:n]`, by characters.
pub fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((at, _)) => &text[..at],
        None => text,
    }
}

/// Python's `repr()` of a text.
pub use thoron_common::python::repr;

/// Python's `repr()` of a list of texts.
pub fn list_repr<S: AsRef<str>>(items: &[S]) -> String {
    let items: Vec<String> = items.iter().map(|s| s.as_ref().to_string()).collect();
    thoron_common::python::list(&items)
}

/// `shutil.rmtree(folder, ignore_errors=True)`, then `folder.mkdir(parents=True)`.
pub fn fresh(folder: &Path) -> Result<()> {
    files::rmtree(folder);
    make(folder)
}

/// `folder.mkdir(parents=True)`: an error when it is there already.
pub fn make(folder: &Path) -> Result<()> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(folder)?;
    Ok(())
}

/// `shutil.rmtree(folder, onexc=...)` when it is there: what the test machine left read-only is made writable
/// and removed; an error when it cannot be.
pub fn remove_writable(folder: &Path) -> Result<()> {
    if !folder.exists() {
        return Ok(());
    }
    if fs::remove_dir_all(folder).is_ok() {
        return Ok(());
    }
    writable(folder);
    fs::remove_dir_all(folder)?;
    Ok(())
}

fn writable(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        let mut permissions = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(path, permissions);
        if meta.is_dir() {
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    writable(&entry.path());
                }
            }
        }
    }
}

/// `subprocess.run(["wsl.exe", "-d", name, "-u", "root", "--", *args], capture_output=True, timeout=timeout)`.
pub fn as_root(name: &str, args: &[String], timeout: f64) -> Result<Output> {
    process::run(
        Command::new("wsl.exe")
            .args(["-d", vm::checked_name(name)?, "-u", "root", "--"])
            .args(args),
        Some(timeout),
    )
}

/// What a run printed, both streams, written to `file`.
pub fn keep(file: &Path, done: &Output) -> Result<()> {
    let mut all = done.stdout.clone();
    all.extend_from_slice(&done.stderr);
    fs::write(file, all)?;
    Ok(())
}

pub use thoron_qa::linux_package_check::linux_tools;

/// Each step as PASS or FAIL with its issues under it; how many issues there were.
pub fn print_steps(out: &mut dyn Write, steps: &Steps) -> usize {
    let mut failed = 0;
    for (step, issues) in steps {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
        failed += issues.len();
    }
    failed
}

/// The report the checks printed of their probe's results, as Python ran it (the probe writes the file, so any
/// shape can come back from a broken one):
///
/// ```text
/// notes = found.get("notes", {})
/// for step, issues in found.get("problems", {}).items():
///     print(f"{'PASS' if not issues else 'FAIL'}  {step}: {notes.get(step, '')[:width]}")
///     for issue in issues:
///         print(f"      {issue}")
///     failed += len(issues)
/// ```
///
/// The problems counted, and the notes. Err: what Python raised where it raised it (the lines before it printed).
pub fn report_steps(found: &Value, width: usize, out: &mut dyn Write) -> Result<(usize, Value)> {
    let empty = Value::Map(Default::default());
    let notes = attr_get(found, "notes")?.unwrap_or(&empty).clone();
    let problems = match attr_get(found, "problems")?.unwrap_or(&empty) {
        Value::Map(map) => map.clone(),
        other => return Err(no_attribute(other, "items")),
    };
    let mut failed = 0;
    for (step, issues) in problems.iter() {
        let note = sliced(
            attr_get(&notes, &step.to_string_lossy())?.unwrap_or(&Value::Str("".into())),
            width,
        )?;
        let verdict = if py::truthy(issues) { "FAIL" } else { "PASS" };
        let _ = writeln!(out, "{verdict}  {}: {note}", step.to_string_lossy());
        let items: Vec<Value> = match issues {
            Value::List(items) => items.clone(),
            Value::Str(text) => text
                .code_points()
                .map(|cp| Value::Str(Text::from_code_points([cp])))
                .collect(),
            Value::Map(map) => map.keys().map(|k| Value::Str(k.clone())).collect(),
            other => return Err(Error::Type(format!("'{}' object is not iterable", other.type_name()))),
        };
        for issue in &items {
            let _ = writeln!(out, "      {}", py::str(issue));
        }
        failed += items.len();
    }
    Ok((failed, notes))
}

/// `d.get(key)` of what must be a dict: AttributeError for anything else.
pub fn attr_get<'a>(value: &'a Value, key: &str) -> Result<Option<&'a Value>> {
    match value {
        Value::Map(map) => Ok(map.get(key)),
        other => Err(no_attribute(other, "get")),
    }
}

fn no_attribute(value: &Value, name: &str) -> Error {
    Error::Attribute(format!("'{}' object has no attribute '{name}'", value.type_name()))
}

/// `value[:n]` as an f-string shows it: a text's first n characters, a list's first n items (its repr); a dict is
/// a KeyError of the slice, anything else not subscriptable.
fn sliced(value: &Value, n: usize) -> Result<String> {
    match value {
        Value::Str(text) => Ok(Text::from_code_points(text.code_points().take(n)).to_string_lossy()),
        Value::List(items) => Ok(py::str(&Value::List(items.iter().take(n).cloned().collect()))),
        Value::Map(_) => Err(Error::Key(format!("slice(None, {n}, None)"))),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// The last line: `<title>: PASSED`, or FAILED with the number of problems; the exit code.
pub fn verdict(out: &mut dyn Write, title: &str, failed: usize) -> u8 {
    if failed == 0 {
        let _ = writeln!(out, "{title}: PASSED");
        0
    } else {
        let _ = writeln!(out, "{title}: FAILED ({failed} problem(s))");
        1
    }
}

/// The exit code of a check that stopped on an error, as a traceback ends: its last line on the error stream.
pub fn stopped(err: &mut dyn Write, e: &Error) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}

/// The test machines a check runs on: the ones named, or every one.
pub fn machines(named: &[String]) -> Vec<String> {
    if named.is_empty() {
        vm::MACHINES.iter().map(|m| m.to_string()).collect()
    } else {
        named.to_vec()
    }
}

/// `path.resolve()`.
pub fn resolve(path: &Path) -> std::path::PathBuf {
    thoron_common::paths::resolve(path)
}
