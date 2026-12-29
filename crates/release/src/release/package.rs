// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What `prepare` writes: the release folder with the installer, the portable package, ThoronSetup.exe, the
//! deltas, the build record, the licence bundle and SHA256SUMS, the symbols beside it, and the signatures.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::zip::{self, ZipInfo};
use crate::{apt_repo, authenticode, delta, portable, portable_linux};

/// The installer the build wrote into `out`, or None for a platform that has none. A folder with no installer, or
/// with several (a stale one from another configuration), is an error: never a guess.
pub fn built_installer(out: &Path, platform: &str) -> Result<Option<PathBuf>, Error> {
    let Some((_, patterns)) = INSTALLERS.iter().find(|(p, _)| *p == platform) else {
        return Ok(None);
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for pattern in patterns.iter() {
        for path in glob(out, pattern) {
            if path.is_file() && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    sort_paths(&mut found);
    if found.is_empty() {
        let target = if platform == "win" {
            "mini_installer"
        } else {
            "chrome/installer/linux:stable_deb"
        };
        return refuse(format!(
            "{} holds no installer ({}); build {target} first",
            shown(out),
            patterns.join(" or ")
        ));
    }
    if found.len() > 1 {
        let names: Vec<String> = found.iter().map(|p| name_of(p)).collect();
        return refuse(format!(
            "{} holds more than one installer ({}); remove the ones another configuration left",
            shown(out),
            names.join(", ")
        ));
    }
    Ok(found.pop())
}

/// Where prepare keeps a release's symbols: beside the release folder, never in it, because every file of the
/// release folder is uploaded (docs/qa/CRASH_TRIAGE.md, sections 7 and 8).
pub fn symbols_folder(dist: &Path) -> PathBuf {
    dist.with_file_name(format!("{}{SYMBOLS_SUFFIX}", name_of(dist)))
}

fn every_name(folder: &Path, into: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(py_suffix(&name).to_lowercase().as_str(), ".exe" | ".dll") {
            into.push(name.to_lowercase());
        }
        if entry.path().is_dir() {
            every_name(&entry.path(), into);
        }
    }
}

/// Copies the symbols (`<program>.pdb`) the build wrote for every program the release ships into
/// symbols_folder(dist)/<variant>/, with the release's build record and a SHA256SUMS of them, so that a crash in
/// this release can be read by function names later. Returns that folder, or None when the build wrote no symbols
/// for them. A crash read without them is named after the nearest of the few functions a program exports, which
/// says nothing (upstream #1230).
pub fn keep_symbols(
    out: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    chrome_bin: Option<&Path>,
    programs: &[String],
) -> Result<Option<PathBuf>, Error> {
    let mut names: Vec<String> = programs.iter().map(|n| n.to_lowercase()).collect();
    if let Some(chrome_bin) = chrome_bin {
        every_name(chrome_bin, &mut names);
    }
    let found: Vec<PathBuf> = glob(out, "*.pdb")
        .into_iter()
        .filter(|p| {
            let name = name_of(p);
            p.is_file() && names.contains(&name[..name.len() - 4].to_lowercase())
        })
        .collect();
    if found.is_empty() {
        return Ok(None);
    }
    let target = symbols_folder(dist).join(variant);
    if not_empty(&target)? {
        return refuse(format!(
            "{} is not empty; kept symbols are never overwritten",
            shown(&target)
        ));
    }
    make_dirs(&target)?;
    let mut kept = Vec::new();
    for path in &found {
        copy2(path, &target.join(name_of(path)))?;
        kept.push(target.join(name_of(path)));
    }
    let info = dist.join(format!("BUILDINFO-{version}-{variant}.json"));
    if info.is_file() {
        copy2(&info, &target.join(name_of(&info)))?;
        kept.push(target.join(name_of(&info)));
    }
    sort_paths(&mut kept);
    write_lf(&target.join("SHA256SUMS"), &sums_of(&kept)?)?;
    Ok(Some(target))
}

/// SHA256SUMS of files: `<sha256>  <name>` a line.
pub fn sums_of(files: &[PathBuf]) -> Result<String, Error> {
    let mut out = String::new();
    for path in files {
        out.push_str(&format!("{}  {}\n", sha256_file(path)?, name_of(path)));
    }
    Ok(out)
}

/// The release banner (ROADMAP B.4) at the commit the release was built from (a draft has no tag yet), for the
/// top of its notes.
pub fn release_banner_url(gh_repo: &str, commit: &str) -> String {
    format!("https://raw.githubusercontent.com/{gh_repo}/{commit}/{RELEASE_BANNER}")
}

/// The Q.9 before-and-after performance report at the commit the release was built from, on GitHub.
pub fn perf_report_url(gh_repo: &str, commit: &str, rel_path: &str) -> String {
    format!("https://github.com/{gh_repo}/blob/{commit}/{rel_path}")
}

pub fn installer_name(version: &str, variant: &str) -> String {
    if variant.starts_with("linux-") {
        format!("thoron-{version}-{variant}.deb")
    } else {
        format!("thoron-{version}-{variant}-installer.exe")
    }
}

pub fn portable_name(version: &str, variant: &str) -> String {
    if variant.starts_with("linux-") {
        format!("thoron-{version}-{variant}-portable.tar.xz") // as thoron-release portable-linux names it
    } else {
        format!("thoron-{version}-{variant}-portable.zip") // as thoron-release portable names it
    }
}

pub fn licence_bundle_name(version: &str) -> String {
    format!("thoron-{version}-licenses.zip")
}

pub fn delta_name(old_version: &str, version: &str, variant: &str) -> String {
    format!("thoron-{old_version}-to-{version}-{variant}-portable.delta")
}

pub fn installed_delta_name(old_version: &str, version: &str, variant: &str) -> String {
    format!("thoron-{old_version}-to-{version}-{variant}-installed.delta")
}

// --- the licence bundle (ROADMAP L.2) ----------------------------------------------------------------------------

/// The licence bundle as a .zip that must not exist yet. The same texts give the same bytes, as for the portable
/// package: sorted names, one fixed time, no host details.
pub fn write_licence_bundle(path: &Path, texts: &[(String, Vec<u8>)]) -> Result<PathBuf, Error> {
    let fail = |e: std::io::Error| open_error(&e, path);
    let mut sorted: Vec<&(String, Vec<u8>)> = texts.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut z = zip::Writer::create(path, true).map_err(fail)?;
    for (name, data) in sorted {
        let mut info = ZipInfo::new(&format!("{LICENCE_FOLDER}/{name}"), zip::date_time(portable::EPOCH))
            .map_err(Error::Release)?;
        info.compress_type = zip::DEFLATED;
        info.create_system = 0;
        info.external_attr = 0x20;
        z.writestr(info, data).map_err(fail)?;
    }
    z.close().map_err(fail)?;
    Ok(path.to_path_buf())
}

/// Why a release folder does not carry the text of the GPL in a licence bundle.
pub fn licence_bundle_problems(dist: &Path) -> Vec<String> {
    let bundles = glob(dist, &licence_bundle_name("*"));
    if bundles.is_empty() {
        return vec![format!(
            "no licence bundle ({}) in the folder; prepare writes it",
            licence_bundle_name("<version>")
        )];
    }
    let mut out = Vec::new();
    let inside = format!("{LICENCE_FOLDER}/{GPL_NAME}");
    for path in bundles {
        let read = zip::open(&path).ok().and_then(|mut z| {
            let info = z.getinfo(&inside)?.clone();
            z.read(&info, None).ok()
        });
        match read {
            None => out.push(format!("{} holds no {inside}", name_of(&path))),
            Some(data) => out.extend(
                gpl_problems(&String::from_utf8_lossy(&data))
                    .into_iter()
                    .map(|p| format!("{GPL_NAME} in {} is {p}", name_of(&path))),
            ),
        }
    }
    out
}

/// Why the draft's tag would not be the source tag of what a release folder holds.
pub fn source_tag_problems(dist: &Path, tag: &str) -> Vec<String> {
    let records = glob(dist, "BUILDINFO-*.json");
    if records.is_empty() {
        return vec!["no build record (BUILDINFO-*.json) in the folder names the source of the release".into()];
    }
    let mut out = Vec::new();
    let mut commits: Vec<String> = Vec::new();
    for path in &records {
        let info = match read_buildinfo(path) {
            Ok(info) => info,
            Err(error) => {
                out.push(error.text());
                continue;
            }
        };
        if info.get("source_tag").and_then(Value::as_str) != Some(tag) {
            out.push(format!(
                "{} names the source tag {}, and the draft would be tagged {tag}",
                name_of(path),
                py_str(info.get("source_tag"))
            ));
        }
        match info
            .get("thoron_commit")
            .and_then(Value::as_str)
            .filter(|c| is_commit(c))
        {
            Some(commit) => {
                if !commits.iter().any(|c| c == commit) {
                    commits.push(commit.to_string());
                }
            }
            None => out.push(format!(
                "{} names no commit (thoron_commit) for the tag to stand on",
                name_of(path)
            )),
        }
    }
    if commits.len() > 1 {
        out.push("the build records name different commits; one tag cannot be the source of them all".into());
    }
    out
}

/// The commit the draft's tag is put on: the one the build records of the folder name.
pub fn release_commit(dist: &Path) -> Result<String, Error> {
    let mut commits: Vec<Value> = Vec::new();
    for path in glob(dist, "BUILDINFO-*.json") {
        let commit = read_buildinfo(&path)?
            .get("thoron_commit")
            .cloned()
            .unwrap_or(Value::Null);
        if !commits.contains(&commit) {
            commits.push(commit);
        }
    }
    let commit = if commits.len() == 1 { commits.pop() } else { None };
    match &commit {
        Some(Value::Str(commit)) if commit.as_str().is_some_and(is_commit) => Ok(commit.to_string_lossy()),
        _ => refuse(format!(
            "the build record in {} names no one commit for the tag to stand on; nothing is published without it",
            shown(dist)
        )),
    }
}

// --- the portable packages (ROADMAP P2.8, P2.9) ------------------------------------------------------------------

/// The portable .zip of the release, made by the portable tool in the release folder. The folder it is zipped
/// from, which that call has just made, is taken away again: a release folder holds files only.
pub fn add_portable(
    chrome_bin: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    launcher: &Path,
    updater: &Path,
    hooks: &Hooks,
) -> Result<PathBuf, Error> {
    let made = (hooks.build_portable)(chrome_bin, dist, variant, launcher, updater)
        .map_err(|e| Error::Release(format!("portable package: {}", e.0)))?;
    rmtree(&made.package)?;
    let zip = made.zip.unwrap_or_default();
    if name_of(&zip) != portable_name(version, variant) {
        return refuse(format!(
            "portable package: {} is not the package of build {version}",
            name_of(&zip)
        ));
    }
    Ok(zip)
}

/// `shutil.move(source, target)` of a file.
fn move_file(source: &Path, target: &Path) -> Result<(), Error> {
    if fs::rename(source, target).is_ok() {
        return Ok(());
    }
    copy2(source, target)?;
    fs::remove_file(source).map_err(|e| os_error(&e, source))
}

/// The Linux portable package, made from the release's own .deb by the Linux portable tool, the build's updater
/// beside the program (ROADMAP P2.9, P3.12), and the same version folder as the .zip the browser's updater takes
/// (P3.23). The .deb must be of the release's version.
pub fn add_linux_portable(
    deb: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    updater: &Path,
) -> Result<Vec<PathBuf>, Error> {
    let (found, _) = portable_linux::read_deb(deb).map_err(|e| Error::Release(e.0))?;
    if found != version {
        return refuse(format!("{} is version {found}, the release {version}", name_of(deb)));
    }
    if !updater.is_file() {
        return refuse(format!(
            "no updater at {}; build components/thoron_update:thoron_update_cli",
            shown(updater)
        ));
    }
    let scratch = delta::mkdtemp("linux-portable-", Some(&parent_of(dist))).map_err(|e| Error::Release(e.0))?;
    let target = dist.join(portable_name(version, variant));
    let made = portable_linux::build(deb, &scratch, variant, portable_linux::EPOCH, Some(updater))
        .map_err(|e| Error::Release(e.0))
        .and_then(|made| move_file(&made, &target));
    let _ = fs::remove_dir_all(&scratch);
    made?;
    let update = portable_linux::update_zip(&target, dist).map_err(|e| Error::Release(e.0))?;
    Ok(vec![target, update])
}

// --- the deltas (ROADMAP P4.1) -----------------------------------------------------------------------------------

/// What a delta holds and its size, as the notes and prepare's lines say it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeltaReport {
    pub from: String,
    pub delta_bytes: u64,
    pub same: usize,
    pub patch: usize,
    pub whole: usize,
    /// An installed copy's delta (beside the installer), not the portable package's.
    pub installed: bool,
}

impl DeltaReport {
    fn of(report: &delta::Report, installed: bool) -> DeltaReport {
        DeltaReport {
            from: report.from.clone(),
            delta_bytes: report.delta_bytes,
            same: report.same,
            patch: report.patch,
            whole: report.whole,
            installed,
        }
    }
}

/// An installed copy's files as an installed delta is made from and to (P4.1): the browser folder, with the
/// release's setup.exe at <version>/Installer/setup.exe, where an installed copy keeps it. Chromium's setup no
/// longer applies patches itself, so Thoron's updater makes the newer files and the newer setup installs them.
pub fn installed_folder(chrome_bin: &Path, setup_exe: &Path, version: &str, into: &Path) -> Result<PathBuf, Error> {
    let target = into.join(CHROME_BIN);
    copytree(chrome_bin, &target)?;
    make_dirs(&target.join(version).join("Installer"))?;
    copy2(setup_exe, &target.join(version).join("Installer").join("setup.exe"))?;
    Ok(target)
}

/// What runs 7-Zip to take setup.exe out of an installer (`subprocess.run(..., check=True)`).
pub type SevenZip<'a> = &'a mut dyn FnMut(&[String]) -> Result<(), Error>;

/// 7-Zip run for real, its output kept from the screen.
pub fn real_seven_zip(command: &[String]) -> Result<(), Error> {
    let done = run::output(command, None).map_err(|text| os_text(text, None))?;
    if !done.ok() {
        return refuse(run::called_process_error(command, done.returncode()));
    }
    Ok(())
}

fn is_plain_version(text: &str) -> bool {
    !text.ends_with('\n') && delta::is_version(text)
}

/// An older release's installed files, from its folder as it was published: the version folder of its portable
/// package (the browser folder, without the package's own updater) and the setup.exe its installer holds. Its
/// version and the folder.
pub fn older_installed(
    release: &Path,
    variant: &str,
    sevenzip: &str,
    into: &Path,
    run: SevenZip,
) -> Result<(String, PathBuf), Error> {
    let zips = glob(release, &format!("thoron-*-{variant}-portable.zip"));
    let exes = glob(release, &format!("thoron-*-{variant}-installer.exe"));
    if zips.len() != 1 || exes.len() != 1 {
        return refuse(format!(
            "{} must hold one portable package and one installer of {variant}",
            name_of(release)
        ));
    }
    let zip_name = name_of(&zips[0]);
    let tail = format!("-{variant}-portable.zip");
    let old_version = zip_name
        .get("thoron-".len()..zip_name.len().saturating_sub(tail.len()))
        .unwrap_or("")
        .to_string();
    if !is_plain_version(&old_version) || name_of(&exes[0]) != installer_name(&old_version, variant) {
        return refuse(format!(
            "{}: the portable package and the installer are not of one version",
            name_of(release)
        ));
    }
    let chrome = thoron_common::paths::resolve(&into.join(CHROME_BIN));
    let prefix = format!("ThoronPortable/Application/{old_version}/");
    let mut z = zip::open(&zips[0]).map_err(|e| zip_error(e, &zips[0]))?;
    let infos = z.infos.clone();
    for info in infos {
        if info.is_dir() || !info.filename.starts_with(&prefix) {
            continue;
        }
        let name = &info.filename[prefix.len()..];
        if name == portable::UPDATER {
            continue; // the package's own updater; an installed copy has none
        }
        let target = thoron_common::paths::resolve(&chrome.join(name));
        let (inner, outer) = (path_key(&target), path_key(&chrome));
        if inner.len() <= outer.len() || !inner.starts_with(&outer) {
            return refuse(format!(
                "{} has a path that leaves its folder: {}",
                name_of(&zips[0]),
                info.filename
            ));
        }
        make_dirs(&parent_of(&target))?;
        let data = z.read(&info, None).map_err(|e| zip_error(e, &zips[0]))?;
        fs::write(&target, data).map_err(|e| open_error(&e, &target))?;
    }
    let setup_dir = chrome.join(&old_version).join("Installer");
    make_dirs(&setup_dir)?;
    run(&[
        sevenzip.to_string(),
        "e".into(),
        "-y".into(),
        format!("-o{}", shown(&setup_dir)),
        shown(&exes[0]),
        "setup.exe".into(),
    ])?;
    if !setup_dir.join("setup.exe").is_file() {
        return refuse(format!("{} holds no setup.exe", name_of(&exes[0])));
    }
    Ok((old_version, chrome))
}

/// The release's .deb that apt_repo cannot rename, as the Python script met it: its AptError was caught nowhere
/// (a traceback); the ValueErrors under it (ElfError, a decoding) went up to main.
fn apt_error(error: apt_repo::AptError) -> Error {
    match error {
        apt_repo::AptError::Apt(text) => Error::Crash(format!("tools.release.apt_repo.AptError: {text}")),
        // the Python script's main caught OSError and ValueError; anything else stopped it with a traceback
        other if other.is_value_error() || other.is_os_error() => Error::Release(other.to_string()),
        other => Error::Crash(other.traceback_line()),
    }
}

/// A .zip that cannot be read, as the Python script met it: an OSError went up to main; zipfile's own errors
/// (BadZipFile, zlib.error, EOFError, NotImplementedError, RuntimeError) were caught nowhere and stopped it with a
/// traceback.
fn zip_error(error: zip::ZipError, path: &Path) -> Error {
    match error {
        zip::ZipError::Os(text) => os_text(text, Some(path)),
        zip::ZipError::Bad(text) => Error::Crash(format!("zipfile.BadZipFile: {text}")),
        zip::ZipError::Zlib(text) => Error::Crash(format!("zlib.error: {text}")),
        zip::ZipError::Eof => Error::Crash("EOFError".into()),
        zip::ZipError::Other(text) if text.starts_with("File ") => Error::Crash(format!("RuntimeError: {text}")),
        zip::ZipError::Other(text) => Error::Crash(format!("NotImplementedError: {text}")),
    }
}

/// The installed copies' deltas (P4.1) from each older release, as published, to this one: made from the older
/// installed files and this build's, its setup.exe included, applied once and checked before kept.
#[allow(clippy::too_many_arguments)]
pub fn add_installed_deltas(
    chrome_bin: &Path,
    setup_exe: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    releases: &[PathBuf],
    zucchini: &Path,
    sevenzip: &str,
    work: &Path,
    run: SevenZip,
) -> Result<(Vec<PathBuf>, Vec<DeltaReport>), Error> {
    if releases.len() > MOST_DELTAS {
        return refuse(format!(
            "at most {MOST_DELTAS} installed deltas (--installed-delta-from), not {}",
            releases.len()
        ));
    }
    let (mut made, mut reports) = (Vec::new(), Vec::new());
    if releases.is_empty() {
        return Ok((made, reports));
    }
    let new = installed_folder(chrome_bin, setup_exe, version, &work.join("new"))?;
    for (i, release) in releases.iter().enumerate() {
        let (old_version, old) = older_installed(release, variant, sevenzip, &work.join(format!("old-{i}")), run)?;
        let target = dist.join(installed_delta_name(&old_version, version, variant));
        let mut tool = delta::real_tool;
        let report = delta::make(&old, &new, zucchini, &target, None, &mut tool)
            .map_err(|e| Error::Release(format!("installed delta from {}: {}", name_of(release), e.0)))?;
        reports.push(DeltaReport::of(&report, true));
        made.push(target);
    }
    Ok((made, reports))
}

/// The delta packages from each older release's browser folder to this one, each applied once and checked before
/// it is kept, with what each holds and its size.
pub fn add_deltas(
    chrome_bin: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    olds: &[PathBuf],
    zucchini: &Path,
) -> Result<(Vec<PathBuf>, Vec<DeltaReport>), Error> {
    if olds.len() > MOST_DELTAS {
        return refuse(format!(
            "at most {MOST_DELTAS} deltas (--delta-from), not {}",
            olds.len()
        ));
    }
    let (mut made, mut reports) = (Vec::new(), Vec::new());
    for old in olds {
        let done = (|| -> Result<(PathBuf, delta::Report), delta::DeltaError> {
            let old_version = delta::version_of(&delta::files(old)?)?;
            let target = dist.join(delta_name(&old_version, version, variant));
            let mut tool = delta::real_tool;
            let report = delta::make(old, chrome_bin, zucchini, &target, None, &mut tool)?;
            Ok((target, report))
        })();
        let (target, report) = done.map_err(|e| Error::Release(format!("delta from {}: {}", name_of(old), e.0)))?;
        reports.push(DeltaReport::of(&report, false));
        made.push(target);
    }
    Ok((made, reports))
}

/// The head of the notes' section on what an update downloads.
pub const UPDATE_SIZES_HEAD: &str = "## Update sizes";

/// The deltas of the release folder `dist` as `prepare` reported them when it made them, read back from the delta
/// packages themselves: each lists its files and how it makes them.
pub fn folder_delta_reports(dist: &Path, version: &str, variant: &str) -> Result<Vec<DeltaReport>, Error> {
    let mut reports = Vec::new();
    for (kind, installed) in [("portable", false), ("installed", true)] {
        for path in glob(dist, &format!("thoron-*-to-{version}-{variant}-{kind}.delta")) {
            let report = delta::report_of(&path).map_err(|e| Error::Release(format!("{}: {}", name_of(&path), e.0)))?;
            reports.push(DeltaReport::of(&report, installed));
        }
    }
    Ok(reports)
}

/// The notes' section on what an update of the release folder `dist` downloads: the sizes of its own packages and
/// of its deltas (`reports`). Nothing without a delta, or without a package a delta is measured against.
pub fn folder_update_sizes(dist: &Path, version: &str, variant: &str, reports: &[DeltaReport]) -> String {
    let portable_zip = dist.join(portable_name(version, variant));
    let installer_file = dist.join(installer_name(version, variant));
    if reports.is_empty() || !(portable_zip.is_file() || installer_file.is_file()) {
        return String::new();
    }
    let size = |p: &Path| {
        if p.is_file() {
            fs::metadata(p).map(|m| m.len()).unwrap_or(0)
        } else {
            0
        }
    };
    update_sizes(reports, size(&portable_zip), size(&installer_file))
}

/// The notes' section on what an update downloads: the full package and each delta (P4.1); an installed copy's
/// deltas beside the installer.
pub fn update_sizes(reports: &[DeltaReport], full_bytes: u64, installer_bytes: u64) -> String {
    if reports.is_empty() {
        return String::new();
    }
    let mib = 1024.0 * 1024.0;
    let one = |x: f64| py::fixed(x, 1);
    let descending = |installed: bool| {
        let mut chosen: Vec<&DeltaReport> = reports.iter().filter(|r| r.installed == installed).collect();
        chosen.sort_by(|a, b| b.from.cmp(&a.from));
        chosen
    };
    let (portable_reports, installed_reports) = (descending(false), descending(true));
    let mut lines: Vec<String> = vec![String::new(), UPDATE_SIZES_HEAD.into(), String::new()];
    if !installed_reports.is_empty() && installer_bytes > 0 {
        lines.push(format!("- The installer: {} MiB.", one(installer_bytes as f64 / mib)));
        for r in &installed_reports {
            lines.push(format!(
                "- An installed copy from {}: {} MiB, {} % of the installer ({} files the same, {} patched, {} whole).",
                r.from,
                one(r.delta_bytes as f64 / mib),
                one(100.0 * r.delta_bytes as f64 / installer_bytes.max(1) as f64),
                r.same,
                r.patch,
                r.whole
            ));
        }
    }
    if !portable_reports.is_empty() {
        lines.push(format!(
            "- The whole portable package: {} MiB.",
            one(full_bytes as f64 / mib)
        ));
    }
    for r in &portable_reports {
        lines.push(format!(
            "- From {}: {} MiB, {} % of the whole package ({} files the same, {} patched, {} whole).",
            r.from,
            one(r.delta_bytes as f64 / mib),
            one(100.0 * r.delta_bytes as f64 / full_bytes.max(1) as f64),
            r.same,
            r.patch,
            r.whole
        ));
    }
    lines.join("\n") + "\n"
}

// --- Authenticode (ROADMAP S.8) ----------------------------------------------------------------------------------

/// What signs files with Authenticode, or stops the release.
pub type Signer<'a> = Box<dyn FnMut(&[PathBuf]) -> Result<(), Error> + 'a>;

/// What runs the signing command: its exit status and output (`subprocess.run(..., capture_output=True)`).
pub type SigningRun<'a> = Box<dyn FnMut(&[String]) -> Result<run::Done, String> + 'a>;

/// The signing command run for real.
pub fn real_signing_run(command: &[String]) -> Result<run::Done, String> {
    run::output(command, None)
}

/// What signs files with Authenticode (ROADMAP S.8): the command a person wrote in `command_file`, a JSON list of
/// strings (thoron-release authenticode sign ..., the file the installer's archive step takes too, GN's
/// thoron_authenticode_command_file), the files appended. It signs and checks each file, or stops the release.
pub fn authenticode_signer<'a>(command_file: &Path, mut run: SigningRun<'a>) -> Result<Signer<'a>, Error> {
    let text =
        py::read_text(command_file, false).map_err(|e| Error::Release(format!("--authenticode-command: {e}")))?;
    let command =
        thoron_common::pyjson::loads(&text).map_err(|e| Error::Release(format!("--authenticode-command: {e}")))?;
    let parts: Vec<String> = match &command {
        Value::List(items) if !items.is_empty() && items.iter().all(|p| p.as_str().is_some()) => {
            items.iter().filter_map(|p| p.as_str().map(String::from)).collect()
        }
        _ => return refuse("--authenticode-command names a file holding a JSON list of strings"),
    };
    Ok(Box::new(move |files: &[PathBuf]| -> Result<(), Error> {
        if files.is_empty() {
            return Ok(());
        }
        let mut line = parts.clone();
        line.extend(files.iter().map(|f| shown(f)));
        let done = run(&line).map_err(|text| os_text(text, None))?;
        if !done.ok() {
            let said = format!(
                "{}{}",
                py::universal_newlines(&run::text(&done.stdout)),
                py::universal_newlines(&run::text(&done.stderr))
            );
            let said: Vec<char> = py::strip(&said).chars().collect();
            let tail: String = said[said.len().saturating_sub(400)..].iter().collect();
            return refuse(format!("signing stopped with {}: {tail}", done.returncode()));
        }
        Ok(())
    }))
}

/// A signed copy of `path` in `into`: the build's own file is never changed (the build would make it again).
pub fn signed_copy(
    path: &Path,
    into: &Path,
    signer: &mut dyn FnMut(&[PathBuf]) -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    make_dirs(into)?;
    let copy = into.join(name_of(path));
    copy2(path, &copy)?;
    signer(std::slice::from_ref(&copy))?;
    Ok(copy)
}

/// What checks the signatures of files: each file that is not signed, trusted and timestamped, and why.
pub type SignatureCheck<'a> = &'a mut dyn FnMut(&[PathBuf]) -> Result<Vec<(PathBuf, String)>, String>;

/// The check run for real (Windows' WinTrust, with what Get-AuthenticodeSignature reported).
pub fn real_signature_check(files: &[PathBuf]) -> Result<Vec<(PathBuf, String)>, String> {
    authenticode::signatures_check(files)
}

/// Each of `files` (programs and libraries, or folders of them) that is not signed, trusted and timestamped.
pub fn signature_problems(files: &[PathBuf], check: SignatureCheck) -> Result<Vec<String>, Error> {
    let every = authenticode::files_of(files).map_err(|e| Error::Release(e.0))?;
    let found = check(&every).map_err(Error::Release)?;
    Ok(found
        .into_iter()
        .map(|(path, why)| format!("{}: {why}", name_of(&path)))
        .collect())
}

// --- the release folder ------------------------------------------------------------------------------------------

/// What a release folder is made of besides the installer and the build record, as `assemble`'s keyword arguments
/// were; the deltas made are reported back in `delta_reports`.
#[derive(Default)]
pub struct Assembly {
    /// With it, the portable package of a Windows build is made beside the installer.
    pub chrome_bin: Option<PathBuf>,
    /// With them, the licence bundle.
    pub licences: Option<Vec<(String, Vec<u8>)>>,
    pub launcher: Option<PathBuf>,
    pub updater: Option<PathBuf>,
    pub deltas_from: Vec<PathBuf>,
    pub zucchini: Option<PathBuf>,
    pub installed_from: Vec<PathBuf>,
    /// With it, the archive of the tools a person runs beside Thoron (ROADMAP R.2): the folder they were built into.
    pub tools: Option<PathBuf>,
    /// ThoronSetup.exe stays out: another variant of the release carries it (ROADMAP P2.29).
    pub without_setup: bool,
    pub sevenzip: Option<String>,
    pub work: Option<PathBuf>,
    pub delta_reports: Vec<DeltaReport>,
}

/// A signer lent to a step, or none.
pub type SignerRef<'s> = Option<&'s mut dyn FnMut(&[PathBuf]) -> Result<(), Error>>;

/// A Windows release's portable package, ThoronSetup.exe and deltas, signed when `signer` is given.
#[allow(clippy::too_many_arguments)]
fn assemble_windows(
    out: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    chrome_bin: &Path,
    a: &mut Assembly,
    mut signer: SignerRef,
    signed_dir: Option<&Path>,
    hooks: &Hooks,
) -> Result<Vec<PathBuf>, Error> {
    let mut files = Vec::new();
    let mut launcher = a.launcher.clone().unwrap_or_else(|| out.join(portable::BUILT_LAUNCHER));
    let mut updater = a.updater.clone().unwrap_or_else(|| out.join(portable::UPDATER));
    if let (Some(signer), Some(signed_dir)) = (signer.as_deref_mut(), signed_dir) {
        launcher = signed_copy(&launcher, &signed_dir.join("launcher"), signer)?;
        updater = signed_copy(&updater, &signed_dir.join("updater"), signer)?;
    }
    files.push(add_portable(
        chrome_bin, dist, version, variant, &launcher, &updater, hooks,
    )?);
    let setup = out.join(SETUP);
    if setup.is_file() && !a.without_setup {
        let found = setup_problems(&setup);
        if !found.is_empty() {
            return refuse(found.join("; "));
        }
        let target = dist.join(setup_file_name(variant));
        copy2(&setup, &target)?;
        if let Some(signer) = signer.as_deref_mut() {
            signer(std::slice::from_ref(&target))?;
        }
        files.push(target);
    }
    let zucchini = a.zucchini.clone().unwrap_or_else(|| out.join("zucchini.exe"));
    if !a.deltas_from.is_empty() {
        let (made, reports) = add_deltas(chrome_bin, dist, version, variant, &a.deltas_from, &zucchini)?;
        files.extend(made);
        a.delta_reports.extend(reports);
    }
    if !a.installed_from.is_empty() {
        let mut setup_exe = out.join("setup.exe");
        if !setup_exe.is_file() {
            return refuse("the build wrote no setup.exe, which an installed copy's delta carries");
        }
        if let (Some(signer), Some(signed_dir)) = (signer, signed_dir) {
            setup_exe = signed_copy(&setup_exe, &signed_dir.join("setup"), signer)?;
        }
        let scratch = delta::mkdtemp("installed-deltas-", a.work.as_deref()).map_err(|e| Error::Release(e.0))?;
        let sevenzip = a.sevenzip.clone().unwrap_or_else(|| "7z".into());
        let mut seven_zip = real_seven_zip;
        let done = add_installed_deltas(
            chrome_bin,
            &setup_exe,
            dist,
            version,
            variant,
            &a.installed_from,
            &zucchini,
            &sevenzip,
            &scratch,
            &mut seven_zip,
        );
        let _ = fs::remove_dir_all(&scratch);
        let (made, reports) = done?;
        files.extend(made);
        a.delta_reports.extend(reports);
    }
    Ok(files)
}

/// Fills the release folder. With `chrome_bin` the portable package of a Windows build is made beside the
/// installer (and ThoronSetup.exe, unless `without_setup`), with the launcher and the updater the build wrote into
/// `out` unless others are named; with `licences` the licence bundle; with `tools` the archive of the tools a
/// person runs beside Thoron (add_tools). With `signer` (authenticode_signer) every program a Windows release holds
/// itself is signed before SHA256SUMS is written: the installer, ThoronSetup.exe, and copies of the portable
/// package's launcher and updater, of the setup.exe an installed copy's delta carries and of the tools; the
/// programs inside the installer were signed by its archive step. SHA256SUMS lists every file.
#[allow(clippy::too_many_arguments)]
pub fn assemble(
    out: &Path,
    dist: &Path,
    version: &str,
    variant: &str,
    buildinfo: &Path,
    a: &mut Assembly,
    mut signer: SignerRef,
    hooks: &Hooks,
) -> Result<Vec<PathBuf>, Error> {
    if !is_variant(variant) {
        return refuse(format!(
            "variant must look like win-x64-avx2, got {}",
            py::repr(variant)
        ));
    }
    if not_empty(dist)? {
        return refuse(format!(
            "{} is not empty; a release folder is never overwritten",
            shown(dist)
        ));
    }
    let platform = variant.split('-').next().unwrap_or("");
    let installer = built_installer(out, platform)?;
    make_dirs(dist)?;
    let mut files = Vec::new();
    if let Some(installer) = &installer {
        let target = dist.join(installer_name(version, variant));
        if platform == "linux" {
            // the package named for its variant (thoron-browser-sse4 for the SSE4.2 build), as the APT repository
            // has it, so that a .deb downloaded by hand never upgrades into the other x64 build (ROADMAP P2.10)
            let deb = apt_repo::variant_deb(&read_bytes(installer)?, variant).map_err(apt_error)?;
            fs::write(&target, deb).map_err(|e| open_error(&e, &target))?;
        } else {
            copy2(installer, &target)?;
            if let Some(signer) = signer.as_deref_mut() {
                signer(std::slice::from_ref(&target))?;
            }
        }
        files.push(target);
        if platform == "linux" {
            let updater = a.updater.clone().unwrap_or_else(|| out.join(LINUX_UPDATER));
            files.extend(add_linux_portable(installer, dist, version, variant, &updater)?);
        }
    }
    let signed_dir = match signer.is_some() {
        true => Some(delta::mkdtemp("signed-", a.work.as_deref()).map_err(|e| Error::Release(e.0))?),
        false => None,
    };
    let tools = a.tools.clone();
    let made = match (a.chrome_bin.clone(), platform) {
        (Some(chrome_bin), "win") => assemble_windows(
            out,
            dist,
            version,
            variant,
            &chrome_bin,
            a,
            lend(&mut signer),
            signed_dir.as_deref(),
            hooks,
        ),
        _ => Ok(Vec::new()),
    }
    .and_then(|mut made| {
        if let Some(folder) = &tools {
            made.push(add_tools(
                folder,
                dist,
                version,
                variant,
                signer,
                signed_dir.as_deref(),
                hooks,
            )?);
        }
        Ok(made)
    });
    if let Some(signed_dir) = &signed_dir {
        let _ = fs::remove_dir_all(signed_dir);
    }
    files.extend(made?);
    let info = dist.join(format!("BUILDINFO-{version}-{variant}.json"));
    copy2(buildinfo, &info)?;
    files.push(info);
    if let Some(licences) = &a.licences {
        files.push(write_licence_bundle(
            &dist.join(licence_bundle_name(version)),
            licences,
        )?);
    }
    let sums = dist.join("SHA256SUMS");
    let mut listed = files.clone();
    sort_paths(&mut listed);
    write_lf(&sums, &sums_of(&listed)?)?;
    files.push(sums);
    Ok(files)
}

// --- minisign --------------------------------------------------------------------------------------------------

/// A text file read as ASCII (`read_text(encoding="ascii")`): the OSError, or the UnicodeDecodeError's text.
/// The minisign key Thoron publishes, `<repo>/docs/release/keys/minisign.pub`, read and parsed before combine or
/// publish write or upload anything; the error names --repo, which is the current folder unless it is given.
pub fn published_minisign_key(repo: &Path) -> Result<String, Error> {
    let path = repo.join(MINISIGN_PUBLIC);
    let text = read_ascii(&path).map_err(|e| {
        Error::Release(format!(
            "--repo {}: the published minisign key {MINISIGN_PUBLIC} cannot be read ({}); --repo names the \
             repository, the current folder by default",
            shown(repo),
            e.text()
        ))
    })?;
    // an empty signature never holds; a key that cannot be read as one is refused here
    thoron_key_ceremony::minisign_verifies(&text, b"", "")
        .map_err(|e| Error::Release(format!("--repo {}: {MINISIGN_PUBLIC}: {}", shown(repo), e.0)))?;
    Ok(text)
}

/// Whether `folder`'s SHA256SUMS.minisig is the published key's signature of its SHA256SUMS (a check the Python
/// script did not make; the owner's decision, security first).
pub fn minisig_holds(folder: &Path, published: &str) -> Result<bool, Error> {
    let sums = read_bytes(&folder.join("SHA256SUMS"))?;
    let Ok(signature) = String::from_utf8(read_bytes(&folder.join("SHA256SUMS.minisig"))?) else {
        return Ok(false);
    };
    Ok(thoron_key_ceremony::minisign_verifies(published, &sums, &signature).unwrap_or(false))
}

/// Why a folder's SHA256SUMS signature does not hold with the published key, or nothing.
pub fn minisig_problems(folder: &Path, published: &str) -> Result<Vec<String>, Error> {
    if !folder.join("SHA256SUMS").is_file() {
        return Ok(Vec::new()); // said already
    }
    if !folder.join("SHA256SUMS.minisig").is_file() {
        return Ok(vec![
            "no SHA256SUMS.minisig: prepare signs SHA256SUMS with --minisign-key".into(),
        ]);
    }
    Ok(if minisig_holds(folder, published)? {
        Vec::new()
    } else {
        vec![format!(
            "SHA256SUMS.minisig does not hold with {MINISIGN_PUBLIC} of --repo: SHA256SUMS was changed after it \
             was signed, or another key signed it"
        )]
    })
}

/// SHA256SUMS.minisig, made as `sign` makes it, checked with `published` (the key combine read before it wrote).
pub fn sign_with(dist: &Path, key: &Path, published: &str, now: i64) -> Result<PathBuf, Error> {
    let sums = read_bytes(&dist.join("SHA256SUMS"))?;
    let comment = format!("timestamp:{now}\tfile:SHA256SUMS\thashed");
    let secret = match read_ascii(key) {
        Ok(secret) => secret,
        Err(error) => {
            let class = match &error {
                Error::Release(_) => "UnicodeDecodeError",
                other => class_name(other),
            };
            return refuse(format!("--minisign-key could not sign ({class})"));
        }
    };
    let signature = thoron_key_ceremony::minisign_sign(&secret, &sums, &comment).map_err(|e| Error::Release(e.0))?;
    let holds =
        thoron_key_ceremony::minisign_verifies(published, &sums, &signature).map_err(|e| Error::Release(e.0))?;
    if !holds {
        return refuse(format!(
            "--minisign-key is not the key {MINISIGN_PUBLIC} publishes: nothing was signed"
        ));
    }
    let sig = dist.join("SHA256SUMS.minisig");
    write_lf(&sig, &signature)?;
    Ok(sig)
}

fn read_ascii(path: &Path) -> Result<String, Error> {
    let data = read_bytes(path)?;
    if let Some(at) = data.iter().position(|b| !b.is_ascii()) {
        return refuse(format!(
            "'ascii' codec can't decode byte 0x{:02x} in position {at}: ordinal not in range(128)",
            data[at]
        ));
    }
    Ok(py::universal_newlines(&String::from_utf8_lossy(&data)))
}

/// SHA256SUMS.minisig, as `minisign -S` writes it (prehashed, a trusted comment naming the file), made with this
/// repository's minisign code (thoron-key-ceremony; no minisign program needed). It is checked with the published
/// minisign key (docs/release/keys/minisign.pub of `repo`) before it is written: a signature that does not verify,
/// with a key other than Thoron's, is never left in the folder.
pub fn sign(dist: &Path, key: &Path, repo: Option<&Path>, now: Option<i64>) -> Result<PathBuf, Error> {
    let sums = read_bytes(&dist.join("SHA256SUMS"))?;
    let now = now.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    });
    let comment = format!("timestamp:{now}\tfile:SHA256SUMS\thashed");
    let secret = match read_ascii(key) {
        Ok(secret) => secret,
        Err(error) => {
            let class = match &error {
                Error::Release(_) => "UnicodeDecodeError",
                other => class_name(other),
            };
            return refuse(format!("--minisign-key could not sign ({class})"));
        }
    };
    let signature = thoron_key_ceremony::minisign_sign(&secret, &sums, &comment).map_err(|e| Error::Release(e.0))?; // the key's own words: encrypted, damaged or not a minisign key
    let public = read_ascii(&repo.unwrap_or(Path::new(".")).join(MINISIGN_PUBLIC))?;
    let holds = thoron_key_ceremony::minisign_verifies(&public, &sums, &signature).map_err(|e| Error::Release(e.0))?;
    if !holds {
        return refuse(format!(
            "--minisign-key is not the key {MINISIGN_PUBLIC} publishes: nothing was signed"
        ));
    }
    let sig = dist.join("SHA256SUMS.minisig");
    write_lf(&sig, &signature)?;
    Ok(sig)
}
