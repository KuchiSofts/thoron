// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Python checks printed and read, done as Python does it: floats as `repr` and `format(x, "g")` give
//! them, `round`, `statistics.median`, Python's idea of white space and of line ends, its text files (CRLF on
//! Windows), its error texts, and paths as pathlib writes them.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

pub use thoron_common::python::repr;

/// What ended a check the way an uncaught Python exception or `SystemExit` ended it: the text it printed to
/// stderr, and exit status 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crash(pub String);

impl Crash {
    pub fn new(text: impl Into<String>) -> Crash {
        Crash(text.into())
    }
}

impl std::fmt::Display for Crash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// `repr(x)` of a float: the shortest text that reads back as `x`, fixed from 1e-4 to below 1e16, else with an
/// exponent of at least two digits.
pub fn float_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let sci = format!("{:e}", x.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let sign = if x < 0.0 { "-" } else { "" };
    let decpt = exp + 1;
    if decpt <= -4 || decpt > 16 {
        let mut out = String::from(sign);
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        out.push_str(&exponent(exp));
        return out;
    }
    format!("{sign}{}", place_point(&digits, decpt, true))
}

/// `digits` (no point) with the point after `decpt` of them; ".0" after a whole number when `dot_zero`.
fn place_point(digits: &str, decpt: i32, dot_zero: bool) -> String {
    let n = digits.len() as i32;
    if decpt <= 0 {
        format!("0.{}{digits}", "0".repeat((-decpt) as usize))
    } else if decpt >= n {
        let whole = format!("{digits}{}", "0".repeat((decpt - n) as usize));
        if dot_zero {
            whole + ".0"
        } else {
            whole
        }
    } else {
        format!("{}.{}", &digits[..decpt as usize], &digits[decpt as usize..])
    }
}

fn exponent(exp: i32) -> String {
    format!("e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
}

/// `format(x, "g")`: six significant digits, trailing zeros dropped, an exponent below 1e-4 and from 1e6 on.
pub fn format_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    let sci = format!("{:.5e}", x.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let sign = if x.is_sign_negative() { "-" } else { "" };
    let strip = |text: String| -> String {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            text
        }
    };
    if (-4..6).contains(&exp) {
        format!("{sign}{}", strip(place_point(&digits, exp + 1, false)))
    } else {
        let mantissa = strip(format!("{}.{}", &digits[..1], &digits[1..]));
        format!("{sign}{mantissa}{}", exponent(exp))
    }
}

/// `round(x, ndigits)` of a float: the exact value rounded to `ndigits` decimals, ties to even.
pub fn round_to(x: f64, ndigits: usize) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    format!("{x:.ndigits$}").parse().unwrap_or(x)
}

/// `round(x)` of a float: the nearest whole number, ties to even.
pub fn round_whole(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// `statistics.median`: the middle value, or the mean of the two middle values. None for no values.
pub fn median(values: &[f64]) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    if n == 0 {
        return None;
    }
    if n % 2 == 1 {
        Some(sorted[n / 2])
    } else {
        Some((sorted[n / 2 - 1] + sorted[n / 2]) / 2.0)
    }
}

/// `str.isspace` of one character.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

/// `str.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.lstrip()`.
pub fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `str.split()`: the words between runs of white space.
pub fn split_words(text: &str) -> Vec<&str> {
    text.split(is_space).filter(|word| !word.is_empty()).collect()
}

/// `str.splitlines(keepends)`: lines ended by any of Python's line breaks.
pub fn splitlines(text: &str, keepends: bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let breaks = matches!(
            c,
            '\n' | '\r' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        );
        if !breaks {
            continue;
        }
        let mut end = i + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|(_, next)| *next == '\n') {
            chars.next();
            end += 1;
        }
        out.push(if keepends { &text[start..end] } else { &text[start..i] });
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// `text[:n]` in characters.
pub fn prefix(text: &str, n: usize) -> &str {
    match text.char_indices().nth(n) {
        Some((i, _)) => &text[..i],
        None => text,
    }
}

/// Bytes decoded as UTF-16 little-endian, what is no text replaced (`decode("utf-16-le", "replace")`).
pub fn utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let mut text = String::from_utf16_lossy(&units);
    if bytes.len() % 2 == 1 {
        text.push('\u{fffd}');
    }
    text
}

/// Bytes decoded as UTF-8 strictly, or the text of Python's UnicodeDecodeError.
pub fn utf8(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|err| {
        let start = err.valid_up_to();
        let (end, reason) = match err.error_len() {
            None => (bytes.len(), "unexpected end of data"),
            Some(n) => {
                let lead = bytes[start];
                let reason = if n == 1 && !(0xC2..=0xF4).contains(&lead) {
                    "invalid start byte"
                } else {
                    "invalid continuation byte"
                };
                (start + n, reason)
            }
        };
        if end - start == 1 {
            format!(
                "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
                bytes[start]
            )
        } else {
            format!(
                "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
                end - 1
            )
        }
    })
}

/// Line ends as a text file opened by Python gives them: "\r\n" and "\r" read as "\n".
pub fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Why reading a text file failed, as Python says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// OSError: the text of the exception.
    Os(String),
    /// UnicodeDecodeError (a ValueError): its text.
    Decode(String),
}

impl ReadError {
    /// The exception's text, as `str(exc)` gives it.
    pub fn text(&self) -> &str {
        match self {
            ReadError::Os(text) | ReadError::Decode(text) => text,
        }
    }

    /// The last line of Python's traceback for it.
    pub fn crash(&self) -> Crash {
        match self {
            ReadError::Os(text) => Crash(format!("{}: {text}", os_error_name(text))),
            ReadError::Decode(text) => Crash(format!("UnicodeDecodeError: {text}")),
        }
    }
}

fn os_error_name(text: &str) -> &'static str {
    if text.starts_with("[Errno 2]") {
        "FileNotFoundError"
    } else if text.starts_with("[Errno 13]") {
        "PermissionError"
    } else if text.starts_with("[Errno 21]") {
        "IsADirectoryError"
    } else {
        "OSError"
    }
}

/// `Path.read_text(encoding=...)`: the file as text, its line ends read as "\n". `sig`: a UTF-8 byte order mark at
/// the start is dropped ("utf-8-sig"); `replace`: bytes that are no UTF-8 read as U+FFFD (errors="replace").
pub fn read_text_as(path: &Path, sig: bool, replace: bool) -> Result<String, ReadError> {
    let bytes = fs::read(path).map_err(|err| ReadError::Os(os_error(&err, path)))?;
    let mut bytes = bytes.as_slice();
    if sig {
        bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    }
    let text = if replace {
        String::from_utf8_lossy(bytes).into_owned()
    } else {
        utf8(bytes).map_err(ReadError::Decode)?.to_string()
    };
    Ok(universal_newlines(&text))
}

/// `Path.read_text(encoding="utf-8")`.
pub fn read_text(path: &Path) -> Result<String, ReadError> {
    read_text_as(path, false, false)
}

/// `Path.write_text(text, encoding="utf-8")`: "\n" written as "\r\n" on Windows.
pub fn write_text(path: &Path, text: &str) -> io::Result<()> {
    fs::write(path, text_file(text))
}

/// The bytes Python writes for `text` in a text file.
pub fn text_file(text: &str) -> Vec<u8> {
    if cfg!(windows) {
        text.replace('\n', "\r\n").into_bytes()
    } else {
        text.as_bytes().to_vec()
    }
}

/// The text of the OSError Python raises for `err` on `path`: `[Errno 2] No such file or directory: 'x'`.
pub fn os_error(err: &io::Error, path: &Path) -> String {
    let (number, text) = match err.kind() {
        io::ErrorKind::NotFound => (2, "No such file or directory".to_string()),
        io::ErrorKind::PermissionDenied => (13, "Permission denied".to_string()),
        io::ErrorKind::IsADirectory if cfg!(windows) => (13, "Permission denied".to_string()),
        io::ErrorKind::IsADirectory => (21, "Is a directory".to_string()),
        io::ErrorKind::AlreadyExists => (17, "File exists".to_string()),
        _ => {
            let text = err.to_string();
            let text = match text.find(" (os error") {
                Some(at) => text[..at].to_string(),
                None => text,
            };
            (err.raw_os_error().unwrap_or(22), text)
        }
    };
    format!("[Errno {number}] {text}: {}", repr(&path.to_string_lossy()))
}

/// A path as `pathlib.Path(text)` writes it: "." parts and doubled or trailing separators gone, and on Windows
/// every separator a backslash.
pub fn path(text: impl AsRef<OsStr>) -> PathBuf {
    let mut out = PathBuf::new();
    for part in Path::new(text.as_ref()).components() {
        if part != Component::CurDir {
            out.push(part.as_os_str());
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// `str(path)`.
pub fn text_of(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `path.name`.
pub fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The entries of a folder whose names `matches` (a pattern of one folder level, as `Path.glob` takes it: on
/// Windows without regard to case), in the order the folder lists them.
pub fn glob(folder: &Path, matches: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            matches(&if cfg!(windows) { name.to_lowercase() } else { name })
        })
        .map(|entry| entry.path())
        .collect()
}

/// The key pathlib sorts paths by: their parts, without regard to case on Windows.
pub fn sort_key(path: &Path) -> Vec<String> {
    path.components()
        .map(|part| {
            let text = part.as_os_str().to_string_lossy().into_owned();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text
            }
        })
        .collect()
}

/// `Path.suffix`: the last dot and what follows it in the name, or nothing.
pub fn suffix(path: &Path) -> String {
    let name = name_of(path);
    match name.rfind('.') {
        Some(at) if at > 0 && at < name.len() - 1 => name[at..].to_string(),
        _ => String::new(),
    }
}

/// `Path.relative_to(base).as_posix()`.
pub fn relative_posix(path: &Path, base: &Path) -> String {
    let rel = path.strip_prefix(base).unwrap_or(path);
    rel.components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Every file under `folder`, as `sorted(p for p in folder.rglob("*") if p.is_file())` lists them.
pub fn files_under(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort_by_cached_key(|path| sort_key(path));
    found
}

/// `shutil.copy2`: the file and its modification time.
pub fn copy2(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    if let Ok(modified) = fs::metadata(from).and_then(|meta| meta.modified()) {
        if let Ok(file) = fs::File::options().write(true).open(to) {
            let _ = file.set_modified(modified);
        }
    }
    Ok(())
}

/// `tempfile.mkdtemp(prefix=..., dir=...)`: a new folder with a name nobody else has, in `dir` or the folder for
/// temporary files.
pub fn mkdtemp(prefix: &str, dir: Option<&Path>) -> io::Result<PathBuf> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let base = dir.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let letters = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..100 {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let mut seed = nanos ^ (u64::from(std::process::id()) << 32) ^ COUNT.fetch_add(1, Ordering::SeqCst) << 7;
        let mut name = String::from(prefix);
        for _ in 0..8 {
            // xorshift: spread the seed over the eight letters
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            name.push(letters[(seed % letters.len() as u64) as usize] as char);
        }
        let folder = base.join(name);
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free name for a temporary folder",
    ))
}

/// `shutil.rmtree(path, ignore_errors=True)`.
pub fn rmtree_quiet(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

/// `time.time()`.
pub fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}
