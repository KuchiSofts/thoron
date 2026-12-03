// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What Python gives for the same input (each expected value was taken from Python 3.12).

use super::args::{parse, ArgError, Spec};
use super::path::*;
use super::text::*;

#[test]
fn splitlines_as_python() {
    let text = "a\r\nb\rc\nd\u{b}e\u{c}f\u{1c}g\u{85}h\u{2028}i\n";
    assert_eq!(splitlines(text), ["a", "b", "c", "d", "e", "f", "g", "h", "i"]);
    assert_eq!(splitlines("\n"), [""]);
    assert!(splitlines("").is_empty());
    assert_eq!(splitlines("x\n\n"), ["x", ""]);
    assert_eq!(splitlines("no end"), ["no end"]);
}

#[test]
fn whitespace_and_words_as_python() {
    assert_eq!(strip("\u{1f} \t x \u{3000}\n"), "x");
    assert_eq!(lstrip("  x "), "x ");
    assert_eq!(rstrip("  x \u{a0}"), "  x");
    assert!(is_space('\u{1c}') && is_space('\u{85}') && !is_space('\u{200b}'));
    // re.findall(r"\w", "a\u0301\u0903\u24b6\u00b2") == ['a', '\xb2']
    let words: Vec<char> = "a\u{301}\u{903}\u{24b6}\u{b2}"
        .chars()
        .filter(|c| is_word(*c))
        .collect();
    assert_eq!(words, ['a', '\u{b2}']);
    assert!(!is_word('\u{203f}') && !is_word('\u{200d}') && is_word('\u{216b}') && is_word('_'));
    assert!(boundary_before("a href", 2) && !boundary_before("ahref", 1) && boundary_before("href", 0));
    assert!(boundary_after("abc 5 x", 5) && !boundary_after("abc 50", 5) && boundary_after("5", 1));
}

#[test]
fn unquote_as_urllib() {
    let cases = [
        ("a%20b", "a b"),
        ("%C3%A9", "\u{e9}"),
        ("%c3%a9", "\u{e9}"),
        ("%zz%2", "%zz%2"),
        ("\u{e9}%41", "\u{e9}A"),
        ("%C3\u{e9}%A9", "\u{fffd}\u{e9}\u{fffd}"),
        ("%E2%80", "\u{fffd}"),
        ("100%", "100%"),
    ];
    for (given, want) in cases {
        assert_eq!(unquote(given), want, "{given}");
    }
}

#[test]
fn first_chars_counts_characters() {
    assert_eq!(first_chars("\u{e9}\u{e9}abc", 3), "\u{e9}\u{e9}a");
    assert_eq!(first_chars("ab", 5), "ab");
    assert_eq!(char_count("\u{e9}a"), 2);
}

#[test]
fn universal_newlines_as_python_reads() {
    assert_eq!(universal_newlines("a\r\nb\rc\n"), "a\nb\nc\n");
}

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
    use std::path::Path;
    assert_eq!(
        as_uri(Path::new("C:/a b/\u{fc}#x.svg")),
        "file:///C:/a%20b/%C3%BC%23x.svg"
    );
    assert_eq!(as_uri(Path::new("//srv/sh/a b")), "file://srv/sh/a%20b");
}

#[cfg(unix)]
#[test]
fn file_uris_as_pathlib() {
    use std::path::Path;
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
    let root = crate::temp::TempDir::new("thoron-pytext-").unwrap();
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
    use std::path::PathBuf;
    let mut paths = vec![PathBuf::from("r/docs/a-b/x.md"), PathBuf::from("r/docs/a/x.md")];
    sort_paths(&mut paths);
    assert_eq!(paths[0], PathBuf::from("r/docs/a/x.md"));
}

#[test]
fn options_read_as_argparse_reads_them() {
    let specs = [
        Spec::value("--root"),
        Spec::flag("--private"),
        Spec::values("--sizes"),
        Spec::value("--repo"),
    ];
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let got = parse(
        &args(&["--ro", "x", "--priv", "--sizes", "70", "-5", "--root=y"]),
        &specs,
    )
    .unwrap();
    assert_eq!(got.value("--root"), Some("y"));
    assert!(got.flag("--private"));
    assert_eq!(got.values("--sizes").unwrap(), ["70", "-5"]);
    assert_eq!(got.value("--repo"), None);
    assert!(matches!(parse(&args(&["--r", "x"]), &specs), Err(ArgError::Usage(m)) if m.contains("ambiguous")));
    assert!(matches!(parse(&args(&["--nope"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(parse(&args(&["stray"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(parse(&args(&["--root"]), &specs), Err(ArgError::Usage(_))));
    assert!(matches!(
        parse(&args(&["--sizes", "--private"]), &specs),
        Err(ArgError::Usage(_))
    ));
    assert_eq!(
        parse(&args(&["--root", "x", "-h"]), &specs).unwrap_err(),
        ArgError::Help
    );
    assert_eq!(parse(&args(&["--he"]), &specs).unwrap_err(), ArgError::Help);
}
