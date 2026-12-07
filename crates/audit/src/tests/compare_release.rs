// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-audit compare-release`, ported from the Python tool's.

use std::fs;

use super::gitfixture::{remove_tree, temp_dir};
use super::zip_file;
use crate::compare_release;

struct Tmp(std::path::PathBuf);

impl Drop for Tmp {
    fn drop(&mut self) {
        remove_tree(&self.0);
    }
}

fn s(text: &str) -> String {
    text.to_string()
}

#[test]
fn test_identical_different_missing_extra() {
    let tmp = Tmp(temp_dir());
    let zpath = tmp.0.join("release.zip");
    fs::write(
        &zpath,
        zip_file(&[
            ("Pkg_1.0/thorium.exe", b"A", false),
            ("Pkg_1.0/1.0/x.dll", b"B", false),
            ("Pkg_1.0/README.txt", b"readme", false),
        ]),
    )
    .unwrap();
    let inst = tmp.0.join("install");
    fs::create_dir_all(inst.join("1.0")).unwrap();
    for (rel, data) in [("thorium.exe", b"A"), ("1.0/x.dll", b"C"), ("evil.dll", b"E")] {
        let mut full = inst.clone();
        full.extend(rel.split('/'));
        fs::write(full, data).unwrap();
    }

    let result = compare_release::compare(&zpath.to_string_lossy(), &inst.to_string_lossy()).unwrap();

    assert_eq!(result.identical, [s("thorium.exe")]);
    assert_eq!(result.different, [s("1.0/x.dll")]);
    assert_eq!(result.missing, [s("README.txt")]);
    assert_eq!(result.extra, [s("evil.dll")]);
}

#[test]
fn test_injected_dll_is_never_reported_identical() {
    let tmp = Tmp(temp_dir());
    let zpath = tmp.0.join("release.zip");
    fs::write(&zpath, zip_file(&[("Pkg/thorium.exe", b"A", false)])).unwrap();
    let inst = tmp.0.join("install");
    fs::create_dir_all(&inst).unwrap();
    for (name, data) in [("thorium.exe", &b"A"[..]), ("version.dll", &b"evil"[..])] {
        fs::write(inst.join(name), data).unwrap();
    }
    let args = [
        zpath.to_string_lossy().into_owned(),
        inst.to_string_lossy().into_owned(),
    ];
    let mut out = Vec::new();
    let default_rc = compare_release::main(&args, &mut out, &mut Vec::new());
    let out = String::from_utf8(out).unwrap();
    assert_eq!(default_rc, 0);
    assert!(!out.contains("RESULT: identical to release"));
    assert!(out.contains("WARNING"));
    assert!(out.contains("version.dll"));
    let strict = [args[0].clone(), args[1].clone(), "--strict".into()];
    assert_eq!(compare_release::main(&strict, &mut Vec::new(), &mut Vec::new()), 1);
}
