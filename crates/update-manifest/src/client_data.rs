// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The release the browser's update tests serve through a fake network (ROADMAP R.7): update_client_test_data.h,
//! which update_client_unittest.cc reads. A signed manifest whose packages are small enough to download in a test
//! (an "installer" of 2048 bytes, a delta of 512 and a portable package of 1024), the same release signed by a
//! second key, and the key statement by which the test key introduces that second key. Nothing in it is random:
//! Ed25519 signs without chance, and every byte of the packages comes from a fixed formula, so it was byte for
//! byte the header the Python script make_client_test_data.py made; since then its comment names this command
//! instead of that script, which is gone.
//!
//! The header is no file of the repository: it is a new file in an overlay patch, so `--check` reads it from there.
//!
//! TEST KEYS ONLY: the two keys of the test vectors (vectors.rs), whose private halves are the SHA-256 of a phrase.

use crate::cases as c;
use crate::vectors::{OTHER_KEY_PHRASE, TEST_KEY_PHRASE};
use crate::{build, public_key_of, sign, sign_key_statement, NewManifest, DEFAULT_VALID_DAYS};
use thoron_common::pyjson::Value;
use thoron_common::sha256;

/// The header's name, and its path in the Chromium tree.
pub const HEADER_NAME: &str = "update_client_test_data.h";
pub const HEADER_PATH: &str = "components/thoron_update/update_client_test_data.h";
/// Where the release's files are, as the tests' fake network serves them.
const URL: &str = "https://github.com/KuchiSofts/thoron/releases/download/v0.1.2/";

/// The packages' bytes: each a fixed formula of its offset.
pub fn installer() -> Vec<u8> {
    (0..2048u32).map(|i| ((i * 7 + 3) % 251) as u8).collect()
}

pub fn delta() -> Vec<u8> {
    (0..512u32).map(|i| ((i * 13 + 5) % 241) as u8).collect()
}

pub fn portable() -> Vec<u8> {
    (0..1024u32).map(|i| ((i * 11 + 1) % 239) as u8).collect()
}

fn entry(name: &str, data: &[u8]) -> Value {
    Value::map([
        ("url", Value::from(format!("{URL}{name}"))),
        ("size", Value::from(data.len() as i64)),
        ("sha256", Value::from(sha256::hex(&sha256::digest(data)))),
    ])
}

/// One byte array of the header: 16 bytes to a line.
fn array(name: &str, data: &[u8]) -> Vec<String> {
    let mut out = vec![format!("inline constexpr uint8_t {name}[] = {{")];
    for line in data.chunks(16) {
        let bytes: Vec<String> = line.iter().map(|b| format!("0x{b:02x},")).collect();
        out.push(format!("    {}", bytes.join(" ")));
    }
    out.push("};".into());
    out
}

/// Printable ASCII and LF as one C++ string literal.
fn text(name: &str, data: &[u8]) -> Result<String, String> {
    let mut body = String::new();
    for &b in data {
        match b {
            b'\\' => body.push_str("\\\\"),
            b'"' => body.push_str("\\\""),
            b'\n' => body.push_str("\\n"),
            b' '..=b'~' => body.push(char::from(b)),
            _ => return Err(format!("{name} holds a byte that is no printable ASCII: {b:#04x}")),
        }
    }
    Ok(format!("inline constexpr char {name}[] = \"{body}\";"))
}

/// What the header holds besides the packages: the manifest, its two signatures, the two public keys and the
/// statement by which the test key introduces the other one.
pub struct Release {
    pub manifest: Vec<u8>,
    pub signature: Vec<u8>,
    pub other_signature: Vec<u8>,
    pub public: [u8; 32],
    pub other_public: [u8; 32],
    pub statement: Vec<u8>,
}

fn installer_name() -> String {
    format!("thoron-{}-win-x64-avx2-installer.exe", c::NEW)
}

fn delta_name() -> String {
    format!("thoron-{}-to-{}-win-x64-avx2-installed.delta", c::OLD, c::NEW)
}

fn portable_name() -> String {
    format!("thoron-{}-win-x64-avx2-portable.zip", c::NEW)
}

/// The release: c::NEW for a copy of c::OLD, published at c::published() and signed at c::now().
pub fn release() -> Result<Release, String> {
    let error = |e: crate::Error| e.to_string();
    let private = sha256::digest(TEST_KEY_PHRASE);
    let public = public_key_of(&private);
    let other_private = sha256::digest(OTHER_KEY_PHRASE);
    let other_public = public_key_of(&other_private);
    let packages = Value::map([(
        "win-x64-avx2",
        Value::map([
            (
                "installed",
                Value::map([
                    ("full", entry(&installer_name(), &installer())),
                    ("deltas", Value::map([(c::OLD, entry(&delta_name(), &delta()))])),
                ]),
            ),
            ("portable", Value::map([("full", entry(&portable_name(), &portable()))])),
        ]),
    )]);
    let hosts = c::hosts();
    let manifest = build(
        &NewManifest {
            channel: Value::from("stable"),
            version: Value::from(c::NEW),
            thoron_version: Value::from("0.1.2"),
            critical: Value::Bool(false),
            min_updater_version: Value::from(c::OLD),
            packages,
            published: c::published(),
            valid_days: DEFAULT_VALID_DAYS,
            previous: None,
        },
        &hosts,
    )
    .map_err(error)?;
    Ok(Release {
        signature: sign(&manifest, &private, &public, &hosts, c::now()).map_err(error)?,
        other_signature: sign(&manifest, &other_private, &other_public, &hosts, c::now()).map_err(error)?,
        statement: sign_key_statement(&private, &other_public).map_err(error)?,
        manifest,
        public,
        other_public,
    })
}

/// The header.
pub fn header() -> Result<Vec<u8>, String> {
    let made = release()?;
    let (new, old) = (c::NEW, c::OLD);
    let mut lines: Vec<String> = [
        "// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be",
        "// found in the LICENSE file.",
        "",
        "// Written by thoron-update-manifest client-test-data; do not edit.",
        "",
        "#ifndef COMPONENTS_THORON_UPDATE_UPDATE_CLIENT_TEST_DATA_H_",
        "#define COMPONENTS_THORON_UPDATE_UPDATE_CLIENT_TEST_DATA_H_",
        "",
        "#include <stdint.h>",
        "",
        "namespace thoron_update::client_test {",
        "",
    ]
    .map(String::from)
    .to_vec();
    lines.extend([
        format!("inline constexpr char kInstalled[] = \"{old}\";"),
        format!("inline constexpr char kNewest[] = \"{new}\";"),
        format!("inline constexpr int64_t kNow = {};", c::now()),
        format!("inline constexpr int64_t kSerial = {};", c::SERIAL),
        format!("inline constexpr char kManifestUrl[] = \"{URL}update.json\";"),
        format!("inline constexpr char kInstallerUrl[] = \"{URL}{}\";", installer_name()),
        format!("inline constexpr char kDeltaUrl[] = \"{URL}{}\";", delta_name()),
        format!("inline constexpr char kPortableUrl[] = \"{URL}{}\";", portable_name()),
        String::new(),
        text("kManifest", &made.manifest)?,
    ]);
    for (name, data) in [
        ("kSignature", &made.signature[..]),
        ("kOtherSignature", &made.other_signature[..]),
        ("kPublicKey", &made.public[..]),
        ("kOtherPublicKey", &made.other_public[..]),
        ("kKeyStatement", &made.statement[..]),
        ("kInstaller", &installer()[..]),
        ("kDelta", &delta()[..]),
        ("kPortable", &portable()[..]),
    ] {
        lines.extend(array(name, data));
    }
    lines.extend(
        [
            "",
            "}  // namespace thoron_update::client_test",
            "",
            "#endif  // COMPONENTS_THORON_UPDATE_UPDATE_CLIENT_TEST_DATA_H_",
            "",
        ]
        .map(String::from),
    );
    Ok(lines.join("\n").into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{main_with, Env};
    use crate::vectors::{first_difference, from_patch, PATCH};
    use crate::{check_update, key_from_statement, parse, signature_holds, CopyState, UPDATE};
    use std::path::{Path, PathBuf};

    fn repo() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    fn run(argv: &[&str]) -> (i32, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
        let code = main_with(
            &argv,
            &mut Env {
                now: 0,
                private_key: None,
                out: &mut out,
                err: &mut err,
            },
        );
        (
            code,
            format!("{}{}", String::from_utf8_lossy(&out), String::from_utf8_lossy(&err)),
        )
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("thoron-um-client-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn the_header_is_byte_for_byte_the_one_the_patch_adds() {
        let found = from_patch(&std::fs::read(repo().join(PATCH)).unwrap(), HEADER_PATH).unwrap();
        let made = header().unwrap();
        assert_eq!(first_difference(&made, &found), None);
        assert!(made.starts_with(b"// Copyright 2026 KuchiSofts."));
        assert!(!made.contains(&b'\r'));
    }

    #[test]
    fn the_release_is_one_a_copy_of_the_older_version_takes() {
        let made = release().unwrap();
        assert!(signature_holds(&made.manifest, &made.signature, &made.public));
        assert!(signature_holds(
            &made.manifest,
            &made.other_signature,
            &made.other_public
        ));
        assert!(!signature_holds(&made.manifest, &made.other_signature, &made.public));
        // the test key introduces the other key, and nothing introduces it under the other key itself
        assert_eq!(
            key_from_statement(&made.statement, &[made.public.to_vec()]),
            Some(made.other_public.to_vec())
        );
        assert_eq!(key_from_statement(&made.statement, &[made.other_public.to_vec()]), None);
        // each package the manifest names is the bytes the header serves
        let data = parse(&made.manifest, &c::hosts()).unwrap();
        let installed = data.get("packages").and_then(|p| p.get("win-x64-avx2")).unwrap();
        for (file, bytes) in [
            (installed.get("installed").and_then(|i| i.get("full")), installer()),
            (
                installed
                    .get("installed")
                    .and_then(|i| i.get("deltas"))
                    .and_then(|d| d.get(c::OLD)),
                delta(),
            ),
            (installed.get("portable").and_then(|p| p.get("full")), portable()),
        ] {
            let file = file.unwrap();
            assert_eq!(file.get("size").and_then(Value::as_int), Some(bytes.len() as i64));
            assert_eq!(
                file.get("sha256").and_then(Value::as_str),
                Some(sha256::hex(&sha256::digest(&bytes)).as_str())
            );
        }
        assert_eq!(data.get("serial").and_then(Value::as_int), Some(c::SERIAL));
        let copy = CopyState::new("stable", c::OLD, c::OLD, "win-x64-avx2", "installed", c::now());
        let decision = check_update(&made.manifest, &made.signature, &made.public, &c::hosts(), &copy).unwrap();
        assert_eq!(decision.outcome, UPDATE);
        assert!(decision.delta.is_some());
    }

    #[test]
    fn one_changed_byte_of_the_patch_fails_the_check() {
        let patch = std::fs::read_to_string(repo().join(PATCH)).unwrap();
        // the first byte of kInstaller, 0x03, made 0x04 in a copy of the patch
        let marker = "+inline constexpr uint8_t kInstaller[] = {\n+    0x03,";
        let at = patch.find(marker).unwrap() + marker.len() - 2;
        let mut changed = patch.into_bytes();
        changed[at] = b'4';
        let folder = folder("check");
        let copy = folder.join("changed.patch");
        std::fs::write(&copy, &changed).unwrap();
        let (code, text) = run(&["client-test-data", "--check", "--patch", &copy.to_string_lossy()]);
        let (same, _) = run(&[
            "client-test-data",
            "--check",
            "--patch",
            &repo().join(PATCH).to_string_lossy(),
        ]);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("is NOT what the reference gives: line "), "{text}");
        assert!(text.contains("found: 0x04, 0x0a,"), "{text}");
        assert_eq!(same, 0);
    }

    #[test]
    fn the_header_is_written_to_a_new_file_only() {
        let folder = folder("out");
        let out = folder.join(HEADER_NAME);
        let (code, text) = run(&["client-test-data", "--out", &out.to_string_lossy()]);
        assert_eq!(code, 0, "{text}");
        assert_eq!(std::fs::read(&out).unwrap(), header().unwrap());
        let (again, text) = run(&["client-test-data", "--out", &out.to_string_lossy()]);
        let (checked, _) = run(&["client-test-data", "--check", "--out", &out.to_string_lossy()]);
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!(again, 1);
        assert!(text.contains("exists; a file is never overwritten"), "{text}");
        assert_eq!(checked, 0);
    }
}
