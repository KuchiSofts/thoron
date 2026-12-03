// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The fixtures of tools/qa/about_updater_states_check.py (every state of the About page's update line, ROADMAP
//! P3.9) that other checks use: the test key and where the updater looks, the lines the About page shows while it
//! updates, versions counted up, and a package's entry in a manifest.
//!
//! Two of its fixtures are not here yet: `signed()` (a manifest and its signature) is tools/update/manifest.py's
//! build and sign, with Ed25519, which are ported with the release tools; `certificate()` (a key and a self-signed
//! certificate for github.com) needs ECDSA and X.509, which come with the TLS work.

use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};
use thoron_common::sha256;

use crate::error::{Error, Result};
use crate::py;

/// The private half of the update test key (32 bytes), published in the repository: only a test build trusts it.
pub fn test_key() -> [u8; 32] {
    sha256::digest(b"thoron-update test vectors: a key for tests only, never a release key")
}

/// Where the updater looks: github.com/<GH_REPO>/releases.
pub const GH_REPO: &str = "KuchiSofts/thoron";

/// The variant of the test build.
pub const VARIANT: &str = "win-x64-avx2";

/// The Thoron version the manifests name.
pub const THORON_VERSION: &str = "0.1.1";

/// `CHECKING`: the update line while the updater looks ("checking", any case).
pub fn checking() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Python's re.I also takes the two Turkish i's for "i"
    RE.get_or_init(|| Regex::new("(?i)check[i\u{130}\u{131}]ng").expect("a valid pattern"))
}

/// `UPDATING`: the update line while the package comes, with its percentage.
pub fn updating() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    // Python's \s also takes the separators \x1c to \x1f
    RE.get_or_init(|| Regex::new(r"(\d{1,3})[\s\x1c-\x1f]*%").expect("a valid pattern"))
}

/// `RELAUNCH`: the update line once the update waits for a relaunch.
pub fn relaunch() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("(?i)relaunch").expect("a valid pattern"))
}

/// `bump(version, by)`: the version with its last (fourth) part counted up by `by`.
pub fn bump(version: &str, by: i64) -> Result<String> {
    let parts: Vec<&str> = version.split('.').collect();
    let last = parts
        .get(3)
        .ok_or_else(|| Error::Index("list index out of range".into()))?;
    let n = py::int(last).ok_or_else(|| {
        Error::Value(format!(
            "invalid literal for int() with base 10: {}",
            thoron_common::python::repr(last)
        ))
    })?;
    Ok(format!("{}.{}", parts[..3].join("."), n + by))
}

/// `mf.file_entry(path, url)`: the entry of a package on disk: where it will be downloaded from, its size and its
/// SHA-256.
pub fn file_entry(path: &Path, url: &str) -> Result<Value> {
    let size = std::fs::metadata(path)?.len();
    let digest = sha256::file(path)?;
    Ok(json!({"url": url, "size": size, "sha256": sha256::hex(&digest)}))
}

/// `entry(path, tag)`: the package's entry, downloaded from the release `tag` on github.com.
pub fn entry(path: &Path, tag: &str) -> Result<Value> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    file_entry(
        path,
        &format!("https://github.com/{GH_REPO}/releases/download/{tag}/{name}"),
    )
}
