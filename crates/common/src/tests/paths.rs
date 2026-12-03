// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Paths as Python 3.12's pathlib and os.path give them: each expected value is what Python gave. The tests come
//! from the copies these helpers replaced (pytext, build-tools, release, update-manifest), under their names.

use std::io;
use std::path::{Path, PathBuf};

use crate::paths::*;
use crate::python::{open_error, strip_bytes, TempDir};

// --- from pytext --------------------------------------------------------------------------------------------------

#[test]
fn paths_shown_as_pathlib_shows_them() {
    // (text, str(PureWindowsPath), str(PurePosixPath), PureWindowsPath.name, PurePosixPath.name)
    let cases = [
        ("", ".", ".", "", ""),
        (".", ".", ".", "", ""),
        ("a/b", "a\\b", "a/b", "b", "b"),
        ("a//b/./c/", "a\\b\\c", "a/b/c", "c", "c"),
        ("C:/x/y", "C:\\x\\y", "C:/x/y", "y", "y"),
        ("C:x", "C:x", "C:x", "x", "C:x"),
        ("C:", "C:", "C:", "", "C:"),
        ("//server/share/x", "\\\\server\\share\\x", "//server/share/x", "x", "x"),
        (
            "\\\\server\\share",
            "\\\\server\\share\\",
            "\\\\server\\share",
            "",
            "\\\\server\\share",
        ),
        ("./C:x", ".\\C:x", "C:x", "C:x", "C:x"),
        ("/a/b", "\\a\\b", "/a/b", "b", "b"),
        ("//a/b", "\\\\a\\b\\", "//a/b", "", "b"),
        ("///a/b", "\\\\\\a\\b", "/a/b", "b", "b"),
        ("a\\b", "a\\b", "a\\b", "b", "a\\b"),
        ("..\\a", "..\\a", "..\\a", "a", "..\\a"),
    ];
    for (text, windows, posix, windows_name, posix_name_) in cases {
        assert_eq!(str_as(text, true), windows, "{text:?}");
        assert_eq!(str_as(text, false), posix, "{text:?}");
        assert_eq!(
            parse_as(text, true).tail.last().cloned().unwrap_or_default(),
            windows_name,
            "{text:?}"
        );
        assert_eq!(posix_name(text), posix_name_, "{text:?}");
    }
    let stems: Vec<String> = ["a.md", ".md", "a.", "a.b.c", "a"].iter().map(|n| stem(n)).collect();
    assert_eq!(stems, ["a", ".md", "a.", "a.b", "a"]);
}

#[test]
fn os_path_as_python() {
    let joins = [
        ("C:\\x", "y", "C:\\x\\y"),
        ("C:\\x\\", "y", "C:\\x\\y"),
        ("C:\\x", "\\y", "C:\\y"),
        ("C:\\x", "D:y", "D:y"),
        ("C:\\x", "c:y", "c:\\x\\y"),
        ("\\\\s\\h", "y", "\\\\s\\h\\y"),
        ("C:", "y", "C:y"),
        ("C:\\x", "", "C:\\x\\"),
    ];
    for (a, b, want) in joins {
        assert_eq!(nt_join(a, b), want, "{a:?} {b:?}");
    }
    #[cfg(windows)]
    let norms = [
        ("C:\\a\\..\\..\\b", "C:\\b"),
        ("a/../../b", "..\\b"),
        ("C:a\\.\\b\\", "C:a\\b"),
        ("\\\\s\\h\\..\\x", "\\\\s\\h\\x"),
        ("", "."),
        ("C:\\", "C:\\"),
    ];
    #[cfg(not(windows))]
    let norms = [
        ("/a/../../b", "/b"),
        ("a/../../b", "../b"),
        ("//a/./b/", "//a/b"),
        ("///a", "/a"),
        ("", "."),
    ];
    for (given, want) in norms {
        assert_eq!(os_normpath(given), want, "{given:?}");
    }
    let root = std::env::temp_dir().join("thoron-pytext-rel");
    let root_text = root.to_string_lossy().into_owned();
    let inside = os_join(&root_text, "docs/x.md");
    assert_eq!(os_relpath(&inside, &root_text).unwrap().replace('\\', "/"), "docs/x.md");
    let outside = os_join(&root_text, "../y.md");
    assert_eq!(os_relpath(&outside, &root_text).unwrap().replace('\\', "/"), "../y.md");
    assert_eq!(os_relpath(&root_text, &root_text).unwrap(), ".");
}

#[cfg(windows)]
#[test]
fn file_uris_as_pathlib() {
    assert_eq!(
        as_uri(Path::new("C:/a b/\u{fc}#x.svg")),
        "file:///C:/a%20b/%C3%BC%23x.svg"
    );
    assert_eq!(as_uri(Path::new("//srv/sh/a b")), "file://srv/sh/a%20b");
}

#[cfg(unix)]
#[test]
fn file_uris_as_pathlib() {
    assert_eq!(as_uri(Path::new("/a b/\u{fc}#x")), "file:///a%20b/%C3%BC%23x");
}

#[test]
fn glob_patterns_match_names() {
    assert!(glob_match("*.md", "README.md"));
    assert!(glob_match("*.md", ".hidden.md"));
    assert!(!glob_match("*.md", "a.mdx"));
    assert!(glob_match("a?c", "abc"));
    assert!(glob_match("README.md", "README.md"));
    assert_eq!(glob_match("*.md", "X.MD"), cfg!(windows));
}

#[test]
fn glob_finds_files_below_a_folder() {
    let root = TempDir::new("thoron-pytext-").unwrap();
    for rel in ["a.md", "docs/b.md", "docs/deep/c.md", "docs/deep/d.txt", "tools/e.md"] {
        let path = root.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
    let names = |pattern: &str| -> Vec<String> {
        let mut found = glob(root.path(), pattern);
        sort_paths(&mut found);
        found
            .iter()
            .map(|p| {
                p.strip_prefix(root.path())
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    };
    assert_eq!(names("docs/**/*.md"), vec!["docs/b.md", "docs/deep/c.md"]);
    assert_eq!(names("*.md"), vec!["a.md"]);
    assert_eq!(
        names("**/*.md"),
        vec!["a.md", "docs/b.md", "docs/deep/c.md", "tools/e.md"]
    );
    assert!(names("missing/**/*.md").is_empty());
}

#[test]
fn paths_sort_by_their_names() {
    let mut paths = vec![PathBuf::from("r/docs/a-b/x.md"), PathBuf::from("r/docs/a/x.md")];
    sort_paths(&mut paths);
    assert_eq!(paths[0], PathBuf::from("r/docs/a/x.md"));
}

// --- from build-tools ---------------------------------------------------------------------------------------------

#[test]
fn test_paths_as_pathlib_prints_them() {
    assert_eq!(str_as("a//b/./c/", false), "a/b/c");
    assert_eq!(str_as("//a", false), "//a");
    assert_eq!(str_as("///a", false), "/a");
    assert_eq!(str_as("", false), ".");
    assert_eq!(str_as("C:/x//y/", true), "C:\\x\\y");
    assert_eq!(str_as("\\\\server\\share\\x", true), "\\\\server\\share\\x");
    assert_eq!(str_as("./a", true), "a");
    assert_eq!(str_as("C:", true), "C:");
}

// --- from release -------------------------------------------------------------------------------------------------

#[test]
fn test_paths_as_pathlib_writes_them() {
    assert_eq!(str_as("a/b//c/./d/", true), "a\\b\\c\\d");
    assert_eq!(str_as("C:/x/", true), "C:\\x");
    assert_eq!(str_as("C:\\", true), "C:\\");
    assert_eq!(str_as("", true), ".");
    assert_eq!(str_as("\\\\server\\share\\x", true), "\\\\server\\share\\x");
    assert_eq!(str_as("a//b/./c/", false), "a/b/c");
    assert_eq!(str_as("/x/", false), "/x");
    assert_eq!(str_as("./", false), ".");
}

// --- from update-manifest -----------------------------------------------------------------------------------------

#[test]
fn paths_and_errors_as_python_writes_them() {
    assert_eq!(strip_bytes(b" \r\nkey\n\x0b"), b"key");
    assert_eq!(strip_bytes(b" \n"), b"");
    #[cfg(windows)]
    {
        assert_eq!(display(Path::new("C:/x//y/./update.json")), r"C:\x\y\update.json");
        assert_eq!(display(Path::new(r"\\server\share\x\")), r"\\server\share\x");
        assert_eq!(display(Path::new("./a")), "a");
        assert_eq!(name(&display(Path::new("C:/x/update.json"))), "update.json");
    }
    #[cfg(not(windows))]
    {
        assert_eq!(display(Path::new("/x//y/./update.json/")), "/x/y/update.json");
        assert_eq!(name(&display(Path::new("/x/update.json"))), "update.json");
    }
    assert_eq!(display(Path::new("")), ".");
    let missing = io::Error::from(io::ErrorKind::NotFound);
    assert_eq!(
        open_error(&missing, &display(Path::new("missing.json"))).message,
        "[Errno 2] No such file or directory: 'missing.json'"
    );
}
