// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The release's own updater applies the release (ROADMAP P4.6), checked with the real updater program.
//!
//! In a program folder of its own (a folder per version and the file `current`, as
//! components/thoron_update/swap.h describes) the updater under test applies three versions:
//!
//! ```text
//! first     a version without an updater in it: the updater applies it itself
//! hand-off  a version with its own thoron_update.exe: the apply is handed to that one (the output says so),
//!           which puts it in place; the copy made for the hand-off is gone afterwards
//! tampered  a version whose thoron_update.exe is not the one its files name: it is never started, the apply
//!           ends with bad files (exit 12) and nothing is switched
//! status    names the second version as current and the first as the one before it
//! ```
//!
//! The "versions" are small stand-in files; only the updater is real, and nothing runs but it.
//!
//! ```text
//! thoron-updater-handoff-check --updater <out>\thoron_update.exe --work <scratch dir>
//! ```
//!
//! Exit status 0 only when every step passes. This is `thoron-updater-handoff-check`, the Rust program that replaced
//! the Python check.

use crate::py::{self, Crash};
use crate::{crashed, stop};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{dumps, Style, Value};
use thoron_common::sha256;

pub const PROG: &str = "thoron-updater-handoff-check";
pub const DOC: &str = r#"The release's own updater applies the release (ROADMAP P4.6), checked with the real updater program.

In a program folder of its own (a folder per version and the file `current`, as components/thoron_update/swap.h
describes) the updater under test applies three versions:

    first     a version without an updater in it: the updater applies it itself
    hand-off  a version with its own thoron_update.exe: the apply is handed to that one (the output says so),
              which puts it in place; the copy made for the hand-off is gone afterwards
    tampered  a version whose thoron_update.exe is not the one its files name: it is never started, the apply
              ends with bad files (exit 12) and nothing is switched
    status    names the second version as current and the first as the one before it

The "versions" are small stand-in files; only the updater is real, and nothing runs but it.
    thoron-updater-handoff-check --updater <out>\thoron_update.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const OLDER: &str = "158.0.8127.3000";
pub const NEWER: &str = "158.0.8127.3010";
pub const THIRD: &str = "158.0.8127.3020";
pub const UPDATER: &str = "thoron_update.exe";
pub const HAND_OFF_COPY: &str = "thoron_update.handoff.exe";
pub const EXIT_BAD_FILES: i64 = 12;

/// The files of a version as --files takes them: path, size and SHA-256, sorted by path.
pub fn listing(files: &BTreeMap<String, Vec<u8>>) -> Vec<Value> {
    files
        .iter()
        .map(|(name, data)| {
            crate::dict! {
                "path" => name.as_str(),
                "size" => data.len(),
                "sha256" => sha256::hex(&sha256::digest(data)),
            }
        })
        .collect()
}

/// `data` with its middle byte changed: the same length, another hash.
pub fn tampered(data: &[u8]) -> Vec<u8> {
    let mut out = data.to_vec();
    if let Some(byte) = out.get_mut(data.len() / 2) {
        *byte ^= 0xFF;
    }
    out
}

fn files(pairs: &[(&str, &[u8])]) -> BTreeMap<String, Vec<u8>> {
    pairs
        .iter()
        .map(|(name, data)| (name.to_string(), data.to_vec()))
        .collect()
}

fn io_crash(err: std::io::Error, path: &Path) -> Crash {
    py::ReadError::Os(py::os_error(&err, path)).crash()
}

fn stage(
    app: &Path,
    work: &Path,
    version: &str,
    staged: &BTreeMap<String, Vec<u8>>,
    listed: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<String>, Crash> {
    let folder = app.join(format!("{version}.staging"));
    fs::create_dir(&folder).map_err(|e| io_crash(e, &folder))?;
    for (name, data) in staged {
        let file = folder.join(name);
        fs::write(&file, data).map_err(|e| io_crash(e, &file))?;
    }
    let list = work.join(format!("{version}.files.json"));
    py::write_text(&list, &dumps(&Value::List(listing(listed)), Style::default())).map_err(|e| io_crash(e, &list))?;
    Ok(vec![
        format!("--root={}", app.display()),
        format!("--apply={}", folder.display()),
        format!("--version={version}"),
        format!("--files={}", list.display()),
    ])
}

/// Runs the three applies and the status in `work` (made afresh), printing a line per step; the problems found.
pub fn run(updater: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>, Crash> {
    if work.exists() {
        fs::remove_dir_all(work).map_err(|e| io_crash(e, work))?;
    }
    let copy = work.join("copy");
    fs::create_dir_all(&copy).map_err(|e| io_crash(e, &copy))?;
    let tool = copy.join(UPDATER);
    py::copy2(updater, &tool).map_err(|e| io_crash(e, updater))?;
    let app = work.join("Application");
    fs::create_dir(&app).map_err(|e| io_crash(e, &app))?;
    let real = fs::read(updater).map_err(|e| io_crash(e, updater))?;
    let mut problems = Vec::new();

    let mut call = |step: &str, args: Vec<String>| -> Result<(i64, String), Crash> {
        let (code, stdout) = crate::process::run(&tool, &args, Duration::from_secs(300))?;
        let shown = py::strip(&stdout).replace('\n', " | ");
        let _ = writeln!(out, "{step:<9} exit {code}: {shown}");
        Ok((code, stdout))
    };

    let browser = files(&[("thoron.exe", format!("browser {OLDER}").as_bytes())]);
    let (code, text) = call("first", stage(&app, work, OLDER, &browser, &browser)?)?;
    if code != 0 || text.contains("handed off") {
        problems.push("first: the updater did not apply a version without an updater itself".to_string());
    }

    let with_updater = files(&[("thoron.exe", format!("browser {NEWER}").as_bytes()), (UPDATER, &real)]);
    let (code, text) = call("hand-off", stage(&app, work, NEWER, &with_updater, &with_updater)?)?;
    if code != 0 || !text.contains(&format!("handed off to the updater of {NEWER}")) || !text.contains("done") {
        problems.push("hand-off: the apply was not handed to the version's own updater".to_string());
    }
    if app.join(HAND_OFF_COPY).exists() {
        problems.push("hand-off: the copy made for it is still there".to_string());
    }
    if !app.join(NEWER).join(UPDATER).is_file() {
        problems.push("hand-off: the new version has no updater".to_string());
    }

    let listed = files(&[("thoron.exe", format!("browser {THIRD}").as_bytes()), (UPDATER, &real)]);
    let mut staged = listed.clone();
    staged.insert(UPDATER.to_string(), tampered(&real));
    let (code, text) = call("tampered", stage(&app, work, THIRD, &staged, &listed)?)?;
    if code != EXIT_BAD_FILES || text.contains("handed off") {
        problems.push(format!("tampered: gave {code}, not {EXIT_BAD_FILES}, or was started"));
    }
    if app.join(HAND_OFF_COPY).exists() || app.join(format!("{THIRD}.staging")).exists() {
        problems.push("tampered: the copy or the staged folder is still there".to_string());
    }

    let (_, text) = call(
        "status",
        vec![format!("--root={}", app.display()), "--status".to_string()],
    )?;
    if !text.contains(&format!("current: {NEWER}\nprevious: {OLDER}\n")) {
        problems.push("status: the tampered version was switched to, or the others are not named".to_string());
    }
    py::rmtree_quiet(work);
    Ok(problems)
}

/// The program: its command line, the check, the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--updater")
                .required()
                .help("the thoron_update.exe to check"),
            Opt::value("--work")
                .required()
                .help("a scratch folder; a folder `handoff` is made in it"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let updater = py::path(a.get("updater").unwrap_or_default());
    let work = py::path(a.get("work").unwrap_or_default());
    if !updater.is_file() {
        let _ = writeln!(err, "updater hand-off: the updater is not there");
        return 2;
    }
    let problems = match run(&updater, &work.join("handoff"), out) {
        Ok(problems) => problems,
        Err(crash) => return crashed(crash, err),
    };
    for problem in &problems {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    let _ = writeln!(out, "UPDATER HAND-OFF CHECK: {verdict}");
    u8::from(!problems.is_empty())
}
