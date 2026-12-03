// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Text, numbers and files as Python 3.12 has them: each expected value is what Python gave. The tests come from
//! the copies these helpers replaced (audit, pytext, qa, qa-checks, release, build-tools, update-manifest), under
//! their names.

use std::fs;

use crate::python::*;

// --- from audit ---------------------------------------------------------------------------------------------------

#[test]
fn utf8_errors_as_python_words_them() {
    let cases: [(&[u8], &str); 9] = [
        (
            b"\xff",
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        ),
        (
            b"a\x80",
            "'utf-8' codec can't decode byte 0x80 in position 1: invalid start byte",
        ),
        (
            b"\xe2\x82",
            "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data",
        ),
        (
            b"\xe2\x82x",
            "'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte",
        ),
        (
            b"\xe2x",
            "'utf-8' codec can't decode byte 0xe2 in position 0: invalid continuation byte",
        ),
        (
            b"\xed\xa0\x80",
            "'utf-8' codec can't decode byte 0xed in position 0: invalid continuation byte",
        ),
        (
            b"\xc0\xaf",
            "'utf-8' codec can't decode byte 0xc0 in position 0: invalid start byte",
        ),
        (
            b"\xf4\x90\x80\x80",
            "'utf-8' codec can't decode byte 0xf4 in position 0: invalid continuation byte",
        ),
        (
            b"\xf0\x9f\x98",
            "'utf-8' codec can't decode bytes in position 0-2: unexpected end of data",
        ),
    ];
    for (data, message) in cases {
        let error = decode_utf8(data).unwrap_err();
        assert_eq!(
            format!("UnicodeDecodeError: {error}"),
            format!("UnicodeDecodeError: {message}")
        );
    }
}

#[test]
fn str_methods_as_python_has_them() {
    let shown: Vec<String> = [
        "a\u{2028}b\u{200b}\u{ad}\u{85}\u{10ffff}\u{e000}\u{378}",
        "it's",
        "a'b\"c",
        "\u{0}\u{7f}\t\\",
        "\u{e9}\u{3042}\u{1f600}",
        "\u{a0}",
    ]
    .iter()
    .map(|s| repr(s))
    .collect();
    assert_eq!(
        shown,
        [
            r"'a\u2028b\u200b\xad\x85\U0010ffff\ue000\u0378'",
            "\"it's\"",
            r#"'a\'b"c'"#,
            r"'\x00\x7f\t\\'",
            "'\u{e9}\u{3042}\u{1f600}'",
            r"'\xa0'",
        ]
    );
    let lowered: Vec<String> = ["\u{391}\u{3a3}", "\u{130}x", "\u{212a}", "\u{a7cb}X", "A\u{3a3} B"]
        .iter()
        .map(|s| lower(s))
        .collect();
    assert_eq!(lowered, ["\u{3b1}\u{3c2}", "i\u{307}x", "k", "\u{a7cb}x", "a\u{3c2} b"]);
    assert_eq!(
        splitlines("a\u{b}b\u{1c}c\r\nd\re\u{85}f\u{2028}g\n\n"),
        ["a", "b", "c", "d", "e", "f", "g", ""]
    );
    assert_eq!(strip("\u{1c}\u{3000} a b \u{1f}\u{85}"), "a b");
}

// --- from pytext --------------------------------------------------------------------------------------------------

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
    assert_eq!(head("\u{e9}\u{e9}abc", 3), "\u{e9}\u{e9}a");
    assert_eq!(head("ab", 5), "ab");
    assert_eq!(char_count("\u{e9}a"), 2);
}

#[test]
fn universal_newlines_as_python_reads() {
    assert_eq!(universal_newlines("a\r\nb\rc\n"), "a\nb\nc\n");
}

// --- from qa-checks -----------------------------------------------------------------------------------------------

#[test]
fn floats_print_as_python_prints_them() {
    let cases = [
        (1e16, "1e+16"),
        (1e-5, "1e-05"),
        (0.0001, "0.0001"),
        (123456789012345678.0, "1.2345678901234568e+17"),
        (1.5e16, "1.5e+16"),
        (0.1 + 0.2, "0.30000000000000004"),
        (-0.0, "-0.0"),
        (5e-324, "5e-324"),
        (1e22, "1e+22"),
        (9999999999999998.0, "9999999999999998.0"),
        (400.0, "400.0"),
    ];
    for (x, want) in cases {
        assert_eq!(float_repr(x), want);
    }
    let g = [
        (50.0, "50"),
        (0.5, "0.5"),
        (1e-5, "1e-05"),
        (1234567.0, "1.23457e+06"),
        (100000.0, "100000"),
        (999999.5, "1e+06"),
        (0.0001, "0.0001"),
        (120.0, "120"),
        (1e100, "1e+100"),
        (-2.5, "-2.5"),
    ];
    for (x, want) in g {
        assert_eq!(format_g(x), want);
    }
    for (x, n, want) in [
        (2.675, 2, "2.67"),
        (0.125, 2, "0.12"),
        (0.375, 2, "0.38"),
        (20.000000000000004, 1, "20.0"),
    ] {
        assert_eq!(float_repr(round(x, n)), want);
    }
    assert_eq!(float_repr(round(1.0 / 3.0 * 100.0, 1)), "33.3");
    assert_eq!((round_whole(2.5), round_whole(3.5), round_whole(200.0)), (2, 4, 200));
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
}

#[test]
fn text_is_split_and_stripped_as_python_does() {
    assert_eq!(
        splitlines_keepends("a\r\nb\rc\nd\u{2028}e"),
        ["a\r\n", "b\r", "c\n", "d\u{2028}", "e"]
    );
    assert_eq!(splitlines("a\n\nb\n"), ["a", "", "b"]);
    assert_eq!(strip("\u{1c} x \u{a0}"), "x");
    assert_eq!(split("  a \t b\u{3000}c "), ["a", "b", "c"]);
    assert_eq!(head("äbc", 2), "äb");
    assert_eq!(utf16le(b"a\0b"), "a\u{fffd}");
    assert_eq!(
        decode_utf8(b"ab\xe2\x82x").unwrap_err(),
        "'utf-8' codec can't decode bytes in position 2-3: invalid continuation byte"
    );
    assert_eq!(
        decode_utf8(b"\xff").unwrap_err(),
        "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte"
    );
    assert_eq!(
        decode_utf8(b"a\xe2\x82").unwrap_err(),
        "'utf-8' codec can't decode bytes in position 1-2: unexpected end of data"
    );
}

// --- from build-tools ---------------------------------------------------------------------------------------------

#[test]
fn test_splitlines_as_python() {
    assert_eq!(
        splitlines("a\nb\r\nc\rd\u{b}e\u{1c}f\u{85}g\u{2028}h\n"),
        ["a", "b", "c", "d", "e", "f", "g", "h"]
    );
    assert_eq!(splitlines("a\n\nb"), ["a", "", "b"]);
    assert!(splitlines("").is_empty());
    assert_eq!(splitlines_keepends("a\r\nb\n\rc"), ["a\r\n", "b\n", "\r", "c"]);
    assert_eq!(
        bytes_splitlines(b"a\r\nb\x0bc\rd", true),
        [&b"a\r\n"[..], b"b\x0bc\r", b"d"]
    );
}

#[test]
fn test_whitespace_as_python() {
    assert_eq!(strip("\u{1c} a b \u{3000}\t"), "a b");
    assert_eq!(split(" a\u{1f}b  c "), ["a", "b", "c"]);
}

#[test]
fn test_int_and_float_as_python() {
    assert_eq!(int(" 12 "), Some(12));
    assert_eq!(int("1_000"), Some(1000));
    assert_eq!(int("\u{661}\u{662}"), Some(12));
    assert_eq!(int("1__0"), None);
    assert_eq!(int("_1"), None);
    assert_eq!(int("1.5"), None);
    assert_eq!(float(" 1e3 "), Some(1000.0));
    assert_eq!(float("1_000.5"), Some(1000.5));
    assert!(float("-Infinity").is_some_and(|x| x == f64::NEG_INFINITY));
    assert!(float("nan").is_some_and(f64::is_nan));
    assert_eq!(float("1e"), None);
    assert_eq!(float("x"), None);
}

#[test]
fn test_float_repr_as_python() {
    for (x, text) in [
        (1.0, "1.0"),
        (0.5, "0.5"),
        (1e16, "1e+16"),
        (1e15, "1000000000000000.0"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1.5e-7, "1.5e-07"),
        (123456789.125, "123456789.125"),
        (-2.5, "-2.5"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e300, "1e+300"),
    ] {
        assert_eq!(float_repr(x), text);
    }
    assert_eq!(round(23.45, 1), 23.4);
    assert_eq!(fixed(2.5, 0), "2");
}

#[test]
fn test_decode_errors_as_python() {
    let message = |b: &[u8]| decode_utf8(b).unwrap_err();
    assert_eq!(
        message(b"ab\xff"),
        "'utf-8' codec can't decode byte 0xff in position 2: invalid start byte"
    );
    assert_eq!(
        message(b"\xe2\x28"),
        "'utf-8' codec can't decode byte 0xe2 in position 0: invalid continuation byte"
    );
    assert_eq!(
        message(b"\xe2\x82"),
        "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data"
    );
    assert!(decode_utf8("ok".as_bytes()).is_ok());
}

// --- from qa ------------------------------------------------------------------------------------------------------

#[test]
fn test_float_repr_is_pythons() {
    let cases = [
        (0.0, "0.0"),
        (-0.0, "-0.0"),
        (1.0, "1.0"),
        (252.0, "252.0"),
        (0.1, "0.1"),
        (100.5, "100.5"),
        (1e16, "1e+16"),
        (1.5e16, "1.5e+16"),
        (1234567890123456.0, "1234567890123456.0"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1.25e-7, "1.25e-07"),
        (-2.5, "-2.5"),
        (1e100, "1e+100"),
        (123456789.125, "123456789.125"),
        (f64::INFINITY, "inf"),
    ];
    for (x, want) in cases {
        assert_eq!(float_repr(x), want, "{x:e}");
    }
}

#[test]
fn test_format_g_is_pythons() {
    let cases = [
        (900.0, "900"),
        (0.5, "0.5"),
        (1e6, "1e+06"),
        (123456.0, "123456"),
        (1234567.0, "1.23457e+06"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (60.0, "60"),
        (2.5, "2.5"),
        (999999.5, "1e+06"),
    ];
    for (x, want) in cases {
        assert_eq!(format_g(x), want, "{x}");
    }
}

#[test]
fn test_round_is_correctly_rounded_with_ties_to_even() {
    assert_eq!(round(0.25, 1), 0.2);
    assert_eq!(round(0.35, 1), 0.3); // 0.35 is a little below .35
    assert_eq!(round(2.675, 2), 2.67);
    assert_eq!(round(100.04999, 1), 100.0);
    assert_eq!(round(4.0000000001, 1), 4.0);
    assert_eq!(round(10.0 / 106.0 * 100.0, 1), 9.4);
}

#[test]
fn test_median() {
    assert_eq!(median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
}

#[test]
fn test_white_space_and_lines_are_strs() {
    assert_eq!(split(" a\x1cb\t c\u{a0}d "), vec!["a", "b", "c", "d"]);
    assert_eq!(strip("\x1f x \n"), "x");
    assert_eq!(splitlines("a\r\nb\rc\nd\x0be\u{2028}"), vec!["a", "b", "c", "d", "e"]);
    assert_eq!(splitlines("a\n\nb\n"), vec!["a", "", "b"]);
    assert_eq!(splitlines(""), Vec::<&str>::new());
}

#[test]
fn test_int_reads_as_python_does() {
    assert_eq!(int(" 9222\n"), Some(9222));
    assert_eq!(int("+5"), Some(5));
    assert_eq!(int("-5"), Some(-5));
    assert_eq!(int("1_000"), Some(1000));
    for bad in ["", "x", "1__0", "_1", "1.0", "0x10"] {
        assert_eq!(int(bad), None, "{bad}");
    }
}

#[test]
fn test_quote_is_urllib_quote() {
    assert_eq!(
        quote("chrome://settings/help?a b", ":/"),
        "chrome://settings/help%3Fa%20b"
    );
    assert_eq!(
        quote("http://x.example/\u{e9}_.-~", ":/"),
        "http://x.example/%C3%A9_.-~"
    );
}

/// The unquote half of qa's test of the same name (gmtime stayed in thoron-qa).
#[test]
fn test_gmtime_and_unquote_are_python_s() {
    assert_eq!(unquote("%5Esq_ig_i_personal+x"), "^sq_ig_i_personal+x");
    assert_eq!(unquote_plus("a+b%20c%zz%4"), "a b c%zz%4");
    assert_eq!(unquote("caf%C3%A9 %FF"), "caf\u{e9} \u{fffd}");
}

#[test]
fn test_mkdtemp_makes_a_new_folder_each_time() {
    let tmp = TempDir::new("thoron-common-mkdtemp-").unwrap();
    let a = mkdtemp("bench-", Some(tmp.path())).unwrap();
    let b = mkdtemp("bench-", Some(tmp.path())).unwrap();
    assert_ne!(a, b);
    assert!(a.is_dir() && b.is_dir() && a.is_absolute());
    let name = a.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("bench-") && name.len() == "bench-".len() + 8, "{name}");
}

#[test]
fn test_text_is_written_with_the_systems_line_ends_and_read_back_with_newlines() {
    let tmp = TempDir::new("thoron-common-text-").unwrap();
    let path = tmp.path().join("a.txt");
    write_text(&path, "one\ntwo\n").unwrap();
    let want: &[u8] = if cfg!(windows) {
        b"one\r\ntwo\r\n"
    } else {
        b"one\ntwo\n"
    };
    assert_eq!(fs::read(&path).unwrap(), want);
    assert_eq!(read_text(&path).unwrap(), "one\ntwo\n");
    write_text_newline(&path, "a\nb", "\n").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"a\nb");
    fs::write(&path, b"a\rb\r\nc").unwrap();
    assert_eq!(read_text(&path).unwrap(), "a\nb\nc");
    fs::write(&path, b"\xff").unwrap();
    assert!(read_text(&path).is_err());
    assert_eq!(read_text_lossy(&path).unwrap(), "\u{fffd}");
}

// --- from release -------------------------------------------------------------------------------------------------

#[test]
fn test_utf8_errors_in_pythons_words() {
    let check = |data: &[u8], want: &str| {
        assert_eq!(decode_utf8(data).unwrap_err(), want);
    };
    check(
        b"\xff",
        "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
    );
    check(
        b"ab\xe4A",
        "'utf-8' codec can't decode byte 0xe4 in position 2: invalid continuation byte",
    );
    check(
        b"\xf0\x9fA",
        "'utf-8' codec can't decode bytes in position 0-1: invalid continuation byte",
    );
    check(
        b"\xe4\xb8",
        "'utf-8' codec can't decode bytes in position 0-1: unexpected end of data",
    );
}

#[test]
fn test_lines_as_python_splits_them() {
    assert_eq!(splitlines("a\r\nb\rc\nd"), vec!["a", "b", "c", "d"]);
    assert_eq!(splitlines("a\n\nb\n"), vec!["a", "", "b"]);
    assert_eq!(splitlines(""), Vec::<&str>::new());
    assert_eq!(split("  a \t b\n"), vec!["a", "b"]);
}

// --- new: the words of an OSError -----------------------------------------------------------------------------------

#[test]
fn os_errors_are_told_in_pythons_words() {
    use std::io;
    let missing = io::Error::from(io::ErrorKind::NotFound);
    let error = open_error(&missing, "missing.json");
    assert_eq!(error.class, "FileNotFoundError");
    assert_eq!(error.message, "[Errno 2] No such file or directory: 'missing.json'");
    assert_eq!(
        error.to_string(),
        "FileNotFoundError: [Errno 2] No such file or directory: 'missing.json'"
    );
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    assert_eq!(
        open_error(&denied, "it's").message,
        "[Errno 13] Permission denied: \"it's\""
    );
    let tmp = TempDir::new("thoron-common-oserror-").unwrap();
    let absent = tmp.path().join("absent");
    let real = fs::read(&absent).unwrap_err();
    assert_eq!(
        open_error(&real, "absent").message,
        "[Errno 2] No such file or directory: 'absent'"
    );
    let listing = fs::read_dir(&absent).unwrap_err();
    let shown = os_error(&listing, "absent");
    assert_eq!(shown.class, "FileNotFoundError");
    if cfg!(windows) {
        assert_eq!(
            shown.message,
            "[WinError 3] The system cannot find the path specified: 'absent'"
        );
    } else {
        assert_eq!(shown.message, "[Errno 2] No such file or directory: 'absent'");
    }
    let folder = fs::read(tmp.path()).unwrap_err();
    if cfg!(windows) {
        assert_eq!(open_error(&folder, "x").message, "[Errno 13] Permission denied: 'x'");
    } else {
        assert_eq!(open_error(&folder, "x").message, "[Errno 21] Is a directory: 'x'");
    }
}

/// From qa's argparse copy, whose float() this module's replaced.
#[test]
fn test_floats_as_python_reads_them() {
    assert_eq!(float(" 2.5 "), Some(2.5));
    assert_eq!(float("1_000.5"), Some(1000.5));
    assert_eq!(float("inf"), Some(f64::INFINITY));
    assert!(float("nan").unwrap().is_nan());
    assert_eq!(float("1__0"), None);
    assert_eq!(float("x"), None);
    assert_eq!(float(""), None);
}
