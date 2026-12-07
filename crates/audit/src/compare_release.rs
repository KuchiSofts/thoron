// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Compare every file of an official release ZIP with an installed or extracted copy.
//!
//! Proves an installation is byte-identical to the published release (no tampering, no injected
//! files). Read-only; never executes anything from the ZIP.
//! ```text
//!     thoron-audit compare-release RELEASE.zip INSTALL_DIR
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use thoron_common::sha256::{self, Sha256};

use crate::py::{join, lower, open, os_error, PyError};
use crate::zip::{Archive, READ_SIZE};

pub const USAGE: &str = "usage: thoron-audit compare-release RELEASE.zip INSTALL_DIR [--strict]";
pub const HELP: &str = "\
Compare every file of an official release ZIP with an installed or extracted copy.

Proves an installation is byte-identical to the published release (no tampering, no injected
files). Read-only; never executes anything from the ZIP.
    thoron-audit compare-release RELEASE.zip INSTALL_DIR [--strict]
--strict exits 1 also when an executable is extra or a file is missing.
";

const EXECUTABLE_EXT: [&str; 12] = [
    ".exe", ".dll", ".sys", ".so", ".node", ".com", ".scr", ".ps1", ".bat", ".cmd", ".vbs", ".js",
];

/// A name as Python holds it: code points, with a lone surrogate for what the system's name does not decode.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Name(Vec<u32>);

impl Name {
    fn of_str(text: &str) -> Name {
        Name(text.chars().map(u32::from).collect())
    }

    #[cfg(windows)]
    fn of_os(name: &OsStr) -> Name {
        use std::os::windows::ffi::OsStrExt;
        let units: Vec<u16> = name.encode_wide().collect();
        Name(
            char::decode_utf16(units.iter().copied())
                .map(|r| r.map_or_else(|e| u32::from(e.unpaired_surrogate()), u32::from))
                .collect(),
        )
    }

    #[cfg(unix)]
    fn of_os(name: &OsStr) -> Name {
        use std::os::unix::ffi::OsStrExt;
        let mut points = Vec::new();
        let mut rest = name.as_bytes();
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    points.extend(text.chars().map(u32::from));
                    break;
                }
                Err(e) => {
                    let (good, bad) = rest.split_at(e.valid_up_to());
                    points.extend(std::str::from_utf8(good).expect("valid").chars().map(u32::from));
                    let len = e.error_len().unwrap_or(bad.len());
                    points.extend(bad[..len].iter().map(|&b| 0xDC00 | u32::from(b)));
                    rest = &bad[len..];
                }
            }
        }
        Name(points)
    }

    /// As printed: a lone surrogate is "?" (stdout's errors="replace").
    fn shown(&self) -> String {
        self.0.iter().map(|&c| char::from_u32(c).unwrap_or('?')).collect()
    }

    fn slash(mut self) -> Name {
        for c in &mut self.0 {
            if *c == u32::from('\\') {
                *c = u32::from('/');
            }
        }
        self
    }
}

/// What the comparison found, file paths relative to the install folder.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    pub identical: Vec<String>,
    pub different: Vec<String>,
    pub missing: Vec<String>,
    pub extra: Vec<String>,
}

/// `os.path.islink`: a symbolic link (a junction is none).
#[cfg(windows)]
fn is_link(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    struct FindData {
        attributes: u32,
        times: [u32; 6],
        size_high: u32,
        size_low: u32,
        reparse_tag: u32,
        reserved: u32,
        name: [u16; 260],
        short_name: [u16; 14],
    }
    extern "system" {
        fn FindFirstFileW(name: *const u16, data: *mut FindData) -> isize;
        fn FindClose(handle: isize) -> i32;
    }
    const REPARSE_POINT: u32 = 0x400;
    const TAG_SYMLINK: u32 = 0xA000_000C;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: FindData is all integers, so zeroed is a valid value.
    let mut data: FindData = unsafe { std::mem::zeroed() };
    // SAFETY: `wide` is NUL-terminated and outlives the call; `data` is a writable WIN32_FIND_DATAW.
    let handle = unsafe { FindFirstFileW(wide.as_ptr(), &mut data) };
    if handle == -1 {
        return false;
    }
    // SAFETY: the handle came from FindFirstFileW and is closed once.
    unsafe {
        FindClose(handle);
    }
    data.attributes & REPARSE_POINT != 0 && data.reparse_tag == TAG_SYMLINK
}

#[cfg(not(windows))]
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// A file found below the install folder: its path there and how Python would name it in an error.
struct Installed {
    full: PathBuf,
    shown: String,
}

/// `os.walk(install_dir)` (top-down, symbolic links to folders not followed, unreadable folders skipped) as
/// paths relative to `install_dir` with "/" separators.
fn walk(install_dir: &str) -> HashMap<Name, Installed> {
    let mut installed = HashMap::new();
    let mut stack: Vec<(PathBuf, String, Vec<Name>)> = vec![(PathBuf::from(install_dir), install_dir.into(), vec![])];
    while let Some((dir, shown, parts)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let (mut dirs, mut files) = (Vec::new(), Vec::new());
        let mut failed = false;
        for entry in entries {
            let Ok(entry) = entry else {
                failed = true;
                break;
            };
            let is_dir = match entry.file_type() {
                Ok(kind) if kind.is_symlink() => fs::metadata(entry.path()).is_ok_and(|m| m.is_dir()),
                Ok(kind) => kind.is_dir(),
                Err(_) => false,
            };
            if is_dir {
                dirs.push(entry.file_name());
            } else {
                files.push(entry.file_name());
            }
        }
        if failed {
            continue;
        }
        for name in files {
            let mut rel = parts.clone();
            rel.push(Name::of_os(&name));
            let key = Name(
                rel.iter()
                    .map(|p| p.0.clone())
                    .collect::<Vec<_>>()
                    .join(&u32::from('/')),
            )
            .slash();
            installed.insert(
                key,
                Installed {
                    full: dir.join(&name),
                    shown: join(&shown, &name.to_string_lossy()),
                },
            );
        }
        for name in dirs.into_iter().rev() {
            let path = dir.join(&name);
            if !is_link(&path) {
                let mut rel = parts.clone();
                rel.push(Name::of_os(&name));
                stack.push((path, join(&shown, &name.to_string_lossy()), rel));
            }
        }
    }
    installed
}

fn sha256_of(read: &mut dyn FnMut() -> Result<Vec<u8>, PyError>) -> Result<String, PyError> {
    let mut hasher = Sha256::new();
    loop {
        let block = read()?;
        if block.is_empty() {
            break;
        }
        hasher.update(&block);
    }
    Ok(sha256::hex(&hasher.finish()))
}

pub fn compare(zip_path: &str, install_dir: &str) -> Result<Comparison, PyError> {
    let mut result = Comparison::default();
    let installed = walk(install_dir);
    let mut archive = Archive::open(Path::new(zip_path), zip_path)?;
    // _zip_entries: one top folder holding everything is left out of the paths
    let members: Vec<_> = archive.members.iter().filter(|m| !m.is_dir()).cloned().collect();
    let names: Vec<String> = members.iter().map(|m| m.filename.replace('\\', "/")).collect();
    let tops: BTreeSet<&str> = names.iter().map(|n| n.split('/').next().unwrap_or("")).collect();
    let strip = tops.len() == 1 && names.iter().all(|n| n.contains('/'));
    let mut entries = BTreeMap::new();
    for (name, member) in names.iter().zip(members) {
        let rel = if strip {
            name.split_once('/').map_or("", |(_, rest)| rest)
        } else {
            name
        };
        entries.insert(rel.to_string(), member);
    }
    for (rel, member) in &entries {
        let Some(local) = installed.get(&Name::of_str(rel)) else {
            result.missing.push(rel.clone());
            continue;
        };
        let mut reader = archive.open_member(member)?;
        let mut file = open(&local.full, &local.shown)?;
        let from_zip = sha256_of(&mut || reader.read(READ_SIZE))?;
        let from_disk = sha256_of(&mut || {
            let mut block = Vec::new();
            (&mut file)
                .take(READ_SIZE as u64)
                .read_to_end(&mut block)
                .map_err(|e| os_error(&e, &local.shown))?;
            Ok(block)
        })?;
        if from_zip == from_disk {
            result.identical.push(rel.clone());
        } else {
            result.different.push(rel.clone());
        }
    }
    let in_zip: BTreeSet<Name> = entries.keys().map(|k| Name::of_str(k)).collect();
    let mut extra: Vec<&Name> = installed.keys().filter(|k| !in_zip.contains(k)).collect();
    extra.sort();
    result.extra = extra.into_iter().map(Name::shown).collect();
    Ok(result)
}

fn run(args: &[String], strict: bool, out: &mut dyn Write) -> Result<i32, PyError> {
    let result = compare(&args[0], &args[1])?;
    let lists = [
        ("identical", &result.identical),
        ("different", &result.different),
        ("missing", &result.missing),
        ("extra", &result.extra),
    ];
    let counts: Vec<String> = lists.iter().map(|(k, v)| format!("{k}: {}", v.len())).collect();
    let _ = writeln!(out, "{}", counts.join(" | "));
    for (key, rels) in &lists[1..] {
        for rel in rels.iter() {
            let _ = writeln!(out, "  {}: {rel}", key.to_uppercase());
        }
    }
    let extra_exec: Vec<&String> = result
        .extra
        .iter()
        .filter(|r| {
            let low = lower(r);
            EXECUTABLE_EXT.iter().any(|ext| low.ends_with(ext))
        })
        .collect();
    for rel in &extra_exec {
        let _ = writeln!(
            out,
            "  WARNING: executable not in the release: {rel} (possible DLL side-loading / injection)"
        );
    }
    let _ = if !result.different.is_empty() {
        writeln!(out, "RESULT: MODIFIED FILES FOUND")
    } else if !result.extra.is_empty() || !result.missing.is_empty() {
        writeln!(
            out,
            "RESULT: release files unmodified, but {} extra and {} missing file(s) - review them before trusting \
             this install",
            result.extra.len(),
            result.missing.len()
        )
    } else {
        writeln!(out, "RESULT: identical to release")
    };
    if !result.different.is_empty() || (strict && (!extra_exec.is_empty() || !result.missing.is_empty())) {
        return Ok(1);
    }
    Ok(0)
}

/// The tool: its arguments (`argv` without the program), output on `out`, errors on `err`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    if argv.len() == 1 && (argv[0] == "-h" || argv[0] == "--help") {
        // not in the Python (it took --help for a file name): the usage line, then its docstring
        let _ = write!(out, "{USAGE}\n\n{HELP}");
        return 0;
    }
    let args: Vec<String> = argv.iter().filter(|a| *a != "--strict").cloned().collect();
    let strict = args.len() != argv.len();
    if args.len() != 2 {
        let _ = writeln!(err, "{USAGE}");
        return 2;
    }
    match run(&args, strict, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}
