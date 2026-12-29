// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/delta.txt")]

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::sha256;

use crate::zip::{self, ZipInfo};
use crate::{py, run};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Value};

pub const DOC: &str = include_str!("doc/delta.txt");

pub const FORMAT: i128 = 1;
/// 1980-01-01, as the portable package
pub const EPOCH: i64 = 315_532_800;
/// a patch is kept when it is at most this share of the file
pub const MOST_PATCH_SHARE: f64 = 0.8;

/// A refusal, or a file or program that failed (Python's DeltaError and OSError).
#[derive(Debug, PartialEq, Eq)]
pub struct DeltaError(pub String);

impl std::fmt::Display for DeltaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(text: impl Into<String>) -> Result<T, DeltaError> {
    Err(DeltaError(text.into()))
}

/// A build version as a release names it (four numbers; Python's `^\d+(\.\d+){3}$`, whose `\d` is a decimal
/// digit of any script).
pub fn is_version(text: &str) -> bool {
    let text = text.strip_suffix('\n').unwrap_or(text);
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| thoron_common::python::digit(c).is_some()))
}

pub fn sha256_of(path: &Path) -> Result<String, DeltaError> {
    sha256::file(path)
        .map(|d| sha256::hex(&d))
        .map_err(|e| DeltaError(py::open_error(&e, path)))
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Every file below `folder`, as sorted paths with `/`. A link is refused.
pub fn files(folder: &Path) -> Result<Vec<String>, DeltaError> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(base) = stack.pop() {
        let Ok(entries) = fs::read_dir(&base) else { continue };
        let mut dirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if is_link(&path) {
                return err(format!("{} is a link", entry.file_name().to_string_lossy()));
            }
            if path.is_dir() {
                dirs.push(path);
            } else {
                out.push(crate::elf_check::relative(&path, folder));
            }
        }
        stack.extend(dirs.into_iter().rev());
    }
    out.sort();
    Ok(out)
}

pub fn version_of(names: &[String]) -> Result<String, DeltaError> {
    let mut found: Vec<String> = names
        .iter()
        .filter_map(|n| n.split_once('/').map(|(head, _)| head))
        .filter(|head| is_version(head))
        .map(String::from)
        .collect();
    found.sort();
    found.dedup();
    if found.len() != 1 {
        let shown = if found.is_empty() {
            "none".to_string()
        } else {
            py::list(&found)
        };
        return err(format!("one version folder is expected inside, found {shown}"));
    }
    Ok(found.remove(0))
}

/// Where a file of the newer folder was in the older one: the folder named after the version is matched.
pub fn older_path(path: &str, old_version: &str, new_version: &str) -> String {
    match path.split_once('/') {
        Some((head, rest)) if !rest.is_empty() && head == new_version => format!("{old_version}/{rest}"),
        _ => path.to_string(),
    }
}

/// One file of the newer folder and how the delta makes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub how: String,
    pub from_path: Option<String>,
    pub from_sha256: Option<String>,
}

impl Entry {
    fn json(&self) -> Value {
        let mut pairs = vec![
            ("path", Value::str(&self.path)),
            ("size", Value::from(self.size)),
            ("sha256", Value::str(&self.sha256)),
            ("how", Value::str(&self.how)),
        ];
        if let (Some(from), Some(sha)) = (&self.from_path, &self.from_sha256) {
            pairs.push(("from_path", Value::str(from)));
            pairs.push(("from_sha256", Value::str(sha)));
        }
        Value::map(pairs)
    }
}

/// The patch and whole files a delta stores, by entry number.
pub type Stored = Vec<(usize, PathBuf)>;

/// How a patch is made: `gen(old_file, new_file, patch_file)` answers whether it worked; an error is a program
/// that could not be run.
pub type Gen<'a> = &'a mut dyn FnMut(&Path, &Path, &Path) -> Result<bool, String>;

/// What the delta holds for each file of `new`, and the patch and whole files it stores by entry number (patches
/// are made in `scratch`).
pub fn plan(
    old: &Path,
    new: &Path,
    gen: Gen,
    scratch: &Path,
    keep_share: f64,
) -> Result<(Vec<Entry>, Stored), DeltaError> {
    let (old_names, new_names) = (files(old)?, files(new)?);
    let (old_version, new_version) = (version_of(&old_names)?, version_of(&new_names)?);
    let mut entries = Vec::new();
    let mut stored = Vec::new();
    for (n, name) in new_names.iter().enumerate() {
        let target = new.join(name);
        let size = fs::metadata(&target)
            .map_err(|e| DeltaError(py::os_error(&e, &target)))?
            .len();
        let mut entry = Entry {
            path: name.clone(),
            size,
            sha256: sha256_of(&target)?,
            how: "whole".into(),
            from_path: None,
            from_sha256: None,
        };
        let source = older_path(name, &old_version, &new_version);
        if old_names.binary_search(&source).is_ok() {
            let source_sha = sha256_of(&old.join(&source))?;
            if source_sha == entry.sha256 {
                entries.push(Entry {
                    how: "same".into(),
                    from_path: Some(source),
                    from_sha256: Some(source_sha),
                    ..entry
                });
                continue;
            }
            let patch = scratch.join(format!("{n}.zuc"));
            let made = entry.size > 0 && gen(&old.join(&source), &target, &patch).map_err(DeltaError)?;
            let small = made
                && patch.is_file()
                && fs::metadata(&patch)
                    .map(|m| m.len() as f64 <= keep_share * entry.size as f64)
                    .unwrap_or(false);
            if small {
                let kept = scratch.join(format!("patch-{n}"));
                fs::rename(&patch, &kept).map_err(|e| DeltaError(py::os_error(&e, &patch)))?;
                stored.push((n, kept));
                entry.how = "patch".into();
                entry.from_path = Some(source);
                entry.from_sha256 = Some(source_sha);
                entries.push(entry);
                continue;
            }
            let _ = fs::remove_file(&patch);
        }
        stored.push((n, target));
        entries.push(entry);
    }
    Ok((entries, stored))
}

/// delta.json: the list of files, its keys sorted, one space per level.
pub fn manifest(entries: &[Entry], old_version: &str, new_version: &str) -> Vec<u8> {
    let value = Value::map(vec![
        ("format", Value::from(FORMAT)),
        ("from", Value::str(old_version)),
        ("to", Value::str(new_version)),
        ("files", Value::List(entries.iter().map(Entry::json).collect())),
    ]);
    (pyjson::dumps(&value, pyjson::Style::default().indent(1).sort_keys(true)) + "\n").into_bytes()
}

fn entry_info(name: &str, epoch: i64) -> Result<ZipInfo, String> {
    let mut info = ZipInfo::new(name, zip::date_time(epoch))?;
    info.compress_type = zip::DEFLATED;
    info.create_system = 0;
    info.external_attr = 0x20;
    Ok(info)
}

/// The delta written at `out` (which must not be there), reproducible: sorted names, one fixed time.
pub fn write(
    out: &Path,
    entries: &[Entry],
    stored: &[(usize, PathBuf)],
    old_version: &str,
    new_version: &str,
    epoch: i64,
) -> Result<(), DeltaError> {
    let fail = |e: std::io::Error| DeltaError(py::open_error(&e, out));
    let mut z = zip::Writer::create(out, true).map_err(fail)?;
    let info = entry_info("delta.json", epoch).map_err(DeltaError)?;
    z.writestr(info, &manifest(entries, old_version, new_version))
        .map_err(fail)?;
    for (n, entry) in entries.iter().enumerate() {
        if entry.how == "patch" || entry.how == "whole" {
            let Some((_, path)) = stored.iter().find(|(k, _)| *k == n) else {
                return err(format!("KeyError: {n}"));
            };
            let info = entry_info(&format!("{}/{n}", entry.how), epoch).map_err(DeltaError)?;
            let mut source = File::open(path).map_err(|e| DeltaError(py::open_error(&e, path)))?;
            z.write_from(info, &mut source).map_err(fail)?;
        }
    }
    z.close().map(drop).map_err(fail)
}

/// A text field of a file's entry in delta.json; Python's KeyError when it is missing, an error too when it is
/// not text (a delta.json `make` did not write).
fn text_of(entry: &Value, key: &str) -> Result<String, DeltaError> {
    match entry.get(key) {
        Some(value) => match value.as_str() {
            Some(text) => Ok(text.to_string()),
            None => err(format!("delta.json: the {key} of a file is not text")),
        },
        None => err(format!("KeyError: {}", py::repr(key))),
    }
}

/// How the Zucchini tool is run: its command line, and whether it ended well (an error: it could not start).
pub type Tool<'a> = &'a mut dyn FnMut(&[String]) -> Result<i64, String>;

/// Applies `delta` to the older folder `old` into the empty folder `into` with the Zucchini tool, and gives the
/// problems: each file whose result is not, byte for byte, the newer file the delta names.
pub fn apply_with_tool(
    delta: &Path,
    old: &Path,
    into: &Path,
    zucchini: &Path,
    tool: Tool,
) -> Result<Vec<String>, DeltaError> {
    let mut problems = Vec::new();
    let mut z = zip::open(delta).map_err(|e| DeltaError(e.to_string()))?;
    let read = |z: &mut zip::Reader, name: &str| -> Result<Vec<u8>, DeltaError> {
        let info = z.getinfo(name).cloned().ok_or_else(|| {
            DeltaError(format!(
                "KeyError: \"There is no item named {} in the archive\"",
                py::repr(name)
            ))
        })?;
        z.read(&info, None).map_err(|e| DeltaError(e.to_string()))
    };
    let listing = read(&mut z, "delta.json")?;
    let data = py::decode(&listing)
        .and_then(|t| pyjson::loads(&t).map_err(|e| e.to_string()))
        .map_err(DeltaError)?;
    // Python's data["files"]: a delta.json without its list of files is an error, never nothing to check
    let files = match data.get("files") {
        Some(files) => match files.as_list() {
            Some(files) => files.to_vec(),
            None => return err("delta.json: files is not a list"),
        },
        None => return err("KeyError: 'files'"),
    };
    for (n, entry) in files.iter().enumerate() {
        let path = text_of(entry, "path")?;
        let target = into.join(&path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| DeltaError(py::os_error(&e, parent)))?;
        }
        let how = text_of(entry, "how")?;
        if how == "same" {
            let from = old.join(text_of(entry, "from_path")?);
            fs::copy(&from, &target).map_err(|e| DeltaError(py::open_error(&e, &from)))?;
        } else if how == "whole" {
            let data = read(&mut z, &format!("whole/{n}"))?;
            fs::write(&target, data).map_err(|e| DeltaError(py::open_error(&e, &target)))?;
        } else {
            let patch = into.parent().unwrap_or(into).join(format!("patch-{n}.zuc"));
            let data = read(&mut z, &format!("patch/{n}"))?;
            fs::write(&patch, data).map_err(|e| DeltaError(py::open_error(&e, &patch)))?;
            let line = vec![
                py::path_str(zucchini),
                "-apply".into(),
                py::path_str(&old.join(text_of(entry, "from_path")?)),
                py::path_str(&patch),
                py::path_str(&target),
            ];
            let code = tool(&line);
            let _ = fs::remove_file(&patch);
            let code = code.map_err(DeltaError)?;
            if code != 0 {
                problems.push(format!("{path}: the patch does not apply ({code})"));
                continue;
            }
        }
        let want = text_of(entry, "sha256")?;
        if !target.is_file() || sha256_of(&target)? != want {
            problems.push(format!("{path}: not the newer file byte for byte"));
        }
    }
    Ok(problems)
}

/// A scratch folder (Python's `tempfile.mkdtemp(prefix=..., dir=...)`: only its owner may use it).
pub fn mkdtemp(prefix: &str, dir: Option<&Path>) -> Result<PathBuf, DeltaError> {
    match thoron_common::python::try_mkdtemp(prefix, dir) {
        Ok(path) => Ok(path),
        Err((e, _)) if e.kind() == std::io::ErrorKind::AlreadyExists => err(e.to_string()),
        Err((e, path)) => err(py::os_error(&e, &path)),
    }
}

/// What `make` reports: the versions, how many files of each kind, the delta's size and the newer files' size.
#[derive(Debug, PartialEq, Eq)]
pub struct Report {
    pub from: String,
    pub to: String,
    pub files: usize,
    pub same: usize,
    pub patch: usize,
    pub whole: usize,
    pub delta_bytes: u64,
    pub new_bytes: u64,
}

/// What a delta holds, read back from the delta itself (its delta.json): what `make` reported when it wrote it.
pub fn report_of(delta: &Path) -> Result<Report, DeltaError> {
    let mut z = zip::open(delta).map_err(|e| DeltaError(e.to_string()))?;
    let Some(info) = z.getinfo("delta.json").cloned() else {
        return err("it holds no delta.json");
    };
    let listing = z.read(&info, None).map_err(|e| DeltaError(e.to_string()))?;
    let data = py::decode(&listing)
        .and_then(|t| pyjson::loads(&t).map_err(|e| e.to_string()))
        .map_err(DeltaError)?;
    let Some(files) = data.get("files").and_then(Value::as_list) else {
        return err("delta.json: no list of files");
    };
    let version = |key: &str| match data.get(key).and_then(Value::as_str) {
        Some(text) if is_version(text) => Ok(text.to_string()),
        _ => err(format!("delta.json: {key} is not a version")),
    };
    let mut report = Report {
        from: version("from")?,
        to: version("to")?,
        files: files.len(),
        same: 0,
        patch: 0,
        whole: 0,
        delta_bytes: fs::metadata(delta)
            .map_err(|e| DeltaError(py::os_error(&e, delta)))?
            .len(),
        new_bytes: 0,
    };
    for entry in files {
        match text_of(entry, "how")?.as_str() {
            "same" => report.same += 1,
            "patch" => report.patch += 1,
            "whole" => report.whole += 1,
            other => {
                return err(format!(
                    "delta.json: a file is made in a way that is not known ({other})"
                ))
            }
        }
        let size = entry.get("size").and_then(Value::as_int).unwrap_or(0);
        report.new_bytes = report.new_bytes.saturating_add(u64::try_from(size).unwrap_or(0));
    }
    Ok(report)
}

/// The Zucchini tool run for real.
pub fn real_tool(line: &[String]) -> Result<i64, String> {
    run::output(line, None).map(|done| done.returncode())
}

/// Makes the delta from `old` to `new` at `out`, checks it by applying it, and reports its size.
pub fn make(
    old: &Path,
    new: &Path,
    zucchini: &Path,
    out: &Path,
    work: Option<&Path>,
    tool: Tool,
) -> Result<Report, DeltaError> {
    if out.exists() {
        let name = out
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return err(format!("{name} is already there; a delta is never overwritten"));
    }
    let (old_version, new_version) = (version_of(&files(old)?)?, version_of(&files(new)?)?);
    if old_version == new_version {
        return err("the two folders are the same version");
    }
    let scratch = mkdtemp("delta-", work)?;
    let made = (|| {
        let mut gen = |a: &Path, b: &Path, patch: &Path| -> Result<bool, String> {
            let line = vec![
                py::path_str(zucchini),
                "-gen".into(),
                py::path_str(a),
                py::path_str(b),
                py::path_str(patch),
            ];
            tool(&line).map(|code| code == 0)
        };
        let (entries, stored) = plan(old, new, &mut gen, &scratch, MOST_PATCH_SHARE)?;
        write(out, &entries, &stored, &old_version, &new_version, EPOCH)?;
        Ok(entries)
    })();
    let _ = fs::remove_dir_all(&scratch);
    let entries = made?;
    let check = mkdtemp("delta-check-", work)?;
    let problems = apply_with_tool(out, old, &check.join(&new_version), zucchini, tool);
    let _ = fs::remove_dir_all(&check);
    let problems = problems?;
    if !problems.is_empty() {
        let _ = fs::remove_file(out);
        let shown: Vec<&str> = problems.iter().take(5).map(String::as_str).collect();
        return err(format!("the delta does not give the newer files: {}", shown.join("; ")));
    }
    let count = |how: &str| entries.iter().filter(|e| e.how == how).count();
    Ok(Report {
        from: old_version,
        to: new_version,
        files: entries.len(),
        same: count("same"),
        patch: count("patch"),
        whole: count("whole"),
        delta_bytes: fs::metadata(out).map_err(|e| DeltaError(py::os_error(&e, out)))?.len(),
        new_bytes: entries.iter().map(|e| e.size).sum(),
    })
}

const COMMANDS: &[(&str, &str)] = &[("make", "")];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let prog = "thoron-release delta";
    let parser = Parser::with_commands(prog, DOC, "cmd", COMMANDS, |_: &str| {
        vec![
            Opt::value("--old")
                .required()
                .help("the older release's version folder (or Chrome-bin)"),
            Opt::value("--new")
                .required()
                .help("the newer release's version folder (or Chrome-bin)"),
            Opt::value("--zucchini").required().help("Chromium's zucchini.exe"),
            Opt::value("--out").required(),
            Opt::value("--work").help("where the check applies the delta (default: the system's temp)"),
        ]
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let work = a.get("--work").map(PathBuf::from);
    let report = match make(
        &path("--old"),
        &path("--new"),
        &path("--zucchini"),
        &path("--out"),
        work.as_deref(),
        &mut real_tool,
    ) {
        Ok(report) => report,
        Err(e) => {
            let _ = writeln!(err, "delta: {e}");
            return 2;
        }
    };
    let share = 100.0 * report.delta_bytes as f64 / report.new_bytes.max(1) as f64;
    let _ = writeln!(
        out,
        "delta: {} -> {}: {} files ({} same, {} patched, {} whole); {} bytes, {} % of the {} bytes of the newer \
         files; applied and checked",
        report.from,
        report.to,
        report.files,
        report.same,
        report.patch,
        report.whole,
        report.delta_bytes,
        py::fixed(share, 1),
        report.new_bytes
    );
    0
}
