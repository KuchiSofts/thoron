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

// --- Python 3.12.8's own answers ----------------------------------------------------------------------------------

/// `token(x)`: "n" for a NaN, "-0" for -0.0, else `repr(x)`.
fn token(x: f64) -> String {
    if x.is_nan() {
        "n".into()
    } else if x == 0.0 && x.is_sign_negative() {
        "-0".into()
    } else {
        float_repr(x)
    }
}

fn short_hash(text: &str) -> String {
    crate::sha256::hex(&crate::sha256::digest(text.as_bytes()))[..16].to_string()
}

/// The lists of `make(seed)` (Python):
///
/// ```text
/// POOL = [float('nan'), -0.0, 0.0, 1.0, -1.0, 2.5, float('inf'), float('-inf')]
/// def make(seed):
///     r = random.Random(seed)
///     n = r.randrange(3000) if seed % 5 == 0 else r.randrange(200)
///     out = []
///     while len(out) < n:
///         kind = r.randrange(5)
///         if kind == 0:
///             out.append(r.choice(POOL))
///         elif kind == 1:
///             start = r.randrange(100)
///             out.extend(float(start + i) for i in range(r.randrange(80)))
///         elif kind == 2:
///             start = r.randrange(100)
///             out.extend(float(start - i) for i in range(r.randrange(80)))
///         else:
///             out.append(float(r.randrange(30)))
///     return out[:n]
/// ```
fn make(seed: i64) -> Vec<f64> {
    const POOL: [f64; 8] = [f64::NAN, -0.0, 0.0, 1.0, -1.0, 2.5, f64::INFINITY, f64::NEG_INFINITY];
    let mut r = crate::pyrandom::Random::new(seed);
    let n = if seed % 5 == 0 {
        r.randrange(3000)
    } else {
        r.randrange(200)
    };
    let mut out = Vec::new();
    while out.len() < n {
        match r.randrange(5) {
            0 => out.push(*r.choice(&POOL)),
            1 => {
                let start = r.randrange(100) as f64;
                out.extend((0..r.randrange(80)).map(|i| start + i as f64));
            }
            2 => {
                let start = r.randrange(100) as f64;
                out.extend((0..r.randrange(80)).map(|i| start - i as f64));
            }
            _ => out.push(r.randrange(30) as f64),
        }
    }
    out.truncate(n);
    out
}

#[test]
fn sorted_keeps_pythons_order_of_equal_values_and_nans() {
    // sha256(' '.join(token(x) for x in sorted(make(seed))))[:16], seeds 0 to 59
    let python = [
        "5bca2b2661eea79c",
        "bfde0bceb5f1eb17",
        "610781b49515f9e8",
        "7e3a4bc8fb4c15fa",
        "f9ed4c740c1d1cf4",
        "1ffca66b5473209f",
        "33ff641deb79ddb5",
        "3d921c34591e66e9",
        "0a0b08d2ca382dc1",
        "3db4ab51cd78f8d9",
        "1358d78af9cae79c",
        "90e433bfa6475719",
        "802c089b3c414e11",
        "65b5b8322661f8fc",
        "5cf171ae3124a841",
        "8257b435e83caf62",
        "fdff47bb904a7ec1",
        "9155e5ab06deb4c8",
        "c395a5b37b74b3f8",
        "5ffee7e0d8b8e12b",
        "d79fbecf961db220",
        "e8104a7afb1029ad",
        "27ec04431c2d64ac",
        "b137826ce27f25be",
        "fb54ba774064719a",
        "ed3eaaf228dc6308",
        "e156e03817bdcc70",
        "10184ff6386691a0",
        "a2bdd142e9b454cb",
        "741101b26880b938",
        "1c61234564addb74",
        "3a95877531aac12c",
        "3409506f29d018e7",
        "0fb0511df669b901",
        "f01250c4d585ed60",
        "84b3d0afc7c631a3",
        "a21e7e7cbb13a4e7",
        "ab5f5ae7abf3432d",
        "a9b16d4da13334be",
        "4411b754cf3fa13d",
        "3d0feba8d942c4d8",
        "3e7120260c138457",
        "eeed300d7abd72b7",
        "7a84d8fc59cc0eb8",
        "25aa316fa1a1627f",
        "e320de3ad6e1d0ec",
        "264f0759e00a2b3a",
        "0c493b651c12a917",
        "f311d6f70d7eb0a9",
        "cf84d21e55cf1c63",
        "b8d9de09bcd00f36",
        "a7ba510095809f45",
        "5c13bc56df1b46d2",
        "ac161a77ac3e1536",
        "4dbd89a12d12374a",
        "d4503b35587a8041",
        "f4102be46c36e9e6",
        "39d722ca16a03afc",
        "c98f46344b17be1b",
        "d8bc8448286a5cf4",
    ];
    for (seed, want) in python.iter().enumerate() {
        let got: Vec<String> = sorted(&make(seed as i64)).into_iter().map(token).collect();
        assert_eq!(short_hash(&got.join(" ")), *want, "seed {seed}");
    }
    // -0.0 and 0.0 are equal to `<`: they keep their order, as in Python
    let got: Vec<String> = sorted(&[0.0, -0.0, 1.0, -0.0, 0.0]).into_iter().map(token).collect();
    assert_eq!(got, ["0.0", "-0", "-0", "0.0", "1.0"]);
    assert_eq!(token(median(&[0.0, -0.0, 5.0]).unwrap_or(1.0)), "-0");
    assert_eq!(token(median(&[-0.0, 0.0, -5.0]).unwrap_or(1.0)), "-0");
    assert_eq!(token(median(&[f64::NAN, 1.0, 2.0]).unwrap_or(0.0)), "1.0");
    assert_eq!(token(median(&[1.0, f64::NAN, 0.5]).unwrap_or(0.0)), "n");
}

#[test]
fn median_is_statistics_medians() {
    // token(statistics.median(make(seed))), seeds 0 to 59
    let python = [
        "57.0", "25.0", "14.5", "75.5", "-6.5", "74.0", "85.5", "101.5", "65.5", "24.5", "19.0", "67.0", "24.0",
        "87.0", "81.0", "41.0", "27.0", "100.0", "17.5", "-6.0", "3.0", "49.5", "20.0", "83.0", "n", "50.0", "103.0",
        "33.0", "82.5", "76.0", "69.5", "3.0", "27.0", "52.5", "14.0", "109.0", "59.5", "31.0", "33.0", "51.0", "69.0",
        "59.0", "70.0", "85.0", "41.0", "-4.0", "88.0", "47.5", "12.5", "47.0", "79.0", "52.0", "48.0", "63.0", "44.0",
        "37.0", "39.0", "70.5", "40.5", "113.0",
    ];
    for (seed, want) in python.iter().enumerate() {
        assert_eq!(
            token(median(&make(seed as i64)).unwrap_or(f64::NAN)),
            *want,
            "seed {seed}"
        );
    }
}

#[test]
fn float_repr_takes_the_even_digit_of_an_exact_tie() {
    // (x, repr(x)) from Python
    let cases = [
        (2f64.powi(46) + 0.125, "70368744177664.12"),
        (2f64.powi(46) + 0.375, "70368744177664.38"),
        (2f64.powi(47) + 0.25, "140737488355328.25"),
        (2f64.powi(47) + 0.75, "140737488355328.75"),
        (2f64.powi(53) + 2.0, "9007199254740994.0"),
        (68109630502961.0 / 32.0, "2128425953217.5312"),
        (255070884755961.0 / 16.0, "15941930297247.562"),
        (2f64.powi(60) + 256.0, "1.1529215046068472e+18"),
        (1e23, "1e+23"),
        (5e-324, "5e-324"),
        (1.5e-323, "1.5e-323"),
    ];
    for (x, want) in cases {
        assert_eq!(float_repr(x), want, "{x:e}");
        assert_eq!(float_repr(-x), format!("-{want}"), "{x:e}");
    }
}

#[test]
fn float_repr_is_pythons_for_random_doubles() {
    // reprs(seed) from Python, seeds 0 to 3:
    //
    //     r = random.Random(seed); out = []
    //     for _ in range(4000):
    //         x = struct.unpack('<d', r.randbytes(8))[0]
    //         if x != x or x in (inf, -inf): continue
    //         out.append(repr(x))
    //     for e in range(30, 80):
    //         for _ in range(40):
    //             m = int.from_bytes(r.randbytes(7), 'little') & ((1 << 52) - 1) | (1 << 52)
    //             out.append(repr(m * 2.0 ** (e - 52)))
    //     sha256(' '.join(out))[:16]
    let python = [
        "b329481ed2032316",
        "d5876d9f08a27c8a",
        "80e9f073d3a86658",
        "7be4e0889a81a39c",
    ];
    for (seed, want) in python.iter().enumerate() {
        let mut r = crate::pyrandom::Random::new(seed as i64);
        let mut out = Vec::new();
        for _ in 0..4000 {
            let bytes: [u8; 8] = r.randbytes(8).try_into().unwrap_or_default();
            let x = f64::from_le_bytes(bytes);
            if x.is_finite() {
                out.push(float_repr(x));
            }
        }
        for e in 30..80 {
            for _ in 0..40 {
                let mut bytes = r.randbytes(7);
                bytes.push(0);
                let m = u64::from_le_bytes(bytes.try_into().unwrap_or_default()) & ((1 << 52) - 1) | (1 << 52);
                out.push(float_repr(m as f64 * 2f64.powi(e - 52)));
            }
        }
        assert_eq!(short_hash(&out.join(" ")), *want, "seed {seed}");
    }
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
    // Python reads 4300 digits (underscores not counted, leading zeros counted) and refuses 4301
    assert!(int(&"1".repeat(4300)).is_some());
    assert!(int(&format!("{}1", "1_".repeat(4299))).is_some());
    assert_eq!(int(&"1".repeat(4301)), None);
    assert_eq!(int(&format!("-{}", "1".repeat(4301))), None);
    assert_eq!(int(&format!(" {}", "0".repeat(4301))), None);
    assert_eq!(int(&format!("{}1", "1_".repeat(4300))), None);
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
    // a NUL in the name is Python's ValueError, before the system is asked
    let nul = fs::File::open("a\0b").unwrap_err();
    let want = if cfg!(windows) {
        "ValueError: embedded null character"
    } else {
        "ValueError: embedded null byte"
    };
    assert_eq!(open_error(&nul, "a\0b").to_string(), want);
}

/// open()'s errors on Windows for each case a test can make, as Python 3.12.8 raised them there (its words for the
/// errno are the C runtime's, the errno the C runtime's `_dosmaperr` of Windows' error).
#[cfg(windows)]
#[test]
fn open_errors_on_windows_are_python_s() {
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = TempDir::new("thoron-common-open-").unwrap();
    let at = |name: &str| tmp.path().join(name);
    fs::write(at("file"), "x").unwrap();
    fs::create_dir(at("folder")).unwrap();
    fs::write(at("readonly"), "x").unwrap();
    let mut readonly = fs::metadata(at("readonly")).unwrap().permissions();
    readonly.set_readonly(true);
    fs::set_permissions(at("readonly"), readonly.clone()).unwrap();
    fs::write(at("locked"), "x").unwrap();
    let _held = OpenOptions::new().read(true).share_mode(0).open(at("locked")).unwrap();
    let read = |name: &str| File::open(at(name)).unwrap_err();
    let write = |name: &str| File::create(at(name)).unwrap_err();
    let long = "a".repeat(300);
    let deep = format!(
        r"\\?\{}{}",
        tmp.path().join("b".repeat(200)).display(),
        format!(r"\{}", "c".repeat(200)).repeat(170)
    );
    let cases: Vec<(&str, io::Error, &str, &str)> = vec![
        (
            "missing file",
            read("missing"),
            "missing",
            "FileNotFoundError: [Errno 2] No such file or directory: 'missing'",
        ),
        (
            "missing folder",
            read(r"nofolder\x"),
            r"nofolder\x",
            r"FileNotFoundError: [Errno 2] No such file or directory: 'nofolder\\x'",
        ),
        (
            "missing folder, write",
            write(r"nofolder\x"),
            r"nofolder\x",
            r"FileNotFoundError: [Errno 2] No such file or directory: 'nofolder\\x'",
        ),
        (
            "a folder",
            read("folder"),
            "folder",
            "PermissionError: [Errno 13] Permission denied: 'folder'",
        ),
        (
            "a folder, write",
            write("folder"),
            "folder",
            "PermissionError: [Errno 13] Permission denied: 'folder'",
        ),
        (
            "access denied",
            write("readonly"),
            "readonly",
            "PermissionError: [Errno 13] Permission denied: 'readonly'",
        ),
        (
            "name too long",
            read(&long),
            "n",
            "OSError: [Errno 22] Invalid argument: 'n'",
        ),
        (
            "name too long, write",
            write(&long),
            "n",
            "OSError: [Errno 22] Invalid argument: 'n'",
        ),
        (
            "path too long",
            File::open(&deep).unwrap_err(),
            "p",
            "FileNotFoundError: [Errno 2] No such file or directory: 'p'",
        ),
        (
            "invalid name",
            read("a<b"),
            "a<b",
            "OSError: [Errno 22] Invalid argument: 'a<b'",
        ),
        (
            "invalid name, write",
            write("a<b"),
            "a<b",
            "OSError: [Errno 22] Invalid argument: 'a<b'",
        ),
        (
            "invalid name ?",
            read("a?b"),
            "a?b",
            "OSError: [Errno 22] Invalid argument: 'a?b'",
        ),
        (
            "sharing violation",
            read("locked"),
            "locked",
            "PermissionError: [Errno 13] Permission denied: 'locked'",
        ),
        (
            "a file in the way",
            read(r"file\x"),
            r"file\x",
            r"FileNotFoundError: [Errno 2] No such file or directory: 'file\\x'",
        ),
        (
            "a file in the way, write",
            write(r"file\x"),
            r"file\x",
            r"FileNotFoundError: [Errno 2] No such file or directory: 'file\\x'",
        ),
        (
            "exists, exclusive",
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(at("file"))
                .unwrap_err(),
            "file",
            "FileExistsError: [Errno 17] File exists: 'file'",
        ),
        (
            "empty name",
            File::open("").unwrap_err(),
            "",
            "FileNotFoundError: [Errno 2] No such file or directory: ''",
        ),
        (
            "NUL in name",
            File::open("a\0b").unwrap_err(),
            "a\0b",
            "ValueError: embedded null character",
        ),
    ];
    for (label, error, name, want) in cases {
        assert_eq!(open_error(&error, name).to_string(), want, "{label}: {error:?}");
    }
    // on Windows this only clears the read-only attribute, so the folder can be removed
    #[allow(clippy::permissions_set_readonly_false)]
    readonly.set_readonly(false);
    fs::set_permissions(at("readonly"), readonly).unwrap();
}

/// Every Windows error the C runtime names, and its ranges, as its `_dosmaperr` maps them (ucrt/misc/errno.cpp of
/// the Windows SDK) and as Python then words them (the C runtime's `_sys_errlist`, which `os.strerror` gave).
#[cfg(windows)]
#[test]
fn every_windows_error_open_can_meet_maps_as_the_c_runtime_maps_it() {
    use std::io;
    let table: [(i32, &str); 53] = [
        (1, "OSError: [Errno 22] Invalid argument"),
        (2, "FileNotFoundError: [Errno 2] No such file or directory"),
        (3, "FileNotFoundError: [Errno 2] No such file or directory"),
        (4, "OSError: [Errno 24] Too many open files"),
        (5, "PermissionError: [Errno 13] Permission denied"),
        (6, "OSError: [Errno 9] Bad file descriptor"),
        (7, "OSError: [Errno 12] Not enough space"),
        (8, "OSError: [Errno 12] Not enough space"),
        (9, "OSError: [Errno 12] Not enough space"),
        (10, "OSError: [Errno 7] Arg list too long"),
        (11, "OSError: [Errno 8] Exec format error"),
        (12, "OSError: [Errno 22] Invalid argument"),
        (13, "OSError: [Errno 22] Invalid argument"),
        (14, "OSError: [Errno 22] Invalid argument"),
        (15, "FileNotFoundError: [Errno 2] No such file or directory"),
        (16, "PermissionError: [Errno 13] Permission denied"),
        (17, "OSError: [Errno 18] Improper link"),
        (18, "FileNotFoundError: [Errno 2] No such file or directory"),
        (19, "PermissionError: [Errno 13] Permission denied"),
        (32, "PermissionError: [Errno 13] Permission denied"),
        (33, "PermissionError: [Errno 13] Permission denied"),
        (36, "PermissionError: [Errno 13] Permission denied"),
        (37, "OSError: [Errno 22] Invalid argument"),
        (53, "FileNotFoundError: [Errno 2] No such file or directory"),
        (65, "PermissionError: [Errno 13] Permission denied"),
        (67, "FileNotFoundError: [Errno 2] No such file or directory"),
        (80, "FileExistsError: [Errno 17] File exists"),
        (82, "PermissionError: [Errno 13] Permission denied"),
        (83, "PermissionError: [Errno 13] Permission denied"),
        (87, "OSError: [Errno 22] Invalid argument"),
        (89, "BlockingIOError: [Errno 11] Resource temporarily unavailable"),
        (108, "PermissionError: [Errno 13] Permission denied"),
        (109, "BrokenPipeError: [Errno 32] Broken pipe"),
        (112, "OSError: [Errno 28] No space left on device"),
        (114, "OSError: [Errno 9] Bad file descriptor"),
        (123, "OSError: [Errno 22] Invalid argument"),
        (128, "ChildProcessError: [Errno 10] No child processes"),
        (129, "ChildProcessError: [Errno 10] No child processes"),
        (130, "OSError: [Errno 9] Bad file descriptor"),
        (131, "OSError: [Errno 22] Invalid argument"),
        (132, "PermissionError: [Errno 13] Permission denied"),
        (145, "OSError: [Errno 41] Directory not empty"),
        (158, "PermissionError: [Errno 13] Permission denied"),
        (161, "FileNotFoundError: [Errno 2] No such file or directory"),
        (164, "BlockingIOError: [Errno 11] Resource temporarily unavailable"),
        (167, "PermissionError: [Errno 13] Permission denied"),
        (183, "FileExistsError: [Errno 17] File exists"),
        (188, "OSError: [Errno 8] Exec format error"),
        (202, "OSError: [Errno 8] Exec format error"),
        (206, "FileNotFoundError: [Errno 2] No such file or directory"),
        (215, "BlockingIOError: [Errno 11] Resource temporarily unavailable"),
        (1113, "OSError: [Errno 42] Illegal byte sequence"),
        (1816, "OSError: [Errno 12] Not enough space"),
    ];
    for (code, want) in table {
        let error = io::Error::from_raw_os_error(code);
        assert_eq!(
            open_error(&error, "f").to_string(),
            format!("{want}: 'f'"),
            "Windows error {code}"
        );
    }
    // what the table does not name is EINVAL
    for code in [203, 267, 1920, 10054] {
        let error = io::Error::from_raw_os_error(code);
        assert_eq!(
            open_error(&error, "f").to_string(),
            "OSError: [Errno 22] Invalid argument: 'f'"
        );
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

#[test]
fn casefold_is_pythons_for_every_character() {
    // sha256(''.join(chr(c).casefold() for c in range(0x110000) if not 0xd800 <= c < 0xe000).encode())
    let all: String = (0..0x110000u32)
        .filter_map(char::from_u32)
        .map(|c| casefold(&c.to_string()))
        .collect();
    assert_eq!(
        crate::sha256::hex(&crate::sha256::digest(all.as_bytes())),
        "0b6a26871128d7c8ad48627484bd71d3270ab34d7ffdd4539299ea376e8792d5"
    );
    assert_eq!(casefold("Straße ΣΑΣ ﬃ"), "strasse σασ ffi");
    assert_eq!(casefold("\u{ab70}\u{13f8}"), "\u{13a0}\u{13f0}");
}

#[test]
fn path_mkdir_is_pathlibs() {
    let tmp = TempDir::new("thoron-common-mkdir-").unwrap();
    let deep = tmp.path().join("a").join("b");
    assert_eq!(
        path_mkdir(&deep, true, false, false).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    path_mkdir(&deep, true, true, true).unwrap();
    assert!(deep.is_dir());
    path_mkdir(&deep, true, true, true).unwrap();
    assert_eq!(
        path_mkdir(&deep, true, true, false).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
}

/// The DACL of a folder as Windows keeps it, in SDDL.
#[cfg(windows)]
fn dacl_of(path: &std::path::Path) -> String {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "advapi32")]
    extern "system" {
        fn GetFileSecurityW(name: *const u16, what: u32, sd: *mut u8, length: u32, needed: *mut u32) -> i32;
        fn ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd: *const u8,
            revision: u32,
            what: u32,
            text: *mut *mut u16,
            length: *mut u32,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }
    const DACL: u32 = 4;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut needed = 0u32;
    // SAFETY: a NUL-terminated path; with no buffer the call only says how many bytes it needs
    unsafe { GetFileSecurityW(wide.as_ptr(), DACL, std::ptr::null_mut(), 0, &mut needed) };
    let mut sd = vec![0u8; needed as usize];
    // SAFETY: `sd` has the `needed` bytes the call asked for
    let got = unsafe { GetFileSecurityW(wide.as_ptr(), DACL, sd.as_mut_ptr(), needed, &mut needed) };
    assert_ne!(got, 0, "{}", std::io::Error::last_os_error());
    let mut text: *mut u16 = std::ptr::null_mut();
    let mut length = 0u32;
    // SAFETY: `sd` holds the descriptor GetFileSecurityW wrote; the string the call allocates is freed below
    let made =
        unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(sd.as_ptr(), 1, DACL, &mut text, &mut length) };
    assert_ne!(made, 0, "{}", std::io::Error::last_os_error());
    // SAFETY: `text` points at `length` UTF-16 units (its NUL among them) the call allocated
    let units = unsafe { std::slice::from_raw_parts(text, length as usize) };
    let sddl = String::from_utf16_lossy(units).trim_end_matches('\0').to_string();
    // SAFETY: allocated by the call above with LocalAlloc, not used after this
    unsafe { LocalFree(text.cast()) };
    sddl
}

#[cfg(windows)]
#[test]
fn mkdtemp_and_private_folders_are_owner_only_as_pythons() {
    // Python 3.12.8: tempfile.mkdtemp() and Path.mkdir(mode=0o700) on Windows, read back the same way
    let tmp = TempDir::new("thoron-common-private-").unwrap();
    let made = mkdtemp("x-", Some(tmp.path())).unwrap();
    assert_eq!(dacl_of(&made), "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)");
    let private = tmp.path().join("p");
    mkdir_private(&private).unwrap();
    assert_eq!(dacl_of(&private), "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)");
    let plain = tmp.path().join("q");
    path_mkdir(&plain, false, false, false).unwrap();
    assert_ne!(dacl_of(&plain), "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;OW)");
}

#[test]
fn sort_reverse_and_sort_by_key_keep_pythons_order() {
    // h(' '.join(str(i) for i, _ in sorted(enumerate(make(seed)), key=lambda p: p[1], reverse=True))), and the
    // same without reverse, seeds 0 to 39
    let reversed = [
        "9048800a1524c89c",
        "cd6561c2ad99bd56",
        "f5831f41471a23a7",
        "b48f4230e4e0a39d",
        "ef85873b2940ab11",
        "dac8def9b1ea0bd1",
        "55bf40767065d1f5",
        "a8b6649319dbcbf7",
        "e4eff170ca9f4ed8",
        "f99c2fb937f9715e",
        "e9f057829a2ec862",
        "02fbc82a8e9912e6",
        "fcc04feb8161c821",
        "3ced31d1c6a7d0dd",
        "6e3c203ff08c4eb9",
        "ff146eff1bd3e0ef",
        "cdcbffa5fa6ee045",
        "38ae39c6bb87a8fc",
        "af304237cdeb4f14",
        "4f47d309f90099dc",
        "26b7e11ad16ed5aa",
        "05739d4d160ff37c",
        "99c046ee6d698d65",
        "ddc53056a2371b07",
        "f00202d8a01ad2a7",
        "7b7f7116a8a8451a",
        "881b7dc06a9e11a3",
        "2aca5bd7c7cb732a",
        "28850c84c158c66c",
        "1e1e21974e40d83f",
        "5b35a068acb51aab",
        "1fba13b4a925f3bb",
        "3df5bfc1b6c4538a",
        "0ec2c3f1fb6a2503",
        "7a9a188f3bc440ed",
        "c889cc7f035edffb",
        "db3ad65684125d8f",
        "6cc4f7ec4d779bc5",
        "d80a577ae1a36a98",
        "330e7b4cc997b7e0",
    ];
    let keyed = [
        "927878bc3f94585b",
        "05060d2094c7e99a",
        "79f2045a4814b6fc",
        "b23e3469cb7062be",
        "119f2bf8340801c0",
        "646b9a7c0e191333",
        "193d2a700affc366",
        "fba73c0f478900bd",
        "c5128aba26bd37aa",
        "2c6209ca48cd352b",
        "1d3c66d13ca2dffa",
        "3255b54d9e7e29dc",
        "d60fce82c9c6bd45",
        "b344867ad2190b7a",
        "357bfff2b3673d7a",
        "c7c5f281e9c3a372",
        "71f4f9765330954e",
        "27dd36ebea9d3320",
        "266a534616a00103",
        "71c5b36abd9538c8",
        "0b9c6c85353454f2",
        "f714bef4436cf21c",
        "892be6d4d0e3cdf8",
        "1facef21077bad57",
        "ea09c070f498aee2",
        "b1c4c0cef355cd34",
        "b2446754b9645547",
        "e2b6a09a4ae8469d",
        "5d00038f84c133ea",
        "3706f80dcead1486",
        "e2a781c16e1f31b4",
        "07e338336e6b4f8d",
        "2ea69d6661fa5140",
        "4e6072d63d6de487",
        "eca15d0436c318c0",
        "023f633dcbcffa7e",
        "056dec442db83007",
        "8efa2c4ebc572efa",
        "b4901ee399d3efc9",
        "3c663600db557958",
    ];
    let order = |reverse: bool, seed: usize| {
        let mut items: Vec<(usize, f64)> = make(seed as i64).into_iter().enumerate().collect();
        crate::pysort::sort_by_key(&mut items, |p| p.1, |a, b| a < b, reverse);
        let indexes: Vec<String> = items.iter().map(|(i, _)| i.to_string()).collect();
        short_hash(&indexes.join(" "))
    };
    for seed in 0..40 {
        assert_eq!(order(true, seed), reversed[seed], "reverse, seed {seed}");
        assert_eq!(order(false, seed), keyed[seed], "seed {seed}");
        // sort_reverse of the pairs, compared by their values only, is the same as the keyed one
        let mut items: Vec<(usize, f64)> = make(seed as i64).into_iter().enumerate().collect();
        crate::pysort::sort_reverse(&mut items, |a, b| a.1 < b.1);
        let indexes: Vec<String> = items.iter().map(|(i, _)| i.to_string()).collect();
        assert_eq!(
            short_hash(&indexes.join(" ")),
            reversed[seed],
            "sort_reverse, seed {seed}"
        );
    }
}

#[test]
fn ints_and_floats_compare_exactly_as_in_python() {
    // (i < x, x < i, i == x) as Python 3.12 gave them
    let top = i128::MAX;
    let cases: [(i128, f64, &str); 16] = [
        ((1 << 53) + 1, 9007199254740992.0, "010"),
        ((1 << 53) + 1, 9007199254740994.0, "100"),
        (-(1 << 53) - 1, -9007199254740992.0, "100"),
        (5, 5.0, "001"),
        (5, 5.5, "100"),
        (-5, -5.5, "010"),
        (-6, -5.5, "100"),
        (top, 1.7e38, "010"),
        (top, 1.7014118346046923e38, "100"),
        (top, f64::INFINITY, "100"),
        (i128::MIN, -1.7014118346046923e38, "001"),
        (i128::MIN, -1.701412004745876e38, "010"),
        (0, -0.0, "001"),
        (1, f64::NAN, "000"),
        (-1, f64::NEG_INFINITY, "010"),
        (10i128.pow(30), 1e30, "100"),
    ];
    for (int, x, want) in cases {
        let (i, f) = (Number::Int(int), Number::Float(x));
        let got = format!(
            "{}{}{}",
            u8::from(num_lt(i, f)),
            u8::from(num_lt(f, i)),
            u8::from(num_eq(i, f))
        );
        assert_eq!(got, want, "({int}, {x:?})");
        assert_eq!(num_eq(f, i), num_eq(i, f));
    }
    // statistics.median of ints and floats: the middle one as it is, else the halved sum as a float
    let big = (1i128 << 60) + 1;
    let median = |values: &[Number]| median_of(values).map(|m| (float_repr(m.as_f64()), matches!(m, Number::Int(_))));
    let (i, f) = (Number::Int, Number::Float);
    assert_eq!(median(&[i(1), f(2.5), i(big), i(3)]), Some(("2.75".into(), false)));
    assert_eq!(
        median(&[i(big), i(big + 1)]),
        Some(("1.152921504606847e+18".into(), false))
    );
    assert_eq!(
        median(&[i(1 << 60), i(big), f(0.5), f(-0.0)]),
        Some(("5.764607523034235e+17".into(), false))
    );
    assert_eq!(median(&[i(3), f(1.0), i(2)]), Some(("2.0".into(), true)));
    assert_eq!(median(&[]), None);
}

#[test]
fn file_times_are_st_mtime_s() {
    use std::time::{Duration, UNIX_EPOCH};
    // Python: 1700000000 + 123456700 * 1e-9, and -2 + 999999900 * 1e-9 (1.0000001 s before 1970)
    assert_eq!(
        float_repr(st_time(UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700))),
        "1700000000.1234567"
    );
    assert_eq!(
        float_repr(st_time(UNIX_EPOCH - Duration::new(1, 100))),
        "-1.0000000999999998"
    );
    assert_eq!(float_repr(st_time(UNIX_EPOCH - Duration::new(3, 0))), "-3.0");
    assert_eq!(float_repr(st_time(UNIX_EPOCH)), "0.0");
}

#[test]
fn dates_are_times_and_calendars_as_python_gives_them() {
    // time.gmtime(t)[:6] and email.utils.formatdate(t, usegmt=True), Python 3.12
    type Parts = (i64, u32, u32, u32, u32, u32);
    let cases: [(i64, Parts, &str); 4] = [
        (0, (1970, 1, 1, 0, 0, 0), "Thu, 01 Jan 1970 00:00:00 GMT"),
        (-1, (1969, 12, 31, 23, 59, 59), "Wed, 31 Dec 1969 23:59:59 GMT"),
        (951_782_400, (2000, 2, 29, 0, 0, 0), "Tue, 29 Feb 2000 00:00:00 GMT"),
        (1_796_299_200, (2026, 12, 3, 12, 0, 0), "Thu, 03 Dec 2026 12:00:00 GMT"),
    ];
    for (seconds, parts, header) in cases {
        assert_eq!(gmtime(seconds), parts, "{seconds}");
        assert_eq!(formatdate_gmt(seconds), header, "{seconds}");
    }
    assert_eq!(gmtime(253_402_300_799), (9999, 12, 31, 23, 59, 59));
    // calendar.timegm((y, m, d, 0, 0, 0)) // 86400
    assert_eq!(days_from_civil(1, 1, 1), -719_162);
    assert_eq!(days_from_civil(9999, 12, 31), 2_932_896);
    assert_eq!(days_from_civil(2000, 2, 29), 11_016);
}

#[test]
fn mkdir_names_the_folder_os_mkdir_failed_on() {
    // Path(file / "a" / "b").mkdir(parents=True, exist_ok=True): Windows says the path is not found up to the
    // file, which is then refused as a folder (FileExistsError naming the file); Linux refuses at once
    // (NotADirectoryError naming the whole path)
    let tmp = TempDir::new("thoron-mkdir-").unwrap();
    let file = tmp.path().join("file.txt");
    fs::write(&file, b"x").unwrap();
    let wanted = file.join("a").join("b");
    let (error, at) = mkdir_at(&wanted, false, true, true).unwrap_err();
    if cfg!(windows) {
        assert_eq!(at, file);
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    } else {
        assert_eq!(at, wanted);
    }
    // made with its parents, and again without an error
    let deep = tmp.path().join("x").join("y");
    mkdir_at(&deep, false, true, true).unwrap();
    assert!(deep.is_dir());
    mkdir_at(&deep, false, true, true).unwrap();
    let (_, at) = mkdir_at(&deep, false, true, false).unwrap_err();
    assert_eq!(at, deep);
}

#[test]
fn max_and_min_keep_pythons_first_and_its_nan() {
    // repr(max(v)), repr(min(v)) as Python 3.12 gave them
    let n = f64::NAN;
    let cases: [(&[f64], &str, &str); 5] = [
        (&[n, 1.0, 2.0], "n", "n"),
        (&[1.0, n, 2.0], "2.0", "1.0"),
        (&[0.0, -0.0], "0.0", "0.0"),
        (&[-0.0, 0.0], "-0", "-0"),
        (&[3.0, 1.0, 2.0], "3.0", "1.0"),
    ];
    for (values, most, least) in cases {
        assert_eq!(token(max(values).unwrap()), most, "{values:?}");
        assert_eq!(token(min(values).unwrap()), least, "{values:?}");
    }
    assert_eq!(max(&[]), None);
    assert_eq!(min(&[]), None);
}

// --- Python's str of an OS string, and back -----------------------------------------------------------------------

/// `os.fsdecode` and `os.fsencode` as Python 3.12 has them: Windows' UTF-16 with a lone surrogate kept; elsewhere
/// UTF-8 with each byte that is not UTF-8 as U+DC80 to U+DCFF, and back to the same OS string.
#[test]
fn texts_of_os_strings_are_python_s_and_go_back_unchanged() {
    use crate::pyjson::Text;
    use std::ffi::OsString;
    #[cfg(windows)]
    let odd = {
        use std::os::windows::ffi::OsStringExt;
        // "a", a lone low surrogate, "b", a pair (U+1F600), a lone high surrogate
        OsString::from_wide(&[0x61, 0xDC80, 0x62, 0xD83D, 0xDE00, 0xD800])
    };
    #[cfg(windows)]
    let points: Vec<u32> = vec![0x61, 0xDC80, 0x62, 0x1F600, 0xD800];
    #[cfg(not(windows))]
    let odd = {
        use std::os::unix::ffi::OsStringExt;
        // "a", the byte 0x80, "b", U+1F600 in UTF-8, the byte 0xFF
        OsString::from_vec(vec![0x61, 0x80, 0x62, 0xF0, 0x9F, 0x98, 0x80, 0xFF])
    };
    #[cfg(not(windows))]
    let points: Vec<u32> = vec![0x61, 0xDC80, 0x62, 0x1F600, 0xDCFF];
    let text = Text::from_os(&odd);
    assert_eq!(text.code_points().collect::<Vec<_>>(), points);
    assert_eq!(text.to_os(), odd);
    // on stderr (backslashreplace) a lone surrogate is its escape
    let shown = text.backslashreplace();
    assert!(shown.starts_with("a\\udc80b\u{1f600}"), "{shown}");
    assert_eq!(Text::from_os(&OsString::from("caf\u{e9}")), Text::from("caf\u{e9}"));
    assert_eq!(Text::from("caf\u{e9}").to_os(), OsString::from("caf\u{e9}"));
    assert_eq!(Text::from("plain").backslashreplace(), "plain");
}

/// The OSErrors of a file named by Python's str: the name's repr with its lone surrogate, as Python shows it.
#[test]
fn os_errors_name_a_file_whose_name_is_not_unicode() {
    use crate::pyjson::Text;
    use std::io;
    let name = Text::from_code_points([0x78, 0xDC80]);
    let missing = io::Error::from_raw_os_error(if cfg!(windows) { 3 } else { 2 });
    let opened = open_error_text(&missing, &name).to_string();
    assert_eq!(
        opened,
        r"FileNotFoundError: [Errno 2] No such file or directory: 'x\udc80'"
    );
    let listed = os_error_text(&missing, Some(&name)).to_string();
    if cfg!(windows) {
        assert_eq!(
            listed,
            r"FileNotFoundError: [WinError 3] The system cannot find the path specified: 'x\udc80'"
        );
    } else {
        assert_eq!(
            listed,
            r"FileNotFoundError: [Errno 2] No such file or directory: 'x\udc80'"
        );
    }
    // without a name: a socket's error
    let refused = io::Error::from_raw_os_error(if cfg!(windows) { 10061 } else { 111 });
    let shown = os_error_text(&refused, None).to_string();
    if cfg!(windows) {
        assert_eq!(
            shown,
            "ConnectionRefusedError: [WinError 10061] No connection could be made because the target machine \
             actively refused it"
        );
    } else {
        assert_eq!(shown, "ConnectionRefusedError: [Errno 111] Connection refused");
    }
}

/// A program started from here gets only the standard handles named for it, as from Python's subprocess: this
/// process's own are no longer inheritable, and a child that inherits its output still writes there.
#[cfg(windows)]
#[test]
fn test_children_get_only_their_std_handles() {
    use std::os::windows::io::AsRawHandle;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetHandleInformation(handle: *mut std::ffi::c_void, flags: *mut u32) -> i32;
    }
    crate::python::keep_std_handles_from_children();
    for handle in [std::io::stdout().as_raw_handle(), std::io::stderr().as_raw_handle()] {
        if handle.is_null() {
            continue;
        }
        let mut flags = 0u32;
        // SAFETY: a standard handle of this process and a valid out pointer.
        if unsafe { GetHandleInformation(handle, &mut flags) } != 0 {
            assert_eq!(flags & 1, 0, "the handle is still inheritable");
        }
    }
    // a child given this process's output explicitly still gets it (Rust hands it a copy made for it)
    let status = std::process::Command::new("cmd")
        .args(["/c", "exit 0"])
        .stdout(std::process::Stdio::inherit())
        .status()
        .unwrap();
    assert!(status.success());
}
