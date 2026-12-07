// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Paths as Python 3.12's pathlib and os.path give them: each expected value is what Python gave. The tests come
//! from the copies these helpers replaced (pytext, build-tools, release, update-manifest), under their names.

use std::fs;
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

/// The entries of `rglob(root)`, relative to it with `/` between their names, each with whether it is a file.
fn rglob_names(root: &Path) -> Vec<String> {
    rglob(root)
        .into_iter()
        .map(|(p, file)| {
            let name = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            format!("{name}{}", if file { "" } else { "/" })
        })
        .collect()
}

/// Python 3.12.8's `Path.rglob("*")` on Windows: a junction is entered, a symbolic link to a folder listed but not
/// entered; each folder's entries together, the folders in the order a top-down walk meets them; a loop of
/// junctions followed until Windows refuses the path (the list and its length are what Python gave for this tree).
#[cfg(windows)]
#[test]
fn rglob_goes_as_python_s_through_junctions_and_links() {
    use std::process::Command;
    let tmp = TempDir::new("thoron-rglob-").unwrap();
    let root = tmp.path().join("t");
    for folder in ["a/x", "b", "real/inner"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::write(root.join("a/f1"), "1").unwrap();
    fs::write(root.join("real/inner/f2"), "2").unwrap();
    fs::write(root.join("b/f3"), "3").unwrap();
    let junction = |link: &Path, target: &Path| {
        let made = Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    };
    junction(&root.join("junc"), &root.join("real"));
    // a symbolic link needs the right to make one (developer mode); without it, what is left is checked
    let linked = std::os::windows::fs::symlink_dir("real", root.join("sym")).is_ok();
    let mut want = vec![
        "a/",
        "b/",
        "junc/",
        "real/",
        "sym/",
        "a/f1",
        "a/x/",
        "b/f3",
        "junc/inner/",
        "real/inner/",
        "junc/inner/f2",
        "real/inner/f2",
    ];
    if !linked {
        want.retain(|name| *name != "sym/");
    }
    let found = rglob_names(&root);
    assert_eq!(found, want);
    assert!(!found.contains(&"sym/inner/".to_string()));
    assert_eq!(
        recursive_folders(&root)
            .iter()
            .map(|p| p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"))
            .collect::<Vec<_>>(),
        ["", "a", "b", "junc", "real", "a/x", "junc/inner", "real/inner"]
    );
    // a junction back to the top: walked until Windows stops resolving the path (63 reparse points at most)
    junction(&root.join(r"a\loop"), &root);
    let found = rglob_names(&root);
    if linked {
        assert_eq!(found.len(), 830);
    }
    let mut head = vec![
        "a/",
        "b/",
        "junc/",
        "real/",
        "sym/",
        "a/f1",
        "a/loop/",
        "a/x/",
        "b/f3",
        "junc/inner/",
        "real/inner/",
        "a/loop/a/",
    ];
    if !linked {
        head.retain(|name| *name != "sym/");
    }
    assert_eq!(found[..head.len()], head[..]);
    let deepest = found
        .iter()
        .map(|name| name.trim_end_matches('/').split('/').count())
        .max()
        .unwrap();
    assert_eq!(deepest, 129);
}

/// Python 3.12's `Path.rglob("*")` on Linux: a symbolic link to a folder (a loop too) is listed and not entered.
#[cfg(unix)]
#[test]
fn rglob_lists_links_to_folders_without_entering_them() {
    let tmp = TempDir::new("thoron-rglob-").unwrap();
    let root = tmp.path().join("t");
    for folder in ["a/x", "real/inner"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    fs::write(root.join("a/f1"), "1").unwrap();
    std::os::unix::fs::symlink("real", root.join("sym")).unwrap();
    std::os::unix::fs::symlink("..", root.join("a/loop")).unwrap();
    let found = rglob_names(&root);
    let mut sorted = found.clone();
    sorted.sort();
    assert_eq!(
        sorted,
        ["a/", "a/f1", "a/loop/", "a/x/", "real/", "real/inner/", "sym/"]
    );
    // the top folder's entries first, each folder's together
    assert!(found[..3].iter().all(|name| name.matches('/').count() == 1));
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
