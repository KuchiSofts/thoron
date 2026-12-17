// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-docs hidden`: check a list of files for invisible characters in their content and in their names.

use std::fs;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use thoron_common::paths::display;

use crate::check::{hidden_in_text, hidden_kind};

/// The path as a message shows it: with `/` and with every invisible or control character written as `<U+XXXX>`.
fn show_path(path: &str) -> String {
    let mut shown = String::new();
    for c in path.chars() {
        if hidden_kind(c).is_some() || c.is_control() {
            shown.push_str(&format!("<U+{:04X}>", c as u32));
        } else if c == '\\' {
            shown.push('/');
        } else {
            shown.push(c);
        }
    }
    shown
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
    File(PathBuf),
}

/// Find `path` below `root`, looking at one part at a time and never following a link.
fn find(root: &Path, path: &str) -> io::Result<Found> {
    let mut components = Path::new(path).components().peekable();
    let mut current = root.to_path_buf();
    while let Some(component) = components.next() {
        let Component::Normal(part) = component else {
            return Ok(Found::Gone);
        };
        current.push(part);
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
            return Ok(if metadata.is_dir() {
                Found::Folder
            } else {
                Found::File(current)
            });
        }
    }
    Ok(Found::Gone)
}

/// The paths of a list file: NUL-separated when it holds a NUL byte, otherwise one per line.
fn paths_from(list: &Path) -> io::Result<Vec<String>> {
    let data = fs::read(list).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", display(list))))?;
    let text = String::from_utf8(data)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{}: not UTF-8 text", display(list))))?;
    let entries: Vec<&str> = if text.contains('\0') {
        text.split('\0').collect()
    } else {
        text.split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect()
    };
    Ok(entries
        .into_iter()
        .filter(|entry| !entry.is_empty())
        .map(str::to_string)
        .collect())
}

/// Check each path of the list under `root`; print the problems and the count, and return the exit status.
pub fn run(root: &Path, list: &Path, allow_binary: bool, must_exist: bool, out: &mut dyn Write) -> io::Result<u8> {
    let mut problems = Vec::new();
    let mut read = 0usize;
    let mut not_text = 0usize;
    for path in paths_from(list)? {
        let shown = show_path(&path);
        if outside_repository(&path) {
            problems.push(format!("{shown}: not a path inside the repository"));
            continue;
        }
        for c in path.chars() {
            if let Some(kind) = hidden_kind(c) {
                problems.push(format!(
                    "{shown}: invisible character U+{:04X} ({kind}) in the file name",
                    c as u32
                ));
            } else if c.is_control() {
                problems.push(format!(
                    "{shown}: control character U+{:04X} in the file name",
                    c as u32
                ));
            }
        }
        let full = match find(root, &path) {
            Ok(Found::Gone) => {
                if must_exist {
                    problems.push(format!("{shown}: no such file"));
                }
                continue;
            }
            Ok(Found::Folder) => continue,
            Ok(Found::Link) => {
                problems.push(format!(
                    "{shown}: a link, or a link on the way to it: it is not followed"
                ));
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
        let text = match std::str::from_utf8(&data) {
            Ok(text) => text,
            Err(e) => {
                not_text += 1;
                if allow_binary {
                    continue;
                }
                let line = 1 + data[..e.valid_up_to()].iter().filter(|&&b| b == b'\n').count();
                problems.push(format!(
                    "{shown}:{line}: not UTF-8 text: it cannot be read for invisible characters"
                ));
                continue;
            }
        };
        problems.extend(hidden_in_text(&shown, text));
    }
    for problem in &problems {
        writeln!(out, "{problem}")?;
    }
    writeln!(
        out,
        "hidden: {read} file(s) read, {not_text} not text, {} problem(s)",
        problems.len()
    )?;
    Ok(u8::from(!problems.is_empty()))
}
