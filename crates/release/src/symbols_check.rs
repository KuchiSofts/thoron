// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Scans release symbol files (.pdb, .dwp, .debug, .sym) for build-machine paths and forbidden strings before
//! publication (ROADMAP Q.5, docs/qa/CRASH_TRIAGE.md section 8).

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Opt, Parser};

const DOC: &str = "\
Scans release symbol files (.pdb, .dwp, .debug, .sym) for build-machine paths and user names before
publication (ROADMAP Q.5, docs/qa/CRASH_TRIAGE.md section 8).

Checks every symbol file in --folder as raw bytes (ASCII and UTF-16LE):
  - Windows user profile paths (Users\\<name>\\)
  - Non-C: Windows drive paths (<drive>:\\...)
  - Unix home paths (home/<name>, Users/<name>)
  - Any explicit --forbid strings (case-insensitive, ASCII and UTF-16LE; not echoed in output)

Exit codes:
  0  every symbol file is clean
  1  one or more private paths found, or no symbol files in --folder
  2  usage or folder error
";

const CHUNK_SIZE: usize = 1024 * 1024;
const OVERLAP: usize = 1024;
const MAX_HITS_PER_FILE: usize = 5;

const GENERIC_USERS: &[&str] = &[
    "user",
    "users",
    "runner",
    "builder",
    "public",
    "default",
    "default user",
    "all users",
    "admin",
    "administrator",
    "ci",
    "guest",
    "shared",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub file: String,
    pub offset: u64,
    pub category: String,
    pub encoding: &'static str,
}

impl Finding {
    pub fn format(&self) -> String {
        format!(
            "{}: {} ({}, offset 0x{:x})",
            self.file, self.category, self.encoding, self.offset
        )
    }
}

fn is_metadata_file(name: &str) -> bool {
    name == "SHA256SUMS" || name == "SHA256SUMS.minisig" || (name.starts_with("BUILDINFO-") && name.ends_with(".json"))
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)?
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else if path.is_file() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_metadata_file(name) {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn is_path_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b' ')
}

fn is_sep(b: u8) -> bool {
    b == b'\\' || b == b'/'
}

fn is_generic_user(segment: &[u8]) -> bool {
    let lower: String = segment.iter().map(|b| b.to_ascii_lowercase() as char).collect();
    let trimmed = lower.trim();
    trimmed.is_empty() || GENERIC_USERS.contains(&trimmed)
}

fn ascii_eq_ignore_case(hay: &[u8], needle_lower: &[u8]) -> bool {
    hay.len() == needle_lower.len()
        && hay
            .iter()
            .zip(needle_lower.iter())
            .all(|(h, n)| h.to_ascii_lowercase() == *n)
}

struct ScanSink<'a> {
    file: &'a str,
    forbid_lower: &'a [Vec<u8>],
    seen: HashSet<(u64, String)>,
    findings: Vec<Finding>,
}

impl<'a> ScanSink<'a> {
    fn is_full(&self) -> bool {
        self.findings.len() >= MAX_HITS_PER_FILE
    }

    fn record(&mut self, offset: u64, encoding: &'static str, category: String) {
        if self.is_full() {
            return;
        }
        if self.seen.insert((offset, category.clone())) {
            self.findings.push(Finding {
                file: self.file.to_string(),
                offset,
                category,
                encoding,
            });
        }
    }
}

/// Scans an ASCII-normalized slice (either raw bytes with `step = 1`, or even/odd UTF-16LE code units with
/// `step = 2` where every second byte was verified to be 0x00).
fn scan_stream(bytes: &[u8], base_offset: u64, step: usize, encoding: &'static str, sink: &mut ScanSink<'_>) {
    let n = bytes.len();
    for i in 0..n {
        if sink.is_full() {
            return;
        }
        let offset = base_offset + (i * step) as u64;
        // 1. Explicit forbidden tokens (case-insensitive, never echoed verbatim).
        for (idx, token) in sink.forbid_lower.iter().enumerate() {
            if !token.is_empty() && i + token.len() <= n && ascii_eq_ignore_case(&bytes[i..i + token.len()], token) {
                sink.record(offset, encoding, format!("matches forbidden token #{}", idx + 1));
            }
        }
        // 2. Windows user profile path: users\<name>\ or users/<name>/
        if i + 7 <= n && ascii_eq_ignore_case(&bytes[i..i + 5], b"users") && is_sep(bytes[i + 5]) {
            let preceded_ok = i == 0 || is_sep(bytes[i - 1]) || !bytes[i - 1].is_ascii_alphanumeric();
            if preceded_ok {
                let mut end = i + 6;
                while end < n && is_path_char(bytes[end]) && end - (i + 6) < 64 {
                    end += 1;
                }
                if end > i + 6 && end < n && is_sep(bytes[end]) && !is_generic_user(&bytes[i + 6..end]) {
                    let is_unix_mac = i > 0 && bytes[i - 1] == b'/' && bytes[i + 5] == b'/';
                    let cat = if is_unix_mac {
                        "Unix home path (Users/<name>)"
                    } else {
                        "Windows user profile path (Users\\<name>\\)"
                    };
                    sink.record(offset, encoding, cat.to_string());
                }
            }
        }
        // 3. Unix home directory path.
        if i + 7 <= n && bytes[i] == b'/' && ascii_eq_ignore_case(&bytes[i + 1..i + 5], b"home") && bytes[i + 5] == b'/'
        {
            let preceded_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if preceded_ok {
                let mut end = i + 6;
                while end < n && is_path_char(bytes[end]) && end - (i + 6) < 64 {
                    end += 1;
                }
                if end > i + 6 && end < n && bytes[end] == b'/' && !is_generic_user(&bytes[i + 6..end]) {
                    sink.record(offset, encoding, "Unix home path (home/<name>)".to_string());
                }
            }
        }
        // 4. Non-C: Windows drive path with at least two path segments: [D-Z]:\<seg1>\<seg2>
        let b = bytes[i].to_ascii_lowercase();
        if (b'd'..=b'z').contains(&b) && i + 5 < n && bytes[i + 1] == b':' && is_sep(bytes[i + 2]) {
            let preceded_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            if preceded_ok {
                let sep = bytes[i + 2];
                let mut p = i + 3;
                let seg1_start = p;
                while p < n && is_path_char(bytes[p]) && p - seg1_start < 64 {
                    p += 1;
                }
                if p > seg1_start && p < n && bytes[p] == sep {
                    p += 1;
                    let seg2_start = p;
                    while p < n && is_path_char(bytes[p]) && p - seg2_start < 64 {
                        p += 1;
                    }
                    if p > seg2_start && (p == n || bytes[p] == sep || !bytes[p].is_ascii_alphanumeric()) {
                        let drive = (b as char).to_ascii_uppercase();
                        sink.record(offset, encoding, format!("non-C: Windows drive path ({drive}:\\...)"));
                    }
                }
            }
        }
    }
}

/// Scans UTF-16LE runs (ASCII characters interleaved with 0x00 high bytes) at both even and odd alignments.
fn scan_utf16le(buf: &[u8], base_offset: u64, sink: &mut ScanSink<'_>) {
    for align in 0..2 {
        let mut run = Vec::new();
        let mut run_start = align;
        let mut i = align;
        while i + 1 < buf.len() {
            if sink.is_full() {
                return;
            }
            let lo = buf[i];
            let hi = buf[i + 1];
            if hi == 0 && (0x20..=0x7e).contains(&lo) {
                if run.is_empty() {
                    run_start = i;
                }
                run.push(lo);
            } else if !run.is_empty() {
                if run.len() >= 4 {
                    scan_stream(&run, base_offset + run_start as u64, 2, "UTF-16LE", sink);
                }
                run.clear();
            }
            i += 2;
        }
        if run.len() >= 4 {
            scan_stream(&run, base_offset + run_start as u64, 2, "UTF-16LE", sink);
        }
    }
}

/// Scans one file in streaming chunks, returning up to MAX_HITS_PER_FILE distinct findings.
pub fn scan_file(path: &Path, label: &str, forbid: &[String]) -> io::Result<Vec<Finding>> {
    let forbid_lower: Vec<Vec<u8>> = forbid
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| s.as_bytes().iter().map(u8::to_ascii_lowercase).collect())
        .collect();
    let mut file = File::open(path)?;
    let mut buf = Vec::with_capacity(CHUNK_SIZE + OVERLAP);
    let mut read_buf = vec![0u8; CHUNK_SIZE];
    let mut base_offset: u64 = 0;
    let mut sink = ScanSink {
        file: label,
        forbid_lower: &forbid_lower,
        seen: HashSet::new(),
        findings: Vec::new(),
    };

    loop {
        let n = file.read(&mut read_buf)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&read_buf[..n]);
        scan_stream(&buf, base_offset, 1, "ASCII", &mut sink);
        scan_utf16le(&buf, base_offset, &mut sink);
        if sink.is_full() {
            break;
        }
        if buf.len() > OVERLAP {
            let keep_from = buf.len() - OVERLAP;
            buf.drain(..keep_from);
            base_offset += keep_from as u64;
        }
    }
    Ok(sink.findings)
}

/// Scans every symbol file under `folder`. Returns `(findings, scanned_count)`.
pub fn check_folder(folder: &Path, forbid: &[String]) -> Result<(Vec<Finding>, usize), String> {
    if !folder.is_dir() {
        return Err(format!("{}: not a folder", folder.display()));
    }
    let mut files = Vec::new();
    collect_files(folder, folder, &mut files).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut all = Vec::new();
    for (rel, path) in &files {
        let found = scan_file(path, rel, forbid).map_err(|e| format!("{rel}: {e}"))?;
        all.extend(found);
    }
    Ok((all, files.len()))
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let parser = Parser::new(
        "thoron-release symbols-check",
        DOC,
        vec![
            Opt::value("--folder")
                .required()
                .help("the kept symbols folder (for example <dist>-symbols/<variant>)"),
            Opt::append("--forbid").help(
                "extra private string to reject (for example the build root or user name); may be given more than once",
            ),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(stop) => return stop.write(out, err),
    };
    let folder = PathBuf::from(a.get("--folder").unwrap_or_default());
    let forbid: Vec<String> = a.list("--forbid").to_vec();
    let (findings, count) = match check_folder(&folder, &forbid) {
        Ok(found) => found,
        Err(msg) => {
            let _ = writeln!(err, "symbols check: {msg}");
            return 2;
        }
    };
    if count == 0 {
        let _ = writeln!(err, "symbols check: no symbol files in {}", folder.display());
        let _ = writeln!(out, "symbols check: 0 symbol file(s), 1 problem(s)");
        return 1;
    }
    for finding in &findings {
        let _ = writeln!(err, "symbols check: {}", finding.format());
    }
    let verdict = if findings.is_empty() {
        "OK".to_string()
    } else {
        format!("{} problem(s)", findings.len())
    };
    let _ = writeln!(out, "symbols check: {count} symbol file(s), {verdict}");
    if findings.is_empty() {
        0
    } else {
        1
    }
}
