// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-adblock-lists: Thoron adblock's lists, settings files, proof and shield, and two Windows UI checks,
//! one command a check of tools/qa (`adblock-trust-check` is tools/qa/adblock_trust_check.py, and so on), with
//! its arguments, its output and its exit codes.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use thoron_qa::args::{self, Kind, Opt, Outcome, Parsed};
use thoron_qa_adblock_lists::{
    adblock_backup_check, adblock_breakage, adblock_context_check, adblock_i18n_check, adblock_icon_check,
    adblock_live_update_check, adblock_menulists_check, adblock_proof, adblock_resources_check, adblock_trust_check,
    texts, ui_look_check, windows_security_check,
};
use thoron_qa_checks::PythonLines;

const PROGRAM: &str = "thoron-qa-adblock-lists";
const PROFILE: &str = "scratch folder for the throwaway profile";
const PROFILES: &str = "scratch folder for the throwaway profiles";
const LISTS: &str = "the bundled lists file (default: next to the browser)";

type Out<'a> = &'a mut dyn Write;

/// A check that takes the browser and a scratch folder (and the bundled lists where the Python check does).
struct Check {
    name: &'static str,
    doc: &'static str,
    work: &'static str,
    lists: bool,
    run: fn(&Path, &Path, Option<&Path>, Out, Out) -> u8,
}

const CHECKS: [Check; 9] = [
    Check {
        name: "adblock-live-update-check",
        doc: texts::LIVE_UPDATE_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| adblock_live_update_check::main(b, w, o, e),
    },
    Check {
        name: "adblock-menulists-check",
        doc: texts::MENULISTS_DOC,
        work: PROFILE,
        lists: true,
        run: adblock_menulists_check::main,
    },
    Check {
        name: "adblock-resources-check",
        doc: texts::RESOURCES_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| adblock_resources_check::main(b, w, o, e),
    },
    Check {
        name: "adblock-backup-check",
        doc: texts::BACKUP_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| adblock_backup_check::main(b, w, o, e),
    },
    Check {
        name: "adblock-trust-check",
        doc: texts::TRUST_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| adblock_trust_check::main(b, w, o, e),
    },
    Check {
        name: "adblock-i18n-check",
        doc: texts::I18N_DOC,
        work: PROFILES,
        lists: false,
        run: |b, w, _, o, e| adblock_i18n_check::main(b, w, o, e),
    },
    Check {
        name: "adblock-icon-check",
        doc: texts::ICON_DOC,
        work: PROFILE,
        lists: true,
        run: adblock_icon_check::main,
    },
    Check {
        name: "adblock-context-check",
        doc: texts::CONTEXT_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| adblock_context_check::main(b, w, o, e),
    },
    Check {
        name: "windows-security-check",
        doc: texts::WINDOWS_SECURITY_DOC,
        work: PROFILE,
        lists: false,
        run: |b, w, _, o, e| windows_security_check::main(b, w, o, e),
    },
];

/// Every command and what it checks, for the program's own help.
const WHAT: [(&str, &str); 12] = [
    (
        "adblock-live-update-check",
        "list updates from the real list servers (online)",
    ),
    ("adblock-menulists-check", "the filter lists in the shield's menu"),
    (
        "adblock-resources-check",
        "signed updates of the scriptlets and stand-ins",
    ),
    (
        "adblock-backup-check",
        "back up, reset, restore, cloud storage, uBlock Origin's backup",
    ),
    ("adblock-trust-check", "\"Allow custom filters requiring trust\""),
    ("adblock-i18n-check", "the blocker's pages in the browser's language"),
    (
        "adblock-icon-check",
        "the shield in the address bar and the toolbar (Windows)",
    ),
    (
        "adblock-context-check",
        "the items of the page's context menu (Windows)",
    ),
    (
        "windows-security-check",
        "Windows Security prompts brought to the front (Windows)",
    ),
    ("adblock-proof", "the proof measurements on local test pages"),
    ("adblock-breakage", "breakage and load times on popular sites (online)"),
    (
        "ui-look-check",
        "pictures of the hand-ported Thorium UI options (Windows)",
    ),
];

/// The docstring as the program's help: its command lines name this program.
fn doc(name: &str, text: &str) -> String {
    let script = name.replace('-', "_");
    text.replace(&format!("py -3 -I tools/qa/{script}.py"), &format!("{PROGRAM} {name}"))
}

fn usage() -> String {
    let mut text = format!(
        "usage: {PROGRAM} <command> [arguments]\n\n\
         Thoron adblock's lists, settings files, proof and shield, and two Windows UI checks, 1:1 with the checks\n\
         of tools/qa (adblock-trust-check is tools/qa/adblock_trust_check.py, and so on):\n"
    );
    for (name, what) in WHAT {
        text.push_str(&format!("    {name:<27}{what}\n"));
    }
    text.push_str(&format!("\n{PROGRAM} <command> -h shows a command's own help."));
    text
}

fn read(prog: &str, description: &str, opts: &[Opt], argv: &[String]) -> Result<Parsed, ExitCode> {
    match args::parse(prog, description, opts, argv, None) {
        Outcome::Parsed(parsed) => Ok(parsed),
        Outcome::Help(text) => {
            // argparse's help of a command without a description has no empty lines for one
            let text = if description.is_empty() {
                text.replacen("\n\n\n\noptions:", "\n\noptions:", 1)
            } else {
                text
            };
            let _ = PythonLines(io::stdout()).write_all(text.as_bytes());
            Err(ExitCode::SUCCESS)
        }
        Outcome::Error(text) => {
            let _ = PythonLines(io::stderr()).write_all(text.as_bytes());
            Err(ExitCode::from(2))
        }
    }
}

fn path(parsed: &Parsed, name: &str) -> PathBuf {
    PathBuf::from(parsed.text(name).unwrap_or_default())
}

fn run_check(check: &Check, argv: &[String]) -> ExitCode {
    let mut opts = vec![
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required().help(check.work),
    ];
    if check.lists {
        opts.push(Opt::new("--lists", Kind::Text).help(LISTS));
    }
    let prog = format!("{PROGRAM} {}", check.name);
    let a = match read(&prog, &doc(check.name, check.doc), &opts, argv) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let lists = a.text("--lists").map(PathBuf::from);
    let code = (check.run)(
        &path(&a, "--browser"),
        &path(&a, "--work"),
        lists.as_deref(),
        &mut PythonLines(io::stdout()),
        &mut PythonLines(io::stderr()),
    );
    ExitCode::from(code)
}

fn proof_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--extension", Kind::Text)
            .required()
            .help("unpacked uBlock Origin"),
        Opt::new("--work", Kind::Text).required().help(PROFILES),
        Opt::new("--runs", Kind::Int),
        Opt::new("--warm", Kind::Int).help("unmeasured rounds of all pages before the measured ones"),
        Opt::new("--memory-runs", Kind::Int),
        Opt::new("--turns", Kind::Int).help(
            "take the measured loads of the configurations in this many turns (default 1: each configuration from \
             start to end before the next)",
        ),
        Opt::new("--remote-delay", Kind::Int).help("ms added to every mapped host's answer"),
        Opt::new("--modes", Kind::Text),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--md", Kind::Text),
    ];
    let prog = format!("{PROGRAM} adblock-proof");
    let a = match read(&prog, &doc("adblock-proof", texts::PROOF_DOC), &opts, argv) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = adblock_proof::Options {
        browser: path(&a, "--browser"),
        extension: path(&a, "--extension"),
        work: path(&a, "--work"),
        runs: a.int("--runs", 15),
        warm: a.int("--warm", 3),
        memory_runs: a.int("--memory-runs", 3),
        turns: a.int("--turns", 1),
        remote_delay: a.int("--remote-delay", 40),
        modes: a
            .text("--modes")
            .map(String::from)
            .unwrap_or_else(|| adblock_proof::MODES.join(",")),
        out: path(&a, "--out"),
        md: a.text("--md").map(PathBuf::from),
    };
    ExitCode::from(adblock_proof::main(
        &options,
        &mut PythonLines(io::stdout()),
        &mut PythonLines(io::stderr()),
    ))
}

fn breakage_main(argv: &[String]) -> ExitCode {
    let prog = format!("{PROGRAM} adblock-breakage");
    let description = doc("adblock-breakage", texts::BREAKAGE_DOC);
    let choices = "{list,run,inner,time}";
    let command = argv.first().map(String::as_str).unwrap_or("");
    let mut stdout = PythonLines(io::stdout());
    let mut stderr = PythonLines(io::stderr());
    if command == "-h" || command == "--help" {
        let _ = write!(
            stdout,
            "usage: {prog} [-h] {choices} ...\n\n{}\n\npositional arguments:\n  {choices}\n\noptions:\n  -h, \
             --help{:12}show this help message and exit\n",
            description.trim_end(),
            ""
        );
        return ExitCode::SUCCESS;
    }
    if !["list", "run", "inner", "time"].contains(&command) {
        let text = if command.is_empty() {
            "the following arguments are required: cmd".to_string()
        } else {
            format!(
                // as Python 3.12 words it: the choices without quotes
                "argument cmd: invalid choice: {} (choose from list, run, inner, time)",
                thoron_common::python::repr(command)
            )
        };
        let _ = write!(stderr, "usage: {prog} [-h] {choices} ...\n{prog}: error: {text}\n");
        return ExitCode::from(2);
    }
    let sub = format!("{prog} {command}");
    let rest = &argv[1..];
    let extension = Opt::new("--extension", Kind::Text)
        .required()
        .help("unpacked uBlock Origin");
    let opts: Vec<Opt> = match command {
        "list" => vec![
            Opt::new("--tranco", Kind::Text).required(),
            Opt::new("--list-id", Kind::Text).required(),
            Opt::new("--date", Kind::Text).required(),
            Opt::new("--n", Kind::Int),
            Opt::new("--exclude", Kind::Text).help("domains to leave out, comma-separated (not written to the list)"),
            Opt::new("--out", Kind::Text).required(),
        ],
        "run" => vec![
            Opt::new("--browser", Kind::Text).required(),
            extension,
            Opt::new("--sites", Kind::Text).required(),
            Opt::new("--work", Kind::Text).required(),
            Opt::new("--modes", Kind::Text),
            Opt::new("--limit", Kind::Int),
            Opt::new("--out", Kind::Text).required(),
            Opt::new("--md", Kind::Text),
        ],
        "inner" => vec![
            Opt::new("--browser", Kind::Text).required(),
            Opt::new("--sites", Kind::Text).required(),
            Opt::new("--work", Kind::Text).required(),
            Opt::new("--limit", Kind::Int),
            Opt::new("--out", Kind::Text).required(),
        ],
        _ => vec![
            Opt::new("--browser", Kind::Text).required(),
            extension,
            Opt::new("--sites", Kind::Text).required(),
            Opt::new("--work", Kind::Text).required(),
            Opt::new("--rounds", Kind::Int),
            Opt::new("--limit", Kind::Int),
            Opt::new("--out", Kind::Text).required(),
            Opt::new("--md", Kind::Text),
        ],
    };
    let a = match read(&sub, "", &opts, rest) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let text = |name: &str| a.text(name).unwrap_or_default().to_string();
    let todo = match command {
        "list" => adblock_breakage::Command::List {
            tranco: text("--tranco"),
            list_id: text("--list-id"),
            date: text("--date"),
            n: a.int("--n", 100),
            exclude: text("--exclude"),
            out: text("--out"),
        },
        "run" => adblock_breakage::Command::Run {
            browser: path(&a, "--browser"),
            extension: path(&a, "--extension"),
            sites: text("--sites"),
            work: path(&a, "--work"),
            modes: a
                .text("--modes")
                .map(String::from)
                .unwrap_or_else(|| adblock_breakage::MODES.join(",")),
            limit: a.int("--limit", 0),
            out: path(&a, "--out"),
            md: a.text("--md").map(PathBuf::from),
        },
        "inner" => adblock_breakage::Command::Inner {
            browser: path(&a, "--browser"),
            sites: text("--sites"),
            work: path(&a, "--work"),
            limit: a.int("--limit", 0),
            out: text("--out"),
        },
        _ => adblock_breakage::Command::Time {
            browser: path(&a, "--browser"),
            extension: path(&a, "--extension"),
            sites: text("--sites"),
            work: path(&a, "--work"),
            rounds: a.int("--rounds", 2),
            limit: a.int("--limit", 0),
            out: path(&a, "--out"),
            md: a.text("--md").map(PathBuf::from),
        },
    };
    ExitCode::from(adblock_breakage::main(&todo, &mut stdout, &mut stderr))
}

fn ui_look_main(argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::List).required(),
        Opt::new("--label", Kind::List).required(),
        Opt::new("--out", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
    ];
    let prog = format!("{PROGRAM} ui-look-check");
    let a = match read(&prog, &doc("ui-look-check", texts::UI_LOOK_DOC), &opts, argv) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let (browsers, labels) = (a.list("--browser"), a.list("--label"));
    if browsers.len() != labels.len() {
        let _ = write!(
            PythonLines(io::stderr()),
            "{}\n{prog}: error: one --label for each --browser\n",
            args::usage(&prog, &opts, None)
        );
        return ExitCode::from(2);
    }
    let pairs: Vec<(PathBuf, String)> = browsers.into_iter().map(PathBuf::from).zip(labels).collect();
    ExitCode::from(ui_look_check::main(
        &pairs,
        a.text("--out").unwrap_or_default(),
        &path(&a, "--work"),
        &mut PythonLines(io::stdout()),
        &mut PythonLines(io::stderr()),
    ))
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
    let rest = &argv[1..];
    match name {
        "-h" | "--help" => {
            println!("{}", usage());
            ExitCode::SUCCESS
        }
        "adblock-proof" => proof_main(rest),
        "adblock-breakage" => breakage_main(rest),
        "ui-look-check" => ui_look_main(rest),
        _ => match CHECKS.iter().find(|check| check.name == name) {
            Some(check) => run_check(check, rest),
            None => {
                eprintln!("{PROGRAM}: unknown command {command}\n\n{}", usage());
                ExitCode::from(2)
            }
        },
    }
}
