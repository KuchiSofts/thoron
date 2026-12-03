// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-adblock-engine: Thoron adblock's engine checked end to end and offline, one command a check of
//! tools/qa (`adblock-syntax-check` is tools/qa/adblock_syntax_check.py, and so on), with its arguments, its
//! output and its exit codes.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_qa::args::{self, Kind, Opt, Outcome};
use thoron_qa_adblock_engine::{
    cname, cosmetic, earlyhints, fakes, handover, header, hosts, htmlfilter, largemedia, proceed, redirect, rules,
    site_switch, strict, syntax, texts, uritransform, urlrules, urlskip, worker, Options,
};

const PROGRAM: &str = "thoron-qa-adblock-engine";

const PROFILES: &str = "scratch folder for the throwaway profiles";
const PROFILE: &str = "scratch folder for the throwaway profile";
const BUNDLED: &str = "bundled lists (default: thoron_adblock_lists.txt next to it)";
const LISTS_FILE: &str = "the bundled lists file (default: next to the browser)";
const RUNNER: &str = "procedural.js (default: components/thoron_adblock/ of the tree the browser was built in)";

type Run = fn(&Options, &mut dyn Write, &mut dyn Write) -> u8;

/// One check: its command, its docstring, and the help of its options (`--lists` and `--runner` only where the
/// Python check has them).
struct Check {
    name: &'static str,
    doc: &'static str,
    work: &'static str,
    lists: Option<&'static str>,
    runner: bool,
    run: Run,
}

const CHECKS: [Check; 19] = [
    Check {
        name: "adblock-syntax-check",
        doc: texts::SYNTAX_DOC,
        work: PROFILES,
        lists: Some(BUNDLED),
        runner: true,
        run: syntax::main,
    },
    Check {
        name: "adblock-cosmetic-check",
        doc: texts::COSMETIC_DOC,
        work: PROFILES,
        lists: Some(BUNDLED),
        runner: false,
        run: cosmetic::main,
    },
    Check {
        name: "adblock-redirect-check",
        doc: texts::REDIRECT_DOC,
        work: PROFILES,
        lists: Some(BUNDLED),
        runner: false,
        run: redirect::main,
    },
    Check {
        name: "adblock-worker-check",
        doc: texts::WORKER_DOC,
        work: PROFILES,
        lists: Some(BUNDLED),
        runner: false,
        run: worker::main,
    },
    Check {
        name: "adblock-earlyhints-check",
        doc: texts::EARLYHINTS_DOC,
        work: PROFILES,
        lists: Some(LISTS_FILE),
        runner: false,
        run: earlyhints::main,
    },
    Check {
        name: "adblock-header-check",
        doc: texts::HEADER_DOC,
        work: PROFILES,
        lists: Some(LISTS_FILE),
        runner: false,
        run: header::main,
    },
    Check {
        name: "adblock-uritransform-check",
        doc: texts::URITRANSFORM_DOC,
        work: PROFILES,
        lists: Some(LISTS_FILE),
        runner: false,
        run: uritransform::main,
    },
    Check {
        name: "adblock-htmlfilter-check",
        doc: texts::HTMLFILTER_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: htmlfilter::main,
    },
    Check {
        name: "adblock-cname-check",
        doc: texts::CNAME_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: cname::main,
    },
    Check {
        name: "adblock-fakes-check",
        doc: texts::FAKES_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: fakes::main,
    },
    Check {
        name: "adblock-largemedia-check",
        doc: texts::LARGEMEDIA_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: largemedia::main,
    },
    Check {
        name: "adblock-urlrules-check",
        doc: texts::URLRULES_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: urlrules::main,
    },
    Check {
        name: "adblock-urlskip-check",
        doc: texts::URLSKIP_DOC,
        work: "",
        lists: Some(LISTS_FILE),
        runner: false,
        run: urlskip::main,
    },
    Check {
        name: "adblock-rules-check",
        doc: texts::RULES_DOC,
        work: PROFILE,
        lists: Some(LISTS_FILE),
        runner: false,
        run: rules::main,
    },
    Check {
        name: "adblock-strict-check",
        doc: texts::STRICT_DOC,
        work: PROFILES,
        lists: Some(LISTS_FILE),
        runner: false,
        run: strict::main,
    },
    Check {
        name: "adblock-proceed-check",
        doc: texts::PROCEED_DOC,
        work: PROFILE,
        lists: Some(LISTS_FILE),
        runner: false,
        run: proceed::main,
    },
    Check {
        name: "adblock-hosts-check",
        doc: texts::HOSTS_DOC,
        work: PROFILE,
        lists: None,
        runner: false,
        run: hosts::main,
    },
    Check {
        name: "adblock-handover-check",
        doc: texts::HANDOVER_DOC,
        work: PROFILES,
        lists: None,
        runner: false,
        run: handover::main,
    },
    Check {
        name: "adblock-site-switch-check",
        doc: texts::SITE_SWITCH_DOC,
        work: PROFILES,
        lists: None,
        runner: false,
        run: site_switch::main,
    },
];

/// The docstring as the program's help: its command line names this program.
fn doc(check: &Check) -> String {
    let script = check.name.replace('-', "_");
    check.doc.replace(
        &format!("py -3 -I tools/qa/{script}.py"),
        &format!("{PROGRAM} {}", check.name),
    )
}

fn usage() -> String {
    let mut text = format!(
        "usage: {PROGRAM} <command> [arguments]\n\n\
         Thoron adblock's engine checked end to end and offline, 1:1 with the checks of tools/qa\n\
         (adblock-syntax-check is tools/qa/adblock_syntax_check.py, and so on):\n"
    );
    for check in &CHECKS {
        // what the docstring's first line says, up to "checked ..." or its first bracket
        let first = check.doc.lines().next().unwrap_or("");
        let end = [", checked", " ("]
            .iter()
            .filter_map(|cut| first.find(cut))
            .min()
            .unwrap_or(first.len());
        text.push_str(&format!("    {:<28}{}\n", check.name, &first[..end]));
    }
    text.push_str(&format!("\n{PROGRAM} <command> -h shows a command's own help."));
    text
}

fn run_check(check: &Check, argv: &[String]) -> ExitCode {
    let work = Opt::new("--work", Kind::Text).required().help(check.work);
    let mut opts = vec![Opt::new("--browser", Kind::Text).required(), work];
    if let Some(help) = check.lists {
        opts.push(Opt::new("--lists", Kind::Text).help(help));
    }
    if check.runner {
        opts.push(Opt::new("--runner", Kind::Text).help(RUNNER));
    }
    let prog = format!("{PROGRAM} {}", check.name);
    let parsed = match args::parse(&prog, &doc(check), &opts, argv, None) {
        Outcome::Parsed(parsed) => parsed,
        Outcome::Help(text) => {
            let _ = io::stdout().write_all(text.as_bytes());
            return ExitCode::SUCCESS;
        }
        Outcome::Error(text) => {
            let _ = io::stderr().write_all(text.as_bytes());
            return ExitCode::from(2);
        }
    };
    let options = Options {
        browser: PathBuf::from(parsed.text("--browser").unwrap_or_default()),
        work: PathBuf::from(parsed.text("--work").unwrap_or_default()),
        lists: parsed.text("--lists").map(PathBuf::from),
        runner: parsed.text("--runner").map(PathBuf::from),
    };
    let code = (check.run)(&options, &mut io::stdout(), &mut io::stderr());
    let _ = io::stdout().flush();
    ExitCode::from(code)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let Some(command) = argv.first() else {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    };
    let name = command.replace('_', "-");
    let name = name.strip_suffix(".py").unwrap_or(&name);
    if name == "-h" || name == "--help" {
        println!("{}", usage());
        return ExitCode::SUCCESS;
    }
    match CHECKS.iter().find(|check| check.name == name) {
        Some(check) => run_check(check, &argv[1..]),
        None => {
            eprintln!("{PROGRAM}: unknown command {command}\n\n{}", usage());
            ExitCode::from(2)
        }
    }
}
