// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-mail: Thoron M-Notifier, the About page's updater, ThoronSetup and the fuzzing of the updater's
//! readers, checked end to end and offline, one command for each Python check of tools/qa it replaced, with its
//! arguments, its output and its exit codes.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use thoron_common::pyargs::{self as args, Command, Kind, Namespace, Opt, Parser, Stop};
use thoron_qa_mail::{
    about_updater_check, about_updater_states_check, mail_auto_backup_check, mail_bridge_check, mail_check,
    mail_imap_check, mail_manage_check, mail_place_check, mail_portable_bind_check, mail_settings_check,
    mail_signin_check, mail_xn_check, texts, thoron_setup_check, update_fuzz,
};

const PROGRAM: &str = "thoron-qa-mail";

/// A mail check's `main(browser, work, out, err)`.
type MailRun = fn(&Path, &Path, &mut dyn Write, &mut dyn Write) -> u8;

/// The commands: their name, their docstring, and the mail checks' run (they all take --browser and --work).
const COMMANDS: [(&str, &str, Option<MailRun>); 14] = [
    ("mail-check", texts::MAIL_DOC, Some(mail_check::main)),
    ("mail-imap-check", texts::MAIL_IMAP_DOC, Some(mail_imap_check::main)),
    (
        "mail-bridge-check",
        texts::MAIL_BRIDGE_DOC,
        Some(mail_bridge_check::main),
    ),
    (
        "mail-manage-check",
        texts::MAIL_MANAGE_DOC,
        Some(mail_manage_check::main),
    ),
    (
        "mail-auto-backup-check",
        texts::MAIL_AUTO_BACKUP_DOC,
        Some(mail_auto_backup_check::main),
    ),
    ("mail-place-check", texts::MAIL_PLACE_DOC, Some(mail_place_check::main)),
    (
        "mail-settings-check",
        texts::MAIL_SETTINGS_DOC,
        Some(mail_settings_check::main),
    ),
    (
        "mail-signin-check",
        texts::MAIL_SIGNIN_DOC,
        Some(mail_signin_check::main),
    ),
    ("mail-xn-check", texts::MAIL_XN_DOC, Some(mail_xn_check::main)),
    ("mail-portable-bind-check", texts::MAIL_PORTABLE_BIND_DOC, None),
    ("about-updater-check", texts::ABOUT_UPDATER_DOC, None),
    ("about-updater-states-check", texts::ABOUT_UPDATER_STATES_DOC, None),
    ("thoron-setup-check", texts::THORON_SETUP_DOC, None),
    ("update-fuzz", texts::UPDATE_FUZZ_DOC, None),
];

fn usage() -> String {
    let mut text = format!(
        "usage: {PROGRAM} <command> [arguments]\n\n\
         Thoron M-Notifier, the About page's updater, ThoronSetup and the updater's fuzzing, checked end to end\n\
         and offline, 1:1 with the Python checks of tools/qa:\n"
    );
    for (name, text_of, _) in &COMMANDS {
        // what the docstring's first line says, up to "checked ..." or its first bracket
        let first = text_of.lines().next().unwrap_or("");
        let end = [", checked", " checked", " ("]
            .iter()
            .filter_map(|cut| first.find(cut))
            .min()
            .unwrap_or(first.len());
        let mut shown = &first[..end];
        // a long first line up to its last comma that fits
        if shown.len() > 80 {
            shown = shown[..80].rfind(", ").map_or(shown, |at| &shown[..at]);
        }
        text.push_str(&format!("    {name:<28}{shown}\n"));
    }
    text.push_str(&format!("\n{PROGRAM} <command> -h shows a command's own help."));
    text
}

/// The command line read, or the exit code of its help or its refusal.
fn parse(prog: &str, description: &str, opts: &[Opt], argv: &[String]) -> Result<Namespace, ExitCode> {
    match args::parse(prog, description, opts, argv, None) {
        Ok(parsed) => Ok(parsed),
        Err(Stop::Help(text)) => {
            // argparse writes no description, and no empty line for it, when a parser has none
            let text = if description.is_empty() {
                text.replacen("\n\n\n\noptions:", "\n\noptions:", 1)
            } else {
                text
            };
            let _ = io::stdout().write_all(text.as_bytes());
            Err(ExitCode::SUCCESS)
        }
        Err(Stop::Error(text)) => {
            let _ = io::stderr().write_all(text.as_bytes());
            Err(ExitCode::from(2))
        }
    }
}

fn path(parsed: &Namespace, name: &str) -> PathBuf {
    PathBuf::from(parsed.get(name).unwrap_or_default())
}

fn done(code: u8) -> ExitCode {
    let _ = io::stdout().flush();
    ExitCode::from(code)
}

fn mail(name: &str, text: &str, run: MailRun, argv: &[String]) -> ExitCode {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
    ];
    let parsed = match parse(&format!("{PROGRAM} {name}"), text, &opts, argv) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    done(run(
        &path(&parsed, "--browser"),
        &path(&parsed, "--work"),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn mail_portable_bind(argv: &[String]) -> ExitCode {
    let name = "mail-portable-bind-check";
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway copies"),
        Opt::new("--legacy-browser", Kind::Text)
            .help("thoron.exe of Thoron 0.1.12: it saves the old entries, and opens the profiles again"),
    ];
    let parsed = match parse(&format!("{PROGRAM} {name}"), texts::MAIL_PORTABLE_BIND_DOC, &opts, argv) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let legacy = parsed.get("--legacy-browser").map(PathBuf::from);
    done(mail_portable_bind_check::main(
        &path(&parsed, "--browser"),
        &path(&parsed, "--work"),
        legacy.as_deref(),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn about_updater(argv: &[String]) -> ExitCode {
    let name = "about-updater-check";
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `about-updater` is made in it"),
        Opt::new("--expect-key", Kind::Flag).help("the build has an update key"),
        Opt::new("--wait", Kind::Float).help("seconds the About page is given (default 8)"),
    ];
    let parsed = match parse(&format!("{PROGRAM} {name}"), texts::ABOUT_UPDATER_DOC, &opts, argv) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    done(about_updater_check::main(
        &path(&parsed, "--browser"),
        &path(&parsed, "--work"),
        parsed.flag("--expect-key"),
        parsed.float("--wait").unwrap_or(8.0),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn about_updater_states(argv: &[String]) -> ExitCode {
    let name = "about-updater-states-check";
    let opts = [
        Opt::new("--chrome-bin", Kind::Text)
            .required()
            .help("the test key build's Chrome-bin folder"),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--through-proxy", Kind::Flag)
            .help("every case through a local HTTP proxy, with no direct route (ROADMAP P4.3)"),
        Opt::new("--manifest-key", Kind::Text).help(
            "sign with this private key (a release build, which trusts the real key); by default the published \
             test key",
        ),
        Opt::new("--modes", Kind::Flag)
            .help("only the update mode cases (ROADMAP P3.26, P3.33), not the line's other states"),
        Opt::new("--schedule", Kind::Flag).help(
            "also the look of the mode tell me on the browser's own schedule and the app menu's badge: about 11 \
             minutes, in a window",
        ),
    ];
    let parsed = match parse(
        &format!("{PROGRAM} {name}"),
        texts::ABOUT_UPDATER_STATES_DOC,
        &opts,
        argv,
    ) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let a = about_updater_states_check::Args {
        chrome_bin: path(&parsed, "--chrome-bin"),
        launcher: path(&parsed, "--launcher"),
        updater: path(&parsed, "--updater"),
        work: path(&parsed, "--work"),
        through_proxy: parsed.flag("--through-proxy"),
        manifest_key: parsed.get("--manifest-key").map(PathBuf::from),
        modes: about_updater_states_check::Modes {
            only: parsed.flag("--modes"),
            schedule: parsed.flag("--schedule"),
        },
    };
    done(about_updater_states_check::main(
        &a,
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

fn thoron_setup(argv: &[String]) -> ExitCode {
    let name = "thoron-setup-check";
    let opts = [
        Opt::new("--setup", Kind::Text)
            .required()
            .help("thoron_setup_for_tests.exe"),
        Opt::new("--stand-in", Kind::Text)
            .required()
            .help("a program that ends by itself"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; `thoron-setup` is made in it"),
        Opt::new("--shipped", Kind::Text).help("the ThoronSetup.exe that ships"),
    ];
    let parsed = match parse(&format!("{PROGRAM} {name}"), texts::THORON_SETUP_DOC, &opts, argv) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let shipped = parsed.get("--shipped").map(PathBuf::from);
    // the stand-in that ends with 0 is a program of this package: cargo puts it beside this one
    let installs = std::env::current_exe()
        .map(|exe| exe.with_file_name(format!("thoron-installer-stand-in{}", std::env::consts::EXE_SUFFIX)))
        .unwrap_or_default();
    done(thoron_setup_check::main(
        &path(&parsed, "--setup"),
        &path(&parsed, "--stand-in"),
        &installs,
        &path(&parsed, "--work"),
        shipped.as_deref(),
        &mut io::stdout(),
        &mut io::stderr(),
    ))
}

/// `Path(text)`: an empty text is the current folder.
fn python_path(text: &str) -> PathBuf {
    if text.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(text)
    }
}

fn update_fuzz(argv: &[String]) -> ExitCode {
    let name = "update-fuzz";
    let prog = format!("{PROGRAM} {name}");
    let seeds = vec![Opt::new("--out", Kind::Text).required()];
    let run = vec![
        Opt::new("--fuzzer", Kind::Text).required(),
        Opt::new("--corpus", Kind::Text).required(),
        Opt::new("--dict", Kind::Text),
        Opt::new("--seconds", Kind::Int),
        Opt::new("--artifacts", Kind::Text).required(),
        Opt::new("--log", Kind::Text),
        Opt::new("--md", Kind::Text),
    ];
    // argparse's subparsers (dest="command", required=True), without a help line for either
    let parser = Parser::new(prog.as_str(), texts::UPDATE_FUZZ_DOC, Vec::new()).commands(
        Some("command"),
        true,
        vec![
            Command::new(&prog, "seeds", "", seeds),
            Command::new(&prog, "run", "", run),
        ],
    );
    let parsed = match parser.parse(argv) {
        Ok(parsed) => parsed,
        Err(stop) => {
            let code = stop.print();
            return ExitCode::from(u8::try_from(code).unwrap_or(2));
        }
    };
    if parsed.get("command") == Some("seeds") {
        return done(update_fuzz::main_seeds(
            &python_path(parsed.get("--out").unwrap_or_default()),
            &mut io::stdout(),
            &mut io::stderr(),
        ));
    }
    let optional = |name: &str| parsed.get(name).map(python_path);
    let a = update_fuzz::RunArgs {
        fuzzer: python_path(parsed.get("--fuzzer").unwrap_or_default()),
        corpus: python_path(parsed.get("--corpus").unwrap_or_default()),
        dictionary: optional("--dict"),
        seconds: parsed.int("--seconds").unwrap_or(3600),
        artifacts: python_path(parsed.get("--artifacts").unwrap_or_default()),
        log: optional("--log"),
        md: optional("--md"),
    };
    done(update_fuzz::main_run(&a, &mut io::stdout(), &mut io::stderr()))
}

fn main() -> ExitCode {
    // children get only the standard handles named for them, as from Python's subprocess
    thoron_common::python::keep_std_handles_from_children();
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
    let rest = &argv[1..];
    match COMMANDS.iter().find(|(n, _, _)| *n == name) {
        Some((name, text, Some(run))) => mail(name, text, *run, rest),
        Some((name, _, None)) => match *name {
            "mail-portable-bind-check" => mail_portable_bind(rest),
            "about-updater-check" => about_updater(rest),
            "about-updater-states-check" => about_updater_states(rest),
            "thoron-setup-check" => thoron_setup(rest),
            _ => update_fuzz(rest),
        },
        None => {
            eprintln!("{PROGRAM}: unknown command {command}\n\n{}", usage());
            ExitCode::from(2)
        }
    }
}
