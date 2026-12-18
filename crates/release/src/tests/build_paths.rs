// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the build-path check of `release prepare` (ROADMAP P2.31).

use std::fs;
use std::path::{Path, PathBuf};

use super::portable_linux::deb_with;
use super::support::Temp;
use crate::release as rel;

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn pattern(paths: &[&str]) -> regex::bytes::Regex {
    rel::path_pattern(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>()).unwrap()
}

fn found(paths: &[&str], data: &[u8]) -> usize {
    rel::path_problems("a.exe", data, &pattern(paths)).len()
}

#[test]
fn test_the_paths_are_looked_for_with_forward_slashes_and_once() {
    // a folder that is not there, absolute on this system, given with a slash at the end and without
    let (with_end, without) = if cfg!(windows) {
        (r"C:\thoron-no-such\src\", "C:/thoron-no-such/src")
    } else {
        ("/thoron-no-such/src/", "/thoron-no-such/src")
    };
    let paths = rel::build_paths(
        &[Path::new(with_end), Path::new(without)],
        Some("someone"),
        Some("BUILDPC"),
    );
    assert_eq!(paths, [without, "/Users/someone/", "/home/someone/", "//BUILDPC/"]); // privacy-check: allow
    assert!(rel::build_paths(&[], Some(""), None).is_empty());
}

#[test]
fn test_a_relative_folder_is_looked_for_as_the_folder_it_names() {
    // `--repo .` is the folder prepare runs in, never the dot; `src` is never the bare word
    // as written, then with links followed: the folder prepare runs in either way, never the dot
    let written = std::path::absolute(".").unwrap().to_string_lossy().replace('\\', "/");
    let paths = rel::build_paths(&[Path::new("."), Path::new("src")], None, None);
    assert_eq!(paths[0], written.trim_start_matches("//?/").trim_end_matches('/'));
    assert!(paths.iter().all(|p| p.len() > 3 && p != "src"));
}

#[test]
fn test_a_path_is_found_with_either_slash_in_any_case_and_as_utf16() {
    let paths = ["C:/work/src", "/Users/someone/"]; // privacy-check: allow
    assert_eq!(found(&paths, br"panicked at C:\Work\SRC\lib.rs"), 1);
    assert_eq!(found(&paths, b"c:/work/src/lib.rs"), 1);
    assert_eq!(found(&paths, &utf16(r"C:\Users\someone\x")), 1); // privacy-check: allow
                                                                 // the name alone is no path; another folder is not this one
    assert_eq!(found(&paths, b"someone wrote this"), 0);
    assert_eq!(found(&paths, b"C:/work/srd"), 0);
    assert_eq!(found(&paths, b""), 0);
}

#[test]
fn test_an_escaped_path_with_doubled_slashes_is_found() {
    let paths = ["C:/work/src"];
    assert_eq!(found(&paths, br#"{"file": "C:\\work\\src\\lib.rs"}"#), 1);
    assert_eq!(found(&paths, &utf16(r"C:\\work\\src")), 1);
}

#[test]
fn test_what_was_found_is_counted_and_never_shown() {
    let problems = rel::path_problems("a.exe", b"C:/work/src/a C:/work/src/b", &pattern(&["C:/work/src"]));
    assert_eq!(
        problems,
        ["a.exe holds a path of the build PC in 2 place(s); build it with its paths remapped (docs/release/TOOLS.md)"]
    );
    assert!(!problems[0].contains("work"));
}

#[test]
fn test_a_name_with_letters_outside_ascii_is_found_too() {
    let paths = ["/Users/J\u{f6}rg/"]; // privacy-check: allow
    assert_eq!(found(&paths, "C:\\Users\\J\u{f6}rg\\x".as_bytes()), 1); // privacy-check: allow
    assert_eq!(found(&paths, &utf16("C:/Users/J\u{f6}rg/x")), 1); // privacy-check: allow
}

#[test]
fn test_every_file_of_a_folder_is_listed_by_its_path_from_the_root() {
    let tmp = Temp::new("build-paths");
    let root = tmp.path();
    fs::create_dir_all(root.join("160.0.1/Locales")).unwrap();
    fs::write(root.join("thoron.exe"), b"x").unwrap();
    fs::write(root.join("160.0.1/Locales/en-US.pak"), b"x").unwrap();
    let names: Vec<String> = rel::files_under(root, root).into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["160.0.1/Locales/en-US.pak", "thoron.exe"]);
}

#[test]
fn test_the_check_fails_closed() {
    let tmp = Temp::new("build-paths");
    let paths = vec!["C:/work/src".to_string()];
    // nothing to look for is a problem, not a pass
    assert_eq!(
        rel::shipped_path_problems(&[], None, &[]),
        ["no folder of the build PC to look for"]
    );
    // a folder where a file should be cannot be read: a problem; a missing file is left to the checks that ask
    let folder: PathBuf = tmp.path().join("a-folder");
    fs::create_dir_all(&folder).unwrap();
    let missing = tmp.path().join("missing.exe");
    let problems = rel::shipped_path_problems(&[("a.exe".into(), folder), ("m.exe".into(), missing)], None, &paths);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("a.exe could not be read"), "{problems:?}");
    // a package that is no package
    let bad = tmp.path().join("thoron.deb");
    fs::write(&bad, b"not a deb").unwrap();
    let problems = rel::shipped_path_problems(&[], Some(&bad), &paths);
    assert!(problems[0].starts_with("thoron.deb could not be read"), "{problems:?}");
}

#[test]
fn test_every_file_the_linux_package_installs_is_read() {
    let tmp = Temp::new("build-paths");
    let deb = tmp.path().join("thoron.deb");
    let files = vec![
        ("opt/kuchisofts/thoron/thoron".to_string(), b"ELF".to_vec()),
        (
            "opt/kuchisofts/thoron/libEGL.so".to_string(),
            b"built in /home/someone/src".to_vec(), // privacy-check: allow
        ),
    ];
    fs::write(&deb, deb_with(&files, "160.0.8195.4500", &[], &[])).unwrap();
    let paths = vec!["/home/someone/".to_string()]; // privacy-check: allow
    assert_eq!(
        rel::shipped_path_problems(&[], Some(&deb), &paths),
        ["thoron.deb: opt/kuchisofts/thoron/libEGL.so holds a path of the build PC in 1 place(s); build it with its \
          paths remapped (docs/release/TOOLS.md)"]
    );
}
