// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's checks of the portable copy and of a profile's way through an update, ported 1:1 from tools/qa (QA
//! group 7 of the Rust port): each check is a module with the Python check's functions, and a command of the
//! program `thoron-qa-portable`, which takes the Python check's arguments and prints what it printed.
//!
//! - [`portable_check`]: the Windows portable package, started for real and offline, in hard folders;
//! - [`portable_drive_events`]: a portable copy on a drive that is write-protected, or pulled out (Sandbox only);
//! - [`portable_launcher_check`]: the launcher and the update of a portable folder;
//! - [`portable_update_check`]: a portable copy updated from its release's package by its own updater;
//! - [`launcher_variants_check`]: which package the launcher starts on which processor;
//! - [`portable_passphrase_check`]: a portable copy locked with a passphrase;
//! - [`passphrase_memory_check`]: is the passphrase left in the browser's memory?;
//! - [`portable_adopt_check`]: an upstream Thorium portable folder taken over;
//! - [`profile_rehearsal`]: a browser update rehearsed on a copy of a profile;
//! - [`session_golden`], [`firefox_session_golden`]: golden session files made by real browsers;
//! - [`session_import_check`]: imported tabs and groups come back in Thoron as they were.

use std::io::Write;
use std::path::PathBuf;

use thoron_qa::args::{self, Opt, Outcome, Parsed};
use thoron_qa::error::Error;

pub mod firefox_session_golden;
pub mod launcher_variants_check;
pub mod passphrase_memory_check;
pub mod portable_adopt_check;
pub mod portable_check;
pub mod portable_drive_events;
pub mod portable_launcher_check;
pub mod portable_passphrase_check;
pub mod portable_update_check;
pub mod profile_rehearsal;
pub mod release;
pub mod scripts;
pub mod session_golden;
pub mod session_import_check;
pub mod texts;
pub mod util;
pub mod winsys;

#[cfg(test)]
mod tests;

/// The checks, as the program's commands: (command, its module's help line).
pub const CHECKS: [(&str, &str); 12] = [
    (
        "portable-check",
        "the Windows portable package, started for real and offline",
    ),
    (
        "portable-drive-events",
        "a portable copy on a write-protected or pulled drive (Windows Sandbox)",
    ),
    (
        "portable-launcher-check",
        "the portable launcher and its update, end to end",
    ),
    (
        "portable-passphrase-check",
        "a portable copy locked with a passphrase, end to end",
    ),
    (
        "passphrase-memory-check",
        "the passphrase is not left in the browser's memory",
    ),
    ("portable-adopt-check", "an upstream Thorium portable folder taken over"),
    (
        "portable-update-check",
        "a portable copy updated from its release's package",
    ),
    (
        "launcher-variants-check",
        "which package the launcher starts on which processor",
    ),
    ("profile-rehearsal", "a browser update rehearsed on a copy of a profile"),
    ("session-golden", "golden session files made by a real Chromium browser"),
    (
        "firefox-session-golden",
        "a golden Firefox session file made by real Firefox",
    ),
    (
        "session-import-check",
        "imported tabs and groups come back in Thoron as they were",
    ),
];

/// The usage of the program, for no command or an unknown one.
pub fn usage() -> String {
    let mut out = String::from(
        "usage: thoron-qa-portable <check> [arguments]\n\nThoron's checks of the portable copy, profiles and \
         sessions (tools/qa), 1:1 with the Python ones:\n",
    );
    for (name, what) in CHECKS {
        out.push_str(&format!("    {name:<27}{what}\n"));
    }
    out.push_str("\nthoron-qa-portable <check> -h shows a check's own help.\n");
    out
}

/// The program: a check by its name (with dashes or underscores), given the rest of the command line.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let Some(check) = argv.first() else {
        let _ = err.write_all(usage().as_bytes());
        return 2;
    };
    let rest = &argv[1..];
    match check.replace('_', "-").as_str() {
        "portable-check" => portable_check::main(rest, out, err),
        "portable-drive-events" => portable_drive_events::main(rest, out, err),
        "portable-launcher-check" => portable_launcher_check::main(rest, out, err),
        "portable-passphrase-check" => portable_passphrase_check::main(rest, out, err),
        "passphrase-memory-check" => passphrase_memory_check::main(rest, out, err),
        "portable-adopt-check" => portable_adopt_check::main(rest, out, err),
        "portable-update-check" => portable_update_check::main(rest, out, err),
        "launcher-variants-check" => launcher_variants_check::main(rest, out, err),
        "profile-rehearsal" => profile_rehearsal::main(rest, out, err),
        "session-golden" => session_golden::main(rest, out, err),
        "firefox-session-golden" => firefox_session_golden::main(rest, out, err),
        "session-import-check" => session_import_check::main(rest, out, err),
        "-h" | "--help" => {
            let _ = out.write_all(usage().as_bytes());
            0
        }
        other => {
            let _ = write!(err, "thoron-qa-portable: unknown check {other}\n\n{}", usage());
            2
        }
    }
}

/// `parser.parse_args(argv)`: the help printed (exit 0), or a mistake (exit 2), as argparse does.
pub fn parse(
    prog: &str,
    description: &str,
    opts: &[Opt],
    argv: &[String],
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Parsed, u8> {
    // a checkout may give the texts Windows line ends
    let description = description.replace("\r\n", "\n");
    match args::parse(prog, &description, opts, argv, None) {
        Outcome::Parsed(parsed) => Ok(parsed),
        Outcome::Help(text) => {
            let _ = out.write_all(text.as_bytes());
            Err(0)
        }
        Outcome::Error(text) => {
            let _ = err.write_all(text.as_bytes());
            Err(2)
        }
    }
}

/// An exception no check catches: its last traceback line (`OSError: ...`), exit status 1.
pub fn crashed(e: &Error, err: &mut dyn Write) -> u8 {
    let _ = writeln!(err, "{}: {e}", e.kind());
    1
}

/// `Path(text).resolve()`.
pub fn resolve(text: &str) -> PathBuf {
    thoron_common::paths::resolve(&PathBuf::from(text))
}
