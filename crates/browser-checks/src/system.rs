// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the two tools asked of the system, done as Python did it: programs run with a time limit (subprocess),
//! throwaway folders (tempfile.mkdtemp), removing them (shutil.rmtree), paths as pathlib writes them, OS errors
//! as Python words them, and Ctrl+C, which stops a check the way KeyboardInterrupt did.

use crate::value::{Int, PyStr};
use crate::Uncaught;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Set by Ctrl+C: what is waiting stops, and the check ends as Python's did on KeyboardInterrupt.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

/// The error a Ctrl+C becomes.
pub fn interrupted() -> Uncaught {
    Uncaught("KeyboardInterrupt".into())
}

/// Whether Ctrl+C came since the last time this was asked: like KeyboardInterrupt, it is raised once, so what
/// a `finally` of the Python tool did afterwards still runs.
fn take_stop() -> bool {
    STOPPED.swap(false, Ordering::SeqCst)
}

fn check_stopped() -> Result<(), Uncaught> {
    if take_stop() {
        return Err(interrupted());
    }
    Ok(())
}

/// time.sleep(seconds), cut short by Ctrl+C.
pub fn pause(seconds: f64) -> Result<(), Uncaught> {
    let end = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
    loop {
        check_stopped()?;
        let now = Instant::now();
        if now >= end {
            return Ok(());
        }
        thread::sleep((end - now).min(Duration::from_millis(50)));
    }
}

/// Python's str of an OS string: Windows' UTF-16 with any lone surrogate kept; elsewhere UTF-8, a byte that is
/// not UTF-8 as U+DC80 and up (surrogateescape).
pub fn os_to_py(text: &OsStr) -> PyStr {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = text.encode_wide().collect();
        PyStr::from_code_points(
            char::decode_utf16(units)
                .map(|unit| unit.map_or_else(|lone| u32::from(lone.unpaired_surrogate()), u32::from)),
        )
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let mut bytes = text.as_bytes();
        let mut out = PyStr::new();
        loop {
            match std::str::from_utf8(bytes) {
                Ok(valid) => {
                    out.push_str(valid);
                    return out;
                }
                Err(error) => {
                    let (valid, rest) = bytes.split_at(error.valid_up_to());
                    out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    let bad = error.error_len().unwrap_or(rest.len());
                    for byte in &rest[..bad] {
                        out.push(0xDC00 + u32::from(*byte));
                    }
                    bytes = &rest[bad..];
                }
            }
        }
    }
}

/// The OS string Python would pass for a str (the reverse of [`os_to_py`]).
pub fn py_to_os(text: &PyStr) -> OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let mut units = Vec::new();
        for cp in text.code_points() {
            if cp >= 0x10000 {
                let v = cp - 0x10000;
                units.push(0xD800 | (v >> 10) as u16);
                units.push(0xDC00 | (v & 0x3FF) as u16);
            } else {
                units.push(cp as u16);
            }
        }
        OsString::from_wide(&units)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = Vec::new();
        for cp in text.code_points() {
            if (0xDC80..=0xDCFF).contains(&cp) {
                bytes.push((cp - 0xDC00) as u8);
            } else {
                let mut one = PyStr::new();
                one.push(cp);
                bytes.extend_from_slice(one.as_str().map(str::as_bytes).unwrap_or(&[0xEF, 0xBF, 0xBD]));
            }
        }
        OsString::from_vec(bytes)
    }
}

/// `str(Path(text))`: pathlib's spelling of a path (Windows: "\" between the parts, "." parts and doubled
/// separators gone, no separator at the end).
pub fn pathlib(text: &OsStr) -> PathBuf {
    let points: Vec<u32> = os_to_py(text).code_points().collect();
    let sep = if cfg!(windows) { '\\' as u32 } else { '/' as u32 };
    let path: Vec<u32> = if cfg!(windows) {
        points.iter().map(|&c| if c == '/' as u32 { sep } else { c }).collect()
    } else {
        points
    };
    let (drive, mut root, rel) = split_root(&path, sep);
    if cfg!(windows) && root.is_empty() && drive.first() == Some(&sep) && drive.last() != Some(&sep) {
        // a UNC share without its root, e.g. \\server\share
        let parts = drive.split(|c| *c == sep).count();
        let third: Vec<u32> = drive
            .split(|c| *c == sep)
            .nth(2)
            .map(<[u32]>::to_vec)
            .unwrap_or_default();
        // Python's `drv_parts[2] not in '?.'`: not a part of that text
        let in_text = ["", "?", ".", "?."]
            .iter()
            .any(|t| t.chars().map(|c| c as u32).eq(third.iter().copied()));
        if (parts == 4 && !in_text) || parts == 6 {
            root = vec![sep];
        }
    }
    let parts: Vec<&[u32]> = rel
        .split(|c| *c == sep)
        .filter(|p| !p.is_empty() && *p != ['.' as u32])
        .collect();
    let mut out: Vec<u32> = drive.clone();
    out.extend(&root);
    if drive.is_empty() && root.is_empty() && cfg!(windows) {
        // a first part that looks like a drive is kept apart from one: ".\c:x"
        if let Some(first) = parts.first() {
            if !split_root(first, sep).0.is_empty() {
                out.extend(['.' as u32, sep]);
            }
        }
    }
    for (n, part) in parts.iter().enumerate() {
        if n > 0 {
            out.push(sep);
        }
        out.extend(part.iter());
    }
    if out.is_empty() {
        out.push('.' as u32);
    }
    PathBuf::from(py_to_os(&PyStr::from_code_points(out)))
}

/// os.path.splitroot: (drive, root, the rest).
fn split_root(p: &[u32], sep: u32) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    let colon = ':' as u32;
    if !cfg!(windows) {
        // POSIX: two leading slashes stay two, three or more become one
        if p.first() != Some(&sep) {
            return (Vec::new(), Vec::new(), p.to_vec());
        }
        if p.get(1) != Some(&sep) || p.get(2) == Some(&sep) {
            return (Vec::new(), vec![sep], p[1..].to_vec());
        }
        return (Vec::new(), p[..2].to_vec(), p[2..].to_vec());
    }
    if p.first() == Some(&sep) {
        if p.get(1) == Some(&sep) {
            let upper: Vec<u32> = p
                .iter()
                .take(8)
                .map(|&c| char::from_u32(c).map_or(c, |ch| ch.to_ascii_uppercase() as u32))
                .collect();
            let unc: Vec<u32> = "\\\\?\\UNC\\".chars().map(|c| c as u32).collect();
            let start = if upper == unc { 8 } else { 2 };
            let find = |from: usize| p.iter().skip(from).position(|c| *c == sep).map(|at| at + from);
            let Some(index) = find(start) else {
                return (p.to_vec(), Vec::new(), Vec::new());
            };
            let Some(index2) = find(index + 1) else {
                return (p.to_vec(), Vec::new(), Vec::new());
            };
            return (p[..index2].to_vec(), vec![sep], p[index2 + 1..].to_vec());
        }
        return (Vec::new(), vec![sep], p[1..].to_vec());
    }
    if p.get(1) == Some(&colon) {
        if p.get(2) == Some(&sep) {
            return (p[..2].to_vec(), vec![sep], p[3..].to_vec());
        }
        return (p[..2].to_vec(), Vec::new(), p[2..].to_vec());
    }
    (Vec::new(), Vec::new(), p.to_vec())
}

/// os.path.abspath.
pub fn abspath(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStrExt;
        let bytes = path.as_os_str().as_bytes();
        let full = if bytes.starts_with(b"/") {
            path.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(path)
        };
        normpath(&full)
    }
}

/// posixpath.normpath: "." and ".." worked out without looking at the disk.
#[cfg(not(windows))]
fn normpath(path: &Path) -> PathBuf {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let bytes = path.as_os_str().as_bytes();
    let initial = if bytes.starts_with(b"//") && !bytes.starts_with(b"///") {
        2
    } else if bytes.starts_with(b"/") {
        1
    } else {
        0
    };
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in bytes.split(|c| *c == b'/') {
        if part.is_empty() || part == b"." {
            continue;
        }
        if part != b".." || (initial == 0 && parts.is_empty()) || parts.last() == Some(&&b".."[..]) {
            parts.push(part);
        } else if !parts.is_empty() {
            parts.pop();
        }
    }
    let mut out = vec![b'/'; initial];
    out.extend(parts.join(&b'/'));
    if out.is_empty() {
        out.push(b'.');
    }
    PathBuf::from(OsString::from_vec(out))
}

/// `Path(path).as_uri()` for an absolute path.
pub fn as_uri(path: &Path) -> String {
    let text: Vec<u32> = os_to_py(path.as_os_str()).code_points().collect();
    let (prefix, rest): (String, Vec<u32>) = if cfg!(windows) {
        let posix: Vec<u32> = text
            .iter()
            .map(|&c| if c == '\\' as u32 { '/' as u32 } else { c })
            .collect();
        let sep = '\\' as u32;
        let (drive, _, _) = split_root(&text, sep);
        if drive.len() == 2 && drive[1] == ':' as u32 {
            let drive: String = drive.iter().filter_map(|c| char::from_u32(*c)).collect();
            (format!("file:///{drive}"), posix[2..].to_vec())
        } else if !drive.is_empty() {
            ("file:".into(), posix)
        } else {
            ("file://".into(), text)
        }
    } else {
        ("file://".into(), text)
    };
    let rest = PyStr::from_code_points(rest);
    // os.fsencode: UTF-8 with a lone surrogate kept on Windows, the original bytes elsewhere
    #[cfg(windows)]
    let bytes = rest.as_bytes().to_vec();
    #[cfg(not(windows))]
    let bytes = {
        use std::os::unix::ffi::OsStringExt;
        py_to_os(&rest).into_vec()
    };
    let mut out = prefix;
    for byte in bytes {
        if byte.is_ascii_alphanumeric() || b"_.-~/".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The errno Python gives a Windows error code (PC/errmap.h), for the exception's class.
#[cfg(windows)]
fn winerror_errno(code: i32) -> i32 {
    match code {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        10 => 7,
        11 | 188..=202 => 8,
        6 | 114 | 130 => 9,
        128 | 129 => 10,
        89 | 164 | 215 => 11,
        7 | 8 | 9 | 1816 => 12,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 => 13,
        80 | 183 => 17,
        17 => 18,
        267 => 20,
        4 => 24,
        112 => 28,
        109 | 232 => 32,
        145 => 41,
        1113 => 42,
        1 | 12 | 13 | 87 | 131 => 22,
        // Windows sockets keep their own numbers, but for the few that are C's own
        10004 | 10009 | 10013 | 10014 | 10022 | 10024 => code - 10000,
        10000..=11999 => code,
        _ => 22,
    }
}

/// The class of OSError Python raises for an errno.
fn error_class(errno: i32) -> &'static str {
    #[cfg(windows)]
    let (eagain, econnaborted, econnrefused, econnreset, etimedout, ewouldblock, einprogress, ealready) =
        (11, 10053, 10061, 10054, 10060, 10035, 10036, 10037);
    #[cfg(not(windows))]
    let (eagain, econnaborted, econnrefused, econnreset, etimedout, ewouldblock, einprogress, ealready) =
        (11, 103, 111, 104, 110, 11, 115, 114);
    match errno {
        2 => "FileNotFoundError",
        1 | 13 => "PermissionError",
        17 => "FileExistsError",
        20 => "NotADirectoryError",
        21 => "IsADirectoryError",
        4 => "InterruptedError",
        3 => "ProcessLookupError",
        10 => "ChildProcessError",
        32 => "BrokenPipeError",
        e if e == eagain || e == ewouldblock || e == einprogress || e == ealready => "BlockingIOError",
        e if e == econnaborted => "ConnectionAbortedError",
        e if e == econnrefused => "ConnectionRefusedError",
        e if e == econnreset => "ConnectionResetError",
        e if e == etimedout => "TimeoutError",
        _ => "OSError",
    }
}

/// The system's own text for an error code, as Python words it (no "." or space at the end).
fn message(code: i32) -> String {
    let text = io::Error::from_raw_os_error(code).to_string();
    let text = match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    };
    text.trim_end_matches(|c: char| c <= ' ' || (cfg!(windows) && c == '.'))
        .to_string()
}

/// The code of an error that has none of its own (Rust's "program not found" and the like).
fn code_of(error: &io::Error) -> i32 {
    if let Some(code) = error.raw_os_error() {
        return code;
    }
    let windows = cfg!(windows);
    match error.kind() {
        io::ErrorKind::NotFound => 2,
        io::ErrorKind::PermissionDenied if windows => 5,
        io::ErrorKind::PermissionDenied => 13,
        io::ErrorKind::AlreadyExists if windows => 183,
        io::ErrorKind::AlreadyExists => 17,
        _ if windows => 87,
        _ => 22,
    }
}

/// The last line of the traceback of the OSError Python raises for `error` (a Windows error code, errno
/// elsewhere), naming `filename` when Python's call did.
pub fn os_error(error: &io::Error, filename: Option<&OsStr>) -> Uncaught {
    let code = code_of(error);
    #[cfg(windows)]
    let (class, head) = (
        error_class(winerror_errno(code)),
        format!("[WinError {code}] {}", message(code)),
    );
    #[cfg(not(windows))]
    let (class, head) = (error_class(code), format!("[Errno {code}] {}", message(code)));
    match filename {
        Some(name) => Uncaught(format!("{class}: {head}: {}", os_to_py(name).repr())),
        None => Uncaught(format!("{class}: {head}")),
    }
}

/// The same for Python's open(), which reports errno with the C library's words on Windows too.
pub fn open_error(error: &io::Error, filename: &OsStr) -> Uncaught {
    #[cfg(windows)]
    {
        let (errno, text) = match winerror_errno(code_of(error)) {
            2 => (2, "No such file or directory"),
            13 => (13, "Permission denied"),
            17 => (17, "File exists"),
            24 => (24, "Too many open files"),
            28 => (28, "No space left on device"),
            _ => (22, "Invalid argument"),
        };
        Uncaught(format!(
            "{}: [Errno {errno}] {text}: {}",
            error_class(errno),
            os_to_py(filename).repr()
        ))
    }
    #[cfg(not(windows))]
    {
        os_error(error, Some(filename))
    }
}

/// `Path(path).mkdir(parents=True, exist_ok=True)`.
pub fn make_dirs(path: &Path) -> Result<(), Uncaught> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error_class_of(&error) == "FileNotFoundError" => {
            let parent = path
                .parent()
                .filter(|parent| *parent != path && !parent.as_os_str().is_empty());
            let Some(parent) = parent else {
                return Err(os_error(&error, Some(path.as_os_str())));
            };
            make_dirs(parent)?;
            match fs::create_dir(path) {
                Ok(()) => Ok(()),
                Err(_) if path.is_dir() => Ok(()),
                Err(error) => Err(os_error(&error, Some(path.as_os_str()))),
            }
        }
        Err(_) if path.is_dir() => Ok(()),
        Err(error) => Err(os_error(&error, Some(path.as_os_str()))),
    }
}

fn error_class_of(error: &io::Error) -> &'static str {
    let code = code_of(error);
    #[cfg(windows)]
    let code = winerror_errno(code);
    error_class(code)
}

/// A name no other call of this program has used: time, process and a counter, mixed (SplitMix64).
fn random_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let here = &nanos as *const u64 as u64;
    let mut x = nanos ^ (u64::from(std::process::id()) << 32) ^ here ^ COUNTER.fetch_add(1, Ordering::SeqCst);
    let mut next = || {
        x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = x;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    (0..8)
        .map(|_| CHARACTERS[(next() % CHARACTERS.len() as u64) as usize] as char)
        .collect()
}

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)`: a new folder named prefix and 8 characters of [a-z0-9_], made
/// by this call alone (only its owner may use it, on Linux); its absolute path.
pub fn mkdtemp(prefix: &str, dir: &Path) -> Result<PathBuf, Uncaught> {
    for _ in 0..10000 {
        let file = dir.join(format!("{prefix}{}", random_name()));
        #[cfg(unix)]
        let made = {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&file)
        };
        #[cfg(not(unix))]
        let made = fs::create_dir(&file);
        match made {
            Ok(()) => return Ok(abspath(&file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) if cfg!(windows) && error_class_of(&error) == "PermissionError" && writable_dir(dir) => continue,
            Err(error) => return Err(os_error(&error, Some(file.as_os_str()))),
        }
    }
    Err(Uncaught(
        "FileExistsError: [Errno 17] No usable temporary directory name found".into(),
    ))
}

fn writable_dir(dir: &Path) -> bool {
    fs::metadata(dir).is_ok_and(|meta| meta.is_dir() && !meta.permissions().readonly())
}

/// `shutil.rmtree(path, ignore_errors=True)`: as much as can go, links not followed.
pub fn rmtree(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let child = entry.path();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && !kind.is_symlink() => rmtree(&child),
                Ok(kind) if kind.is_symlink() && fs::metadata(&child).is_ok_and(|m| m.is_dir()) => {
                    let _ = fs::remove_dir(&child).or_else(|_| fs::remove_file(&child));
                }
                _ => {
                    let _ = fs::remove_file(&child);
                }
            }
        }
    }
    let _ = fs::remove_dir(path);
}

/// What a program printed, as subprocess gives it with text=True, encoding="utf-8", errors="replace": U+FFFD for
/// what is not UTF-8, every line end "\n".
pub fn decode_output(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).replace("\r\n", "\n").replace('\r', "\n")
}

fn command(args: &[OsString], env: &[(OsString, OsString)]) -> Command {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).envs(env.iter().map(|(k, v)| (k, v)));
    command
}

/// Starts `args` with its output thrown away (subprocess.Popen with DEVNULL); `new_session`: in a session of its
/// own on Linux (start_new_session=True).
pub fn start_quiet(args: &[OsString], env: &[(OsString, OsString)], new_session: bool) -> Result<Child, Uncaught> {
    let mut command = command(args, env);
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    if new_session {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: setsid is async-signal-safe and touches nothing of this process's memory.
        unsafe {
            command.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = new_session;
    command.spawn().map_err(|error| spawn_error(&error, &args[0]))
}

fn spawn_error(error: &io::Error, program: &OsStr) -> Uncaught {
    // Python names the program on Linux (the error comes from exec), not on Windows (from CreateProcess)
    if cfg!(windows) {
        os_error(error, None)
    } else {
        os_error(error, Some(program))
    }
}

/// A process's exit status as Python's returncode: Windows' unsigned code, minus the signal on Linux.
fn returncode(status: std::process::ExitStatus) -> i64 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return -i64::from(signal);
        }
    }
    status.code().map_or(-1, |code| {
        if cfg!(windows) {
            i64::from(code as u32)
        } else {
            i64::from(code)
        }
    })
}

/// What subprocess.run(..., capture_output=True, text=True, timeout=...) gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran {
    Done { code: i64, stdout: String },
    TimedOut,
}

/// The time limit subprocess takes, or the OverflowError Python 3.12 raises on Windows for a larger one.
fn limit(timeout: &Int) -> Result<Duration, Uncaught> {
    if timeout.is_negative() {
        return Ok(Duration::ZERO);
    }
    if *timeout > Int::new(9_223_372_036) {
        return Err(Uncaught(
            "OverflowError: timestamp out of range for platform time_t".into(),
        ));
    }
    let seconds = timeout.to_i64().unwrap_or(0);
    if seconds > 4_294_967 {
        return Err(Uncaught("OverflowError: timeout value is too large".into()));
    }
    Ok(Duration::from_secs(seconds as u64))
}

/// `subprocess.run(args, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)`:
/// the exit code and what it printed, or TimedOut once the limit passed before it ended and closed its output
/// (it is then killed, as Python kills it).
pub fn run_captured(args: &[OsString], env: &[(OsString, OsString)], timeout: &Int) -> Result<Ran, Uncaught> {
    let mut command = command(args, env);
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| spawn_error(&error, &args[0]))?;
    let out = child.stdout.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    });
    let err = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let _ = io::copy(&mut pipe, &mut io::sink());
        })
    });
    let limit = match limit(timeout) {
        Ok(limit) => limit,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
    };
    let deadline = Instant::now().checked_add(limit);
    let mut status = None;
    loop {
        if status.is_none() {
            status = child.try_wait().ok().flatten();
        }
        let pipes_closed = out.as_ref().is_none_or(|t| t.is_finished()) && err.as_ref().is_none_or(|t| t.is_finished());
        if let (Some(status), true) = (status, pipes_closed) {
            let stdout = out.and_then(|t| t.join().ok()).unwrap_or_default();
            return Ok(Ran::Done {
                code: returncode(status),
                stdout: decode_output(&stdout),
            });
        }
        if take_stop() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(interrupted());
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            let _ = child.kill();
            if cfg!(windows) {
                // Python reads on until the output closes
                if let Some(t) = out {
                    let _ = t.join();
                }
                if let Some(t) = err {
                    let _ = t.join();
                }
            }
            let _ = child.wait();
            return Ok(Ran::TimedOut);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// `subprocess.run(args, capture_output=True)` with nothing kept: for taskkill.
pub fn run_quietly(args: &[&str]) -> Result<(), Uncaught> {
    let program = OsString::from(args[0]);
    Command::new(&program)
        .args(&args[1..])
        .stdin(Stdio::inherit())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map(|_| ())
        .map_err(|error| spawn_error(&error, &program))
}

/// `Popen.wait(timeout=seconds)`: whether the process ended in time.
pub fn wait_for(child: &mut Child, seconds: u64) -> Result<bool, Uncaught> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        if child.try_wait().ok().flatten().is_some() {
            return Ok(true);
        }
        check_stopped()?;
        if Instant::now() >= deadline {
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// The TimeoutExpired Popen.wait raises, as its traceback ends.
pub fn timeout_expired(args: &[OsString], seconds: u64) -> Uncaught {
    let words: Vec<String> = args.iter().map(|a| os_to_py(a).repr()).collect();
    Uncaught(format!(
        "subprocess.TimeoutExpired: Command '[{}]' timed out after {seconds} seconds",
        words.join(", ")
    ))
}

/// `taskkill /T /F /PID pid`: the process and all it started.
pub fn kill_tree(pid: u32) -> Result<(), Uncaught> {
    let pid = pid.to_string();
    run_quietly(&["taskkill", "/T", "/F", "/PID", &pid])
}

/// `os.killpg(pid, SIGKILL)`, errors ignored.
#[cfg(unix)]
pub fn kill_group(pid: u32) {
    extern "C" {
        fn killpg(group: i32, signal: i32) -> i32;
    }
    const SIGKILL: i32 = 9;
    // SAFETY: killpg only sends a signal; it touches no memory.
    unsafe {
        killpg(pid as i32, SIGKILL);
    }
}

#[cfg(unix)]
extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
    fn raise(signum: i32) -> i32;
}

#[cfg(unix)]
const SIGINT: i32 = 2;

/// Makes Ctrl+C set [`STOPPED`] instead of ending the program at once.
pub fn catch_interrupt() {
    #[cfg(windows)]
    {
        extern "system" {
            fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
        }
        // Ctrl+C only: Ctrl+Break still ends the program at once, as it ended Python
        unsafe extern "system" fn handler(kind: u32) -> i32 {
            if kind == 0 {
                STOPPED.store(true, Ordering::SeqCst);
                return 1;
            }
            0
        }
        // SAFETY: the handler only stores to an atomic, which is safe on the thread the console calls it on.
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
    #[cfg(unix)]
    {
        extern "C" fn handler(_: i32) {
            STOPPED.store(true, Ordering::SeqCst);
        }
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe {
            signal(SIGINT, handler as extern "C" fn(i32) as usize);
        }
    }
}

/// Ends the program as Python ends after an uncaught KeyboardInterrupt: STATUS_CONTROL_C_EXIT on Windows, killed
/// by SIGINT elsewhere.
pub fn exit_interrupted() -> ! {
    #[cfg(unix)]
    {
        // SAFETY: the default action is put back and the signal raised; neither touches this process's memory.
        unsafe {
            signal(SIGINT, 0);
            raise(SIGINT);
        }
    }
    // what is left: Python's exit status for it (128 + SIGINT where the signal did not end the program)
    std::process::exit(if cfg!(windows) { 0xC000_013Au32 as i32 } else { 130 })
}

/// The width argparse formats for: `shutil.get_terminal_size().columns`.
pub fn terminal_columns() -> i64 {
    if let Some(columns) = std::env::var_os("COLUMNS")
        .and_then(|value| crate::value::py_int(&os_to_py(&value)).ok())
        .map(|value| {
            value
                .to_i64()
                .unwrap_or(if value.is_negative() { -1 } else { i64::MAX / 4 })
        })
        .filter(|columns| *columns > 0)
    {
        return columns;
    }
    match console_columns() {
        Some(0) | None => 80,
        Some(columns) => columns,
    }
}

#[cfg(windows)]
fn console_columns() -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ScreenBufferInfo {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        maximum: Coord,
    }
    extern "system" {
        fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
        fn GetConsoleScreenBufferInfo(console: *mut std::ffi::c_void, info: *mut ScreenBufferInfo) -> i32;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    let mut info = ScreenBufferInfo::default();
    // SAFETY: GetStdHandle takes no pointer; GetConsoleScreenBufferInfo writes only into `info`, which lives
    // through the call, and fails on a handle that is not a console.
    let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(STD_OUTPUT_HANDLE), &mut info) };
    (ok != 0).then(|| i64::from(info.window.right) - i64::from(info.window.left) + 1)
}

#[cfg(unix)]
fn console_columns() -> Option<i64> {
    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }
    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(not(target_os = "linux"))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468;
    let mut size = WinSize::default();
    // SAFETY: TIOCGWINSZ writes one winsize into `size`, which lives through the call.
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut size as *mut WinSize) };
    (ok == 0).then_some(i64::from(size.cols))
}
