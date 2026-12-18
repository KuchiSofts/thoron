// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of `thoron-qa-portable portable-update-check` that do not need a browser: the Python check's
//! tests.

use std::fs;
use std::path::Path;

use thoron_common::sha256;

use super::Temp;
use crate::portable_update_check as pu;
use thoron_release::zip::{self, ZipInfo};

#[test]
fn test_an_update_says_each_step() {
    let good = "handed off to the updater of 158.0.8127.3010\ndone\n\nlauncher: current\n";
    assert!(pu::update_problems(0, good, "158.0.8127.3010").is_empty());
}

#[test]
fn test_a_missing_step_or_a_failure_is_found() {
    assert_eq!(
        pu::update_problems(0, "done\nlauncher: current\n", "158.0.8127.3010").len(),
        1
    );
    let kept = "handed off to the updater of 158.0.8127.3010\ndone\nlauncher: kept\n";
    assert_eq!(pu::update_problems(0, kept, "158.0.8127.3010").len(), 1);
    assert!(pu::update_problems(12, "bad_files\n", "158.0.8127.3010").len() >= 2);
}

fn write_zip(path: &Path, members: &[(&str, &[u8])]) {
    let mut z = zip::Writer::create(path, true).unwrap();
    for (name, data) in members {
        let mut info = ZipInfo::new(name, zip::date_time(315_532_800)).unwrap();
        info.compress_type = zip::STORED;
        z.writestr(info, data).unwrap();
    }
    z.close().unwrap();
}

#[test]
fn test_the_last_release_s_package_is_unpacked_and_its_version_read() {
    let tmp = Temp::new("previous");
    let d = tmp.path();
    let package = d.join("thoron-158.0.8127.3010-win-x64-avx2-portable.zip");
    write_zip(
        &package,
        &[
            ("ThoronPortable/Application/current", b"158.0.8127.3010\n"),
            ("ThoronPortable/Application/158.0.8127.3010/thoron.exe", b"MZ"),
            ("../outside.txt", b"never outside"),
        ],
    );
    let place = d.join("place");
    assert_eq!(pu::unpack_previous(&package, &place).unwrap(), "158.0.8127.3010");
    assert!(place
        .join("ThoronPortable/Application/158.0.8127.3010/thoron.exe")
        .is_file());
    assert!(!d.join("outside.txt").exists());
}

#[test]
fn test_a_package_that_names_no_version_is_refused() {
    let tmp = Temp::new("no-version");
    let package = tmp.path().join("bad.zip");
    write_zip(&package, &[("ThoronPortable/Application/current", b"../../x\n")]);
    let refused = pu::unpack_previous(&package, &tmp.path().join("place")).unwrap_err();
    assert!(matches!(refused, thoron_qa::Error::Value(_)), "{refused:?}");
}

#[test]
fn test_the_report_release_py_reads() {
    let text = pu::report_text(
        &[],
        "158.0.8127.3020",
        "158.0.8127.3010",
        &"cd".repeat(32),
        Some(Path::new("thoron-158.0.8127.3010-p.zip")),
    );
    assert!(text.contains(&format!(
        "Build: 158.0.8127.3020\nFrom: 158.0.8127.3010\nbinary_sha256: {}\n",
        "cd".repeat(32)
    )));
    assert!(text.contains("Previous package: thoron-158.0.8127.3010-p.zip\n"));
    assert!(text.ends_with("PORTABLE UPDATE CHECK: PASSED\n"));
    let failed = pu::report_text(&["x".to_string()], "1.2.3.4", "1.2.3.3", "", None);
    assert!(failed.contains("FAILED") && failed.contains("\nbinary_sha256: unknown\n"));
}

#[test]
fn test_a_restored_profile_is_the_snapshot_byte_for_byte() {
    let tmp = Temp::new("restored");
    let profile = tmp.path();
    fs::create_dir(profile.join("Default")).unwrap();
    fs::write(profile.join("Default").join("Preferences"), b"{}").unwrap();
    let held = vec![
        ("Default/Preferences".to_string(), sha256::hex(&sha256::digest(b"{}"))),
        ("snapshot.json".to_string(), "x".to_string()),
    ];
    assert!(pu::restored_problems(&held, profile).is_empty());
    fs::write(profile.join("Default").join("Preferences"), b"{ }").unwrap();
    assert_eq!(pu::restored_problems(&held, profile).len(), 1);
    let history = vec![("Default/History".to_string(), "0".repeat(64))];
    assert_eq!(pu::restored_problems(&history, profile).len(), 1);
}
