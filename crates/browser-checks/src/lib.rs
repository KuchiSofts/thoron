// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Checks of a built browser: the smoke test (`smoke`, from tools/build/smoke.py) and the Manifest V2 ad-blocking
//! check (`mv2-check`, from tools/build/mv2_check.py), with the Python tools' arguments, output and exit codes.
//! What Python would have stopped with (an exception the tool did not catch) ends the program with the last line
//! of its traceback on stderr and exit status 1.

pub mod args;
pub mod html;
pub mod http;
pub mod mv2_check;
pub mod smoke;
pub mod system;
mod tables;
pub mod value;

use args::{Kind, Opt, Outcome, Parser};
use mv2_check::Mode;
use std::ffi::OsString;
use std::path::PathBuf;
use value::Int;

/// What Python would have stopped with: an exception nobody caught. The text is the last line of its traceback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uncaught(pub String);

pub const PROGRAM: &str = "thoron-browser-checks";

const HELP: Opt = Opt {
    strings: &["-h", "--help"],
    dest: "help",
    kind: Kind::Help,
    required: false,
    help: Some("show this help message and exit"),
};

/// The smoke test's command line (smoke.py's argparse).
pub const SMOKE: Parser = Parser {
    prog: "thoron-browser-checks smoke",
    description: smoke::DOC,
    opts: &[
        HELP,
        Opt {
            strings: &["--browser"],
            dest: "browser",
            kind: Kind::Path,
            required: true,
            help: None,
        },
        Opt {
            strings: &["--work"],
            dest: "work",
            kind: Kind::Path,
            required: true,
            help: None,
        },
        Opt {
            strings: &["--jxl-sample"],
            dest: "jxl_sample",
            kind: Kind::Path,
            required: false,
            help: None,
        },
        Opt {
            strings: &["--timeout"],
            dest: "timeout",
            kind: Kind::Int(90),
            required: false,
            help: None,
        },
    ],
};

/// The Manifest V2 check's command line (mv2_check.py's argparse).
pub const MV2_CHECK: Parser = Parser {
    prog: "thoron-browser-checks mv2-check",
    description: mv2_check::DOC,
    opts: &[
        HELP,
        Opt {
            strings: &["--browser"],
            dest: "browser",
            kind: Kind::Path,
            required: true,
            help: None,
        },
        Opt {
            strings: &["--extension"],
            dest: "extension",
            kind: Kind::Path,
            required: false,
            help: Some("unpacked extension folder (not with --bundled)"),
        },
        Opt {
            strings: &["--native"],
            dest: "native",
            kind: Kind::Flag,
            required: false,
            help: Some("test Thoron's native ad-blocking engine (no extension) instead of --extension"),
        },
        Opt {
            strings: &["--bundled"],
            dest: "bundled",
            kind: Kind::Flag,
            required: false,
            help: Some("test the browser's own built-in uBlock Origin instead of --extension"),
        },
        Opt {
            strings: &["--work"],
            dest: "work",
            kind: Kind::Path,
            required: true,
            help: None,
        },
        Opt {
            strings: &["--timeout"],
            dest: "timeout",
            kind: Kind::Int(120),
            required: false,
            help: None,
        },
        Opt {
            strings: &["--headed"],
            dest: "headed",
            kind: Kind::Flag,
            required: false,
            help: Some("a real window (off-screen) instead of headless: needed for cosmetic filtering"),
        },
        Opt {
            strings: &["--visible"],
            dest: "visible",
            kind: Kind::Flag,
            required: false,
            help: Some("a normal window on the screen (for a minute or two), as a person sees it"),
        },
    ],
};

const USAGE: &str = "usage: thoron-browser-checks [-h] {smoke,mv2-check} ...\n";

const TOP_HELP: &str = "\
usage: thoron-browser-checks [-h] {smoke,mv2-check} ...

Checks of a built browser.

positional arguments:
  {smoke,mv2-check}
    smoke            smoke-test a freshly built browser (fresh profile, sandbox on, local page)
    mv2-check        the Manifest V2 ad-blocking check

options:
  -h, --help         show this help message and exit

thoron-browser-checks <command> --help shows a command's own arguments.
";

/// A check to run, with its arguments.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Smoke {
        browser: PathBuf,
        work: PathBuf,
        timeout: Int,
        jxl_sample: Option<PathBuf>,
    },
    Mv2Check {
        browser: PathBuf,
        /// As given (`Path(value)`); it is resolved when the check runs.
        extension: Option<PathBuf>,
        work: PathBuf,
        timeout: Int,
        mode: Mode,
    },
}

/// What a command line comes to: a check to run, or what to print and the exit status.
#[derive(Clone, Debug, PartialEq)]
pub enum Parse {
    Run(Command),
    Done { code: u8, stdout: String, stderr: String },
}

fn done(code: u8, stdout: String, stderr: String) -> Parse {
    Parse::Done { code, stdout, stderr }
}

fn finished(outcome: Outcome, then: impl FnOnce(args::Parsed) -> Parse) -> Parse {
    match outcome {
        Outcome::Help(text) => done(0, text, String::new()),
        Outcome::Error(text) => done(2, String::new(), text),
        Outcome::Parsed(parsed) => then(parsed),
    }
}

/// The command line (the program's own name left out), formatted for a terminal `columns` wide.
pub fn parse(args: &[OsString], columns: i64) -> Parse {
    let Some(first) = args.first() else {
        let error = format!("{USAGE}{PROGRAM}: error: the following arguments are required: command\n");
        return done(2, String::new(), error);
    };
    let rest = &args[1..];
    match first.to_string_lossy().as_ref() {
        "-h" | "--help" => done(0, TOP_HELP.into(), String::new()),
        "smoke" => finished(SMOKE.parse(rest, columns), |parsed| {
            Parse::Run(Command::Smoke {
                browser: parsed.path("browser").unwrap_or_default(),
                work: parsed.path("work").unwrap_or_default(),
                timeout: parsed.int("timeout").unwrap_or_else(|| Int::from(90i64)),
                jxl_sample: parsed.path("jxl_sample"),
            })
        }),
        "mv2-check" => finished(MV2_CHECK.parse(rest, columns), |parsed| {
            let given = [
                parsed.path("extension").is_some(),
                parsed.flag("bundled"),
                parsed.flag("native"),
            ];
            if given.iter().filter(|given| **given).count() != 1 {
                let message = "give exactly one of --extension, --bundled and --native";
                return done(2, String::new(), MV2_CHECK.error(message, columns));
            }
            Parse::Run(Command::Mv2Check {
                browser: parsed.path("browser").unwrap_or_default(),
                extension: parsed.path("extension"),
                work: parsed.path("work").unwrap_or_default(),
                timeout: parsed.int("timeout").unwrap_or_else(|| Int::from(120i64)),
                mode: Mode {
                    headed: parsed.flag("headed"),
                    bundled: parsed.flag("bundled"),
                    native: parsed.flag("native"),
                    visible: parsed.flag("visible"),
                },
            })
        }),
        _ => {
            let choice = system::os_to_py(first).repr();
            let error =
                format!("{USAGE}{PROGRAM}: error: argument command: invalid choice: {choice} (choose from 'smoke', 'mv2-check')\n");
            done(2, String::new(), error)
        }
    }
}

/// How the program ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(u8),
    /// Ctrl+C: as Python ends after KeyboardInterrupt.
    Interrupted,
}

/// Runs a check, its report written through `out`; what Python would have stopped with goes to `err`.
pub fn execute(command: &Command, out: &mut dyn FnMut(&str), err: &mut dyn FnMut(&str)) -> Exit {
    let ran = match command {
        Command::Smoke {
            browser,
            work,
            timeout,
            jxl_sample,
        } => smoke::main(browser, work, timeout, jxl_sample.as_deref(), out),
        Command::Mv2Check {
            browser,
            extension,
            work,
            timeout,
            mode,
        } => {
            let extension = extension.as_deref().map(thoron_common::paths::resolve);
            mv2_check::main(browser, extension.as_deref(), work, timeout, *mode, out)
        }
    };
    match ran {
        Ok(code) => Exit::Code(code),
        Err(Uncaught(text)) => {
            err(&format!("{text}\n"));
            if text == "KeyboardInterrupt" {
                Exit::Interrupted
            } else {
                Exit::Code(1)
            }
        }
    }
}

#[cfg(test)]
mod tests;
