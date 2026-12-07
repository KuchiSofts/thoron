// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of the delta apply check that do not need the updater
//! (the Python tests of `thoron-delta-apply-check`), and of the zip files it reads and writes.

use super::Temp;
use crate::archive::{self, Entry};
use crate::delta_apply_check as dc;
use std::fs;
use thoron_common::zip::ZipInfo;

/// An entry dated 2025-09-01 12:00 (DOS time 0x6000, date 0x5B21), made on Unix, mode 0644.
fn entry(name: &str, method: u16, data: &[u8]) -> Entry {
    let mut info = ZipInfo::new(name, [2025, 9, 1, 12, 0, 0]).unwrap();
    info.compress_type = method;
    info.create_system = 3;
    info.external_attr = 0o100644 << 16;
    (info, data.to_vec())
}

#[test]
fn test_tree_hashes_and_links() {
    let tmp = Temp::new("delta-links");
    let src = tmp.path().join("src");
    fs::create_dir_all(src.join("a")).unwrap();
    fs::write(src.join("a").join("x.bin"), b"x").unwrap();
    fs::write(src.join("y.bin"), b"y").unwrap();
    dc::link_tree(&src, &tmp.path().join("dst")).unwrap();
    assert_eq!(
        dc::tree_hashes(&src).unwrap(),
        dc::tree_hashes(&tmp.path().join("dst")).unwrap()
    );
    let names: Vec<String> = dc::tree_hashes(&src).unwrap().into_keys().collect();
    assert_eq!(names, ["a/x.bin", "y.bin"]);
}

#[test]
fn test_a_damaged_copy_changes_only_what_it_is_told() {
    let tmp = Temp::new("delta-damaged");
    let delta = tmp.path().join("d.delta");
    let zip = archive::write(&[entry("delta.json", 0, b"{}"), entry("patch/1", 0, b"abc")]).unwrap();
    fs::write(&delta, zip).unwrap();
    let out = tmp.path().join("e.delta");
    dc::damaged(&delta, &out, |name, data| {
        if name == "patch/1" {
            b"zzz".to_vec()
        } else {
            data.to_vec()
        }
    })
    .unwrap();
    let data = fs::read(&out).unwrap();
    assert_eq!(archive::read(&data, "delta.json").unwrap(), b"{}");
    assert_eq!(archive::read(&data, "patch/1").unwrap(), b"zzz");
}

#[test]
fn deflated_entries_are_read_back_and_keep_their_method() {
    let text = b"a patch that packs well ".repeat(200);
    let zip = archive::write(&[entry("patch/2", 8, &text), entry("delta.json", 0, b"{\"from\": \"1\"}")]).unwrap();
    assert!(zip.len() < text.len());
    let entries = archive::entries(&zip).unwrap();
    assert_eq!(entries[0].0.compress_type, 8);
    assert_eq!(entries[0].1, text);
    assert_eq!(entries[0].0.date_time, [2025, 9, 1, 12, 0, 0]);
    assert_eq!(entries[1].1, b"{\"from\": \"1\"}");
    let missing = archive::read(&zip, "nothing").unwrap_err();
    assert_eq!(
        missing.0,
        "KeyError: \"There is no item named 'nothing' in the archive\""
    );
    assert_eq!(
        archive::entries(b"not a zip").unwrap_err().0,
        "zipfile.BadZipFile: File is not a zip file"
    );
}

#[test]
fn a_changed_byte_fails_the_check_sum() {
    let mut zip = archive::write(&[entry("patch/1", 0, b"abcdef")]).unwrap();
    let at = zip.windows(6).position(|w| w == b"abcdef").unwrap();
    zip[at] = b'X';
    assert_eq!(
        archive::entries(&zip).unwrap_err().0,
        "zipfile.BadZipFile: Bad CRC-32 for file 'patch/1'"
    );
}
