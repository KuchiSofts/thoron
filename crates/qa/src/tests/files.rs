// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Folders and text files as Python's tempfile, shutil and pathlib make them.

use std::fs;
use std::time::{Duration, SystemTime};

use super::Temp;
use crate::files::*;

#[test]
fn test_rmtree_removes_everything_and_reports_nothing() {
    let tmp = Temp::new("rmtree");
    let root = tmp.path().join("profile");
    fs::create_dir_all(root.join("Default").join("Cache")).unwrap();
    fs::write(root.join("Local State"), "{}").unwrap();
    fs::write(root.join("Default").join("Cache").join("data_0"), "x").unwrap();
    rmtree(&root);
    assert!(!root.exists());
    rmtree(&root); // gone already: nothing happens
    rmtree(&tmp.path().join("never there"));
}

#[test]
fn test_copy2_keeps_the_time_a_file_was_changed() {
    let tmp = Temp::new("copy2");
    let source = tmp.path().join("installer.exe");
    fs::write(&source, b"MZ").unwrap();
    let old = SystemTime::now() - Duration::from_secs(86400 * 3);
    fs::OpenOptions::new()
        .write(true)
        .open(&source)
        .unwrap()
        .set_modified(old)
        .unwrap();
    let dest = tmp.path().join("copy.exe");
    copy2(&source, &dest).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"MZ");
    let (a, b) = (
        fs::metadata(&source).unwrap().modified().unwrap(),
        fs::metadata(&dest).unwrap().modified().unwrap(),
    );
    assert_eq!(a, b);
}

#[test]
fn test_copytree_copies_every_file_and_folder() {
    let tmp = Temp::new("copytree");
    let source = tmp.path().join("template");
    fs::create_dir_all(source.join("Default")).unwrap();
    fs::write(source.join("Default").join("Preferences"), "{}").unwrap();
    fs::write(source.join("Local State"), "{}").unwrap();
    let dest = tmp.path().join("copy");
    copytree(&source, &dest).unwrap();
    assert_eq!(
        fs::read_to_string(dest.join("Default").join("Preferences")).unwrap(),
        "{}"
    );
    assert_eq!(fs::read_to_string(dest.join("Local State")).unwrap(), "{}");
}

#[test]
fn test_two_random_fills_differ() {
    let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
    urandom(&mut a).unwrap();
    urandom(&mut b).unwrap();
    assert_ne!(a, b);
}
