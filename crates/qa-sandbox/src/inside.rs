// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-sandbox-inside: what Thoron's Sandbox checks run inside Windows Sandbox, where the Python checks ran
//! Python. The checks copy it in (with the other programs they run there) and their PowerShell starts it with a
//! command: `serve-pages` (the named test pages), `guide-run` (Chrome's passwords guide followed), and the
//! helpers of the native messaging and updater checks. The Chrome passwords check has no PowerShell: the Sandbox
//! starts `guide-logon` at logon, and `guide-run` presses the guide's buttons with `guide-click` and `guide-setpw`.

use std::process::ExitCode;

fn usage(commands: &[thoron_qa_sandbox::shared::Inside]) -> String {
    let names: Vec<&str> = commands.iter().map(|(name, _)| *name).collect();
    format!(
        "usage: {} <command> [arguments]\n\nWhat Thoron's Sandbox checks run inside Windows Sandbox. Commands: {}",
        thoron_qa_sandbox::shared::INSIDE_PROGRAM,
        names.join(", ")
    )
}

fn main() -> ExitCode {
    // children get only the standard handles named for them, as from Python's subprocess
    thoron_common::python::keep_std_handles_from_children();
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    // ROADMAP P3.30: in the place of a Thoron's own Setup, it is that Setup's stand-in
    use thoron_qa_sandbox::sandbox_thoron_setup_check::{stand_in, STAND_IN};
    let name = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_os_string()));
    if name.is_some_and(|n| n.eq_ignore_ascii_case(STAND_IN)) {
        let system = thoron_qa_sandbox::logon::Real::default();
        return ExitCode::from(stand_in(&system, &argv, &mut std::io::stdout()));
    }
    let commands = thoron_qa_sandbox::inside_commands();
    let Some(command) = argv.first() else {
        eprintln!("{}", usage(&commands));
        return ExitCode::from(2);
    };
    if command == "-h" || command == "--help" {
        println!("{}", usage(&commands));
        return ExitCode::SUCCESS;
    }
    match commands.iter().find(|(name, _)| name == command) {
        Some((_, run)) => ExitCode::from(run(&argv[1..])),
        None => {
            eprintln!("unknown command {command}\n\n{}", usage(&commands));
            ExitCode::from(2)
        }
    }
}
