// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Import a Thorium profile into Thoron by copying it (design §7.7, ROADMAP P3 import, P3.16; Windows and Linux).
//!
//! The whole `User Data` folder is copied, never moved, and every file is verified by SHA-256. The source is only
//! read: Thorium keeps working exactly as before and stays a natural backup. Saved passwords and cookies keep
//! working: on Windows the DPAPI-wrapped key travels inside the copied `Local State` (same Windows user); on Linux
//! both browsers keep it in the desktop's keyring under the same name, `Chromium Safe Storage` (same Linux user).
//! On Linux the browser's own process-singleton links at the top of the folder (`SingletonLock`,
//! `SingletonCookie`, `SingletonSocket`) are left out.
//!
//! Refused, with nothing changed, when: the source is not a `User Data` folder; either browser is running
//! (`lockfile` on Windows, `SingletonLock` on Linux); the folders overlap; or the destination already holds a
//! profile (a fresh install's empty `Crashpad` folder is fine).
//!
//! After the copy it writes a report (ROADMAP P3.18) beside the destination, `Thoron import report.json`, and
//! prints it: for every profile how many bookmarks, history entries, saved passwords, cookies, autofill entries
//! and extensions came over, counted in the copy, and what was not brought over and why. It holds counts and
//! names of profiles and files only: never a password, a user name, an address, a cookie or any other value.
//!
//! This is the Rust program that replaced the Python tool: the same command line (argparse's
//! usage, help and errors), checks, words, report and exit codes, an operating system's error in the words Python
//! gave it. The source is read once to copy and hash it (the Python tool read it once more before copying); every
//! copied file is then read back and compared, and the source is read again, so a file that changed after it
//! was copied is caught and the copy is the source as it is at the end. Where it differs, it is safer on purpose:
//! a link or junction in the destination is refused before anything is copied (the Python tool copied through
//! it and refused afterwards), Ctrl+C stops it at the next file with its words instead of a traceback, and a
//! report that cannot be made is named instead of a traceback (exit status 1).

pub use thoron_common::{json, sha256, sqlite};

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, FileTimes};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use json::{Json, Out};
use sha256::{Digest, Sha256};
pub use thoron_common::paths::resolve;
pub use thoron_common::python::list as python_list;

/// On Linux the browser marks a running profile folder with three links of its own (its process singleton): they
/// name the computer and the process, hold no profile data, and are left out of the copy.
pub const SINGLETONS: [&str; 3] = ["SingletonLock", "SingletonCookie", "SingletonSocket"];
/// THREAT_MODEL I2, as the profile rehearsal does: a profile written less than this ago may belong to a
/// browser that is still closing, and a drive's clock may run a little ahead of this one.
pub const QUIET_SECONDS: f64 = 15.0;
pub const CLOCK_SLACK: f64 = 5.0;
/// THREAT_MODEL I6: Chrome locks its saved passwords and cookies to itself (app-bound encryption, a key in
/// `Local State` that only Chrome's own service can unlock). Their copies are of no use to Thoron, which never
/// tries to get around that; the report says so instead of counting them as brought over. Thorium and Thoron
/// keep their key with Windows' DPAPI only, which the copy can use.
pub const LOCKED: [&str; 2] = ["saved passwords", "cookies"];
pub const LOCKED_NOTE: &str = "saved passwords and cookies: the browser they come from locks them to itself \
     (Chrome's app-bound encryption), so Thoron cannot read the copies. Bring the passwords over with Chrome's own \
     export (docs/user/IMPORT.md, section 4) and sign in to your sites again";
pub const MOST_LOCAL_STATE_BYTES: u64 = 16 * 1024 * 1024;
/// A heavy real Bookmarks file is a few MB.
pub const MOST_BOOKMARKS_BYTES: u64 = 64 * 1024 * 1024;
pub const REPORT_NAME: &str = "Thoron import report.json";
/// THREAT_MODEL I8: the copies the report reads hold what the databases hold (passwords, cookies), so they are
/// made inside the destination it reports on, never in the system's temporary folder, and go when it is done.
pub const SCRATCH_NAME: &str = ".thoron-report-scratch";
/// (what, the database or file in a profile, the table)
const COUNTED: [(&str, &str, &str); 4] = [
    ("history entries", "History", "urls"),
    ("saved passwords", "Login Data", "logins"),
    ("cookies", "Network/Cookies", "cookies"),
    ("autofill entries", "Web Data", "autofill"),
];
const DATABASES: [&str; 8] = [
    "History",
    "Login Data",
    "Login Data For Account",
    "Web Data",
    "Network/Cookies",
    "Favicons",
    "Shortcuts",
    "Top Sites",
];
/// FILE_ATTRIBUTE_REPARSE_POINT: junctions and symbolic links
#[cfg(windows)]
const REPARSE_POINT: u32 = 0x400;

/// Set by Ctrl+C: the import stops at the next file, the report at the next step, and its copies go.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

/// Why an import did not happen or did not hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Refused(String),
    VerificationFailed(String),
    /// An exception the Python tool did not catch: its class (`UnicodeEncodeError`) and its words. A program says
    /// it as the last line of Python's traceback ([`ImportError::traceback_line`]).
    Uncaught {
        kind: String,
        text: String,
    },
}

impl ImportError {
    /// The last line of the traceback Python printed for it ("UnicodeEncodeError: 'utf-8' codec ...").
    pub fn traceback_line(&self) -> String {
        match self {
            ImportError::Uncaught { kind, text } => format!("{kind}: {text}"),
            other => other.to_string(),
        }
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ImportError::Refused(text) | ImportError::VerificationFailed(text) | ImportError::Uncaught { text, .. } => {
                f.write_str(text)
            }
        }
    }
}

fn refused(text: String) -> ImportError {
    ImportError::Refused(text)
}

/// What a finished import copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied {
    pub files: usize,
    pub bytes: u64,
    pub verified: bool,
    pub source_unchanged: bool,
    pub locked: bool,
    pub not_brought_over: Vec<String>,
}

/// What the tests change about an import: when a source counts as quiet, how files are hashed when they are
/// checked, what happens as each file is copied, and a folder that cannot be read; and what the portable takeover
/// changes: one file written in other bytes than the source's.
pub struct Hooks<'a> {
    pub quiet_seconds: f64,
    /// The digest of a file: of each copy when the copy is checked, of each source file when it is looked at again.
    pub hash: &'a mut dyn FnMut(&Path) -> io::Result<Digest>,
    /// Called with each source file just before it is copied.
    pub copying: &'a mut dyn FnMut(&Path),
    /// Called with each folder before it is read; an error stands for a folder that cannot be read.
    pub reading: &'a mut dyn FnMut(&Path) -> io::Result<()>,
    /// Whether the person stopped the import (Ctrl+C sets [`STOPPED`]).
    pub stopped: &'a dyn Fn() -> bool,
    /// A file the copy holds in other bytes than the source's (None for an import: every file is copied as it is).
    pub replace: Option<Replace<'a>>,
}

/// One file of the source written to the copy in other bytes: the portable takeover's `Local State`, whose key the
/// copy holds protected, so the clear key never reaches the destination. The source file is read once and hashed
/// as it is read; its bytes go to `with`, and what `with` gives is written instead. The check after the copy
/// compares the copy with the digest of what was written, and the source, read again, with its own digest. The
/// written file gets the time it was written (as a file the program writes itself), not the source's.
pub struct Replace<'a> {
    /// The file, relative to the source folder (as `Path::new("Local State")`); on Windows its name in any case.
    pub file: &'a Path,
    /// The source file's bytes as read -> the bytes the copy holds.
    pub with: &'a mut dyn FnMut(&[u8]) -> Vec<u8>,
}

/// The parts of `path` as Python compares them: without regard to case on Windows.
fn parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| {
            let text = part.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

/// Whether one of the two folders is the other or inside it (as Python compares paths: without regard to case on
/// Windows).
pub fn overlap(a: &Path, b: &Path) -> bool {
    let (a, b) = (parts(a), parts(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// `path` relative to `root`, with `/` between its parts (as the Python tool named files).
fn posix(path: &Path, root: &Path) -> String {
    let rel = path.strip_prefix(root).unwrap_or(path);
    rel.components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a browser has `user_data` open: on Windows its `lockfile`; on Linux its `SingletonLock` link, read the
/// way Chromium reads it ("<host name>-<process id>", a live process of this computer).
pub fn running(user_data: &Path) -> bool {
    if user_data.join("lockfile").exists() {
        return true;
    }
    let lock = user_data.join("SingletonLock");
    match fs::symlink_metadata(&lock) {
        Ok(meta) if meta.file_type().is_symlink() => lock_is_live(&lock),
        _ => false,
    }
}

#[cfg(unix)]
fn lock_is_live(lock: &Path) -> bool {
    extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> std::ffi::c_int;
        fn kill(pid: i32, signal: std::ffi::c_int) -> std::ffi::c_int;
    }
    let Ok(target) = fs::read_link(lock) else { return true };
    let target = target.to_string_lossy();
    let (host, pid) = match target.rfind('-') {
        Some(at) => (&target[..at], &target[at + 1..]),
        None => ("", &target[..]),
    };
    let mut name = [0 as std::ffi::c_char; 256];
    // SAFETY: a buffer and its length; gethostname NUL-terminates what fits.
    let this = if unsafe { gethostname(name.as_mut_ptr(), name.len() - 1) } == 0 {
        // SAFETY: NUL-terminated within the buffer (its last byte is never written)
        unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    } else {
        String::new()
    };
    // another computer's lock, or one Thoron cannot read: assume it is in use
    if host != this || pid.is_empty() || !pid.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let Ok(pid) = pid.parse::<i32>() else { return true };
    // SAFETY: signal 0 only asks whether the process exists.
    if unsafe { kill(pid, 0) } == 0 {
        return true;
    }
    const ESRCH: i32 = 3;
    // no such process: the browser ended without removing it
    io::Error::last_os_error().raw_os_error() != Some(ESRCH)
}

#[cfg(windows)]
fn lock_is_live(_lock: &Path) -> bool {
    // Chromium on Windows marks a running folder with `lockfile`; a Linux lock link here names another computer
    true
}

enum WalkError {
    Link(PathBuf),
    Io(io::Error),
}

impl From<io::Error> for WalkError {
    fn from(error: io::Error) -> Self {
        WalkError::Io(error)
    }
}

/// The files and the folders under `root`. Any error stops the walk (never a silent skip); junctions and links
/// are refused, so nothing outside the profile can be pulled in (the browser's own process-singleton links at the
/// top are no profile data and are left out).
fn walk(
    root: &Path,
    reading: &mut dyn FnMut(&Path) -> io::Result<()>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), WalkError> {
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        reading(&folder)?;
        for entry in fs::read_dir(&folder).map_err(|error| os_words(error, &folder))? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if folder == root && kind.is_symlink() && SINGLETONS.iter().any(|name| entry.file_name() == *name) {
                continue;
            }
            let meta = entry.metadata()?;
            #[cfg(windows)]
            let reparse = std::os::windows::fs::MetadataExt::file_attributes(&meta) & REPARSE_POINT != 0;
            #[cfg(not(windows))]
            let reparse = false;
            let _ = &meta;
            if kind.is_symlink() || reparse {
                return Err(WalkError::Link(entry.path()));
            }
            if kind.is_dir() {
                stack.push(entry.path());
                dirs.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    Ok((files, dirs))
}

fn list(
    root: &Path,
    reading: &mut dyn FnMut(&Path) -> io::Result<()>,
) -> Result<(Vec<PathBuf>, Vec<PathBuf>), ImportError> {
    walk(root, reading).map_err(|error| match error {
        WalkError::Link(path) => refused(format!(
            "{} is a link or junction; refusing to follow it",
            path.display()
        )),
        WalkError::Io(error) => refused(format!(
            "cannot read part of {} ({error}); nothing was imported",
            root.display()
        )),
    })
}

fn seconds(time: SystemTime) -> f64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => after.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    }
}

/// The name of one of `files` written less than `quiet` seconds before `now`, or None. A date a little ahead of
/// this clock counts as now; one further ahead is a wrong clock, not a write, and is passed over.
pub fn recently_written(files: &[PathBuf], now: f64, quiet: f64) -> Option<String> {
    for path in files {
        // a file that cannot be read: the copy says which
        let Ok(written) = fs::metadata(path).and_then(|meta| meta.modified()) else {
            continue;
        };
        let written = thoron_common::python::st_time(written);
        if written <= now + CLOCK_SLACK && now - written.min(now) < quiet {
            return Some(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
        }
    }
    None
}

fn now() -> f64 {
    seconds(SystemTime::now())
}

fn read_json(path: &Path, most: u64) -> Option<Json> {
    if fs::metadata(path).ok()?.len() > most {
        return None;
    }
    let text = String::from_utf8(fs::read(path).ok()?).ok()?;
    Json::parse(&text)
}

/// Whether the browser of `user_data` locks its passwords and cookies to itself (`os_crypt` in its `Local State`
/// names an app-bound key). A file that cannot be read says no.
pub fn locked_to_its_browser(user_data: &Path) -> bool {
    let Some(state) = read_json(&user_data.join("Local State"), MOST_LOCAL_STATE_BYTES) else {
        return false;
    };
    let crypt = state.root().get("os_crypt");
    crypt.is_some_and(|crypt| crypt.is_map() && crypt.get("app_bound_encrypted_key").is_some_and(|key| key.truthy()))
}

/// No profile yet: absent, or only what an installer creates (an empty Crashpad folder).
fn is_fresh(dest: &Path) -> bool {
    if !dest.exists() {
        return true;
    }
    let mut stack = vec![dest.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let first = path.strip_prefix(dest).ok().and_then(|rel| rel.components().next());
            if path.is_file() && first.is_some_and(|part| part.as_os_str() != "Crashpad") {
                return false;
            }
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                stack.push(path);
            }
        }
    }
    true
}

fn stopped() -> bool {
    STOPPED.load(Ordering::SeqCst)
}

/// Copies `from` to `to` and gives the digest of what was copied; the copy keeps the original's times and
/// read-only mark, as Python's `shutil.copy2` keeps them.
fn copy_and_hash(from: &Path, to: &Path) -> io::Result<Digest> {
    let mut input = File::open(from).map_err(|error| open_words(error, from))?;
    let meta = input.metadata()?;
    // opened without emptying it first: when the target is the source itself (reached through a link), it must
    // be left as it is
    let mut output = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(to)
        .map_err(|error| open_words(error, to))?;
    if same_file(&input, &output)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the copy would be the file itself",
        ));
    }
    output.set_len(0)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        hasher.update(&buffer[..read]);
        output.write_all(&buffer[..read])?;
    }
    output
        .set_times(
            FileTimes::new()
                .set_accessed(meta.accessed()?)
                .set_modified(meta.modified()?),
        )
        .map_err(|error| os_words(error, to))?;
    drop(output);
    fs::set_permissions(to, meta.permissions()).map_err(|error| os_words(error, to))?;
    Ok(hasher.finish())
}

/// Sets bytes to zero in a way the compiler keeps (they held what a replacement was made from, a key perhaps).
fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: a valid, aligned byte of the slice; the volatile write keeps the zeroing from being left out.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
}

/// Reads `from` (hashing it as it is read), writes what `with` makes of its bytes to `to`; the digests of the
/// source as read and of what was written. The bytes read are zeroed once `with` is done with them.
fn replace_and_hash(from: &Path, to: &Path, with: &mut dyn FnMut(&[u8]) -> Vec<u8>) -> io::Result<(Digest, Digest)> {
    let mut input = File::open(from).map_err(|error| open_words(error, from))?;
    let mut output = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(to)
        .map_err(|error| open_words(error, to))?;
    if same_file(&input, &output)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the copy would be the file itself",
        ));
    }
    output.set_len(0)?;
    // room for the whole file at once, so the buffer is never moved and left behind unzeroed
    let size = usize::try_from(input.metadata()?.len()).unwrap_or(usize::MAX);
    let mut read = Vec::with_capacity(size.saturating_add(1));
    let digests = input.read_to_end(&mut read).and_then(|_| {
        let source = sha256::digest(&read);
        let written = with(&read);
        output.write_all(&written)?;
        Ok((source, sha256::digest(&written)))
    });
    read.resize(read.capacity(), 0);
    wipe(&mut read);
    digests
}

/// `error` in the words Python's `open()` gave for it on `path` (`[Errno 13] Permission denied: 'C:\x'`).
fn open_words(error: io::Error, path: &Path) -> io::Error {
    let words = thoron_common::python::open_error(&error, &path.to_string_lossy()).message;
    io::Error::new(error.kind(), words)
}

/// `error` in the words Python's `os` functions gave for it on `path` (`[WinError 3] The system cannot find the path
/// specified: 'C:\x'`).
fn os_words(error: io::Error, path: &Path) -> io::Error {
    let words = thoron_common::python::os_error(&error, &path.to_string_lossy()).message;
    io::Error::new(error.kind(), words)
}

/// Whether two open files are one file on disk (the same volume and file index on Windows, the same device and
/// inode elsewhere).
#[cfg(unix)]
fn same_file(a: &File, b: &File) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let (a, b) = (a.metadata()?, b.metadata()?);
    Ok(a.dev() == b.dev() && a.ino() == b.ino())
}

#[cfg(windows)]
fn same_file(a: &File, b: &File) -> io::Result<bool> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Information {
        attributes: u32,
        created: [u32; 2],
        accessed: [u32; 2],
        written: [u32; 2],
        volume: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(file: *mut std::ffi::c_void, information: *mut Information) -> i32;
    }
    let identity = |file: &File| {
        let mut information = Information::default();
        // SAFETY: an open file's handle and a structure of the size Windows writes (BY_HANDLE_FILE_INFORMATION).
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((information.volume, information.index_high, information.index_low))
    };
    Ok(identity(a)? == identity(b)?)
}

/// Imports the profile in `source` into `dest`.
pub fn import_profile(source: &Path, dest: &Path) -> Result<Copied, ImportError> {
    let mut hash = |path: &Path| sha256::file(path);
    let mut copying = |_: &Path| {};
    let mut reading = |_: &Path| Ok(());
    import_profile_with(
        source,
        dest,
        &mut Hooks {
            quiet_seconds: QUIET_SECONDS,
            hash: &mut hash,
            copying: &mut copying,
            reading: &mut reading,
            stopped: &stopped,
            replace: None,
        },
    )
}

pub fn import_profile_with(source: &Path, dest: &Path, hooks: &mut Hooks) -> Result<Copied, ImportError> {
    let (source, dest) = (resolve(source), resolve(dest));
    if !source.join("Local State").is_file() {
        return Err(refused(format!(
            "{} is not a browser 'User Data' folder (no 'Local State')",
            source.display()
        )));
    }
    if running(&source) {
        return Err(refused(
            "the source browser is running; close it completely first".into(),
        ));
    }
    if running(&dest) {
        return Err(refused(
            "the destination browser is running; close it completely first".into(),
        ));
    }
    if overlap(&source, &dest) {
        return Err(refused("the source and destination folders overlap".into()));
    }
    if !is_fresh(&dest) {
        return Err(refused(format!(
            "{} already holds a profile; nothing was changed",
            dest.display()
        )));
    }
    // a link or junction in the destination could lead into the source (or anywhere else): nothing is written
    // through one (Python's copy refused the same file as its own destination; this refuses any link there)
    if dest.exists() {
        list(&dest, &mut |_| Ok(()))?;
    }
    let (files, dirs) = list(&source, &mut *hooks.reading)?;
    if let Some(name) = recently_written(&files, now(), hooks.quiet_seconds) {
        return Err(refused(format!(
            "the source was written a moment ago ({name}), so its browser may still be closing; wait half a \
             minute and import again"
        )));
    }
    for folder in std::iter::once(&source).chain(&dirs) {
        let rel = folder.strip_prefix(&source).unwrap_or(Path::new(""));
        let target = if rel.as_os_str().is_empty() {
            dest.clone()
        } else {
            dest.join(rel)
        };
        fs::create_dir_all(&target).map_err(|error| {
            let error = os_words(error, &target);
            refused(format!(
                "cannot create folders in {} ({error}); the source is unchanged",
                dest.display()
            ))
        })?;
    }
    let partial = |what: String| {
        refused(format!(
            "{what}; the source is unchanged, and the partial copy in {} is only a copy and can be deleted before \
             trying again",
            dest.display()
        ))
    };
    // the source as it was copied: it must be the same after the import (ROADMAP P3.14); and what the copy must hold
    let mut copied: Vec<(PathBuf, String, Digest, Digest)> = Vec::with_capacity(files.len());
    let mut total = 0u64;
    for path in &files {
        if (hooks.stopped)() {
            return Err(partial("stopped".into()));
        }
        (hooks.copying)(path);
        let rel = path.strip_prefix(&source).unwrap_or(path);
        let replace = hooks
            .replace
            .as_mut()
            .filter(|replace| parts(replace.file) == parts(rel));
        let digests = match replace {
            Some(replace) => replace_and_hash(path, &dest.join(rel), &mut *replace.with),
            None => copy_and_hash(path, &dest.join(rel)).map(|digest| (digest, digest)),
        }
        .map_err(|error| partial(format!("copying {} failed ({error})", rel.display())))?;
        total += fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        copied.push((rel.to_path_buf(), posix(path, &source), digests.0, digests.1));
    }
    let mut mismatched = Vec::new();
    for (rel, name, _, digest) in &copied {
        if (hooks.stopped)() {
            return Err(partial("stopped".into()));
        }
        if (hooks.hash)(&dest.join(rel)).ok().as_ref() != Some(digest) {
            mismatched.push(name.clone());
        }
    }
    if !mismatched.is_empty() {
        return Err(ImportError::VerificationFailed(format!(
            "{} file(s) differ after copying (for example {}); the source is unchanged and the copy is left in {} \
             for inspection",
            mismatched.len(),
            python_list(&mismatched[..mismatched.len().min(3)]),
            dest.display()
        )));
    }
    let in_dest: HashSet<String> = list(&dest, &mut |_| Ok(()))?
        .0
        .iter()
        .map(|path| posix(path, &dest))
        .collect();
    let missing = copied.iter().filter(|(_, name, _, _)| !in_dest.contains(name)).count();
    if missing > 0 {
        return Err(ImportError::VerificationFailed(format!(
            "{missing} file(s) missing in the copy; the source is unchanged"
        )));
    }
    if running(&source) || running(&dest) {
        return Err(refused(
            "a browser was started during the import, so the copy may be inconsistent; the source is unchanged, \
             close both browsers and import again into a fresh folder"
                .into(),
        ));
    }
    let mut changed = Vec::new();
    for (rel, name, digest, _) in &copied {
        if (hooks.stopped)() {
            return Err(partial("stopped".into()));
        }
        let path = source.join(rel);
        if !path.is_file() || (hooks.hash)(&path).ok().as_ref() != Some(digest) {
            changed.push(name.clone());
        }
    }
    if !changed.is_empty() {
        return Err(ImportError::VerificationFailed(format!(
            "{} file(s) of the source changed during the import (for example {}); something else wrote to it",
            changed.len(),
            python_list(&changed[..changed.len().min(3)])
        )));
    }
    let locked = locked_to_its_browser(&source);
    Ok(Copied {
        files: files.len(),
        bytes: total,
        verified: true,
        source_unchanged: true,
        locked,
        not_brought_over: if locked {
            vec![LOCKED_NOTE.to_string()]
        } else {
            Vec::new()
        },
    })
}

// --- the report (ROADMAP P3.18) ------------------------------------------------------------------------------

/// A folder for the report's copies beside the profile it is in; what a run that was stopped left there goes
/// first, and the folder goes when the report is done, also when it fails or panics.
struct Scratch {
    folder: PathBuf,
    made: usize,
}

impl Scratch {
    fn new(near: &Path) -> io::Result<Scratch> {
        let folder = near.join(SCRATCH_NAME);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder)?;
        Ok(Scratch { folder, made: 0 })
    }

    /// A new empty folder inside, removed when the value is dropped.
    fn folder(&mut self) -> io::Result<TempFolder> {
        self.made += 1;
        let folder = self.folder.join(format!("tmp{}", self.made));
        fs::create_dir(&folder)?;
        Ok(TempFolder(folder))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct TempFolder(PathBuf);

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Watches the report's copies (the tests): each temporary folder as it is made.
pub type Seen<'a> = &'a mut dyn FnMut(&Path);

/// How many rows `table` of the SQLite database at `database` holds; None when it cannot be read. A copy of the
/// copy is opened, read only, so neither the profile nor its journal is touched.
fn count_rows(database: &Path, table: &str, scratch: &mut Scratch, seen: Seen) -> Option<u64> {
    if !database.is_file() {
        return None;
    }
    let folder = scratch.folder().ok()?;
    seen(&folder.0);
    let copy = folder.0.join("db");
    fs::copy(database, &copy).ok()?;
    let connection = sqlite::Connection::open(&copy, true).ok()?;
    let count = connection.integer(&format!("SELECT count(*) FROM {table}")).ok()??;
    u64::try_from(count).ok()
}

/// SQLite's own check of a copy of the database at `database`: "ok", or what is wrong (never its content).
fn database_check(database: &Path, scratch: &mut Scratch, seen: Seen) -> String {
    let folder = match scratch.folder() {
        Ok(folder) => folder,
        Err(_) => return "cannot be copied".into(),
    };
    seen(&folder.0);
    let copy = folder.0.join("db");
    if fs::copy(database, &copy).is_err() {
        return "cannot be copied".into();
    }
    let mut journal = database.as_os_str().to_owned();
    journal.push("-journal");
    let journal = PathBuf::from(journal);
    if journal.is_file() {
        let _ = fs::copy(&journal, folder.0.join("db-journal"));
    }
    let result = sqlite::Connection::open(&copy, false).and_then(|db| db.text("PRAGMA integrity_check"));
    match result {
        Ok(Some(text)) if text == "ok" => "ok".into(),
        Ok(_) => "damaged".into(),
        Err(error) => format!("cannot be opened ({})", error.python_name()),
    }
}

/// How many bookmarks the Bookmarks file at `path` holds; None when it cannot be read or is not what a browser
/// writes. The file comes from another browser's profile, so its size is capped and its tree is walked without
/// recursion: a crafted file gives None, never an error.
pub fn count_bookmarks(path: &Path) -> Option<u64> {
    count_bookmarks_up_to(path, MOST_BOOKMARKS_BYTES)
}

pub fn count_bookmarks_up_to(path: &Path, most: u64) -> Option<u64> {
    let data = read_json(path, most)?;
    let data = data.root();
    if !data.is_map() {
        return None;
    }
    let roots = match data.get("roots") {
        Some(roots) if roots.truthy() => roots,
        _ => return Some(0),
    };
    if !roots.is_map() {
        return None;
    }
    let (mut count, mut stack) = (0, roots.values());
    while let Some(node) = stack.pop() {
        if !node.is_map() {
            continue;
        }
        if node.get("type").is_some_and(|kind| kind.is_text("url")) {
            count += 1;
        }
        if let Some(children) = node.get("children").filter(|children| children.is_list()) {
            stack.extend(children.items());
        }
    }
    Some(count)
}

fn count_extensions(profile: &Path) -> u64 {
    let folder = profile.join("Extensions");
    if !folder.is_dir() {
        return 0;
    }
    let Ok(entries) = fs::read_dir(&folder) else { return 0 };
    entries
        .flatten()
        .filter(|entry| entry.path().is_dir() && entry.file_name() != "Temp")
        .count() as u64
}

/// Counts for one copied profile, and what could not be counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileReport {
    pub counts: Vec<(&'static str, u64)>,
    pub not_counted: Vec<String>,
    pub databases: Vec<String>,
    pub locked: Option<Vec<&'static str>>,
}

impl ProfileReport {
    pub fn count(&self, what: &str) -> u64 {
        self.counts
            .iter()
            .find(|(name, _)| *name == what)
            .map_or(0, |(_, n)| *n)
    }
}

/// The report of one copied profile.
pub fn profile_report(profile: &Path) -> io::Result<ProfileReport> {
    profile_report_with(profile, &mut |_| {})
}

pub fn profile_report_with(profile: &Path, seen: Seen) -> io::Result<ProfileReport> {
    let near = profile.parent().unwrap_or(profile);
    let mut scratch = Scratch::new(near)?;
    let stop = || io::Error::new(io::ErrorKind::Interrupted, "stopped");
    let (mut counts, mut not_counted) = (Vec::new(), Vec::new());
    let bookmarks = count_bookmarks(&profile.join("Bookmarks"));
    if bookmarks.is_none() && profile.join("Bookmarks").exists() {
        not_counted.push("bookmarks: the file could not be read".to_string());
    }
    counts.push(("bookmarks", bookmarks.unwrap_or(0)));
    for (what, name, table) in COUNTED {
        if stopped() {
            return Err(stop());
        }
        let found = count_rows(&profile.join(name), table, &mut scratch, seen);
        if found.is_none() && profile.join(name).exists() {
            not_counted.push(format!("{what}: the database could not be read"));
        }
        counts.push((what, found.unwrap_or(0)));
    }
    counts.push(("extensions", count_extensions(profile)));
    let mut damaged = Vec::new();
    for name in DATABASES {
        if stopped() {
            return Err(stop());
        }
        let path = profile.join(name);
        if path.is_file() {
            let found = database_check(&path, &mut scratch, seen);
            if found != "ok" {
                damaged.push(format!("{name}: {found}"));
            }
        }
    }
    if damaged.is_empty() {
        damaged.push("all ok".into());
    }
    Ok(ProfileReport {
        counts,
        not_counted,
        databases: damaged,
        locked: None,
    })
}

/// The report of an import into `dest`: counts and names only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub files: usize,
    pub bytes: u64,
    pub verified: bool,
    pub source_unchanged: bool,
    pub profiles: Vec<(String, ProfileReport)>,
    pub not_brought_over: Vec<String>,
}

/// The profiles in `dest` (folders with a `Preferences` file), in the order Python sorts paths.
fn profiles_in(dest: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found: Vec<PathBuf> = fs::read_dir(dest)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir() && path.join("Preferences").is_file())
        .collect();
    let key = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if cfg!(windows) {
            name.to_lowercase()
        } else {
            name
        }
    };
    found.sort_by_key(key);
    Ok(found)
}

pub fn import_report(dest: &Path, copied: &Copied) -> io::Result<Report> {
    let mut profiles = Vec::new();
    for folder in profiles_in(dest)? {
        let mut report = profile_report(&folder)?;
        if copied.locked {
            report.locked = Some(LOCKED.into_iter().filter(|what| report.count(what) > 0).collect());
        }
        profiles.push((
            folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            report,
        ));
    }
    Ok(Report {
        files: copied.files,
        bytes: copied.bytes,
        verified: copied.verified,
        source_unchanged: copied.source_unchanged,
        profiles,
        // the import copies the whole folder, so nothing is left out; a profile the browser keeps elsewhere, or
        // data a browser locks to itself, is named here when it is found
        not_brought_over: copied.not_brought_over.clone(),
    })
}

fn texts<'a>(items: impl IntoIterator<Item = &'a str>) -> Out {
    Out::List(items.into_iter().map(|item| Out::Text(item.to_string())).collect())
}

/// The report as JSON, as the Python tool wrote it (`json.dumps(report, indent=2)`).
pub fn report_json(report: &Report) -> String {
    let profiles = report
        .profiles
        .iter()
        .map(|(name, found)| {
            let mut fields = vec![
                (
                    "counts".to_string(),
                    Out::Map(
                        found
                            .counts
                            .iter()
                            .map(|(what, n)| (what.to_string(), Out::Int(*n)))
                            .collect(),
                    ),
                ),
                (
                    "not_counted".to_string(),
                    texts(found.not_counted.iter().map(String::as_str)),
                ),
                (
                    "databases".to_string(),
                    texts(found.databases.iter().map(String::as_str)),
                ),
            ];
            if let Some(locked) = &found.locked {
                fields.push(("locked".to_string(), texts(locked.iter().copied())));
            }
            (name.clone(), Out::Map(fields))
        })
        .collect();
    json::dumps(&Out::Map(vec![
        ("format".into(), Out::Text("thoron-import-report".into())),
        ("version".into(), Out::Int(1)),
        ("files".into(), Out::Int(report.files as u64)),
        ("bytes".into(), Out::Int(report.bytes)),
        ("verified".into(), Out::Bool(report.verified)),
        ("source_unchanged".into(), Out::Bool(report.source_unchanged)),
        ("profiles".into(), Out::Map(profiles)),
        (
            "not_brought_over".into(),
            texts(report.not_brought_over.iter().map(String::as_str)),
        ),
    ]))
}

/// `bytes` in GB with two decimals, rounded as Python's `f"{x:.2f}"` rounds (half to even, on the exact value).
pub fn gigabytes(bytes: u64) -> String {
    let scaled = u128::from(bytes) * 100;
    let (mut hundredths, rest) = (scaled >> 30, scaled & ((1 << 30) - 1));
    let half = 1u128 << 29;
    if rest > half || (rest == half && hundredths % 2 == 1) {
        hundredths += 1;
    }
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

/// The report as the tool prints it.
pub fn report_text(report: &Report) -> String {
    let mut lines = vec![format!(
        "import: copied {} files ({} GB), every file verified",
        report.files,
        gigabytes(report.bytes)
    )];
    for (name, found) in &report.profiles {
        let counts: Vec<String> = found.counts.iter().map(|(what, n)| format!("{n} {what}")).collect();
        lines.push(format!("  {name}: {}", counts.join(", ")));
        lines.extend(found.not_counted.iter().map(|why| format!("    not counted: {why}")));
        lines.extend(
            found
                .databases
                .iter()
                .filter(|d| *d != "all ok")
                .map(|d| format!("    database: {d}")),
        );
        for what in found.locked.iter().flatten() {
            lines.push(format!(
                "    {what}: copied, but locked to the browser they come from (see below)"
            ));
        }
    }
    for item in &report.not_brought_over {
        lines.push(format!("  not brought over: {item}"));
    }
    if report.not_brought_over.is_empty() {
        lines.push("  not brought over: nothing".into());
    }
    lines.join("\n")
}

/// What the program does with its two folders: the import, then its report beside the destination, written and
/// printed through `say`. The exit status: 0, or 1 when the import was refused, failed or was stopped.
pub fn run(source: &Path, dest: &Path, say: &mut dyn FnMut(&str)) -> u8 {
    let mut hash = |path: &Path| sha256::file(path);
    let mut copying = |_: &Path| {};
    let mut reading = |_: &Path| Ok(());
    let mut hooks = Hooks {
        quiet_seconds: QUIET_SECONDS,
        hash: &mut hash,
        copying: &mut copying,
        reading: &mut reading,
        stopped: &stopped,
        replace: None,
    };
    run_with(source, dest, &mut hooks, say)
}

pub fn run_with(source: &Path, dest: &Path, hooks: &mut Hooks, say: &mut dyn FnMut(&str)) -> u8 {
    let copied = match import_profile_with(source, dest, hooks) {
        Ok(copied) => copied,
        Err(error) => {
            say(&format!("import: {error}"));
            return 1;
        }
    };
    let dest = resolve(dest);
    let report = match import_report(&dest, &copied) {
        Ok(report) => report,
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            say(&format!(
                "import: stopped; the copy in {} is complete and verified, its report was not made",
                dest.display()
            ));
            return 1;
        }
        Err(error) => {
            say(&format!(
                "import: the copy in {} is complete and verified, but its report could not be made ({error})",
                dest.display()
            ));
            return 1;
        }
    };
    let place = dest.parent().unwrap_or(&dest).join(REPORT_NAME);
    let mut written = report_json(&report) + "\n";
    if cfg!(windows) {
        // as Python wrote a text file on Windows
        written = written.replace('\n', "\r\n");
    }
    if let Err(error) = fs::write(&place, written).map_err(|error| open_words(error, &place)) {
        say(&format!(
            "import: the report could not be written beside the destination ({error})"
        ));
    }
    say(&report_text(&report));
    0
}

#[cfg(test)]
mod tests;
