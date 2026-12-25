// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_linux.txt")]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::tar::{self, Header};
use thoron_common::xz;

use crate::delta::is_version;
use crate::elf_check::{self, ElfError};
use crate::py;
use crate::zip::{self, ZipInfo};
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/portable_linux.txt");

pub const FOLDER: &str = "ThoronPortable";
pub const BROWSER_DIR: &str = "Application";
pub const PROFILE_DIR: &str = "User Data";
pub const LAUNCHER: &str = "thoron";
pub const README: &str = "README.txt";
/// installs the folder's Thoron for the current user (P3.10); the launcher of that copy sees the file `per-user`
pub const INSTALLER: &str = "install-for-this-user";
pub const PER_USER: &str = "per-user";
pub const VARIANT_FILE: &str = "variant";
pub const CURRENT: &str = "current";
/// where the .deb puts the browser
pub const INSTALLED: &str = "opt/kuchisofts/thoron/";
pub const PROGRAM: &str = "thoron";
/// the updater's command line, in the version folder
pub const UPDATER: &str = "thoron_update";
/// The ones a package is made for, with the CPU feature the launcher asks for. No AVX-512 one, as on Windows
/// (ROADMAP P5.5).
pub const VARIANTS: &[(&str, &str)] = &[
    ("linux-x64-avx2", "avx2"),
    ("linux-x64-sse4", "sse4_2"),
    ("linux-arm64-armv8", "aarch64"),
];
/// The variants as the command line lists them (sorted).
pub const VARIANT_NAMES: &[&str] = &["linux-arm64-armv8", "linux-x64-avx2", "linux-x64-sse4"];
/// 1980-01-01 00:00:00 UTC, as the Windows package
pub const EPOCH: i64 = 315_532_800;

fn tar_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"^thoron-(\d+(?:\.\d+){3})-(linux-[a-z0-9]+-[a-z0-9]+)-portable\.tar\.xz\n?\z").unwrap()
    })
}

fn deb_version_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?m)^Version:[\s\x1c-\x1f]*(\d+(?:\.\d+){3})").unwrap())
}

fn private_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r"(?i)(^|/)(user data|local state|preferences|secure preferences|login data|cookies|history|web data|bookmarks|singletonlock|lockfile)(/|\n?\z)",
        )
        .unwrap()
    })
}

/// A package that cannot be made or read (Python's PackageError, and the errors of files, tar, xz and zip the
/// tool reports the same way).
#[derive(Debug, PartialEq, Eq)]
pub struct PackageError(pub String);

impl std::fmt::Display for PackageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn err<T>(text: impl Into<String>) -> Result<T, PackageError> {
    Err(PackageError(text.into()))
}

impl From<ElfError> for PackageError {
    fn from(e: ElfError) -> PackageError {
        PackageError(e.to_string())
    }
}

pub fn tar_name(version: &str, variant: &str) -> String {
    format!("thoron-{version}-{variant}-portable.tar.xz")
}

pub fn update_zip_name(version: &str, variant: &str) -> String {
    format!("thoron-{version}-{variant}-update.zip")
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A .tar.xz read whole (`tarfile.open(path, "r:xz")`): its tar bytes, whose members `tar_members` reads.
pub fn read_tar_xz(archive: &Path) -> Result<Vec<u8>, PackageError> {
    let data = fs::read(archive).map_err(|e| PackageError(py::open_error(&e, archive)))?;
    match xz::decompress(&data) {
        Ok(raw) => Ok(raw),
        Err(xz::Error::Io(e)) => err(e.to_string()),
        Err(_) => err("not an lzma file"),
    }
}

/// The members of a tar, each with its data (a regular file's), as Python's tarfile reads them.
pub fn tar_members(raw: &[u8]) -> Result<Vec<(Header, &[u8])>, PackageError> {
    tar::members(raw).map_err(|e| PackageError(e.to_string()))
}

/// One entry of a version folder: the member and, for a file, its bytes.
pub type Entry = (Header, Option<Vec<u8>>);

/// (version, variant, and each entry of the version folder with its bytes) of a portable .tar.xz, in its order; a
/// link is refused, as the browser's updater refuses it.
pub fn version_files(archive: &Path) -> Result<(String, String, Vec<Entry>), PackageError> {
    let name = name_of(archive);
    let Some(named) = tar_name_re().captures(&name) else {
        return err(format!("{name} is not named {}", tar_name("<version>", "<variant>")));
    };
    let (version, variant) = (named[1].to_string(), named[2].to_string());
    let prefix = format!("{FOLDER}/{BROWSER_DIR}/{version}");
    let raw = read_tar_xz(archive)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for (item, item_data) in tar_members(&raw)? {
        if item.name != prefix && !item.name.starts_with(&format!("{prefix}/")) {
            continue;
        }
        if !seen.insert(item.name.clone()) {
            return err(format!("duplicate entry in the .tar.xz: {}", item.name));
        }
        if !(item.is_dir() || item.is_file()) {
            return err(format!("the browser's updater takes no links: {}", item.name));
        }
        // safer than the Python on purpose (it carried such a name into the .zip): see `leads_out`
        if leads_out(&item.name) {
            return err(format!("a name that leads out of its folder: {}", item.name));
        }
        let data = if item.is_file() { Some(item_data.to_vec()) } else { None };
        out.push((item, data));
    }
    if !out.iter().any(|(item, _)| item.is_file()) {
        return err(format!("{name} has no {prefix} folder"));
    }
    Ok((version, variant, out))
}

/// The package the browser's updater takes, made from a portable .tar.xz (see the top of this file).
pub fn update_zip(archive: &Path, dist: &Path) -> Result<PathBuf, PackageError> {
    let (version, variant, entries) = version_files(archive)?;
    fs::create_dir_all(dist).map_err(|e| PackageError(py::os_error(&e, dist)))?;
    let target = dist.join(update_zip_name(&version, &variant));
    let fail = |e: std::io::Error| PackageError(py::open_error(&e, &target));
    let mut z = zip::Writer::create(&target, false).map_err(fail)?;
    for (item, data) in &entries {
        let folder = item.is_dir();
        let name = format!("{}{}", item.name, if folder { "/" } else { "" });
        let mut info = ZipInfo::new(&name, [1980, 1, 1, 0, 0, 0]).map_err(PackageError)?;
        info.create_system = 3; // Unix, so that the mode below is read
        let kind: u32 = if folder { 0o040000 } else { 0o100000 };
        info.external_attr = ((kind | (item.mode & 0o755)) << 16) | if folder { 0x10 } else { 0 };
        info.compress_type = if folder { zip::STORED } else { zip::DEFLATED };
        info.compress_level = Some(9);
        z.writestr(info, data.as_deref().unwrap_or_default()).map_err(fail)?;
    }
    z.close().map_err(fail)?;
    let problems = update_zip_problems(&target, archive)?;
    if !problems.is_empty() {
        let _ = fs::remove_file(&target);
        return err(problems.join("; "));
    }
    Ok(target)
}

/// Every file and directory in the version folder must occur once, with its Unix type, mode and bytes intact.
pub fn update_zip_problems(update: &Path, archive: &Path) -> Result<Vec<String>, PackageError> {
    let (version, variant, entries) = version_files(archive)?;
    let mut problems = Vec::new();
    let want_name = update_zip_name(&version, &variant);
    if name_of(update) != want_name {
        problems.push(format!("{} is not named {want_name}", name_of(update)));
    }
    let mut want: BTreeMap<_, _> = entries.iter().map(|entry| (entry.0.name.as_str(), entry)).collect();
    let mut z = zip::open(update).map_err(|e| PackageError(e.to_string()))?;
    let mut seen = BTreeSet::new();
    for info in z.infos.clone() {
        // A directory's trailing slash is a ZIP convention. A file at the same path would collide.
        let name = info.filename.strip_suffix('/').unwrap_or(&info.filename);
        if !seen.insert(name.to_owned()) {
            problems.push(format!("duplicate entry in the .zip: {name}"));
            continue;
        }
        let Some((item, data)) = want.remove(name) else {
            problems.push(format!("not in the .tar.xz: {name}"));
            continue;
        };
        if info.flag_bits & 0x1 != 0 {
            problems.push(format!("an encrypted entry: {name}"));
            continue;
        }
        let folder = item.is_dir();
        let kind = if folder { 0o040000 } else { 0o100000 };
        let mode = info.external_attr >> 16;
        if info.create_system != 3
            || info.is_dir() != folder
            || (info.external_attr & 0x10 != 0) != folder
            || mode & 0o170000 != kind
        {
            problems.push(format!("wrong Unix file type in the .zip: {name}"));
            continue;
        }
        if mode & 0o7777 != item.mode & 0o755 {
            problems.push(format!("wrong Unix mode in the .zip: {name}"));
        }
        let expected = data.as_deref().unwrap_or_default();
        if info.file_size != expected.len() as u64
            || z.read(&info, None).map_err(|e| PackageError(e.to_string()))? != expected
        {
            problems.push(format!("not the same bytes as in the .tar.xz: {name}"));
        }
    }
    problems.extend(want.keys().map(|name| format!("missing from the .zip: {name}")));
    Ok(problems)
}

pub fn readme_text(version: &str, variant: &str) -> String {
    README_TEMPLATE
        .replace("{version}", version)
        .replace("{variant}", variant)
}

pub fn deb_version(control: &[u8]) -> Result<String, PackageError> {
    let text = String::from_utf8_lossy(control);
    match deb_version_re().captures(&text) {
        Some(found) => Ok(found[1].to_string()),
        None => err("the .deb's control file names no version of the form a.b.c.d"),
    }
}

/// The .deb's version and its entries under /opt/kuchisofts/thoron (files with their bytes, links and folders
/// with none).
pub fn read_deb(deb: &Path) -> Result<(String, Vec<Entry>), PackageError> {
    let data = fs::read(deb).map_err(|e| PackageError(py::open_error(&e, deb)))?;
    let mut version = None;
    let mut entries = Vec::new();
    for (name, member) in elf_check::ar_members(&data)? {
        if name.starts_with("control.tar") {
            let raw = elf_check::untar(&name, &member)?;
            for (item, data) in elf_check::tar_members(&raw)? {
                if elf_check::lstrip_dot_slash(&item.name) == "control" && item.is_file() {
                    version = Some(deb_version(data)?);
                }
            }
        } else if name.starts_with("data.tar") {
            if name.ends_with(".zst") {
                return err("data.tar.zst: this reader takes xz, gzip or plain tar");
            }
            let raw = elf_check::untar(&name, &member)?;
            for (item, item_data) in elf_check::tar_members(&raw)? {
                let path = elf_check::lstrip_dot_slash(&item.name);
                if path.starts_with(INSTALLED) && path != INSTALLED.trim_end_matches('/') {
                    let data = if item.is_file() { Some(item_data.to_vec()) } else { None };
                    entries.push((item, data));
                }
            }
        }
    }
    let Some(version) = version.filter(|v| !v.is_empty()) else {
        return err("the .deb has no control file with a version");
    };
    if entries.is_empty() {
        return err(format!("the .deb installs nothing into /{INSTALLED}"));
    }
    Ok((version, entries))
}

fn member(name: &str, size: usize, mode: u32, epoch: i64) -> Header {
    let mut info = Header::new(name);
    info.size = size as u64;
    info.mode = mode;
    info.mtime = epoch;
    info
}

pub fn build(
    deb: &Path,
    dist: &Path,
    variant: &str,
    epoch: i64,
    updater: Option<&Path>,
) -> Result<PathBuf, PackageError> {
    if !VARIANTS.iter().any(|(v, _)| *v == variant) {
        return err(format!("unknown variant {}", py::repr(variant)));
    }
    let (version, entries) = read_deb(deb)?;
    let names: Vec<String> = entries
        .iter()
        .map(|(item, _)| {
            let path = elf_check::lstrip_dot_slash(&item.name);
            path.get(INSTALLED.len()..).unwrap_or("").to_string()
        })
        .collect();
    if !names.iter().any(|n| n == PROGRAM) {
        return err(format!("the .deb has no /{INSTALLED}{PROGRAM}"));
    }
    fs::create_dir_all(dist).map_err(|e| PackageError(py::os_error(&e, dist)))?;
    let archive = dist.join(tar_name(&version, variant));
    if let Some(updater) = updater {
        if !updater.is_file() {
            return err(format!("no updater at {}", py::path_str(updater)));
        }
    }
    let top: Vec<(&str, Vec<u8>, u32)> = vec![
        (LAUNCHER, LAUNCHER_TEXT.as_bytes().to_vec(), 0o755),
        (INSTALLER, INSTALLER_TEXT.as_bytes().to_vec(), 0o755),
        (README, readme_text(&version, variant).into_bytes(), 0o644),
        (VARIANT_FILE, format!("{variant}\n").into_bytes(), 0o644),
        ("Application/current", format!("{version}\n").into_bytes(), 0o644),
    ];
    let io = |e: std::io::Error| PackageError(e.to_string());
    // the .xz bytes are those of the liblzma in Windows' tar.exe or the system's xz program: Python's own where
    // that liblzma encodes as the one Python shipped (src/tests/python_made.rs holds a package the Python made)
    let file = xz::Writer::create(&archive, 9).map_err(|e| PackageError(py::open_error(&e, &archive)))?;
    let mut writer = tar::Writer::new(file, tar::Format::Pax);
    for path in [
        FOLDER.to_string(),
        format!("{FOLDER}/{BROWSER_DIR}"),
        format!("{FOLDER}/{BROWSER_DIR}/{version}"),
    ] {
        let mut info = member(&path, 0, 0o755, epoch);
        info.kind = tar::DIRECTORY;
        writer.add(&info).map_err(io)?;
    }
    for (name, data, mode) in &top {
        writer
            .add_data(&member(&format!("{FOLDER}/{name}"), data.len(), *mode, epoch), data)
            .map_err(io)?;
    }
    let mut order: Vec<usize> = (0..entries.len()).collect();
    order.sort_by(|a, b| names[*a].cmp(&names[*b]));
    for at in order {
        let (item, data) = &entries[at];
        let name = names[at].trim_end_matches('/');
        let mut info = member(
            &format!("{FOLDER}/{BROWSER_DIR}/{version}/{name}"),
            0,
            item.mode & 0o755,
            epoch,
        );
        // no set-user-id bit: a portable copy has no root
        if item.is_dir() {
            info.kind = tar::DIRECTORY;
            writer.add(&info).map_err(io)?;
        } else if item.is_symlink() {
            info.kind = tar::SYMLINK;
            info.linkname = item.linkname.clone();
            writer.add(&info).map_err(io)?;
        } else if item.is_file() {
            let data = data.as_deref().unwrap_or_default();
            info.size = data.len() as u64;
            writer.add_data(&info, data).map_err(io)?;
        }
    }
    if let Some(updater) = updater {
        // Thoron's own updater lives in the version folder, as in the Windows package (swap.h)
        let data = fs::read(updater).map_err(|e| PackageError(py::open_error(&e, updater)))?;
        let info = member(
            &format!("{FOLDER}/{BROWSER_DIR}/{version}/{UPDATER}"),
            data.len(),
            0o755,
            epoch,
        );
        writer.add_data(&info, &data).map_err(io)?;
    }
    writer.finish().map_err(io)?.finish().map_err(io)?;
    let problems = audit(&archive, Some(variant))?;
    if !problems.is_empty() {
        let _ = fs::remove_file(&archive);
        return err(problems.join("; "));
    }
    Ok(archive)
}

/// Whether a member's name has a `..` or an empty part, which could reach outside the folder it is unpacked into.
/// The Python tools passed such a name (a crafted .deb could carry `opt/kuchisofts/thoron/../../x` into the
/// package and the update .zip); these programs refuse it on purpose, and a hard link too, which the build never
/// writes.
pub fn leads_out(name: &str) -> bool {
    name.split('/').any(|part| part == ".." || part.is_empty())
}

/// What is wrong with a portable .tar.xz (empty when it is fine).
pub fn audit(archive: &Path, variant: Option<&str>) -> Result<Vec<String>, PackageError> {
    let mut problems = Vec::new();
    let raw = read_tar_xz(archive)?;
    let items = tar_members(&raw)?;
    let mut seen = BTreeSet::new();
    let get = |name: &str| items.iter().find(|i| i.0.name == name);
    let text = |name: &str| -> Result<String, PackageError> {
        match get(&format!("{FOLDER}/{name}")) {
            Some((item, data)) if item.is_file() => Ok(String::from_utf8_lossy(data).into_owned()),
            _ => Ok(String::new()),
        }
    };
    let current = py::strip(&text(&format!("{BROWSER_DIR}/{CURRENT}"))?).to_string();
    let named = py::strip(&text(VARIANT_FILE)?).to_string();
    let launcher = get(&format!("{FOLDER}/{LAUNCHER}"));
    let program = get(&format!("{FOLDER}/{BROWSER_DIR}/{current}/{PROGRAM}"));
    for (item, _) in &items {
        let name = &item.name;
        if !seen.insert(name) {
            problems.push(format!("duplicate entry in the .tar.xz: {name}"));
        }
        if !name.starts_with(&format!("{FOLDER}/")) && name != FOLDER {
            problems.push(format!("outside the package folder: {name}"));
        }
        let rest: String = name.chars().skip(FOLDER.chars().count()).collect();
        if private_re().is_match(&py::ignorecase(&rest)) {
            problems.push(format!("a profile's file in the package: {name}"));
        }
        if item.mode & 0o6000 != 0 {
            problems.push(format!("a set-user-id or set-group-id file: {name}"));
        }
        if item.is_symlink() && (item.linkname.starts_with('/') || item.linkname.split('/').any(|p| p == "..")) {
            problems.push(format!(
                "a link that leads out of the package: {name} -> {}",
                item.linkname
            ));
        }
        // safer than the Python on purpose (see `leads_out`)
        if leads_out(name) {
            problems.push(format!("a name that leads out of its folder: {name}"));
        }
        if item.is_hard_link() {
            problems.push(format!("a hard link: {name} -> {}", item.linkname));
        }
    }
    if !is_version(&current) {
        problems.push(format!("Application/current names no version: {}", py::repr(&current)));
    }
    let known = VARIANTS.iter().any(|(v, _)| *v == named);
    if !known || variant.is_some_and(|v| !v.is_empty() && named != v) {
        let not = variant
            .filter(|v| !v.is_empty())
            .map(|v| format!(", not {v}"))
            .unwrap_or_default();
        problems.push(format!("the variant file says {}{not}", py::repr(&named)));
    }
    let runnable = |item: Option<&(Header, &[u8])>| item.is_some_and(|(i, _)| i.is_file() && i.mode & 0o100 != 0);
    if !runnable(launcher) {
        problems.push("the launcher is missing or cannot be run".into());
    } else if launcher.map(|(_, data)| *data).unwrap_or_default() != LAUNCHER_TEXT.as_bytes() {
        problems.push("the launcher is not this tool's".into());
    }
    let installer = get(&format!("{FOLDER}/{INSTALLER}"));
    if !runnable(installer) {
        problems.push(format!("{INSTALLER} is missing or cannot be run"));
    } else if installer.map(|(_, data)| *data).unwrap_or_default() != INSTALLER_TEXT.as_bytes() {
        problems.push(format!("{INSTALLER} is not this tool's"));
    }
    if get(&format!("{FOLDER}/{PER_USER}")).is_some() {
        problems.push(format!("the package holds the mark {PER_USER} of an installed copy"));
    }
    if !runnable(program) {
        problems.push(format!(
            "the program Application/{current}/{PROGRAM} is missing or cannot be run"
        ));
    }
    if get(&format!("{FOLDER}/{PROFILE_DIR}")).is_some() {
        problems.push("the package holds a profile folder".into());
    }
    if known {
        let inside = format!("{FOLDER}/{BROWSER_DIR}/{current}/");
        let installed = elf_check::PROGRAM
            .rsplit_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_default();
        let mut elves = Vec::new();
        for (item, data) in items.iter().filter(|(i, _)| i.is_file() && i.size >= 64) {
            elves.push((item.name.replace(&inside, &installed), data.to_vec()));
        }
        let (elf_problems, _) = elf_check::check(
            elves.iter().map(|(n, d)| (n.as_str(), d.as_slice())),
            if named == "linux-arm64-armv8" {
                "linux-arm64"
            } else {
                "linux-x64"
            },
        );
        problems.extend(elf_problems);
    }
    Ok(problems)
}

const COMMANDS: &[(&str, &str)] = &[("build", ""), ("audit", ""), ("update-zip", "")];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let prog = "thoron-release portable-linux";
    let parser = Parser::with_commands(prog, DOC, "command", COMMANDS, |command: &str| match command {
        "build" => vec![
            Opt::value("--deb").required(),
            Opt::value("--variant").choices(VARIANT_NAMES).required(),
            Opt::value("--dist").required(),
            Opt::value("--updater").help("the build's thoron_update, put beside the program (P3.12)"),
        ],
        "audit" => vec![
            Opt::value("--archive").required(),
            Opt::value("--variant").choices(VARIANT_NAMES),
        ],
        _ => vec![Opt::value("--archive").required(), Opt::value("--dist").required()],
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let command = a.get("command").unwrap_or_default().to_string();
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let size = |p: &Path| fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let result = match command.as_str() {
        "build" => {
            let updater = a.get("--updater").map(PathBuf::from);
            build(
                &path("--deb"),
                &path("--dist"),
                a.get("--variant").unwrap_or_default(),
                EPOCH,
                updater.as_deref(),
            )
            .map(|archive| {
                let _ = writeln!(out, "wrote {} ({} bytes)", py::path_str(&archive), size(&archive));
                None
            })
        }
        "update-zip" => update_zip(&path("--archive"), &path("--dist")).map(|update| {
            let _ = writeln!(
                out,
                "wrote {} ({} bytes), the .tar.xz's files byte for byte, with their modes",
                py::path_str(&update),
                size(&update)
            );
            None
        }),
        _ => audit(&path("--archive"), a.get("--variant")).map(Some),
    };
    let problems = match result {
        Ok(None) => return 0,
        Ok(Some(problems)) => problems,
        Err(e) => {
            let _ = writeln!(out, "PORTABLE (Linux): {e}");
            return 1;
        }
    };
    for problem in &problems {
        let _ = writeln!(out, "  {problem}");
    }
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    let _ = writeln!(out, "PORTABLE (Linux): {verdict}");
    if problems.is_empty() {
        0
    } else {
        1
    }
}

/// The launcher: a POSIX shell script (Linux has no window to hide).
pub const LAUNCHER_TEXT: &str = r#"#!/bin/sh
# Thoron portable (ROADMAP P3.12): starts the version Application/current names, with the profile in this folder.
# Nothing is written outside the folder by this script; the browser keeps its profile in "User Data" beside it.
here=$(dirname -- "$(readlink -f -- "$0")") || exit 1
variant=$(head -n 1 -- "$here/variant" 2>/dev/null)
case "$variant" in
  linux-x64-avx2) need=avx2 ;;
  linux-x64-sse4) need=sse4_2 ;;
  linux-arm64-armv8) need=aarch64 ;;
  *) echo "Thoron: this package names no variant it knows ($variant)." >&2; exit 3 ;;
esac
if [ "$need" = aarch64 ]; then
  [ "$(uname -m)" = aarch64 ] || { echo "Thoron: this package is for ARM64 processors; this one is $(uname -m)." >&2; exit 3; }
else
  [ "$(uname -m)" = x86_64 ] && grep -qw -- "$need" /proc/cpuinfo || {
    echo "Thoron: this package needs a processor with $need ($variant); take the other x64 package." >&2; exit 3; }
fi
current=$(head -n 1 -- "$here/Application/current" 2>/dev/null)
case "$current" in
  ''|*[!0-9.]*) echo "Thoron: Application/current names no version." >&2; exit 4 ;;
esac
program="$here/Application/$current/thoron"
[ -x "$program" ] || { echo "Thoron: $program is not there." >&2; exit 4; }
if [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns 2>/dev/null)" = 1 ]; then
  echo "Thoron: this Linux lets only programs with an AppArmor profile use the sandbox. This copy has none;" >&2
  echo "an administrator can add one (README.txt, 'The sandbox'), or install the .deb, which brings its own." >&2
fi
# a copy installed for this user (install-for-this-user): the profile is ~/.config/thoron, as the .deb's
[ ! -f "$here/per-user" ] || exec "$program" "$@"
mkdir -p -- "$here/User Data" || { echo "Thoron: cannot make the profile folder in $here." >&2; exit 5; }
# Chromium on Linux keeps its crash reports beside the default profile (~/.config/thoron) whatever the profile
# folder; this keeps them in the package's own.
BREAKPAD_DUMP_LOCATION="$here/User Data/Crash Reports"
export BREAKPAD_DUMP_LOCATION
# a copy locked with a passphrase (ROADMAP P4.9): asked for here and handed to the browser on its input, never on its
# command line. The browser stops with 81 for a passphrase that does not open the copy (asked again), 82 when the
# copy cannot be unlocked (said on stderr), 83 when it was started without what was asked here and 84 when the
# passphrase is right but opens none of the saved values (asked whether to start without them).
desktop() { [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && command -v "$1" > /dev/null 2>&1; }
say() {
  echo "Thoron: $1" >&2
  if desktop zenity; then zenity --error --title=Thoron --text="$1" 2> /dev/null
  elif desktop kdialog; then kdialog --title Thoron --error "$1" 2> /dev/null
  fi
}
data="$here/User Data"
# A locked copy's crash reports may hold its key: they stay off the drive, in this user's own runtime folder (in
# memory, gone at sign-out), or in a private temporary folder.
if [ -f "$data/Thoron Portable Key" ] || [ -f "$data/Thoron Portable Key.new" ] ||
   [ -f "$data/Thoron Portable Key.old" ]; then
  if [ -n "${XDG_RUNTIME_DIR:-}" ] && [ -d "$XDG_RUNTIME_DIR" ] && [ -O "$XDG_RUNTIME_DIR" ]; then
    BREAKPAD_DUMP_LOCATION="$XDG_RUNTIME_DIR/thoron-crash-reports"
  else
    BREAKPAD_DUMP_LOCATION=$(mktemp -d "${TMPDIR:-/tmp}/thoron-crash-reports.XXXXXX") || BREAKPAD_DUMP_LOCATION=/dev/null
  fi
fi
# A second start while this copy is open goes to the open browser, which needs no passphrase. When that browser was
# just closing, this one starts itself and stops with 82 to 84, as below: then the copy is opened from the start.
lock=$(readlink -- "$data/SingletonLock" 2>/dev/null)
if [ -n "$lock" ] && [ "${lock%-*}" = "$(uname -n)" ] && kill -0 "${lock##*-}" 2>/dev/null; then
  "$program" --user-data-dir="$data" "$@"
  rc=$?
  # 21: the closing browser still held the profile. It gets 20 seconds to let go.
  if [ "$rc" = 21 ]; then
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
      [ "$(readlink -- "$data/SingletonLock" 2>/dev/null)" = "$lock" ] || { rc=83; break; }
      sleep 1
    done
  fi
  case "$rc" in
    82 | 83 | 84) ;;
    *)
      # the folder mktemp made above, still empty
      case "$BREAKPAD_DUMP_LOCATION" in */thoron-crash-reports.*) rmdir -- "$BREAKPAD_DUMP_LOCATION" 2>/dev/null ;; esac
      exit "$rc"
      ;;
  esac
fi
# the browser ended with $1: why the copy cannot be unlocked is said, when that is it
ended() {
  if [ "$1" = 82 ]; then
    why=$(head -c 2000 -- "$data/Thoron Unlock Problem" 2>/dev/null)
    rm -f -- "$data/Thoron Unlock Problem"
    say "${why:-this copy cannot be unlocked.}"
  fi
  exit "$1"
}
# a locked copy without its key file: the person chooses (the key file put back from a backup, or a start without what
# it kept locked, which the browser then sets aside, not deleted)
start_without() {
  text="$1"
  if desktop zenity; then
    zenity --question --title=Thoron --text="$text" --ok-label="Start without them" --cancel-label=Quit 2> /dev/null || exit 0
  elif desktop kdialog; then
    kdialog --title Thoron --yesno "$text" --yes-label "Start without them" --no-label Quit 2> /dev/null || exit 0
  else
    say "$text Start it with --thoron-portable-start-without-key to do without them."
    exit 82
  fi
}
without_key() {
  start_without "$1"; shift
  "$program" --user-data-dir="$data" --thoron-portable-start-without-key "$@"
  ended "$?"
}
# ".new" and ".old": a change of the passphrase that was cut short, which the browser finishes or takes back
if [ ! -f "$data/Thoron Portable Key" ] && [ ! -f "$data/Thoron Portable Key.new" ] &&
   [ ! -f "$data/Thoron Portable Key.old" ]; then
  if grep -q '"thoron_portable":{[^}]*"locked":true' "$data/Local State" 2>/dev/null; then
    without_key "This copy was locked with a passphrase, and its key file \"Thoron Portable Key\" is missing. Put it back from a backup of this copy, or start Thoron without its saved passwords and sign-ins." "$@"
  fi
  # A copy that is not locked. The browser stops with 82 only when it finds a lock's values with no key file while
  # Local State says unlocked (the key file was taken and Local State edited): the same question, with its reason.
  "$program" --user-data-dir="$data" "$@"
  rc=$?
  if [ "$rc" = 82 ]; then
    why=$(head -c 2000 -- "$data/Thoron Unlock Problem" 2>/dev/null)
    rm -f -- "$data/Thoron Unlock Problem"
    without_key "${why:-This copy's key file is missing.}" "$@"
  fi
  exit "$rc"
fi
ask() {
  prompt="This copy of Thoron is locked. Type its passphrase, or its recovery key:"
  if desktop zenity; then
    zenity --entry --hide-text --title=Thoron --text="$prompt" 2> /dev/null
  elif desktop kdialog; then
    kdialog --title Thoron --password "$prompt" 2> /dev/null
  elif [ -t 0 ]; then
    printf '%s ' "$prompt" >&2
    stty -echo 2> /dev/null; IFS= read -r typed; stty echo 2> /dev/null; printf '\n' >&2
    printf '%s' "$typed"
  else
    echo "Thoron: this copy is locked; start it from a desktop or a terminal to type its passphrase." >&2
    return 1
  fi
}
# first without a question: a PC remembered in this user's keyring opens the copy, and 83 means the passphrase is
# needed
unlock() {
  "$program" --user-data-dir="$data" "$@" < /dev/null
  rc=$?
  tries=0
  while [ "$rc" = 83 ] || [ "$rc" = 81 ]; do
    if [ "$rc" = 81 ]; then
      tries=$((tries + 1))
      echo "Thoron: that passphrase does not open this copy." >&2
      [ "$tries" -lt 5 ] || { say "that passphrase does not open this copy."; exit 81; }
    fi
    # What was typed is only in the left side's own process, which ends once it wrote it; printf is built into the
    # shell, so it is in no process's command line. The browser starts at the line "start", which comes only when the
    # question was answered (read takes no byte after it); 99: it was not.
    ( typed=$(ask) && printf 'start\npassphrase\n%s' "$typed" ) | (
      IFS= read -r go || exit 99
      exec "$program" --user-data-dir="$data" --thoron-portable-secret-fd=0 "$@"
    )
    rc=$?
    [ "$rc" != 99 ] || exit 0
  done
}
unlock "$@"
if [ "$rc" = 84 ]; then
  why=$(head -c 2000 -- "$data/Thoron Unlock Problem" 2>/dev/null)
  rm -f -- "$data/Thoron Unlock Problem"
  start_without "${why:-The passphrase is right, but this copy's saved passwords and sign-ins are under another key.}"
  unlock --thoron-portable-start-without-key "$@"
fi
ended "$rc"
"#;

/// install-for-this-user (P3.10): the folder's Thoron installed for the current user only.
pub const INSTALLER_TEXT: &str = r#"#!/bin/sh
# Thoron (ROADMAP P3.10, design 7.5a): installs this folder's Thoron for the current user only, with no
# administrator rights: the program into ~/.local/share/thoron (the profile is ~/.config/thoron, as the .deb's), a
# menu entry, and a systemd user timer with which Thoron looks for an update once a day while it is closed.
#   ./install-for-this-user           install, or put this folder's version in place of an earlier install's
#   ./install-for-this-user --remove  remove the program, the menu entry and the timer; the profile stays
set -eu
here=$(dirname -- "$(readlink -f -- "$0")")
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
dest="$data/thoron"
units="$config/systemd/user"
desktop="$data/applications/thoron-user.desktop"
if [ "${1:-}" = --remove ]; then
  systemctl --user disable --now thoron-update.timer > /dev/null 2>&1 || true
  rm -f -- "$units/thoron-update.timer" "$units/thoron-update.service" "$desktop" \
    "$data/systemd/timers/stamp-thoron-update.timer"
  systemctl --user daemon-reload > /dev/null 2>&1 || true
  rm -rf -- "$dest"
  echo "Thoron is removed for this user; the profile stays in $config/thoron."
  exit 0
fi
[ "$here" != "$dest" ] || { echo "Thoron: this is the installed copy; run the file of a new folder." >&2; exit 2; }
current=$(head -n 1 -- "$here/Application/current")
[ -x "$here/Application/$current/thoron" ] || { echo "Thoron: $here holds no program to install." >&2; exit 4; }
mkdir -p -- "$dest" "$units" "$data/applications"
# the program and its versions, never a profile: a portable folder's "User Data" stays where it is
rm -rf -- "$dest/Application.new"
cp -a -- "$here/Application" "$dest/Application.new"
rm -rf -- "$dest/Application.old"
[ ! -d "$dest/Application" ] || mv -- "$dest/Application" "$dest/Application.old"
mv -- "$dest/Application.new" "$dest/Application"
rm -rf -- "$dest/Application.old"
for f in thoron variant README.txt install-for-this-user; do cp -- "$here/$f" "$dest/$f"; done
: > "$dest/per-user"
icon="$dest/Application/$current/product_logo_256.png"
[ -f "$icon" ] || icon=thoron
cat > "$desktop" <<DESKTOP
[Desktop Entry]
Version=1.0
Type=Application
Name=Thoron
GenericName=Web Browser
Exec="$dest/thoron" %U
Icon=$icon
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=thoron
DESKTOP
cat > "$units/thoron-update.service" <<SERVICE
[Unit]
Description=Thoron looks for an update (the copy installed for this user)

[Service]
Type=oneshot
ExecStart="$dest/thoron" --headless=new --no-first-run --user-data-dir="$dest/Update/scheduled" --thoron-scheduled-update
Nice=10
SERVICE
cat > "$units/thoron-update.timer" <<TIMER
[Unit]
Description=Thoron looks for an update once a day

[Timer]
OnCalendar=daily
RandomizedDelaySec=1h
Persistent=true

[Install]
WantedBy=timers.target
TIMER
if systemctl --user daemon-reload > /dev/null 2>&1 && systemctl --user enable --now thoron-update.timer > /dev/null 2>&1; then
  echo "Thoron is installed for $(id -un) in $dest, and looks for updates once a day."
else
  echo "Thoron is installed for $(id -un) in $dest; this system has no systemd user manager, so it looks for"
  echo "updates only while it runs."
fi
"#;

/// README.txt, with `{version}` and `{variant}` put in.
const README_TEMPLATE: &str = r#"Thoron {version} portable for Linux ({variant})

Start it with the `thoron` file in this folder (from a terminal: ./thoron, or open it from your file manager).
Your profile is kept in the "User Data" folder beside it, which the first start makes. Move or copy the whole
folder to take Thoron with you; nothing is installed and nothing is written outside the folder by the package.

The sandbox
Ubuntu 23.10 and later let only programs named in an AppArmor profile use the user namespaces Chromium's
sandbox needs. A portable copy has no profile of its own, so on such a system Thoron says it cannot sandbox and
stops; it never runs without the sandbox. An administrator can allow this folder's program with a profile like
the one the .deb installs (/etc/apparmor.d/thoron-browser), with the path of Application/{version}/thoron,
then `sudo apparmor_parser -r <that file>`. Or install the .deb, which brings it.

Variants: linux-x64-avx2 needs a processor with AVX2 (most from 2013 on); linux-x64-sse4 runs on older x64
ones; linux-arm64-armv8 on 64-bit ARM. The launcher says so and starts nothing on a processor the package cannot run.

For this user only
`./install-for-this-user` puts this version into ~/.local/share/thoron with a menu entry and a systemd user
timer, with which Thoron looks for an update once a day while it is closed; no administrator rights are
needed (but for the sandbox above). That copy keeps its profile in ~/.config/thoron, as the .deb does, and
`~/.local/share/thoron/install-for-this-user --remove` takes it away again; the profile stays.

A passphrase
chrome://thoron-portable locks this copy's saved passwords and cookies with a passphrase, with a recovery key
to write down. From the next start the `thoron` file asks for it (a desktop dialog with zenity or kdialog, or in
the terminal) and hands it to Thoron on its input, never on its command line; a PC remembered in the desktop's
keyring ("Remember this PC" on that page) is not asked. The first start after the lock
encrypts the saved passwords and cookies again with the copy's own key, after a checked copy of each database,
which is wiped once every value reads back. Keep the file "User Data/Thoron Portable Key" with the copy and in
its backups: without it and without the passphrase they cannot be opened.
"#;
