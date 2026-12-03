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
