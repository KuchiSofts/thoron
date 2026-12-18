// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the build-path check of `release prepare` (ROADMAP P2.31).

use std::path::Path;

use crate::release as rel;

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn test_the_paths_are_looked_for_with_forward_slashes_and_once() {
    let paths = rel::build_paths(
        &[Path::new(r"C:\work\src\"), Path::new("C:/work/src"), Path::new("/x")],
        Some("someone"),
        Some("BUILDPC"),
    );
    assert_eq!(
        paths,
        ["C:/work/src", "/Users/someone/", "/home/someone/", "//BUILDPC/"]
    );
    assert!(rel::build_paths(&[], Some(""), None).is_empty());
}

#[test]
fn test_a_path_is_found_with_either_slash_in_any_case_and_as_utf16() {
    let pattern = rel::path_pattern(&["C:/work/src".into(), "/Users/someone/".into()]);
    let found = |data: &[u8]| rel::path_problems("a.exe", data, pattern.as_ref()).len();
    assert_eq!(found(br"panicked at C:\Work\SRC\lib.rs"), 1);
    assert_eq!(found(b"c:/work/src/lib.rs"), 1);
    assert_eq!(found(&utf16(r"C:\Users\someone\x")), 1);
    // the name alone is no path; another folder is not this one
    assert_eq!(found(b"someone wrote this"), 0);
    assert_eq!(found(b"C:/work/srd"), 0);
    assert_eq!(found(b""), 0);
}

#[test]
fn test_what_was_found_is_counted_and_never_shown() {
    let pattern = rel::path_pattern(&["C:/work/src".into()]);
    let problems = rel::path_problems("a.exe", b"C:/work/src/a C:/work/src/b", pattern.as_ref());
    assert_eq!(
        problems,
        ["a.exe holds a path of the build PC in 2 place(s); build it with its paths remapped (docs/release/TOOLS.md)"]
    );
    assert!(!problems[0].contains("work"));
    assert!(rel::path_problems("a.exe", b"C:/work/src", None).is_empty());
}

#[test]
fn test_a_name_with_letters_outside_ascii_is_found_too() {
    let pattern = rel::path_pattern(&["/Users/J\u{f6}rg/".into()]);
    assert_eq!(
        rel::path_problems("a", "C:\\Users\\J\u{f6}rg\\x".as_bytes(), pattern.as_ref()).len(),
        1
    );
    assert_eq!(
        rel::path_problems("a", &utf16("C:/Users/J\u{f6}rg/x"), pattern.as_ref()).len(),
        1
    );
}

#[test]
fn test_every_file_of_a_folder_is_listed_by_its_path_from_the_root() {
    let root = std::env::temp_dir().join(format!("thoron-build-paths-{}", std::process::id()));
    std::fs::create_dir_all(root.join("160.0.1/Locales")).unwrap();
    std::fs::write(root.join("thoron.exe"), b"x").unwrap();
    std::fs::write(root.join("160.0.1/Locales/en-US.pak"), b"x").unwrap();
    let names: Vec<String> = rel::files_under(&root, &root).into_iter().map(|(n, _)| n).collect();
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(names, ["160.0.1/Locales/en-US.pak", "thoron.exe"]);
}
