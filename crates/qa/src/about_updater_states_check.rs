// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The fixtures of `thoron-qa-mail about-updater-states-check` (every state of the About page's update line, ROADMAP
//! P3.9) that other checks use: the test key and where the updater looks, the lines the About page shows while it
//! updates, versions counted up, a package's entry in a manifest, a manifest signed (`signed`, with
//! thoron-update-manifest) and a certificate for github.com made for the run (`certificate`, with thoron-common's
//! TLS). The check itself is in thoron-qa-mail.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};
use thoron_common::sha256;
use thoron_common::tls::{self, Certificate, Name};
use thoron_update_manifest as mf;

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

/// A JSON value of serde_json as the manifest library holds it.
pub fn manifest_value(value: &Value) -> thoron_common::pyjson::Value {
    use thoron_common::pyjson::Value as M;
    match value {
        Value::Null => M::Null,
        Value::Bool(b) => M::Bool(*b),
        Value::Number(n) if n.is_f64() => M::Float(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => M::Int(n.to_string()),
        Value::String(s) => M::from(s.as_str()),
        Value::Array(items) => M::List(items.iter().map(manifest_value).collect()),
        Value::Object(map) => M::map(map.iter().map(|(k, v)| (k.as_str(), manifest_value(v)))),
    }
}

/// An error of the manifest library as the checks catch it (its ManifestError and SignatureError are no
/// OSError, RuntimeError or KeyError: nothing a check catches stops them).
pub fn manifest_error(e: mf::Error) -> Error {
    match e {
        mf::Error::Os(text) => Error::Os(text),
        other => Error::Value(other.to_string()),
    }
}

/// `signed(version, packages, min_updater=None, key=TEST_KEY, thoron_version=THORON_VERSION)`: a manifest
/// published a minute ago and its signature with `key`. `min_updater` is the oldest updater that may apply it
/// (the version itself when not given: then an older copy needs its own installer).
pub fn signed(
    version: &str,
    packages: &Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
) -> Result<(Vec<u8>, Vec<u8>)> {
    signed_packages(version, manifest_value(packages), min_updater, key, thoron_version)
}

/// As [`signed`], with the packages already in the manifest library's JSON (as its `file_entry` gives them).
pub fn signed_packages(
    version: &str,
    packages: thoron_common::pyjson::Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let now = py::time().floor() as i64;
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).map_err(manifest_error)?;
    let min_updater = min_updater.filter(|m| !m.is_empty()).unwrap_or(version);
    let new = mf::NewManifest {
        channel: "stable".into(),
        version: version.into(),
        thoron_version: thoron_version.into(),
        critical: false.into(),
        min_updater_version: min_updater.into(),
        packages,
        published: now - 60,
        valid_days: mf::DEFAULT_VALID_DAYS,
        previous: None,
    };
    let raw = mf::build(&new, &hosts).map_err(manifest_error)?;
    let signature = mf::sign(&raw, key, &mf::public_key_of(key), &hosts, now).map_err(manifest_error)?;
    Ok((raw, signature))
}

/// What [`certificate`] made: the key and certificate files, the SPKI hash the browser is told to trust, and the
/// certificate itself (for a TLS server of this process).
pub struct ServerCertificate {
    pub key_file: PathBuf,
    pub cert_file: PathBuf,
    /// base64 of the SHA-256 of the public key (`--ignore-certificate-errors-spki-list`).
    pub spki: String,
    pub certificate: Certificate,
}

/// `certificate(folder)`: a key and a self-signed certificate for github.com, made now (valid from a day ago to
/// two days on), written as `server.key` and `server.crt` in `folder`; and its SPKI hash.
pub fn certificate(folder: &Path) -> Result<ServerCertificate> {
    let now = tls::now();
    let certificate = Certificate::self_signed(
        "github.com",
        &[Name::Dns("github.com".into())],
        now - 86400,
        now + 2 * 86400,
    )?;
    let (key_file, cert_file) = (folder.join("server.key"), folder.join("server.crt"));
    std::fs::write(&key_file, certificate.private_key_pem())?;
    std::fs::write(&cert_file, certificate.pem())?;
    let spki = certificate.spki_pin();
    Ok(ServerCertificate {
        key_file,
        cert_file,
        spki,
        certificate,
    })
}
