// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The browser binary a measurement ran, by its SHA-256 (ROADMAP Q.16). Every report a release is held against
//! (the sandbox evidence, the network report, the two update checks, the soak, the benchmark) names it as
//! `binary_sha256`, and `thoron-release release prepare` and `follow-up record` take a report only when it is the
//! hash of the build's own binary: a build that was made again under the same number is another binary.
//!
//! The main browser binary is, on Windows, `chrome.dll` in the version folder beside the started `thoron.exe`
//! (or beside the program itself, in a build's out folder or when the program in the version folder was started);
//! on Linux the started program itself, its links followed.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;

/// The name of the field a JSON report holds the hash in, and the head of the line a text report holds it on.
pub const FIELD: &str = "binary_sha256";
/// The main browser binary of a Windows build.
pub const WINDOWS_BINARY: &str = "chrome.dll";

fn is_version(name: &str) -> bool {
    static VERSION: OnceLock<Regex> = OnceLock::new();
    VERSION
        .get_or_init(|| Regex::new(r"^\d+\.\d+\.\d+\.\d+$").expect("a valid pattern"))
        .is_match(name)
}

/// The main browser binary of the program `started`, on Windows (`windows`) or Linux; None when it is not there.
/// `version` names the version folder when it is known (after an update two of them may sit beside the program);
/// without it the one version folder beside the program that holds the binary is taken, and none when there are
/// several.
pub fn browser_binary(started: &Path, windows: bool, version: Option<&str>) -> Option<PathBuf> {
    if !windows {
        let program = std::fs::canonicalize(started).unwrap_or_else(|_| started.to_path_buf());
        return program.is_file().then_some(program);
    }
    let folder = match started.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    };
    if let Some(version) = version.filter(|v| !v.is_empty()) {
        let named = folder.join(version).join(WINDOWS_BINARY);
        if named.is_file() {
            return Some(named);
        }
    }
    let beside = folder.join(WINDOWS_BINARY);
    if beside.is_file() {
        return Some(beside);
    }
    if version.is_some_and(|v| !v.is_empty()) {
        // the version that ran is known and its folder holds no binary: another folder's is not it
        return None;
    }
    let mut found: Vec<PathBuf> = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| is_version(&entry.file_name().to_string_lossy()))
        .map(|entry| entry.path().join(WINDOWS_BINARY))
        .filter(|binary| binary.is_file())
        .collect();
    (found.len() == 1).then(|| found.remove(0))
}

/// The SHA-256 of the bytes, as 64 digits of lower-case hex.
pub fn bytes_sha256(data: &[u8]) -> String {
    thoron_common::sha256::hex(&thoron_common::sha256::digest(data))
}

/// The SHA-256 of a file, as 64 digits of lower-case hex; empty when it cannot be read.
pub fn file_sha256(path: &Path) -> String {
    thoron_common::sha256::file(path)
        .map(|digest| thoron_common::sha256::hex(&digest))
        .unwrap_or_default()
}

/// `binary_sha256` of the program `started` on the given system: the hash of its main browser binary, empty when
/// that is not there or cannot be read. A measurement never fails over it: the release gate refuses a report
/// without it.
pub fn binary_sha256_on(started: &Path, windows: bool, version: Option<&str>) -> String {
    browser_binary(started, windows, version)
        .map(|binary| file_sha256(&binary))
        .unwrap_or_default()
}

/// `binary_sha256` of the program `started` on this system.
pub fn binary_sha256(started: &Path, version: Option<&str>) -> String {
    binary_sha256_on(started, cfg!(windows), version)
}

/// `binary_sha256` of the browser a Linux .deb installs (`/opt/kuchisofts/thoron/thoron`, the stripped program
/// the package ships, which is what runs once it is installed); empty when the package cannot be read or holds
/// no such program.
pub fn deb_binary_sha256(deb: &Path) -> String {
    let program = thoron_release::elf_check::PROGRAM;
    thoron_release::elf_check::deb_files(deb)
        .ok()
        .and_then(|files| files.into_iter().find(|(name, _)| name == program))
        .map(|(_, data)| bytes_sha256(&data))
        .unwrap_or_default()
}

/// The line a text report holds the hash on: `binary_sha256: <hex>`, or `binary_sha256: unknown`.
pub fn line(hash: &str) -> String {
    format!("{FIELD}: {}", if hash.is_empty() { "unknown" } else { hash })
}
