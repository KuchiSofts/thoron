// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-exe-rename: a Thoron install made before the program rename moved over, with a backup and an undo.

#[cfg(windows)]
use std::io::{self, Write};
use std::process::ExitCode;

use thoron_common::pyargs::{Opt, Parser};

/// The help's description: the Python tool's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Move a Thoron install made before the program file rename (thorium.exe -> thoron.exe) over (ROADMAP P2.20).

Run it once, after installing a build that has `thoron.exe`, with Thoron closed. It:
- retargets shortcuts (desktop, Start menu, taskbar pins) from `<Thoron>\\Application\\thorium.exe` to
  `thoron.exe`, keeping their arguments (for example a profile);
- rewrites per-user registry values that still name the old file (ProgIDs, Open-with, uninstall entry);
- gives the `App Paths\\thorium.exe` entry back to Thorium, which an earlier Thoron install took over
  (or removes it when Thorium is not installed);
- moves the leftover Thorium-named files out of Thoron's folder (`thorium.exe`, `thor_ver`, icons).
It never reads or changes `User Data`, Thorium's folder, or any Thorium registry entry other than
restoring `App Paths\\thorium.exe` to Thorium's own path. Every changed value, shortcut and file is
saved first in a new backup folder, and `restore` puts everything back.

    thoron-exe-rename plan
    thoron-exe-rename apply --backup-dir C:\\Users\\<you>\\ThoriumBackups\\<stamp>_exe-rename
    thoron-exe-rename restore --backup-dir <same folder>
";

/// The command line as the Python tool's argparse read it (its defaults are made from %LOCALAPPDATA% after).
pub fn parser() -> Parser {
    Parser::new(
        "thoron-exe-rename",
        DESCRIPTION,
        vec![
            Opt::positional("action").choices(&["plan", "apply", "restore"]),
            Opt::value("--thoron"),
            Opt::value("--thorium"),
            Opt::value("--backup-dir"),
        ],
    )
}

#[cfg(windows)]
fn say(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

#[cfg(windows)]
fn run(action: &str, thoron: Option<String>, thorium: Option<String>, backup: Option<String>) -> u8 {
    use std::path::PathBuf;
    use thoron_exe_rename::{apply, paths, plan, restore, summary, windows::WindowsBackend, Failure};

    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let folder = |given: Option<String>, browser: &str| {
        let text = given.unwrap_or_else(|| paths::join(&paths::join(&local, browser), "Application"));
        PathBuf::from(paths::pure_path(&text))
    };
    let (thoron, thorium) = (folder(thoron, "Thoron"), folder(thorium, "Thorium"));
    let backup = backup.map(|text| PathBuf::from(paths::pure_path(&text)));
    let mut backend = WindowsBackend::new();
    let result = (|| -> Result<Option<&str>, Failure> {
        if action == "restore" {
            let Some(backup) = &backup else {
                return Ok(Some("restore needs --backup-dir"));
            };
            restore(backup, &mut backend)?;
            say(&format!("restored from {}", backup.display()));
            return Ok(None);
        }
        let dirs = backend.default_shortcut_dirs()?;
        let the_plan = plan(&thoron, &thorium, &mut backend, &dirs)?;
        say(&summary(&the_plan));
        if action == "apply" {
            let Some(backup) = &backup else {
                return Ok(Some("apply needs --backup-dir"));
            };
            apply(&the_plan, &mut backend, backup)?;
            say(&format!("done; backup and undo record in {}", backup.display()));
        }
        Ok(None)
    })();
    match result {
        Ok(None) => 0,
        Ok(Some(error)) => {
            // parser.error(...): the usage and the words on stderr, exit status 2
            let _ = io::stdout().flush();
            eprint!("{}", parser().error(error));
            2
        }
        Err(Failure::Refused(text)) => {
            say(&format!("refused, nothing changed: {text}"));
            1
        }
        Err(Failure::Failed(text)) => {
            eprintln!("thoron-exe-rename: {text}");
            1
        }
    }
}

#[cfg(not(windows))]
fn run(_action: &str, _thoron: Option<String>, _thorium: Option<String>, _backup: Option<String>) -> u8 {
    eprintln!("thoron-exe-rename: this program moves a Windows install over; it runs on Windows only");
    1
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let a = match parser().parse(&args) {
        Ok(a) => a,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    let action = a.get("action").unwrap_or_default().to_string();
    let given = |name: &str| a.get(name).map(str::to_string);
    let (thoron, thorium, backup) = (given("--thoron"), given("--thorium"), given("--backup-dir"));
    // an undo record nested deep is read and dropped recursively: room for that
    let worker = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(&action, thoron, thorium, backup));
    match worker.map(|worker| worker.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        _ => ExitCode::from(1),
    }
}
