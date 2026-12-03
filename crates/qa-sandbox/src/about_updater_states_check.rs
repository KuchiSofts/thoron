// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The fixture of tools/qa/about_updater_states_check.py that the Sandbox checks use and thoron-qa does not have
//! yet: `signed()`, a manifest and its signature, made with tools/update/manifest.py's build and sign (here the
//! Rust ones of thoron-update-manifest). The other fixtures (the test key, versions counted up, a package's entry)
//! are thoron-qa's `about_updater_states_check`.

use thoron_qa::error::{Error, Result};
use thoron_qa::py;
use thoron_update_manifest::json::Value;
use thoron_update_manifest::{self as mf, Hosts, NewManifest};

/// `signed(version, packages, min_updater=..., key=..., thoron_version=...)`: a manifest of the stable channel
/// published a minute ago, and its signature with `key`. `min_updater` is the oldest updater that may apply it
/// (the version itself when not given or empty: then an older copy needs its own installer). The Python
/// defaults are `None`, thoron-qa's `test_key()` and `THORON_VERSION`.
pub fn signed(
    version: &str,
    packages: Value,
    min_updater: Option<&str>,
    key: &[u8; 32],
    thoron_version: &str,
) -> Result<(Vec<u8>, Vec<u8>)> {
    let now = py::time() as i64;
    let hosts = Hosts::new(mf::DEFAULT_HOSTS).map_err(manifest_error)?;
    let min_updater = min_updater.filter(|m| !m.is_empty()).unwrap_or(version);
    let new = NewManifest {
        channel: Value::from("stable"),
        version: Value::from(version),
        thoron_version: Value::from(thoron_version),
        critical: Value::from(false),
        min_updater_version: Value::from(min_updater),
        packages,
        published: now - 60,
        valid_days: mf::DEFAULT_VALID_DAYS,
        previous: None,
    };
    let raw = mf::build(&new, &hosts).map_err(manifest_error)?;
    let signature = mf::sign(&raw, key, &mf::public_key_of(key), &hosts, now).map_err(manifest_error)?;
    Ok((raw, signature))
}

/// The manifest's ManifestError, SignatureError or ValueError, as the ValueError family the checks catch.
fn manifest_error(e: mf::Error) -> Error {
    Error::Value(e.to_string())
}
