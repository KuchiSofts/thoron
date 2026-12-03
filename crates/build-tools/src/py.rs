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
// Text

/// Python's `str.isspace()`: Unicode White_Space and the four separators U+001C..U+001F.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.rstrip()`.
pub fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `str.lstrip()`.
pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `str.split()`: the words between runs of whitespace.
pub fn split(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|w| !w.is_empty()).collect()
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// `str.splitlines()`.
pub fn splitlines(text: &str) -> Vec<&str> {
    splitlines_keepends(text)
        .into_iter()
        .map(|line| {
            if let Some(body) = line.strip_suffix("\r\n") {
                body
            } else if line.ends_with(is_line_break) {
                &line[..line.len() - line.chars().next_back().map_or(0, char::len_utf8)]
            } else {
                line
            }
        })
        .collect()
}

/// `str.splitlines(keepends=True)`.
pub fn splitlines_keepends(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if is_line_break(c) {
            let mut end = i + c.len_utf8();
            if c == '\r' {
                if let Some((_, '\n')) = chars.peek() {
                    chars.next();
                    end += 1;
                }
            }
            out.push(&text[start..end]);
            start = end;
        }
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `bytes.splitlines()`: on "\n", "\r" and "\r\n" only.
pub fn bytes_splitlines(data: &[u8], keepends: bool) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < data.len() {
        let c = data[i];
        if c == b'\n' || c == b'\r' {
            let mut end = i + 1;
            if c == b'\r' && data.get(i + 1) == Some(&b'\n') {
                end += 1;
            }
            out.push(if keepends { &data[start..end] } else { &data[start..i] });
            start = end;
            i = end;
        } else {
            i += 1;
        }
    }
    if start < data.len() {
        out.push(&data[start..]);
    }
    out
}

/// The first `n` characters (Python's `text[:n]`).
pub fn head(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// `text[n:]` in characters.
pub fn tail_from(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[i..],
        None => "",
    }
}

/// Universal newlines, as `open(..., "r")` reads text: "\r\n" and "\r" become "\n".
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Text written as `write_text` without `newline=` writes it: "\r\n" line ends on Windows.
pub fn platform_newlines(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_string()
    }
}

/// The zero of every run of ten Unicode decimal digits (category Nd), from Python 3.12's unicodedata.
const DIGIT_ZEROS: [u32; 68] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0,
    0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620,
    0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10, 0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0,
    0x112f0, 0x11450, 0x114d0, 0x11650, 0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50,
    0x16a60, 0x16ac0, 0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

/// The value of a Unicode decimal digit, as Python's `int()` reads it.
pub fn digit_value(c: char) -> Option<u32> {
    let code = c as u32;
    DIGIT_ZEROS
        .iter()
        .find(|zero| (**zero..**zero + 10).contains(&code))
        .map(|zero| code - zero)
}

/// Python's `int(text)` for decimal text: whitespace around it, a sign, digits of any script, single "_" between
/// digits. None when Python raises ValueError. Saturates far beyond any value these tools see.
pub fn int(text: &str) -> Option<i128> {
    let body = strip(text);
    let (negative, digits) = match body.chars().next() {
        Some('-') => (true, &body[1..]),
        Some('+') => (false, &body[1..]),
        _ => (false, body),
    };
    let mut value: i128 = 0;
    let mut last_digit = false;
    let mut any = false;
    for c in digits.chars() {
        if c == '_' {
            if !last_digit {
                return None;
            }
            last_digit = false;
            continue;
        }
        let d = digit_value(c)?;
        value = value.saturating_mul(10).saturating_add(d as i128);
        last_digit = true;
        any = true;
    }
    if !any || !last_digit {
        return None;
    }
    Some(if negative { -value } else { value })
}

/// Python's repr of a float (shortest digits that read back the same; exponent form below 1e-4 and from 1e16).
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() {
            "-0.0".into()
        } else {
            "0.0".into()
        };
    }
    let sci = format!("{:e}", x); // shortest round-trip digits: "-1.2345e-7"
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    let sign = if negative { "-" } else { "" };
    if !(-4..16).contains(&exp) {
        let rest = &digits[1..];
        let mantissa = if rest.is_empty() {
            digits[..1].to_string()
        } else {
            format!("{}.{}", &digits[..1], rest)
        };
        let e_sign = if exp < 0 { "-" } else { "+" };
        return format!("{sign}{mantissa}e{e_sign}{:02}", exp.abs());
    }
    let point = exp + 1; // digits before the decimal point
    if point <= 0 {
        format!("{sign}0.{}{}", "0".repeat((-point) as usize), digits)
    } else if point as usize >= digits.len() {
        format!("{sign}{}{}.0", digits, "0".repeat(point as usize - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..point as usize], &digits[point as usize..])
    }
}

/// Python's `float(text)` as argparse's `type=float` reads an argument; None when Python raises ValueError.
pub fn float(text: &str) -> Option<f64> {
    let body = strip(text);
    let lower = body.to_ascii_lowercase();
    let unsigned = lower.trim_start_matches(['+', '-']);
    if lower.len() - unsigned.len() > 1 {
        return None;
    }
    let negative = lower.starts_with('-');
    let special = match unsigned {
        "inf" | "infinity" => Some(f64::INFINITY),
        "nan" => Some(f64::NAN),
        _ => None,
    };
    if let Some(value) = special {
        return Some(if negative { -value } else { value });
    }
    // digits (any script), one ".", an exponent; "_" only between digits
    let mut plain = String::new();
    let mut previous_digit = false;
    let chars: Vec<char> = body.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        if *c == '_' {
            let next_digit = chars.get(i + 1).is_some_and(|n| digit_value(*n).is_some());
            if !previous_digit || !next_digit {
                return None;
            }
            continue;
        }
        if let Some(d) = digit_value(*c) {
            plain.push(char::from(b'0' + d as u8));
            previous_digit = true;
        } else if matches!(c, '+' | '-' | '.' | 'e' | 'E') {
            plain.push(*c);
            previous_digit = false;
        } else {
            return None;
        }
    }
    let valid = regex::Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?$").expect("float");
    if !valid.is_match(&plain) {
        return None;
    }
    plain.parse().ok()
}

/// `f"{x:.{places}f}"`: correctly rounded, half to even on the exact binary value, as Python formats.
pub fn fixed(x: f64, places: usize) -> String {
    format!("{x:.places$}")
}

/// `round(x, places)` of a float, as Python rounds it.
pub fn round(x: f64, places: usize) -> f64 {
    fixed(x, places).parse().unwrap_or(x)
}

// ---------------------------------------------------------------------------------------------------------------
// Paths

/// A path as Python's `str(Path(text))` prints it: separators collapsed, "." parts dropped, no trailing separator,
/// and on Windows backslashes.
pub fn path_str(text: &str) -> String {
    if cfg!(windows) {
        windows_path_str(text)
    } else {
        posix_path_str(text)
    }
}

/// `str(PurePosixPath(text))`.
pub fn posix_path_str(text: &str) -> String {
    let root = if text.starts_with("//") && !text.starts_with("///") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let parts: Vec<&str> = text.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    let joined = format!("{root}{}", parts.join("/"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// `str(PureWindowsPath(text))`.
pub fn windows_path_str(text: &str) -> String {
    let text = text.replace('/', "\\");
    let (drive, rest) = windows_drive(&text);
    let (root, rest) = match rest.strip_prefix('\\') {
        Some(rest) => ("\\", rest),
        None => ("", rest),
    };
    let parts: Vec<&str> = rest.split('\\').filter(|p| !p.is_empty() && *p != ".").collect();
    let joined = format!("{drive}{root}{}", parts.join("\\"));
    if joined.is_empty() {
        ".".into()
    } else {
        joined
    }
}

/// A Windows path's drive: `C:` or `\\server\share`.
fn windows_drive(text: &str) -> (&str, &str) {
    let b = text.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return text.split_at(2);
    }
    if let Some(unc) = text.strip_prefix("\\\\") {
        if let Some(server_end) = unc.find('\\') {
            if server_end > 0 {
                let share = &unc[server_end + 1..];
                let share_end = share.find('\\').unwrap_or(share.len());
                if share_end > 0 {
                    return text.split_at(2 + server_end + 1 + share_end);
                }
            }
        }
    }
    ("", text)
}

/// `str(Path(a) / b)`.
pub fn join(base: &str, name: &str) -> String {
    let base = path_str(base);
    let name = path_str(name);
    let sep = if cfg!(windows) { "\\" } else { "/" };
    if Path::new(&name).is_absolute()
        || (cfg!(windows) && (name.starts_with('\\') || !windows_drive(&name).0.is_empty()))
    {
        return name;
    }
    if base == "." {
        return name;
    }
    if name == "." {
        return base;
    }
    if base.ends_with(sep) {
        format!("{base}{name}")
    } else {
        format!("{base}{sep}{name}")
    }
}

/// A path's text as Python prints it.
pub fn show(path: &Path) -> String {
    path_str(&path.to_string_lossy())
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
    let key = |p: &Path| -> Vec<String> {
        let text = show(p);
        let text = if cfg!(windows) { text.to_lowercase() } else { text };
        let sep = if cfg!(windows) { '\\' } else { '/' };
        text.split(sep).map(str::to_string).collect()
    };
    key(a).cmp(&key(b))
}

/// `Path.resolve()`, as Python 3.12 gives it.
pub fn resolve(path: &Path) -> PathBuf {
    thoron_common::paths::resolve(path)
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
    let shown = repr(&show(path));
    let (name, errno, text) = match error.kind() {
        io::ErrorKind::NotFound => ("FileNotFoundError", 2, "No such file or directory"),
        io::ErrorKind::PermissionDenied => ("PermissionError", 13, "Permission denied"),
        io::ErrorKind::AlreadyExists => ("FileExistsError", 17, "File exists"),
        io::ErrorKind::IsADirectory => ("IsADirectoryError", 21, "Is a directory"),
        io::ErrorKind::NotADirectory => ("NotADirectoryError", 20, "Not a directory"),
        _ => {
            let errno = error.raw_os_error().unwrap_or(0);
            return Failure::new("OSError", format!("[Errno {errno}] {error}: {shown}"));
        }
    };
    #[cfg(windows)]
    {
        // a folder opened as a file: Windows answers "access denied", Python says the same
        if matches!(error.kind(), io::ErrorKind::IsADirectory) {
            return Failure::new("PermissionError", format!("[Errno 13] Permission denied: {shown}"));
        }
    }
    Failure::new(name, format!("[Errno {errno}] {text}: {shown}"))
}

/// The message of Python's UnicodeDecodeError for bytes that are not UTF-8.
pub fn decode_error(data: &[u8]) -> Option<Failure> {
    let error = std::str::from_utf8(data).err()?;
    let start = error.valid_up_to();
    let (length, reason) = match error.error_len() {
        None => (data.len() - start, "unexpected end of data"),
        Some(n) => {
            let first = data[start];
            let reason = if (0xc2..=0xf4).contains(&first) {
                "invalid continuation byte"
            } else {
                "invalid start byte"
            };
            (n, reason)
        }
    };
    let what = if length == 1 {
        format!("byte 0x{:02x} in position {start}", data[start])
    } else {
        format!("bytes in position {start}-{}", start + length - 1)
    };
    Some(Failure::new(
        "UnicodeDecodeError",
        format!("'utf-8' codec can't decode {what}: {reason}"),
    ))
}

/// `Path.read_bytes()`.
pub fn read_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path).map_err(|e| os_error(&e, path))
}

/// `Path.read_text(encoding="utf-8")`: UTF-8 or UnicodeDecodeError, universal newlines.
pub fn read_text(path: &Path) -> Result<String> {
    let data = read_bytes(path)?;
    if let Some(failure) = decode_error(&data) {
        return Err(failure);
    }
    Ok(universal_newlines(&String::from_utf8(data).unwrap_or_default()))
}

/// `Path.read_text(encoding="utf-8", errors="replace")`.
pub fn read_text_lossy(path: &Path) -> Result<String> {
    let data = read_bytes(path)?;
    Ok(universal_newlines(&String::from_utf8_lossy(&data)))
}

/// `Path.write_bytes()`.
pub fn write_bytes(path: &Path, data: &[u8]) -> Result<()> {
    fs::write(path, data).map_err(|e| os_error(&e, path))
}

/// `Path.mkdir(parents=True, exist_ok=True)`.
pub fn mkdirs(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| os_error(&e, path))
}

// ---------------------------------------------------------------------------------------------------------------
// Temporary folders

fn random_name(length: usize) -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(COUNTER.fetch_add(1, AtomicOrdering::Relaxed));
    hasher.write_u32(std::process::id());
    hasher.write_u128(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
    );
    let mut bits = hasher.finish();
    (0..length)
        .map(|_| {
            let c = LETTERS[(bits % LETTERS.len() as u64) as usize] as char;
            bits = (bits / LETTERS.len() as u64) ^ bits.rotate_left(29);
            c
        })
        .collect()
}

/// `tempfile.mkdtemp(prefix=prefix, dir=dir)`: a new folder named prefix and eight random characters.
pub fn mkdtemp(prefix: &str, dir: &Path) -> Result<PathBuf> {
    loop {
        let path = dir.join(format!("{prefix}{}", random_name(8)));
        match fs::create_dir(&path) {
            Ok(()) => return Ok(resolve_temp(path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(os_error(&e, &path)),
        }
    }
}

fn resolve_temp(path: PathBuf) -> PathBuf {
    if path.is_absolute() {
        path
    } else {
        std::env::current_dir().map(|d| d.join(&path)).unwrap_or(path)
    }
}

/// `tempfile.TemporaryDirectory(prefix=...)`: removed when dropped.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> Result<TempDir> {
        Ok(TempDir(mkdtemp(prefix, &std::env::temp_dir())?))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        remove_tree(&self.0);
    }
}

/// Removes a folder and everything in it; read-only files (git's objects) too. Errors are left alone.
pub fn remove_tree(path: &Path) {
    if fs::remove_dir_all(path).is_ok() || !path.exists() {
        return;
    }
    for (entry, _) in rglob(path) {
        if let Ok(meta) = fs::symlink_metadata(&entry) {
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&entry, permissions);
            }
        }
    }
    let _ = fs::remove_dir_all(path);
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
    if !epoch.is_finite() || epoch.abs() > 1e14 {
        return None;
    }
    let whole = epoch.trunc();
    let micros = ((epoch - whole) * 1e6).round_ties_even();
    let mut seconds = whole as i64;
    if micros >= 1_000_000.0 {
        seconds += 1;
    } else if micros < 0.0 {
        seconds -= 1;
    }
    Some(seconds)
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
    cmd.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() });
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
    if error.kind() == io::ErrorKind::NotFound {
        if cfg!(windows) {
            return Failure::new(
                "FileNotFoundError",
                "[WinError 2] The system cannot find the file specified",
            );
        }
        return Failure::new(
            "FileNotFoundError",
            format!("[Errno 2] No such file or directory: {}", repr(program)),
        );
    }
    Failure::new("OSError", error.to_string())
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
