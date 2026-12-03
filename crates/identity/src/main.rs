// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-identity: Thoron's identity on a Chromium tree. The command line reads its arguments as the Python
//! tool's argparse did (abbreviations, `--opt=value`, the same errors and exit code 2).

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::python::repr;
use thoron_identity::{apply, py_path, Failure, Options};

const USAGE: &str = "\
usage: thoron-identity [-h] --src SRC [--repo REPO] [--dry-run]
                       [--without-linux-installer]
";

const HELP: &str = "\
usage: thoron-identity [-h] --src SRC [--repo REPO] [--dry-run]
                       [--without-linux-installer]

Apply Thoron's identity (Windows and Linux) to a Chromium tree that already has the upstream Thorium overlay
and patch series (ROADMAP P2.3).

It changes what makes the browser a separate product, so it installs and runs side by side with
Thorium and keeps its own profile:
  - the product name in the UI strings and their translations (only the name: URLs, paths,
    identifiers and lowercase `thorium` stay untouched), and where a person reads it outside the string
    files: the installer's dialogs, internal pages, the first start, the address bar (ROADMAP B.3);
  - `chromium_install_modes.h`: install and profile folder name (`%LOCALAPPDATA%\\Thoron`), app GUID,
    app ID, ProgIDs, URL scheme, Active Setup GUID, COM class IDs (notifications, elevation,
    tracing), the sandbox AppContainer SID prefix, and the list of old IDs the installer cleans up;
  - `BRANDING` (name, company, copyright with the original credits kept);
  - the icons, from `branding/thoron/`;
  - the Windows program file `thoron.exe` (P2.20) and, on Linux, the `thoron` program, the
    `thoron-browser` package, desktop file and the profile folder `~/.config/thoron` (P2.4, P2.21).
  - the COM interface IDs a system-level install registers (`IElevator2Chromium` and
    `ISystemTraceSessionChromium`, ROADMAP P2.19): a placeholder in the IDL and MIDL's `dynamic_guids` in
    the `midl()` target put Thoron's own IDs into the build, so the checked-in MIDL output stays as it is.

Every edit is anchored: a missing anchor stops the tool before any file is written. Running it again
is a no-op.
    thoron-identity --src <Chromium src> [--dry-run]

options:
  -h, --help            show this help message and exit
  --src SRC             Chromium src with the Thorium overlay applied
  --repo REPO           Thoron's repository, for the icons in branding/thoron/
                        (default: the repository of the current directory)
  --dry-run
  --without-linux-installer
                        leave chrome/installer/linux as Chromium has it: for a
                        tree whose Linux installer patch is deferred (ROADMAP
                        P2.28); such a tree builds no Linux package
";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Help,
    Src,
    Repo,
    DryRun,
    Without,
}

/// The option strings, in the order argparse knows them.
const OPTIONS: [(&str, Act); 6] = [
    ("-h", Act::Help),
    ("--help", Act::Help),
    ("--src", Act::Src),
    ("--repo", Act::Repo),
    ("--dry-run", Act::DryRun),
    ("--without-linux-installer", Act::Without),
];

impl Act {
    fn name(self) -> &'static str {
        match self {
            Act::Help => "-h/--help",
            Act::Src => "--src",
            Act::Repo => "--repo",
            Act::DryRun => "--dry-run",
            Act::Without => "--without-linux-installer",
        }
    }

    fn takes_value(self) -> bool {
        matches!(self, Act::Src | Act::Repo)
    }
}

fn exact(option: &str) -> Option<Act> {
    OPTIONS.iter().find(|(name, _)| *name == option).map(|(_, act)| *act)
}

/// One reading of an option string: its action (None: an option no one knows), the option, the separator before
/// an explicit argument and that argument.
struct Reading {
    act: Option<Act>,
    option: String,
    sep: Option<String>,
    explicit: Option<String>,
}

fn reading(act: Option<Act>, option: &str, sep: Option<&str>, explicit: Option<&str>) -> Reading {
    Reading {
        act,
        option: option.to_string(),
        sep: sep.map(str::to_string),
        explicit: explicit.map(str::to_string),
    }
}

/// argparse's `_get_option_tuples`: the options `arg` may abbreviate.
fn option_tuples(arg: &str) -> Vec<Reading> {
    let (prefix, sep, explicit) = match arg.split_once('=') {
        Some((prefix, explicit)) => (prefix, Some("="), Some(explicit)),
        None => (arg, None, None),
    };
    let mut out = Vec::new();
    if arg.chars().nth(1) == Some('-') {
        for (option, act) in OPTIONS {
            if option.starts_with(prefix) {
                out.push(reading(Some(act), option, sep, explicit));
            }
        }
    } else {
        let short: String = arg.chars().take(2).collect();
        let short_explicit: String = arg.chars().skip(2).collect();
        for (option, act) in OPTIONS {
            if option == short {
                out.push(reading(Some(act), option, Some(""), Some(&short_explicit)));
            } else if option.starts_with(prefix) {
                out.push(reading(Some(act), option, sep, explicit));
            }
        }
    }
    out
}

/// argparse's `_parse_optional`: None for an argument, else the readings of an option.
fn parse_optional(arg: &str) -> Option<Vec<Reading>> {
    static NEGATIVE_NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^-(?:\d+|\d*\.\d+)\n?\z").unwrap());
    if !arg.starts_with('-') {
        return None;
    }
    if let Some(act) = exact(arg) {
        return Some(vec![reading(Some(act), arg, None, None)]);
    }
    if arg == "-" {
        return None;
    }
    if let Some((option, explicit)) = arg.split_once('=') {
        if let Some(act) = exact(option) {
            return Some(vec![reading(Some(act), option, Some("="), Some(explicit))]);
        }
    }
    let tuples = option_tuples(arg);
    if !tuples.is_empty() {
        return Some(tuples);
    }
    if NEGATIVE_NUMBER.is_match(arg) || arg.contains(' ') {
        return None;
    }
    Some(vec![reading(None, arg, None, None)])
}

#[derive(Debug, PartialEq, Eq)]
enum Parsed {
    Help,
    Run {
        src: String,
        repo: Option<String>,
        dry_run: bool,
        without_linux_installer: bool,
    },
}

/// The arguments as argparse reads them (Python 3.12), or its error message.
fn parse(args: &[String]) -> Result<Parsed, String> {
    // 'A' an argument, 'O' an option, '-' the "--" after which all are arguments
    let mut pattern = Vec::new();
    let mut readings: Vec<Option<Vec<Reading>>> = Vec::new();
    let mut dashes = false;
    for arg in args {
        let found = if dashes {
            None
        } else if arg == "--" {
            dashes = true;
            pattern.push('-');
            readings.push(None);
            continue;
        } else {
            parse_optional(arg)
        };
        pattern.push(if found.is_some() { 'O' } else { 'A' });
        readings.push(found);
    }
    let (mut src, mut repo, mut dry_run, mut without) = (None, None, false, false);
    let mut extras: Vec<String> = Vec::new();
    let last_option = pattern.iter().rposition(|&p| p == 'O');
    let mut i = 0;
    while last_option.is_some_and(|last| i <= last) {
        let Some(found) = readings[i].take() else {
            extras.push(args[i].clone());
            i += 1;
            continue;
        };
        if found.len() > 1 {
            let options: Vec<&str> = found.iter().map(|r| r.option.as_str()).collect();
            return Err(format!(
                "ambiguous option: {} could match {}",
                args[i],
                options.join(", ")
            ));
        }
        let Reading {
            mut act,
            mut option,
            mut sep,
            mut explicit,
        } = found.into_iter().next().unwrap();
        let mut taken: Vec<(Act, Option<String>)> = Vec::new();
        let stop;
        loop {
            let Some(a) = act else {
                extras.push(args[i].clone());
                stop = i + 1;
                break;
            };
            if let Some(arg) = explicit.clone() {
                let ignored = || format!("argument {}: ignored explicit argument {}", a.name(), repr(&arg));
                if !a.takes_value() && option.chars().nth(1) != Some('-') && !arg.is_empty() {
                    // -xyz is -x -y -z when -x takes no argument
                    if sep.as_deref().is_some_and(|s| !s.is_empty()) || arg.starts_with('-') {
                        return Err(ignored());
                    }
                    taken.push((a, None));
                    let first = arg.chars().next().unwrap();
                    let next = format!("-{first}");
                    let Some(next_act) = exact(&next) else {
                        extras.push(format!("-{arg}"));
                        stop = i + 1;
                        break;
                    };
                    act = Some(next_act);
                    option = next;
                    let rest = &arg[first.len_utf8()..];
                    (sep, explicit) = if rest.is_empty() {
                        (None, None)
                    } else if let Some(rest) = rest.strip_prefix('=') {
                        (Some("=".to_string()), Some(rest.to_string()))
                    } else {
                        (Some(String::new()), Some(rest.to_string()))
                    };
                } else if a.takes_value() {
                    taken.push((a, Some(arg)));
                    stop = i + 1;
                    break;
                } else {
                    return Err(ignored());
                }
            } else if a.takes_value() {
                if pattern.get(i + 1) != Some(&'A') {
                    return Err(format!("argument {}: expected one argument", a.name()));
                }
                taken.push((a, Some(args[i + 1].clone())));
                stop = i + 2;
                break;
            } else {
                taken.push((a, None));
                stop = i + 1;
                break;
            }
        }
        for (a, value) in taken {
            match a {
                Act::Help => return Ok(Parsed::Help),
                Act::Src => src = value,
                Act::Repo => repo = value,
                Act::DryRun => dry_run = true,
                Act::Without => without = true,
            }
        }
        i = stop;
    }
    extras.extend(args[i.min(args.len())..].iter().cloned());
    let Some(src) = src else {
        return Err("the following arguments are required: --src".to_string());
    };
    if !extras.is_empty() {
        return Err(format!("unrecognized arguments: {}", extras.join(" ")));
    }
    Ok(Parsed::Run {
        src,
        repo,
        dry_run,
        without_linux_installer: without,
    })
}

/// Without --repo: the repository of the current directory, or the current directory.
fn default_repo() -> PathBuf {
    Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|top| top.trim_end_matches(['\r', '\n']).to_string())
        .filter(|top| !top.is_empty())
        .map(|top| py_path(&top))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn say(text: &str) {
    let mut out = io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let (src, repo, dry_run, without_linux_installer) = match parse(&args) {
        Ok(Parsed::Help) => {
            say(HELP);
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Run {
            src,
            repo,
            dry_run,
            without_linux_installer,
        }) => (src, repo, dry_run, without_linux_installer),
        Err(message) => {
            eprintln!("{USAGE}thoron-identity: error: {message}");
            return ExitCode::from(2);
        }
    };
    let src = py_path(&src);
    let repo = repo.map(|repo| py_path(&repo)).unwrap_or_else(default_repo);
    let opts = Options {
        dry_run,
        without_linux_installer,
        ..Options::default()
    };
    match apply(&src, &repo, &opts) {
        Ok(summary) => {
            say(&format!("{}\n", summary.to_json()));
            ExitCode::SUCCESS
        }
        Err(Failure::Identity(e)) => {
            say(&format!("{e}\n"));
            ExitCode::from(1)
        }
        Err(Failure::Crash(line)) => {
            eprintln!("{line}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Parsed, String> {
        parse(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    fn runs(src: &str, dry_run: bool) -> Result<Parsed, String> {
        Ok(Parsed::Run {
            src: src.to_string(),
            repo: None,
            dry_run,
            without_linux_installer: false,
        })
    }

    // The messages Python 3.12's argparse gives for the Python tool's arguments.
    #[test]
    fn arguments_as_argparse_reads_them() {
        assert_eq!(run(&[]), Err("the following arguments are required: --src".into()));
        assert_eq!(run(&["--src"]), Err("argument --src: expected one argument".into()));
        assert_eq!(run(&["--src", "a", "b"]), Err("unrecognized arguments: b".into()));
        assert_eq!(
            run(&["--bogus"]),
            Err("the following arguments are required: --src".into())
        );
        assert_eq!(
            run(&["--src", "a", "--bogus"]),
            Err("unrecognized arguments: --bogus".into())
        );
        assert_eq!(
            run(&["--src", "a", "-x", "y"]),
            Err("unrecognized arguments: -x y".into())
        );
        assert_eq!(
            run(&["--src", "a", "--dry-run=1"]),
            Err("argument --dry-run: ignored explicit argument '1'".into())
        );
        assert_eq!(run(&["--d"]), Err("the following arguments are required: --src".into()));
        assert_eq!(
            run(&["--sr", "x", "--re"]),
            Err("argument --repo: expected one argument".into())
        );
        assert_eq!(
            run(&["--src", "a", "--src"]),
            Err("argument --src: expected one argument".into())
        );
        assert_eq!(run(&["-x"]), Err("the following arguments are required: --src".into()));
        assert_eq!(
            run(&["--src=a", "--wi=3"]),
            Err("argument --without-linux-installer: ignored explicit argument '3'".into())
        );
        assert_eq!(
            run(&["--src", "-x"]),
            Err("argument --src: expected one argument".into())
        );
        assert_eq!(
            run(&["--src", "-1", "--repo"]),
            Err("argument --repo: expected one argument".into())
        );
        assert_eq!(
            run(&["--src", "a", "--", "b"]),
            Err("unrecognized arguments: -- b".into())
        );
        assert_eq!(
            run(&["-src", "x"]),
            Err("the following arguments are required: --src".into())
        );
        assert_eq!(run(&["--src", "a", "-hx"]), Ok(Parsed::Help));
        assert_eq!(
            run(&["--src", "a", "--he=1"]),
            Err("argument -h/--help: ignored explicit argument '1'".into())
        );
        assert_eq!(run(&["--"]), Err("the following arguments are required: --src".into()));
        assert_eq!(
            run(&["--src", "a", "--sr=b", "--repo=", "x"]),
            Err("unrecognized arguments: x".into())
        );
        assert_eq!(run(&["--src", "a", "---x"]), Err("unrecognized arguments: ---x".into()));
        assert_eq!(run(&["--src", "a", "-"]), Err("unrecognized arguments: -".into()));
        assert_eq!(
            run(&["--src", "a", "--=x"]),
            Err(
                "ambiguous option: --=x could match --help, --src, --repo, --dry-run, --without-linux-installer".into()
            )
        );
        assert_eq!(run(&["--src", "a", "--src=", "-h"]), Ok(Parsed::Help));
        assert_eq!(run(&["--src", "a", "--dry-run", "--dry-run"]), runs("a", true));
        assert_eq!(
            run(&["--src", "a", "--without"]).map(|p| p != runs("a", false).unwrap()),
            Ok(true)
        );
        assert_eq!(run(&["--sr=-1", "--dry"]), runs("-1", true));
        assert_eq!(
            run(&["--src=x", "--repo", "r", "--without-linux-installer"]),
            Ok(Parsed::Run {
                src: "x".into(),
                repo: Some("r".into()),
                dry_run: false,
                without_linux_installer: true
            })
        );
        assert_eq!(
            run(&["--src", "a", "-h=x"]),
            Err("argument -h/--help: ignored explicit argument 'x'".into())
        );
    }
}
