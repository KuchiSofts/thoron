// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks print and read the way Python did: the expected texts are what Python 3.12 gives.

use crate::args::{optional, positional, required, Parser};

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
