// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks of this crate take from Python's standard library and thoron-qa does not have: `os.path`'s
//! normpath and normcase, `str.casefold`, `base64.b64decode` as it reads by default, `zipfile`'s `extractall`,
//! `subprocess.list2cmdline`, file times, and a list of texts printed as Python prints it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thoron_qa::error::{Error, Result};

use thoron_release::zip::ZipError;

/// `repr()` of a list of texts: `['a', 'b']`.
pub fn list(items: &[String]) -> String {
    thoron_common::python::list(items)
}

/// `os.path.normpath` of Windows (`\` and `/` both separators) or of POSIX, by `windows`.
pub fn normpath_for(path: &str, windows: bool) -> String {
    if windows {
        let text = path.replace('/', "\\");
        let (drive, rest) = split_drive(&text);
        let (root, rest) = match rest.strip_prefix('\\') {
            Some(after) => ("\\", after.trim_start_matches('\\')),
            None => ("", rest),
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in rest.split('\\') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|p| *p != "..") {
                        parts.pop();
                    } else if root.is_empty() {
                        parts.push("..");
                    }
                }
                other => parts.push(other),
            }
        }
        let joined = format!("{drive}{root}{}", parts.join("\\"));
        if joined.is_empty() {
            ".".into()
        } else {
            joined
        }
    } else {
        if path.is_empty() {
            return ".".into();
        }
        let initial = if path.starts_with("//") && !path.starts_with("///") {
            "//"
        } else if path.starts_with('/') {
            "/"
        } else {
            ""
        };
        let mut parts: Vec<&str> = Vec::new();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.last().is_some_and(|p| *p != "..") {
                        parts.pop();
                    } else if initial.is_empty() {
                        parts.push("..");
                    }
                }
                other => parts.push(other),
            }
        }
        let joined = format!("{initial}{}", parts.join("/"));
        if joined.is_empty() {
            ".".into()
        } else {
            joined
        }
    }
}

/// `ntpath.splitdrive`: a drive letter with its colon, or a UNC share, and the rest.
fn split_drive(text: &str) -> (&str, &str) {
    let b = text.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        return text.split_at(2);
    }
    if let Some(rest) = text.strip_prefix("\\\\") {
        if let Some(server_end) = rest.find('\\') {
            let after = &rest[server_end + 1..];
            let share_end = after.find('\\').unwrap_or(after.len());
            return text.split_at(2 + server_end + 1 + share_end);
        }
    }
    ("", text)
}

/// `os.path.normpath` of this system.
pub fn normpath(path: &str) -> String {
    normpath_for(path, cfg!(windows))
}

/// `os.path.normcase` of this system: on Windows small letters and `\`, elsewhere as it is.
pub fn normcase(path: &str) -> String {
    if cfg!(windows) {
        path.replace('/', "\\").to_lowercase()
    } else {
        path.to_string()
    }
}

/// `str.casefold()`: small letters, with the few letters that fold to more than one.
pub fn casefold(text: &str) -> String {
    text.to_lowercase().replace('ß', "ss")
}

/// `base64.b64decode(text)` as it reads by default: what is not of the alphabet is passed over, a complete pad
/// ends the data, and a length the alphabet cannot give is a ValueError (binascii.Error).
pub fn b64decode(text: &str) -> std::result::Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let (mut quad, mut left, mut pads) = (0u8, 0u32, 0u8);
    let mut decoded = 0usize;
    for c in text.bytes() {
        if c == b'=' {
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    return Ok(out);
                }
            }
            continue;
        }
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        } as u32;
        pads = 0;
        match quad {
            0 => {
                quad = 1;
                left = v;
            }
            1 => {
                quad = 2;
                out.push(((left << 2) | (v >> 4)) as u8);
                left = v & 0x0f;
            }
            2 => {
                quad = 3;
                out.push(((left << 4) | (v >> 2)) as u8);
                left = v & 0x03;
            }
            _ => {
                quad = 0;
                out.push(((left << 6) | v) as u8);
                left = 0;
            }
        }
        decoded += 1;
    }
    match quad {
        0 => Ok(out),
        1 => Err(format!(
            "Invalid base64-encoded string: number of data characters ({}) cannot be 1 more than a multiple of 4",
            (decoded - 1) / 4 * 4 + 1
        )),
        _ => Err("Incorrect padding".into()),
    }
}

/// `zipfile`'s name for a member as `extract` writes it on this system: no drive, no `.`, `..` or empty parts,
/// and on Windows the characters Windows refuses as `_` and no trailing dots or spaces.
fn member_path(name: &str) -> String {
    let sep = std::path::MAIN_SEPARATOR;
    let mut text = name.replace('/', &sep.to_string());
    if cfg!(windows) {
        text = split_drive(&text).1.to_string();
    }
    let parts: Vec<&str> = text.split(sep).filter(|p| !matches!(*p, "" | "." | "..")).collect();
    let mut text = parts.join(&sep.to_string());
    if cfg!(windows) {
        text = text
            .chars()
            .map(|c| if ":<>|\"?*".contains(c) { '_' } else { c })
            .collect();
        let parts: Vec<&str> = text
            .split(sep)
            .map(|p| p.trim_end_matches([' ', '.']))
            .filter(|p| !p.is_empty())
            .collect();
        text = parts.join(&sep.to_string());
    }
    text
}

fn zip_error(e: ZipError) -> Error {
    match e {
        ZipError::Os(text) => Error::Os(text),
        ZipError::Eof => Error::Os("EOFError".into()),
        other => Error::Value(other.to_string()),
    }
}

/// `zipfile.ZipFile(archive).extractall(place)`: every member inside `place`, whatever its name says.
pub fn extractall(archive: &Path, place: &Path) -> Result<()> {
    let mut reader = thoron_release::zip::open(archive).map_err(zip_error)?;
    let infos = reader.infos.clone();
    for info in &infos {
        let arcname = member_path(&info.filename);
        if arcname.is_empty() && !info.is_dir() {
            return Err(Error::Value("Empty filename.".into()));
        }
        let target = PathBuf::from(normpath(&place.join(&arcname).to_string_lossy()));
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                fs::create_dir_all(parent)?;
            }
        }
        if info.is_dir() {
            if !target.is_dir() {
                fs::create_dir(&target)?;
            }
            continue;
        }
        let mut file = fs::File::create(&target)?;
        let mut failed: Option<io::Error> = None;
        reader
            .stream(info, None, &mut |piece| {
                if failed.is_none() {
                    if let Err(e) = file.write_all(piece) {
                        failed = Some(e);
                    }
                }
            })
            .map_err(zip_error)?;
        if let Some(e) = failed {
            return Err(e.into());
        }
    }
    Ok(())
}

/// `subprocess.list2cmdline`: a command line as Windows programs read it.
pub fn list2cmdline(args: &[String]) -> String {
    let mut out = String::new();
    for arg in args {
        if !out.is_empty() {
            out.push(' ');
        }
        let quote = arg.is_empty() || arg.contains([' ', '\t']);
        if quote {
            out.push('"');
        }
        let mut slashes = 0;
        for c in arg.chars() {
            match c {
                '\\' => slashes += 1,
                '"' => {
                    out.push_str(&"\\".repeat(slashes * 2));
                    slashes = 0;
                    out.push_str("\\\"");
                }
                _ => {
                    out.push_str(&"\\".repeat(slashes));
                    slashes = 0;
                    out.push(c);
                }
            }
        }
        out.push_str(&"\\".repeat(slashes));
        if quote {
            out.push_str(&"\\".repeat(slashes));
            out.push('"');
        }
    }
    out
}

/// Seconds since 1970 as a time of a file.
pub fn time_of(seconds: f64) -> SystemTime {
    if seconds >= 0.0 {
        UNIX_EPOCH + Duration::from_secs_f64(seconds)
    } else {
        UNIX_EPOCH - Duration::from_secs_f64(-seconds)
    }
}

/// `os.utime(path, (seconds, seconds))`.
pub fn utime(path: &Path, seconds: f64) -> io::Result<()> {
    let at = time_of(seconds);
    let times = fs::FileTimes::new().set_accessed(at).set_modified(at);
    if path.is_dir() {
        set_dir_times(path, times)
    } else {
        fs::OpenOptions::new().write(true).open(path)?.set_times(times)
    }
}

#[cfg(windows)]
fn set_dir_times(path: &Path, times: fs::FileTimes) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?
        .set_times(times)
}

#[cfg(not(windows))]
fn set_dir_times(path: &Path, times: fs::FileTimes) -> io::Result<()> {
    fs::File::open(path)?.set_times(times)
}

/// `time.time()`.
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// A file's time of its last write, in seconds since 1970.
pub fn mtime(meta: &fs::Metadata) -> f64 {
    match meta.modified() {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_secs_f64(),
            Err(e) => -e.duration().as_secs_f64(),
        },
        Err(_) => 0.0,
    }
}

/// The names in a folder, sorted (`sorted(os.listdir(folder))`).
pub fn listdir(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// The names in a folder in the order the system lists them (`[p.name for p in folder.iterdir()]`).
pub fn iterdir(folder: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(folder)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    Ok(names)
}

/// Every file below `folder` (not the folders), sorted by its path (`sorted(folder.rglob("*"))` of files).
pub fn rglob_files(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                out.push(path);
            }
        }
    }
    // pathlib orders paths by their parts, without telling upper and lower case apart on Windows
    out.sort_by_key(|p| {
        p.components()
            .map(|c| normcase(&c.as_os_str().to_string_lossy()))
            .collect::<Vec<_>>()
    });
    Ok(out)
}

/// Every file and folder below `folder` (`folder.rglob("*")`), sorted.
pub fn rglob_any(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_dir() {
                stack.push(path.clone());
            }
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// `path.relative_to(root).as_posix()`.
pub fn posix(path: &Path, root: &Path) -> String {
    thoron_release::elf_check::relative(path, root)
}

/// `type(e).__name__`: the class of an exception without its module ("JSONDecodeError", "URLError"), as an
/// f-string prints it where a traceback would print `json.decoder.JSONDecodeError`.
pub fn type_name(e: &Error) -> &'static str {
    let kind = e.kind();
    kind.rsplit('.').next().unwrap_or(kind)
}
