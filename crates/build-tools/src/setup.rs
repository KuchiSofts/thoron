// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.
//
// The work of Thorium's setup.py (Copyright (c) 2026 Alex313031 and gz83), written again in Rust.

//! Upstream's overlays copied over a Chromium tree, its patch series applied and its strings merged: what upstream's
//! setup.py did, with the same options, words, files and exit codes, and Thoron's own step in it (the translations
//! of Thoron's messages merged after upstream's).
//!
//! It still starts three scripts of upstream's tree, which stay Python: `patch_scripts/series/apply_series.py`,
//! `patch_scripts/grd_rebase/sync_grd_strings.py` and `patch_scripts/grd_rebase/merge_thorium_xtb.py`, with the
//! interpreter and the command lines setup.py gave them.
//!
//! What is not as Python did it, on purpose:
//! - `git` is looked for on PATH only, never in the current folder first (Windows' own rule for programs);
//! - a folder's extended attributes are not copied with its times and mode (Linux);
//! - `~name`, and `~` when HOME is not set, are looked up in /etc/passwd only (Linux);
//! - when more than a block of text waits for stdout as an error comes, Python wrote part of it before the error's
//!   line; here all of it comes after (the order of the lines when less waits is Python's);
//! - the program names itself `thoron-build setup` where setup.py named itself, in its errors and in "Cleaning
//!   files no longer published by thoron-build setup";
//! - on Windows a setup manifest path with a colon in it is invalid: setup.py joined such a part as a drive, which
//!   could take the path off the Chromium tree.
//!
//! [`UPSTREAM_SETUP_BLOB`] names the setup.py this was written from. `thoron-build source-tree` refuses a pinned
//! upstream commit that carries another one, so a change upstream makes there is carried over here first.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::py::{self, Failure};
use thoron_common::pyargs::{self, Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};
use thoron_common::python as pyo;

/// The exit status of a setup that failed in a way it knows.
pub const EXIT_FAILURE: i32 = 111;
/// The file of upstream's tree this module stands in for.
pub const UPSTREAM_SCRIPT: &str = "setup.py";
/// The git blob of upstream's setup.py that this module was written from.
pub const UPSTREAM_SETUP_BLOB: &str = "7a4ff1fcda7dbd1a2b994d44330144846efa7fbf";
/// The git blob of that setup.py with Thoron's step in it, as source/overlay carried it before this module.
pub const THORON_SETUP_BLOB: &str = "b05dd85738db8b03975645bf3fb35bdd7627066f";
/// The setup.py files this module does the work of.
pub const SETUP_BLOBS: [&str; 2] = [UPSTREAM_SETUP_BLOB, THORON_SETUP_BLOB];

const OVERLAY_COMPONENTS: [&str; 5] = ["chrome", "components", "content", "third_party", "ui"];
const PAK_METADATA_FILES: [&str; 3] = ["README.chromium", "LICENSE", "OWNERS"];
const GRD_SYNC_CONFIG_OPTIONS: [(&str, &str); 3] = [
    ("--file-allowlist", "file_allowlist.csv"),
    ("--message-allowlist", "message_allowlist.csv"),
    ("--feature-message-ownership", "feature_patch_message_ownership.csv"),
];
/// Thoron: string files a newer Chromium moved: the file that shows the move (where it was, where it is now) and
/// the paths to write again in upstream's string lists. Upstream's lists keep the old paths, so the setup hands its
/// scripts copies with the new ones and upstream's files stay as they are.
/// A string file Chromium moved: its old path, its new path, and the path parts to change in the lists.
pub type MovedStringFile = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

pub const MOVED_STRING_FILES: [MovedStringFile; 1] = [(
    "chromeos/chromeos_strings.grd",
    "chromeos/resources/chromeos_strings.grd",
    &[
        (
            "chromeos/chromeos_strings.grd",
            "chromeos/resources/chromeos_strings.grd",
        ),
        (
            "chromeos/strings/chromeos_strings_",
            "chromeos/resources/chromeos_strings_",
        ),
    ],
)];
/// Where the copies of the string lists with moved paths go, in Chromium's `out`.
const MOVED_LISTS_FOLDER: &str = "thoron-string-lists";
const SETUP_MANIFEST_NAME: &str = ".thorium-setup-files.json";
/// (profile, the folder of its files, its wrapper for Linux).
const SIMD_PROFILES: [(&str, &str, &str); 5] = [
    ("avx512", "AVX512", "wrapper-avx512"),
    ("avx2", "AVX2", "wrapper-avx2"),
    ("sse4", "SSE4.1", "wrapper-sse4"),
    ("sse3", "SSE3", "wrapper-sse3"),
    ("sse2", "SSE2", "wrapper-sse2"),
];
/// The options that choose a profile, with the profile each one names.
const PROFILE_OPTIONS: [(&str, &str); 10] = [
    ("--mac", "mac"),
    ("--raspi", "raspi"),
    ("--woa", "woa"),
    ("--avx512", "avx512"),
    ("--avx2", "avx2"),
    ("--sse4", "sse4"),
    ("--sse3", "sse3"),
    ("--sse2", "sse2"),
    ("--android", "android"),
    ("--cros", "cros"),
];

pub const DESCRIPTION: &str = "Copy upstream files and patches over the Chromium tree.";
pub const EPILOG: &str = "For optimized LLVM builds, run infra/build_llvm.py after this setup script and before \
                          building. Restore a clean Chromium tree with version.py before switching setup profiles.";

// ---------------------------------------------------------------------------------------------------------------
// How setup ends early

/// Why setup stopped before its end.
#[derive(Debug, Clone, PartialEq)]
pub enum Abort {
    /// An expected setup or copy failure (Python's SetupError): its words, exit status 111.
    Setup(String),
    /// An OSError nothing caught on the way: "filesystem operation failed", exit status 111.
    Os(String),
    /// Ctrl+C: exit status 130.
    Interrupted,
    /// Any other exception: the last line of Python's traceback, exit status 1.
    Crash(Failure),
}

type Done<T> = std::result::Result<T, Abort>;

fn failed(message: String) -> Abort {
    Abort::Setup(message)
}

/// `str(OSError)` of one of Python's `os` functions on `path`.
fn os_text(error: &io::Error, path: &Path) -> String {
    pyo::os_error(error, &py::show(path)).message
}

/// `str(OSError)` of Python's `open()` on `path`.
fn open_text(error: &io::Error, path: &Path) -> String {
    pyo::open_error(error, &py::show(path)).message
}

/// `str(OSError)` of an error that names no file (reading or writing an open one).
fn plain_text(error: &io::Error) -> String {
    let named = pyo::open_error(error, "x").message;
    named.strip_suffix(": 'x'").unwrap_or(&named).to_string()
}

// ---------------------------------------------------------------------------------------------------------------
// Where the words go and how child programs run

/// Where setup's words go, and how its child programs run.
pub trait Console {
    /// Text for stdout, kept back for as long as Python would keep it back.
    fn out(&mut self, text: &str);
    /// What waits for stdout is written (`print(..., flush=True)`, and the end of the program).
    fn flush(&mut self);
    /// Text for stderr, written at once.
    fn err(&mut self, text: &str);
    /// A child program that writes where setup writes (`subprocess.run(command, cwd=cwd)`): its exit status.
    fn run(&mut self, command: &[String], cwd: &Path) -> io::Result<i64>;
    /// A child program whose output is kept (`stdout=PIPE, stderr=PIPE`): its exit status and its stdout.
    fn capture(&mut self, command: &[String]) -> io::Result<(i64, Vec<u8>)>;
    /// `shutil.which(program)`.
    fn which(&self, program: &str) -> Option<String> {
        which(program, &|name| std::env::var(name).ok())
    }
    /// Whether Ctrl+C came.
    fn stopped(&self) -> bool {
        false
    }
}

use thoron_common::python::returncode;

fn child(command: &[String], cwd: Option<&Path>, env: Option<&[(String, String)]>) -> Command {
    let mut cmd = Command::new(&command[0]);
    cmd.args(&command[1..]);
    if let Some(cwd) = cwd {
        cmd.current_dir(cwd);
    }
    for (key, value) in env.unwrap_or_default() {
        cmd.env(key, value);
    }
    cmd
}

fn captured(mut cmd: Command) -> io::Result<(i64, Vec<u8>)> {
    // standard input as Python left it: the child's own, not closed (output() would close it)
    let out = cmd
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()?;
    Ok((returncode(out.status), out.stdout))
}

/// This program's own stdout and stderr; child programs write there too.
pub struct Terminal {
    /// The text Python holds back when stdout is a file or a pipe (it writes a block at a time there).
    waiting: Option<Vec<u8>>,
}

impl Terminal {
    pub fn new() -> Terminal {
        Terminal {
            waiting: (!io::stdout().is_terminal()).then(Vec::new),
        }
    }
}

impl Default for Terminal {
    fn default() -> Terminal {
        Terminal::new()
    }
}

impl Console for Terminal {
    fn out(&mut self, text: &str) {
        match &mut self.waiting {
            Some(waiting) => waiting.extend_from_slice(text.as_bytes()),
            None => {
                let mut stdout = io::stdout().lock();
                let _ = stdout.write_all(text.as_bytes());
                let _ = stdout.flush();
            }
        }
    }

    fn flush(&mut self) {
        let mut stdout = io::stdout().lock();
        if let Some(waiting) = &mut self.waiting {
            let _ = stdout.write_all(waiting);
            waiting.clear();
        }
        let _ = stdout.flush();
    }

    fn err(&mut self, text: &str) {
        let _ = io::stderr().write_all(text.as_bytes());
    }

    fn run(&mut self, command: &[String], cwd: &Path) -> io::Result<i64> {
        self.flush();
        child(command, Some(cwd), None).status().map(returncode)
    }

    fn capture(&mut self, command: &[String]) -> io::Result<(i64, Vec<u8>)> {
        captured(child(command, None, None))
    }

    fn stopped(&self) -> bool {
        STOPPED.load(Ordering::SeqCst)
    }
}

/// Everything in one text, stderr with stdout as a pipe joins them (`stderr=subprocess.STDOUT`): what the build
/// pipeline keeps as its log. Child programs get `env`.
pub struct Merged {
    env: Vec<(String, String)>,
    waiting: Vec<u8>,
    bytes: Vec<u8>,
}

impl Merged {
    pub fn new(env: Vec<(String, String)>) -> Merged {
        Merged {
            env,
            waiting: Vec::new(),
            bytes: Vec::new(),
        }
    }

    /// All that was written, read as UTF-8 text with universal newlines.
    pub fn finish(mut self) -> String {
        self.flush();
        py::universal_newlines(&String::from_utf8_lossy(&self.bytes))
    }
}

impl Console for Merged {
    fn out(&mut self, text: &str) {
        self.waiting.extend_from_slice(text.as_bytes());
    }

    fn flush(&mut self) {
        self.bytes.append(&mut self.waiting);
    }

    fn err(&mut self, text: &str) {
        self.bytes.extend_from_slice(text.as_bytes());
    }

    fn run(&mut self, command: &[String], cwd: &Path) -> io::Result<i64> {
        self.flush();
        let (mut reader, writer, writer2) = py::merged_pipe().map_err(|f| io::Error::other(f.message))?;
        let mut cmd = child(command, Some(cwd), Some(&self.env));
        cmd.stdout(writer).stderr(writer2);
        let mut child = cmd.spawn()?;
        drop(cmd); // our ends of the pipe's writing side: the reader sees its end when the child is done
        reader.read_to_end(&mut self.bytes)?;
        child.wait().map(returncode)
    }

    fn capture(&mut self, command: &[String]) -> io::Result<(i64, Vec<u8>)> {
        captured(child(command, None, Some(&self.env)))
    }
}

/// `print(text)`.
fn say(console: &mut dyn Console, text: &str) {
    console.out(&format!("{text}\n"));
}

/// Ctrl+C ends the work where Python's KeyboardInterrupt did: before the next step.
fn alive(console: &dyn Console) -> Done<()> {
    if console.stopped() {
        return Err(Abort::Interrupted);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// Ctrl+C

/// Set by Ctrl+C once [`catch_ctrl_c`] was called.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
mod stop {
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }

    unsafe extern "system" fn handler(kind: u32) -> i32 {
        // Ctrl+C: setup stops before its next step and says so; Ctrl+Break ends it, as it ended Python
        if kind == 0 {
            super::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
            return 1;
        }
        0
    }

    pub fn catch() {
        // SAFETY: the handler only stores to an atomic, which is safe on the console's own thread.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
}

#[cfg(unix)]
mod stop {
    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }

    extern "C" fn handler(_: i32) {
        super::STOPPED.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn catch() {
        const SIGINT: i32 = 2;
        const SIG_IGN: usize = 1;
        let ours = handler as extern "C" fn(i32) as usize;
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe; SIG_IGN is a valid disposition.
        unsafe {
            // Python leaves an ignored Ctrl+C ignored (a program started in the background by a script), and the
            // programs setup starts inherit that
            if signal(SIGINT, ours) == SIG_IGN {
                signal(SIGINT, SIG_IGN);
            }
        }
    }
}

/// From here on Ctrl+C sets [`STOPPED`] and does not end the program by itself.
pub fn catch_ctrl_c() {
    stop::catch();
}

// ---------------------------------------------------------------------------------------------------------------
// Python's own helpers that setup.py used

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// `ntpath.expandvars(path)`: `%name%`, `$name` and `${name}`, nothing inside single quotes, an unknown name left
/// as it is.
pub fn nt_expandvars(path: &str, env: Env) -> String {
    if !path.contains('$') && !path.contains('%') {
        return path.to_string();
    }
    let is_var = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut rest: Vec<char> = path.chars().collect();
    let mut res = String::new();
    let mut index: isize = 0;
    while index < rest.len() as isize {
        let at = index as usize;
        let c = rest[at];
        let next = rest.get(at + 1).copied();
        match c {
            '\'' => {
                // no expansion within single quotes
                rest = rest[at + 1..].to_vec();
                res.push('\'');
                match rest.iter().position(|&x| x == '\'') {
                    Some(end) => {
                        res.extend(&rest[..=end]);
                        index = end as isize;
                    }
                    None => {
                        res.extend(&rest);
                        index = rest.len() as isize - 1;
                    }
                }
            }
            '%' if next == Some('%') => {
                res.push('%');
                index += 1;
            }
            '%' => {
                rest = rest[at + 1..].to_vec();
                match rest.iter().position(|&x| x == '%') {
                    Some(end) => {
                        let var: String = rest[..end].iter().collect();
                        res.push_str(&env(&var).unwrap_or_else(|| format!("%{var}%")));
                        index = end as isize;
                    }
                    None => {
                        res.push('%');
                        res.extend(&rest);
                        index = rest.len() as isize - 1;
                    }
                }
            }
            '$' if next == Some('$') => {
                res.push('$');
                index += 1;
            }
            '$' if next == Some('{') => {
                rest = rest[at + 2..].to_vec();
                match rest.iter().position(|&x| x == '}') {
                    Some(end) => {
                        let var: String = rest[..end].iter().collect();
                        res.push_str(&env(&var).unwrap_or_else(|| format!("${{{var}}}")));
                        index = end as isize;
                    }
                    None => {
                        res.push_str("${");
                        res.extend(&rest);
                        index = rest.len() as isize - 1;
                    }
                }
            }
            '$' => {
                let mut var = String::new();
                let mut end = at + 1;
                while end < rest.len() && is_var(rest[end]) {
                    var.push(rest[end]);
                    end += 1;
                }
                res.push_str(&env(&var).unwrap_or_else(|| format!("${var}")));
                // the character that ended the name is read again by the loop
                index = end as isize - 1;
            }
            _ => res.push(c),
        }
        index += 1;
    }
    res
}

/// `posixpath.expandvars(path)`: `$name` and `${name}`, an unknown name left as it is.
pub fn posix_expandvars(path: &str, env: Env) -> String {
    if !path.contains('$') {
        return path.to_string();
    }
    let mut path = path.to_string();
    let mut from = 0;
    while let Some((start, end, name)) = find_variable(&path, from) {
        match env(&name) {
            None => from = end,
            Some(value) => {
                let tail = path[end..].to_string();
                path.truncate(start);
                path.push_str(&value);
                from = path.len();
                path.push_str(&tail);
            }
        }
    }
    path
}

/// The next `\$(\w+|\{[^}]*\})` (ASCII) at or after `from`: where it starts and ends, and the name.
fn find_variable(text: &str, from: usize) -> Option<(usize, usize, String)> {
    let bytes = text.as_bytes();
    let mut start = from;
    while start < bytes.len() {
        if bytes[start] == b'$' {
            let after = start + 1;
            if bytes.get(after) == Some(&b'{') {
                if let Some(length) = text[after + 1..].find('}') {
                    let end = after + 1 + length;
                    return Some((start, end + 1, text[after + 1..end].to_string()));
                }
            }
            let word = bytes[after.min(bytes.len())..]
                .iter()
                .take_while(|b| b.is_ascii_alphanumeric() || **b == b'_')
                .count();
            if word > 0 {
                return Some((start, after + word, text[after..after + word].to_string()));
            }
        }
        start += 1;
    }
    None
}

/// `os.path.expandvars(path)`.
pub fn expandvars(path: &str, env: Env) -> String {
    if cfg!(windows) {
        nt_expandvars(path, env)
    } else {
        posix_expandvars(path, env)
    }
}

/// `os.path.expanduser` of the first part of a path (`~` or `~name`, no separator in it): the home folder, or the
/// part as it is when there is none to give.
fn user_home(part: &str, env: Env) -> String {
    let name = &part[1..];
    if cfg!(windows) {
        let home = match env("USERPROFILE") {
            Some(profile) => profile,
            None => match env("HOMEPATH") {
                Some(home_path) => thoron_common::paths::os_join(&env("HOMEDRIVE").unwrap_or_default(), &home_path),
                None => return part.to_string(),
            },
        };
        if name.is_empty() || env("USERNAME").as_deref() == Some(name) {
            return home;
        }
        // another user's folder is guessed beside this one's, when this one is named after its user
        let folder = Path::new(&home);
        let named = folder.file_name().map(|n| n.to_string_lossy().into_owned());
        if named.is_none() || named != env("USERNAME") {
            return part.to_string();
        }
        return match folder.parent() {
            Some(parent) => py::show(&parent.join(name)),
            None => part.to_string(),
        };
    }
    // (the field of /etc/passwd to look at, what it must be): the user's name, or this user's number without HOME
    let wanted = if name.is_empty() {
        (2, user_id())
    } else {
        (0, name.to_string())
    };
    let listed = || {
        fs::read_to_string("/etc/passwd").ok().and_then(|users| {
            users
                .lines()
                .map(|line| line.split(':').collect::<Vec<_>>())
                .find(|fields| fields.len() > 5 && fields[wanted.0] == wanted.1)
                .map(|fields| fields[5].to_string())
        })
    };
    let home = if name.is_empty() {
        env("HOME").or_else(listed)
    } else {
        listed()
    };
    match home {
        Some(home) => {
            let home = home.trim_end_matches('/');
            if home.is_empty() { "/" } else { home }.to_string()
        }
        None => part.to_string(),
    }
}

/// `str(os.getuid())`; nothing that a line of /etc/passwd could hold on Windows, which has no such file.
fn user_id() -> String {
    #[cfg(unix)]
    {
        extern "C" {
            fn getuid() -> u32;
        }
        // SAFETY: getuid takes nothing, changes nothing and cannot fail.
        unsafe { getuid() }.to_string()
    }
    #[cfg(not(unix))]
    {
        String::from(":")
    }
}

/// `Path.expanduser()`: a leading `~` or `~name` made the home folder; RuntimeError when there is none.
pub fn expanduser(path: &Path, env: Env) -> Done<PathBuf> {
    let mut parts = path.components();
    let Some(std::path::Component::Normal(first)) = parts.next() else {
        return Ok(path.to_path_buf());
    };
    let first = first.to_string_lossy();
    if !first.starts_with('~') {
        return Ok(path.to_path_buf());
    }
    let home = user_home(&first, env);
    if home.starts_with('~') {
        return Err(Abort::Crash(Failure::new(
            "RuntimeError",
            "Could not determine home directory.",
        )));
    }
    let mut out = PathBuf::from(py::path_str(&home));
    out.extend(parts);
    Ok(out)
}

/// `shlex.quote(arg)`.
pub fn shlex_quote(arg: &str) -> String {
    if arg.is_empty() {
        return "''".into();
    }
    if arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c))
    {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\"'\"'"))
}

/// A command line as setup.py printed it: `subprocess.list2cmdline` on Windows, `shlex.join` elsewhere.
pub fn printable(command: &[String]) -> String {
    if cfg!(windows) {
        py::list2cmdline(command)
    } else {
        command.iter().map(|arg| shlex_quote(arg)).collect::<Vec<_>>().join(" ")
    }
}

/// `shutil.which(program)` of Python 3.12 for a program named without a folder: the first match on PATH, on
/// Windows with the extensions of PATHEXT as they are written there (`git.EXE`). The current folder is not
/// searched first, as Python did on Windows.
pub fn which(program: &str, env: Env) -> Option<String> {
    let path = env("PATH").unwrap_or_else(|| if cfg!(windows) { ".;C:\\bin" } else { "/bin:/usr/bin" }.to_string());
    if path.is_empty() {
        return None;
    }
    let mut names = vec![program.to_string()];
    if cfg!(windows) {
        let source = env("PATHEXT")
            .filter(|text| !text.is_empty())
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WS;.MSC".to_string());
        let extensions: Vec<&str> = source.split(';').filter(|e| !e.is_empty()).collect();
        names.extend(extensions.iter().map(|e| format!("{program}{e}")));
        let suffix = match program.rfind('.') {
            Some(dot) if dot > 0 => program[dot..].to_uppercase(),
            _ => String::new(),
        };
        if !extensions.iter().any(|e| e.to_uppercase() == suffix) {
            // the name as it is comes last unless its own extension is one that runs
            let plain = names.remove(0);
            names.push(plain);
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for folder in path.split(if cfg!(windows) { ';' } else { ':' }) {
        let key = if cfg!(windows) {
            folder.replace('/', "\\").to_lowercase()
        } else {
            folder.to_string()
        };
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        for name in &names {
            let full = thoron_common::paths::os_join(folder, name);
            if runs(Path::new(&full)) {
                return Some(full);
            }
        }
    }
    None
}

/// `os.path.exists(p) and os.access(p, os.F_OK | os.X_OK) and not os.path.isdir(p)`.
fn runs(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else { return false };
    #[cfg(unix)]
    let can_run = {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    };
    // Windows has no bit for it: a file that is there can be run
    #[cfg(windows)]
    let can_run = true;
    !meta.is_dir() && can_run
}

// ---------------------------------------------------------------------------------------------------------------
// Files as pathlib and shutil see them

/// Whether an error of `stat` means "not there" to pathlib (`exists()`, `is_file()` and `is_dir()` answer False);
/// any other one is raised.
fn not_there(error: &io::Error) -> bool {
    if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) {
        return true;
    }
    let codes: &[i32] = if cfg!(windows) {
        &[2, 3, 15, 18, 21, 53, 67, 123, 161, 206, 1921]
    } else {
        &[2, 9, 20, 40]
    };
    error.raw_os_error().is_some_and(|code| codes.contains(&code))
}

fn stat(path: &Path) -> Done<Option<fs::Metadata>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if not_there(&error) => Ok(None),
        Err(error) => Err(Abort::Os(os_text(&error, path))),
    }
}

fn exists(path: &Path) -> Done<bool> {
    Ok(stat(path)?.is_some())
}

fn is_file(path: &Path) -> Done<bool> {
    Ok(stat(path)?.is_some_and(|meta| meta.is_file()))
}

fn is_dir(path: &Path) -> Done<bool> {
    Ok(stat(path)?.is_some_and(|meta| meta.is_dir()))
}

/// `repr(path)` of a pathlib path: `WindowsPath('C:/a/b')`.
fn path_repr(path: &Path) -> String {
    if cfg!(windows) {
        format!("WindowsPath({})", py::repr(&py::show(path).replace('\\', "/")))
    } else {
        format!("PosixPath({})", py::repr(&py::show(path)))
    }
}

/// `os.path.samefile(a, b)`, False when either cannot be read.
fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::metadata(a), fs::metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        match (fs::canonicalize(a), fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }
}

fn is_fifo(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        fs::metadata(path).is_ok_and(|meta| meta.file_type().is_fifo())
    }
    #[cfg(windows)]
    {
        let _ = path;
        false
    }
}

/// `os.chmod(path, stat.S_IMODE(meta.st_mode))`: the mode bits, on Windows whether the file is read-only.
fn set_mode(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(meta.permissions().mode() & 0o7777))
    }
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(path)?.permissions();
        permissions.set_readonly(meta.permissions().readonly());
        fs::set_permissions(path, permissions)
    }
}

/// `Path.mkdir(parents=True, exist_ok=True)`. Err: the error and the folder it is about, which may be one above.
fn mkdir_parents(path: &Path) -> Result<(), (io::Error, PathBuf)> {
    let there = |error: io::Error| match fs::metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        _ => Err((error, path.to_path_buf())),
    };
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => match path.parent() {
            Some(parent) if parent != path && !parent.as_os_str().is_empty() => {
                mkdir_parents(parent)?;
                match fs::create_dir(path) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Err((error, path.to_path_buf())),
                    Err(error) => there(error),
                }
            }
            _ => Err((error, path.to_path_buf())),
        },
        Err(error) => there(error),
    }
}

/// `os.makedirs(path, exist_ok=True)`. Err: the error and the folder it is about.
fn makedirs(path: &Path) -> Result<(), (io::Error, PathBuf)> {
    let head = path.parent().filter(|head| !head.as_os_str().is_empty());
    if let (Some(head), Some(_)) = (head, path.file_name()) {
        if fs::metadata(head).is_err() {
            match makedirs(head) {
                // another program made it meanwhile
                Err((error, _)) if error.kind() == io::ErrorKind::AlreadyExists => {}
                other => other?,
            }
        }
    }
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) => match fs::metadata(path) {
            Ok(meta) if meta.is_dir() => Ok(()),
            _ => Err((error, path.to_path_buf())),
        },
    }
}

/// Every byte of `from` written to `to`. Err: the error, and how many bytes were written before it.
fn copy_bytes(from: &mut fs::File, to: &mut fs::File) -> Result<(), (io::Error, u64)> {
    let mut buffer = vec![0u8; 1 << 20];
    let mut copied = 0u64;
    loop {
        let read = match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err((error, copied)),
        };
        to.write_all(&buffer[..read]).map_err(|error| (error, copied))?;
        copied += read as u64;
    }
}

/// `shutil.copy(src, dst)`: the bytes and the mode, not the times, so that Ninja sees an overlaid file as changed.
/// `names` are the two as Python's own message would show them. Err: `str()` of the OSError.
fn shutil_copy(src: &Path, dst: &Path, names: (&str, &str)) -> Result<(), String> {
    let into;
    let (dst, dst_name) = if fs::metadata(dst).is_ok_and(|meta| meta.is_dir()) {
        into = dst.join(src.file_name().unwrap_or_default());
        (into.as_path(), py::repr(&py::show(&into)))
    } else {
        (dst, names.1.to_string())
    };
    if same_file(src, dst) {
        return Err(format!("{} and {dst_name} are the same file", names.0));
    }
    for path in [src, dst] {
        if is_fifo(path) {
            return Err(format!("`{}` is a named pipe", py::show(path)));
        }
    }
    let mut from = fs::File::open(src).map_err(|e| open_text(&e, src))?;
    let mut to = fs::File::create(dst).map_err(|e| open_text(&e, dst))?;
    copy_bytes(&mut from, &mut to).map_err(|(error, copied)| {
        // Linux copied with sendfile, whose error names both files once a byte was copied or the disk is full;
        // elsewhere, and when sendfile gave up at once, the copy by blocks named none
        const ENOSPC: i32 = 28;
        if cfg!(target_os = "linux") && (copied > 0 || error.raw_os_error() == Some(ENOSPC)) {
            format!("{} -> {}", os_text(&error, src), py::repr(&py::show(dst)))
        } else {
            plain_text(&error)
        }
    })?;
    drop(to);
    let meta = fs::metadata(src).map_err(|e| os_text(&e, src))?;
    set_mode(dst, &meta).map_err(|e| os_text(&e, dst))
}

/// A folder opened so that its times can be set.
fn open_for_times(path: &Path) -> io::Result<fs::File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        fs::OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
    }
    #[cfg(unix)]
    {
        fs::File::open(path)
    }
}

/// `shutil.copystat(src, dst)` for a folder: its times, then its mode. Err: the error and the path it is about.
fn copystat(src: &Path, dst: &Path) -> Result<(), (io::Error, PathBuf)> {
    let meta = fs::metadata(src).map_err(|e| (e, src.to_path_buf()))?;
    let mut times = fs::FileTimes::new();
    if let Ok(accessed) = meta.accessed() {
        times = times.set_accessed(accessed);
    }
    if let Ok(modified) = meta.modified() {
        times = times.set_modified(modified);
    }
    open_for_times(dst)
        .and_then(|folder| folder.set_times(times))
        .and_then(|()| set_mode(dst, &meta))
        .map_err(|e| (e, dst.to_path_buf()))
}

/// How copying a folder failed.
enum TreeError {
    /// An OSError of the folder itself: its `str()`.
    Os(String),
    /// `shutil.Error`: one `(source, destination, why)` for each entry that failed, as Python shows the tuple.
    Entries(Vec<String>),
    Interrupted,
}

/// `shutil.copytree(src, dst, copy_function=shutil.copy, dirs_exist_ok=True)`: every file below `src`, links
/// followed; an entry that fails does not stop the others. `names` are the two as Python's own message would show
/// them.
fn copytree(console: &dyn Console, src: &Path, dst: &Path, names: (&str, &str)) -> Result<(), TreeError> {
    let listing = fs::read_dir(src).and_then(|entries| entries.collect::<io::Result<Vec<_>>>());
    let entries = listing.map_err(|e| TreeError::Os(os_text(&e, src)))?;
    makedirs(dst).map_err(|(error, folder)| TreeError::Os(os_text(&error, &folder)))?;
    let mut errors = Vec::new();
    let entry_error = |from: &Path, to: &Path, why: &str| {
        format!(
            "({}, {}, {})",
            py::repr(&py::show(from)),
            py::repr(&py::show(to)),
            py::repr(why)
        )
    };
    for entry in entries {
        if console.stopped() {
            return Err(TreeError::Interrupted);
        }
        let name = entry.file_name();
        let (from, to) = (src.join(&name), dst.join(&name));
        let entry_name = format!("<DirEntry {}>", py::repr(&name.to_string_lossy()));
        let to_name = py::repr(&py::show(&to));
        if fs::metadata(&from).is_ok_and(|meta| meta.is_dir()) {
            match copytree(console, &from, &to, (&entry_name, &to_name)) {
                Ok(()) => {}
                Err(TreeError::Os(why)) => errors.push(entry_error(&from, &to, &why)),
                Err(TreeError::Entries(more)) => errors.extend(more),
                Err(TreeError::Interrupted) => return Err(TreeError::Interrupted),
            }
        } else if let Err(why) = shutil_copy(&from, &to, (&entry_name, &to_name)) {
            errors.push(entry_error(&from, &to, &why));
        }
    }
    if let Err((error, path)) = copystat(src, dst) {
        // Python lets this pass on Windows, where a folder's times cannot always be set
        if !cfg!(windows) {
            errors.push(format!(
                "({}, {}, {})",
                names.0,
                names.1,
                py::repr(&os_text(&error, &path))
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(TreeError::Entries(errors))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// setup.py's own steps

/// `type=environment_path`: variables and `~` in a path given on the command line or in CR_DIR and THOR_DIR.
pub fn environment_path(value: &str, env: Env) -> Done<PathBuf> {
    expanduser(&PathBuf::from(py::path_str(&expandvars(value, env))), env)
}

fn home(env: Env) -> Done<PathBuf> {
    expanduser(Path::new("~"), env)
}

/// The Chromium tree when none is given: CR_DIR, or the platform's usual place.
pub fn default_chromium_src(env: Env) -> Done<PathBuf> {
    if let Some(configured) = env("CR_DIR").filter(|text| !text.is_empty()) {
        return environment_path(&configured, env);
    }
    if cfg!(windows) {
        return Ok(PathBuf::from(py::path_str("C:/src/chromium/src")));
    }
    Ok(home(env)?.join("chromium").join("src"))
}

/// Upstream's tree when none is given: THOR_DIR, or `~/thorium`.
pub fn default_upstream_root(env: Env) -> Done<PathBuf> {
    if let Some(configured) = env("THOR_DIR").filter(|text| !text.is_empty()) {
        return environment_path(&configured, env);
    }
    Ok(home(env)?.join("thorium"))
}

fn simd(profile: &str) -> Option<(&'static str, &'static str)> {
    SIMD_PROFILES
        .iter()
        .find(|(name, _, _)| *name == profile)
        .map(|(_, folder, wrapper)| (*folder, *wrapper))
}

fn thor_ver_source(upstream_root: &Path, profile: &str) -> PathBuf {
    if profile == "woa" {
        return upstream_root.join("arm").join("thor_ver");
    }
    if let Some((folder, _)) = simd(profile) {
        return upstream_root.join("other").join(folder).join("thor_ver");
    }
    upstream_root.join("infra").join("thor_ver")
}

fn pak_source(upstream_root: &Path, profile: &str) -> PathBuf {
    let name = if profile == "raspi" { "pak_arm64" } else { "pak" };
    upstream_root.join("pak_src").join("binaries").join(name)
}

/// What is copied: single files, and whole folders, each (from, to).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CopyPlan {
    pub files: Vec<(PathBuf, PathBuf)>,
    pub directories: Vec<(PathBuf, PathBuf)>,
}

/// What a profile adds: a line to say, its copies, and its picture.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProfilePlan {
    pub message: Option<String>,
    pub copies: CopyPlan,
    pub art: Option<PathBuf>,
}

/// Runs a command that writes where setup writes, after saying which; fails when it does.
fn run(console: &mut dyn Console, command: &[String], cwd: &Path) -> Done<()> {
    alive(console)?;
    let printable = printable(command);
    say(console, &format!("\n[{}] {printable}", py::show(cwd)));
    console.flush();
    let done = console.run(command, cwd);
    alive(console)?;
    match done {
        Err(error) => Err(failed(format!(
            "could not run {printable}: {}",
            pyo::spawn_error(&error, &command[0]).message
        ))),
        Ok(0) => Ok(()),
        Ok(code) => Err(failed(format!("command failed with exit code {code}: {printable}"))),
    }
}

fn require_directory(path: &Path, description: &str) -> Done<()> {
    if !is_dir(path)? {
        return Err(failed(format!(
            "{description} directory does not exist: {}",
            py::show(path)
        )));
    }
    Ok(())
}

fn require_checkout(path: &Path, description: &str) -> Done<()> {
    require_directory(path, description)?;
    if !exists(&path.join(".git"))? {
        return Err(failed(format!(
            "{description} is not a Git checkout: {}",
            py::show(path)
        )));
    }
    Ok(())
}

fn require_file(path: &Path, description: &str) -> Done<()> {
    if !is_file(path)? {
        return Err(failed(format!("{description} does not exist: {}", py::show(path))));
    }
    Ok(())
}

fn copy_file(console: &mut dyn Console, source: &Path, destination: &Path) -> Done<()> {
    alive(console)?;
    require_file(source, "source file")?;
    if let Some(parent) = destination.parent() {
        mkdir_parents(parent).map_err(|(error, folder)| Abort::Os(os_text(&error, &folder)))?;
    }
    say(
        console,
        &format!("Copying {} -> {}", py::show(source), py::show(destination)),
    );
    shutil_copy(source, destination, (&path_repr(source), &path_repr(destination))).map_err(|why| {
        failed(format!(
            "failed to copy {} to {}: {why}",
            py::show(source),
            py::show(destination)
        ))
    })
}

fn copy_tree(console: &mut dyn Console, source: &Path, destination: &Path) -> Done<()> {
    alive(console)?;
    require_directory(source, "source")?;
    say(
        console,
        &format!("Copying directory {} -> {}", py::show(source), py::show(destination)),
    );
    let why = match copytree(
        &*console,
        source,
        destination,
        (&path_repr(source), &path_repr(destination)),
    ) {
        Ok(()) => return Ok(()),
        Err(TreeError::Interrupted) => return Err(Abort::Interrupted),
        Err(TreeError::Os(why)) => why,
        Err(TreeError::Entries(entries)) => format!("[{}]", entries.join(", ")),
    };
    Err(failed(format!(
        "failed to copy {} to {}: {why}",
        py::show(source),
        py::show(destination)
    )))
}

fn remove_file(console: &mut dyn Console, path: &Path) -> Done<()> {
    alive(console)?;
    let is_link = fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink());
    if !exists(path)? && !is_link {
        return Ok(());
    }
    say(console, &format!("Removing {}", py::show(path)));
    let cannot = |error: &io::Error| failed(format!("failed to remove {}: {}", py::show(path), os_text(error, path)));
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            make_writable(path).map_err(|e| cannot(&e))?;
            fs::remove_file(path).map_err(|e| cannot(&e))
        }
        Err(error) => Err(cannot(&error)),
    }
}

/// `path.chmod(stat.S_IWRITE)`.
fn make_writable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o200))
    }
    #[cfg(windows)]
    {
        let mut permissions = fs::metadata(path)?.permissions();
        // Windows only: this takes the read-only mark off, nothing more
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)
    }
}

fn read_art(console: &mut dyn Console, path: &Path) -> Done<()> {
    require_file(path, "ASCII art")?;
    match py::read_text(path) {
        Ok(text) => {
            say(console, &format!("\n{text}"));
            Ok(())
        }
        Err(failure) => Err(failed(format!("failed to read {}: {failure}", py::show(path)))),
    }
}

/// What every profile copies.
pub fn base_copy_plan(upstream_root: &Path, chromium_src: &Path, profile: &str) -> CopyPlan {
    let output = chromium_src.join("out").join("thorium");
    let mut files = vec![
        (pak_source(upstream_root, profile), output.join("pak")),
        (thor_ver_source(upstream_root, profile), output.join("thor_ver")),
    ];
    let pak_metadata = chromium_src.join("third_party").join("pak");
    files.extend(
        PAK_METADATA_FILES
            .iter()
            .map(|name| (upstream_root.join("pak_src").join(name), pak_metadata.join(name))),
    );
    let mut directories: Vec<(PathBuf, PathBuf)> = OVERLAY_COMPONENTS
        .iter()
        .map(|component| (upstream_root.join("src").join(component), chromium_src.join(component)))
        .collect();
    directories.push((upstream_root.join("thorium_shell"), output.clone()));
    directories.push((upstream_root.join("pak_src").join("binaries").join("pak-win"), output));
    CopyPlan { files, directories }
}

/// What the chosen profile copies on top.
pub fn profile_copy_plan(profile: &str, upstream_root: &Path, chromium_src: &Path) -> Done<ProfilePlan> {
    let version_destination = ["ui", "webui", "resources", "text", "thorium_version.txt"]
        .iter()
        .fold(chromium_src.to_path_buf(), |path, part| path.join(part));
    let linux_wrapper_destination = ["chrome", "installer", "linux", "common", "wrapper"]
        .iter()
        .fold(chromium_src.to_path_buf(), |path, part| path.join(part));
    let version_of = |folder: &[&str]| {
        folder
            .iter()
            .fold(upstream_root.to_path_buf(), |path, part| path.join(part))
            .join("thorium_version.txt")
    };
    let only_version = |message: &str, folder: &[&str]| ProfilePlan {
        message: Some(message.to_string()),
        copies: CopyPlan {
            files: vec![(version_of(folder), version_destination.clone())],
            directories: Vec::new(),
        },
        art: None,
    };
    if profile == "default" || profile == "android" {
        return Ok(ProfilePlan::default());
    }
    if profile == "mac" {
        return Ok(only_version("Copying files for macOS", &["other", "Mac"]));
    }
    if profile == "raspi" {
        return Ok(ProfilePlan {
            message: Some("Copying Raspberry Pi ARM64 files".to_string()),
            copies: CopyPlan {
                files: vec![
                    (version_of(&["arm"]), version_destination),
                    (
                        upstream_root.join("other").join("thor_ver_linux").join("wrapper-raspi"),
                        linux_wrapper_destination,
                    ),
                ],
                directories: vec![(
                    upstream_root.join("arm").join("third_party").join("widevine"),
                    chromium_src.join("third_party").join("widevine"),
                )],
            },
            art: Some(upstream_root.join("logos").join("raspi_ascii_art.txt")),
        });
    }
    if profile == "woa" {
        return Ok(only_version("Copying Windows on ARM64 files", &["arm"]));
    }
    if let Some((folder, wrapper)) = simd(profile) {
        let mut files = vec![(version_of(&["other", folder]), version_destination)];
        if cfg!(target_os = "linux") {
            files.push((
                upstream_root.join("other").join("thor_ver_linux").join(wrapper),
                linux_wrapper_destination,
            ));
        }
        return Ok(ProfilePlan {
            message: Some(format!("Copying {folder} build files")),
            copies: CopyPlan {
                files,
                directories: Vec::new(),
            },
            art: None,
        });
    }
    if profile == "cros" {
        return Ok(only_version("Copying ChromiumOS build files", &["other", "CrOS"]));
    }
    Err(failed(format!("unsupported setup profile: {profile}")))
}

fn validate_copy_plan(plan: &CopyPlan, description: &str) -> Done<()> {
    for (source, _) in &plan.files {
        require_file(source, &format!("{description} file"))?;
    }
    for (source, _) in &plan.directories {
        require_directory(source, &format!("{description} directory"))?;
    }
    Ok(())
}

/// Every file a plan writes: the single files, and each file below a copied folder.
fn copy_plan_destinations(plan: &CopyPlan) -> Vec<PathBuf> {
    let mut destinations: Vec<PathBuf> = plan.files.iter().map(|(_, to)| to.clone()).collect();
    for (source, destination) in &plan.directories {
        for (file, is_file) in py::rglob(source) {
            if is_file {
                if let Some(relative) = py::relative_to(&file, source) {
                    destinations.push(destination.join(relative));
                }
            }
        }
    }
    destinations
}

fn is_managed(parts: &[&str]) -> bool {
    match parts {
        [] => false,
        [first, ..] if OVERLAY_COMPONENTS.contains(first) => true,
        ["out", "thorium", ..] => true,
        _ => false,
    }
}

/// A destination as the manifest names it: its path below the Chromium tree, with "/".
fn managed_relative_path(chromium_src: &Path, destination: &Path) -> Done<String> {
    let Some(relative) = py::relative_to(destination, chromium_src) else {
        return Err(failed(format!(
            "setup destination is outside the Chromium tree: {}",
            py::show(destination)
        )));
    };
    let text = py::as_posix(&relative);
    let parts: Vec<&str> = if text == "." {
        Vec::new()
    } else {
        text.split('/').collect()
    };
    if !is_managed(&parts) {
        return Err(failed(format!(
            "setup destination is outside managed roots: {}",
            py::show(destination)
        )));
    }
    Ok(text)
}

fn validate_manifest_entry(value: &Value) -> Done<String> {
    let invalid = || failed(format!("invalid setup manifest path: {}", value.repr()));
    let text = value.as_str().ok_or_else(invalid)?;
    if text.is_empty() || text.contains('\\') {
        return Err(invalid());
    }
    let pure = py::posix_path_str(text);
    let parts: Vec<&str> = if pure == "." {
        Vec::new()
    } else {
        pure.split('/').filter(|part| !part.is_empty()).collect()
    };
    // a part with a drive in it would take a Windows path off the Chromium tree; no file name holds a colon there
    if pure.starts_with('/') || parts.contains(&"..") || (cfg!(windows) && pure.contains(':')) {
        return Err(invalid());
    }
    if !is_managed(&parts) {
        return Err(failed(format!("setup manifest path is outside managed roots: {text}")));
    }
    Ok(pure)
}

/// The files the setup before this one wrote (none when it left no list).
pub fn read_setup_manifest(path: &Path) -> Done<BTreeSet<String>> {
    if !exists(path)? {
        return Ok(BTreeSet::new());
    }
    let unreadable =
        |why: &dyn std::fmt::Display| failed(format!("failed to read setup manifest {}: {why}", py::show(path)));
    let text = py::read_text(path).map_err(|failure| unreadable(&failure))?;
    let data = match pyjson::loads(&text) {
        Ok(data) => data,
        Err(error @ pyjson::Error::Decode { .. }) => return Err(unreadable(&error)),
        Err(error) => return Err(Abort::Crash(Failure::new(error.qualified_name(), error.to_string()))),
    };
    // Python's `== 1`: an int, a float or a bool that equals one
    let is_one = |value: &Value| match value {
        Value::Int(digits) => digits == "1",
        Value::Float(number) => *number == 1.0,
        Value::Bool(flag) => *flag,
        _ => false,
    };
    if !data.is_map() || !data.get("version").is_some_and(is_one) {
        return Err(failed(format!("unsupported setup manifest format: {}", py::show(path))));
    }
    let Some(files) = data.get("files").and_then(Value::as_list) else {
        return Err(failed(format!("invalid setup manifest file list: {}", py::show(path))));
    };
    let mut validated = BTreeSet::new();
    for value in files {
        validated.insert(validate_manifest_entry(value)?);
    }
    if validated.len() != files.len() {
        return Err(failed(format!("duplicate paths in setup manifest: {}", py::show(path))));
    }
    Ok(validated)
}

/// Eight characters as `tempfile` picks them for a name.
fn random_name() -> String {
    use std::hash::{BuildHasher, Hasher};
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    let mut bits = std::collections::hash_map::RandomState::new().build_hasher().finish();
    (0..8)
        .map(|_| {
            let letter = LETTERS[(bits % LETTERS.len() as u64) as usize] as char;
            bits /= LETTERS.len() as u64;
            letter
        })
        .collect()
}

/// A new file that only its owner can read, as `tempfile.NamedTemporaryFile` makes it.
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// The list of the files this setup writes, put in place whole (written beside it first).
pub fn write_setup_manifest(path: &Path, files: &BTreeSet<String>) -> Done<()> {
    let payload = Value::Map(
        vec![
            ("version".into(), Value::int(1)),
            (
                "files".into(),
                Value::List(files.iter().map(|file| Value::str(file)).collect()),
            ),
        ]
        .into(),
    );
    let text = pyjson::dumps(&payload, Style::default().indent(2)) + "\n";
    let cannot = |why: String| failed(format!("failed to write setup manifest {}: {why}", py::show(path)));
    let folder = path.parent().unwrap_or(Path::new(""));
    let mut made = None;
    for _ in 0..10_000 {
        let temporary = folder.join(format!(".{}.{}.tmp", py::name_of(path), random_name()));
        match create_private(&temporary) {
            Ok(file) => {
                made = Some((file, temporary));
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(cannot(open_text(&error, &temporary))),
        }
    }
    let Some((mut file, temporary)) = made else {
        return Err(cannot("[Errno 17] No usable temporary file name found".to_string()));
    };
    let written = file.write_all(text.as_bytes()).map_err(|e| plain_text(&e));
    drop(file);
    let placed = written.and_then(|()| {
        fs::rename(&temporary, path)
            .map_err(|e| format!("{} -> {}", os_text(&e, &temporary), py::repr(&py::show(path))))
    });
    if let Err(why) = placed {
        let _ = fs::remove_file(&temporary);
        return Err(cannot(why));
    }
    Ok(())
}

/// The nearest folder that is there, from `path` upwards.
fn existing_parent(path: &Path) -> Done<PathBuf> {
    let mut current = path.to_path_buf();
    while !exists(&current)? {
        match current.parent() {
            Some(parent) if parent != current => current = parent.to_path_buf(),
            _ => break,
        }
    }
    if is_dir(&current)? {
        return Ok(current);
    }
    Ok(current.parent().unwrap_or(&current).to_path_buf())
}

/// The git checkout a file belongs to (Chromium's tree holds many).
fn git_root_for_path(path: &Path) -> Done<PathBuf> {
    let anchor = py::resolve(&existing_parent(path.parent().unwrap_or(path))?);
    let mut candidate = Some(anchor.as_path());
    while let Some(folder) = candidate {
        if exists(&folder.join(".git"))? {
            return Ok(folder.to_path_buf());
        }
        candidate = folder.parent();
    }
    Err(failed(format!(
        "could not locate the Git checkout for {}",
        py::show(path)
    )))
}

/// Paths in groups whose text stays below `size_limit` bytes, so a command line never grows too long.
pub fn path_batches(paths: &[String], size_limit: usize) -> Vec<Vec<String>> {
    let mut batches = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut current_size = 0;
    for path in paths {
        let path_size = path.len() + 1;
        if !current.is_empty() && current_size + path_size > size_limit {
            batches.push(std::mem::take(&mut current));
            current_size = 0;
        }
        current.push(path.clone());
        current_size += path_size;
    }
    if !current.is_empty() {
        batches.push(current);
    }
    batches
}

/// The names of the signals a child program can die of, as Python on Linux shows them.
fn signal_name(signal: i64) -> Option<&'static str> {
    const NAMES: [&str; 31] = [
        "SIGHUP",
        "SIGINT",
        "SIGQUIT",
        "SIGILL",
        "SIGTRAP",
        "SIGABRT",
        "SIGBUS",
        "SIGFPE",
        "SIGKILL",
        "SIGUSR1",
        "SIGSEGV",
        "SIGUSR2",
        "SIGPIPE",
        "SIGALRM",
        "SIGTERM",
        "SIGSTKFLT",
        "SIGCHLD",
        "SIGCONT",
        "SIGSTOP",
        "SIGTSTP",
        "SIGTTIN",
        "SIGTTOU",
        "SIGURG",
        "SIGXCPU",
        "SIGXFSZ",
        "SIGVTALRM",
        "SIGPROF",
        "SIGWINCH",
        "SIGIO",
        "SIGPWR",
        "SIGSYS",
    ];
    match signal {
        34 => Some("SIGRTMIN"),
        64 => Some("SIGRTMAX"),
        _ => usize::try_from(signal - 1).ok().and_then(|at| NAMES.get(at)).copied(),
    }
}

/// `str(subprocess.CalledProcessError)`.
fn called_process_error(command: &[String], code: i64) -> String {
    let shown = py::py_list(command);
    if code >= 0 {
        return format!("Command '{shown}' returned non-zero exit status {code}.");
    }
    match signal_name(-code) {
        Some(name) => format!("Command '{shown}' died with <Signals.{name}: {}>.", -code),
        None => format!("Command '{shown}' died with unknown signal {}.", -code),
    }
}

/// Stale files of one checkout: a file git tracks gets its own content back, any other one is removed.
fn clean_repository_files(
    console: &mut dyn Console,
    git: &str,
    repository: &Path,
    files: &[(String, PathBuf)],
) -> Done<()> {
    let mut names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    for batch in path_batches(&names, 16_000) {
        let mut command: Vec<String> = [git, "-C", &py::show(repository), "ls-files", "-z", "--"]
            .iter()
            .map(|part| part.to_string())
            .collect();
        command.extend(batch.iter().map(|path| format!(":(literal){path}")));
        let captured = console.capture(&command);
        // Ctrl+C reached git too: setup was interrupted, git did not fail
        alive(console)?;
        let listed = match captured {
            Ok((0, stdout)) => stdout,
            Ok((code, _)) => {
                return Err(failed(format!(
                    "could not inspect stale files in {}: {}",
                    py::show(repository),
                    called_process_error(&command, code)
                )))
            }
            Err(error) => {
                return Err(failed(format!(
                    "could not inspect stale files in {}: {}",
                    py::show(repository),
                    pyo::spawn_error(&error, git).message
                )))
            }
        };
        let tracked: BTreeSet<String> = listed
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect();
        let tracked_pathspecs: Vec<String> = batch
            .iter()
            .filter(|path| tracked.contains(*path))
            .map(|path| format!(":(literal){path}"))
            .collect();
        if !tracked_pathspecs.is_empty() {
            let mut restore: Vec<String> = [git, "restore", "--source=HEAD", "--worktree", "--"]
                .iter()
                .map(|part| part.to_string())
                .collect();
            restore.extend(tracked_pathspecs);
            run(console, &restore, repository)?;
        }
        for path in &batch {
            if !tracked.contains(path) {
                if let Some((_, file)) = files.iter().find(|(name, _)| name == path) {
                    remove_file(console, file)?;
                }
            }
        }
    }
    Ok(())
}

/// What the setup before wrote and this one does not: taken out of the tree again.
fn clean_stale_managed_files(
    console: &mut dyn Console,
    chromium_src: &Path,
    previous: &BTreeSet<String>,
    current: &BTreeSet<String>,
) -> Done<()> {
    let stale: Vec<&String> = previous.difference(current).collect();
    if stale.is_empty() {
        return Ok(());
    }
    let Some(git) = console.which("git") else {
        return Err(failed("required command 'git' was not found in PATH".to_string()));
    };
    say(console, "\nCleaning files no longer published by thoron-build setup");
    let mut repositories: Vec<(PathBuf, Vec<(String, PathBuf)>)> = Vec::new();
    for relative in stale {
        let parts: Vec<&str> = relative.split('/').collect();
        let destination = parts
            .iter()
            .fold(chromium_src.to_path_buf(), |path, part| path.join(part));
        if matches!(parts[..], ["out", "thorium", ..]) {
            remove_file(console, &destination)?;
            continue;
        }
        let repository = git_root_for_path(&destination)?;
        let Some(inside) = py::relative_to(&destination, &repository) else {
            return Err(failed(format!(
                "managed path is outside its Git checkout: {}",
                py::show(&destination)
            )));
        };
        let name = py::as_posix(&inside);
        let at = match repositories
            .iter()
            .position(|(known, _)| py::same_path(known, &repository))
        {
            Some(at) => at,
            None => {
                repositories.push((repository, Vec::new()));
                repositories.len() - 1
            }
        };
        let files = &mut repositories[at].1;
        match files.iter_mut().find(|(known, _)| *known == name) {
            Some(pair) => pair.1 = destination,
            None => files.push((name, destination)),
        }
    }
    for (repository, files) in &repositories {
        clean_repository_files(console, &git, repository, files)?;
    }
    Ok(())
}

fn execute_copy_plan(console: &mut dyn Console, plan: &CopyPlan) -> Done<()> {
    for (source, destination) in &plan.directories {
        copy_tree(console, source, destination)?;
    }
    for (source, destination) in &plan.files {
        copy_file(console, source, destination)?;
    }
    Ok(())
}

fn apply_patch_series(
    console: &mut dyn Console,
    python: &str,
    upstream_root: &Path,
    chromium_src: &Path,
    profile: &str,
) -> Done<()> {
    let script = upstream_root
        .join("patch_scripts")
        .join("series")
        .join("apply_series.py");
    let mut command = vec![
        python.to_string(),
        py::show(&script),
        "--thorium-root".to_string(),
        py::show(upstream_root),
        "--source-tree".to_string(),
        py::show(chromium_src),
        "--apply".to_string(),
    ];
    if matches!(profile, "woa" | "raspi" | "sse2") {
        command.extend(["--condition".to_string(), profile.to_string()]);
    }
    say(console, "\nApplying upstream patch series");
    run(console, &command, upstream_root)
}

fn apply_grd_rebase(console: &mut dyn Console, python: &str, upstream_root: &Path, chromium_src: &Path) -> Done<()> {
    let grd_rebase = upstream_root.join("patch_scripts").join("grd_rebase");
    let config = grd_rebase.join("config");
    let sync_script = py::show(&grd_rebase.join("sync_grd_strings.py"));
    let merge_script = py::show(&grd_rebase.join("merge_thorium_xtb.py"));
    let moves = moved_string_paths(chromium_src)?;
    let lists = chromium_src.join("out").join(MOVED_LISTS_FOLDER);
    let mut command = vec![python.to_string(), sync_script, py::show(chromium_src)];
    for (option, filename) in GRD_SYNC_CONFIG_OPTIONS {
        let list = with_moves(&config.join(filename), &moves, &lists)?;
        command.extend([option.to_string(), py::show(&list)]);
    }
    say(console, "\nApplying upstream GRD/XTB rebase");
    run(console, &command, upstream_root)?;
    let merge = vec![python.to_string(), merge_script, py::show(chromium_src)];
    let upstream_inventory = config.join("xtb_additions.tsv");
    let inventory = with_moves(&upstream_inventory, &moves, &lists)?;
    if inventory == upstream_inventory {
        run(console, &merge, upstream_root)?;
    } else {
        let mut moved = merge.clone();
        moved.extend(["--inventory".to_string(), py::show(&inventory)]);
        run(console, &moved, upstream_root)?;
    }
    // Thoron: the translations of its own messages, kept apart from upstream's inventory.
    let thoron_inventory = config.join("thoron_xtb_additions.tsv");
    if is_file(&thoron_inventory)? {
        let mut own = merge;
        let own_inventory = with_moves(&thoron_inventory, &moves, &lists)?;
        own.extend(["--inventory".to_string(), py::show(&own_inventory)]);
        run(console, &own, upstream_root)?;
    }
    Ok(())
}

/// The path changes of `MOVED_STRING_FILES` that apply to this Chromium: those whose file is gone from where
/// it was and is where it moved to.
fn moved_string_paths(chromium_src: &Path) -> Done<Vec<(&'static str, &'static str)>> {
    let mut moves = Vec::new();
    for (was, now, paths) in MOVED_STRING_FILES {
        if !exists(&chromium_src.join(was))? && is_file(&chromium_src.join(now))? {
            moves.extend_from_slice(paths);
        }
    }
    Ok(moves)
}

/// `text` with each old path written as the new one, where a path starts (not inside a longer path).
pub fn move_paths(text: &str, moves: &[(&str, &str)]) -> String {
    let mut text = text.to_string();
    for (old, new) in moves {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find(old) {
            // the character before the match: in `rest`, or the last one already written
            let before = if at > 0 {
                rest[..at].chars().last()
            } else {
                out.chars().last()
            };
            let starts = before.is_none_or(|c| !(c.is_ascii_alphanumeric() || "_-./".contains(c)));
            out.push_str(&rest[..at]);
            out.push_str(if starts { new } else { old });
            rest = &rest[at + old.len()..];
        }
        out.push_str(rest);
        text = out;
    }
    text
}

/// `list` itself, or when a moved path is in it, a copy with the new paths in `folder`.
fn with_moves(list: &Path, moves: &[(&str, &str)], folder: &Path) -> Done<PathBuf> {
    if moves.is_empty() {
        return Ok(list.to_path_buf());
    }
    let text = fs::read_to_string(list).map_err(|error| Abort::Os(os_text(&error, list)))?;
    let moved = move_paths(&text, moves);
    if moved == text {
        return Ok(list.to_path_buf());
    }
    fs::create_dir_all(folder).map_err(|error| Abort::Os(os_text(&error, folder)))?;
    let copy = folder.join(list.file_name().unwrap_or_default());
    fs::write(&copy, moved).map_err(|error| Abort::Os(os_text(&error, &copy)))?;
    Ok(copy)
}

fn execute_profile_plan(console: &mut dyn Console, plan: &ProfilePlan) -> Done<()> {
    if let Some(message) = plan.message.as_deref().filter(|text| !text.is_empty()) {
        say(console, &format!("\n{message}"));
    }
    execute_copy_plan(console, &plan.copies)?;
    if let Some(art) = &plan.art {
        read_art(console, art)?;
    }
    Ok(())
}

fn validate_inputs(
    upstream_root: &Path,
    chromium_src: &Path,
    base_plan: &CopyPlan,
    profile_plan: &ProfilePlan,
) -> Done<()> {
    require_checkout(chromium_src, "Chromium")?;
    require_file(&chromium_src.join("BUILD.gn"), "Chromium root BUILD.gn")?;
    validate_copy_plan(base_plan, "upstream setup source")?;
    validate_copy_plan(&profile_plan.copies, "profile source")?;
    if let Some(art) = &profile_plan.art {
        require_file(art, "profile ASCII art")?;
    }
    let scripts = upstream_root.join("patch_scripts");
    for path in [
        upstream_root.join("logos").join("thorium_ascii_art.txt"),
        scripts.join("series").join("apply_series.py"),
        scripts.join("grd_rebase").join("sync_grd_strings.py"),
        scripts.join("grd_rebase").join("merge_thorium_xtb.py"),
    ] {
        require_file(&path, "upstream setup input")?;
    }
    let config = scripts.join("grd_rebase").join("config");
    for (_, filename) in GRD_SYNC_CONFIG_OPTIONS {
        require_file(&config.join(filename), "GRD rebase configuration")?;
    }
    Ok(())
}

/// A path as the setup works with it: `~` made the home folder, and the whole made absolute (from `cwd` when one
/// is given, as a program started there would).
fn resolved(path: &Path, cwd: Option<&Path>, env: Env) -> Done<PathBuf> {
    let path = expanduser(path, env)?;
    Ok(match cwd {
        Some(cwd) if path.is_relative() => py::resolve(&cwd.join(path)),
        _ => py::resolve(&path),
    })
}

/// The whole setup: the overlays copied, the series applied, the strings merged, the profile's files copied.
/// `python` runs upstream's own scripts.
pub fn setup(
    console: &mut dyn Console,
    python: &str,
    upstream_root: &Path,
    chromium_src: &Path,
    profile: &str,
) -> Done<()> {
    require_directory(upstream_root, "upstream")?;
    let output = chromium_src.join("out").join("thorium");
    let base_plan = base_copy_plan(upstream_root, chromium_src, profile);
    let selected_profile_plan = profile_copy_plan(profile, upstream_root, chromium_src)?;
    validate_inputs(upstream_root, chromium_src, &base_plan, &selected_profile_plan)?;

    mkdir_parents(&output).map_err(|(error, folder)| {
        failed(format!(
            "failed to create {}: {}",
            py::show(&output),
            os_text(&error, &folder)
        ))
    })?;

    let mut destinations = copy_plan_destinations(&base_plan);
    destinations.extend(copy_plan_destinations(&selected_profile_plan.copies));
    let mut current_files = BTreeSet::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for destination in destinations {
        // a set of paths: on Windows two that differ by case only are one
        if cfg!(windows) && seen.iter().any(|known| py::same_path(known, &destination)) {
            continue;
        }
        current_files.insert(managed_relative_path(chromium_src, &destination)?);
        if cfg!(windows) {
            seen.push(destination);
        }
    }
    let manifest = output.join(SETUP_MANIFEST_NAME);
    let previous_files = read_setup_manifest(&manifest)?;

    // Publish the ownership union before mutating either tree. If setup fails,
    // the next run can still clean every file this run may have copied.
    let pending_files: BTreeSet<String> = previous_files.union(&current_files).cloned().collect();
    if pending_files != previous_files {
        write_setup_manifest(&manifest, &pending_files)?;
    }
    clean_stale_managed_files(console, chromium_src, &previous_files, &current_files)?;

    say(console, "\nCopying upstream source overlays over the Chromium tree");
    execute_copy_plan(console, &base_plan)?;

    apply_patch_series(console, python, upstream_root, chromium_src, profile)?;
    apply_grd_rebase(console, python, upstream_root, chromium_src)?;

    execute_profile_plan(console, &selected_profile_plan)?;

    read_art(console, &upstream_root.join("logos").join("thorium_ascii_art.txt"))?;
    if pending_files != current_files {
        write_setup_manifest(&manifest, &current_files)?;
    }
    say(console, "\nDone!");
    say(console, "\nEnjoy Thoron!\n");
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// The command line

/// The Python that runs upstream's scripts.
#[derive(Debug, Clone, PartialEq)]
pub struct Python {
    /// `sys.executable`.
    pub executable: String,
    /// Whether it is Python 3.11 or newer, which upstream's scripts need.
    pub recent: bool,
}

/// Asks the Python the build uses (`py -3` on Windows, `python3` elsewhere) where it is and how new it is.
pub fn find_python() -> py::Result<Python> {
    const ASK: &str = "import sys; sys.stdout.buffer.write((('1' if sys.version_info >= (3, 11) else '0') + \
                       sys.executable).encode('utf-8'))";
    let (python, first) = py::python();
    let mut args = first;
    args.extend(["-I".to_string(), "-c".to_string(), ASK.to_string()]);
    let out = py::run(py::command(&python, &args), None)?;
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() || said.len() < 2 {
        return Err(Failure::new(
            "RuntimeError",
            format!("{python} did not say where it is"),
        ));
    }
    Ok(Python {
        executable: said[1..].to_string(),
        recent: said.starts_with('1'),
    })
}

/// What a run does: the whole setup, or its last two steps alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// `thoron-build setup`: what setup.py did.
    Setup,
    /// `thoron-build setup-resume`: upstream's string step and the profile's copies, for a tree whose patch series
    /// was finished by hand after the setup stopped at a patch that did not apply. With setup.py one called its
    /// functions for this (`apply_grd_rebase`, then `execute_profile_plan(profile_copy_plan(...))`).
    Resume,
}

pub const RESUME_DESCRIPTION: &str = "Run the last two steps of thoron-build setup on a tree whose patch series was \
                                      finished by hand: upstream's string step (the GRD/XTB rebase) and the copies \
                                      of the chosen profile.";

/// The last two steps of the setup, as setup.py's functions did them when called one after the other.
pub fn resume(
    console: &mut dyn Console,
    python: &str,
    upstream_root: &Path,
    chromium_src: &Path,
    profile: &str,
) -> Done<()> {
    apply_grd_rebase(console, python, upstream_root, chromium_src)?;
    let plan = profile_copy_plan(profile, upstream_root, chromium_src)?;
    execute_profile_plan(console, &plan)
}

/// The grammar of the command line, for a terminal `columns` wide (the description and the epilog are wrapped as
/// argparse's own formatter wraps them).
pub fn parser(prog: &str, columns: i64) -> Parser {
    parser_for(Work::Setup, prog, columns)
}

/// The grammar of the command line of `work`.
pub fn parser_for(work: Work, prog: &str, columns: i64) -> Parser {
    let width = usize::try_from((columns - 2).max(11)).unwrap_or(11);
    let fill = |text: &str| pyargs::wrap(text, width).join("\n");
    let options = vec![
        Opt::value("--chromium-src")
            .metavar("PATH")
            .help("Chromium src directory (default: CR_DIR or the platform default)"),
        Opt::value("--thorium-root")
            .metavar("PATH")
            .help("upstream repository root (default: THOR_DIR or ~/thorium)"),
        Opt::flag("--mac").aliases(&["--macos"]).help("prepare a macOS build"),
        Opt::flag("--raspi")
            .aliases(&["--arm64"])
            .help("prepare a Raspberry Pi ARM64 build"),
        Opt::flag("--woa").help("prepare a Windows on ARM64 build"),
        Opt::flag("--avx512").help("prepare an AVX-512 build"),
        Opt::flag("--avx2").help("prepare an AVX2 build"),
        Opt::flag("--sse4").help("prepare an SSE4.1 build"),
        Opt::flag("--sse3").help("prepare an SSE3 build"),
        Opt::flag("--sse2").help("prepare a 32-bit SSE2 build"),
        Opt::flag("--android").help("prepare an Android build"),
        Opt::flag("--cros").help("prepare a ChromiumOS build"),
    ];
    let profiles: Vec<&'static str> = PROFILE_OPTIONS.iter().map(|(option, _)| *option).collect();
    match work {
        Work::Setup => Parser::new(prog, fill(DESCRIPTION), options)
            .epilog(fill(EPILOG))
            .exclusive(&profiles, false),
        Work::Resume => Parser::new(prog, fill(RESUME_DESCRIPTION), options).exclusive(&profiles, false),
    }
}

/// The setup as a program: its arguments read, the work done, its words written to `console`; the exit status.
/// `cwd` is the folder a relative path counts from (none: this program's own), `python` finds the interpreter
/// for upstream's scripts.
pub fn run_program(
    prog: &str,
    argv: &[String],
    console: &mut dyn Console,
    cwd: Option<&Path>,
    python: &dyn Fn() -> py::Result<Python>,
    env: Env,
) -> i32 {
    run_work(Work::Setup, prog, argv, console, cwd, python, env)
}

/// [`run_program`] for either kind of run.
pub fn run_work(
    work: Work,
    prog: &str,
    argv: &[String],
    console: &mut dyn Console,
    cwd: Option<&Path>,
    python: &dyn Fn() -> py::Result<Python>,
    env: Env,
) -> i32 {
    let code = program(work, prog, argv, console, cwd, python, env);
    console.flush();
    code
}

fn program(
    work: Work,
    prog: &str,
    argv: &[String],
    console: &mut dyn Console,
    cwd: Option<&Path>,
    python: &dyn Fn() -> py::Result<Python>,
    env: Env,
) -> i32 {
    let done = (|| -> Done<i32> {
        // The order is setup.py's: the Python it ran in was there and new enough before it read its arguments.
        let python = python().map_err(Abort::Crash)?;
        if !python.recent {
            console.err("error: Python 3.11 or newer is required\n");
            return Ok(2);
        }
        if !cfg!(any(target_os = "linux", target_os = "macos", target_os = "windows")) {
            console.err("error: only Linux, macOS, and Windows are supported\n");
            return Ok(2);
        }
        // the defaults are worked out whether they are used or not, as argparse was given them
        let (default_src, default_root) = (default_chromium_src(env)?, default_upstream_root(env)?);
        let args = match parser_for(work, prog, pyargs::terminal_columns()).parse(argv) {
            Ok(args) => args,
            Err(stop) => {
                let (mut out, mut err) = (Vec::new(), Vec::new());
                let code = stop.write(&mut out, &mut err);
                console.out(&String::from_utf8_lossy(&out));
                console.err(&String::from_utf8_lossy(&err));
                return Ok(code);
            }
        };
        let profile = PROFILE_OPTIONS
            .iter()
            .find(|(option, _)| args.flag(option))
            .map_or("default", |(_, profile)| *profile);
        let chromium_src = match args.get("--chromium-src") {
            Some(given) => environment_path(given, env)?,
            None => default_src,
        };
        let upstream_root = match args.get("--thorium-root") {
            Some(given) => environment_path(given, env)?,
            None => default_root,
        };
        let upstream_root = resolved(&upstream_root, cwd, env)?;
        let chromium_src = resolved(&chromium_src, cwd, env)?;
        match work {
            Work::Setup => setup(console, &python.executable, &upstream_root, &chromium_src, profile)?,
            Work::Resume => resume(console, &python.executable, &upstream_root, &chromium_src, profile)?,
        }
        Ok(0)
    })();
    match done {
        Ok(code) => code,
        Err(Abort::Setup(message)) => {
            console.err(&format!("{prog}: {message}\n"));
            EXIT_FAILURE
        }
        Err(Abort::Os(message)) => {
            console.err(&format!("{prog}: filesystem operation failed: {message}\n"));
            EXIT_FAILURE
        }
        Err(Abort::Interrupted) => {
            console.err(&format!("\n{prog}: interrupted\n"));
            130
        }
        Err(Abort::Crash(failure)) => {
            console.err(&format!("{}\n", failure.traceback_line()));
            1
        }
    }
}

/// `thoron-build setup`.
pub fn main(prog: &str, argv: &[String]) -> u8 {
    main_for(Work::Setup, prog, argv)
}

/// `thoron-build setup-resume`.
pub fn resume_main(prog: &str, argv: &[String]) -> u8 {
    main_for(Work::Resume, prog, argv)
}

fn main_for(work: Work, prog: &str, argv: &[String]) -> u8 {
    catch_ctrl_c();
    let mut console = Terminal::new();
    let env = |name: &str| std::env::var(name).ok();
    let code = run_work(work, prog, argv, &mut console, None, &find_python, &env);
    u8::try_from(code).unwrap_or(1)
}

/// What is wrong with the setup.py of a pinned upstream commit, given its git blob (none: the commit has no
/// setup.py): nothing when it is the one this module was written from.
pub fn upstream_script_problem(blob: Option<&str>) -> Option<String> {
    let carry = "carry upstream's change into crates/build-tools/src/setup.rs and record the new blob there \
                 (UPSTREAM_SETUP_BLOB)";
    match blob {
        Some(blob) if blob == UPSTREAM_SETUP_BLOB => None,
        Some(blob) => Some(format!(
            "upstream's {UPSTREAM_SCRIPT} is not the one thoron-build setup was written from (blob {blob}, written \
             from {UPSTREAM_SETUP_BLOB}); {carry}"
        )),
        None => Some(format!(
            "upstream has no {UPSTREAM_SCRIPT} at the pinned commit, and thoron-build setup was written from one \
             (blob {UPSTREAM_SETUP_BLOB}); {carry}"
        )),
    }
}
