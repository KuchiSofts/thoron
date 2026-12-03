// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Repository binary policy (ROADMAP L.6).
//!
//! The repository carries no prebuilt executables, libraries, packages or archives unless
//! `tools/audit/binary_allowlist.txt` records the file's SHA-256, licence and source. Proprietary
//! blobs that may not be redistributed (the Widevine CDM, Flash Player) are never allowed, listed or
//! not. Binaries are recognised by their content, so a renamed executable is still caught. Only
//! tracked files are checked; build output is ignored.
//!
//! Allowlist format, one file per line, tab-separated:  `<sha256>  <path>  <licence>  <source>`
//! ```text
//!     thoron-audit binary-policy [--root .] [--allowlist tools/audit/binary_allowlist.txt]
//! ```
//! --root defaults to the git repository of the current folder (the current folder outside one).
//! Exit status 1 on any problem.

use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use crate::py::list;
use thoron_common::sha256;

use crate::argparse::{Arg, Namespace, Parser};
use crate::help::{BINARY_POLICY_HELP, BINARY_POLICY_USAGE};
use crate::py::{decode_utf8, open, os_error, path_str, splitlines, strip, PyError};
use crate::pyre::Re;

const HEAD_BYTES: usize = 512;
static SHA256_RE: LazyLock<Re> = LazyLock::new(|| Re::anchored(r"^[0-9a-f]{64}$"));
const MAGIC: [(&[u8], &str); 16] = [
    (b"\x7fELF", "ELF binary"),
    (b"\xcf\xfa\xed\xfe", "Mach-O binary"),
    (b"\xce\xfa\xed\xfe", "Mach-O binary"),
    (b"\xfe\xed\xfa\xcf", "Mach-O binary"),
    (b"\xfe\xed\xfa\xce", "Mach-O binary"),
    (b"\xca\xfe\xba\xbe", "Mach-O universal binary or Java class"),
    (b"\x00asm", "WebAssembly module"),
    (b"Cr24", "CRX package"),
    (b"!<arch>\n", "ar archive"),
    (b"PK\x03\x04", "zip archive"),
    (b"7z\xbc\xaf\x27\x1c", "7z archive"),
    (b"Rar!\x1a\x07", "rar archive"),
    (b"\x1f\x8b\x08", "gzip archive"),
    (b"\xfd7zXZ\x00", "xz archive"),
    (b"\x28\xb5\x2f\xfd", "zstd archive"),
    (b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", "OLE file (MSI or similar)"),
];
static FORBIDDEN: LazyLock<[(Re, &str); 2]> = LazyLock::new(|| {
    [
        (
            Re::new(r"(?i)(^|/)(lib)?widevinecdm[^/]*\.(dll|so|dylib|lib|sig)$"),
            "Widevine CDM, Google proprietary software that may not be redistributed",
        ),
        (
            Re::new(r"(?i)(^|/)[^/]*flashplayer[^/]*\.(dll|so|dylib|exe)$"),
            "Adobe Flash Player, proprietary and end-of-life since 2020",
        ),
    ]
});

/// The kind of binary the first bytes of a file reveal, or None for text, images and the like.
pub fn classify(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"MZ") {
        // a DOS/PE header is full of zero bytes; text that starts with "MZ" is not
        return head[..head.len().min(HEAD_BYTES)]
            .contains(&0)
            .then_some("PE executable");
    }
    // rb"^BZh[1-9]1AY&SY"
    if head.len() >= 10 && head.starts_with(b"BZh") && (b'1'..=b'9').contains(&head[3]) && &head[4..10] == b"1AY&SY" {
        return Some("bzip2 archive");
    }
    MAGIC
        .iter()
        .find(|(magic, _)| head.starts_with(magic))
        .map(|(_, kind)| *kind)
}

pub fn forbidden_reason(path: &str) -> Option<&'static str> {
    FORBIDDEN
        .iter()
        .find(|(rx, _)| rx.search_str(path))
        .map(|(_, reason)| *reason)
}

/// One allowlist entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub sha256: String,
    pub license: String,
    pub source: String,
}

/// The allowlist by path.
pub type Allowlist = BTreeMap<String, Entry>;

pub fn load_allowlist(text: &str) -> Result<Allowlist, PyError> {
    let mut allow = Allowlist::new();
    for (number, line) in splitlines(text).into_iter().enumerate() {
        let number = number + 1;
        if strip(line).is_empty() || line.trim_start_matches(crate::py::is_space).starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').map(strip).collect();
        if fields.len() != 4 || fields.iter().any(|f| f.is_empty()) {
            return Err(PyError::value(format!(
                "allowlist line {number}: expected 4 tab-separated fields (sha256, path, licence, source)"
            )));
        }
        let (sha, path, licence, source) = (fields[0], fields[1], fields[2], fields[3]);
        if !SHA256_RE.search_str(sha) {
            return Err(PyError::value(format!(
                "allowlist line {number}: '{sha}' is not a lower-case SHA-256"
            )));
        }
        allow.insert(
            path.to_string(),
            Entry {
                sha256: sha.to_string(),
                license: licence.to_string(),
                source: source.to_string(),
            },
        );
    }
    Ok(allow)
}

/// A tracked file: its path as Python holds it (shown with "?" for bytes that are not UTF-8, which then never
/// equals an allowlist path) and where it is.
pub struct Tracked {
    pub rel: String,
    pub exact: bool,
    pub full: PathBuf,
}

/// The path git gave, decoded as `surrogateescape` decodes it: undecodable bytes kept one by one.
fn tracked(root: &Path, raw: &[u8]) -> Tracked {
    let mut rel = String::new();
    let mut exact = true;
    #[cfg(windows)]
    let mut wide: Vec<u16> = Vec::new();
    let mut rest = raw;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                rel.push_str(text);
                #[cfg(windows)]
                wide.extend(text.encode_utf16());
                break;
            }
            Err(e) => {
                let (good, bad) = rest.split_at(e.valid_up_to());
                let good = std::str::from_utf8(good).expect("valid");
                rel.push_str(good);
                #[cfg(windows)]
                wide.extend(good.encode_utf16());
                let len = e.error_len().unwrap_or(bad.len());
                for &b in &bad[..len] {
                    rel.push('?');
                    #[cfg(windows)]
                    wide.push(0xDC00 | u16::from(b));
                    #[cfg(not(windows))]
                    let _ = b;
                }
                exact = false;
                rest = &bad[len..];
            }
        }
    }
    #[cfg(unix)]
    let full = {
        use std::os::unix::ffi::OsStrExt;
        root.join(std::ffi::OsStr::from_bytes(raw))
    };
    #[cfg(windows)]
    let full = {
        use std::os::windows::ffi::OsStringExt;
        root.join(std::ffi::OsString::from_wide(&wide))
    };
    #[cfg(not(any(unix, windows)))]
    let full = root.join(&rel);
    Tracked { rel, exact, full }
}

pub fn tracked_files(root: &str) -> Result<Vec<Tracked>, PyError> {
    let root_str = path_str(root);
    let output = Command::new("git").args(["-C", &root_str, "ls-files", "-z"]).output();
    let output = match output {
        Ok(output) if output.status.success() => output,
        Ok(output) => {
            let args: Vec<String> = ["git", "-C", &root_str, "ls-files", "-z"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            return Err(PyError::new(
                "subprocess.CalledProcessError",
                format!(
                    "Command '{}' returned non-zero exit status {}.",
                    list(&args),
                    output.status.code().unwrap_or(-1)
                ),
            ));
        }
        Err(_) => {
            return Err(if cfg!(windows) {
                PyError::new(
                    "FileNotFoundError",
                    "[WinError 2] The system cannot find the file specified",
                )
            } else {
                PyError::new("FileNotFoundError", "[Errno 2] No such file or directory: 'git'")
            })
        }
    };
    Ok(output
        .stdout
        .split(|&b| b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| tracked(Path::new(&root_str), p))
        .collect())
}

fn read_head(path: &Path, name: &str) -> Result<Vec<u8>, PyError> {
    let mut head = Vec::new();
    open(path, name)?
        .take(HEAD_BYTES as u64)
        .read_to_end(&mut head)
        .map_err(|e| os_error(&e, name))?;
    Ok(head)
}

pub fn check(root: &str, allowlist: &Allowlist) -> Result<Vec<String>, PyError> {
    let mut problems = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for file in tracked_files(root)? {
        let rel = &file.rel;
        if !std::fs::metadata(&file.full).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let name = path_str(&format!("{root}/{rel}"));
        if let Some(reason) = forbidden_reason(rel) {
            if file.exact {
                seen.insert(rel.clone());
            }
            problems.push(format!("{rel}: {reason}; never allowed in the repository"));
            continue;
        }
        let Some(kind) = classify(&read_head(&file.full, &name)?) else {
            continue;
        };
        let entry = if file.exact { allowlist.get(rel) } else { None };
        let Some(entry) = entry else {
            problems.push(format!(
                "{rel}: prebuilt {kind} with no binary allowlist entry (licence and source)"
            ));
            continue;
        };
        seen.insert(rel.clone());
        // open() first, as Python does, so a file it may not read fails the same way
        drop(open(&file.full, &name)?);
        let digest = sha256::hex(&sha256::file(&file.full).map_err(|e| os_error(&e, &name))?);
        if digest != entry.sha256 {
            problems.push(format!(
                "{rel}: changed since it was allowlisted (sha256 now {}...)",
                &digest[..16]
            ));
        }
    }
    for rel in allowlist.keys() {
        if !seen.contains(rel) {
            problems.push(format!(
                "{rel}: allowlisted but not a tracked binary; remove the allowlist entry"
            ));
        }
    }
    Ok(problems)
}

/// The repository of the current folder, or the current folder outside one.
fn default_root() -> String {
    Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim_end_matches(['\n', '\r']).to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| ".".to_string())
}

pub(crate) fn parser() -> Parser {
    Parser {
        prog: "thoron-audit binary-policy",
        usage: BINARY_POLICY_USAGE,
        help: BINARY_POLICY_HELP,
        args: vec![
            Arg::help(),
            Arg::value(&["--root"], "root"),
            Arg::value(&["--allowlist"], "allowlist"),
        ],
    }
}

fn run(args: &Namespace, out: &mut dyn Write) -> Result<i32, PyError> {
    let root = args.text("root").map_or_else(default_root, String::from);
    let allowlist_path = match args.text("allowlist") {
        Some(path) => path.to_string(),
        None => format!("{root}/tools/audit/binary_allowlist.txt"),
    };
    let name = path_str(&allowlist_path);
    let path = Path::new(&allowlist_path);
    let text = if std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        let mut data = Vec::new();
        open(path, &name)?
            .read_to_end(&mut data)
            .map_err(|e| os_error(&e, &name))?;
        decode_utf8(&data)?.to_string()
    } else {
        String::new()
    };
    let allowlist = load_allowlist(&text)?;
    let problems = check(&root, &allowlist)?;
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = if problems.is_empty() {
        writeln!(out, "binary policy: OK ({} allowlisted binaries)", allowlist.len())
    } else {
        writeln!(out, "binary policy: {} problem(s)", problems.len())
    };
    Ok(if problems.is_empty() { 0 } else { 1 })
}

/// The tool: its arguments (`argv` without the program), output on `out`, errors on `err`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let args = match parser().read(argv, out, err) {
        Ok(args) => args,
        Err(code) => return code,
    };
    match run(&args, out) {
        Ok(code) => code,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            1
        }
    }
}
