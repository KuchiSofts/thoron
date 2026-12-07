// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! JSON read and written as Python 3.12's `json` module does it: the expected texts are what Python gives. The
//! tests came with the copies this module replaced (sessions, adopt-portable, update-manifest, qa-checks, release,
//! build); each keeps its name.

use super::*;

// --- from thoron-sessions ----------------------------------------------------------------------------------------

#[test]
fn python_s_json_errors() {
    let cases = [
        ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
        (
            "{\"a\":1,}",
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        ("", "Expecting value: line 1 column 1 (char 0)"),
        (" ", "Expecting value: line 1 column 2 (char 1)"),
        ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        (
            "{1:2}",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("\"a\\x\"", "Invalid \\escape: line 1 column 3 (char 2)"),
        ("\"\\u12\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("\"\\u0041", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("[", "Expecting value: line 1 column 2 (char 1)"),
        ("nul", "Expecting value: line 1 column 1 (char 0)"),
        ("-", "Expecting value: line 1 column 1 (char 0)"),
        ("1e", "Extra data: line 1 column 2 (char 1)"),
        ("01", "Extra data: line 1 column 2 (char 1)"),
        ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
        ("{\"a\":}", "Expecting value: line 1 column 6 (char 5)"),
        ("[1,", "Expecting value: line 1 column 4 (char 3)"),
        ("tru", "Expecting value: line 1 column 1 (char 0)"),
        ("[1,\n 2,]", "Expecting value: line 2 column 4 (char 7)"),
        (
            "\u{feff}{}",
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("{\"a\":1}x", "Extra data: line 1 column 8 (char 7)"),
        ("-Inf", "Expecting value: line 1 column 1 (char 0)"),
        ("[1.]", "Expecting ',' delimiter: line 1 column 3 (char 2)"),
        ("\"\\ud800\\u12\"", "Invalid \\uXXXX escape: line 1 column 9 (char 8)"),
        ("{\"a\":1,\"b\"}", "Expecting ':' delimiter: line 1 column 11 (char 10)"),
        ("[1]  \n x", "Extra data: line 2 column 2 (char 7)"),
    ];
    for (text, want) in cases {
        let got = loads(text).map(|_| ()).unwrap_err();
        assert_eq!(got.to_string(), want, "{text:?}");
        assert_eq!(got.python_name(), "JSONDecodeError");
    }
    let deep = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(loads(&deep(2997)).is_ok());
    let error = loads(&deep(2998)).map(|_| ()).unwrap_err();
    assert_eq!(error, Error::Recursion { object: false });
    assert_eq!(
        error.to_string(),
        "maximum recursion depth exceeded while decoding a JSON array from a unicode string"
    );
    let objects = format!("{}1{}", "{\"a\":".repeat(2998), "}".repeat(2998));
    assert_eq!(
        loads(&objects).map(|_| ()).unwrap_err(),
        Error::Recursion { object: true }
    );
    let long = loads(&"9".repeat(4301)).map(|_| ()).unwrap_err();
    assert_eq!(
        long.to_string(),
        "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
         sys.set_int_max_str_digits() to increase the limit"
    );
    assert_eq!(long.python_name(), "ValueError");
    assert!(loads(&"9".repeat(4300)).is_ok());
    // a repeated key keeps its place and takes the last value; NaN and Infinity are read
    let v = loads(r#"{"a": 1, "b": 2, "a": 3, "c": [NaN, -Infinity, -0, 1e999]}"#).unwrap();
    assert_eq!(
        dumps(&v, Style::default()),
        r#"{"a": 3, "b": 2, "c": [NaN, -Infinity, 0, Infinity]}"#
    );
}

#[test]
fn python_s_json_text() {
    let floats = [
        (1e16, "1e+16"),
        (1e-5, "1e-05"),
        (0.0001, "0.0001"),
        (123.456, "123.456"),
        (1e22, "1e+22"),
        (1.5e300, "1.5e+300"),
        (-0.0, "-0.0"),
        (0.0, "0.0"),
        (1e308, "1e+308"),
        (-0.5, "-0.5"),
        (1234567890123456.0, "1234567890123456.0"),
        (12345678901234567.0, "1.2345678901234568e+16"),
        (5e-324, "5e-324"),
        (2.5, "2.5"),
        (100.0, "100.0"),
        (1e15, "1000000000000000.0"),
        (0.1 + 0.2, "0.30000000000000004"),
    ];
    for (value, want) in floats {
        assert_eq!(float_repr(value), want);
    }
    let v = loads(r#"{"a": [1, 2, {"b": null}], "c": "\u00e9\u007f\u0001\n\u2028\ud83d\ude00"}"#).unwrap();
    assert_eq!(
        dumps(&v, Style::default()),
        r#"{"a": [1, 2, {"b": null}], "c": "\u00e9\u007f\u0001\n\u2028\ud83d\ude00"}"#
    );
    assert_eq!(
        dumps(&v, Style::default().ensure_ascii(false)),
        "{\"a\": [1, 2, {\"b\": null}], \"c\": \"\u{e9}\u{7f}\\u0001\\n\u{2028}\u{1f600}\"}"
    );
    let v = loads(r#"{"a": [], "b": {}, "c": [1]}"#).unwrap();
    assert_eq!(
        dumps(&v, Style::default().indent(1).ensure_ascii(false)),
        "{\n \"a\": [],\n \"b\": {},\n \"c\": [\n  1\n ]\n}"
    );
    // a lone surrogate is kept, written as UTF-8 would write its code point, and cleaned as Python cleans it
    let lone = loads(r#""a\ud800b""#).unwrap();
    assert_eq!(lone.as_text().unwrap().as_bytes(), b"a\xed\xa0\x80b");
    assert_eq!(lone.as_text().unwrap().to_string_lossy(), "a\u{fffd}b");
    assert_eq!(lone.as_text().unwrap().utf8_replace(), b"a?b");
    // a pair held as two
    assert_eq!(
        Text::from_wtf8(b"\xed\xa0\xbd\xed\xb8\x80".to_vec()).to_string_lossy(),
        "\u{1f600}"
    );
    // Python's words for bytes that are not UTF-8
    let cases: [(&[u8], &str); 6] = [
        (
            b"\xff",
            "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte",
        ),
        (
            b"ab\xe2\x82",
            "'utf-8' codec can't decode bytes in position 2-3: unexpected end of data",
        ),
        (
            b"ab\xe2",
            "'utf-8' codec can't decode byte 0xe2 in position 2: unexpected end of data",
        ),
        (
            b"\xe2\x28\xa1",
            "'utf-8' codec can't decode byte 0xe2 in position 0: invalid continuation byte",
        ),
        (
            b"\xed\xa0\x80",
            "'utf-8' codec can't decode byte 0xed in position 0: invalid continuation byte",
        ),
        (
            b"abc\xf0\x9f\x98",
            "'utf-8' codec can't decode bytes in position 3-5: unexpected end of data",
        ),
    ];
    for (bytes, want) in cases {
        let error = std::str::from_utf8(bytes).unwrap_err();
        assert_eq!(crate::python::utf8_error(bytes, error), want);
    }
}

#[test]
fn values_are_compared_copied_and_dropped_without_recursion() {
    let deep = format!("{}{}", "[".repeat(2997), "]".repeat(2997));
    let a = loads(&deep).unwrap();
    let b = a.clone();
    assert_eq!(a, b);
    assert_eq!(dumps_bytes(&a, Style::default()), deep.as_bytes());
    // Python's == between numbers
    assert_eq!(loads("[1, true, 2.0]").unwrap(), loads("[1.0, 1, 2]").unwrap());
    assert_ne!(loads("NaN").unwrap(), loads("NaN").unwrap());
    assert_eq!(
        loads(r#"{"a": 1, "b": 2}"#).unwrap(),
        loads(r#"{"b": 2, "a": 1}"#).unwrap()
    );
}

// --- from thoron-adopt-portable ----------------------------------------------------------------------------------

#[test]
fn test_json_errors_in_python_words() {
    let bs = '\\';
    let cases: Vec<(String, &str)> = vec![
        ("".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("   ".into(), "Expecting value: line 1 column 4 (char 3)"),
        (
            "{".into(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (r#"{"a""#.into(), "Expecting ':' delimiter: line 1 column 5 (char 4)"),
        (r#"{"a":"#.into(), "Expecting value: line 1 column 6 (char 5)"),
        (r#"{"a":1"#.into(), "Expecting ',' delimiter: line 1 column 7 (char 6)"),
        (
            r#"{"a":1,"#.into(),
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        (
            r#"{"a":1,}"#.into(),
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        ("[1,]".into(), "Expecting value: line 1 column 4 (char 3)"),
        ("[1 2]".into(), "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        (
            r#""abc"#.into(),
            "Unterminated string starting at: line 1 column 1 (char 0)",
        ),
        (format!("\"a{bs}x\""), "Invalid \\escape: line 1 column 3 (char 2)"),
        (
            format!("\"{bs}u12\""),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}u12G4\""),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}ud83d{bs}u12G4\""),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        (
            format!("\"{bs}ud83d{bs}u12G4x\""),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        (
            "\"a\nb\"".into(),
            "Invalid control character at: line 1 column 3 (char 2)",
        ),
        (
            "\u{feff}{}".into(),
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("{} x".into(), "Extra data: line 1 column 4 (char 3)"),
        (
            "\n\n  [1,\n 2,, 3]".into(),
            "Expecting value: line 4 column 4 (char 11)",
        ),
        ("-".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("-x".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("01".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1.e5".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1e".into(), "Extra data: line 1 column 2 (char 1)"),
        ("1e+".into(), "Extra data: line 1 column 2 (char 1)"),
        ("nul".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("NaNa".into(), "Extra data: line 1 column 4 (char 3)"),
        ("tru".into(), "Expecting value: line 1 column 1 (char 0)"),
        ("[".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("[1".into(), "Expecting ',' delimiter: line 1 column 3 (char 2)"),
        (r#"{"a" 1}"#.into(), "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        (
            "{1:2}".into(),
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (
            format!("\"{bs}"),
            "Unterminated string starting at: line 1 column 1 (char 0)",
        ),
        (
            format!("\"{bs}u0041"),
            "Invalid \\uXXXX escape: line 1 column 3 (char 2)",
        ),
        (
            format!("\"{bs}ud83d{bs}ude00"),
            "Invalid \\uXXXX escape: line 1 column 9 (char 8)",
        ),
        ("[-]".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("[--1]".into(), "Expecting value: line 1 column 2 (char 1)"),
        ("-Infinityx".into(), "Extra data: line 1 column 10 (char 9)"),
        (
            "\"a\r\"".into(),
            "Invalid control character at: line 1 column 3 (char 2)",
        ),
        ("1.5e".into(), "Extra data: line 1 column 4 (char 3)"),
        (
            "1".repeat(4301),
            "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
             sys.set_int_max_str_digits() to increase the limit",
        ),
    ];
    for (text, words) in cases {
        assert_eq!(loads(&text).unwrap_err().to_string(), words, "{text:?}");
    }
    let compact = Style::default().separators(",", ":");
    for (text, written) in [
        (format!("\"{bs}u0041\""), "\"A\""),
        (format!("\"{bs}ud83d{bs}ude00\""), "\"\\ud83d\\ude00\""),
        ("-0".into(), "0"),
        ("[1e5,1E+2,0.5e-3]".into(), "[100000.0,100.0,0.0005]"),
    ] {
        assert_eq!(dumps(&loads(&text).unwrap(), compact), written, "{text:?}");
    }
    assert!(loads(&format!("-{}", "1".repeat(4300))).is_ok());
}

#[test]
fn test_json_nested_as_deep_as_python_reads() {
    // nothing recurses on a value any more; the room the test gave the recursive copy stays
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let nest = |n: usize, open: &str, close: &str| format!("{}1{}", open.repeat(n), close.repeat(n));
            let deepest = loads(&nest(2997, "[", "]")).unwrap();
            assert_eq!(
                dumps(&deepest, Style::default().separators(",", ":")),
                nest(2997, "[", "]")
            );
            assert_eq!(
                loads(&nest(2998, "[", "]")).unwrap_err().to_string(),
                "maximum recursion depth exceeded while decoding a JSON array from a unicode string"
            );
            assert_eq!(
                loads(&nest(2998, "{\"a\":", "}")).unwrap_err().to_string(),
                "maximum recursion depth exceeded while decoding a JSON object from a unicode string"
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn test_json_written_as_python_writes_it() {
    let compact = Style::default().separators(",", ":");
    let text = r#"{"a":1,"b":[1.5,-0.0,1e16,1e-5,0.0001,123456789012345678,1E400,-1e400,NaN,Infinity,-Infinity,-0,100.0,1.0e2,2.5e-7],"a":2}"#;
    let value = loads(text).unwrap();
    assert_eq!(
        dumps(&value, compact),
        r#"{"a":2,"b":[1.5,-0.0,1e+16,1e-05,0.0001,123456789012345678,Infinity,-Infinity,NaN,Infinity,-Infinity,0,100.0,100.0,2.5e-07]}"#
    );
    assert_eq!(
        dumps(&value, Style::default()),
        r#"{"a": 2, "b": [1.5, -0.0, 1e+16, 1e-05, 0.0001, 123456789012345678, Infinity, -Infinity, NaN, Infinity, -Infinity, 0, 100.0, 100.0, 2.5e-07]}"#
    );
    assert_eq!(
        dumps(&value, Style::default().indent(1)),
        "{\n \"a\": 2,\n \"b\": [\n  1.5,\n  -0.0,\n  1e+16,\n  1e-05,\n  0.0001,\n  123456789012345678,\n  \
         Infinity,\n  -Infinity,\n  NaN,\n  Infinity,\n  -Infinity,\n  0,\n  100.0,\n  100.0,\n  2.5e-07\n ]\n}"
    );
    let text = "\"\\ud83d\\ude00 \\ud83d x \\ude00 \u{e9} \u{fc} \u{7f} \\u0000 \\/ \\b\\f\\n\\r\\t \u{1F600}\"";
    assert_eq!(
        dumps(&loads(text).unwrap(), compact),
        "\"\\ud83d\\ude00 \\ud83d x \\ude00 \\u00e9 \\u00fc \\u007f \\u0000 / \\b\\f\\n\\r\\t \\ud83d\\ude00\""
    );
    let text = r#"{"kQy": "v", "": null, "t": true, "f": false, "nested": {"x": [], "y": {}, "z": [1, {"q": [2]}]}}"#
        .replace("kQy", "k\\u00e9y");
    let value = loads(&text).unwrap();
    assert_eq!(
        dumps(&value, compact),
        r#"{"kQy":"v","":null,"t":true,"f":false,"nested":{"x":[],"y":{},"z":[1,{"q":[2]}]}}"#
            .replace("kQy", "k\\u00e9y")
    );
    assert_eq!(dumps(&value, Style::default()), text);
    assert_eq!(
        dumps(&value, Style::default().indent(1)),
        "{\n \"k\\u00e9y\": \"v\",\n \"\": null,\n \"t\": true,\n \"f\": false,\n \"nested\": {\n  \"x\": [],\n  \
         \"y\": {},\n  \"z\": [\n   1,\n   {\n    \"q\": [\n     2\n    ]\n   }\n  ]\n }\n}"
    );
    for (value, repr) in [
        (1e16, "1e+16"),
        (1e15, "1000000000000000.0"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1.5, "1.5"),
        (100.0, "100.0"),
        (123456789.123, "123456789.123"),
        (5e-324, "5e-324"),
        (f64::MAX, "1.7976931348623157e+308"),
        (0.1, "0.1"),
        (1.0 / 3.0, "0.3333333333333333"),
        (9007199254740992.0, "9007199254740992.0"),
        (1e22, "1e+22"),
        (1e21, "1e+21"),
        (123e-20, "1.23e-18"),
        (-2.5e-5, "-2.5e-05"),
        (9999999999999998.0, "9999999999999998.0"),
        (1234567890123456.7, "1234567890123456.8"),
    ] {
        assert_eq!(float_repr(value), repr);
    }
}

// --- from thoron-update-manifest ---------------------------------------------------------------------------------

#[test]
fn python_s_words_for_what_is_not_json() {
    let read = |text: &str| loads(text).map(|_| ()).map_err(|e| e.to_string());
    // each message as Python 3.12's json.loads gives it
    for (text, want) in [
        ("", "Expecting value: line 1 column 1 (char 0)"),
        (" ", "Expecting value: line 1 column 2 (char 1)"),
        (
            "{",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        ("{\"a\"", "Expecting ':' delimiter: line 1 column 5 (char 4)"),
        ("{\"a\":", "Expecting value: line 1 column 6 (char 5)"),
        ("{\"a\":1", "Expecting ',' delimiter: line 1 column 7 (char 6)"),
        (
            "{\"a\":1,",
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        (
            "{\"a\":1,}",
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
        ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("\"a\\x\"", "Invalid \\escape: line 1 column 3 (char 2)"),
        ("\"\\u12\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("\"\\u12g4\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("[-]", "Expecting value: line 1 column 2 (char 1)"),
        ("-", "Expecting value: line 1 column 1 (char 0)"),
        ("01", "Extra data: line 1 column 2 (char 1)"),
        ("1 2", "Extra data: line 1 column 3 (char 2)"),
        ("nul", "Expecting value: line 1 column 1 (char 0)"),
        (
            "{1:2}",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
        ("[1,\n  2,\n  x]", "Expecting value: line 3 column 3 (char 11)"),
        ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        ("[", "Expecting value: line 1 column 2 (char 1)"),
        ("\"\\", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("\"\\u004", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("1e", "Extra data: line 1 column 2 (char 1)"),
        ("1.", "Extra data: line 1 column 2 (char 1)"),
        ("NaN1", "Extra data: line 1 column 4 (char 3)"),
        ("\"\\ud800\\u00\"", "Invalid \\uXXXX escape: line 1 column 9 (char 8)"),
        ("\"\\ud800\\x\"", "Invalid \\escape: line 1 column 8 (char 7)"),
        ("[1,2", "Expecting ',' delimiter: line 1 column 5 (char 4)"),
        ("{\"a\":1 \"b\":2}", "Expecting ',' delimiter: line 1 column 8 (char 7)"),
        ("{\"a\":1}x", "Extra data: line 1 column 8 (char 7)"),
        ("\"\\u0041", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("tru", "Expecting value: line 1 column 1 (char 0)"),
        ("[nul]", "Expecting value: line 1 column 2 (char 1)"),
        ("{\"a\":-}", "Expecting value: line 1 column 6 (char 5)"),
        ("{\"a\":--1}", "Expecting value: line 1 column 6 (char 5)"),
        ("1.5e", "Extra data: line 1 column 4 (char 3)"),
        ("1e+", "Extra data: line 1 column 2 (char 1)"),
        ("\n\n  [1,\n x]", "Expecting value: line 4 column 2 (char 9)"),
        ("-01", "Extra data: line 1 column 3 (char 2)"),
    ] {
        assert_eq!(read(text), Err(want.to_string()), "{text:?}");
    }
    let big = "1".repeat(4301);
    assert_eq!(
        read(&big),
        Err(
            "Exceeds the limit (4300 digits) for integer string conversion: value has 4301 digits; use \
             sys.set_int_max_str_digits() to increase the limit"
                .to_string()
        )
    );
    let deep = "[".repeat(2998);
    assert_eq!(
        read(&deep),
        Err("maximum recursion depth exceeded while decoding a JSON array from a unicode string".to_string())
    );
    let deep_ok = format!("{}{}", "[".repeat(2997), "]".repeat(2997));
    assert!(read(&deep_ok).is_ok());
    assert_eq!(
        read(&"[".repeat(2000)),
        Err("Expecting value: line 1 column 2001 (char 2000)".to_string())
    );
}

#[test]
fn what_python_reads() {
    let read = loads;
    assert_eq!(read("-0"), Ok(Value::Int("0".into())));
    assert_eq!(
        read("12345678901234567890123"),
        Ok(Value::Int("12345678901234567890123".into()))
    );
    assert_eq!(read("[1]  \n "), Ok(Value::List(vec![Value::from(1)])));
    let lone = read("\"\\ud800\\u0041\"").unwrap().as_text().unwrap().clone();
    assert_eq!(lone.code_points().collect::<Vec<_>>(), vec![0xD800, 0x41]);
    assert_eq!(quote_text(&lone, Style::default()), "\"\\ud800A\"");
    let pair = read("\"\\ud83d\\ude00\"").unwrap().as_text().unwrap().clone();
    assert_eq!(pair.as_str(), Some("\u{1F600}"));
    assert_eq!(quote_text(&pair, Style::default()), "\"\\ud83d\\ude00\"");
    assert_eq!(read("{\"a\": 1, \"b\": 2, \"a\": 3}"), read("{\"a\": 3, \"b\": 2}"));
    let strict = Read {
        whole_numbers: true,
        single_keys: true,
        ..Read::default()
    };
    assert_eq!(
        loads_with("{\"a\": 1, \"a\": 1}", strict),
        Err(Error::Duplicate(Text::from("a")))
    );
    for number in ["1.5", "1e2", "NaN", "Infinity", "-Infinity", "[1, 0.5"] {
        assert_eq!(loads_with(number, strict), Err(Error::NotWhole), "{number}");
    }
    // the fraction is met before the end of the object, the repeated key at it
    assert_eq!(loads_with("{\"a\": 1.5, \"a\": 1}", strict), Err(Error::NotWhole));
}

#[test]
fn floats_and_values_are_written_as_python_writes_them() {
    for (x, want) in [
        (1.0, "1.0"),
        (0.1, "0.1"),
        (1.5e-5, "1.5e-05"),
        (1e16, "1e+16"),
        (123456789012345.6, "123456789012345.6"),
        (-0.0001, "-0.0001"),
        (2.5e300, "2.5e+300"),
    ] {
        assert_eq!(float_repr(x), want);
    }
    let value = loads("{\"name\": \"x\", \"n\": [1, true, null, 1.5, \"it's\"]}").unwrap();
    assert_eq!(repr(&value), "{'name': 'x', 'n': [1, True, None, 1.5, \"it's\"]}");
    let style = Style::default().indent(2).sort_keys(true);
    assert_eq!(
        dumps_finite(&loads("{\"b\": [], \"a\": {\"c\": [1, 2]}}").unwrap(), style).unwrap(),
        "{\n  \"a\": {\n    \"c\": [\n      1,\n      2\n    ]\n  },\n  \"b\": []\n}"
    );
    let flat = Style::default();
    assert_eq!(
        dumps_finite(&loads("{\"b\": 1, \"a\": \"\u{e9}\"}").unwrap(), flat).unwrap(),
        "{\"b\": 1, \"a\": \"\\u00e9\"}"
    );
    assert!(dumps_finite(&Value::Float(f64::NAN), flat).is_err_and(f64::is_nan));
    // Python's words name the first float it met, in the order it writes (keys sorted: "a" before "b")
    let sorted = Style::default().indent(2).sort_keys(true);
    let both = loads("{\"b\": [1, -Infinity], \"a\": Infinity}").unwrap();
    assert_eq!(dumps_finite(&both, sorted), Err(f64::INFINITY));
    assert_eq!(dumps_finite(&both, flat), Err(f64::NEG_INFINITY));
    assert_eq!(
        not_compliant(f64::NAN),
        "Out of range float values are not JSON compliant: nan"
    );
    assert_eq!(
        not_compliant(f64::INFINITY),
        "Out of range float values are not JSON compliant: inf"
    );
    assert_eq!(
        not_compliant(f64::NEG_INFINITY),
        "Out of range float values are not JSON compliant: -inf"
    );
}

// --- from thoron-qa-checks ---------------------------------------------------------------------------------------

#[test]
fn json_errors_read_as_python_words_them() {
    let cases = [
        ("{\"startup_ms\": }", "Expecting value: line 1 column 16 (char 15)"),
        ("", "Expecting value: line 1 column 1 (char 0)"),
        ("[1,", "Expecting value: line 1 column 4 (char 3)"),
        ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        ("\"\\u12\"", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("[1] x", "Extra data: line 1 column 5 (char 4)"),
        (
            "{\"a\":1,}",
            "Expecting property name enclosed in double quotes: line 1 column 8 (char 7)",
        ),
        (
            "\u{feff}{}",
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)",
        ),
        ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("[\"a\u{1}\"]", "Invalid control character at: line 1 column 4 (char 3)"),
        ("\"\\q\"", "Invalid \\escape: line 1 column 2 (char 1)"),
        ("-", "Expecting value: line 1 column 1 (char 0)"),
        ("1e", "Extra data: line 1 column 2 (char 1)"),
        ("[-]", "Expecting value: line 1 column 2 (char 1)"),
        ("{\"a\": [1, 2,\n 3, }", "Expecting value: line 2 column 5 (char 17)"),
        ("\"\\u1234", "Invalid \\uXXXX escape: line 1 column 3 (char 2)"),
        ("\"\\ud800\\u12\"", "Invalid \\uXXXX escape: line 1 column 9 (char 8)"),
        ("nul", "Expecting value: line 1 column 1 (char 0)"),
        ("{\"\u{e9}\": tru}", "Expecting value: line 1 column 7 (char 6)"),
        ("  \n\n  [1 2]", "Expecting ',' delimiter: line 3 column 6 (char 9)"),
    ];
    for (text, want) in cases {
        assert_eq!(loads(text).unwrap_err().to_string(), want, "{text:?}");
    }
}

#[test]
fn json_reads_and_writes_as_python_does() {
    let value =
        loads("{\"b\": 1, \"a\": [1.5, -0.0, 1e16, \"\u{e9}\u{1f600}\", null, true], \"b\": 2, \"c\": {}, \"d\": NaN}")
            .unwrap();
    // a repeated key keeps its first place and its last value
    assert_eq!(
        dumps(&value, Style::default()),
        r#"{"b": 2, "a": [1.5, -0.0, 1e+16, "\u00e9\ud83d\ude00", null, true], "c": {}, "d": NaN}"#
    );
    assert_eq!(
        dumps(&value, Style::default().indent(1).ensure_ascii(false)),
        "{\n \"b\": 2,\n \"a\": [\n  1.5,\n  -0.0,\n  1e+16,\n  \"\u{e9}\u{1f600}\",\n  null,\n  true\n ],\n \"c\": {},\n \
         \"d\": NaN\n}"
    );
    assert_eq!(loads("\"\\ud83d\\ude00\"").unwrap(), Value::str("\u{1f600}"));
    assert_eq!(
        loads("12345678901234567890123").unwrap().repr(),
        "12345678901234567890123"
    );
    // Python's == between numbers and between objects
    assert_eq!(
        loads("{\"x\": 1, \"y\": [true]}").unwrap(),
        loads("{\"y\": [1.0], \"x\": 1.0}").unwrap()
    );
    assert_eq!(
        loads("{\"a\": [1, \"x\", null, false]}").unwrap().repr(),
        "{'a': [1, 'x', None, False]}"
    );
}

#[test]
fn values_print_as_python_prints_them() {
    let value = Value::map([("n", Value::Null), ("t", Value::from("it's")), ("f", Value::from(2.0))]);
    assert_eq!(value.repr(), "{'n': None, 't': \"it's\", 'f': 2.0}");
    assert_eq!(Value::str("x").py_str(), "x");
    assert!(Value::Bool(true) == Value::int(1));
    assert!(!Value::List(Vec::new()).truthy());
}

// --- from thoron-release -----------------------------------------------------------------------------------------

#[test]
fn test_errors_in_pythons_words() {
    for (text, want) in [
        ("", "Expecting value: line 1 column 1 (char 0)"),
        ("[", "Expecting value: line 1 column 2 (char 1)"),
        ("[1,]", "Expecting value: line 1 column 4 (char 3)"),
        ("[1 2]", "Expecting ',' delimiter: line 1 column 4 (char 3)"),
        ("{\"a\" 1}", "Expecting ':' delimiter: line 1 column 6 (char 5)"),
        (
            "{1: 2}",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        ("\"abc", "Unterminated string starting at: line 1 column 1 (char 0)"),
        ("[]\n x", "Extra data: line 2 column 2 (char 4)"),
        ("\"a\\qb\"", "Invalid \\escape: line 1 column 3 (char 2)"),
        ("\"a\nb\"", "Invalid control character at: line 1 column 3 (char 2)"),
    ] {
        assert_eq!(loads(text).unwrap_err().to_string(), want, "{text:?}");
    }
}

#[test]
fn test_values_and_writing() {
    let value = loads(r#"{"b": [1, 2.5, "x\u00e9"], "a": null, "b": true}"#).unwrap();
    assert_eq!(value.get("b"), Some(&Value::Bool(true)));
    assert_eq!(dumps(&value, Style::default()), r#"{"b": true, "a": null}"#);
    assert_eq!(
        dumps(&value, Style::default().indent(1).sort_keys(true)),
        "{\n \"a\": null,\n \"b\": true\n}"
    );
    let list = loads("[1, 2.5, \"x\u{e9}\"]").unwrap();
    assert_eq!(dumps(&list, Style::default()), "[1, 2.5, \"x\\u00e9\"]");
}

// --- from thoron-build -------------------------------------------------------------------------------------------

#[test]
fn test_json_reads_as_python() {
    let v = loads(r#"{"a": 1, "b": [true, null, 2.5, "\u00e9\ud83d\ude00"], "a": 3, "c": -0}"#).unwrap();
    assert_eq!(
        v,
        Value::Map(
            vec![
                ("a".into(), Value::int(3)),
                (
                    "b".into(),
                    Value::List(vec![
                        Value::Bool(true),
                        Value::Null,
                        Value::Float(2.5),
                        Value::str("\u{e9}\u{1f600}")
                    ])
                ),
                ("c".into(), Value::int(0)),
            ]
            .into()
        )
    );
    let error = |text: &str| loads(text).unwrap_err().to_string();
    assert_eq!(error(""), "Expecting value: line 1 column 1 (char 0)");
    assert_eq!(error("{\"a\" 1}"), "Expecting ':' delimiter: line 1 column 6 (char 5)");
    assert_eq!(error("[1,]"), "Expecting value: line 1 column 4 (char 3)");
    assert_eq!(
        error("{\"a\": 1,}"),
        "Expecting property name enclosed in double quotes: line 1 column 9 (char 8)"
    );
    assert_eq!(error("[1 2]"), "Expecting ',' delimiter: line 1 column 4 (char 3)");
    assert_eq!(error("{} x"), "Extra data: line 1 column 4 (char 3)");
    assert_eq!(
        error("\"ab"),
        "Unterminated string starting at: line 1 column 1 (char 0)"
    );
    assert_eq!(
        error("\"a\nb\""),
        "Invalid control character at: line 1 column 3 (char 2)"
    );
    assert_eq!(error("\"\\x\""), "Invalid \\escape: line 1 column 2 (char 1)");
    assert_eq!(error("\n\n  ]"), "Expecting value: line 3 column 3 (char 4)");
    assert_eq!(loads("NaN").unwrap().repr(), "nan");
    assert_eq!(
        loads("123456789012345678901234567890").unwrap(),
        Value::from(123456789012345678901234567890i128)
    );
}

#[test]
fn test_json_writes_as_python() {
    let v = Value::Map(
        vec![
            (
                "b".into(),
                Value::List(vec![Value::int(1), Value::Float(1e16), Value::str("\u{e9}\"\u{1f600}")]),
            ),
            ("a".into(), Value::Map(Default::default())),
            ("c".into(), Value::List(vec![])),
        ]
        .into(),
    );
    assert_eq!(
        dumps(&v, Style::default().indent(2)),
        "{\n  \"b\": [\n    1,\n    1e+16,\n    \"\\u00e9\\\"\\ud83d\\ude00\"\n  ],\n  \"a\": {},\n  \"c\": []\n}"
    );
    assert!(dumps(&v, Style::default().indent(2).sort_keys(true)).starts_with("{\n  \"a\": {},"));
    assert_eq!(v.repr(), "{'b': [1, 1e+16, '\u{e9}\"\u{1f600}'], 'a': {}, 'c': []}");
}

// --- what the one module added -----------------------------------------------------------------------------------

#[test]
fn bytes_are_decoded_as_json_loads_decodes_them() {
    let utf16 = |text: &str, big: bool| -> Vec<u8> {
        text.encode_utf16()
            .flat_map(|u| if big { u.to_be_bytes() } else { u.to_le_bytes() })
            .collect()
    };
    let doc = "{\"a\": [1, \"\u{e9}\u{1f600}\"]}";
    let want = loads(doc).unwrap();
    assert_eq!(loads_bytes(doc.as_bytes()).unwrap(), want);
    assert_eq!(loads_bytes(&[b"\xef\xbb\xbf", doc.as_bytes()].concat()).unwrap(), want);
    assert_eq!(loads_bytes(&utf16(doc, false)).unwrap(), want);
    assert_eq!(loads_bytes(&utf16(doc, true)).unwrap(), want);
    assert_eq!(
        loads_bytes(&[&b"\xff\xfe"[..], &utf16(doc, false)].concat()).unwrap(),
        want
    );
    let utf32: Vec<u8> = doc.chars().flat_map(|c| (c as u32).to_le_bytes()).collect();
    assert_eq!(loads_bytes(&utf32).unwrap(), want);
    // "surrogatepass": a surrogate written in UTF-8 is read as one
    let lone = loads_bytes(b"\"a\xed\xa0\x80\"").unwrap();
    assert_eq!(lone, loads("\"a\\ud800\"").unwrap());
    let error = loads_bytes(b"[\"\xff\"]").unwrap_err();
    assert_eq!(
        error.to_string(),
        "'utf-8' codec can't decode byte 0xff in position 2: invalid start byte"
    );
    assert_eq!(error.python_name(), "UnicodeDecodeError");
    assert_eq!(
        loads_bytes(b"[1,]").unwrap_err().to_string(),
        "Expecting value: line 1 column 4 (char 3)"
    );
}

#[test]
fn a_document_with_too_many_values_is_refused() {
    let many = format!("[{}0]", "0,".repeat(MOST_NODES - 2));
    assert!(loads(&many).is_ok());
    let too_many = format!("[{}0]", "0,".repeat(MOST_NODES));
    assert_eq!(loads(&too_many).map(|_| ()), Err(Error::TooManyValues));
}

#[test]
fn the_depth_python_reads_can_be_less() {
    let read = Read {
        most_depth: 2,
        ..Read::default()
    };
    assert!(loads_with("[[1]]", read).is_ok());
    assert_eq!(
        loads_with("[{\"a\": []}]", read).map(|_| ()),
        Err(Error::Recursion { object: false })
    );
}

#[test]
fn values_are_built_changed_and_read_as_python_dicts_are() {
    let mut value = Value::map([("b", Value::int(1)), ("a", Value::from("x")), ("b", Value::int(2))]);
    assert_eq!(dumps(&value, Style::default()), r#"{"b": 2, "a": "x"}"#);
    assert!(value.set("c", Value::Null));
    assert!(value.set("b", Value::from(vec![Value::from(true)])));
    assert_eq!(
        value.remove("a").and_then(|v| v.as_str().map(str::to_string)),
        Some("x".into())
    );
    assert_eq!(dumps(&value, Style::default()), r#"{"b": [true], "c": null}"#);
    assert_eq!(value.py_str(), "{'b': [True], 'c': None}");
    assert!(!Value::Null.set("a", Value::Null));
    assert_eq!(Value::from("\u{e9}").py_str(), "\u{e9}");
    assert_eq!(Value::Int("-12".into()).as_int(), Some(-12));
    assert_eq!(Value::Int("99999999999999999999".into()).int_value(), Some(i64::MAX));
    assert_eq!(
        (Value::Null.type_name(), Value::Map(Default::default()).type_name()),
        ("NoneType", "dict")
    );
    let lone = loads("\"it's \\ud800\"").unwrap();
    assert_eq!(lone.repr(), "\"it's \\ud800\"");
    assert_eq!(lone.as_str(), None);
    assert_eq!(lone.as_text().unwrap().len(), 6);
    assert_eq!(
        dumps_bytes(&lone, Style::default().ensure_ascii(false)),
        b"\"it's \xed\xa0\x80\""
    );
    // Windows' UTF-16 and back, a lone surrogate kept
    let units = [0xD83D, 0xDE00, 0x61, 0xD800];
    let text = Text::from_utf16(&units);
    assert_eq!(text.code_points().collect::<Vec<_>>(), vec![0x1F600, 0x61, 0xD800]);
    assert_eq!(text.to_utf16(), units);
    assert_eq!(text.to_string_lossy(), "\u{1f600}a\u{fffd}");
}
