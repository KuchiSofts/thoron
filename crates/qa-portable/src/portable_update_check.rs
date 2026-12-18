// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_update_check.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::sha256;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::portable_check as pc;
use crate::portable_launcher_check as pl;
use crate::util;
use thoron_release::portable;

pub const PLACE: &str = "\u{dc}n\u{ef}c\u{f8}d\u{e9} update \u{41f}\u{440}\u{438}\u{43c}\u{435}\u{440} \u{4f8b} & more";
pub const OLDER: &str = "158.0.8127.3000";

/// `^\d+\.\d+\.\d+\.\d+$` (a line end before the end is let through, as `re.match` with `$` does).
fn is_version(text: &str) -> bool {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| !p.is_empty() && p.chars().all(char::is_numeric))
}

/// What the output of --apply-package must say for an update that worked.
pub fn update_problems(code: i64, text: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    if code != 0 {
        let short: String = py::strip(text).chars().take(200).collect();
        out.push(format!("update: thoron_update --apply-package gave {code}: {short}"));
    }
    for words in [
        format!("handed off to the updater of {newer}"),
        "done".into(),
        "launcher: current".into(),
    ] {
        if !text.contains(&words) {
            out.push(format!(
                "update: the output does not say {}",
                thoron_common::python::repr(&words)
            ));
        }
    }
    out
}

/// Every file below `folder` with its SHA-256, by its path inside it.
pub fn tree_hashes(folder: &Path) -> Result<Vec<(String, String)>> {
    files::tree_hashes(folder).map_err(|(e, file)| files::open_error(&e, &file))
}

/// The snapshot's profile files that are not, byte for byte, what is in the profile after a restore.
pub fn restored_problems(snapshot: &[(String, String)], profile: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (name, digest) in snapshot {
        if name.ends_with(".json") && !name.contains('/') {
            continue; // the snapshot's own record of itself
        }
        let target = profile.join(name);
        let same =
            target.is_file() && fs::read(&target).is_ok_and(|data| sha256::hex(&sha256::digest(&data)) == *digest);
        if !same {
            out.push(format!("rollback: {name} is not what the snapshot holds"));
        }
    }
    out
}

/// Unpacks the last release's portable package into `place` (ThoronPortable/ in it) and returns the version it
/// runs. Every entry stays inside `place`, as Python's extractall keeps it.
pub fn unpack_previous(package: &Path, place: &Path) -> Result<String> {
    util::extractall(package, place)?;
    let bytes = fs::read(place.join("ThoronPortable").join("Application").join("current"))?;
    let text = String::from_utf8(bytes.clone())
        .ok()
        .filter(|t| t.is_ascii())
        .ok_or_else(|| Error::Value("'ascii' codec can't decode the version file".into()))?;
    let current = py::strip(&files::universal_newlines(&text)).to_string();
    if !is_version(&current) {
        let head: String = current.chars().take(40).collect();
        return Err(Error::Value(format!(
            "the previous package names no version it runs ({})",
            thoron_common::python::repr(&head)
        )));
    }
    Ok(current)
}

/// What `thoron-release release prepare` reads (--update-check): which build was installed over which, by whose
/// updater, and the SHA-256 of the binary it updated to (ROADMAP Q.16: the release takes it only for its own).
pub fn report_text(
    problems: &[String],
    newer: &str,
    older: &str,
    binary_sha256: &str,
    previous: Option<&Path>,
) -> String {
    let previous = previous.map_or("none (the same package, one version older)".to_string(), |p| {
        p.file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned())
    });
    format!(
        "Portable update check (thoron-qa-portable portable-update-check)\nBuild: {newer}\nFrom: {older}\n{}\nPrevious package: \
         {previous}\nPORTABLE UPDATE CHECK: {}\n",
        thoron_qa::binary::line(binary_sha256),
        if problems.is_empty() { "PASSED" } else { "FAILED" }
    )
}

struct Steps<'a> {
    out: &'a mut dyn Write,
    problems: Vec<String>,
}

impl Steps<'_> {
    fn report(&mut self, step: &str, found: Vec<String>, detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let _ = writeln!(self.out, "{verdict}  {step}: {detail}");
        for f in &found {
            let _ = writeln!(self.out, "      {f}");
        }
        self.problems.extend(found);
    }
}

fn one_line(text: &str) -> String {
    py::strip(text).replace('\n', " | ")
}

fn short_repr(text: &str, n: usize) -> String {
    let short: String = py::strip(text).chars().take(n).collect();
    thoron_common::python::repr(&short)
}

fn setting_of(found: &pl::Started) -> String {
    py::str_of(found.setting.as_ref())
}

fn setting_is(found: &pl::Started, want: i64) -> bool {
    py::eq_of(found.setting.as_ref(), &thoron_common::py_json!(want))
}

/// The steps; (problems, the newer version, the older one).
pub fn run(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    previous: Option<&Path>,
    out: &mut dyn Write,
) -> Result<(Vec<String>, String, String)> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work)?;
    let mut s = Steps {
        out,
        problems: Vec::new(),
    };
    let made = portable::build(
        chrome_bin,
        &work.join("dist"),
        "win-x64-avx2",
        launcher,
        updater,
        portable::EPOCH,
        true,
    )
    .map_err(|e| Error::Os(e.0))?;
    let (newer, archive) = (made.version.clone(), made.zip.clone().unwrap_or_default());
    let _ = writeln!(
        s.out,
        "package: {} ({} bytes), Thoron {newer}",
        archive
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        fs::metadata(&archive)?.len()
    );

    let copy = work.join(PLACE).join("ThoronPortable");
    let app = copy.join("Application");
    let older = match previous {
        None => {
            // one version older, made from the same package: the updater that runs is this build's own
            files::copytree(&made.package, &copy)?;
            fs::rename(app.join(&newer), app.join(OLDER))?;
            files::write_text(&app.join("current"), &format!("{OLDER}\n"))?;
            OLDER.to_string()
        }
        Some(previous) => {
            // the last release itself: its own updater installs this build (THREAT_MODEL U14)
            let older = unpack_previous(previous, &work.join(PLACE))?;
            let _ = writeln!(
                s.out,
                "previous release: {}, Thoron {older}",
                previous
                    .file_name()
                    .map_or(String::new(), |n| n.to_string_lossy().into_owned())
            );
            if older == newer {
                return Ok((
                    vec![format!("the previous package is of {older}, this same build")],
                    newer,
                    older,
                ));
            }
            older
        }
    };

    let found = pl::one_start(&copy, Some(23))?;
    let mut problems = pl::started_problems("start", &found, &copy, &older);
    if problems.is_empty() && !setting_is(&found, pc::DEFAULT) {
        problems.push(format!("start: the setting is {}", setting_of(&found)));
    }
    s.report("start", problems, &pl::shown(&found.executable_path));

    let old_before = tree_hashes(&app.join(&older))?;
    let old_updater = app.join(&older).join("thoron_update.exe");
    let snapshots = copy.join("Snapshots");
    let root_arg = format!("--root={}", app.display());
    let (code, text) = pl::cli(
        &old_updater,
        &[
            root_arg.clone(),
            format!("--apply-package={}", archive.display()),
            format!("--version={newer}"),
            format!("--snapshot-profile={}", copy.join("User Data").display()),
            format!("--snapshots={}", snapshots.display()),
        ],
    )?;
    s.report("update", update_problems(code, &text, &newer), &one_line(&text));

    let found = pl::one_start(&copy, Some(37))?;
    let mut problems = pl::started_problems("again", &found, &copy, &newer);
    if !setting_is(&found, 23) {
        problems.push(format!("again: the setting is {}, not 23", setting_of(&found)));
    }
    s.report("again", problems, &pl::shown(&found.executable_path));

    let tool = app.join(&newer).join("thoron_update.exe");
    let (code, text) = pl::cli(&tool, &[root_arg.clone(), "--status".into()])?;
    let problems = if code == 0 {
        pl::status_problems(&text, &newer, &older)
    } else {
        vec![format!("status gave {code}")]
    };
    s.report("status", problems, &one_line(&text));

    // A version the package does not have, and a file that is not a package, switch nothing.
    let (code, text) = pl::cli(
        &tool,
        &[
            root_arg.clone(),
            format!("--apply-package={}", archive.display()),
            "--version=158.0.8127.3999".into(),
        ],
    )?;
    let bad = work.join("not-a-package.zip");
    fs::write(&bad, b"not a zip")?;
    let (code2, text2) = pl::cli(
        &tool,
        &[
            root_arg.clone(),
            format!("--apply-package={}", bad.display()),
            "--version=158.0.8127.3999".into(),
        ],
    )?;
    let (_, text3) = pl::cli(&tool, &[root_arg.clone(), "--status".into()])?;
    let mut found = Vec::new();
    if code != 12 || !text.contains("no_such_version") {
        found.push(format!(
            "refused: a version the package lacks gave {code} {}",
            thoron_common::python::repr(py::strip(&text))
        ));
    }
    if code2 != 12 || !text2.contains("not_a_package") {
        found.push(format!(
            "refused: a file that is not a package gave {code2} {}",
            thoron_common::python::repr(py::strip(&text2))
        ));
    }
    if !pl::status_problems(&text3, &newer, &older).is_empty() {
        found.push("refused: something was switched".into());
    }
    if util::iterdir(&app)?.iter().any(|n| n.ends_with(".staging")) {
        found.push("refused: a staging folder was left".into());
    }
    s.report(
        "refused",
        found,
        &format!("{} / {}", py::strip(&text), py::strip(&text2)),
    );

    let restore = vec![
        root_arg.clone(),
        "--rollback".to_string(),
        format!("--restore-profile={}", copy.join("User Data").display()),
        format!("--snapshots={}", snapshots.display()),
    ];
    let (code, text) = pl::cli(&tool, &restore)?;
    let mut found = if code == 16 && text.contains("--confirm") && text.contains("is lost") {
        Vec::new()
    } else {
        vec![format!(
            "rollback: without --confirm it gave {code} {}",
            short_repr(&text, 160)
        )]
    };
    let (_, text_s) = pl::cli(&tool, &[root_arg.clone(), "--status".into()])?;
    found.extend(pl::status_problems(&text_s, &newer, &older));
    let snapshot = snapshots.join(format!("before-{newer}"));
    let held = if snapshot.is_dir() {
        tree_hashes(&snapshot)?
    } else {
        Vec::new()
    };
    if held.is_empty() {
        found.push("rollback: the update took no snapshot".into());
    }
    let mut confirmed = restore.clone();
    confirmed.push("--confirm".into());
    let (code, text) = pl::cli(&tool, &confirmed)?;
    if code != 0 || !text.contains("profile: put back") {
        found.push(format!("rollback: --confirm gave {code} {}", short_repr(&text, 160)));
    }
    found.extend(restored_problems(&held, &copy.join("User Data")));
    if tree_hashes(&app.join(&older))? != old_before {
        found.push(format!(
            "rollback: the folder of {older} is not what it was before the update"
        ));
    }
    let after = pl::one_start(&copy, None)?;
    found.extend(pl::started_problems("rollback", &after, &copy, &older));
    if !setting_is(&after, 23) {
        found.push(format!(
            "rollback: the setting is {}, not 23 from before the update",
            setting_of(&after)
        ));
    }
    s.report(
        "rollback",
        found,
        &format!(
            "{} files of the snapshot; {}",
            held.len(),
            pl::shown(&after.executable_path)
        ),
    );
    Ok((s.problems, newer, older))
}

pub const PROG: &str = "thoron-qa-portable portable-update-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `portable-update` is made in it"),
        Opt::new("--previous", Kind::Text)
            .help("the last release's portable package (.zip): its own updater installs this build (THREAT_MODEL U14)"),
        Opt::new("--report", Kind::Text).help(
            "write the result for thoron-release release prepare --update-check, with the SHA-256 of the chrome.dll it \
             updated to (binary_sha256)",
        ),
    ];
    let a = match crate::parse(PROG, crate::texts::PORTABLE_UPDATE_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let previous = a.get("--previous").map(PathBuf::from);
    let ran = run(
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work").join("portable-update"),
        previous.as_deref(),
        out,
    );
    let (problems, newer, older) = match ran {
        Ok(found) => found,
        Err(e) => return crate::crashed(&e, err),
    };
    if let Some(report) = a.get("--report") {
        // the binary it updated to, the one being released (ROADMAP Q.16)
        let binary = thoron_qa::binary::binary_sha256_on(&path("--chrome-bin").join("thoron.exe"), true, Some(&newer));
        let text = report_text(&problems, &newer, &older, &binary, previous.as_deref());
        if let Err(e) = fs::write(report, text) {
            return crate::crashed(&e.into(), err);
        }
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE UPDATE CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE UPDATE CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
