// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! argparse as Python 3.12.8 has it: the parsers here are the ones the Python script that made pyargs_cases.rs
//! built, and each command line must give what Python gave, byte for byte (help, usage, errors, exit status and
//! the values read), for terminals 50, 80 and 120 columns wide.

use super::pyargs_cases::CASES;
use crate::pyargs::{Command, Kind, Namespace, Nargs, Opt, Parser, Stop, Value};
use crate::python::{float_repr, int, repr};

const DESC: &str = "Checks a thing.\n\nIt runs the browser twice\n  and compares   the timings.\n";

fn p1() -> Parser {
    Parser::new(
        "thoron-qa bench-check",
        DESC,
        vec![
            Opt::value("--browser").required().help("the browser to run"),
            Opt::value("--work").required(),
            Opt::new("--runs", Kind::Int)
                .default("5")
                .help("how many runs (default 5)"),
            Opt::value("--suite").choices(&["jetstream2", "motionmark", "speedometer3"]),
            Opt::flag("--verbose").help("say more"),
            Opt::append("--host").help(
                "a host to allow; give it again for more hosts, each one is kept in the order given on the command \
                 line, and well-known hosts are always allowed",
            ),
            Opt::new("--ratio", Kind::Float).help("the share of runs that may fail before the check fails as a whole"),
        ],
    )
}

fn p2() -> Parser {
    Parser::new(
        "thoron-audit patch-delta",
        "Lists the patch changes.",
        vec![
            Opt::positional("repo"),
            Opt::positional("base"),
            Opt::positional("target"),
            Opt::positional("paths").nargs(Nargs::ZeroOrMore),
            Opt::value("--section")
                .choices(&["files", "hosts", "all"])
                .default("all"),
            Opt::flag("--json"),
        ],
    )
}

fn p3() -> Parser {
    Parser::new(
        "thoron-update-manifest sign",
        "",
        vec![
            Opt::value("--key"),
            Opt::value("--key-file"),
            Opt::flag("--first"),
            Opt::value("--previous"),
            Opt::positional("manifest"),
        ],
    )
    .exclusive(&["--key", "--key-file"], true)
    .exclusive(&["--first", "--previous"], false)
}

fn p4() -> Parser {
    Parser::new("thoron-test", "Snapshots and compares.", Vec::new()).commands(
        Some("cmd"),
        true,
        vec![
            Command {
                name: "snapshot",
                help: Some("take a snapshot"),
                parser: Parser::new(
                    "thoron-test snapshot",
                    "",
                    vec![Opt::value("--work").required(), Opt::new("--limit", Kind::Int)],
                ),
            },
            Command {
                name: "compare",
                help: Some("compare two snapshots"),
                parser: Parser::new(
                    "thoron-test compare",
                    "",
                    vec![Opt::positional("before"), Opt::positional("after")],
                ),
            },
        ],
    )
}

fn p5() -> Parser {
    crate::pyargs::parser(
        "thoron-qa wsl-run",
        "Runs a command in the VM.",
        &[
            Opt::value("--root"),
            Opt::value("--machine").choices(&["thoron-test-2404", "thoron-test-2604"]),
        ],
        Some("command"),
    )
}

fn p6() -> Parser {
    Parser::new(
        "thoron-qa-sandbox sandbox-import-chrome-firefox-check",
        "",
        vec![
            Opt::value("--installer").required().help("Thoron's installer to check"),
            Opt::value("--work").required().help("a folder for the run"),
            Opt::value("--chrome-profile-archive").help("a zip of a Chrome profile"),
            Opt::value("--firefox-profile-archive").help("a zip of a Firefox profile"),
            Opt::new("--timeout", Kind::Float).help("seconds"),
            Opt::flag("--keep").help("keep the sandbox folder"),
        ],
    )
}

fn p7() -> Parser {
    Parser::new(
        "x",
        "",
        vec![
            Opt::value("--values").nargs(Nargs::OneOrMore),
            Opt::positional("name").nargs(Nargs::Optional).default("none"),
            Opt::new("--n", Kind::Int),
        ],
    )
}

fn p8() -> Parser {
    Parser::new("thoron-browser-checks", "Smoke and MV2 checks.", Vec::new()).commands(
        Some("command"),
        false,
        vec![
            Command {
                name: "smoke",
                help: None,
                parser: Parser::new(
                    "thoron-browser-checks smoke",
                    "",
                    vec![Opt::value("--browser").required()],
                ),
            },
            Command {
                name: "mv2-check",
                help: None,
                parser: Parser::new("thoron-browser-checks mv2-check", "", Vec::new()),
            },
        ],
    )
}

/// The kind of value kept under `dest` in a parser or one of its subcommands' parsers.
fn kind_of(parser: &Parser, dest: &str) -> Option<(Kind, Nargs)> {
    for opt in &parser.opts {
        let own = opt
            .dest
            .map(str::to_string)
            .unwrap_or_else(|| opt.name.trim_start_matches('-').replace('-', "_"));
        if own == dest {
            return Some((opt.kind, opt.nargs));
        }
    }
    parser
        .commands
        .as_ref()
        .and_then(|c| c.list.iter().find_map(|command| kind_of(&command.parser, dest)))
}

/// The namespace as the script showed it: `key=repr(value)` sorted by key.
fn show(parser: &Parser, namespace: &Namespace) -> String {
    let mut items: Vec<(&str, &Value)> = namespace.items().collect();
    items.sort_by_key(|(dest, _)| *dest);
    let one = |kind: Kind, text: &str| match kind {
        Kind::Int => int(text).expect("an int").to_string(),
        Kind::Float => float_repr(crate::python::float(text).expect("a float")),
        _ => repr(text),
    };
    let shown: Vec<String> = items
        .iter()
        .map(|(dest, value)| {
            let kind = kind_of(parser, dest).map_or(Kind::Text, |(kind, _)| kind);
            let text = match value {
                Value::None => "None".to_string(),
                Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
                Value::Text(text) => one(kind, text),
                Value::List(items) => {
                    let each: Vec<String> = items.iter().map(|item| one(kind, item)).collect();
                    format!("[{}]", each.join(", "))
                }
            };
            format!("{dest}={text}")
        })
        .collect();
    shown.join(" ")
}

#[test]
fn every_command_line_gives_what_pythons_argparse_gives() {
    let mut failed = Vec::new();
    for (name, columns, args, code, stdout, stderr, namespace) in CASES {
        let parser = match *name {
            "p1" => p1(),
            "p2" => p2(),
            "p3" => p3(),
            "p4" => p4(),
            "p5" => p5(),
            "p6" => p6(),
            "p7" => p7(),
            "p8" => p8(),
            other => panic!("no parser {other}"),
        };
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let got = match parser.parse_for(&args, *columns) {
            Ok(parsed) => (0, String::new(), String::new(), show(&parser, &parsed)),
            Err(Stop::Help(text)) => (0, text, String::new(), String::new()),
            Err(Stop::Error(text)) => (2, String::new(), text, String::new()),
        };
        let want = (*code, stdout.to_string(), stderr.to_string(), namespace.to_string());
        if got != want {
            failed.push(format!("{name} {columns} {args:?}\n  got:  {got:?}\n  want: {want:?}"));
        }
    }
    assert!(
        failed.is_empty(),
        "{} of {} differ:\n{}",
        failed.len(),
        CASES.len(),
        failed.join("\n")
    );
}

/// From pytext, whose options parser this module replaced.
#[test]
fn options_read_as_argparse_reads_them() {
    use crate::pyargs::{read, Halt};
    let specs = [
        Opt::value("--root"),
        Opt::flag("--private"),
        Opt::value("--sizes").nargs(Nargs::OneOrMore),
        Opt::value("--repo"),
    ];
    let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let got = read(
        &specs,
        &args(&["--ro", "x", "--priv", "--sizes", "70", "-5", "--root=y"]),
    )
    .unwrap();
    assert_eq!(got.get("--root"), Some("y"));
    assert!(got.flag("--private"));
    assert_eq!(got.values("--sizes").unwrap(), ["70", "-5"]);
    assert_eq!(got.get("--repo"), None);
    assert!(matches!(read(&specs, &args(&["--r", "x"])), Err(Halt::Error(m)) if m.contains("ambiguous")));
    assert!(matches!(read(&specs, &args(&["--nope"])), Err(Halt::Error(_))));
    assert!(matches!(read(&specs, &args(&["stray"])), Err(Halt::Error(_))));
    assert!(matches!(read(&specs, &args(&["--root"])), Err(Halt::Error(_))));
    assert!(matches!(
        read(&specs, &args(&["--sizes", "--private"])),
        Err(Halt::Error(_))
    ));
    assert_eq!(read(&specs, &args(&["--root", "x", "-h"])).unwrap_err(), Halt::Help);
    assert_eq!(read(&specs, &args(&["--he"])).unwrap_err(), Halt::Help);
}

/// From update-manifest, whose options parser this module replaced.
#[test]
fn as_argparse_reads_them() {
    use crate::pyargs::{read, Halt};
    let strings = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    let options = [
        Opt::value("--public-key"),
        Opt::value("--previous"),
        Opt::flag("--first"),
        Opt::append("--host"),
    ];
    let with = |positionals: &[&'static str]| {
        let mut all = options.to_vec();
        all.extend(positionals.iter().map(|p| Opt::positional(p)));
        all
    };
    let parsed = read(
        &with(&["manifest"]),
        &strings(&["update.json", "--pub=abc", "--host", "a.b", "--host", "c.d", "--first"]),
    )
    .unwrap();
    assert_eq!(parsed.get("--public-key"), Some("abc"));
    assert_eq!(parsed.list("--host"), ["a.b", "c.d"]);
    assert!(parsed.flag("--first"));
    assert_eq!(parsed.get("manifest"), Some("update.json"));
    assert_eq!(
        read(&with(&["manifest"]), &strings(&["x", "--p", "v"])).unwrap_err(),
        Halt::Error("ambiguous option: --p could match --public-key, --previous".into())
    );
    assert_eq!(
        read(&with(&[]), &strings(&["--public-key"])).unwrap_err(),
        Halt::Error("argument --public-key: expected one argument".into())
    );
    assert_eq!(
        read(&with(&["manifest"]), &strings(&[])).unwrap_err(),
        Halt::Error("the following arguments are required: manifest".into())
    );
    assert_eq!(
        read(&with(&["manifest"]), &strings(&["a", "b", "--x"])).unwrap_err(),
        Halt::Error("unrecognized arguments: b --x".into())
    );
    let negative = read(&with(&["manifest"]), &strings(&["--previous", "-5", "m"])).unwrap();
    assert_eq!(negative.get("--previous"), Some("-5"));
    assert_eq!(read(&with(&[]), &strings(&["-h"])).unwrap_err(), Halt::Help);
}

/// From build-tools, whose argparse copy this module replaced.
#[test]
fn test_arguments_as_argparse_reads_them() {
    let p = Parser::new(
        "prog",
        "Help.",
        vec![
            Opt::value("--src").required(),
            Opt::flag("--dry-run"),
            Opt::append("--file"),
            Opt::value("--name"),
        ],
    );
    let args = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    let a = p
        .parse_for(
            &args(&["--src=x", "--file", "a", "--dry", "--file", "b", "--name", "-5"]),
            80,
        )
        .unwrap();
    assert_eq!(a.get("--src"), Some("x"));
    assert!(a.flag("--dry-run"));
    assert_eq!(a.list("--file"), ["a", "b"]);
    assert_eq!(a.get("--name"), Some("-5"));
    let error = |list: &[&str]| match p.parse_for(&args(list), 80) {
        Err(Stop::Error(text)) => text.lines().last().unwrap().to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(error(&[]), "prog: error: the following arguments are required: --src");
    assert_eq!(error(&["--src"]), "prog: error: argument --src: expected one argument");
    assert_eq!(error(&["--src", "x", "y"]), "prog: error: unrecognized arguments: y");
    assert!(matches!(p.parse_for(&args(&["-h"]), 80), Err(Stop::Help(_))));
}

fn thoron_test() -> Parser {
    Parser::new(
        "thoron-test",
        "A test program.\n\n    thoron-test --work <dir>\n",
        vec![
            Opt::value("--work").required().help("a scratch folder"),
            Opt::value("--limit").help("percent of one core").float(),
            Opt::value("--interval").int(),
        ],
    )
}

fn strings(text: &[&str]) -> Vec<String> {
    text.iter().map(|t| t.to_string()).collect()
}

/// From qa-checks, whose argparse copy this module replaced.
#[test]
fn command_lines_are_read_as_argparse_reads_them() {
    let p = thoron_test();
    let a = p
        .parse_for(
            &strings(&["--wo=x", "--limit", "-5", "--interval", "7", "--work", "y"]),
            80,
        )
        .unwrap();
    assert_eq!(
        (a.get("work"), a.float("limit"), a.int("interval")),
        (Some("y"), Some(-5.0), Some(7))
    );
    let usage = "usage: thoron-test [-h] --work WORK [--limit LIMIT] [--interval INTERVAL]\n";
    let refused = |argv: &[&str]| p.parse_for(&strings(argv), 80).unwrap_err();
    let error = |text: &str| Stop::Error(format!("{usage}thoron-test: error: {text}\n"));
    assert_eq!(refused(&[]), error("the following arguments are required: --work"));
    assert_eq!(refused(&["--work"]), error("argument --work: expected one argument"));
    assert_eq!(
        refused(&["--work", "x", "--limit", "abc"]),
        error("argument --limit: invalid float value: 'abc'")
    );
    assert_eq!(
        refused(&["--work", "x", "--interval", "1.5"]),
        error("argument --interval: invalid int value: '1.5'")
    );
    assert_eq!(
        refused(&["--work", "x", "extra", "--other"]),
        error("unrecognized arguments: extra --other")
    );
    let help = refused(&["--work", "x", "--he"]);
    assert_eq!(help.code(), 0);
    assert_eq!(
        help,
        Stop::Help(format!(
            "{usage}\nA test program.\n\n    thoron-test --work <dir>\n\noptions:\n  -h, --help           show this help \
             message and exit\n  --work WORK          a scratch folder\n  --limit LIMIT        percent of one core\n  \
             --interval INTERVAL\n"
        ))
    );
}

/// From qa-checks, whose argparse copy this module replaced.
#[test]
fn subcommands_are_read_as_argparse_reads_them() {
    let p = Parser::new("thoron-test", "", Vec::new()).commands(
        Some("cmd"),
        true,
        vec![
            Command::new(
                "thoron-test",
                "snapshot",
                "",
                vec![Opt::positional("user_data"), Opt::value("--out").required()],
            ),
            Command::new(
                "thoron-test",
                "compare",
                "",
                vec![Opt::positional("before"), Opt::positional("after")],
            ),
        ],
    );
    let parse = |argv: &[&str]| p.parse_for(&strings(argv), 80);
    let a = parse(&["snapshot", "ud", "--out", "o.json"]).unwrap();
    assert_eq!(
        (a.get("cmd"), a.get("user_data"), a.get("out")),
        (Some("snapshot"), Some("ud"), Some("o.json"))
    );
    let a = parse(&["compare", "a.json", "b.json"]).unwrap();
    assert_eq!((a.get("before"), a.get("after")), (Some("a.json"), Some("b.json")));
    let usage = "usage: thoron-test [-h] {snapshot,compare} ...\n";
    let stderr = |stop: Stop| match stop {
        Stop::Error(text) => text,
        Stop::Help(text) => panic!("help: {text}"),
    };
    assert_eq!(
        stderr(parse(&[]).unwrap_err()),
        format!("{usage}thoron-test: error: the following arguments are required: cmd\n")
    );
    assert_eq!(
        stderr(parse(&["other"]).unwrap_err()),
        format!("{usage}thoron-test: error: argument cmd: invalid choice: 'other' (choose from snapshot, compare)\n")
    );
    assert_eq!(
        stderr(parse(&["compare", "a.json"]).unwrap_err()),
        "usage: thoron-test compare [-h] before after\nthoron-test compare: error: the following arguments are \
         required: after\n"
    );
    assert_eq!(
        stderr(parse(&["compare", "a", "b", "c"]).unwrap_err()),
        format!("{usage}thoron-test: error: unrecognized arguments: c\n")
    );
}

// --- from qa, whose argparse copy this module replaced -------------------------------------------------------------

fn qa_opts() -> Vec<Opt> {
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

fn qa_read(description: &str, opts: &[Opt], text: &str, rest: Option<&'static str>) -> Result<Namespace, Stop> {
    crate::pyargs::parser("prog", description, opts, rest).parse_for(&argv(text), 80)
}

fn parsed(text: &str) -> Namespace {
    match qa_read("", &qa_opts(), text, None) {
        Ok(p) => p,
        Err(stop) => panic!("{stop:?}"),
    }
}

fn error(text: &str) -> String {
    match qa_read("", &qa_opts(), text, None) {
        Err(Stop::Error(e)) => e.lines().last().unwrap().to_string(),
        _ => panic!("no error for {text}"),
    }
}

#[test]
fn test_values_flags_and_lists() {
    let a = parsed("--browser b.exe --runs=7 --profiles --machine a --machine b --timeout 1e3 --runs -2");
    assert_eq!(a.get("--browser"), Some("b.exe"));
    assert_eq!(a.int("--runs").unwrap_or(5), -2);
    assert_eq!(a.int("--startup-runs").unwrap_or(30), 30);
    assert_eq!(a.float("--timeout").unwrap_or(900.0), 1000.0);
    assert!(a.flag("--profiles"));
    assert_eq!(a.list("--machine"), vec!["a", "b"]);
}

#[test]
fn test_a_unique_start_of_a_name_is_the_name() {
    assert_eq!(parsed("--brow x --start 9").int("--startup-runs").unwrap_or(0), 9);
    assert_eq!(parsed("--brow x --r 4").int("--runs").unwrap_or(0), 4);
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
    // Python 3.12.8 lists the choices without quotes (the copy had the quotes of earlier 3.12 releases)
    assert_eq!(
        error("--browser x --machine c"),
        "prog: error: argument --machine: invalid choice: 'c' (choose from a, b)"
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
    match qa_read("What it does.", &qa_opts(), "--help", None) {
        Err(Stop::Help(h)) => {
            assert!(h.starts_with("usage: prog [-h] --browser BROWSER [--runs RUNS]"));
            assert!(
                h.contains("\n\nWhat it does.\n\noptions:\n  -h, --help            show this help message and exit\n")
            );
        }
        _ => panic!("no help"),
    }
    let rest = |text: &str| match qa_read("", &[Opt::new("--root", Kind::Text)], text, Some("command")) {
        Ok(p) => (p.get("--root").map(String::from), p.list("command")),
        _ => panic!("{text}"),
    };
    assert_eq!(rest("--root r -- ls -la"), (Some("r".into()), argv("-- ls -la")));
    assert_eq!(rest("--root r ls --root x"), (Some("r".into()), argv("ls --root x")));
}

/// From browser-checks, whose textwrap port this module's replaced.
#[test]
fn help_text_wraps_as_argparse_does() {
    use crate::pyargs::{chunks, wrap};
    let cases: [(&str, &[&str]); 3] = [
        (
            "test Thoron's native ad-blocking engine (no extension) instead of --extension",
            &[
                "test",
                " ",
                "Thoron's",
                " ",
                "native",
                " ",
                "ad-",
                "blocking",
                " ",
                "engine",
                " ",
                "(no",
                " ",
                "extension)",
                " ",
                "instead",
                " ",
                "of",
                " ",
                "--extension",
            ],
        ),
        (
            "a real window (off-screen) instead of headless: needed for cosmetic filtering",
            &[
                "a",
                " ",
                "real",
                " ",
                "window",
                " ",
                "(off-",
                "screen)",
                " ",
                "instead",
                " ",
                "of",
                " ",
                "headless:",
                " ",
                "needed",
                " ",
                "for",
                " ",
                "cosmetic",
                " ",
                "filtering",
            ],
        ),
        (
            "unpacked extension folder (not with --bundled)",
            &[
                "unpacked",
                " ",
                "extension",
                " ",
                "folder",
                " ",
                "(not",
                " ",
                "with",
                " ",
                "--bundled)",
            ],
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(chunks(text), expected);
    }
    assert_eq!(
        wrap(
            "test the browser's own built-in uBlock Origin instead of --extension",
            11
        ),
        [
            "test the",
            "browser's",
            "own built-",
            "in uBlock",
            "Origin",
            "instead of",
            "--extension"
        ]
    );
    assert_eq!(wrap("abcdefghij-klmnop", 11), ["abcdefghij-", "klmnop"]);
}

/// An option with two names (`add_argument("--mac", "--macos", ...)`), in a group of which one may be given.
fn aliases() -> Parser {
    Parser::new(
        "t",
        "d",
        vec![
            Opt::value("--src").metavar("PATH").help("the source"),
            Opt::flag("--mac").aliases(&["--macos"]).help("a mac"),
            Opt::flag("--raspi").aliases(&["--arm64"]).help("a pi"),
            Opt::flag("--woa").help("arm windows"),
        ],
    )
    .exclusive(&["--mac", "--raspi", "--woa"], false)
}

#[test]
fn test_an_option_with_two_names_as_argparse_reads_it() {
    // the texts are Python 3.12.8's, at 80 columns
    let usage = "usage: t [-h] [--src PATH] [--mac | --raspi | --woa]\n";
    assert_eq!(
        aliases().parse_for(&strings(&["--help"]), 80),
        Err(Stop::Help(format!(
            "{usage}\nd\n\noptions:\n  -h, --help        show this help message and exit\n  --src PATH        the \
             source\n  --mac, --macos    a mac\n  --raspi, --arm64  a pi\n  --woa             arm windows\n"
        )))
    );
    for (argv, mac, raspi) in [
        (&["--macos"][..], true, false),
        (&["--maco"][..], true, false),
        (&["--ar"][..], false, true),
        (&["--mac", "--macos"][..], true, false),
    ] {
        let namespace = aliases().parse_for(&strings(argv), 80).unwrap();
        assert_eq!(
            (namespace.flag("--mac"), namespace.flag("--raspi")),
            (mac, raspi),
            "{argv:?}"
        );
        assert!(!namespace.flag("--woa"));
    }
    for (argv, error) in [
        (
            &["--arm64", "--woa"][..],
            "argument --woa: not allowed with argument --raspi/--arm64",
        ),
        (
            &["--macos", "--raspi"][..],
            "argument --raspi/--arm64: not allowed with argument --mac/--macos",
        ),
        (&["--m"][..], "ambiguous option: --m could match --mac, --macos"),
    ] {
        assert_eq!(
            aliases().parse_for(&strings(argv), 80),
            Err(Stop::Error(format!("{usage}t: error: {error}\n"))),
            "{argv:?}"
        );
    }
}

fn length(text: &str) -> Result<(), Option<String>> {
    text.parse::<u32>().map(|_| ()).map_err(|_| None)
}

fn pair(text: &str) -> Result<(), Option<String>> {
    match text.split_once('=') {
        Some((name, _)) if !name.is_empty() => Ok(()),
        _ => Err(Some(format!("{} is not NAME=VALUE", repr(text)))),
    }
}

/// A `type=` function of the program's own runs as argparse reads each value: before the required options are
/// looked for, the first bad value in the command line's order, with "invalid <name> value" for a ValueError and
/// the text of an ArgumentTypeError (as `seconds` of the Python soak test and `_pref` of the Python netlog check did
/// with Python 3.12.8).
#[test]
fn test_a_type_of_the_programs_own_is_checked_as_argparse_checks_it() {
    let p = Parser::new(
        "prog",
        "",
        vec![
            Opt::value("--work").required(),
            Opt::value("--length").typed("length", length),
            Opt::append("--pref").typed("_pref", pair).metavar("NAME=VALUE"),
        ],
    );
    let error = |list: &[&str]| match p.parse_for(&strings(list), 80) {
        Err(Stop::Error(text)) => text.lines().last().unwrap().to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        error(&["--length", "5x"]),
        "prog: error: argument --length: invalid length value: '5x'"
    );
    assert_eq!(
        error(&["--pref", "a=1", "--pref", "b", "--length", "x"]),
        "prog: error: argument --pref: 'b' is not NAME=VALUE"
    );
    assert_eq!(
        error(&["--length", "5"]),
        "prog: error: the following arguments are required: --work"
    );
    let a = p
        .parse_for(&strings(&["--work", "w", "--pref=a=1", "--length", "7"]), 80)
        .unwrap();
    assert_eq!(
        (a.get("--length"), a.list("--pref")),
        (Some("7"), vec!["a=1".to_string()])
    );
    assert!(p.format_usage_for(80).contains("[--pref NAME=VALUE]"));
}

// --- arguments that are not Unicode, and ints of any size -------------------------------------------------------

/// An OS string Python reads as `text` with U+DC80 at its end (Windows: that lone surrogate; elsewhere the byte
/// 0x80, which surrogateescape makes U+DC80).
fn with_dc80(text: &str) -> std::ffi::OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        let mut units: Vec<u16> = text.encode_utf16().collect();
        units.push(0xDC80);
        std::ffi::OsString::from_wide(&units)
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0x80);
        std::ffi::OsString::from_vec(bytes)
    }
}

fn os_parser() -> Parser {
    Parser::new(
        "p",
        "d",
        vec![
            Opt::value("--browser").required(),
            Opt::value("--work").required(),
            Opt::value("--timeout").int().default("90"),
            Opt::flag("--headed"),
        ],
    )
}

/// The last line argparse wrote on stderr, or the namespace.
fn os_parse(args: Vec<std::ffi::OsString>) -> Result<Namespace, String> {
    os_parser().parse_os_for(&args, 80).map_err(|stop| match stop {
        Stop::Error(text) | Stop::Help(text) => text.trim_end().lines().last().unwrap_or("").to_string(),
    })
}

fn os(text: &str) -> std::ffi::OsString {
    std::ffi::OsString::from(text)
}

/// What Python 3.12.8's argparse did with these arguments (given as str with '\udc80', as sys.argv holds them).
#[test]
fn arguments_that_are_not_unicode_are_kept_and_shown_as_python_s() {
    let a = os_parse(vec![os("--browser"), with_dc80("b"), os("--work"), os("w")]).unwrap();
    assert_eq!(a.os("browser"), Some(with_dc80("b")));
    assert_eq!(a.text("browser").unwrap().repr(), r"'b\udc80'");
    assert_eq!(a.get("browser"), Some("b\u{fffd}"));
    assert_eq!(a.big_int("timeout"), Some(crate::pyint::Int::from(90i64)));
    let a = os_parse(vec![os("--browser=b\u{e9}"), os("--work"), os("w")]).unwrap();
    assert_eq!(a.os("browser"), Some(os("b\u{e9}")));
    let mut equals = os("--browser=");
    equals.push(with_dc80("b"));
    let a = os_parse(vec![equals, os("--work"), os("w")]).unwrap();
    assert_eq!(a.os("browser"), Some(with_dc80("b")));
    let base = || vec![os("--browser"), os("b"), os("--work"), os("w")];
    let more = |extra: Vec<std::ffi::OsString>| {
        let mut args = base();
        args.extend(extra);
        os_parse(args)
    };
    assert_eq!(
        more(vec![with_dc80("x")]).unwrap_err(),
        r"p: error: unrecognized arguments: x\udc80"
    );
    let mut bad = with_dc80("");
    bad.push("1");
    assert_eq!(
        more(vec![os("--timeout"), bad]).unwrap_err(),
        r"p: error: argument --timeout: invalid int value: '\udc801'"
    );
    assert_eq!(
        os_parse(vec![
            with_dc80("--bro"),
            os("x"),
            os("--browser"),
            os("b"),
            os("--work"),
            os("w")
        ])
        .unwrap_err(),
        r"p: error: unrecognized arguments: --bro\udc80 x"
    );
    assert_eq!(
        os_parse(vec![with_dc80("-"), os("--browser"), os("b"), os("--work"), os("w")]).unwrap_err(),
        r"p: error: unrecognized arguments: -\udc80"
    );
    let mut headed = os("--headed=");
    headed.push(with_dc80(""));
    assert_eq!(
        more(vec![headed]).unwrap_err(),
        r"p: error: argument --headed: ignored explicit argument '\udc80'"
    );
}

#[test]
fn an_int_option_holds_python_s_int_of_any_size() {
    let base = || vec![os("--browser"), os("b"), os("--work"), os("w"), os("--timeout")];
    let with = |value: &str| {
        let mut args = base();
        args.push(os(value));
        os_parse(args)
    };
    let a = with("123456789012345678901234567890").unwrap();
    assert_eq!(
        a.big_int("timeout"),
        crate::pyint::Int::from_decimal("123456789012345678901234567890")
    );
    assert_eq!(a.int("timeout"), Some(i64::MAX));
    let a = with("\u{661}\u{662}").unwrap();
    assert_eq!(a.big_int("timeout"), Some(crate::pyint::Int::from(12i64)));
    let ones = "1".repeat(4301);
    assert_eq!(
        with(&ones).unwrap_err(),
        format!("p: error: argument --timeout: invalid int value: '{ones}'")
    );
    assert_eq!(
        with(&"1".repeat(4300))
            .unwrap()
            .big_int("timeout")
            .unwrap()
            .digit_count(),
        4300
    );
}
