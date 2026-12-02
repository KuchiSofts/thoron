// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Command lines read as argparse reads them.

use crate::args::*;

fn opts() -> Vec<Opt> {
    vec![
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--runs", Kind::Int),
        Opt::new("--startup-runs", Kind::Int),
        Opt::new("--series", Kind::Int),
        Opt::new("--timeout", Kind::Float),
        Opt::new("--profiles", Kind::Flag),
        Opt::new("--machine", Kind::List).choices(&["a", "b"]),
    ]
}

fn argv(text: &str) -> Vec<String> {
    text.split_whitespace().map(String::from).collect()
}

fn parsed(text: &str) -> Parsed {
    match parse("prog", "", &opts(), &argv(text), None) {
        Outcome::Parsed(p) => p,
        Outcome::Help(h) => panic!("help: {h}"),
        Outcome::Error(e) => panic!("{e}"),
    }
}

fn error(text: &str) -> String {
    match parse("prog", "", &opts(), &argv(text), None) {
        Outcome::Error(e) => e.lines().last().unwrap().to_string(),
        _ => panic!("no error for {text}"),
    }
}

#[test]
fn test_values_flags_and_lists() {
    let a = parsed("--browser b.exe --runs=7 --profiles --machine a --machine b --timeout 1e3 --runs -2");
    assert_eq!(a.text("--browser"), Some("b.exe"));
    assert_eq!(a.int("--runs", 5), -2);
    assert_eq!(a.int("--startup-runs", 30), 30);
    assert_eq!(a.float("--timeout", 900.0), 1000.0);
    assert!(a.flag("--profiles"));
    assert_eq!(a.list("--machine"), vec!["a", "b"]);
}

#[test]
fn test_a_unique_start_of_a_name_is_the_name() {
    assert_eq!(parsed("--brow x --start 9").int("--startup-runs", 0), 9);
    assert_eq!(parsed("--brow x --r 4").int("--runs", 0), 4);
    assert_eq!(
        error("--browser x --s 1"),
        "prog: error: ambiguous option: --s could match --startup-runs, --series"
    );
}

#[test]
fn test_mistakes_are_named_as_argparse_names_them() {
    assert_eq!(
        error(""),
        "prog: error: the following arguments are required: --browser"
    );
    assert_eq!(
        error("--browser x --runs x"),
        "prog: error: argument --runs: invalid int value: 'x'"
    );
    assert_eq!(
        error("--browser x --timeout soon"),
        "prog: error: argument --timeout: invalid float value: 'soon'"
    );
    assert_eq!(
        error("--browser"),
        "prog: error: argument --browser: expected one argument"
    );
    assert_eq!(
        error("--browser x --machine c"),
        "prog: error: argument --machine: invalid choice: 'c' (choose from 'a', 'b')"
    );
    assert_eq!(
        error("--browser x --other 1"),
        "prog: error: unrecognized arguments: --other 1"
    );
    assert_eq!(
        error("--browser x --profiles=1"),
        "prog: error: argument --profiles: ignored explicit argument '1'"
    );
}

#[test]
fn test_help_and_the_rest_of_a_command_line() {
    match parse("prog", "What it does.", &opts(), &argv("--help"), None) {
        Outcome::Help(h) => {
            assert!(h.starts_with("usage: prog [-h] --browser BROWSER [--runs RUNS]"));
            assert!(
                h.contains("\n\nWhat it does.\n\noptions:\n  -h, --help            show this help message and exit\n")
            );
        }
        _ => panic!("no help"),
    }
    let rest = |text: &str| match parse(
        "prog",
        "",
        &[Opt::new("--root", Kind::Text)],
        &argv(text),
        Some("command"),
    ) {
        Outcome::Parsed(p) => (p.text("--root").map(String::from), p.rest),
        _ => panic!("{text}"),
    };
    assert_eq!(rest("--root r -- ls -la"), (Some("r".into()), argv("-- ls -la")));
    assert_eq!(rest("--root r ls --root x"), (Some("r".into()), argv("ls --root x")));
}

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
