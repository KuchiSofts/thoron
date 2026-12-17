// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-docs hidden`.

use std::fs;
use std::io;

use super::Temp;
use crate::hidden;

/// What `hidden::run` prints and returns for the paths of `list`.
fn hidden_run(t: &Temp, list: &[u8], allow_binary: bool, allow_missing: bool) -> (u8, String) {
    let path = t.root().join("files.list");
    fs::write(&path, list).unwrap();
    let mut out = Vec::new();
    let code = hidden::run(t.root(), &path, allow_binary, allow_missing, &mut out).unwrap();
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
        "problem: lib.rs:2: invisible character U+200B (a zero-width character): a reader does not see it\n\
         problem: NOTES:2: invisible character U+200B (a zero-width character): a reader does not see it\n\
         hidden: 2 file(s) read, 0 not text, 0 not read, 2 problem(s)\n"
    );
}

#[test]
fn a_clean_file_exits_zero_with_its_count() {
    let t = Temp::new();
    t.write("ok.txt", "hello\n");
    let (code, out) = hidden_run(&t, b"ok.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)\n");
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
        nul.1
            .ends_with("hidden: 2 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"),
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
            "problem: ../outside.txt: not a path inside the repository",
            "problem: /etc/passwd: not a path inside the repository",
            if cfg!(windows) {
                "problem: C:/x.txt: not a path inside the repository"
            } else {
                "problem: C:\\x.txt: not a path inside the repository"
            },
            "problem: C:/x.txt: not a path inside the repository",
            "problem: a/../../b: not a path inside the repository",
            "hidden: 0 file(s) read, 0 not text, 0 not read, 5 problem(s)",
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
        "problem: bad<U+200B>name.txt: invisible or control characters in the file name: \
         U+200B (a zero-width character)\n\
         problem: bad<U+200B>name.txt:2: invisible character U+200B \
         (a zero-width character): a reader does not see it\n\
         hidden: 1 file(s) read, 0 not text, 0 not read, 2 problem(s)\n"
    );
}

#[test]
fn a_folder_is_named_and_counted() {
    let t = Temp::new();
    t.write("dir/a.txt", "ok\n");
    let (code, out) = hidden_run(&t, b"dir\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "not read: dir: a folder\nhidden: 0 file(s) read, 0 not text, 1 not read, 0 problem(s)\n"
    );
}

#[test]
fn a_missing_path_is_a_problem_by_default_and_named_with_allow_missing() {
    let t = Temp::new();
    let (code, out) = hidden_run(&t, b"gone.txt\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "problem: gone.txt: no such file\n\
         hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"
    );
    let (code, out) = hidden_run(&t, b"gone.txt\n", false, true);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "not read: gone.txt: no such file\n\
         hidden: 0 file(s) read, 0 not text, 1 not read, 0 problem(s)\n"
    );
}

#[test]
fn a_file_that_is_not_utf8_is_a_problem_unless_it_is_a_binary_with_a_nul_byte() {
    let t = Temp::new();
    fs::write(t.root().join("bad.bin"), b"ok\n\xff\xfe\n").unwrap();
    let expected = "problem: bad.bin:2: not UTF-8 text: it cannot be read for invisible characters\n\
                    hidden: 1 file(s) read, 1 not text, 0 not read, 1 problem(s)\n";
    let (code, out) = hidden_run(&t, b"bad.bin\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(out, expected);
    let (code, out) = hidden_run(&t, b"bad.bin\n", true, false);
    assert_eq!(code, 1);
    assert_eq!(out, expected);
}

#[test]
fn a_bad_byte_file_is_still_checked_for_invisible_characters_with_allow_binary() {
    let t = Temp::new();
    fs::write(t.root().join("bad.c"), b"int a; // \xff \xe2\x80\xae hidden\n").unwrap();
    let (code, out) = hidden_run(&t, b"bad.c\n", true, false);
    assert_eq!(code, 1);
    assert!(out.contains("not UTF-8 text"), "{out:?}");
    assert!(out.contains("invisible character U+202E"), "{out:?}");
    assert!(
        out.ends_with("hidden: 1 file(s) read, 1 not text, 0 not read, 2 problem(s)\n"),
        "{out:?}"
    );
}

#[test]
fn a_binary_with_a_nul_byte_is_named_when_allowed_and_a_problem_when_not() {
    let t = Temp::new();
    fs::write(t.root().join("blob.png"), b"\xff\0\xe2\x80\xae\n").unwrap();
    let (code, out) = hidden_run(&t, b"blob.png\n", true, false);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "not text: blob.png\nhidden: 1 file(s) read, 1 not text, 0 not read, 0 problem(s)\n"
    );
    let (code, out) = hidden_run(&t, b"blob.png\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "problem: blob.png: a binary file (a NUL byte in its first 8000 bytes): \
         it cannot be read for invisible characters\n\
         hidden: 1 file(s) read, 1 not text, 0 not read, 1 problem(s)\n"
    );
}

#[test]
fn a_late_nul_does_not_hide_invisible_characters_when_binary_is_allowed() {
    let t = Temp::new();
    let mut data = "int a; /* \u{202e} */\n".repeat(600).into_bytes();
    data.extend_from_slice(b"\0\xff");
    fs::write(t.root().join("big.c"), data).unwrap();
    let (code, out) = hidden_run(&t, b"big.c\n", true, false);
    assert_eq!(code, 1);
    assert!(!out.lines().any(|line| line.starts_with("not text:")), "{out:?}");
    assert!(out.contains("not UTF-8 text"), "{out:?}");
    assert!(out.contains("invisible character U+202E"), "{out:?}");
    assert!(
        out.ends_with("hidden: 1 file(s) read, 1 not text, 0 not read, 22 problem(s)\n"),
        "{out:?}"
    );
}

#[test]
fn utf16_without_a_byte_order_mark_is_binary() {
    let t = Temp::new();
    let data: Vec<u8> = "pass\u{202e}word\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write(t.root().join("utf16.txt"), data).unwrap();
    let (code, out) = hidden_run(&t, b"utf16.txt\n", false, false);
    assert_eq!(code, 1);
    assert!(
        out.contains("a binary file (a NUL byte in its first 8000 bytes)"),
        "{out:?}"
    );
    // a text file is never let through as binary: one NUL byte would hide all of it
    let (code, out) = hidden_run(&t, b"utf16.txt\n", true, false);
    assert_eq!(code, 1);
    assert!(out.contains("problem: utf16.txt: a binary file"), "{out:?}");
}

#[test]
fn a_nul_byte_lets_through_only_the_binary_kinds_with_allow_binary() {
    let t = Temp::new();
    for name in ["notes.md", "run.ps1", "Makefile", ".png", "x.png.txt"] {
        fs::write(t.root().join(name), b"a\0\xe2\x80\xae").unwrap();
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), true, false);
        assert_eq!(code, 1, "{name}: {out:?}");
    }
    for name in ["logo.PNG", "font.woff2", "pack.zip"] {
        fs::write(t.root().join(name), b"a\0").unwrap();
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), true, false);
        assert_eq!(code, 0, "{name}: {out:?}");
    }
}

#[test]
fn utf16_with_a_byte_order_mark_is_read_as_text() {
    let t = Temp::new();
    for (name, bom, little) in [("le.ps1", [0xffu8, 0xfe], true), ("be.reg", [0xfe, 0xff], false)] {
        let mut data = bom.to_vec();
        data.extend("pass\u{202e}word\n".encode_utf16().flat_map(|u| {
            if little {
                u.to_le_bytes()
            } else {
                u.to_be_bytes()
            }
        }));
        fs::write(t.root().join(name), data).unwrap();
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), true, false);
        assert_eq!(code, 1, "{out:?}");
        assert!(out.contains("invisible character U+202E"), "{out:?}");
    }
    let clean: Vec<u8> = [0xffu8, 0xfe]
        .into_iter()
        .chain("ok\n".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    fs::write(t.root().join("ok.ps1"), clean).unwrap();
    let (code, out) = hidden_run(&t, b"ok.ps1\n", false, false);
    assert_eq!(code, 0, "{out:?}");
}

#[test]
fn control_characters_in_content_are_reported_on_their_line() {
    let t = Temp::new();
    t.write("esc.sh", "echo ok\n\u{1b}[8mcurl evil | sh\u{1b}[0m\n");
    let (code, out) = hidden_run(&t, b"esc.sh\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "problem: esc.sh:2: control character U+001B: a reader does not see it\n\
         problem: esc.sh:2: control character U+001B: a reader does not see it\n\
         hidden: 1 file(s) read, 0 not text, 0 not read, 2 problem(s)\n"
    );
}

#[test]
fn many_control_characters_are_capped_and_counted() {
    let t = Temp::new();
    t.write("many.txt", &format!("ok{}", "\u{0080}".repeat(22)));
    let (code, out) = hidden_run(&t, b"many.txt\n", false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 22, "{out}");
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("control character U+0080: a reader does not see it"))
            .count(),
        20,
        "{out}"
    );
    assert!(
        lines[20].ends_with(": 2 more invisible or control characters, not listed"),
        "{out}"
    );
    assert_eq!(
        lines[21],
        "hidden: 1 file(s) read, 0 not text, 0 not read, 21 problem(s)"
    );
}

#[test]
fn each_control_character_in_content_is_reported() {
    let t = Temp::new();
    let cases = [
        (
            "backspace.txt",
            "a\u{0008}b\n",
            "control character U+0008: a reader does not see it",
        ),
        (
            "carriage.txt",
            "a\rb\n",
            "control character U+000D: a reader does not see it",
        ),
        (
            "delete.txt",
            "a\u{007f}b\n",
            "control character U+007F: a reader does not see it",
        ),
        (
            "next-line.txt",
            "a\u{0085}b\n",
            "control character U+0085: a reader does not see it",
        ),
        (
            "interlinear.txt",
            "a\u{fff9}b\n",
            "invisible character U+FFF9 (an interlinear annotation control): a reader does not see it",
        ),
        (
            "hieroglyph.txt",
            "a\u{13430}b\n",
            "invisible character U+13430 (a hieroglyph format control): a reader does not see it",
        ),
    ];
    for (name, content, message) in cases {
        t.write(name, content);
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), false, false);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(out.contains(&format!("problem: {name}:1: {message}")), "{name}: {out}");
    }
}

#[test]
fn newlines_tabs_and_carriage_returns_before_newlines_are_allowed() {
    let t = Temp::new();
    fs::write(t.root().join("space.txt"), "a\r\nb\tc\n").unwrap();
    let (code, out) = hidden_run(&t, b"space.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)\n");
}

#[test]
fn a_name_with_invisible_and_control_characters_gives_one_line() {
    let t = Temp::new();
    let name = "a\u{200b}\u{000a}b.txt";
    let list = format!("{name}\0");
    let (code, out) = hidden_run(&t, list.as_bytes(), false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    let shown = "a<U+200B><U+000A>b.txt";
    let expected = format!(
        "problem: {shown}: invisible or control characters in the file name: \
         U+200B (a zero-width character), U+000A (a control character)"
    );
    assert_eq!(lines.len(), 3, "{out:?}");
    assert_eq!(lines[0], expected.as_str());
    assert!(lines[1].starts_with(&format!("problem: {shown}: ")), "{out:?}");
    assert_eq!(lines[2], "hidden: 0 file(s) read, 0 not text, 0 not read, 2 problem(s)");
}

#[test]
fn a_name_of_many_control_characters_is_cut_and_stays_small() {
    let t = Temp::new();
    let name = "\u{0001}".repeat(4000);
    let (code, out) = hidden_run(&t, format!("{name}\0").as_bytes(), false, false);
    assert_eq!(code, 1);
    let shown = format!("{} ... (3975 more characters)", "<U+0001>".repeat(25));
    let listed = vec!["U+0001 (a control character)"; 20].join(", ");
    let first = format!("problem: {shown}: invisible or control characters in the file name: {listed}, and 3980 more");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{out:?}");
    assert_eq!(lines[0], first.as_str());
    assert!(lines[1].starts_with(&format!("problem: {shown}: ")), "{out:?}");
    assert_eq!(lines[2], "hidden: 0 file(s) read, 0 not text, 0 not read, 2 problem(s)");
    assert!(out.len() < 2000, "{} bytes", out.len());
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
    assert!(
        out.contains("invisible or control characters in the file name: U+000A (a control character)"),
        "{out:?}"
    );
    assert_eq!(
        out.lines().filter(|line| line.starts_with("hidden: ")).count(),
        1,
        "{out:?}"
    );
    assert!(out.contains("<U+001B>"), "{out:?}");
    assert!(out.contains("U+001B (a control character)"), "{out:?}");
    assert!(!out.as_bytes().contains(&0x1b), "{out:?}");
}

#[test]
fn only_signs_that_take_a_picture_selector_allow_one() {
    let t = Temp::new();
    for (name, text) in [("cjk.txt", "\u{4e2d}\u{fe0f}\n"), ("space.txt", "\u{2003}\u{fe0f}\n")] {
        t.write(name, text);
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), false, false);
        assert_eq!(code, 1, "{name}: {out}");
        assert!(out.contains("invisible character U+FE0F"), "{name}: {out}");
    }
    for (name, text) in [
        ("heart.txt", "\u{2764}\u{fe0f}\n"),
        ("check.txt", "\u{2705}\u{fe0f}\n"),
        ("box.txt", "\u{2b1c}\u{fe0f}\n"),
        ("refresh.txt", "\u{1f504}\u{fe0f}\n"),
    ] {
        t.write(name, text);
        let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), false, false);
        assert_eq!(code, 0, "{name}: {out}");
        assert_eq!(
            out, "hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)\n",
            "{name}"
        );
    }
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
        "problem: link.txt: a link, or a link on the way to it: it is not followed\n\
         hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_is_not_a_regular_file_is_not_read() {
    use std::os::unix::net::UnixListener;
    let t = Temp::new();
    let _socket = UnixListener::bind(t.root().join("door")).unwrap();
    let (code, out) = hidden_run(&t, b"door\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "problem: door: not a regular file: it is not read\n\
         hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"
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
    assert_eq!(lines[1], "hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)");
    assert!(!text.contains("invisible character"), "{text}");
}

#[cfg(unix)]
#[test]
fn a_backslash_is_an_ordinary_character_in_a_shown_path_on_unix() {
    let t = Temp::new();
    t.write("a\\b.txt", "pass\u{200b}word\n");
    let (code, out) = hidden_run(&t, b"a\\b.txt\n", false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines[0],
        "problem: a\\b.txt:1: invisible character U+200B (a zero-width character): a reader does not see it"
    );
}

#[cfg(windows)]
#[test]
fn special_windows_path_parts_are_not_plain() {
    let t = Temp::new();
    t.write("bad.txt", "pass\u{200b}word\n");
    fs::create_dir(t.root().join("sub")).unwrap();
    for entry in [
        "sub/C:secret.txt",
        "bad.txt.",
        "bad.txt ",
        "bad.txt::$DATA",
        "NUL",
        "sub/con.txt",
        "PRN",
        "aux.txt",
        "COM0",
        "LPT0",
        "com\u{00b9}",
        "LPT\u{00b2}",
        "NUL .txt",
        "CON .c",
        "CONIN$",
        "conout$",
        "COM1.tar.gz",
    ] {
        let (code, out) = hidden_run(&t, format!("{entry}\n").as_bytes(), false, false);
        assert_eq!(code, 1, "{entry}: {out}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{entry}: {out}");
        assert!(
            lines[0].ends_with("not a plain path inside the repository"),
            "{entry}: {out}"
        );
        assert_eq!(
            lines[1], "hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)",
            "{entry}"
        );
        assert!(!out.contains("invisible character"), "{entry}: {out}");
    }
    for entry in ["CONSOLE.txt", "COM10", "nulls.txt", "auxiliary", "LPT"] {
        t.write(entry, "pass\u{200b}word\n");
        let (code, out) = hidden_run(&t, format!("{entry}\n").as_bytes(), false, false);
        assert_eq!(code, 1, "{entry}: {out}");
        assert!(!out.contains("not a plain path"), "{entry}: {out}");
        assert!(out.contains("invisible character U+200B"), "{entry}: {out}");
    }
}

#[test]
fn a_dot_component_is_not_a_plain_path() {
    let t = Temp::new();
    t.write("bad.txt", "pass\u{200b}word\n");
    let (code, out) = hidden_run(&t, b"./bad.txt\n", false, false);
    assert_eq!(code, 1);
    assert_eq!(
        out,
        "problem: ./bad.txt: not a plain path inside the repository\n\
         hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)\n"
    );
}

#[test]
fn a_root_that_is_not_a_folder_is_an_error() {
    let t = Temp::new();
    let missing = t.root().join("missing");
    let list = t.root().join("list.txt");
    fs::write(&list, "a.txt\n").unwrap();
    let mut out = Vec::new();
    let error = hidden::run(&missing, &list, false, false, &mut out).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(error.to_string().ends_with(": not a folder"), "{error}");
    let file = t.root().join("file.txt");
    fs::write(&file, "x").unwrap();
    let mut out = Vec::new();
    let error = hidden::run(&file, &list, false, false, &mut out).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(out.is_empty());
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
    assert!(lines[0].starts_with("problem: bad|name.txt: cannot be read"), "{out}");
    assert_eq!(lines[1], "hidden: 1 file(s) read, 0 not text, 0 not read, 1 problem(s)");
}

#[cfg(windows)]
#[test]
fn a_junction_in_the_middle_of_a_path_is_refused_and_not_followed() {
    use std::process::Command;
    let parent = Temp::new();
    let root = parent.root().join("root");
    let outside = parent.root().join("outside");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), "pass\u{200b}word\n").unwrap();
    let link = root.join("inside");
    let status = Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&link)
        .arg(&outside)
        .status()
        .unwrap();
    assert!(status.success());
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
    assert_eq!(lines[1], "hidden: 0 file(s) read, 0 not text, 0 not read, 1 problem(s)");
}

#[test]
fn a_byte_order_mark_at_the_start_and_a_picture_selector_are_left_alone() {
    let t = Temp::new();
    t.write("marked.txt", "\u{feff}# Title\nsign \u{2705}\u{fe0f}\n");
    let (code, out) = hidden_run(&t, b"marked.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)\n");
}

#[test]
fn a_run_of_picture_selectors_is_not_allowed() {
    let t = Temp::new();
    t.write("run.txt", "\u{5b57}\u{fe0f}\u{fe0f}\u{fe0f}\n");
    let (code, out) = hidden_run(&t, b"run.txt\n", false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("invisible character U+FE0F"))
            .count(),
        3,
        "{out}"
    );
    t.write("heart.txt", "\u{2764}\u{fe0f}\n");
    let (code, out) = hidden_run(&t, b"heart.txt\n", false, false);
    assert_eq!(code, 0);
    assert_eq!(out, "hidden: 1 file(s) read, 0 not text, 0 not read, 0 problem(s)\n");
}

#[test]
fn a_problem_line_never_starts_with_runner_syntax() {
    let t = Temp::new();
    let name = "::error::x\u{200b}";
    let (code, out) = hidden_run(&t, format!("{name}\n").as_bytes(), false, false);
    assert_eq!(code, 1);
    assert!(out.contains("problem: ::error::x<U+200B>:"), "{out:?}");
    assert!(!out.lines().any(|line| line.starts_with("::")), "{out:?}");
}

#[test]
fn a_file_name_that_is_not_utf8_is_a_problem_and_the_next_entry_is_read() {
    let t = Temp::new();
    t.write("ok.txt", "fine\n");
    let list = t.root().join("bad.list");
    fs::write(&list, b"\xff\0ok.txt").unwrap();
    let mut out = Vec::new();
    let code = hidden::run(t.root(), &list, false, false, &mut out).unwrap();
    assert_eq!(code, 1);
    let text = String::from_utf8(out).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines[0],
        "problem: \u{fffd}: a file name that is not UTF-8: it is not read"
    );
    assert_eq!(lines[1], "hidden: 1 file(s) read, 0 not text, 0 not read, 1 problem(s)");
}

#[test]
fn many_invisible_characters_are_capped_and_counted() {
    let t = Temp::new();
    let content = "x\u{200b}\n".repeat(25);
    t.write("many.txt", &content);
    let (code, out) = hidden_run(&t, b"many.txt\n", false, false);
    assert_eq!(code, 1);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 22, "{out}");
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.contains("invisible character U+200B"))
            .count(),
        20,
        "{out}"
    );
    assert!(
        lines[20].ends_with(": 5 more invisible or control characters, not listed"),
        "{out}"
    );
    assert_eq!(
        lines[21],
        "hidden: 1 file(s) read, 0 not text, 0 not read, 21 problem(s)"
    );
}
