// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of the updater hand-off check that do not need the updater program
//! (the Python tests of `thoron-updater-handoff-check`).

use crate::updater_handoff_check as hc;
use std::collections::BTreeMap;
use thoron_common::pyjson::{dumps, Style};
use thoron_common::sha256;

#[test]
fn test_the_files_as_the_updater_takes_them() {
    let files: BTreeMap<String, Vec<u8>> = [
        ("thoron_update.exe".to_string(), b"b".to_vec()),
        ("thoron.exe".to_string(), b"aa".to_vec()),
    ]
    .into_iter()
    .collect();
    let listed = hc::listing(&files);
    let paths: Vec<&str> = listed
        .iter()
        .map(|f| f.get("path").unwrap().as_str().unwrap())
        .collect();
    assert_eq!(paths, ["thoron.exe", "thoron_update.exe"]);
    let want = crate::dict! {
        "path" => "thoron.exe",
        "size" => 2usize,
        "sha256" => sha256::hex(&sha256::digest(b"aa")),
    };
    assert_eq!(listed[0], want);
    // the --files file, as json.dumps writes the list
    assert_eq!(
        dumps(&listed[0], Style::default()),
        format!(
            "{{\"path\": \"thoron.exe\", \"size\": 2, \"sha256\": \"{}\"}}",
            sha256::hex(&sha256::digest(b"aa"))
        )
    );
}

#[test]
fn test_a_tampered_program_has_the_same_length_and_another_hash() {
    let mut big = b"MZ".to_vec();
    big.extend([0u8; 1000]);
    for data in [&b"\0\0\0\0"[..], &big, b"x"] {
        let changed = hc::tampered(data);
        assert_eq!(changed.len(), data.len(), "size {}", data.len());
        assert_ne!(sha256::digest(&changed), sha256::digest(data), "size {}", data.len());
    }
}

#[test]
fn a_missing_updater_is_refused_before_anything_is_made() {
    let missing = std::env::temp_dir()
        .join("thoron-qa-no-updater")
        .join("thoron_update.exe");
    let work = std::env::temp_dir().join("thoron-qa-no-updater-work");
    let (code, out, err) = super::run_cli(
        hc::cli,
        &[
            "--updater",
            &missing.display().to_string(),
            "--work",
            &work.display().to_string(),
        ],
    );
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (2, "", "updater hand-off: the updater is not there\n")
    );
    assert!(!work.exists());
}
