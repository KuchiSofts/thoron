// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the programs do the way Python does (each answer checked against Python 3.12).

use crate::args::{Arg, Parser, Stop};
use crate::py;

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
