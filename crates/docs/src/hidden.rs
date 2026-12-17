// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-docs hidden`: check a list of files for invisible characters in their content and in their names.

use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use thoron_common::paths::display;

use crate::check::{hidden_here, hidden_kind};

/// git reads this many bytes to tell text from binary: a NUL byte among them makes the file binary.
const BINARY_PROBE: usize = 8000;
/// The kinds of file `--allow-binary` lets through as binary, by their extension: pictures, fonts, archives and
/// the like, which a review shows as binary anyway. Any other file with a NUL byte is a problem: a NUL byte, or
/// text saved as UTF-16, would otherwise hide a whole text file from the check and from its reader.
const BINARY_KINDS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "avif", "icns", "woff", "woff2", "ttf", "otf", "zip", "gz",
    "xz", "zst", "br", "7z", "pdf", "wasm", "mp4", "webm", "mp3", "ogg", "wav",
];

/// Whether `--allow-binary` lets this file through: its extension names a binary kind.
fn binary_kind(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => BINARY_KINDS.contains(&ext.to_ascii_lowercase().as_str()),
        _ => false,
    }
}

/// The text of a file that starts with a UTF-16 byte order mark (little or big endian), decoded; `None` for
/// any other file. Such a file is text a program reads, though it is full of NUL bytes.
fn utf16_text(data: &[u8]) -> Option<String> {
    let little = match data {
        [0xff, 0xfe, ..] => true,
        [0xfe, 0xff, ..] => false,
        _ => return None,
    };
    let units = data[2..].chunks(2).map(|pair| match (pair, little) {
        ([a, b], true) => u16::from_le_bytes([*a, *b]),
        ([a, b], false) => u16::from_be_bytes([*a, *b]),
        _ => 0xfffd,
    });
    Some(char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect())
}

/// The path as a message shows it: with `/` on Windows, invisible or control characters as `<U+XXXX>`, and
/// stopped after 200 shown characters.
fn show_path(path: &str) -> String {
    let total = path.chars().count();
    let mut shown = String::new();
    let mut shown_len = 0usize;
    let mut used = 0usize;
    for c in path.chars() {
        if shown_len >= 200 {
            break;
        }
        if hidden_kind(c).is_some() || c.is_control() {
            let piece = format!("<U+{:04X}>", c as u32);
            shown_len += piece.len();
            shown.push_str(&piece);
        } else if cfg!(windows) && c == '\\' {
            shown.push('/');
            shown_len += 1;
        } else {
            shown.push(c);
            shown_len += 1;
        }
        used += 1;
    }
    if used < total {
        shown.push_str(&format!(" ... ({} more characters)", total - used));
    }
    shown
}

/// The one line for the invisible or control characters of a file name, or `None` when it has none.
fn name_problem(shown: &str, path: &str) -> Option<String> {
    let mut listed = Vec::new();
    let mut more = 0usize;
    for c in path.chars() {
        let kind = match hidden_kind(c) {
            Some(kind) => Some(kind),
            None if c.is_control() => Some("a control character"),
            None => None,
        };
        let Some(kind) = kind else {
            continue;
        };
        if listed.len() < 20 {
            listed.push(format!("U+{:04X} ({kind})", c as u32));
        } else {
            more += 1;
        }
    }
    if listed.is_empty() {
        return None;
    }
    let mut line = format!(
        "{shown}: invisible or control characters in the file name: {}",
        listed.join(", ")
    );
    if more != 0 {
        line.push_str(&format!(", and {more} more"));
    }
    Some(line)
}

/// The first `at_most` invisible or control characters of a text, with their lines, and how many more.
fn content_problems(shown: &str, text: &str, at_most: usize) -> (Vec<String>, usize) {
    let mut problems = Vec::new();
    let mut more = 0usize;
    let mut line = 1;
    let mut before = '\0';
    for (i, c) in text.char_indices() {
        let hidden = hidden_here(i, c, before);
        before = c;
        if c == '\n' {
            line += 1;
            continue;
        }
        let control = c.is_control() && c != '\t' && !(c == '\r' && text[i + c.len_utf8()..].starts_with('\n'));
        if hidden.is_none() && !control {
            continue;
        }
        // Past the cap a character is only counted: a file of nothing but such characters costs no more.
        if problems.len() >= at_most {
            more += 1;
        } else if let Some(kind) = hidden {
            problems.push(format!(
                "{shown}:{line}: invisible character U+{:04X} ({kind}): a reader does not see it",
                c as u32
            ));
        } else {
            problems.push(format!(
                "{shown}:{line}: control character U+{:04X}: a reader does not see it",
                c as u32
            ));
        }
    }
    (problems, more)
}

/// Whether a listed path could name something outside the root.
fn outside_repository(path: &str) -> bool {
    path.starts_with('/')
        || path.starts_with('\\')
        || path.as_bytes().get(1) == Some(&b':')
        || path.split(['/', '\\']).any(|part| part == "..")
        || Path::new(path).is_absolute()
}

/// What a listed path is, found without following a link at any step.
enum Found {
    Gone,
    Folder,
    Link,
    Special,
    NotPlain,
    File(PathBuf),
}

/// Whether a path part is a plain name on this system, not a special or alternate name.
fn plain(part: &OsStr) -> bool {
    let mut components = Path::new(part).components();
    let one_name = matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none();
    one_name && plain_here(part)
}

/// The names Windows reads as another file than the one named.
#[cfg(windows)]
fn plain_here(part: &OsStr) -> bool {
    let Some(text) = part.to_str() else {
        return false;
    };
    if text.contains(':') || text.ends_with('.') || text.ends_with(' ') {
        return false;
    }
    let stem = text.split('.').next().unwrap_or_default().trim_end_matches(' ');
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"]
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
    {
        return false;
    }
    let mut chars = stem.chars();
    let prefix: String = chars.by_ref().take(3).map(|c| c.to_ascii_lowercase()).collect();
    let device = (prefix == "com" || prefix == "lpt")
        && matches!(chars.next(), Some('0'..='9' | '\u{00b9}' | '\u{00b2}' | '\u{00b3}'))
        && chars.next().is_none();
    !device
}

#[cfg(not(windows))]
fn plain_here(_part: &OsStr) -> bool {
    true
}

/// Find `path` below `root`, looking at one part at a time and never following a link.
fn find(root: &Path, path: &str) -> io::Result<Found> {
    let mut components = Path::new(path).components().peekable();
    let mut current = root.to_path_buf();
    while let Some(component) = components.next() {
        let Component::Normal(part) = component else {
            return Ok(Found::NotPlain);
        };
        if !plain(part) {
            return Ok(Found::NotPlain);
        }
        let before = current.clone();
        current.push(part);
        if current.parent() != Some(before.as_path()) {
            return Ok(Found::NotPlain);
        }
        let metadata = match fs::symlink_metadata(&current) {
            Ok(metadata) => metadata,
            Err(e) if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => {
                return Ok(Found::Gone);
            }
            Err(e) => return Err(e),
        };
        if metadata.file_type().is_symlink() {
            return Ok(Found::Link);
        }
        let last = components.peek().is_none();
        if !last && !metadata.is_dir() {
            return Ok(Found::Gone);
        }
        if last {
            if metadata.is_dir() {
                return Ok(Found::Folder);
            }
            if !metadata.is_file() {
                return Ok(Found::Special);
            }
            return Ok(Found::File(current));
        }
    }
    Ok(Found::Gone)
}

/// The paths of a list file: NUL-separated when it holds a NUL byte, otherwise one per line.
fn paths_from(list: &Path) -> io::Result<Vec<Vec<u8>>> {
    let data = fs::read(list).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", display(list))))?;
    let entries: Vec<&[u8]> = if data.contains(&0) {
        data.split(|&b| b == 0).collect()
    } else {
        data.split(|&b| b == b'\n')
            .map(|line| {
                if line.last() == Some(&b'\r') {
                    &line[..line.len() - 1]
                } else {
                    line
                }
            })
            .collect()
    };
    Ok(entries
        .into_iter()
        .filter(|entry| !entry.is_empty())
        .map(|entry| entry.to_vec())
        .collect())
}

/// Check each path of the list under `root`; print the problems and the count, and return the exit status.
pub fn run(root: &Path, list: &Path, allow_binary: bool, allow_missing: bool, out: &mut dyn Write) -> io::Result<u8> {
    let mut problems = Vec::new();
    let mut skipped = Vec::new();
    let mut read = 0usize;
    let mut not_text = 0usize;
    let mut not_read = 0usize;
    let is_folder = fs::metadata(root).is_ok_and(|metadata| metadata.is_dir());
    if !is_folder {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{}: not a folder", display(root)),
        ));
    }
    for entry in paths_from(list)? {
        let path = match String::from_utf8(entry) {
            Ok(path) => path,
            Err(e) => {
                let lossy = String::from_utf8_lossy(e.as_bytes());
                problems.push(format!(
                    "{}: a file name that is not UTF-8: it is not read",
                    show_path(lossy.as_ref())
                ));
                continue;
            }
        };
        let shown = show_path(&path);
        if outside_repository(&path) {
            problems.push(format!("{shown}: not a path inside the repository"));
            continue;
        }
        if let Some(problem) = name_problem(&shown, &path) {
            problems.push(problem);
        }
        let full = match find(root, &path) {
            Ok(Found::Gone) => {
                if allow_missing {
                    not_read += 1;
                    skipped.push(format!("not read: {shown}: no such file"));
                } else {
                    problems.push(format!("{shown}: no such file"));
                }
                continue;
            }
            Ok(Found::Folder) => {
                not_read += 1;
                skipped.push(format!("not read: {shown}: a folder"));
                continue;
            }
            Ok(Found::Link) => {
                problems.push(format!(
                    "{shown}: a link, or a link on the way to it: it is not followed"
                ));
                continue;
            }
            Ok(Found::Special) => {
                problems.push(format!("{shown}: not a regular file: it is not read"));
                continue;
            }
            Ok(Found::NotPlain) => {
                problems.push(format!("{shown}: not a plain path inside the repository"));
                continue;
            }
            Ok(Found::File(full)) => full,
            Err(e) => {
                problems.push(format!("{shown}: cannot be read: {e}"));
                continue;
            }
        };
        let data = match fs::read(&full) {
            Ok(data) => data,
            Err(e) => {
                problems.push(format!("{shown}: cannot be read: {e}"));
                continue;
            }
        };
        read += 1;
        if let Some(text) = utf16_text(&data) {
            let (found, more) = content_problems(&shown, &text, 20);
            problems.extend(found);
            if more != 0 {
                problems.push(format!(
                    "{shown}: {more} more invisible or control characters, not listed"
                ));
            }
            continue;
        }
        let binary = data[..data.len().min(BINARY_PROBE)].contains(&0);
        if binary {
            not_text += 1;
            if allow_binary && binary_kind(&shown) {
                skipped.push(format!("not text: {shown}"));
            } else {
                problems.push(format!(
                    "{shown}: a binary file (a NUL byte in its first 8000 bytes): \
                     it cannot be read for invisible characters"
                ));
            }
            continue;
        }
        match std::str::from_utf8(&data) {
            Ok(text) => {
                let (found, more) = content_problems(&shown, text, 20);
                problems.extend(found);
                if more != 0 {
                    problems.push(format!(
                        "{shown}: {more} more invisible or control characters, not listed"
                    ));
                }
            }
            Err(e) => {
                not_text += 1;
                let line = 1 + data[..e.valid_up_to()].iter().filter(|&&b| b == b'\n').count();
                problems.push(format!(
                    "{shown}:{line}: not UTF-8 text: it cannot be read for invisible characters"
                ));
                let lossy = String::from_utf8_lossy(&data);
                let (found, more) = content_problems(&shown, lossy.as_ref(), 20);
                problems.extend(found);
                if more != 0 {
                    problems.push(format!(
                        "{shown}: {more} more invisible or control characters, not listed"
                    ));
                }
            }
        }
    }
    for problem in &problems {
        writeln!(out, "problem: {problem}")?;
    }
    for line in &skipped {
        writeln!(out, "{line}")?;
    }
    writeln!(
        out,
        "hidden: {read} file(s) read, {not_text} not text, {not_read} not read, {} problem(s)",
        problems.len()
    )?;
    Ok(u8::from(!problems.is_empty()))
}
