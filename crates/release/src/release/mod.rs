// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Release script (ROADMAP P2.12, P3.2): checks, packages, signs and publishes one Thoron build as a draft.
//!
//! - `prepare` checks the build before anything is packaged and stops on any problem (the release args, the
//!   version, the installer's contents, Thoron's own version, the source record, the portable package, the
//!   credits, the changelog, the wiki, the evidence of the QA checks and what the release before it still
//!   owes), then fills the release folder: the packages, SHA256SUMS, the notes, the licence bundle, and with
//!   their keys the minisign signature, the signed update manifest and Thoron adblock's signed resources. It
//!   also writes the release's follow-up record into the repository: the long measurements that follow the
//!   release (`follow_up`).
//! - `combine` makes one release folder from the folders `prepare` made for several variants of one build.
//! - `publish` creates the GitHub release, always as a draft, once the folder is whole and signed.
//!
//! A private key is read from the file named on the command line and from nowhere else. It is never written,
//! printed or copied, and a key file inside the repository, the build tree or the release folder is refused.
//! The full text is in `doc/release.txt`, the program's `--help`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use thoron_update_manifest as mf;

use crate::{changelog, package_audit, portable, py, run, version};
use thoron_common::pyargs::{Command, Namespace, Opt, Parser};
use thoron_common::pyjson::Value;

mod build_paths;
pub mod follow_up;
mod gates;
mod package;
mod publish;
mod tools;

pub use build_paths::*;
pub use gates::*;
pub use package::*;
pub use publish::*;
pub use tools::*;

pub const DOC: &str = include_str!("../doc/release.txt");
/// The program's name and command, as its messages and its help name it.
pub const PROG: &str = "thoron-release release";

/// The installer the build writes (chrome/installer/mini_installer/BUILD.gn): `thoron_mini_installer.exe`, or
/// with the variant's label in the name (`thoron_AVX2_mini_installer.exe`, `thoron_ARM64_installer.exe`);
/// `mini_installer.exe` is what a build without Thoron's names writes. On Linux, the .deb
/// chrome/installer/linux:stable_deb writes (ROADMAP P2.9).
pub const INSTALLERS: &[(&str, &[&str])] = &[
    ("win", &["thoron_*installer.exe", "mini_installer.exe"]),
    ("linux", &["thoron-browser_*.deb"]),
];
/// The updater's command line in a Linux build's out dir, put beside the program in the portable package.
pub const LINUX_UPDATER: &str = "thoron_update";
pub const SYMBOLS_SUFFIX: &str = "-symbols";
/// In the out dir: what the installer's chrome.7z holds.
pub const CHROME_BIN: &str = "Chrome-bin";
/// The GPL text in the build tree: the file the browser's chrome://credits page is made from.
pub const GPL_TEXT: &str = "third_party/thoron_notices/LICENSE.GPL-3.0";
pub const GPL_MARKS: [&str; 3] = [
    "GNU GENERAL PUBLIC LICENSE",
    "Version 3, 29 June 2007",
    "END OF TERMS AND CONDITIONS",
];
/// The GPL text's name in the licence bundle.
pub const GPL_NAME: &str = "GPL-3.0.txt";
pub const PATCH_INVENTORY: &str = "docs/legal/PATCH_LICENSES.md";
/// The licence bundle of a release: these files of the repository beside the GPL text, in one folder.
pub const LICENCE_FILES: [(&str, &str); 4] = [
    ("LICENSE.md", "LICENSE.md"),
    ("NOTICE", "NOTICE"),
    ("CREDITS.md", "CREDITS.md"),
    ("PATCH_LICENSES.md", PATCH_INVENTORY),
];
pub const LICENCE_FOLDER: &str = "licenses";
/// Whose contributors CREDITS.md lists.
pub const UPSTREAM_REPO: &str = "Alex313031/thorium";
/// The wiki page that names the newest version.
pub const WIKI_VERSIONS: &str = "Versions.md";
/// The packages of a release are its GitHub assets.
pub const MANIFEST_HOSTS: [&str; 1] = ["github.com"];
/// Thoron adblock's resources as the build writes them into the out dir.
pub const ADBLOCK_RESOURCES: &str = "thoron_adblock_resources.json";
/// As copies of Thoron ask for it.
pub const ADBLOCK_BUNDLE: &str = "thoron_adblock_resources.signed";
/// The release whose asset the bundle is.
pub const ADBLOCK_TAG: &str = "adblock-resources";
pub const REQUIRED: [(&str, &str); 3] = [
    ("SHA256SUMS", "checksums"),
    ("SHA256SUMS.minisig", "signature"),
    ("NOTES.md", "notes"),
];
/// Not files of the draft: the notes are its text, and the bundle goes to its own release, by hand.
pub const NOT_UPLOADED: [&str; 2] = ["NOTES.md", ADBLOCK_BUNDLE];
/// What a release folder holds besides the files SHA256SUMS lists.
pub const UNLISTED: [&str; 6] = [
    "SHA256SUMS",
    "SHA256SUMS.minisig",
    "NOTES.md",
    mf::MANIFEST_NAME,
    mf::SIGNATURE_NAME,
    ADBLOCK_BUNDLE,
];
/// Made again for a combined release as a whole; everything else is taken over as it is.
pub const REMADE: [&str; 5] = [
    "SHA256SUMS",
    "SHA256SUMS.minisig",
    "NOTES.md",
    mf::MANIFEST_NAME,
    mf::SIGNATURE_NAME,
];
pub const RELEASE_BANNER: &str = "branding/thoron/social/thoron-release-banner.png";
pub const MINISIGN_PUBLIC: &str = "docs/release/keys/minisign.pub";
/// The full soak test of a release (ROADMAP Q.4). It follows the release: the release's follow-up record owes it,
/// and the next release waits for it.
pub const SOAK_HOURS: f64 = 8.0;
/// The soak test a release needs before it is published: a short run of the same build.
pub const SHORT_SOAK_HOURS: f64 = 1.0;
/// The first release that goes out before its long measurements and owes them afterwards (`follow_up`). Older
/// releases passed every gate before they were published and owe nothing.
pub const FOLLOW_UP_SINCE: &str = "0.1.10";
/// The first release whose page loads follow it (ROADMAP Q.11): the first one that has a run of the release before
/// it to be compared with.
pub const PAGE_LOAD_SINCE: &str = "0.1.11";
/// ROADMAP P4.1: deltas from each of the previous 3 releases.
pub const MOST_DELTAS: usize = 3;
/// ROADMAP P3.19, P2.29: the x64 online installer (from the SSE4.2 build in a multi-variant release) and the
/// native ARM64 online installer.
pub const SETUP: &str = "ThoronSetup.exe";
pub const SETUP_ARM64: &str = "ThoronSetup-arm64.exe";

/// The release file name of ThoronSetup for `variant`: x64 variants ship `ThoronSetup.exe` (one binary, from the
/// SSE4.2 build so it runs on every x64 CPU and installs AVX2 or SSE4.2 as appropriate); Windows ARM64 ships its
/// own native `ThoronSetup-arm64.exe` so `combine` carries both without conflict (ROADMAP P2.29).
pub fn setup_file_name(variant: &str) -> &'static str {
    if variant == "win-arm64-armv8" {
        SETUP_ARM64
    } else {
        SETUP
    }
}
/// The English strings of a Thoron build name Thoron where Chromium names itself (upstream's string step and
/// Thoron's identity step have run; the drill of 2026-11-17 built a browser without the first, which called
/// itself Chromium), and none of the About page's lines name Chromium.
pub const BRANDED_STRINGS: [&[u8]; 3] = [
    b"About Thoron",
    b"Thoron is up to date",
    b"Relaunch Thoron to finish updating",
];
pub const UNBRANDED_STRINGS: [&[u8]; 3] = [b"About Chromium", b"Chromium is up to date", b"Updating Chromium"];
/// The About page names the Chromium the build is based on; renamed, it would claim a "Thoron 159" that is not.
pub const MISNAMED_BASE: [&[u8]; 2] = [b"Based on Thoron", b"Based on Thorium"];
/// The public half of the published test key of the updater: only builds for tests trust it.
pub const TEST_UPDATE_KEY: &[u8] = b"9i/S9Os0cVBrrPIeJJEiTNqJucILUa97MBNquyuERHM=";
/// What only the build of ThoronSetup for tests holds: its switches and the published test key. Not
/// `program-folder`: the released Setup takes it with `--way-back` since P3.27.
pub const SETUP_TEST_MARKS: [&[u8]; 7] = [
    b"from-folder",
    b"assume-cpu",
    b"message-file",
    b"assume-metered",
    b"fail-first-looks",
    b"pause-before-launch",
    b"9i/S9Os0cVBrrPIeJJEiTNqJucILUa97MBNquyuERHM=",
];

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a valid pattern"))
}

// Python's `re.match(... $)`: a line end may follow at the very end.
fn variant_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^(win|linux)-(x64|arm64)-[a-z0-9]+\n?\z")
}

fn gh_repo_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+\n?\z")
}

fn sum_line_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^([0-9a-f]{64})  ([A-Za-z0-9._+~-]+)\n?\z")
}

fn commit_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^[0-9a-f]{40}\n?\z")
}

fn buildinfo_name_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    regex(&R, r"^BUILDINFO-([0-9.]+)-([a-z0-9-]+)\.json\n?\z")
}

/// The builds a release folder holds, by its build records (BUILDINFO-<build>-<variant>.json): the build and the
/// variant each names.
fn held_builds(dist: &Path) -> Vec<(String, String)> {
    glob(dist, "BUILDINFO-*.json")
        .iter()
        .filter_map(|path| {
            buildinfo_name_re()
                .captures(&name_of(path))
                .map(|found| (found[1].to_string(), found[2].to_string()))
        })
        .collect()
}

/// The variants a release folder holds a build of.
fn held_variants(dist: &Path) -> Vec<String> {
    held_builds(dist).into_iter().map(|(_, variant)| variant).collect()
}

/// Whether `variant` looks like win-x64-avx2 (the release's own check, which the manifest's tests share).
pub fn is_variant(variant: &str) -> bool {
    variant_re().is_match(variant)
}

/// Whether a text is a whole commit hash.
pub fn is_commit(text: &str) -> bool {
    commit_re().is_match(text)
}

// --- errors ----------------------------------------------------------------------------------------------------

/// Why a step stopped: what the Python tool's `main` printed after `release: `, with exit status 2.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// ReleaseError, and the other refusals the program says in one line (a version, the notes, a package).
    Release(String),
    /// The update manifest's ManifestError, SignatureError and ValueError.
    Manifest(mf::Error),
    /// OSError: its text, its class (FileExistsError, ...) and, for a file that is not there, its name.
    Os {
        text: String,
        class: &'static str,
        filename: Option<String>,
    },
    /// An exception the Python script did not catch (KeyError, ...): its traceback's last line, exit status 1.
    Crash(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Release(text) | Error::Crash(text) => f.write_str(text),
            Error::Manifest(error) => write!(f, "{error}"),
            Error::Os { text, filename, .. } => match filename {
                Some(name) => write!(f, "{text} ({name})"),
                None => f.write_str(text),
            },
        }
    }
}

impl Error {
    /// The error's own text, as `str(exc)` gives it (main adds the name of a missing file).
    pub fn text(&self) -> String {
        match self {
            Error::Os { text, .. } => text.clone(),
            other => other.to_string(),
        }
    }
}

impl From<mf::Error> for Error {
    fn from(error: mf::Error) -> Error {
        match error {
            mf::Error::Os(text) => Error::Os {
                class: class_of(&text),
                text,
                filename: None,
            },
            other => Error::Manifest(other),
        }
    }
}

/// A ReleaseError.
pub fn refuse<T>(text: impl Into<String>) -> Result<T, Error> {
    Err(Error::Release(text.into()))
}

/// The class of an OSError from its text: FileNotFoundError, PermissionError, FileExistsError or OSError.
pub fn class_of(text: &str) -> &'static str {
    let starts = |prefixes: &[&str]| prefixes.iter().any(|p| text.starts_with(p));
    if starts(&["[Errno 2]", "[WinError 2]", "[WinError 3]"]) {
        "FileNotFoundError"
    } else if starts(&["[Errno 13]", "[WinError 5]"]) {
        "PermissionError"
    } else if starts(&["[Errno 17]", "[WinError 80]", "[WinError 183]"]) {
        "FileExistsError"
    } else if starts(&["[Errno 21]"]) {
        "IsADirectoryError"
    } else if starts(&["[Errno 20]", "[WinError 267]"]) {
        "NotADirectoryError"
    } else {
        "OSError"
    }
}

fn os_from_text(text: String, path: Option<&Path>) -> Error {
    let class = class_of(&text);
    let filename = (class == "FileNotFoundError").then(|| path.map(py::path_str)).flatten();
    Error::Os { text, class, filename }
}

/// An error of `open()` (reading or writing a file) as Python says it.
pub fn open_error(error: &io::Error, path: &Path) -> Error {
    os_from_text(py::open_error(error, path), Some(path))
}

/// An error of one of `os`'s calls (a folder listed, made or removed) as Python says it.
pub fn os_error(error: &io::Error, path: &Path) -> Error {
    os_from_text(py::os_error(error, path), Some(path))
}

/// An OSError from the text another tool gave for it.
pub fn os_text(text: String, path: Option<&Path>) -> Error {
    os_from_text(text, path)
}

/// `Path.read_text(encoding="utf-8")` (`utf-8-sig` with `sig`): the OSError, or the UnicodeDecodeError's text.
pub fn read_text(path: &Path, sig: bool) -> Result<String, Error> {
    py::read_text(path, sig).map_err(|e| match e {
        py::ReadError::Os(text) => os_from_text(text, Some(path)),
        py::ReadError::Decode(text) => Error::Release(text),
    })
}

/// `Path.read_bytes()`.
pub fn read_bytes(path: &Path) -> Result<Vec<u8>, Error> {
    fs::read(path).map_err(|e| open_error(&e, path))
}

/// `Path.write_text(text, encoding="utf-8", newline="\n")`.
pub fn write_lf(path: &Path, text: &str) -> Result<(), Error> {
    fs::write(path, text).map_err(|e| open_error(&e, path))
}

/// The name of a path (its last part), as `Path.name` gives it.
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `str(path)`.
pub fn shown(path: &Path) -> String {
    py::path_str(path)
}

/// A path's parent as `Path.parent` gives it: `.` for a bare name.
pub fn parent_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// The parts of a path as pathlib compares and sorts them: without regard to case on Windows.
pub use thoron_common::paths::sort_key as path_key;

/// `sorted(paths)`.
pub use thoron_common::paths::sort_paths;

/// `fnmatch` of one name against a pattern of `*` and `?`, as pathlib's glob matches it (without regard to case
/// on Windows).
pub fn fnmatch(name: &str, pattern: &str) -> bool {
    let fold = |s: &str| -> Vec<char> {
        if cfg!(windows) {
            s.to_lowercase().chars().collect()
        } else {
            s.chars().collect()
        }
    };
    let (name, pattern) = (fold(name), fold(pattern));
    let (mut n, mut p) = (0usize, 0usize);
    let (mut star, mut mark) = (None::<usize>, 0usize);
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            n += 1;
            p += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some(p);
            mark = n;
            p += 1;
        } else if let Some(s) = star {
            p = s + 1;
            mark += 1;
            n = mark;
        } else {
            return false;
        }
    }
    while p < pattern.len() && pattern[p] == '*' {
        p += 1;
    }
    p == pattern.len()
}

/// `folder.glob(pattern)` for a pattern without folders, sorted as `sorted()` sorts paths. A folder that cannot
/// be read has nothing in it.
pub fn glob(folder: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| fnmatch(&e.file_name().to_string_lossy(), pattern))
                .map(|e| folder.join(e.file_name()))
                .collect()
        })
        .unwrap_or_default();
    sort_paths(&mut found);
    found
}

/// `sorted(folder.iterdir())`.
pub fn iterdir(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = fs::read_dir(folder).map_err(|e| os_error(&e, folder))?;
    let mut found: Vec<PathBuf> = entries.flatten().map(|e| folder.join(e.file_name())).collect();
    sort_paths(&mut found);
    Ok(found)
}

/// `folder.exists() and any(folder.iterdir())`.
pub fn not_empty(folder: &Path) -> Result<bool, Error> {
    if !folder.exists() {
        return Ok(false);
    }
    let mut entries = fs::read_dir(folder).map_err(|e| os_error(&e, folder))?;
    Ok(entries.next().is_some())
}

/// `Path.mkdir(parents=True, exist_ok=True)`.
pub fn make_dirs(folder: &Path) -> Result<(), Error> {
    fs::create_dir_all(folder).map_err(|e| os_error(&e, folder))
}

/// `shutil.copy2`: the bytes and the time of the last change.
pub fn copy2(source: &Path, target: &Path) -> Result<(), Error> {
    fs::copy(source, target).map_err(|e| open_error(&e, if source.is_file() { target } else { source }))?;
    if let Ok(modified) = fs::metadata(source).and_then(|m| m.modified()) {
        if let Ok(file) = fs::OpenOptions::new().write(true).open(target) {
            let _ = file.set_modified(modified);
        }
    }
    Ok(())
}

/// `shutil.copytree(source, target)`: the target must not exist yet.
pub fn copytree(source: &Path, target: &Path) -> Result<(), Error> {
    fs::create_dir_all(parent_of(target)).map_err(|e| os_error(&e, target))?;
    fs::create_dir(target).map_err(|e| os_error(&e, target))?;
    for path in iterdir(source)? {
        let to = target.join(name_of(&path));
        if path.is_dir() {
            copytree(&path, &to)?;
        } else {
            copy2(&path, &to)?;
        }
    }
    Ok(())
}

/// `shutil.rmtree(folder)`.
pub fn rmtree(folder: &Path) -> Result<(), Error> {
    fs::remove_dir_all(folder).map_err(|e| os_error(&e, folder))
}

/// The SHA-256 of a file, as hex.
pub fn sha256_file(path: &Path) -> Result<String, Error> {
    thoron_common::sha256::file(path)
        .map(|d| thoron_common::sha256::hex(&d))
        .map_err(|e| open_error(&e, path))
}

/// A file that must not exist yet, byte for byte (Python's `open(path, "xb")`).
pub fn write_new(path: &Path, content: &[u8]) -> Result<PathBuf, Error> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| open_error(&e, path))?;
    if let Err(e) = file.write_all(content) {
        drop(file);
        let _ = fs::remove_file(path); // nothing half written stays
        return Err(open_error(&e, path));
    }
    Ok(path.to_path_buf())
}

/// At most `limit` bytes of a file.
pub fn read_at_most(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    use std::io::Read;
    let file = fs::File::open(path).map_err(|e| open_error(&e, path))?;
    let mut out = Vec::new();
    file.take(limit as u64)
        .read_to_end(&mut out)
        .map_err(|e| open_error(&e, path))?;
    Ok(out)
}

/// Whether `needle` is in `haystack`.
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return true;
    }
    let first = needle[0];
    let mut at = 0;
    while at + needle.len() <= haystack.len() {
        match haystack[at..=haystack.len() - needle.len()]
            .iter()
            .position(|b| *b == first)
        {
            None => return false,
            Some(skip) => {
                at += skip;
                if &haystack[at..at + needle.len()] == needle {
                    return true;
                }
                at += 1;
            }
        }
    }
    false
}

/// `str(value)` of a JSON value that may be missing, as an f-string writes it.
pub fn py_str(value: Option<&Value>) -> String {
    value.map_or_else(|| "None".into(), Value::py_str)
}

/// The class of the exception Python raised for an I/O error.
pub fn io_class(error: &io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::NotFound => "FileNotFoundError",
        io::ErrorKind::PermissionDenied => "PermissionError",
        io::ErrorKind::AlreadyExists => "FileExistsError",
        _ => "OSError",
    }
}

/// The class of the exception behind an Error, as `type(exc).__name__` names it.
pub fn class_name(error: &Error) -> &'static str {
    match error {
        Error::Release(_) => "ReleaseError",
        Error::Manifest(mf::Error::Manifest(_)) => "ManifestError",
        Error::Manifest(mf::Error::Signature(_)) => "SignatureError",
        Error::Manifest(mf::Error::Version(_)) => "VersionError",
        Error::Manifest(_) => "ValueError",
        Error::Os { class, .. } => class,
        Error::Crash(text) => ["KeyError", "AttributeError", "TypeError", "IndexError"]
            .into_iter()
            .find(|class| text.starts_with(class))
            .unwrap_or("Exception"),
    }
}

// --- what the tests change ---------------------------------------------------------------------------------------

/// Everything the program asks of the world outside: the clock, the key files, git, gh, 7-Zip, and the calls the
/// tests make fail. `Hooks::default()` is the real world.
pub struct Hooks<'a> {
    /// `time.time()`, in whole seconds.
    pub now: Box<dyn Fn() -> i64 + 'a>,
    /// The manifest tool's `read_private_key`: a key file read.
    pub read_private_key: KeyRead<'a>,
    /// The commits of a repository since a tag (git log), for the notes.
    pub log: GitLog<'a>,
    /// Thoron's patches added, removed and changed since a tag (git diff), for the notes.
    pub patches: PatchDiff<'a>,
    /// The repository's tags (git tag).
    pub release_tags: Tags<'a>,
    /// Upstream's contributors as GitHub lists them (gh, read only); the error is the Python exception's class.
    pub fetch_contributors: Contributors<'a>,
    /// The tags of the releases GitHub lists as published for a repository (gh, read only), drafts left out.
    pub published_tags: Published<'a>,
    /// The docs linter's list of private strings.
    pub private_strings_file: Box<dyn Fn() -> PathBuf + 'a>,
    /// What an archive holds, listed with 7-Zip: (archive, 7-Zip).
    pub list_archive: ArchiveList<'a>,
    /// The release args' check of an args.gn text for a platform.
    pub check_args: ArgsCheck<'a>,
    /// The `gh` command that creates the draft.
    pub gh: Gh<'a>,
    /// The manifest tool's `sign`.
    pub sign_manifest: ManifestSign<'a>,
    /// The manifest tool's `verify` of what was just written.
    pub verify_manifest: ManifestVerify<'a>,
    /// Thoron adblock's `verify` of a signed copy.
    pub verify_adblock: AdblockVerify<'a>,
    /// The portable package's `build`: (browser folder, release folder, variant, launcher, updater).
    pub build_portable: PortableBuild<'a>,
    /// The Authenticode signing command (--authenticode-command), run with the files to sign.
    pub signing_run: SigningCommand<'a>,
    /// Windows' check that files are signed, trusted and timestamped: the files that are not, with why.
    pub check_signatures: SignaturesCheck<'a>,
    /// A program of the tools archive run with `--help` (ROADMAP R.2).
    pub tool_help: ToolHelp<'a>,
}

pub type SigningCommand<'a> = Box<dyn Fn(&[String]) -> Result<run::Done, String> + 'a>;
pub type SignaturesCheck<'a> = Box<dyn Fn(&[PathBuf]) -> Result<Vec<(PathBuf, String)>, String> + 'a>;
pub type KeyRead<'a> = Box<dyn Fn(&Path) -> Result<[u8; 32], mf::Error> + 'a>;
pub type GitLog<'a> = Box<dyn Fn(&Path, &str) -> Result<Vec<changelog::Commit>, String> + 'a>;
pub type PatchDiff<'a> = Box<dyn Fn(&Path, &str) -> Result<[(String, Vec<String>); 3], String> + 'a>;
pub type Tags<'a> = Box<dyn Fn(&Path) -> Result<Vec<String>, String> + 'a>;
pub type Contributors<'a> = Box<dyn Fn(&str) -> Result<Vec<Value>, String> + 'a>;
pub type Published<'a> = Box<dyn Fn(&str) -> Result<Vec<String>, String> + 'a>;
pub type ArchiveList<'a> = Box<dyn Fn(&Path, &str) -> Result<Vec<String>, String> + 'a>;
pub type ArgsCheck<'a> = Box<dyn Fn(&str, &str) -> Result<Vec<String>, String> + 'a>;
pub type Gh<'a> = Box<dyn Fn(&[String]) -> Result<(), Error> + 'a>;
pub type ManifestSign<'a> = Box<dyn Fn(&[u8], &[u8], &[u8], &mf::Hosts, i64) -> Result<Vec<u8>, mf::Error> + 'a>;
pub type ManifestVerify<'a> = Box<dyn Fn(&[u8], &[u8], &[u8], &mf::Hosts) -> Result<Value, mf::Error> + 'a>;
pub type AdblockVerify<'a> = Box<dyn Fn(&str, &[u8]) -> Option<String> + 'a>;
pub type PortableBuild<'a> =
    Box<dyn Fn(&Path, &Path, &str, &Path, &Path) -> Result<portable::Made, portable::PortableError> + 'a>;

/// The contributors asked from GitHub with gh; the error is the class of what Python's call raised.
pub fn fetch_contributors(repo: &str) -> Result<Vec<Value>, String> {
    // `type(exc).__name__`: subprocess.CalledProcessError and json.decoder.JSONDecodeError by their own names
    thoron_credits::fetch(repo).map_err(|error| error.class.rsplit('.').next().unwrap_or_default().to_string())
}

/// A program run as `subprocess.run(command, check=True)`, its output on this program's own.
pub fn run_checked(command: &[String]) -> Result<(), Error> {
    let status = std::process::Command::new(&command[0])
        .args(&command[1..])
        .status()
        .map_err(|e| {
            let text = run::spawn_error(&e, &command[0]);
            let class = io_class(&e);
            let filename = (cfg!(unix) && class == "FileNotFoundError").then(|| command[0].clone());
            Error::Os { text, class, filename }
        })?;
    if !status.success() {
        // Python's returncode: unsigned on Windows (a crash is 3221225477), minus the signal on Unix
        let code = run::Done {
            code: run::status_code(status),
            stdout: Vec::new(),
            stderr: Vec::new(),
        }
        .returncode();
        return refuse(run::called_process_error(command, code));
    }
    Ok(())
}

fn clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Default for Hooks<'_> {
    fn default() -> Self {
        Hooks {
            now: Box::new(clock),
            read_private_key: Box::new(mf::read_private_key),
            log: Box::new(changelog::log),
            patches: Box::new(changelog::overlay_changes),
            release_tags: Box::new(version::release_tags),
            fetch_contributors: Box::new(fetch_contributors),
            published_tags: Box::new(version::published_tags),
            private_strings_file: Box::new(thoron_docs::check::private_strings_file),
            list_archive: Box::new(package_audit::list_archive),
            check_args: Box::new(|text, platform| {
                thoron_build::release_args::check(text, platform).map_err(|f| f.message)
            }),
            gh: Box::new(run_checked),
            sign_manifest: Box::new(mf::sign),
            verify_manifest: Box::new(mf::verify),
            verify_adblock: Box::new(thoron_adblock_resources::verify),
            build_portable: Box::new(|chrome_bin, dist, variant, launcher, updater| {
                portable::build(chrome_bin, dist, variant, launcher, updater, portable::EPOCH, true)
            }),
            signing_run: Box::new(real_signing_run),
            check_signatures: Box::new(real_signature_check),
            tool_help: Box::new(real_tool_help),
        }
    }
}

/// The hosts a release's manifest may name.
pub fn manifest_hosts() -> mf::Hosts {
    mf::Hosts::new(&MANIFEST_HOSTS).expect("github.com is a host")
}

// --- the command line ------------------------------------------------------------------------------------------

const COMMANDS: [(&str, &str); 3] = [
    ("prepare", ""),
    (
        "combine",
        "one release from several single-variant release folders of one build",
    ),
    ("publish", ""),
];

fn prepare_parser() -> Parser {
    let mut parser = Parser::new(
        format!("{PROG} prepare"),
        "",
        vec![
            Opt::value("--src").required(),
            Opt::value("--out").required(),
            Opt::value("--buildinfo").required(),
            Opt::value("--dist").required(),
            Opt::value("--repo").required(),
            Opt::value("--platform").required(),
            Opt::value("--variant").required(),
            Opt::value("--previous").required(),
            Opt::value("--since").required(),
            Opt::value("--chromium-old").required(),
            Opt::value("--sevenzip").help(
                "7-Zip, to list the installer's contents; default: the one in the Chromium tree \
                 (third_party/lzma_sdk), else 7z on the PATH",
            ),
            Opt::value("--chrome-bin").help(
                "the build's browser folder, which becomes the portable package; default: Chrome-bin in the out dir",
            ),
            Opt::value("--launcher")
                .help("the portable package's launcher; default: thoron_launcher.exe in the out dir"),
            Opt::value("--updater").help(
                "the updater put beside the browser in the portable package; default: thoron_update.exe in the out dir",
            ),
            Opt::append("--delta-from").help(
                "an older release's browser folder (Chrome-bin) to make a delta package from; up to 3 times \
                 (ROADMAP P4.1)",
            ),
            Opt::append("--installed-delta-from").help(
                "an older release's folder as published (its portable package and installer) to make an installed \
                 copy's delta from; up to 3 times (ROADMAP P4.1)",
            ),
            Opt::value("--zucchini").help("Chromium's zucchini.exe; default: the one in the out dir"),
            Opt::value("--tools").help(
                "the folder of the tools a person runs beside Thoron (thoron-detect, thoron-import-profile, \
                 thoron-sessions, thoron-firefox-sessions, thoron-chrome-passwords, and on Windows \
                 thoron-adopt-portable and thoron-exe-rename), built with cargo build --release --locked for the \
                 variant's processor; they go into thoron-<version>-<platform>-<arch>-tools.zip (.tar.xz on \
                 Linux), listed in SHA256SUMS; without it no such archive is made (ROADMAP R.2)",
            ),
            Opt::flag("--without-setup").help(
                "leave ThoronSetup.exe out of this variant's folder: each build makes its own, so in a release of \
                 several variants only one of them carries it (ROADMAP P2.29)",
            ),
            Opt::value("--contributors").help(
                "a saved list of upstream's contributors, as thoron-credits --from-json reads it; default: ask \
                 GitHub (read only)",
            ),
            Opt::value("--minisign-key"),
            Opt::value("--authenticode-command").help(
                "a file holding the Authenticode signing command as a JSON list (thoron-release authenticode sign \
                 ...), the same file the installer was built with (thoron_authenticode_command_file); Windows \
                 releases only (ROADMAP S.8)",
            ),
            Opt::value("--security").help("security.json: the fixes the notes name"),
            Opt::value("--highlights").help("a hand-written opening of the notes"),
            Opt::value("--perf-report").help(
                "before-and-after speed report in docs/perf/ linked from the release notes (ROADMAP Q.9); its title \
                 names this release, as thoron-qa-browser update-perf --after-label \"Thoron <version>\" writes it; \
                 without it the release owes the report afterwards (thoron-release follow-up)",
            ),
            Opt::value("--network-report").help(
                "thoron-qa-linux netlog-hosts's --json of this build (ROADMAP S.10): every host it contacted must be \
                 in docs/security/NETWORK.md",
            ),
            Opt::value("--sandbox-evidence").help(
                "the sandbox evidence of this build: thoron-qa-browser sandbox-check's (Windows) or thoron-qa-linux \
                 linux-apparmor-vm-check's (Linux) (ROADMAP S.5); kept with the build's records, not published",
            ),
            Opt::value("--soak").help(
                "thoron-qa-browser soak's report of a run of this build, of at least 1 h (ROADMAP Q.4); the 8 h run \
                 is owed afterwards unless this report is one (thoron-release follow-up)",
            ),
            Opt::value("--update-check").help(
                "Windows: thoron-qa-portable portable-update-check's --report; Linux, from a variant's second \
                 release on: thoron-qa-linux linux-browser-update-check's --evidence, run with --previous: the last \
                 release's own portable package updated to this build (THREAT_MODEL U14)",
            ),
            Opt::value("--installed-update-check").help(
                "thoron-qa-sandbox sandbox-browser-update-check's --report: the last release, installed, updated \
                 itself to this build (THREAT_MODEL U14); Windows releases only",
            ),
            Opt::value("--per-user-update-check").help(
                "thoron-qa-linux linux-browser-update-check's --evidence, run with --previous and --per-user: the \
                 last release, installed for one user, updated itself to this build (THREAT_MODEL U14); Linux \
                 releases only, from a variant's second release on",
            ),
            Opt::value("--own-update-check").help(
                "every Linux release: thoron-qa-linux linux-browser-update-check's --evidence, run without \
                 --previous on this build's own portable package: a copy of this build found a release, downloaded \
                 it and installed it by itself, which no update from a release before shows (THREAT_MODEL U14)",
            ),
            Opt::value("--own-per-user-update-check").help(
                "the same for a per-user install: the evidence of the run with --per-user and without --previous",
            ),
            Opt::append("--halted-update-check").help(
                "the fix after a halt (--halted), Linux releases only: thoron-qa-linux linux-browser-update-check's \
                 --evidence of the update from a release that was halted, once for each of them that had the \
                 variant. --update-check is then of the update from the release the halt went back to",
            ),
            Opt::append("--halted-per-user-update-check").help(
                "the same for a per-user install: the evidence of the run with --per-user from a release that was \
                 halted, once for each of them that had the variant",
            ),
            Opt::value("--bench").help(
                "thoron-qa bench --series 3's result for this build, which its \"version\" names; it is compared \
                 with docs/perf/baseline.json, a Linux build's with docs/perf/baseline-linux.json (ROADMAP Q.3); \
                 without it the release owes the benchmark afterwards (thoron-release follow-up)",
            ),
            Opt::value("--manifest-key").help("the private key file that signs the update manifest"),
            Opt::value("--manifest-public-key").help("the public key copies of Thoron hold, base64 of 32 bytes"),
            Opt::value("--gh-repo").help("the repository the draft is made in: its release serves the packages"),
            Opt::value("--previous-manifest").help("the manifest this one replaces on the channel"),
            Opt::flag("--first-manifest").help("the channel has no manifest yet"),
            Opt::value("--halted").help(
                "the fix after a halt (ROADMAP P3.29): the manifest the halt replaced on the channel, the halted \
                 release's. The manifest before this one (--previous-manifest) must be its halt, and this release \
                 must be above the halted one",
            ),
            Opt::value("--min-updater-version").help(
                "the oldest updater (build version) that may apply the release; default: as in the manifest before",
            ),
            Opt::flag("--critical").help("a security release that should not wait"),
            Opt::value("--channel").help("default: stable"),
            Opt::value("--manifest-days")
                .int()
                .help("how long the manifest is good for; default: 30"),
            Opt::value("--adblock-key").help("the private key file that signs Thoron adblock's resources"),
            Opt::value("--adblock-public-key").help("the public key copies of Thoron hold for them, in base64"),
            Opt::value("--adblock-serial").help("YYYYMMDDNN, higher than the copy in use"),
            Opt::value("--adblock-resources").help("default: thoron_adblock_resources.json in the out dir"),
        ],
    );
    parser.exclusive = vec![(vec!["--previous-manifest", "--first-manifest"], false)];
    parser
}

fn combine_parser() -> Parser {
    Parser::new(
        format!("{PROG} combine"),
        "",
        vec![
            Opt::append("--from")
                .dest("sources")
                .required()
                .help("a release folder that prepare made, once for each variant"),
            Opt::value("--dist").required(),
            Opt::value("--repo"),
            Opt::value("--manifest-key").required(),
            Opt::value("--manifest-public-key").required(),
            Opt::value("--minisign-key"),
        ],
    )
}

fn publish_parser() -> Parser {
    Parser::new(
        format!("{PROG} publish"),
        "",
        vec![
            Opt::value("--dist").required(),
            Opt::value("--version").required(),
            Opt::value("--gh-repo").required(),
            Opt::value("--manifest-public-key")
                .required()
                .help("the public key copies of Thoron hold, base64 of 32 bytes"),
            // not in the Python release script: publish checks SHA256SUMS.minisig with the key the repository publishes
            Opt::value("--repo").help(
                "the repository whose docs/release/keys/minisign.pub SHA256SUMS.minisig must hold with; default: \
                 the current folder",
            ),
            Opt::append("--without").metavar("VARIANT").help(
                "a variant an earlier release was made for and this one leaves out on purpose, once for each: its \
                 copies are offered nothing by this release, and the next release is asked for it again",
            ),
        ],
    )
}

/// A path given on the command line, as `Path(text)` makes it (an empty one is `.`).
fn path_arg(text: &str) -> PathBuf {
    if text.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(text)
    }
}

/// What `prepare` was told.
#[derive(Clone, Debug, Default)]
pub struct PrepareArgs {
    pub src: PathBuf,
    pub out: PathBuf,
    pub buildinfo: PathBuf,
    pub dist: PathBuf,
    pub repo: PathBuf,
    pub platform: String,
    pub variant: String,
    pub previous: String,
    pub since: String,
    pub chromium_old: String,
    pub sevenzip: Option<String>,
    pub chrome_bin: Option<PathBuf>,
    pub launcher: Option<PathBuf>,
    pub updater: Option<PathBuf>,
    pub delta_from: Vec<PathBuf>,
    pub installed_delta_from: Vec<PathBuf>,
    pub zucchini: Option<PathBuf>,
    pub tools: Option<PathBuf>,
    pub without_setup: bool,
    pub contributors: Option<PathBuf>,
    pub minisign_key: Option<PathBuf>,
    pub authenticode_command: Option<PathBuf>,
    pub security: Option<PathBuf>,
    pub highlights: Option<PathBuf>,
    pub perf_report: Option<PathBuf>,
    pub network_report: Option<PathBuf>,
    pub sandbox_evidence: Option<PathBuf>,
    pub soak: Option<PathBuf>,
    pub update_check: Option<PathBuf>,
    pub installed_update_check: Option<PathBuf>,
    pub per_user_update_check: Option<PathBuf>,
    pub own_update_check: Option<PathBuf>,
    pub own_per_user_update_check: Option<PathBuf>,
    pub halted_update_check: Vec<PathBuf>,
    pub halted_per_user_update_check: Vec<PathBuf>,
    pub bench: Option<PathBuf>,
    pub manifest_key: Option<PathBuf>,
    pub manifest_public_key: Option<String>,
    pub gh_repo: Option<String>,
    pub previous_manifest: Option<PathBuf>,
    pub first_manifest: bool,
    pub halted: Option<PathBuf>,
    pub min_updater_version: Option<String>,
    pub critical: bool,
    pub channel: Option<String>,
    pub manifest_days: Option<i64>,
    pub adblock_key: Option<PathBuf>,
    pub adblock_public_key: Option<String>,
    pub adblock_serial: Option<String>,
    pub adblock_resources: Option<PathBuf>,
}

impl PrepareArgs {
    fn from(a: &Namespace) -> PrepareArgs {
        let text = |name: &str| a.get(name).map(String::from);
        let path = |name: &str| a.get(name).map(path_arg);
        let paths = |name: &str| a.list(name).iter().map(|p| path_arg(p)).collect();
        PrepareArgs {
            src: path("--src").unwrap_or_default(),
            out: path("--out").unwrap_or_default(),
            buildinfo: path("--buildinfo").unwrap_or_default(),
            dist: path("--dist").unwrap_or_default(),
            repo: path("--repo").unwrap_or_default(),
            platform: text("--platform").unwrap_or_default(),
            variant: text("--variant").unwrap_or_default(),
            previous: text("--previous").unwrap_or_default(),
            since: text("--since").unwrap_or_default(),
            chromium_old: text("--chromium-old").unwrap_or_default(),
            sevenzip: text("--sevenzip"),
            chrome_bin: path("--chrome-bin"),
            launcher: path("--launcher"),
            updater: path("--updater"),
            delta_from: paths("--delta-from"),
            installed_delta_from: paths("--installed-delta-from"),
            zucchini: path("--zucchini"),
            tools: path("--tools"),
            without_setup: a.flag("--without-setup"),
            contributors: path("--contributors"),
            minisign_key: path("--minisign-key"),
            authenticode_command: path("--authenticode-command"),
            security: path("--security"),
            highlights: path("--highlights"),
            perf_report: path("--perf-report"),
            network_report: path("--network-report"),
            sandbox_evidence: path("--sandbox-evidence"),
            soak: path("--soak"),
            update_check: path("--update-check"),
            installed_update_check: path("--installed-update-check"),
            per_user_update_check: path("--per-user-update-check"),
            own_update_check: path("--own-update-check"),
            own_per_user_update_check: path("--own-per-user-update-check"),
            halted_update_check: paths("--halted-update-check"),
            halted_per_user_update_check: paths("--halted-per-user-update-check"),
            bench: path("--bench"),
            manifest_key: path("--manifest-key"),
            manifest_public_key: text("--manifest-public-key"),
            gh_repo: text("--gh-repo"),
            previous_manifest: path("--previous-manifest"),
            first_manifest: a.flag("--first-manifest"),
            halted: path("--halted"),
            min_updater_version: text("--min-updater-version"),
            critical: a.flag("--critical"),
            channel: text("--channel"),
            manifest_days: a.int("--manifest-days"),
            adblock_key: path("--adblock-key"),
            adblock_public_key: text("--adblock-public-key"),
            adblock_serial: text("--adblock-serial"),
            adblock_resources: path("--adblock-resources"),
        }
    }

    /// The evidence given by the option of that name, for a kind of evidence that may also follow the release
    /// (`follow_up::KINDS`).
    pub fn evidence(&self, option: &str) -> Option<&Path> {
        match option {
            "--soak" => self.soak.as_deref(),
            "--bench" => self.bench.as_deref(),
            "--perf-report" => self.perf_report.as_deref(),
            _ => None,
        }
    }
}

/// What `combine` was told.
#[derive(Clone, Debug, Default)]
pub struct CombineArgs {
    pub sources: Vec<PathBuf>,
    pub dist: PathBuf,
    pub repo: PathBuf,
    pub manifest_key: PathBuf,
    pub manifest_public_key: String,
    pub minisign_key: Option<PathBuf>,
}

/// What `publish` was told.
#[derive(Clone, Debug, Default)]
pub struct PublishArgs {
    pub dist: PathBuf,
    pub repo: PathBuf,
    pub version: String,
    pub gh_repo: String,
    pub manifest_public_key: String,
    /// The variants of earlier releases that this one leaves out on purpose (`--without`), each once.
    pub without: Vec<String>,
}

/// The program, as the Python tool's `main`: the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    main_with(&Hooks::default(), argv, out, err)
}

/// `main` with the outside world of `hooks` (the tests' seam).
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let commands = COMMANDS
        .iter()
        .map(|(name, help)| Command {
            name,
            help: (!help.is_empty()).then_some(*help),
            parser: match *name {
                "prepare" => prepare_parser(),
                "combine" => combine_parser(),
                _ => publish_parser(),
            },
        })
        .collect();
    let parser = Parser::new(PROG, DOC, Vec::new()).commands(Some("cmd"), true, commands);
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let done = match a.get("cmd").unwrap_or_default() {
        "prepare" => prepare(&PrepareArgs::from(&a), hooks, out, err),
        "combine" => {
            let a = CombineArgs {
                sources: a.list("--from").iter().map(|p| path_arg(p)).collect(),
                dist: path_arg(a.get("--dist").unwrap_or_default()),
                repo: path_arg(a.get("--repo").unwrap_or(".")),
                manifest_key: path_arg(a.get("--manifest-key").unwrap_or_default()),
                manifest_public_key: a.get("--manifest-public-key").unwrap_or_default().to_string(),
                minisign_key: a.get("--minisign-key").map(path_arg),
            };
            combine_command(&a, hooks, out, err)
        }
        _ => {
            let a = PublishArgs {
                dist: path_arg(a.get("--dist").unwrap_or_default()),
                repo: path_arg(a.get("--repo").unwrap_or(".")),
                version: a.get("--version").unwrap_or_default().to_string(),
                gh_repo: a.get("--gh-repo").unwrap_or_default().to_string(),
                manifest_public_key: a.get("--manifest-public-key").unwrap_or_default().to_string(),
                without: {
                    let mut named = a.list("--without");
                    named.sort();
                    named.dedup();
                    named
                },
            };
            publish_command(&a, hooks, out, err)
        }
    };
    match done {
        Ok(code) => code,
        Err(Error::Crash(text)) => {
            // the script stopped with a traceback; its last line names the exception
            let _ = writeln!(err, "{text}");
            1
        }
        Err(error) => {
            let _ = writeln!(err, "release: {error}");
            2
        }
    }
}

/// Every problem said on stderr, the count on stdout, and the exit status 1.
fn report_problems(problems: &[String], what: &str, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    for problem in problems {
        let _ = writeln!(err, "release: {problem}");
    }
    let _ = writeln!(out, "release: {} problem(s); nothing was {what}", problems.len());
    1
}

/// The options of one step are given together, and none is given that would be ignored.
pub fn check_prepare_options(a: &PrepareArgs) -> Result<(), Error> {
    let manifest: [(&str, bool); 9] = [
        ("--manifest-public-key", a.manifest_public_key.is_some()),
        ("--gh-repo", a.gh_repo.is_some()),
        ("--previous-manifest", a.previous_manifest.is_some()),
        ("--first-manifest", a.first_manifest),
        ("--halted", a.halted.is_some()),
        ("--min-updater-version", a.min_updater_version.is_some()),
        ("--critical", a.critical),
        ("--channel", a.channel.is_some()),
        ("--manifest-days", a.manifest_days.is_some()),
    ];
    let adblock: [(&str, bool); 3] = [
        ("--adblock-public-key", a.adblock_public_key.is_some()),
        ("--adblock-serial", a.adblock_serial.is_some()),
        ("--adblock-resources", a.adblock_resources.is_some()),
    ];
    type Step<'s> = (bool, &'s str, &'s [(&'s str, bool)], &'s [&'s str]);
    let steps: [Step; 2] = [
        (
            a.manifest_key.is_some(),
            "--manifest-key",
            &manifest,
            &["--manifest-public-key", "--gh-repo"],
        ),
        (
            a.adblock_key.is_some(),
            "--adblock-key",
            &adblock,
            &["--adblock-public-key", "--adblock-serial"],
        ),
    ];
    for (key, key_option, options, needed) in steps {
        let given: Vec<&str> = options.iter().filter(|(_, g)| *g).map(|(n, _)| *n).collect();
        if !key && !given.is_empty() {
            return refuse(format!("{}: only with {key_option}", given.join(", ")));
        }
        let missing: Vec<&str> = needed
            .iter()
            .filter(|n| !options.iter().any(|(name, g)| name == *n && *g))
            .copied()
            .collect();
        if key && !missing.is_empty() {
            return refuse(format!("{key_option} needs {}", missing.join(", ")));
        }
    }
    if a.manifest_key.is_some() && a.previous_manifest.is_none() && !a.first_manifest {
        return refuse(
            "--manifest-key needs --previous-manifest <the last update.json>, or --first-manifest when the channel \
             has no manifest yet",
        );
    }
    if a.halted.is_some() && a.previous_manifest.is_none() {
        return refuse(
            "--halted needs --previous-manifest <the halt>: the fix after a halt follows the halt, and a channel's \
             first manifest follows none",
        );
    }
    let of_halted: Vec<&str> = [
        ("--halted-update-check", a.halted_update_check.is_empty()),
        (
            "--halted-per-user-update-check",
            a.halted_per_user_update_check.is_empty(),
        ),
    ]
    .iter()
    .filter(|(_, none)| !none)
    .map(|(option, _)| *option)
    .collect();
    if a.halted.is_none() && !of_halted.is_empty() {
        return refuse(format!(
            "{}: only with --halted, the manifest of the release that was halted",
            of_halted.join(", ")
        ));
    }
    Ok(())
}

/// `prepare`: every check, then the release folder.
pub fn prepare(a: &PrepareArgs, hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Error> {
    check_prepare_options(a)?;
    let now = (hooks.now)();
    let keep_out_of: Vec<&Path> = vec![&a.repo, &a.src, &a.out, &a.dist];
    // the minisign key too, before anything is packaged (the Python script read it wherever it was)
    if let Some(key) = &a.minisign_key {
        check_key_place(key, "--minisign-key", &keep_out_of)?;
    }
    let security = match &a.security {
        Some(path) => match changelog::read_security(path) {
            Ok(Ok(fixes)) => Some(fixes),
            Ok(Err(notes)) => return refuse(notes.0),
            Err(text) => return Err(os_text(text, Some(path))),
        },
        None => None,
    };
    let highlights = match &a.highlights {
        Some(path) => Some(read_highlights(path)?),
        None => None,
    };
    let perf_report = match &a.perf_report {
        Some(path) => Some(read_perf_report(&a.repo, path)?),
        None => None,
    };
    let info = read_buildinfo(&a.buildinfo)?;
    let mut bundle = None;
    if let Some(adblock_key) = &a.adblock_key {
        // signed in memory before anything is packaged; written with the rest
        let resources_path = a
            .adblock_resources
            .clone()
            .unwrap_or_else(|| a.out.join(ADBLOCK_RESOURCES));
        let resources = read_text(&resources_path, false)?;
        let private_key = read_signing_key(adblock_key, "--adblock-key", &keep_out_of, hooks)?;
        let public_key = public_key_from(a.adblock_public_key.as_deref().unwrap_or(""), "--adblock-public-key")?;
        bundle = Some(sign_adblock_bundle(
            &resources,
            a.adblock_serial.as_deref().unwrap_or(""),
            &private_key,
            &public_key,
            hooks,
        )?);
    }
    let sevenzip = sevenzip_for(a.sevenzip.as_deref(), &a.src);
    let lister = |archive: &Path| (hooks.list_archive)(archive, &sevenzip);
    let (version, mut problems) = preflight_with(hooks, &a.src, &a.out, &a.platform, &a.previous, &lister)?;
    let thoron = read_thoron_version(&a.src)?;
    let chromium_new = if read_version(&a.src)?.1 {
        Some(version::split(&version).map_err(|e| Error::Release(e.0))?.0)
    } else {
        None
    };
    let chrome_bin = (a.platform == "win").then(|| a.chrome_bin.clone().unwrap_or_else(|| a.out.join(CHROME_BIN)));
    let launcher = a
        .launcher
        .clone()
        .unwrap_or_else(|| a.out.join(portable::BUILT_LAUNCHER));
    let updater = a.updater.clone().unwrap_or_else(|| {
        a.out.join(if a.platform == "win" {
            portable::UPDATER
        } else {
            LINUX_UPDATER
        })
    });
    let tags = (hooks.release_tags)(&a.repo).map_err(Error::Release)?;
    let mut add =
        |prefix: &str, found: Vec<String>| problems.extend(found.into_iter().map(|p| format!("{prefix}: {p}")));
    add("Thoron version", thoron_version_problems(thoron.as_deref(), &tags));
    add(
        "BUILDINFO",
        source_problems(&info, thoron.as_deref(), chromium_new.as_deref()),
    );
    let (licences, found) = licence_texts(&a.repo, &a.src)?;
    add("licences", found);
    add(
        "keys",
        built_in_key_problems(
            &a.out,
            a.manifest_public_key.as_deref(),
            a.adblock_public_key.as_deref(),
        ),
    );
    if let Some(chrome_bin) = &chrome_bin {
        add(
            "portable package",
            portable_problems(
                chrome_bin,
                &version,
                &a.variant,
                &launcher,
                &updater,
                info.get("variant"),
            )?,
        );
        add("browser", browser_problems(chrome_bin, &version));
        let mut extras = vec![launcher.clone(), updater.clone()];
        if !a.without_setup {
            let setup = a.out.join(SETUP);
            if setup.is_file() {
                extras.push(setup);
            }
        }
        add("programs", programs_problems(chrome_bin, &a.variant, &extras)?);
        // ROADMAP Q.16: of the programs built beside the browser, ThoronSetup.exe is the one that holds the version
        let setup = a.out.join(SETUP);
        if !a.without_setup && setup.is_file() {
            add("programs", setup_version_problems(&setup, &version));
        }
    } else {
        // a Linux release has no browser folder to judge: its packages are made from the .deb, which is read here
        // for what a Windows build's folder is asked (gates.rs, the package of a Linux build)
        add(
            "portable package",
            linux_variant_problems(&a.variant, info.get("variant")),
        );
        for (gate, problem) in linux_build_problems(&a.out, &a.variant, &updater) {
            add(gate, vec![problem]);
        }
    }
    let mut signer = None;
    if let Some(command_file) = &a.authenticode_command {
        if a.platform != "win" {
            add(
                "authenticode",
                vec!["Authenticode signing is for a Windows release".into()],
            );
        } else {
            signer = Some(authenticode_signer(
                command_file,
                Box::new(|c: &[String]| (hooks.signing_run)(c)),
            )?);
            // what the installer holds was signed in its archive step (GN's thoron_authenticode_command_file)
            if let Some(chrome_bin) = chrome_bin.as_ref().filter(|c| c.is_dir()) {
                let found = signature_problems(std::slice::from_ref(chrome_bin), &mut |f: &[PathBuf]| {
                    (hooks.check_signatures)(f)
                })?;
                add(
                    "authenticode",
                    found
                        .into_iter()
                        .map(|p| format!("{p} (build the installer with thoron_authenticode_command_file)"))
                        .collect(),
                );
            }
        }
    }
    let tools_started = a.tools.is_some() && can_start_tools(&a.variant);
    if let Some(folder) = &a.tools {
        add(
            "tools",
            tools_problems(folder, &a.variant, tools_started, &*hooks.tool_help)?,
        );
    }
    // ROADMAP Q.16: the build's own browser binary, which every evidence must name as the one it ran
    let binary = build_binary(&a.out, chrome_bin.as_deref(), &version, &a.platform);
    let people = upstream_contributors(a.contributors.as_deref(), hooks)?;
    add("credits", credits_problems(&a.repo, &people)?);
    add("patch licences", licence_record_problems(&a.repo));
    // a release goes out before its long measurements: the benchmark may follow it, and a benchmark that is given
    // is checked as before and must be of this build; the soak is asked for as a short run, and no option leaves
    // it out
    if let Some(bench) = &a.bench {
        add(
            "performance",
            benchmark_problems(
                &a.repo,
                bench,
                thoron.as_deref(),
                &version,
                binary.as_deref().ok(),
                crate::perf_gate::System::of_variant(&a.variant),
            )?,
        );
    }
    if let (Some(report), Some(thoron)) = (&a.perf_report, thoron.as_deref()) {
        add("performance report", perf_report_problems(&a.repo, report, thoron));
    }
    add(
        "memory",
        short_soak_problems(
            a.soak.as_deref(),
            &version,
            &a.repo,
            &tags,
            thoron.as_deref(),
            &a.variant,
        )?,
    );
    add(
        "sandbox",
        sandbox_evidence_problems(a.sandbox_evidence.as_deref(), &version, &a.platform)?,
    );
    add(
        "network",
        network_report_problems(a.network_report.as_deref(), &version, &a.platform, &a.repo)?,
    );
    // the plan of the update manifest, before the gates of the update: after a halt they ask it which release the
    // channel offers now
    let plan = match &a.manifest_key {
        Some(_) => Some(manifest_plan(
            &a.src,
            &PlanOptions {
                channel: a.channel.as_deref().filter(|c| !c.is_empty()).unwrap_or("stable"),
                critical: a.critical,
                min_updater_version: a.min_updater_version.as_deref(),
                previous_manifest: a.previous_manifest.as_deref(),
                halted_manifest: a.halted.as_deref(),
                gh_repo: a.gh_repo.as_deref().unwrap_or(""),
                published: now,
                valid_days: a.manifest_days.unwrap_or(mf::DEFAULT_VALID_DAYS),
            },
        )?),
        None => None,
    };
    if chrome_bin.is_some() {
        let first = version::latest_thoron(&tags).is_none();
        add(
            "update",
            update_check_problems(a.update_check.as_deref(), &version, &a.previous, first)?,
        );
        add(
            "update",
            installed_update_check_problems(
                a.installed_update_check.as_deref(),
                &version,
                &a.previous,
                first,
                &a.platform,
            )?,
        );
        if a.per_user_update_check.is_some() {
            add(
                "update",
                vec![
                    "--per-user-update-check is for a Linux release; a Windows one takes --installed-update-check"
                        .into(),
                ],
            );
        }
        for (option, files) in [
            ("--halted-update-check", &a.halted_update_check),
            ("--halted-per-user-update-check", &a.halted_per_user_update_check),
        ] {
            if !files.is_empty() {
                add(
                    "update",
                    vec![format!(
                        "{option} is for a Linux release; a Windows one is asked for the update from --previous only"
                    )],
                );
            }
        }
        for (option, file) in [
            ("--own-update-check", &a.own_update_check),
            ("--own-per-user-update-check", &a.own_per_user_update_check),
        ] {
            if file.is_some() {
                add(
                    "update",
                    vec![format!(
                        "{option} is for a Linux release: the check that writes it runs on a Linux package"
                    )],
                );
            }
        }
    } else {
        // the update from the release before, as the two checks above show it of a Windows release. Which release
        // that was is the repository's to say: asked with or without a manifest key. After a halt there is the
        // release the halt went back to, and each one that was halted
        let halt = plan.as_ref().and_then(ManifestPlan::back_to).map(|back_to| AfterHalt {
            back_to,
            portable: &a.halted_update_check,
            per_user: &a.halted_per_user_update_check,
        });
        add(
            "update",
            linux_update_check_problems(
                &a.repo,
                thoron.as_deref(),
                &a.variant,
                &version,
                a.update_check.as_deref(),
                a.per_user_update_check.as_deref(),
                halt.as_ref(),
            ),
        );
        // and the build's own update, the one run in which this build is the copy that looks and downloads: asked
        // of every Linux release, with or without a manifest key and whatever the records say
        add(
            "update",
            linux_own_update_check_problems(
                &a.variant,
                &version,
                binary.as_deref().ok(),
                a.own_update_check.as_deref(),
                a.own_per_user_update_check.as_deref(),
            ),
        );
        // each of these files names the updater of the package its run was made on, which the .deb does not hold:
        // it must be the one packaged here
        let mut updates = vec![
            ("--update-check", a.update_check.as_deref()),
            ("--per-user-update-check", a.per_user_update_check.as_deref()),
            ("--own-update-check", a.own_update_check.as_deref()),
            ("--own-per-user-update-check", a.own_per_user_update_check.as_deref()),
        ];
        for (option, files) in [
            ("--halted-update-check", &a.halted_update_check),
            ("--halted-per-user-update-check", &a.halted_per_user_update_check),
        ] {
            updates.extend(files.iter().map(|file| (option, Some(file.as_path()))));
        }
        add("evidence", evidence_updater_problems(&updater, &updates));
        if a.installed_update_check.is_some() {
            add(
                "update",
                vec![
                    "--installed-update-check is for a Windows release; a Linux one takes --per-user-update-check"
                        .into(),
                ],
            );
        }
    }
    // the build's shipped programs of the out folder (and below, every file the release ships)
    let mut programs = if a.platform == "win" {
        vec![
            a.out.join("chrome.dll"),
            a.out.join(portable::BUILT_LAUNCHER),
            a.out.join(portable::UPDATER),
        ]
    } else {
        vec![a.out.join("chrome"), a.out.join(LINUX_UPDATER)]
    };
    if a.platform == "win" && !a.without_setup {
        programs.push(a.out.join(SETUP));
    }
    if let Ok(Some(installer)) = built_installer(&a.out, &a.platform) {
        programs.push(installer);
    }
    // P2.31: no path of this PC in a file the release ships (build_paths.rs)
    let mut shipped: Vec<(String, PathBuf)> = programs.iter().map(|p| (name_of(p), p.clone())).collect();
    // the launcher and the updater that are packaged, which may be copies from elsewhere
    for program in [&launcher, &updater] {
        shipped.push((name_of(program), program.clone()));
    }
    if let Some(folder) = &a.tools {
        for (name, _) in tool_programs(&a.variant) {
            let file = tool_file(name, &a.variant);
            shipped.push((file.clone(), folder.join(file)));
        }
    }
    // every file of the browser folder the installer and the portable copy are made from
    if let Some(folder) = chrome_bin.as_deref().filter(|f| f.is_dir()) {
        shipped.extend(files_under(folder, folder));
    }
    let deb = match a.platform.as_str() {
        "linux" => built_installer(&a.out, &a.platform).ok().flatten(),
        _ => None,
    };
    let env_path = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (home, cargo_home, cargo_target) = (
        env_path(if cfg!(windows) { "USERPROFILE" } else { "HOME" }),
        env_path("CARGO_HOME"),
        env_path("CARGO_TARGET_DIR"),
    );
    let mut folders: Vec<&Path> = vec![&a.repo, &a.src, &a.out];
    folders.extend(a.tools.as_deref());
    folders.extend(home.as_deref());
    folders.extend(cargo_home.as_deref());
    folders.extend(cargo_target.as_deref());
    let user = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).ok();
    let computer = std::env::var(if cfg!(windows) { "COMPUTERNAME" } else { "HOSTNAME" })
        .ok()
        .or_else(|| fs::read_to_string("/etc/hostname").ok().map(|h| h.trim().to_string()));
    add(
        "build paths",
        shipped_path_problems(
            &shipped,
            deb.as_deref(),
            &build_paths(&folders, user.as_deref(), computer.as_deref()),
        ),
    );
    // one build number serves a release, so a build made again after a fix keeps its number: every evidence file
    // must name the SHA-256 of the binary it ran, and that must be this build's (ROADMAP Q.16)
    let mut evidence = vec![
        ("--sandbox-evidence", a.sandbox_evidence.as_deref()),
        ("--network-report", a.network_report.as_deref()),
        ("--update-check", a.update_check.as_deref()),
        ("--installed-update-check", a.installed_update_check.as_deref()),
        ("--per-user-update-check", a.per_user_update_check.as_deref()),
        ("--own-update-check", a.own_update_check.as_deref()),
        ("--own-per-user-update-check", a.own_per_user_update_check.as_deref()),
    ];
    for (option, files) in [
        ("--halted-update-check", &a.halted_update_check),
        ("--halted-per-user-update-check", &a.halted_per_user_update_check),
    ] {
        evidence.extend(files.iter().map(|file| (option, Some(file.as_path()))));
    }
    evidence.extend([("--soak", a.soak.as_deref()), ("--bench", a.bench.as_deref())]);
    add(
        "evidence",
        match &binary {
            Ok(binary) => evidence_binary_problems(
                binary,
                // on Windows the out dir's chrome.dll is the unsigned copy, to say so of evidence that ran it
                chrome_bin.as_ref().and(out_dir_binary(&a.out)).as_deref(),
                &evidence,
            ),
            Err(line) => vec![line.clone()],
        },
    );
    // the portable package's own programs are build targets of their own; a Linux package's launcher is a text
    // this tool writes, so its updater is the one
    let (own_programs, own_targets): (&[&Path], &str) = if chrome_bin.is_some() {
        (&[&launcher, &updater], WINDOWS_OWN_TARGETS)
    } else {
        (&[&updater], LINUX_OWN_TARGETS)
    };
    add("programs", stale_program_problems(&a.src, own_programs, own_targets));
    let (audit_doc, audit_lines) = changelog::audit_lines(&a.repo).map_err(|t| os_text(t, None))?;
    if audit_lines.is_empty() {
        add(
            "upstream audit",
            vec![match &audit_doc {
                None => "no docs/security/UPSTREAM_AUDIT_*.md with lines \"For the release notes\" (ROADMAP P2.2)"
                    .to_string(),
                Some(doc) => format!("{doc} has no lines \"For the release notes\" (ROADMAP P2.2)"),
            }],
        );
    }
    let private_list = (hooks.private_strings_file)();
    add("wiki", wiki_problems(&a.repo, thoron.as_deref(), &private_list)?);
    // what a release before this one still owes stops this one, by the tags and by the records themselves; this
    // release's own record is read before anything is packaged, so that a file that is no record is said here
    // and never written over
    add("follow-up", follow_up::gate_problems(&a.repo, &tags, thoron.as_deref()));
    let mut begun = None;
    if let Some(thoron) = thoron
        .as_deref()
        .filter(|t| follow_up::is_plain_version(t) && !follow_up::kinds_for(t).is_empty())
    {
        match follow_up::begin(&a.repo, thoron, &version) {
            Ok((mut record, restarted)) => {
                // ROADMAP Q.16: the record names each variant's binary; results of another binary under this build
                // number, or of a binary it does not name (a record made before Q.16), are not carried over to this
                // one
                if let Ok(binary) = &binary {
                    let held = record.binaries.get(&a.variant);
                    let results = record.items.iter().any(|item| {
                        item.variant.as_deref() == Some(a.variant.as_str()) && item.state != follow_up::State::Owed
                    });
                    let whose = match held {
                        Some(held) if held == binary => None,
                        Some(_) => Some(format!(
                            "for another binary of build {version} (its binary_sha256 is not this build's): a build \
                             made again under the same number is not the one they were measured on"
                        )),
                        None => Some(format!(
                            "of build {version} and names no binary_sha256 of it (it was made before ROADMAP Q.16), \
                             so they cannot be shown to be of this build's binary"
                        )),
                    };
                    if let Some(whose) = whose.filter(|_| results) {
                        add(
                            "follow-up",
                            vec![format!(
                                "{} holds results of {} {}. If that build was never published, take the variant's \
                                 results out of the record by hand and prepare again",
                                follow_up::record_name(thoron),
                                a.variant,
                                whose
                            )],
                        );
                    }
                    // a record names the binary of every variant or of none: one made before Q.16 that holds other
                    // variants is kept without binaries
                    let named = record
                        .binaries
                        .keys()
                        .cloned()
                        .chain([a.variant.clone()])
                        .collect::<Vec<_>>();
                    if record.variants().iter().all(|v| named.contains(v)) {
                        record.binaries.insert(a.variant.clone(), binary.clone());
                    }
                }
                begun = Some((record, restarted));
            }
            Err(line) => add("follow-up", vec![line]),
        }
    }
    let mut changes = None;
    let changelog_file = a.repo.join("CHANGELOG.md");
    if !changelog_file.is_file() {
        add("changelog", vec!["CHANGELOG.md is not in the repository".into()]);
    } else {
        match changelog::release_changes(&read_text(&changelog_file, true)?, thoron.as_deref()) {
            Ok(found) => changes = Some(found),
            Err(notes) => add("changelog", vec![notes.0]),
        }
    }
    let mut manifest = None;
    if let (Some(manifest_key), Some(plan)) = (&a.manifest_key, plan) {
        let private_key = read_signing_key(manifest_key, "--manifest-key", &keep_out_of, hooks)?;
        let public_key = public_key_from(a.manifest_public_key.as_deref().unwrap_or(""), "--manifest-public-key")?;
        add(
            "update manifest",
            manifest_problems(&plan, &version, &a.variant, &private_key, &public_key)?,
        );
        if chrome_bin.is_none() {
            // the records linux_update_check_problems went by do not know the release of the manifest this one
            // follows
            add(
                "update",
                linux_update_problems(
                    &a.repo,
                    thoron.as_deref(),
                    &a.variant,
                    plan.previous.as_ref(),
                    plan.halted.as_ref(),
                ),
            );
        }
        manifest = Some((plan, private_key, public_key));
    }
    if !problems.is_empty() {
        return Ok(report_problems(&problems, "packaged", out, err));
    }
    if not_empty(&a.dist)? {
        return refuse(format!(
            "{} is not empty; a release folder is never overwritten",
            shown(&a.dist)
        ));
    }
    let (section, changes) = changes.unwrap_or_default();
    // what this variant owes once the release is published; written when the folder is whole
    let owed = match begun {
        Some((mut record, restarted)) => {
            // results of this variant that the record holds from before: kept, and said
            let held = record
                .items
                .iter()
                .filter(|item| {
                    item.variant.as_deref() == Some(a.variant.as_str()) && item.state != follow_up::State::Owed
                })
                .count();
            let said = record.take(&a.repo, &a.variant, &|kind| {
                a.evidence(kind.option).map(Path::to_path_buf)
            })?;
            Some((record, restarted, held, said))
        }
        None => None,
    };
    let packaged = (|| -> Result<Vec<PathBuf>, Error> {
        let mut assembly = Assembly {
            chrome_bin: chrome_bin.clone(),
            licences: Some(licences),
            launcher: Some(launcher.clone()),
            updater: Some(updater.clone()),
            deltas_from: a.delta_from.clone(),
            zucchini: a.zucchini.clone(),
            installed_from: a.installed_delta_from.clone(),
            tools: a.tools.clone(),
            without_setup: a.without_setup,
            sevenzip: Some(sevenzip.clone()),
            work: Some(parent_of(&a.dist)),
            ..Assembly::default()
        };
        let signer_ref: SignerRef = match signer.as_mut() {
            Some(s) => Some(s.as_mut()),
            None => None,
        };
        let mut files = assemble(
            &a.out,
            &a.dist,
            &version,
            &a.variant,
            &a.buildinfo,
            &mut assembly,
            signer_ref,
            hooks,
        )?;
        if signer.is_some() {
            let programs: Vec<PathBuf> = files
                .iter()
                .filter(|f| py_suffix(&name_of(f)).to_lowercase() == ".exe")
                .cloned()
                .collect();
            let unsigned = signature_problems(&programs, &mut |f: &[PathBuf]| (hooks.check_signatures)(f))?;
            if !unsigned.is_empty() {
                return refuse(format!("authenticode: {}", unsigned.join("; ")));
            }
            let _ = writeln!(
                out,
                "release: every program of the release is signed with Authenticode and timestamped"
            );
        } else if a.platform == "win" {
            let _ = writeln!(
                out,
                "release: the programs are not signed with Authenticode (no --authenticode-command; ROADMAP S.8)"
            );
        }
        match &a.tools {
            Some(_) if tools_started => {
                let _ = writeln!(
                    out,
                    "release: {} holds the tools, each of which answered --help",
                    tools_name(&version, &a.variant)
                );
            }
            Some(_) => {
                let _ = writeln!(
                    out,
                    "release: {} holds the tools; they were not run (--help): this computer runs no programs for \
                     {}",
                    tools_name(&version, &a.variant),
                    tools_target(&a.variant)
                );
            }
            None => {
                let _ = writeln!(out, "release: no tools archive was made (no --tools)");
            }
        }
        let installer = built_installer(&a.out, &a.platform)?;
        let mut programs: Vec<String> = installer
            .iter()
            .chain([&launcher, &updater])
            .map(|p| name_of(p))
            .collect();
        programs.push(SETUP.into());
        match keep_symbols(&a.out, &a.dist, &version, &a.variant, chrome_bin.as_deref(), &programs)? {
            Some(kept) => {
                let _ = writeln!(
                    out,
                    "release: the symbols of this build are kept in {}; they are not uploaded \
                     (docs/qa/CRASH_TRIAGE.md, section 8)",
                    shown(&kept)
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "release: the build wrote no symbols (.pdb) for its programs; a crash in this release can only \
                     be read by offsets"
                );
            }
        }
        let text_of = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        // the commit the build was made from: a draft has no tag yet, so a link to the tag shows nothing there
        let build_ref = Some(text_of("thoron_commit"))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| text_of("source_tag"));
        let source = changelog::Source {
            tag: text_of("source_tag"),
            commit: text_of("thoron_commit"),
            chromium_tag: text_of("chromium_tag"),
            licences: licence_bundle_name(&version),
            banner: a
                .gh_repo
                .as_deref()
                .filter(|r| !r.is_empty())
                .map(|r| release_banner_url(r, &build_ref)),
        };
        let sums = read_text(&a.dist.join("SHA256SUMS"), false)?;
        let (audit_doc, audit_lines) = changelog::audit_lines(&a.repo).map_err(|t| os_text(t, None))?;
        let perf_report = perf_report.clone().map(|mut report| {
            report.url = a
                .gh_repo
                .as_deref()
                .filter(|r| !r.is_empty())
                .map(|r| perf_report_url(r, &build_ref, &report.path));
            report
        });
        let release = changelog::Release {
            version: version.clone(),
            chromium_old: a.chromium_old.clone(),
            chromium_new: chromium_new.clone().unwrap_or_default(),
            repo: a.repo.clone(),
            since: a.since.clone(),
            artifacts: Some(py::splitlines(&sums).into_iter().map(String::from).collect()),
            security: security.clone(),
            highlights: highlights.clone(),
            changes: Some(changes.clone()),
            thoron_version: thoron.clone(),
            source: Some(source),
            audit: Some((audit_doc.unwrap_or_default(), audit_lines)),
            series: Some((hooks.patches)(&a.repo, &a.since).map_err(Error::Release)?),
            perf_report,
            ..changelog::Release::default()
        };
        let mut notes = changelog::render_with(&release, &*hooks.log).map_err(|e| Error::Release(e.to_string()))?;
        // the sizes of this variant's packages and deltas: the one part of the notes, with the list of files, that
        // is the folder's own (combine holds it against the folder's files, publish.rs)
        let reports = &assembly.delta_reports;
        let sizes = folder_update_sizes(&a.dist, &version, &a.variant, reports);
        if !sizes.is_empty() {
            notes += &sizes;
            for r in reports {
                let _ = writeln!(
                    out,
                    "release: delta from {}: {} bytes ({} same, {} patched, {} whole), applied and checked",
                    r.from, r.delta_bytes, r.same, r.patch, r.whole
                );
            }
        }
        write_lf(&a.dist.join("NOTES.md"), &notes)?;
        let _ = writeln!(
            out,
            "release: the notes list the changes under [{section}] of CHANGELOG.md"
        );
        match &a.minisign_key {
            Some(key) => files.push(sign(&a.dist, key, Some(&a.repo), Some((hooks.now)()))?),
            None => {
                let _ = writeln!(
                    out,
                    "release: SHA256SUMS is not signed (no --minisign-key); publish will refuse it"
                );
            }
        }
        match &manifest {
            Some((plan, private_key, public_key)) => {
                files.extend(write_manifest(
                    &a.dist,
                    plan,
                    &version,
                    &a.variant,
                    private_key,
                    public_key,
                    now,
                    hooks,
                )?);
                let _ = writeln!(
                    out,
                    "release: {} is signed: Thoron {} (build {version}), channel {}, good for {} days; publish it \
                     with --version {}",
                    mf::MANIFEST_NAME,
                    plan.thoron_version,
                    plan.channel,
                    plan.valid_days,
                    plan.thoron_version
                );
            }
            None => {
                let _ = writeln!(
                    out,
                    "release: no update manifest was made (no --manifest-key); publish will refuse this release"
                );
            }
        }
        if let Some(bundle) = bundle.as_deref().filter(|b| !b.is_empty()) {
            files.push(write_new(&a.dist.join(ADBLOCK_BUNDLE), bundle.as_bytes())?);
            let _ = writeln!(
                out,
                "release: {ADBLOCK_BUNDLE} is signed (serial {}); it is no part of the draft: the owner uploads it \
                 to the release tagged {ADBLOCK_TAG}",
                a.adblock_serial.as_deref().unwrap_or("")
            );
        }
        if let Some((record, restarted, held, said)) = &owed {
            let name = follow_up::record_name(&record.thoron);
            follow_up::write(&a.repo, record)?;
            if let Some(build) = restarted {
                let _ = writeln!(
                    out,
                    "release: {name} was the record of build {build} and held no result; it starts again for build \
                     {version}"
                );
            }
            if *held > 0 {
                let _ = writeln!(
                    out,
                    "release: {name} already held {held} result(s) of {} for build {version}; they are kept. If the \
                     build was made again since they were taken, delete the file by hand and prepare again",
                    a.variant
                );
            }
            for line in said {
                let _ = writeln!(out, "release: {line}");
            }
            let open: Vec<String> = record
                .items
                .iter()
                .filter(|item| item.open())
                .map(follow_up::Item::named)
                .collect();
            let _ = writeln!(
                out,
                "release: {name} is written: what Thoron {} owes once it is published ({} of {} item(s) open). \
                 Commit it with the release's docs",
                record.thoron,
                open.len(),
                record.items.len()
            );
            for named in &open {
                let _ = writeln!(out, "release: owed after publishing: {named}");
            }
            if !open.is_empty() {
                let _ = writeln!(
                    out,
                    "release: the next release waits for each of them (thoron-release follow-up record)"
                );
            }
        }
        Ok(files)
    })();
    let files = match packaged {
        Ok(files) => files,
        Err(error) => {
            if a.dist.exists() {
                let _ = writeln!(
                    err,
                    "release: {} is incomplete; remove it before running prepare again",
                    shown(&a.dist)
                );
            }
            return Err(error);
        }
    };
    let _ = writeln!(out, "release {version}: {} file(s) in {}", files.len(), shown(&a.dist));
    Ok(0)
}

/// `publish`: the checks, then the draft.
pub fn publish_command(a: &PublishArgs, hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Error> {
    let public_key = public_key_from(&a.manifest_public_key, "--manifest-public-key")?;
    let published = published_minisign_key(&a.repo)?;
    let mut problems = publish_problems(&a.dist, &a.version, &a.gh_repo, &public_key, &published, (hooks.now)())?;
    // a release goes out before its long measurements only with the record of what it owes afterwards
    problems.extend(
        follow_up::publish_problems(&a.repo, &a.dist, &a.version)
            .into_iter()
            .map(|p| format!("follow-up: {p}")),
    );
    // nor without a variant an earlier release was made for, unless --without says that it is meant (P3.23)
    problems.extend(
        follow_up::left_out_problems(&a.repo, &a.dist, &a.version, &a.without)
            .into_iter()
            .map(|p| format!("variants: {p}")),
    );
    if !problems.is_empty() {
        return Ok(report_problems(&problems, "published", out, err));
    }
    // Everything that can be read here passed. The records of --repo are now held against the releases GitHub
    // lists as published: a checkout that is behind them has the tags it had then, so only GitHub can say it
    // (P3.23). A folder that is refused above is never taken to GitHub.
    let behind = match (hooks.published_tags)(&a.gh_repo) {
        Ok(tags) => follow_up::behind_problems(&a.repo, &tags, &a.version),
        Err(why) => vec![format!(
            "the published releases of {} cannot be listed ({why}), so whether the records of --repo are behind \
             them is not known",
            a.gh_repo
        )],
    };
    if !behind.is_empty() {
        let behind: Vec<String> = behind.into_iter().map(|p| format!("follow-up: {p}")).collect();
        return Ok(report_problems(&behind, "published", out, err));
    }
    publish(&a.dist, &a.version, &a.gh_repo, &*hooks.gh)?;
    let _ = writeln!(
        out,
        "draft release v{0} created; review it on GitHub and publish it by hand, which also opens its announcement:\n    \
         gh release edit v{0} --repo {1} --draft=false --latest --discussion-category Announcements",
        a.version, a.gh_repo
    );
    for variant in &a.without {
        let _ = writeln!(
            out,
            "release: the draft has no package of {variant}: its copies read that Thoron {} is available, but not \
             yet for this type of computer. Say in the draft's notes that it is left out. The next release is \
             asked for {variant} again",
            a.version
        );
    }
    if a.dist.join(ADBLOCK_BUNDLE).is_file() {
        let _ = writeln!(
            out,
            "release: {ADBLOCK_BUNDLE} is not in the draft; the owner uploads it to the release tagged {ADBLOCK_TAG}"
        );
    }
    let _ = writeln!(
        out,
        "release: the wiki is not published from here. Once the draft is published, see what would change in the \
         wiki and then publish the pages of {}:",
        thoron_docs::check::WIKI_DIR
    );
    for command in wiki_commands(&a.gh_repo) {
        let _ = writeln!(out, "    {command}");
    }
    Ok(0)
}

/// `combine`: one release from the single-variant folders.
pub fn combine_command(a: &CombineArgs, hooks: &Hooks, out: &mut dyn Write, err: &mut dyn Write) -> Result<i32, Error> {
    let mut keep_out_of: Vec<&Path> = vec![&a.repo, &a.dist];
    keep_out_of.extend(a.sources.iter().map(PathBuf::as_path));
    if let Some(key) = &a.minisign_key {
        check_key_place(key, "--minisign-key", &keep_out_of)?;
    }
    let private_key = read_signing_key(&a.manifest_key, "--manifest-key", &keep_out_of, hooks)?;
    let public_key = public_key_from(&a.manifest_public_key, "--manifest-public-key")?;
    // read and parsed before anything is written (the Python script read it only to sign, after the folder was made)
    let published = published_minisign_key(&a.repo)?;
    let now = (hooks.now)();
    let problems = combine_problems(&a.sources, &public_key, &published, now)?;
    if !problems.is_empty() {
        return Ok(report_problems(&problems, "combined", out, err));
    }
    let mut files = combine(&a.sources, &a.dist, &private_key, &public_key, now, hooks)?;
    match &a.minisign_key {
        Some(key) => files.push(sign_with(&a.dist, key, &published, (hooks.now)())?),
        None => {
            let _ = writeln!(
                out,
                "release: SHA256SUMS is not signed (no --minisign-key); publish will refuse it"
            );
        }
    }
    let mut variants: Vec<String> = a
        .sources
        .iter()
        .filter_map(|s| variant_of(s).map(|(_, variant)| variant))
        .collect();
    variants.sort();
    let _ = writeln!(
        out,
        "release: {} file(s) in {}, variants {}; the update manifest names them all",
        files.len(),
        shown(&a.dist),
        variants.join(", ")
    );
    Ok(0)
}

/// pathlib's `suffix` of a name: from its last dot, unless the name starts with it or ends with it.
pub fn py_suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => &name[at..],
        _ => "",
    }
}
