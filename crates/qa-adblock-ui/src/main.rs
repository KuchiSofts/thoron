// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-adblock-ui: Thoron adblock's own pages and settings checked end to end and offline, a command for
//! each of the ad blocking UI and settings checks of tools/qa (`adblock-menu-check` for adblock_menu_check.py, and
//! so on). Each takes the Python check's arguments and prints what it prints.

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use thoron_qa::args::{self, Kind, Opt, Outcome};
use thoron_qa_adblock_ui::shared::{Options, PythonLines};
use thoron_qa_adblock_ui::{
    adblock_advanced_check, adblock_grid_check, adblock_logger_check, adblock_menu_check, adblock_options_check,
    adblock_popup_check, adblock_settings_check, adblock_settings_link_check, adblock_theme_check, adblock_tools_check,
    adblock_viewer_check,
};

const PROG: &str = "thoron-qa-adblock-ui";

type CheckMain = fn(&Options, &mut dyn Write, &mut dyn Write) -> u8;

/// A command: the check's name, its help, its options and what it does.
struct Check {
    command: &'static str,
    summary: &'static str,
    doc: &'static str,
    /// The help of `--work` ("" for none).
    work_help: &'static str,
    /// Whether it takes `--lists`.
    lists: bool,
    main: CheckMain,
}

const PROFILE: &str = "scratch folder for the throwaway profile";
const PROFILES: &str = "scratch folder for the throwaway profiles";

const CHECKS: &[Check] = &[
    Check {
        command: "adblock-menu-check",
        summary: "the toolbar menu, its switches, the picker and the zapper",
        doc: adblock_menu_check::DOC,
        work_help: PROFILE,
        lists: true,
        main: adblock_menu_check::main,
    },
    Check {
        command: "adblock-options-check",
        summary: "the Settings section of chrome://adblock",
        doc: adblock_options_check::DOC,
        work_help: PROFILE,
        lists: true,
        main: adblock_options_check::main,
    },
    Check {
        command: "adblock-advanced-check",
        summary: "auto-update, the advanced user and the size of large media",
        doc: adblock_advanced_check::DOC,
        work_help: PROFILE,
        lists: false,
        main: adblock_advanced_check::main,
    },
    Check {
        command: "adblock-settings-check",
        summary: "chrome://adblock worked as a person works it",
        doc: adblock_settings_check::DOC,
        work_help: "",
        lists: true,
        main: adblock_settings_check::main,
    },
    Check {
        command: "adblock-settings-link-check",
        summary: "Thoron adblock in the side menu of chrome://settings",
        doc: adblock_settings_link_check::DOC,
        work_help: PROFILE,
        lists: false,
        main: adblock_settings_link_check::main,
    },
    Check {
        command: "adblock-popup-check",
        summary: "pop-ups: the lists' $popup rules and \"no pop-ups\"",
        doc: adblock_popup_check::DOC,
        work_help: PROFILES,
        lists: true,
        main: adblock_popup_check::main,
    },
    Check {
        command: "adblock-theme-check",
        summary: "the theme choice for the pages",
        doc: adblock_theme_check::DOC,
        work_help: PROFILE,
        lists: false,
        main: adblock_theme_check::main,
    },
    Check {
        command: "adblock-viewer-check",
        summary: "the list viewer",
        doc: adblock_viewer_check::DOC,
        work_help: PROFILE,
        lists: false,
        main: adblock_viewer_check::main,
    },
    Check {
        command: "adblock-logger-check",
        summary: "the logger, its filters and \"Why?\"",
        doc: adblock_logger_check::DOC,
        work_help: PROFILE,
        lists: true,
        main: adblock_logger_check::main,
    },
    Check {
        command: "adblock-grid-check",
        summary: "the menu's grid of rules",
        doc: adblock_grid_check::DOC,
        work_help: PROFILE,
        lists: true,
        main: adblock_grid_check::main,
    },
    Check {
        command: "adblock-tools-check",
        summary: "the tools of chrome://adblock",
        doc: adblock_tools_check::DOC,
        work_help: PROFILE,
        lists: false,
        main: adblock_tools_check::main,
    },
];

fn usage() -> String {
    let mut text = format!(
        "usage: {PROG} <command> [arguments]\n\n\
         Thoron adblock's own pages and settings checked end to end and offline, 1:1 with the Python checks of\n\
         tools/qa (each command is tools/qa/<command with _>.py):\n"
    );
    for check in CHECKS {
        text.push_str(&format!("    {:<29}{}\n", check.command, check.summary));
    }
    text.push_str(&format!("\n{PROG} <command> -h shows a command's own help."));
    text
}

/// The check's docstring as the command's help: its command line names this program.
fn doc(check: &Check) -> String {
    let script = format!("{}.py", check.command.replace('-', "_"));
    check.doc.replace(
        &format!("py -3 -I tools/qa/{script}"),
        &format!("{PROG} {}", check.command),
    )
}

fn run(check: &Check, argv: &[String]) -> ExitCode {
    let mut opts = vec![
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required().help(check.work_help),
    ];
    if check.lists {
        opts.push(Opt::new("--lists", Kind::Text).help("the bundled lists file (default: next to the browser)"));
    }
    let prog = format!("{PROG} {}", check.command);
    let a = match args::parse(&prog, &doc(check), &opts, argv, None) {
        Outcome::Parsed(parsed) => parsed,
        Outcome::Help(text) => {
            let _ = PythonLines(io::stdout().lock()).write_all(text.as_bytes());
            return ExitCode::SUCCESS;
        }
        Outcome::Error(text) => {
            let _ = PythonLines(io::stderr().lock()).write_all(text.as_bytes());
            return ExitCode::from(2);
        }
    };
    let options = Options {
        browser: PathBuf::from(a.text("--browser").unwrap_or_default()),
        work: PathBuf::from(a.text("--work").unwrap_or_default()),
        lists: a.text("--lists").map(PathBuf::from),
    };
    // what the check prints ends its lines as Python's print does (CRLF on Windows)
    let mut stdout = PythonLines(io::stdout().lock());
    let mut stderr = PythonLines(io::stderr().lock());
    let code = (check.main)(&options, &mut stdout, &mut stderr);
    let _ = stdout.flush();
    ExitCode::from(code)
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let Some(command) = argv.first() else {
        let _ = writeln!(PythonLines(io::stderr().lock()), "{}", usage());
        return ExitCode::from(2);
    };
    let name = command.replace('_', "-");
    let name = name.strip_suffix(".py").unwrap_or(&name);
    if name == "-h" || name == "--help" {
        let _ = writeln!(PythonLines(io::stdout().lock()), "{}", usage());
        return ExitCode::SUCCESS;
    }
    match CHECKS.iter().find(|check| check.command == name) {
        Some(check) => run(check, &argv[1..]),
        None => {
            let _ = writeln!(
                PythonLines(io::stderr().lock()),
                "{PROG}: unknown command {command}\n\n{}",
                usage()
            );
            ExitCode::from(2)
        }
    }
}
