// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-docs hidden`.

use std::fs;
use std::io;

use super::Temp;
use crate::hidden;

/// What `hidden::run` prints and returns for the paths of `list`.
fn hidden_run(t: &Temp, list: &[u8], allow_binary: bool, must_exist: bool) -> (u8, String) {
    let path = t.root().join("files.list");
    fs::write(&path, list).unwrap();
    let mut out = Vec::new();
    let code = hidden::run(t.root(), &path, allow_binary, must_exist, &mut out).unwrap();
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn invisible_characters_in_rust_and_extensionless_files_report_their_lines() {
    let t = Temp::new();
    t.write("lib.rs", "fine\npass\u{200b}word\n");
    t.write("NOTES", "first\nok\u{200b}x\n");
    let (code, out) = hidden_run(&t, b"lib.rs\nNOTES\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "lib.rs:2: invisible character U+200B (a zero-width character): a reader does not see it\n\
         NOTES:2: invisible character U+200B (a zero-width character): a reader does not see it\n\
         hidden: 2 file(s) read, 0 not text, 2 problem(s)\n"
    );
}

#[test]
fn a_clean_file_exits_zero_with_its_count() {
    let t = Temp::new();
    t.write("ok.txt", "hello\n");
    let (code, out) = hidden_run(&t, b"ok.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 problem(s)\n");
}

#[test]
fn lists_separated_by_nul_lf_or_crlf_give_the_same_result() {
    let t = Temp::new();
    t.write("a.txt", "fine\n");
    t.write("b.txt", "one\ntwo\u{200b}three\n");
    let nul = hidden_run(&t, b"a.txt\0b.txt", false, false);
    let lf = hidden_run(&t, b"a.txt\nb.txt", false, false);
    let crlf = hidden_run(&t, b"a.txt\r\nb.txt\r\n", false, false);
    assert_eq!(nul, lf);
    assert_eq!(lf, crlf);
    assert_eq!(nul.0, 1);
    assert!(
        nul.1.ends_with("hidden: 2 file(s) read, 0 not text, 1 problem(s)\n"),
        "{}",
        nul.1
    );
}

#[test]
fn paths_outside_the_repository_are_refused_and_never_read() {
    let parent = Temp::new();
    let root = parent.root().join("repo");
    fs::create_dir(&root).unwrap();
    let outside = parent.root().join("outside.txt");
    fs::write(&outside, "pass\u{200b}word\n").unwrap();
    let list = parent.root().join("list.txt");
    fs::write(&list, "../outside.txt\n/etc/passwd\nC:\\x.txt\nC:/x.txt\na/../../b\n").unwrap();
    let mut out = Vec::new();
    let code = hidden::run(&root, &list, false, false, &mut out).unwrap();
    assert_eq!(code, 1);
    let text = String::from_utf8(out).unwrap();
    assert_eq!(
        text.lines().collect::<Vec<_>>(),
        [
            "../outside.txt: not a path inside the repository",
            "/etc/passwd: not a path inside the repository",
            "C:/x.txt: not a path inside the repository",
            "C:/x.txt: not a path inside the repository",
            "a/../../b: not a path inside the repository",
            "hidden: 0 file(s) read, 0 not text, 5 problem(s)",
        ]
    );
}

#[test]
fn an_invisible_character_in_a_name_is_shown_and_the_content_is_still_read() {
    let t = Temp::new();
    let name = "bad\u{200b}name.txt";
    t.write(name, "ok\npass\u{200b}word\n");
    let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "bad<U+200B>name.txt: invisible character U+200B (a zero-width character) in the file name\n\
         bad<U+200B>name.txt:2: invisible character U+200B (a zero-width character): a reader does not see it\n\
         hidden: 1 file(s) read, 0 not text, 2 problem(s)\n"
    );
}

#[test]
fn a_missing_path_and_a_folder_are_skipped_and_not_counted() {
    let t = Temp::new();
    t.write("dir/a.txt", "ok\n");
    let (code, out) = hidden_run(&t, b"missing.txt\ndir\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 0 file(s) read, 0 not text, 0 problem(s)\n");
}

#[test]
fn a_missing_path_is_a_problem_with_must_exist_but_a_folder_is_still_skipped() {
    let t = Temp::new();
    t.write("dir/a.txt", "ok\n");
    let (code, out) = hidden_run(&t, b"gone.txt\n", false, true);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "gone.txt: no such file\nhidden: 0 file(s) read, 0 not text, 1 problem(s)\n"
    );
    let (code, out) = hidden_run(&t, b"gone.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 0 file(s) read, 0 not text, 0 problem(s)\n");
    let (code, out) = hidden_run(&t, b"dir\n", false, true);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 0 file(s) read, 0 not text, 0 problem(s)\n");
}

#[test]
fn a_file_that_is_not_utf8_is_a_problem_unless_binary_files_are_allowed() {
    let t = Temp::new();
    fs::write(t.root().join("bad.bin"), b"ok\n\xff\xfe\n").unwrap();
    let (code, out) = hidden_run(&t, b"bad.bin\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "bad.bin:2: not UTF-8 text: it cannot be read for invisible characters\n\
         hidden: 1 file(s) read, 1 not text, 1 problem(s)\n"
    );
    let (code, out) = hidden_run(&t, b"bad.bin\n", true, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 1 not text, 0 problem(s)\n");
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_refused_and_not_followed() {
    use std::os::unix::fs::symlink;
    let t = Temp::new();
    t.write("target.txt", "pass\u{200b}word\n");
    symlink(t.root().join("target.txt"), t.root().join("link.txt")).unwrap();
    let (code, out) = hidden_run(&t, b"link.txt\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "link.txt: a link, or a link on the way to it: it is not followed\n\
         hidden: 0 file(s) read, 0 not text, 1 problem(s)\n"
    );
}

#[cfg(unix)]
#[test]
fn a_link_in_the_middle_of_a_path_is_refused_and_not_followed() {
    use std::os::unix::fs::symlink;
    let parent = Temp::new();
    let root = parent.root().join("root");
    let outside = parent.root().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "pass\u{200b}word\n").unwrap();
    symlink(&outside, root.join("inside")).unwrap();
    let list = parent.root().join("list.txt");
    fs::write(&list, "inside/secret.txt\n").unwrap();
    let mut out = Vec::new();
    let code = hidden::run(&root, &list, false, false, &mut out).unwrap();
    assert_eq!(code, 1);
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(
        lines[0].ends_with("a link, or a link on the way to it: it is not followed"),
        "{text}"
    );
    assert_eq!(lines[1], "hidden: 0 file(s) read, 0 not text, 1 problem(s)");
    assert!(!text.contains("invisible character"), "{text}");
}

#[cfg(windows)]
#[test]
fn a_path_that_cannot_be_read_is_a_problem_and_the_next_path_is_still_checked() {
    let t = Temp::new();
    t.write("ok.txt", "fine\n");
    let (code, out) = hidden_run(&t, b"bad|name.txt\0ok.txt", false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[0].starts_with("bad|name.txt: cannot be read"), "{out}");
    assert_eq!(lines[1], "hidden: 1 file(s) read, 0 not text, 1 problem(s)");
}

#[test]
fn a_byte_order_mark_at_the_start_and_a_picture_selector_are_left_alone() {
    let t = Temp::new();
    t.write("marked.txt", "\u{feff}# Title\nsign \u{2705}\u{fe0f}\n");
    let (code, out) = hidden_run(&t, b"marked.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 problem(s)\n");
}

#[test]
fn control_characters_in_names_are_shown_and_escaped() {
    let t = Temp::new();
    let forged = "a\nhidden: 0 file(s) read, 0 not text, 0 problem(s)";
    let coloured = "bad\u{1b}[31m.txt";
    let list = format!("{forged}\0{coloured}");
    let (code, out) = hidden_run(&t, list.as_bytes(), false, false);
    assert_eq!(code, 1);
    assert!(out.contains("a<U+000A>hidden: 0 file(s) read"), "{out:?}");
    assert!(out.contains("control character U+000A in the file name"), "{out:?}");
    assert_eq!(
        out.lines().filter(|line| line.starts_with("hidden: ")).count(),
        1,
        "{out:?}"
    );
    assert!(out.contains("<U+001B>"), "{out:?}");
    assert!(out.contains("control character U+001B in the file name"), "{out:?}");
    assert!(!out.as_bytes().contains(&0x1b), "{out:?}");
}

#[test]
fn a_list_that_is_not_utf8_is_an_error() {
    let t = Temp::new();
    let list = t.root().join("bad.list");
    fs::write(&list, b"a.txt\n\xff\n").unwrap();
    let mut out = Vec::new();
    let error = hidden::run(t.root(), &list, false, false, &mut out).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert!(out.is_empty());
}
