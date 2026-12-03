// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the programs do the way Python does (each answer checked against Python 3.12).

use crate::args::{Arg, Parser, Stop};
use crate::py;
use crate::pyjson::{self, Value};

#[test]
fn test_splitlines_as_python() {
    assert_eq!(
        py::splitlines("a\nb\r\nc\rd\u{b}e\u{1c}f\u{85}g\u{2028}h\n"),
        ["a", "b", "c", "d", "e", "f", "g", "h"]
    );
    assert_eq!(py::splitlines("a\n\nb"), ["a", "", "b"]);
    assert!(py::splitlines("").is_empty());
    assert_eq!(py::splitlines_keepends("a\r\nb\n\rc"), ["a\r\n", "b\n", "\r", "c"]);
    assert_eq!(
        py::bytes_splitlines(b"a\r\nb\x0bc\rd", true),
        [&b"a\r\n"[..], b"b\x0bc\r", b"d"]
    );
}

#[test]
fn test_whitespace_as_python() {
    assert_eq!(py::strip("\u{1c} a b \u{3000}\t"), "a b");
    assert_eq!(py::split(" a\u{1f}b  c "), ["a", "b", "c"]);
}

#[test]
fn test_int_and_float_as_python() {
    assert_eq!(py::int(" 12 "), Some(12));
    assert_eq!(py::int("1_000"), Some(1000));
    assert_eq!(py::int("\u{661}\u{662}"), Some(12));
    assert_eq!(py::int("1__0"), None);
    assert_eq!(py::int("_1"), None);
    assert_eq!(py::int("1.5"), None);
    assert_eq!(py::float(" 1e3 "), Some(1000.0));
    assert_eq!(py::float("1_000.5"), Some(1000.5));
    assert!(py::float("-Infinity").is_some_and(|x| x == f64::NEG_INFINITY));
    assert!(py::float("nan").is_some_and(f64::is_nan));
    assert_eq!(py::float("1e"), None);
    assert_eq!(py::float("x"), None);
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
        assert_eq!(py::float_repr(x), text);
    }
    assert_eq!(py::round(23.45, 1), 23.4);
    assert_eq!(py::fixed(2.5, 0), "2");
}

#[test]
fn test_paths_as_pathlib_prints_them() {
    assert_eq!(py::posix_path_str("a//b/./c/"), "a/b/c");
    assert_eq!(py::posix_path_str("//a"), "//a");
    assert_eq!(py::posix_path_str("///a"), "/a");
    assert_eq!(py::posix_path_str(""), ".");
    assert_eq!(py::windows_path_str("C:/x//y/"), "C:\\x\\y");
    assert_eq!(py::windows_path_str("\\\\server\\share\\x"), "\\\\server\\share\\x");
    assert_eq!(py::windows_path_str("./a"), "a");
    assert_eq!(py::windows_path_str("C:"), "C:");
}

#[test]
fn test_list2cmdline_as_python() {
    let args: Vec<String> = ["py", "-I", "C:\\a b\\setup.py", "x\"y", "", "end\\"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(py::list2cmdline(&args), r#"py -I "C:\a b\setup.py" x\"y "" end\"#);
}

#[test]
fn test_civil_time() {
    assert_eq!(py::civil(0), (1970, 1, 1, 0, 0, 0));
    assert_eq!(py::civil(951_782_400), (2000, 2, 29, 0, 0, 0));
    assert_eq!(py::civil(-1), (1969, 12, 31, 23, 59, 59));
    assert_eq!(py::utc_seconds(1.9999999), Some(2));
    assert_eq!(py::utc_seconds(-0.5), Some(-1));
}

#[test]
fn test_decode_errors_as_python() {
    let message = |b: &[u8]| py::decode_error(b).unwrap().message;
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
    assert!(py::decode_error("ok".as_bytes()).is_none());
}

#[test]
fn test_json_reads_as_python() {
    let v = pyjson::loads(r#"{"a": 1, "b": [true, null, 2.5, "\u00e9\ud83d\ude00"], "a": 3, "c": -0}"#).unwrap();
    assert_eq!(
        v,
        Value::Map(vec![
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
        ])
    );
    let error = |text: &str| pyjson::loads(text).unwrap_err().message;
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
    assert_eq!(pyjson::loads("NaN").unwrap().py_repr(), "nan");
    assert_eq!(
        pyjson::loads("123456789012345678901234567890").unwrap(),
        Value::int(123456789012345678901234567890)
    );
}

#[test]
fn test_json_writes_as_python() {
    let v = Value::Map(vec![
        (
            "b".into(),
            Value::List(vec![Value::int(1), Value::Float(1e16), Value::str("\u{e9}\"\u{1f600}")]),
        ),
        ("a".into(), Value::Map(vec![])),
        ("c".into(), Value::List(vec![])),
    ]);
    assert_eq!(
        pyjson::dumps(&v, 2, false),
        "{\n  \"b\": [\n    1,\n    1e+16,\n    \"\\u00e9\\\"\\ud83d\\ude00\"\n  ],\n  \"a\": {},\n  \"c\": []\n}"
    );
    assert!(pyjson::dumps(&v, 2, true).starts_with("{\n  \"a\": {},"));
    assert_eq!(v.py_repr(), "{'b': [1, 1e+16, '\u{e9}\"\u{1f600}'], 'a': {}, 'c': []}");
}

#[test]
fn test_arguments_as_argparse_reads_them() {
    let p = Parser::new(
        "prog",
        "Help.",
        vec![
            Arg::required("--src"),
            Arg::flag("--dry-run"),
            Arg::append("--file"),
            Arg::opt("--name"),
        ],
    );
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    let a = p
        .parse(&args(&[
            "--src=x", "--file", "a", "--dry", "--file", "b", "--name", "-5",
        ]))
        .unwrap();
    assert_eq!(a.get("--src"), Some("x"));
    assert!(a.flag("--dry-run"));
    assert_eq!(a.all("--file"), ["a", "b"]);
    assert_eq!(a.get("--name"), Some("-5"));
    let error = |list: &[&str]| match p.parse(&args(list)) {
        Err(Stop::Error(text)) => text.lines().last().unwrap().to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(error(&[]), "prog: error: the following arguments are required: --src");
    assert_eq!(error(&["--src"]), "prog: error: argument --src: expected one argument");
    assert_eq!(error(&["--src", "x", "y"]), "prog: error: unrecognized arguments: y");
    assert!(matches!(p.parse(&args(&["-h"])), Err(Stop::Help(_))));
}
