// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-exe-rename: a Thoron install made before the program rename moved over, with a backup and an undo.

use std::io::{self, Write};
use std::process::ExitCode;

const USAGE: &str = "\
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

Options: --thoron <folder> (Thoron's program folder, %LOCALAPPDATA%\\Thoron\\Application by default),
--thorium <folder> (Thorium's, %LOCALAPPDATA%\\Thorium\\Application by default), --backup-dir <folder>.";

const ACTIONS: [&str; 3] = ["plan", "apply", "restore"];

fn usage_error(text: &str) -> u8 {
    eprintln!("thoron-exe-rename: {text}\n\n{USAGE}");
    2
}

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
        Ok(Some(usage)) => usage_error(usage),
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
    let mut action: Option<String> = None;
    let (mut thoron, mut thorium, mut backup) = (None, None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let text = arg.to_string_lossy().into_owned();
        if text == "-h" || text == "--help" {
            say(USAGE);
            return ExitCode::SUCCESS;
        }
        if !text.starts_with('-') {
            if action.is_some() {
                return ExitCode::from(usage_error(&format!("unrecognized arguments: {text}")));
            }
            if !ACTIONS.contains(&text.as_str()) {
                return ExitCode::from(usage_error(&format!(
                    "argument action: invalid choice: {} (choose from 'plan', 'apply', 'restore')",
                    thoron_common::python::repr(&text)
                )));
            }
            action = Some(text);
            continue;
        }
        let (name, inline) = match text.split_once('=') {
            Some((name, value)) => (name.to_string(), Some(value.to_string())),
            None => (text.clone(), None),
        };
        let slot = match name.as_str() {
            "--thoron" => &mut thoron,
            "--thorium" => &mut thorium,
            "--backup-dir" => &mut backup,
            _ => return ExitCode::from(usage_error(&format!("unknown argument {text}"))),
        };
        let value = match inline {
            Some(value) => value,
            None => match args.next() {
                Some(value) => value.to_string_lossy().into_owned(),
                None => return ExitCode::from(usage_error(&format!("{name} needs a folder"))),
            },
        };
        *slot = Some(value);
    }
    let Some(action) = action else {
        return ExitCode::from(usage_error("the following arguments are required: action"));
    };
    // an undo record nested deep is read and dropped recursively: room for that
    let worker = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(&action, thoron, thorium, backup));
    match worker.map(|worker| worker.join()) {
        Ok(Ok(code)) => ExitCode::from(code),
        _ => ExitCode::from(1),
    }
}
