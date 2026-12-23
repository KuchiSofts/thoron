// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable.txt")]

use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File, FileTimes};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, UNIX_EPOCH};

use regex::Regex;
use thoron_common::sha256::{self, Sha256};

use crate::delta::is_version;
use crate::zip::{self, ZipError, ZipInfo};
use crate::{package_audit, py};
use thoron_common::pyargs::{Opt, Parser};

pub const DOC: &str = include_str!("doc/portable.txt");

pub const FOLDER: &str = "ThoronPortable";
pub const BROWSER_DIR: &str = "Application";
pub const PROFILE_DIR: &str = "User Data";
pub const LAUNCHER: &str = "Thoron.exe";
pub const README: &str = "README.txt";
pub const VARIANT_FILE: &str = "variant";
/// in BROWSER_DIR
pub const CURRENT: &str = "current";
pub const PROGRAM: &str = "thoron.exe";
/// its name in the build's out dir and in the package
pub const UPDATER: &str = "thoron_update.exe";
/// the launcher's name in the build's out dir
pub const BUILT_LAUNCHER: &str = "thoron_launcher.exe";
/// and PROFILE_DIR, which only the launcher makes
pub const TOP: &[&str] = &[LAUNCHER, README, VARIANT_FILE, BROWSER_DIR];
/// The ones a package is made for. Not win-x64-avx512, which the launcher knows too: suspended tabs crash in that
/// build (upstream #1278, ROADMAP P5.5), so that is fixed and tested before it is added here.
pub const VARIANTS: &[&str] = &["win-x64-avx2", "win-x64-sse4", "win-arm64-armv8"];
/// 1980-01-01 00:00:00 UTC: the earliest time a .zip can hold
pub const EPOCH: i64 = 315_532_800;
/// what is read of a program to judge it: its headers are in the first bytes
pub const HEAD: usize = 1 << 16;
pub const MACHINE_X64: u16 = 0x8664;
pub const MACHINE_ARM64: u16 = 0xAA64;
const PE32_PLUS: u16 = 0x20B;
/// IMAGE_SUBSYSTEM_WINDOWS_GUI: no console window
const WINDOW_SUBSYSTEM: u16 = 2;
const EXECUTABLE: u16 = 0x0002;
const LIBRARY: u16 = 0x2000;

/// A refusal of the package (or a file that could not be read or written: Python's OSError).
#[derive(Debug, PartialEq, Eq)]
pub struct PortableError(pub String);

/// The mark of an error Python did not catch (`PortableError::uncaught`).
const UNCAUGHT: char = '\u{1}';

impl PortableError {
    /// An error Python did not catch: the build stopped with a traceback whose last line is `text`, exit status 1,
    /// and what it had written stayed.
    pub fn uncaught(text: impl Into<String>) -> PortableError {
        PortableError(format!("{UNCAUGHT}{}", text.into()))
    }

    pub fn is_uncaught(&self) -> bool {
        self.0.starts_with(UNCAUGHT)
    }
}

impl std::fmt::Display for PortableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0.strip_prefix(UNCAUGHT).unwrap_or(&self.0))
    }
}

/// `text.encode("ascii")`: Python's UnicodeEncodeError (uncaught) for a text that is not ASCII.
fn ascii(text: String) -> Result<Vec<u8>, PortableError> {
    let chars: Vec<char> = text.chars().collect();
    let Some(start) = chars.iter().position(|c| !c.is_ascii()) else {
        return Ok(text.into_bytes());
    };
    let end = start + chars[start..].iter().take_while(|c| !c.is_ascii()).count();
    let what = if end - start == 1 {
        let c = chars[start] as u32;
        let escape = match c {
            0..=0xff => format!("\\x{c:02x}"),
            0x100..=0xffff => format!("\\u{c:04x}"),
            _ => format!("\\U{c:08x}"),
        };
        format!("character '{escape}' in position {start}")
    } else {
        format!("characters in position {start}-{}", end - 1)
    };
    Err(PortableError::uncaught(format!(
        "UnicodeEncodeError: 'ascii' codec can't encode {what}: ordinal not in range(128)"
    )))
}

fn err<T>(text: impl Into<String>) -> Result<T, PortableError> {
    Err(PortableError(text.into()))
}

fn zip_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^thoron-(\d+(?:\.\d+){3})-(win-[a-z0-9]+-[a-z0-9]+)-portable\.zip\n?\z").unwrap())
}

/// What a profile, or a browser that was installed and used, leaves behind: never part of a package.
fn private(part: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r"(?i)^(user data|local state|preferences|secure preferences|login data|cookies|history|web data|bookmarks|first run|last version|lockfile|devtoolsactiveport|crashpad|(new|old)_thoron\.exe|.*\.(log|dmp))\n?\z",
        )
        .unwrap()
    })
    .is_match(&py::ignorecase(part))
}

pub fn zip_name(version: &str, variant: &str) -> String {
    format!("thoron-{version}-{variant}-portable.zip")
}

pub fn variant_text(variant: &str) -> Vec<u8> {
    format!("{variant}\n").into_bytes()
}

pub fn current_text(version: &str) -> Vec<u8> {
    format!("{version}\n").into_bytes()
}

pub fn readme_text(version: &str, variant: &str) -> String {
    let made_for = match variant {
        "win-x64-avx2" => "processors with AVX2",
        "win-arm64-armv8" => "ARM64 computers",
        _ => "older processors too (SSE4.2)",
    };
    let mut lines: Vec<String> = vec![
        "Thoron portable for Windows".into(),
        "===========================".into(),
        String::new(),
        format!("Start {LAUNCHER}. Nothing is installed."),
        String::new(),
        format!("  {LAUNCHER:<15}the launcher: it starts the browser"),
        format!("  {BROWSER_DIR:<15}the browser, version {version}"),
        format!("  {PROFILE_DIR:<15}your profile; made at the first start"),
        format!("  {VARIANT_FILE:<15}{variant}: made for {made_for}"),
        String::new(),
        "Bookmarks, history, settings and extensions are kept in the".into(),
        format!("{PROFILE_DIR} folder, inside this folder. The folder can be moved,"),
        "renamed or kept on a USB drive: the launcher finds everything from".into(),
        "where it is.".into(),
        String::new(),
        "Good to know".into(),
        String::new(),
        format!("- Always start with {LAUNCHER}. The browser in {BROWSER_DIR} started on"),
        "  its own uses the profile of this PC, not the one in this folder.".into(),
        format!("- {LAUNCHER} is a plain Windows program: no console window opens."),
        "- If the processor of this PC cannot run this copy, the launcher".into(),
    ];
    if variant.starts_with("win-x64-") {
        lines.push("  says so and starts nothing. The win-x64-sse4 package runs on".into());
        lines.push("  older processors.".into());
    } else {
        lines.push("  says so and starts nothing. On an x64 PC, use an x64 package.".into());
    }
    lines.extend(
        [
            "- Saved passwords and sign-ins are locked to the Windows account they",
            "  were saved with. On another PC or account they cannot be read and",
            "  may be lost. Do not keep passwords in a portable copy yet.",
            "- This copy updates itself from its About page once releases are",
            "  published. To update by hand: get the new package, close Thoron,",
            "  and replace everything in this folder with the new package's",
        ]
        .map(String::from),
    );
    lines.push(format!("  files, except {PROFILE_DIR}. Keep {PROFILE_DIR}."));
    lines.extend(
        [
            "- To remove Thoron: close it and delete this folder.",
            "- Windows and the browser engine still leave a few traces on the PC,",
            "  such as some registry values. They are listed in",
            "  docs/release/PORTABLE.md of the source.",
            "- If the folder cannot be written (a write-protected drive), the",
            "  launcher says so and starts nothing.",
            "",
            "Source, licence and credits: https://github.com/KuchiSofts/thoron",
            "and chrome://credits in the browser.",
            "",
        ]
        .map(String::from),
    );
    lines.join("\r\n")
}

/// The processor a variant's programs are built for: ARM64 for win-arm64-*, x64 otherwise.
pub fn machine_of(variant: Option<&str>) -> u16 {
    if variant.is_some_and(|v| v.starts_with("win-arm64-")) {
        MACHINE_ARM64
    } else {
        MACHINE_X64
    }
}

/// Why the first bytes of a file are not a Windows program for `machine` (empty when they are). `window`: it must
/// be a window program (subsystem 2), which Windows starts without a console.
pub fn program_problems(head: Option<&[u8]>, name: &str, window: bool, machine_wanted: u16) -> Vec<String> {
    let Some(head) = head else {
        return vec![format!("{name} is missing")];
    };
    if head.len() < 64 || &head[..2] != b"MZ" {
        return vec![format!("{name} is not a Windows program: no MZ header")];
    }
    let at = u32::from_le_bytes([head[0x3C], head[0x3D], head[0x3E], head[0x3F]]) as usize;
    if at + 24 + 70 > head.len() || &head[at..at + 4] != b"PE\0\0" {
        return vec![format!("{name} is not a Windows program: no PE header")];
    }
    let word = |offset: usize| u16::from_le_bytes([head[at + offset], head[at + offset + 1]]);
    let (machine, flags, magic, subsystem) = (word(4), word(22), word(24), word(24 + 68));
    let mut out = Vec::new();
    let wanted = if machine_wanted == MACHINE_ARM64 {
        "ARM64"
    } else {
        "x64"
    };
    if machine != machine_wanted || magic != PE32_PLUS {
        out.push(format!(
            "{name} is not a program for {wanted} (machine 0x{machine:04x})"
        ));
    }
    if flags & EXECUTABLE == 0 || flags & LIBRARY != 0 {
        out.push(format!("{name} is a library or cannot be run, not a program"));
    }
    if window && subsystem != WINDOW_SUBSYSTEM {
        out.push(format!(
            "{name} must be a window program (subsystem 2, no console window), not subsystem {subsystem}"
        ));
    }
    out
}

fn head_of(path: &Path) -> Result<Option<Vec<u8>>, PortableError> {
    if !path.is_file() {
        return Ok(None);
    }
    let file = File::open(path).map_err(|e| PortableError(py::open_error(&e, path)))?;
    let mut out = Vec::new();
    file.take(HEAD as u64)
        .read_to_end(&mut out)
        .map_err(|e| PortableError(py::open_error(&e, path)))?;
    Ok(Some(out))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Why the launcher and the updater a package is made with may not go into it (empty when they may): they must be
/// built for the variant's processor.
pub fn parts_problems(launcher: &Path, updater: &Path, variant: Option<&str>) -> Result<Vec<String>, PortableError> {
    let machine = machine_of(variant);
    let mut out = program_problems(
        head_of(launcher)?.as_deref(),
        &format!("the launcher {}", name_of(launcher)),
        true,
        machine,
    );
    out.extend(program_problems(
        head_of(updater)?.as_deref(),
        &format!("the updater {}", name_of(updater)),
        false,
        machine,
    ));
    Ok(out)
}

/// Every file below `root` as a sorted relative path with `/`. A link is refused: it could lead anywhere.
pub fn files(root: &Path) -> Result<Vec<String>, PortableError> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(base) = stack.pop() {
        let Ok(entries) = fs::read_dir(&base) else { continue };
        let mut dirs = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                let rel = path.strip_prefix(root).unwrap_or(&path);
                return err(format!("{} is a link, not a file or a folder", rel.display()));
            }
            if path.is_dir() {
                dirs.push(path);
            } else {
                out.push(crate::elf_check::relative(&path, root));
            }
        }
        stack.extend(dirs.into_iter().rev());
    }
    out.sort();
    Ok(out)
}

pub fn browser_version(names: &[String]) -> Result<String, PortableError> {
    let versions: BTreeSet<String> = names
        .iter()
        .filter_map(|n| n.split_once('/').map(|(h, _)| h))
        .filter(|h| is_version(h))
        .map(String::from)
        .collect();
    if versions.len() != 1 {
        let list: Vec<String> = versions.into_iter().collect();
        let shown = if list.is_empty() {
            "none".to_string()
        } else {
            py::list(&list)
        };
        return err(format!(
            "one version folder is expected beside {PROGRAM}, found {shown}"
        ));
    }
    Ok(versions.into_iter().next().unwrap_or_default())
}

fn folded(names: &[String]) -> usize {
    names.iter().map(|n| py::casefold(n)).collect::<HashSet<_>>().len()
}

/// Why a browser folder (paths relative to it) may not be packaged (empty when it may). The build's Chrome-bin
/// folder has no updater (`with_updater` false); the package's version folder has it beside the browser.
pub fn source_problems(names: &[String], with_updater: bool) -> Vec<String> {
    let mut out: Vec<String> = package_audit::audit(names, "win")
        .into_iter()
        .map(|p| format!("package audit: {p}"))
        .collect();
    let has = |n: &str| names.iter().any(|x| x == n);
    if !has(PROGRAM) {
        out.push(format!(
            "{PROGRAM} is not at the top of the folder, where the launcher starts it"
        ));
    }
    if with_updater && !has(UPDATER) {
        out.push(format!("{UPDATER} is not beside {PROGRAM}"));
    }
    if !with_updater && has(UPDATER) {
        out.push(format!(
            "the browser folder already holds {UPDATER}; the package's updater is given with --updater"
        ));
    }
    match browser_version(names) {
        Ok(version) => {
            if !has(&format!("{version}/chrome.dll")) {
                out.push(format!("{version}/chrome.dll is missing"));
            }
        }
        Err(e) => out.push(e.0),
    }
    for n in names {
        if n.split('/').any(private) {
            out.push(format!("profile data or a leftover of a used browser: {n}"));
        }
    }
    if folded(names) != names.len() {
        out.push("two names differ only in upper and lower case".into());
    }
    out
}

/// How a package's file is read: its first bytes (None when it is not there), or an error that ends the audit.
pub type ReadHead<'a> = &'a mut dyn FnMut(&str) -> Result<Option<Vec<u8>>, String>;

/// The package audit hook: why a package (paths relative to its folder) may not ship (empty when it may).
///
/// `read(name)` gives the first bytes of one of its files. `variant` and `version`, when given, are what the
/// package must be (the name of its .zip says them). It covers what `package-audit --dir
/// <package>/Application/<version> --platform win` checks, and the package's own rules: only the launcher, the
/// readme, `variant` and the browser folder at the top; the launcher a window program for the variant's processor
/// (x64, or ARM64 for win-arm64-*), and the updater too; `variant` one of those the launcher knows; `current`
/// naming the one version folder there is; the updater beside the browser; no profile.
pub fn package_problems(
    names: &[String],
    read: ReadHead,
    variant: Option<&str>,
    version: Option<&str>,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let tops: BTreeSet<&str> = names.iter().map(|n| n.split('/').next().unwrap_or("")).collect();
    for top in tops.into_iter().filter(|t| !TOP.contains(t)) {
        let profile = if py::casefold(top) == py::casefold(PROFILE_DIR) {
            " (a package never carries a profile)"
        } else {
            ""
        };
        out.push(format!("not part of a package: {top}{profile}"));
    }
    let present: HashSet<&str> = names.iter().map(String::as_str).collect();
    for need in [README, VARIANT_FILE] {
        if !present.contains(need) {
            out.push(format!("{need} is missing"));
        }
    }
    let said = if present.contains(VARIANT_FILE) {
        read(VARIANT_FILE)?
    } else {
        None
    };
    let told = VARIANTS
        .iter()
        .find(|v| said.as_deref() == Some(&variant_text(v)[..]))
        .copied()
        .or(variant);
    let machine = machine_of(told);
    let launcher = if present.contains(LAUNCHER) {
        read(LAUNCHER)?
    } else {
        None
    };
    out.extend(program_problems(launcher.as_deref(), LAUNCHER, true, machine));
    if present.contains(VARIANT_FILE) {
        let known = VARIANTS.iter().any(|v| said.as_deref() == Some(&variant_text(v)[..]));
        if !known {
            out.push(format!(
                "{VARIANT_FILE} must be one of {} and a line feed, as the launcher reads it",
                VARIANTS.join(", ")
            ));
        } else if let Some(variant) = variant {
            if said.as_deref() != Some(&variant_text(variant)[..]) {
                let said = String::from_utf8_lossy(said.as_deref().unwrap_or_default()).into_owned();
                out.push(format!(
                    "{VARIANT_FILE} says {}, and the package is named for {variant}",
                    py::strip(&said)
                ));
            }
        }
    }
    let prefix = format!("{BROWSER_DIR}/");
    let inside: Vec<&str> = names.iter().filter_map(|n| n.strip_prefix(&prefix)).collect();
    let mut loose: Vec<&str> = inside
        .iter()
        .filter(|n| !n.contains('/') && **n != CURRENT)
        .copied()
        .collect();
    loose.sort();
    out.extend(
        loose
            .iter()
            .map(|n| format!("not part of a package: {BROWSER_DIR}/{n}")),
    );
    let folders: Vec<String> = inside
        .iter()
        .filter_map(|n| n.split_once('/').map(|(h, _)| h.to_string()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if folders.len() != 1 || !is_version(&folders[0]) {
        let shown = if folders.is_empty() {
            "none".to_string()
        } else {
            py::list(&folders)
        };
        out.push(format!(
            "one version folder is expected in {BROWSER_DIR}, found {shown}"
        ));
        return Ok(out);
    }
    let found = &folders[0];
    if !inside.contains(&CURRENT) {
        out.push(format!("{BROWSER_DIR}/{CURRENT} is missing"));
    } else if read(&format!("{prefix}{CURRENT}"))? != Some(current_text(found)) {
        out.push(format!(
            "{BROWSER_DIR}/{CURRENT} must name the version folder {found}, and nothing more"
        ));
    }
    if let Some(version) = version {
        if found != version {
            out.push(format!(
                "the version folder is {found}, and the package is named for {version}"
            ));
        }
    }
    let below: Vec<String> = inside
        .iter()
        .filter_map(|n| n.strip_prefix(&format!("{found}/")))
        .map(String::from)
        .collect();
    out.extend(
        source_problems(&below, true)
            .into_iter()
            .map(|p| format!("{BROWSER_DIR}/{found}: {p}")),
    );
    if let Ok(holds) = browser_version(&below) {
        if &holds != found {
            out.push(format!("the version folder {found} holds the browser {holds}"));
        }
    }
    if below.iter().any(|n| n == UPDATER) {
        let head = read(&format!("{prefix}{found}/{UPDATER}"))?;
        out.extend(program_problems(
            head.as_deref(),
            &format!("{BROWSER_DIR}/{found}/{UPDATER}"),
            false,
            machine,
        ));
    }
    if folded(names) != names.len() {
        out.push("two names in the package differ only in upper and lower case".into());
    }
    Ok(out)
}

fn zip_error(e: &ZipError) -> String {
    format!("the .zip cannot be read: {e}")
}

/// Why a portable .zip may not ship (empty when it may): its name, its entries, its checksums, and the package
/// inside it as `package_problems` judges it, with the variant and version of its name.
pub fn zip_problems(archive: &Path) -> Vec<String> {
    let name = name_of(archive);
    let named = zip_name_re()
        .captures(&name)
        .map(|c| (c[1].to_string(), c[2].to_string()));
    let mut out = Vec::new();
    if named.is_none() {
        out.push(format!("{name} is not named thoron-<version>-<variant>-portable.zip"));
    }
    let mut z = match zip::open(archive) {
        Ok(z) => z,
        Err(e) => {
            out.push(zip_error(&e));
            return out;
        }
    };
    match z.testzip() {
        Ok(Some(broken)) => out.push(format!("{broken} in the .zip does not match its checksum")),
        Ok(None) => {}
        Err(e) => {
            out.push(zip_error(&e));
            return out;
        }
    }
    let mut names = Vec::new();
    let mut seen = HashSet::new();
    let prefix = format!("{FOLDER}/");
    for info in z.infos.clone() {
        let entry = info.filename.clone();
        if !entry.starts_with(&prefix) || entry.contains('\\') || entry.split('/').any(|p| p == "..") {
            out.push(format!("the .zip holds {entry}, outside the one folder {FOLDER}"));
        } else if entry.ends_with('/') {
            out.push(format!(
                "the .zip holds a folder entry {entry}; a package's .zip holds files only"
            ));
        } else if seen.contains(&entry) {
            out.push(format!("the .zip holds {entry} twice"));
        } else {
            seen.insert(entry.clone());
            names.push(entry[prefix.len()..].to_string());
        }
    }
    names.sort();
    let mut read = |name: &str| -> Result<Option<Vec<u8>>, String> {
        let full = format!("{FOLDER}/{name}");
        let Some(info) = z.getinfo(&full).cloned() else {
            return Err(format!(
                "KeyError: \"There is no item named {} in the archive\"",
                py::repr(&full)
            ));
        };
        z.read(&info, Some(HEAD)).map(Some).map_err(|e| zip_error(&e))
    };
    let (variant, version) = match &named {
        Some((version, variant)) => (Some(variant.as_str()), Some(version.as_str())),
        None => (None, None),
    };
    match package_problems(&names, &mut read, variant, version) {
        Ok(found) => out.extend(found),
        Err(e) => out.push(e),
    }
    out
}

/// The audit of a package's files (`package_problems`).
pub type PackageProblems = fn(&[String], ReadHead, Option<&str>, Option<&str>) -> Result<Vec<String>, String>;

/// What the audits are; tests plant others.
pub struct Hooks {
    pub package_problems: PackageProblems,
    pub zip_problems: fn(&Path) -> Vec<String>,
}

impl Default for Hooks {
    fn default() -> Hooks {
        Hooks {
            package_problems,
            zip_problems,
        }
    }
}

/// `package_problems` for a package folder, or `zip_problems` for its .zip.
pub fn audit(package: &Path, variant: Option<&str>) -> Result<Vec<String>, PortableError> {
    audit_with(&Hooks::default(), package, variant)
}

pub fn audit_with(hooks: &Hooks, package: &Path, variant: Option<&str>) -> Result<Vec<String>, PortableError> {
    if package.is_file() {
        return Ok((hooks.zip_problems)(package));
    }
    let names = files(package)?;
    let mut read = |name: &str| head_of(&package.join(name)).map_err(|e| e.0);
    (hooks.package_problems)(&names, &mut read, variant, None).map_err(PortableError)
}

pub fn sha256_of(path: &Path) -> Result<String, PortableError> {
    sha256::file(path)
        .map(|d| sha256::hex(&d))
        .map_err(|e| PortableError(py::open_error(&e, path)))
}

/// The fixed time of every file. A time no file can have is Python's uncaught OverflowError (os.utime of a number
/// beyond time_t; between about the year 33658 and that, Python's own arithmetic on Windows gave other errors or
/// other times, which these programs do not copy).
fn times(epoch: i64) -> Result<FileTimes, PortableError> {
    let at = (epoch < i64::MAX)
        .then(|| UNIX_EPOCH.checked_add(Duration::from_secs(epoch.max(0) as u64)))
        .flatten()
        .ok_or_else(|| PortableError::uncaught("OverflowError: timestamp out of range for platform time_t"))?;
    Ok(FileTimes::new().set_accessed(at).set_modified(at))
}

fn create_new(path: &Path) -> Result<File, PortableError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| PortableError(py::os_error(&e, parent)))?;
    }
    File::options()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| PortableError(py::open_error(&e, path)))
}

/// A checked copy with the fixed time: what was read is what is in the package.
fn copy(src: &Path, dst: &Path, epoch: i64) -> Result<(), PortableError> {
    let mut input = File::open(src).map_err(|e| PortableError(py::open_error(&e, src)))?;
    let mut output = create_new(dst)?;
    let mut read = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = input
            .read(&mut buffer)
            .map_err(|e| PortableError(py::open_error(&e, src)))?;
        if n == 0 {
            break;
        }
        read.update(&buffer[..n]);
        output
            .write_all(&buffer[..n])
            .map_err(|e| PortableError(py::open_error(&e, dst)))?;
    }
    drop(output);
    if sha256_of(dst)? != sha256::hex(&read.finish()) {
        return err(format!("{} was not copied as it was read", name_of(dst)));
    }
    let file = File::options()
        .write(true)
        .open(dst)
        .map_err(|e| PortableError(py::os_error(&e, dst)))?;
    file.set_times(times(epoch)?)
        .map_err(|e| PortableError(py::os_error(&e, dst)))
}

fn write_file(dst: &Path, data: &[u8], epoch: i64) -> Result<(), PortableError> {
    let mut output = create_new(dst)?;
    output
        .write_all(data)
        .map_err(|e| PortableError(py::open_error(&e, dst)))?;
    output
        .set_times(times(epoch)?)
        .map_err(|e| PortableError(py::os_error(&e, dst)))
}

/// The package as a .zip with the one folder FOLDER inside: the same files give the same bytes.
pub fn write_zip(package: &Path, archive: &Path, epoch: i64) -> Result<(), PortableError> {
    // time.gmtime() of Windows' C runtime reads no time after 3001-01-01 07:59:59 UTC (OSError, caught)
    if epoch > 32_535_244_799 {
        return err("[Errno 22] Invalid argument");
    }
    let fail = |e: std::io::Error| PortableError(py::open_error(&e, archive));
    let mut z = zip::Writer::create(archive, true).map_err(fail)?;
    // a .zip holds no year after 2107: Python's zipfile failed packing the first header (uncaught struct.error)
    // and closed the .zip it had opened, empty
    if epoch >= 4_354_819_200 {
        z.close().map(drop).map_err(fail)?;
        return Err(PortableError::uncaught(
            "struct.error: 'H' format requires 0 <= number <= 65535",
        ));
    }
    for name in files(package)? {
        let mut info = ZipInfo::new(&format!("{FOLDER}/{name}"), zip::date_time(epoch)).map_err(PortableError)?;
        info.compress_type = zip::DEFLATED;
        info.create_system = 0; // the same on every system that builds it
        info.external_attr = 0x20; // a plain Windows file (Python would put its own value for 0)
        let path = package.join(&name);
        info.file_size = fs::metadata(&path)
            .map_err(|e| PortableError(py::os_error(&e, &path)))?
            .len();
        let mut source = File::open(&path).map_err(|e| PortableError(py::open_error(&e, &path)))?;
        z.write_from(info, &mut source).map_err(fail)?;
    }
    z.close().map(drop).map_err(fail)
}

/// What `build` made.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub version: String,
    pub package: PathBuf,
    pub files: usize,
    pub zip: Option<PathBuf>,
}

/// Make `dist`/ThoronPortable, and its .zip, from a build's Chrome-bin folder, its launcher and its updater; refuse
/// rather than repair.
pub fn build(
    chrome_bin: &Path,
    dist: &Path,
    variant: &str,
    launcher: &Path,
    updater: &Path,
    epoch: i64,
    zipped: bool,
) -> Result<Made, PortableError> {
    build_with(
        &Hooks::default(),
        chrome_bin,
        dist,
        variant,
        launcher,
        updater,
        epoch,
        zipped,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_with(
    hooks: &Hooks,
    chrome_bin: &Path,
    dist: &Path,
    variant: &str,
    launcher: &Path,
    updater: &Path,
    epoch: i64,
    zipped: bool,
) -> Result<Made, PortableError> {
    if !VARIANTS.contains(&variant) {
        return err(format!(
            "variant must be {} (those the launcher knows), got {}",
            VARIANTS.join(" or "),
            py::repr(variant)
        ));
    }
    if epoch < EPOCH {
        return err("a .zip cannot hold a time before 1980");
    }
    if !chrome_bin.is_dir() {
        return err("the browser folder is not there");
    }
    let mut problems = parts_problems(launcher, updater, Some(variant))?;
    let names = files(chrome_bin)?;
    problems.extend(source_problems(&names, false));
    // what an out folder used for one release after the other leaves in the build's browser folder: the manifest
    // of another version than the folder's own. Asked of a build before it is packaged, never of a made package
    if let Ok(version) = browser_version(&names) {
        problems.extend(package_audit::other_versions(&names, &version));
    }
    if !problems.is_empty() {
        return err(format!("the build may not be packaged: {}", problems.join("; ")));
    }
    let version = browser_version(&names)?;
    let package = dist.join(FOLDER);
    let archive = dist.join(zip_name(&version, variant));
    for target in [&package, &archive] {
        if target.exists() {
            return err(format!(
                "{} is already in the output folder; a package is never overwritten",
                name_of(target)
            ));
        }
    }
    let home = package.join(BROWSER_DIR).join(&version);
    let made = (|| -> Result<(), PortableError> {
        for name in &names {
            copy(&chrome_bin.join(name), &home.join(name), epoch)?;
        }
        copy(updater, &home.join(UPDATER), epoch)?;
        copy(launcher, &package.join(LAUNCHER), epoch)?;
        // .encode("ascii") of each text, as Python wrote them
        write_file(
            &package.join(BROWSER_DIR).join(CURRENT),
            &ascii(format!("{version}\n"))?,
            epoch,
        )?;
        write_file(&package.join(VARIANT_FILE), &ascii(format!("{variant}\n"))?, epoch)?;
        write_file(&package.join(README), &ascii(readme_text(&version, variant))?, epoch)?;
        let problems = audit_with(hooks, &package, Some(variant))?;
        if !problems.is_empty() {
            return err(format!("the package fails its audit: {}", problems.join("; ")));
        }
        if zipped {
            write_zip(&package, &archive, epoch)?;
            let z = zip::open(&archive).map_err(|e| PortableError(e.to_string()))?;
            let mut packed: Vec<(String, u64)> = z.infos.iter().map(|i| (i.filename.clone(), i.file_size)).collect();
            packed.sort();
            packed.dedup_by(|a, b| a.0 == b.0);
            let mut want = Vec::new();
            for n in files(&package)? {
                let path = package.join(&n);
                let size = fs::metadata(&path)
                    .map_err(|e| PortableError(py::os_error(&e, &path)))?
                    .len();
                want.push((format!("{FOLDER}/{n}"), size));
            }
            want.sort();
            if packed != want {
                return err("the .zip does not hold the package's files");
            }
            let problems = audit_with(hooks, &archive, None)?;
            if !problems.is_empty() {
                return err(format!("the .zip fails its audit: {}", problems.join("; ")));
            }
        }
        Ok(())
    })();
    if let Err(e) = made {
        // Python removed what it had written only for the errors it caught
        if !e.is_uncaught() {
            let _ = fs::remove_dir_all(&package);
            let _ = fs::remove_file(&archive);
        }
        return Err(e);
    }
    Ok(Made {
        version,
        package,
        files: names.len() + 5,
        zip: zipped.then_some(archive),
    })
}

const COMMANDS: &[(&str, &str)] = &[("build", ""), ("audit", "")];

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with(&Hooks::default(), argv, out, err)
}

pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let prog = "thoron-release portable";
    let parser = Parser::with_commands(prog, DOC, "cmd", COMMANDS, |cmd: &str| {
        if cmd == "audit" {
            vec![Opt::value("--package")
                .required()
                .help("a ThoronPortable folder, or its .zip")]
        } else {
            vec![
                Opt::value("--chrome-bin")
                    .required()
                    .help("the build's Chrome-bin folder"),
                Opt::value("--launcher")
                    .required()
                    .help("the build's thoron_launcher.exe"),
                Opt::value("--updater").required().help("the build's thoron_update.exe"),
                Opt::value("--dist").required().help("where the package is written"),
                Opt::value("--variant").required().choices(VARIANTS),
                Opt::value("--epoch")
                    .int()
                    .help("the time every file gets, in seconds since 1970 (UTC)"),
                Opt::flag("--no-zip"),
            ]
        }
    });
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let cmd = a.get("cmd").unwrap_or_default().to_string();
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let fail = |err: &mut dyn Write, e: PortableError| {
        if e.is_uncaught() {
            let _ = writeln!(err, "{e}");
            return 1;
        }
        let _ = writeln!(err, "portable: {e}");
        2
    };
    if cmd == "audit" {
        let package = path("--package");
        let problems = if package.exists() {
            match audit_with(hooks, &package, None) {
                Ok(problems) => problems,
                Err(e) => return fail(err, e),
            }
        } else {
            vec!["the package is not there".to_string()]
        };
        for problem in &problems {
            let _ = writeln!(err, "portable: {problem}");
        }
        let verdict = if problems.is_empty() {
            "OK".to_string()
        } else {
            format!("{} problem(s)", problems.len())
        };
        let _ = writeln!(out, "portable audit: {verdict}");
        return if problems.is_empty() { 0 } else { 1 };
    }
    let variant = a.get("--variant").unwrap_or_default();
    let made = match build_with(
        hooks,
        &path("--chrome-bin"),
        &path("--dist"),
        variant,
        &path("--launcher"),
        &path("--updater"),
        a.int("--epoch").unwrap_or(EPOCH),
        !a.flag("--no-zip"),
    ) {
        Ok(made) => made,
        Err(e) => return fail(err, e),
    };
    let _ = writeln!(
        out,
        "portable: {FOLDER} ({} files, Thoron {}, {variant})",
        made.files, made.version
    );
    if let Some(archive) = &made.zip {
        let size = fs::metadata(archive).map(|m| m.len()).unwrap_or(0);
        let sha = match sha256_of(archive) {
            Ok(sha) => sha,
            Err(e) => return fail(err, e),
        };
        let _ = writeln!(out, "portable: {} ({size} bytes, sha256 {sha})", name_of(archive));
    }
    0
}
