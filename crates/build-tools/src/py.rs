// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What these programs need of Python's own behaviour, so their output and files stay the ones of the Python tools
//! they replaced: text splitting and stripping, paths as pathlib prints and sorts them, Python's error messages,
//! temporary folders, the time of day in UTC, and the Python interpreter for the steps that stay Python.

use std::cmp::Ordering;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

pub use thoron_common::python::{list as py_list, repr};

/// An exception as Python names it: a tool's own error, or one of Python's (`OSError` and its kinds,
/// `ValueError`, `RuntimeError`, ...). Each tool catches the kinds its Python tool caught; any other one ends the
/// program as Python's traceback would: its last line on stderr, exit status 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub name: String,
    pub message: String,
}

impl Failure {
    pub fn new(name: &str, message: impl Into<String>) -> Failure {
        Failure {
            name: name.to_string(),
            message: message.into(),
        }
    }

    /// Whether Python's `except OSError` takes it.
    pub fn is_os(&self) -> bool {
        matches!(
            self.name.as_str(),
            "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
        )
    }

    /// Whether Python's `except ValueError` takes it (UnicodeDecodeError and json's errors are ValueErrors).
    pub fn is_value(&self) -> bool {
        matches!(
            self.name.as_str(),
            "ValueError" | "UnicodeDecodeError" | "UnicodeEncodeError" | "json.decoder.JSONDecodeError"
        )
    }

    pub fn is(&self, name: &str) -> bool {
        self.name == name
    }

    /// The last line of Python's traceback.
    pub fn traceback_line(&self) -> String {
        if self.message.is_empty() {
            self.name.clone()
        } else {
            format!("{}: {}", self.name, self.message)
        }
    }
}

impl fmt::Display for Failure {
    /// `str(exc)`, as the tools print it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

// ---------------------------------------------------------------------------------------------------------------
// Text (thoron-common's)

pub use thoron_common::python::{
    bytes_splitlines, fixed, float, float_repr, head, int, is_space, lstrip, native_newlines as platform_newlines,
    round, rstrip, split, splitlines, splitlines_keepends, strip, universal_newlines,
};

/// `text[n:]` in characters.
pub fn tail_from(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[i..],
        None => "",
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Paths

pub use thoron_common::paths::{path_str, resolve};

/// `str(PurePosixPath(text))`.
pub fn posix_path_str(text: &str) -> String {
    thoron_common::paths::str_as(text, false)
}

/// `str(PureWindowsPath(text))`.
pub fn windows_path_str(text: &str) -> String {
    thoron_common::paths::str_as(text, true)
}

/// `str(Path(a) / b)`.
pub fn join(base: &str, name: &str) -> String {
    path_str(&thoron_common::paths::os_join(base, name))
}

/// A path's text as Python prints it.
pub fn show(path: &Path) -> String {
    thoron_common::paths::display(path)
}

/// The name of the last part (`Path.name`).
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The parts of a relative path with "/" between them (`as_posix()`).
pub fn as_posix(path: &Path) -> String {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(p) => Some(p.to_string_lossy().into_owned()),
            std::path::Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// How pathlib orders paths: part by part, and on Windows without regard to case.
pub fn path_order(a: &Path, b: &Path) -> Ordering {
    thoron_common::paths::sort_key(a).cmp(&thoron_common::paths::sort_key(b))
}

/// Whether two paths are equal as pathlib compares them (on Windows without regard to case).
pub fn same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        show(a).to_lowercase() == show(b).to_lowercase()
    } else {
        show(a) == show(b)
    }
}

/// `path.relative_to(base)`, lexical (on Windows without regard to case); None where Python raises ValueError.
pub fn relative_to(path: &Path, base: &Path) -> Option<PathBuf> {
    let parts = |p: &Path| -> Vec<String> {
        p.components()
            .filter(|c| !matches!(c, std::path::Component::CurDir))
            .map(|c| {
                let text = c.as_os_str().to_string_lossy().replace('/', "\\");
                if cfg!(windows) {
                    text.to_lowercase()
                } else {
                    text
                }
            })
            .collect()
    };
    let (full, prefix) = (parts(path), parts(base));
    if full.len() < prefix.len() || full[..prefix.len()] != prefix[..] {
        return None;
    }
    let rest: Vec<_> = path
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect();
    Some(rest[prefix.len()..].iter().collect())
}

/// Every entry below `root`, as `Path.rglob("*")` finds them (folders that are links are not entered), with
/// whether each is a file (`is_file()`, links followed). Nothing when `root` is not a folder.
pub fn rglob(root: &Path) -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(folder) = stack.pop() {
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                stack.push(path.clone());
            }
            let is_file = fs::metadata(&path).map(|m| m.is_file()).unwrap_or(false);
            found.push((path, is_file));
        }
    }
    found
}

/// The files below `root` (`sorted(p for p in root.rglob("*") if p.is_file())`), in pathlib's order.
pub fn files_below(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = rglob(root).into_iter().filter(|(_, f)| *f).map(|(p, _)| p).collect();
    files.sort_by(|a, b| path_order(a, b));
    files
}

/// Whether a name matches a glob of the form `<prefix>*<suffix>` (no other wildcards), as pathlib matches names:
/// without regard to case on Windows.
pub fn name_matches(name: &str, prefix: &str, suffix: &str) -> bool {
    let (name, prefix, suffix) = if cfg!(windows) {
        (name.to_lowercase(), prefix.to_lowercase(), suffix.to_lowercase())
    } else {
        (name.to_string(), prefix.to_string(), suffix.to_string())
    };
    name.len() >= prefix.len() + suffix.len() && name.starts_with(&prefix) && name.ends_with(&suffix)
}

// ---------------------------------------------------------------------------------------------------------------
// Errors as Python words them

/// `str(OSError)` for an error on `path`: `[Errno 2] No such file or directory: 'path'`.
pub fn os_error(error: &io::Error, path: &Path) -> Failure {
    let error = thoron_common::python::open_error(error, &show(path));
    Failure::new(error.class, error.message)
}

/// The message of Python's UnicodeDecodeError for bytes that are not UTF-8.
pub fn decode_error(data: &[u8]) -> Option<Failure> {
    let message = thoron_common::python::decode_utf8(data).err()?;
    Some(Failure::new("UnicodeDecodeError", message))
}

/// `Path.read_bytes()`.
pub fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| os_error(&e, path))
}

/// `Path.read_text(encoding="utf-8")`: UTF-8 or UnicodeDecodeError, universal newlines.
pub fn read_text(path: &Path) -> Result<String> {
    thoron_common::python::read_text(path).map_err(|e| {
        if thoron_common::python::is_decode_error(&e) {
            Failure::new("UnicodeDecodeError", e.to_string())
        } else {
            os_error(&e, path)
        }
    })
}

/// `Path.read_text(encoding="utf-8", errors="replace")`.
pub fn read_text_lossy(path: &Path) -> Result<String> {
    thoron_common::python::read_text_lossy(path).map_err(|e| os_error(&e, path))
}

/// `Path.write_bytes()`.
pub fn write_bytes(path: &Path, data: &[u8]) -> Result<()> {
    fs::write(path, data).map_err(|e| os_error(&e, path))
}

/// `str(OSError)` of Python's `os` functions (os.mkdir, os.unlink, os.scandir) on `path`: on Windows
/// `[WinError 3] The system cannot find the path specified: 'path'`, elsewhere as [`os_error`].
pub fn os_call_error(error: &io::Error, path: &Path) -> Failure {
    let error = thoron_common::python::os_error(error, &show(path));
    Failure::new(error.class, error.message)
}

/// `Path.mkdir(parents=True, exist_ok=True)`: the folders made from the top down, and a failure named as
/// os.mkdir names it, on the folder Python's error names (a file in the way: that file).
pub fn mkdirs(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty() && *p != path) else {
                return Err(os_call_error(&e, path));
            };
            mkdirs(parent)?;
            match fs::create_dir(path) {
                Err(e) if !path.is_dir() => Err(os_call_error(&e, path)),
                _ => Ok(()),
            }
        }
        Err(_) if path.is_dir() => Ok(()),
        Err(e) => Err(os_call_error(&e, path)),
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Temporary folders (thoron-common's)

pub use thoron_common::python::{remove_tree, TempDir};

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)`: a new folder named prefix and eight random characters.
pub fn mkdtemp(prefix: &str, dir: &Path) -> Result<PathBuf> {
    thoron_common::python::try_mkdtemp(prefix, Some(dir)).map_err(|(e, path)| os_call_error(&e, &path))
}

/// `tempfile.TemporaryDirectory(prefix=...)`: removed when dropped.
pub fn temp_dir(prefix: &str) -> Result<TempDir> {
    Ok(TempDir::adopt(mkdtemp(prefix, &std::env::temp_dir())?))
}

// ---------------------------------------------------------------------------------------------------------------
// Time

/// (year, month, day, hour, minute, second) of seconds since 1970 in UTC.
pub fn civil(seconds: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's days_from_civil, inverted
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        day,
        (rest / 3600) as u32,
        (rest % 3600 / 60) as u32,
        (rest % 60) as u32,
    )
}

/// The whole seconds of `datetime.fromtimestamp(epoch, tz=timezone.utc)`: the fraction rounded to microseconds,
/// half to even, as Python does. None where Python raises.
pub fn utc_seconds(epoch: f64) -> Option<i64> {
    if !epoch.is_finite() {
        return None;
    }
    let mut whole = epoch.trunc();
    let micros = ((epoch - whole) * 1e6).round_ties_even();
    if micros >= 1_000_000.0 {
        whole += 1.0;
    } else if micros < 0.0 {
        whole -= 1.0;
    }
    // Python's check that the seconds fit a time_t (both bounds as doubles, as C compares them)
    if !(i64::MIN as f64 <= whole && whole <= i64::MAX as f64) {
        return None;
    }
    Some(whole as i64)
}

/// Where `datetime.fromtimestamp(epoch, tz=timezone.utc)` fails for whole seconds that fit a time_t: Windows'
/// gmtime_s takes 12 hours before 1970 to 14 hours after 3001-01-19 07:59:59 only; glibc's gmtime_r fails when
/// the year does not fit an int, and datetime takes the years 1 to 9999.
pub fn utc_range_error(seconds: i64) -> Option<Failure> {
    if cfg!(windows) {
        return (!(-43_200..=32_536_850_399).contains(&seconds))
            .then(|| Failure::new("OSError", "[Errno 22] Invalid argument"));
    }
    let year = civil(seconds).0;
    if year - 1900 > i64::from(i32::MAX) || year - 1900 < i64::from(i32::MIN) {
        return Some(Failure::new(
            "OSError",
            "[Errno 75] Value too large for defined data type",
        ));
    }
    (!(1..=9999).contains(&year)).then(|| Failure::new("ValueError", format!("year {year} is out of range")))
}

/// A process's exit status as Python's returncode: Windows' unsigned code, minus the signal elsewhere.
pub fn returncode(status: std::process::ExitStatus) -> i64 {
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

/// The end of CalledProcessError's text for a returncode: `returned non-zero exit status 1.`, or for a signal
/// `died with <Signals.SIGKILL: 9>.` (`died with unknown signal 40.` for one without a name).
pub fn exit_words(code: i64) -> String {
    if code >= 0 {
        return format!("returned non-zero exit status {code}.");
    }
    match signal_name(-code) {
        Some(name) => format!("died with <Signals.{name}: {}>.", -code),
        None => format!("died with unknown signal {}.", -code),
    }
}

/// The name Python's `signal.Signals` has for a signal number on this system (Linux's; Windows' few).
fn signal_name(number: i64) -> Option<&'static str> {
    let names: &[(i64, &str)] = if cfg!(windows) {
        &[
            (2, "SIGINT"),
            (4, "SIGILL"),
            (8, "SIGFPE"),
            (11, "SIGSEGV"),
            (15, "SIGTERM"),
            (21, "SIGBREAK"),
            (22, "SIGABRT"),
        ]
    } else {
        &[
            (1, "SIGHUP"),
            (2, "SIGINT"),
            (3, "SIGQUIT"),
            (4, "SIGILL"),
            (5, "SIGTRAP"),
            (6, "SIGABRT"),
            (7, "SIGBUS"),
            (8, "SIGFPE"),
            (9, "SIGKILL"),
            (10, "SIGUSR1"),
            (11, "SIGSEGV"),
            (12, "SIGUSR2"),
            (13, "SIGPIPE"),
            (14, "SIGALRM"),
            (15, "SIGTERM"),
            (16, "SIGSTKFLT"),
            (17, "SIGCHLD"),
            (18, "SIGCONT"),
            (19, "SIGSTOP"),
            (20, "SIGTSTP"),
            (21, "SIGTTIN"),
            (22, "SIGTTOU"),
            (23, "SIGURG"),
            (24, "SIGXCPU"),
            (25, "SIGXFSZ"),
            (26, "SIGVTALRM"),
            (27, "SIGPROF"),
            (28, "SIGWINCH"),
            (29, "SIGIO"),
            (30, "SIGPWR"),
            (31, "SIGSYS"),
            (34, "SIGRTMIN"),
            (64, "SIGRTMAX"),
        ]
    };
    names.iter().find(|(n, _)| *n == number).map(|(_, name)| *name)
}

/// The time now, as seconds since 1970.
pub fn now_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------------------------
// Child processes

/// A command with the arguments given.
pub fn command<I, S>(program: &str, args: I) -> Command
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let mut cmd = Command::new(program);
    cmd.args(args);
    cmd
}

/// Runs a command with `input` on its standard input and both outputs captured (`subprocess.run(...,
/// capture_output=True, input=...)`). Err when the program cannot be started.
pub fn run(mut cmd: Command, input: Option<&[u8]>) -> Result<Output> {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::inherit()
    });
    let program = cmd.get_program().to_string_lossy().into_owned();
    let mut child = cmd.spawn().map_err(|e| spawn_error(&e, &program))?;
    let writer = input.map(|data| {
        let mut stdin = child.stdin.take().expect("stdin");
        let data = data.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&data);
        })
    });
    let output = child.wait_with_output().map_err(|e| spawn_error(&e, &program))?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(output)
}

/// Python's error for a program that cannot be started.
pub fn spawn_error(error: &io::Error, program: &str) -> Failure {
    let error = thoron_common::python::spawn_error(error, program);
    Failure::new(error.class, error.message)
}

/// The Python interpreter for the steps that stay Python (upstream's setup.py, Chromium's own scripts): the
/// launcher `py -3` on Windows (or `python` where there is none), `python3` elsewhere.
pub fn python() -> (String, Vec<String>) {
    if cfg!(windows) {
        let found = Command::new("py")
            .args(["-3", "-c", ""])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if found {
            return ("py".into(), vec!["-3".into()]);
        }
        return ("python".into(), Vec::new());
    }
    ("python3".into(), Vec::new())
}

/// `subprocess.list2cmdline`: how a command line is written for Windows.
pub fn list2cmdline(args: &[String]) -> String {
    let mut out = Vec::new();
    for arg in args {
        let mut text = String::new();
        let quote = arg.is_empty() || arg.contains(' ') || arg.contains('\t');
        if quote {
            text.push('"');
        }
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    text.push_str(&"\\".repeat(slashes * 2 + 1));
                    text.push('"');
                    slashes = 0;
                }
                _ => {
                    text.push_str(&"\\".repeat(slashes));
                    slashes = 0;
                    text.push(c);
                }
            }
        }
        text.push_str(&"\\".repeat(slashes));
        if quote {
            text.push_str(&"\\".repeat(slashes));
            text.push('"');
        }
        out.push(text);
    }
    out.join(" ")
}

/// The environment of this process with `changes` on top (`dict(os.environ, **changes)`).
pub fn env_with(changes: &[(&str, OsString)]) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (key, value) in changes {
        let same = |k: &OsString| {
            if cfg!(windows) {
                k.to_string_lossy().eq_ignore_ascii_case(key)
            } else {
                k == key
            }
        };
        env.retain(|(k, _)| !same(k));
        env.push((OsString::from(key), value.clone()));
    }
    env
}

/// Python's repr of a dict of strings: `{'a': 'b'}`.
pub fn dict_repr(pairs: &[(String, String)]) -> String {
    let items: Vec<String> = pairs.iter().map(|(k, v)| format!("{}: {}", repr(k), repr(v))).collect();
    format!("{{{}}}", items.join(", "))
}

/// Sets a file's times to another's, as `shutil.copy2` does after copying.
pub fn copy2(from: &Path, to: &Path) -> Result<()> {
    fs::copy(from, to).map_err(|e| os_error(&e, from))?;
    let meta = fs::metadata(from).map_err(|e| os_error(&e, from))?;
    let mut times = fs::FileTimes::new();
    if let Ok(modified) = meta.modified() {
        times = times.set_modified(modified);
    }
    if let Ok(accessed) = meta.accessed() {
        times = times.set_accessed(accessed);
    }
    let file = fs::File::options().write(true).open(to).map_err(|e| os_error(&e, to))?;
    file.set_times(times).map_err(|e| os_error(&e, to))
}

/// One pipe for a child's stdout and stderr together (`stderr=subprocess.STDOUT`): the reading end, and the writing
/// end twice.
pub fn merged_pipe() -> Result<(fs::File, Stdio, Stdio)> {
    let failed = |e: io::Error| Failure::new("OSError", e.to_string());
    #[cfg(windows)]
    {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        extern "system" {
            fn CreatePipe(read: *mut isize, write: *mut isize, attributes: *const u8, size: u32) -> i32;
        }
        let (mut read, mut write) = (0isize, 0isize);
        // SAFETY: two handles owned here are filled; no security attributes (the handles are not inherited, the
        // process spawn duplicates them for the child).
        if unsafe { CreatePipe(&mut read, &mut write, std::ptr::null(), 0) } == 0 {
            return Err(failed(io::Error::last_os_error()));
        }
        // SAFETY: CreatePipe just gave these two handles, and nothing else owns them.
        let (read, write) = unsafe {
            (
                OwnedHandle::from_raw_handle(read as _),
                OwnedHandle::from_raw_handle(write as _),
            )
        };
        let second = write.try_clone().map_err(failed)?;
        Ok((fs::File::from(read), Stdio::from(write), Stdio::from(second)))
    }
    #[cfg(unix)]
    {
        use std::os::fd::{FromRawFd, OwnedFd};
        extern "C" {
            fn pipe2(fds: *mut i32, flags: i32) -> i32;
        }
        const O_CLOEXEC: i32 = 0o2000000;
        let mut fds = [0i32; 2];
        // SAFETY: pipe2 fills the two descriptors of the array owned here (closed in children but for stdio).
        if unsafe { pipe2(fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
            return Err(failed(io::Error::last_os_error()));
        }
        // SAFETY: pipe just gave these two descriptors, and nothing else owns them.
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let second = write.try_clone().map_err(failed)?;
        Ok((fs::File::from(read), Stdio::from(write), Stdio::from(second)))
    }
}
