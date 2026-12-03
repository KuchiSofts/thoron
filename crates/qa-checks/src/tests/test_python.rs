// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks print and read the way Python did: the expected texts are what Python 3.12 gives.

use crate::args::{optional, positional, required, Parser};
use crate::py;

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
        assert_eq!(py::float_repr(x), want);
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
        assert_eq!(py::format_g(x), want);
    }
    for (x, n, want) in [
        (2.675, 2, "2.67"),
        (0.125, 2, "0.12"),
        (0.375, 2, "0.38"),
        (20.000000000000004, 1, "20.0"),
    ] {
        assert_eq!(py::float_repr(py::round_to(x, n)), want);
    }
    assert_eq!(py::float_repr(py::round_to(1.0 / 3.0 * 100.0, 1)), "33.3");
    assert_eq!(
        (py::round_whole(2.5), py::round_whole(3.5), py::round_whole(200.0)),
        (2, 4, 200)
    );
    assert_eq!(py::median(&[3.0, 1.0, 2.0]), Some(2.0));
    assert_eq!(py::median(&[4.0, 1.0, 2.0, 3.0]), Some(2.5));
}

#[test]
fn text_is_split_and_stripped_as_python_does() {
    assert_eq!(
        py::splitlines("a\r\nb\rc\nd\u{2028}e", true),
        ["a\r\n", "b\r", "c\n", "d\u{2028}", "e"]
    );
    assert_eq!(py::splitlines("a\n\nb\n", false), ["a", "", "b"]);
    assert_eq!(py::strip("\u{1c} x \u{a0}"), "x");
    assert_eq!(py::split_words("  a \t b\u{3000}c "), ["a", "b", "c"]);
    assert_eq!(py::prefix("äbc", 2), "äb");
    assert_eq!(py::utf16le(b"a\0b"), "a\u{fffd}");
    assert_eq!(
        py::utf8(b"ab\xe2\x82x").unwrap_err(),
        "'utf-8' codec can't decode bytes in position 2-3: invalid continuation byte"
    );
    assert_eq!(
        py::utf8(b"\xff").unwrap_err(),
        "'utf-8' codec can't decode byte 0xff in position 0: invalid start byte"
    );
    assert_eq!(
        py::utf8(b"a\xe2\x82").unwrap_err(),
        "'utf-8' codec can't decode bytes in position 1-2: unexpected end of data"
    );
}

fn parser() -> Parser {
    Parser::new(
        "thoron-test",
        "A test program.\n\n    thoron-test --work <dir>\n",
        vec![
            required("--work", "a scratch folder"),
            optional("--limit", "percent of one core").float(),
            optional("--interval", "").int(),
        ],
    )
}

fn args(text: &[&str]) -> Vec<String> {
    text.iter().map(|t| t.to_string()).collect()
}

#[test]
fn command_lines_are_read_as_argparse_reads_them() {
    let p = parser();
    let a = p
        .parse(&args(&["--wo=x", "--limit", "-5", "--interval", "7", "--work", "y"]))
        .unwrap();
    assert_eq!(
        (a.get("work"), a.float("limit"), a.int("interval")),
        (Some("y"), Some(-5.0), Some(7))
    );
    let usage = "usage: thoron-test [-h] --work WORK [--limit LIMIT] [--interval INTERVAL]\n";
    let refused = |argv: &[&str]| p.parse(&args(argv)).unwrap_err();
    let error = |text: &str| format!("{usage}thoron-test: error: {text}\n");
    assert_eq!(
        refused(&[]).stderr,
        error("the following arguments are required: --work")
    );
    assert_eq!(
        refused(&["--work"]).stderr,
        error("argument --work: expected one argument")
    );
    assert_eq!(
        refused(&["--work", "x", "--limit", "abc"]).stderr,
        error("argument --limit: invalid float value: 'abc'")
    );
    assert_eq!(
        refused(&["--work", "x", "--interval", "1.5"]).stderr,
        error("argument --interval: invalid int value: '1.5'")
    );
    assert_eq!(
        refused(&["--work", "x", "extra", "--other"]).stderr,
        error("unrecognized arguments: extra --other")
    );
    let help = refused(&["--work", "x", "--he"]);
    assert_eq!((help.code, help.stderr.as_str()), (0, ""));
    assert_eq!(
        help.stdout,
        format!(
            "{usage}\nA test program.\n\n    thoron-test --work <dir>\n\noptions:\n  -h, --help           show this help \
             message and exit\n  --work WORK          a scratch folder\n  --limit LIMIT        percent of one core\n  \
             --interval INTERVAL\n"
        )
    );
}

#[test]
fn subcommands_are_read_as_argparse_reads_them() {
    let p = Parser::with_subcommands("thoron-test", "", "cmd")
        .subcommand("snapshot", vec![positional("user_data"), required("--out", "")])
        .subcommand("compare", vec![positional("before"), positional("after")]);
    let a = p.parse(&args(&["snapshot", "ud", "--out", "o.json"])).unwrap();
    assert_eq!(
        (a.command.as_deref(), a.get("user_data"), a.get("out")),
        (Some("snapshot"), Some("ud"), Some("o.json"))
    );
    let a = p.parse(&args(&["compare", "a.json", "b.json"])).unwrap();
    assert_eq!((a.get("before"), a.get("after")), (Some("a.json"), Some("b.json")));
    let usage = "usage: thoron-test [-h] {snapshot,compare} ...\n";
    assert_eq!(
        p.parse(&args(&[])).unwrap_err().stderr,
        format!("{usage}thoron-test: error: the following arguments are required: cmd\n")
    );
    assert_eq!(
        p.parse(&args(&["other"])).unwrap_err().stderr,
        format!("{usage}thoron-test: error: argument cmd: invalid choice: 'other' (choose from snapshot, compare)\n")
    );
    assert_eq!(
        p.parse(&args(&["compare", "a.json"])).unwrap_err().stderr,
        "usage: thoron-test compare [-h] before after\nthoron-test compare: error: the following arguments are \
         required: after\n"
    );
    assert_eq!(
        p.parse(&args(&["compare", "a", "b", "c"])).unwrap_err().stderr,
        format!("{usage}thoron-test: error: unrecognized arguments: c\n")
    );
}

#[test]
fn printed_lines_end_as_python_ends_them() {
    use std::io::Write;
    let mut out = crate::PythonLines(Vec::new());
    out.write_all(b"a\nb\n").unwrap();
    write!(out, "c").unwrap();
    let want: &[u8] = if cfg!(windows) { b"a\r\nb\r\nc" } else { b"a\nb\nc" };
    assert_eq!(out.0, want);
}
