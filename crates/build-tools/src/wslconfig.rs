// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Temporarily raise WSL memory/swap for a Linux build, then restore the owner's exact .wslconfig. Works on raw
//! bytes, so comments, line endings and unknown keys are kept, and `restore` puts back the original file byte for
//! byte. It never restarts WSL itself: it only prints the command for the owner to approve.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use regex::bytes::Regex;

use crate::py::{self, Failure, Result};
use thoron_common::pyargs::{Opt, Parser};

pub const DESCRIPTION: &str = "\
Temporarily raise WSL memory/swap for a Linux build, then restore the owner's exact .wslconfig.

Works on raw bytes: comments (any language), line endings and unknown keys are preserved, and
`restore` puts back the original file byte for byte. This tool NEVER restarts WSL itself: applying
a change needs `wsl --shutdown`, which stops every distro (services, Docker), so it only prints the
command for the owner to approve.
    thoron-build wslconfig raise   [--path FILE]
    thoron-build wslconfig restore BACKUP [--path FILE]
    thoron-build wslconfig show    [--path FILE]";

pub const SHUTDOWN_NOTE: &str = "To apply, the owner must approve running:  wsl --shutdown\n\
(this stops every WSL distro, including running services and Docker, for a moment)";

/// The swap file under the build root (THORON_BUILD_ROOT, else the documented default). WSL expects doubled
/// backslashes in Windows paths inside .wslconfig.
pub fn default_swap_file(build_root: Option<&str>) -> String {
    let root = build_root
        .filter(|r| !r.is_empty())
        .unwrap_or("C:\\thoron-build")
        .trim_end_matches(['\\', '/']);
    let mut parts: Vec<&str> = regex::Regex::new(r"[\\/]+").expect("sep").split(root).collect();
    parts.extend(["wsl", "swap.vhdx"]);
    parts.join("\\\\")
}

fn newline(data: &[u8]) -> &'static [u8] {
    if data.windows(2).any(|w| w == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    }
}

/// `bytes.strip()`: ASCII whitespace.
fn strip(data: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c');
    let start = data.iter().position(|c| !ws(c)).unwrap_or(data.len());
    let end = data.iter().rposition(|c| !ws(c)).map_or(start, |e| e + 1);
    &data[start..end.max(start)]
}

fn lstrip(data: &[u8]) -> &[u8] {
    let ws = |c: &u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | b'\x0b' | b'\x0c');
    &data[data.iter().position(|c| !ws(c)).unwrap_or(data.len())..]
}

fn section_bounds(lines: &[Vec<u8>], name: &[u8]) -> Option<(usize, usize)> {
    let mut header = b"[".to_vec();
    header.extend_from_slice(name);
    header.push(b']');
    let start = lines.iter().position(|l| strip(l).to_ascii_lowercase() == header)?;
    let end = (start + 1..lines.len())
        .find(|i| lstrip(&lines[*i]).starts_with(b"["))
        .unwrap_or(lines.len());
    Some((start, end))
}

fn set_keys(data: &[u8], values: &[(String, String)]) -> Vec<u8> {
    let nl: &[u8] = if data.is_empty() { b"\r\n" } else { newline(data) };
    let mut lines: Vec<Vec<u8>> = py::bytes_splitlines(data, true)
        .into_iter()
        .map(<[u8]>::to_vec)
        .collect();
    if let Some(last) = lines.last_mut() {
        if !last.ends_with(b"\n") && !last.ends_with(b"\r") {
            last.extend_from_slice(nl);
        }
    }
    let line_of = |k: &str, v: &str| -> Vec<u8> {
        let mut line = format!("{k}={v}").into_bytes();
        line.extend_from_slice(nl);
        line
    };
    let Some((start, end)) = section_bounds(&lines, b"wsl2") else {
        let mut header = b"[wsl2]".to_vec();
        header.extend_from_slice(nl);
        let mut out = vec![header];
        out.extend(values.iter().map(|(k, v)| line_of(k, v)));
        if !lines.is_empty() {
            out.push(nl.to_vec());
        }
        out.extend(lines);
        return out.concat();
    };
    let mut missing: Vec<(String, String)> = values.to_vec();
    let key_re = Regex::new(r"(?-u)^[ \t\n\r\x0b\x0c]*([A-Za-z]+)[ \t\n\r\x0b\x0c]*=").expect("key");
    for line in lines.iter_mut().take(end).skip(start + 1) {
        let Some(m) = key_re.captures(line) else { continue };
        let found = String::from_utf8_lossy(&m[1]).to_lowercase();
        let Some(at) = missing.iter().position(|(k, _)| k.to_lowercase() == found) else {
            continue;
        };
        let (key, value) = missing.remove(at);
        let body = line.len() - line.iter().rev().take_while(|c| **c == b'\r' || **c == b'\n').count();
        let ending = if body < line.len() {
            line[body..].to_vec()
        } else {
            nl.to_vec()
        };
        let mut new = format!("{key}={value}").into_bytes();
        new.extend_from_slice(&ending);
        *line = new;
    }
    let insert: Vec<Vec<u8>> = missing.iter().map(|(k, v)| line_of(k, v)).collect();
    let mut out: Vec<Vec<u8>> = lines[..start + 1].to_vec();
    out.extend(insert);
    out.extend_from_slice(&lines[start + 1..]);
    out.concat()
}

fn parent_of(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

fn backup_pattern(path: &Path) -> regex::Regex {
    let name = regex::escape(&py::name_of(path));
    regex::Regex::new(&format!(r"^{name}\.thoron-backup-\d{{8}}T\d{{6}}(\.absent)?$")).expect("backup")
}

fn is_backup_of(path: &Path, backup: &Path) -> bool {
    py::same_path(&py::resolve(&parent_of(backup)), &py::resolve(&parent_of(path)))
        && backup_pattern(path).is_match(&py::name_of(backup))
}

fn backups(path: &Path) -> Vec<PathBuf> {
    let folder = parent_of(path);
    let prefix = format!("{}.thoron-backup-", py::name_of(path));
    let mut found: Vec<PathBuf> = fs::read_dir(&folder)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| py::name_matches(&e.file_name().to_string_lossy(), &prefix, ""))
                .map(|e| path.with_file_name(e.file_name()))
                .filter(|p| is_backup_of(path, p))
                .collect()
        })
        .unwrap_or_default();
    found.sort_by(|a, b| py::path_order(a, b));
    found
}

fn with_name(path: &Path, name: &str) -> PathBuf {
    path.with_file_name(name)
}

/// The settings to raise and what they become.
pub struct Limits<'a> {
    pub memory: &'a str,
    pub swap: &'a str,
    pub swap_file: Option<String>,
    pub extra: Vec<(String, String)>,
}

impl Default for Limits<'_> {
    fn default() -> Self {
        Limits {
            memory: "48GB",
            swap: "32GB",
            swap_file: Some(default_swap_file(std::env::var("THORON_BUILD_ROOT").ok().as_deref())),
            extra: Vec::new(),
        }
    }
}

/// Backs up `path` (byte for byte, never overwriting a backup) and raises the WSL limits. Refused while an earlier
/// Thoron backup exists: a second raise would back up raised values.
pub fn raise_limits(path: &Path, limits: &Limits) -> Result<PathBuf> {
    if let Some(first) = backups(path).first() {
        return Err(Failure::new(
            "FileExistsError",
            format!(
                "a Thoron backup already exists ({}); restore it first",
                py::name_of(first)
            ),
        ));
    }
    let (y, mo, d, h, mi, s) = py::civil(py::now_seconds());
    let stamp = format!("{y:04}{mo:02}{d:02}T{h:02}{mi:02}{s:02}");
    let name = py::name_of(path);
    let (original, backup) = if path.exists() {
        let original = py::read_bytes(path)?;
        let backup = with_name(path, &format!("{name}.thoron-backup-{stamp}"));
        // exclusive: never overwrite an existing backup
        let mut file = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&backup)
            .map_err(|e| py::os_error(&e, &backup))?;
        file.write_all(&original).map_err(|e| py::os_error(&e, &backup))?;
        drop(file);
        if py::read_bytes(&backup)? != original {
            return Err(Failure::new(
                "OSError",
                format!("backup verification failed: {}", py::show(&backup)),
            ));
        }
        (original, backup)
    } else {
        let backup = with_name(path, &format!("{name}.thoron-backup-{stamp}.absent"));
        fs::File::options()
            .write(true)
            .create_new(true)
            .open(&backup)
            .map_err(|e| py::os_error(&e, &backup))?;
        (Vec::new(), backup)
    };
    let mut values = vec![
        ("memory".to_string(), limits.memory.to_string()),
        ("swap".to_string(), limits.swap.to_string()),
    ];
    if let Some(swap_file) = limits.swap_file.as_ref().filter(|s| !s.is_empty()) {
        values.push(("swapFile".into(), swap_file.clone()));
    }
    // e.g. autoMemoryReclaim=dropCache (returns WSL file cache to Windows)
    for (k, v) in &limits.extra {
        match values.iter_mut().find(|(key, _)| key == k) {
            Some(pair) => pair.1 = v.clone(),
            None => values.push((k.clone(), v.clone())),
        }
    }
    py::write_bytes(path, &set_keys(&original, &values))?;
    Ok(backup)
}

/// Puts back the bytes saved by raise_limits. Only a Thoron backup of this very file is accepted.
pub fn restore(path: &Path, backup: &Path) -> Result<()> {
    if !is_backup_of(path, backup) || !backup.is_file() {
        return Err(Failure::new(
            "ValueError",
            format!(
                "{} is not a Thoron backup of {} (expected {}.thoron-backup-<stamp> in the same folder)",
                py::show(backup),
                py::show(path),
                py::name_of(path)
            ),
        ));
    }
    if py::name_of(backup).ends_with(".absent") {
        match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(py::os_error(&e, path)),
            _ => {}
        }
    } else {
        let original = py::read_bytes(backup)?;
        py::write_bytes(path, &original)?;
        if py::read_bytes(path)? != original {
            return Err(Failure::new(
                "OSError",
                format!(
                    "restore verification failed: {} (backup kept at {})",
                    py::show(path),
                    py::show(backup)
                ),
            ));
        }
    }
    fs::remove_file(backup).map_err(|e| py::os_error(&e, backup))
}

/// The keys of the [wsl2] section and their values, in order.
pub fn current_limits(path: &Path) -> Result<Vec<(String, String)>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let data = py::read_bytes(path)?;
    let lines = py::bytes_splitlines(&data, false);
    let with_ends: Vec<Vec<u8>> = lines.iter().map(|l| [*l, b"\n"].concat()).collect();
    let Some((start, end)) = section_bounds(&with_ends, b"wsl2") else {
        return Ok(Vec::new());
    };
    let re =
        Regex::new(r"(?-u)^[ \t\n\r\x0b\x0c]*([A-Za-z]+)[ \t\n\r\x0b\x0c]*=[ \t\n\r\x0b\x0c]*(.*?)[ \t\n\r\x0b\x0c]*$")
            .expect("limit");
    let mut result: Vec<(String, String)> = Vec::new();
    for line in &lines[start + 1..end] {
        if let Some(m) = re.captures(line) {
            let key = String::from_utf8_lossy(&m[1]).into_owned();
            let value = String::from_utf8_lossy(&m[2]).into_owned();
            match result.iter_mut().find(|(k, _)| *k == key) {
                Some(pair) => pair.1 = value,
                None => result.push((key, value)),
            }
        }
    }
    Ok(result)
}

fn home() -> PathBuf {
    if cfg!(windows) {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile);
        }
        let drive = std::env::var_os("HOMEDRIVE").unwrap_or_default();
        let mut home = PathBuf::from(drive);
        home.push(std::env::var_os("HOMEPATH").unwrap_or_default());
        return home;
    }
    PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/".into()))
}

pub fn main(prog: &str, argv: &[String]) -> u8 {
    let p = Parser::new(
        prog,
        DESCRIPTION,
        vec![
            Opt::positional("command").choices(&["raise", "restore", "show"]),
            Opt::positional("backup").nargs(thoron_common::pyargs::Nargs::Optional),
            Opt::value("--path"),
        ],
    );
    let a = match p.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.print() as u8,
    };
    let path = match a.get("--path") {
        Some(given) => PathBuf::from(py::path_str(given)),
        None => PathBuf::from(py::path_str(&home().join(".wslconfig").to_string_lossy())),
    };
    let run = || -> Result<u8> {
        match a.get("command").unwrap_or("") {
            "show" => println!("{}", py::dict_repr(&current_limits(&path)?)),
            "raise" => {
                let backup = raise_limits(&path, &Limits::default())?;
                println!(
                    "raised: {}\nbackup of the original: {}\n{SHUTDOWN_NOTE}",
                    py::dict_repr(&current_limits(&path)?),
                    py::show(&backup)
                );
            }
            _ => {
                let Some(backup) = a.get("backup").filter(|b| !b.is_empty()) else {
                    eprintln!("restore needs the backup path printed by 'raise'");
                    return Ok(2);
                };
                restore(&path, &PathBuf::from(py::path_str(backup)))?;
                println!(
                    "restored original: {}\n{SHUTDOWN_NOTE}",
                    py::dict_repr(&current_limits(&path)?)
                );
            }
        }
        Ok(0)
    };
    match run() {
        Ok(code) => code,
        Err(failure) => crate::crash(&failure),
    }
}
