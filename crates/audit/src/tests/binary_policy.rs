// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-audit binary-policy`, ported from the Python tool's.

use std::fs;

use thoron_common::sha256;

use super::gitfixture::GitRepo;
use crate::binary_policy::{self as bp, Allowlist, Entry};

fn pe() -> Vec<u8> {
    let mut data = b"MZ\x90\x00\x03\x00\x00\x00".to_vec();
    data.extend([0u8; 56]);
    data
}

fn elf() -> Vec<u8> {
    let mut data = b"\x7fELF\x02\x01\x01".to_vec();
    data.extend([0u8; 9]);
    data
}

fn png() -> Vec<u8> {
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.extend([0u8; 8]);
    data
}

fn entry(data: &[u8]) -> Entry {
    Entry {
        sha256: sha256::hex(&sha256::digest(data)),
        license: "MIT".into(),
        source: "built from pak_src".into(),
    }
}

fn allow(pairs: &[(&str, Entry)]) -> Allowlist {
    pairs.iter().map(|(p, e)| (p.to_string(), e.clone())).collect()
}

// --- ClassifyTests ---
#[test]
fn test_detects_executables_and_packages_by_content() {
    assert_eq!(bp::classify(&pe()), Some("PE executable"));
    assert_eq!(bp::classify(&elf()), Some("ELF binary"));
    let mut macho = b"\xcf\xfa\xed\xfe".to_vec();
    macho.extend([0u8; 12]);
    assert_eq!(bp::classify(&macho), Some("Mach-O binary"));
    assert_eq!(bp::classify(b"!<arch>\ndebian-binary   "), Some("ar archive"));
    assert_eq!(bp::classify(b"Cr24\x03\x00\x00\x00"), Some("CRX package"));
    assert_eq!(bp::classify(b"PK\x03\x04\x14\x00"), Some("zip archive"));
    assert_eq!(bp::classify(b"BZh91AY&SY\x00"), Some("bzip2 archive"));
}

#[test]
fn test_ignores_text_images_and_lookalikes() {
    assert_eq!(bp::classify(b"# Title\n"), None);
    assert_eq!(bp::classify(&png()), None);
    assert_eq!(bp::classify(b""), None);
    assert_eq!(bp::classify(b"MZ is a text line, not an executable\n"), None);
    assert_eq!(bp::classify(b"BZh is just text\n"), None);
}

#[test]
fn test_proprietary_blobs_are_named() {
    for path in [
        "src/third_party/widevine/cdm/win/x64/widevinecdm.dll",
        "src/third_party/widevine/cdm/win/x64/widevinecdm.dll.lib",
        "src/third_party/widevine/cdm/win/x64/widevinecdm.dll.sig",
        "arm/raspi/libwidevinecdm_patched.so",
        "src/third_party/widevine/cdm/mac/x64/libwidevinecdm.dylib",
        "infra/libpepflashplayer.so",
    ] {
        assert!(bp::forbidden_reason(path).is_some(), "{path}");
    }
    for path in [
        "src/third_party/widevine/cdm/widevine.gni",
        "src/third_party/widevine/cdm/linux/x64/widevine_cdm_version.h",
        "arm/raspi/widevine_fixup.py",
    ] {
        assert!(bp::forbidden_reason(path).is_none(), "{path}");
    }
}

// --- AllowlistTests ---
#[test]
fn test_load_allowlist() {
    let sha = "a".repeat(64);
    let loaded = bp::load_allowlist(&format!("# comment\n\n{sha}\tbin/pak\tMIT\tbuilt from pak_src\n")).unwrap();
    let expected = Entry {
        sha256: sha,
        license: "MIT".into(),
        source: "built from pak_src".into(),
    };
    assert_eq!(loaded, allow(&[("bin/pak", expected)]));
}

#[test]
fn test_malformed_allowlist_line_is_an_error() {
    assert_eq!(
        bp::load_allowlist("not-a-hash\tbin/pak\tMIT\tsource\n")
            .unwrap_err()
            .kind,
        "ValueError"
    );
    assert_eq!(
        bp::load_allowlist(&format!("{}\tbin/pak\tMIT\n", "a".repeat(64)))
            .unwrap_err()
            .kind,
        "ValueError"
    );
}

// --- CheckTests ---
#[test]
fn test_unlisted_binary_is_a_problem_even_when_renamed() {
    let repo = GitRepo::new();
    repo.write("tools/helper.txt", &pe());
    repo.write("README.md", b"hello\n");
    repo.write("logo.png", &png());
    repo.commit("x");
    let problems = bp::check(&repo.dir, &Allowlist::new()).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("tools/helper.txt"));
    assert!(problems[0].contains("PE executable"));
}

#[test]
fn test_allowlisted_binary_passes_until_it_changes() {
    let repo = GitRepo::new();
    repo.write("bin/pak", &elf());
    repo.commit("x");
    let allowed = allow(&[("bin/pak", entry(&elf()))]);
    assert!(bp::check(&repo.dir, &allowed).unwrap().is_empty());
    let mut tampered = elf();
    tampered.extend(b"tampered");
    repo.write("bin/pak", &tampered);
    repo.commit("y");
    let problems = bp::check(&repo.dir, &allowed).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("changed"));
}

#[test]
fn test_proprietary_blob_fails_even_when_allowlisted() {
    let repo = GitRepo::new();
    let path = "third_party/widevine/cdm/win/x64/widevinecdm.dll";
    repo.write(path, &pe());
    repo.commit("x");
    let problems = bp::check(&repo.dir, &allow(&[(path, entry(&pe()))])).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("never allowed"));
}

#[test]
fn test_stale_allowlist_entry_is_reported() {
    let repo = GitRepo::new();
    repo.write("README.md", b"hello\n");
    repo.commit("x");
    let problems = bp::check(&repo.dir, &allow(&[("gone.exe", entry(&pe()))])).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("gone.exe"));
}

#[test]
fn test_untracked_files_are_ignored() {
    let repo = GitRepo::new();
    repo.write("README.md", b"hello\n");
    repo.commit("x");
    repo.write("out/build.exe", &pe()); // build output, never committed
    assert!(bp::check(&repo.dir, &Allowlist::new()).unwrap().is_empty());
}

#[test]
fn test_main_exit_codes() {
    let repo = GitRepo::new();
    repo.write("bin/pak", &elf());
    repo.commit("x");
    let allowlist = repo.path.join("allow.txt");
    let args: Vec<String> = vec![
        "--root".into(),
        repo.dir.clone(),
        "--allowlist".into(),
        allowlist.to_string_lossy().into_owned(),
    ];
    fs::write(&allowlist, "").unwrap();
    assert_eq!(bp::main(&args, &mut Vec::new(), &mut Vec::new()), 1);
    fs::write(
        &allowlist,
        format!("{}\tbin/pak\tMIT\tbuilt from pak_src\r\n", entry(&elf()).sha256),
    )
    .unwrap();
    assert_eq!(bp::main(&args, &mut Vec::new(), &mut Vec::new()), 0);
}
