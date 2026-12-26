// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-linux: Thoron's Linux packages checked on throwaway Ubuntu test machines, one command for each Python
//! check of tools/qa it replaced, with its arguments, its output and its exit codes; and the programs that run
//! inside the machines.

use std::io::{self, Write};
use std::process::ExitCode;

use thoron_qa_linux::{
    about_updater, apparmor, apt_repo, arm64, browser_update, cli, crash_no_upload, dark_mode, http_server, keyring,
    linux_about_updater, netlog, per_user, portable, portable_lock, portable_lock_edges, portable_update,
    settings_import, sse4, widevine,
};

type Run = fn(&[String], &mut dyn Write, &mut dyn Write) -> u8;

/// Each command: its name, what it does, and its program.
const COMMANDS: [(&str, &str, Run); 19] = [
    (
        "linux-about-updater-check",
        "the About page and the updater of a Linux copy (P3.23)",
        linux_about_updater::cli,
    ),
    (
        "linux-apparmor-vm-check",
        "the sandbox under AppArmor on Ubuntu's own kernel (S.5, D.2)",
        apparmor::cli,
    ),
    (
        "linux-apt-repo-check",
        "the signed APT repository with apt (P2.10)",
        apt_repo::cli,
    ),
    (
        "linux-arm64-smoke-check",
        "the ARM64 package run under emulation (P2b.3)",
        arm64::cli,
    ),
    (
        "linux-browser-update-check",
        "a Linux copy updated by its own updater (P3.23)",
        browser_update::cli,
    ),
    (
        "linux-dark-mode-check",
        "the desktop's light and dark style (P2.22)",
        dark_mode::cli,
    ),
    (
        "linux-keyring-check",
        "saved passwords with GNOME's keyring or KWallet (P3.16, P5.8)",
        keyring::cli,
    ),
    (
        "linux-per-user-install-check",
        "installed for one user, with its update timer (P3.10)",
        per_user::cli,
    ),
    (
        "linux-portable-check",
        "the portable package on a clean Ubuntu (P2.9, P3.12)",
        portable::cli,
    ),
    (
        "linux-portable-lock-check",
        "a portable copy locked with a passphrase (P4.9)",
        portable_lock::cli,
    ),
    (
        "linux-portable-lock-edges-check",
        "a locked copy cut short, on links, with values its key does not open (P4.9)",
        portable_lock_edges::cli,
    ),
    (
        "linux-portable-update",
        "the update of a portable copy, inside a machine (P3.12)",
        portable_update::cli,
    ),
    (
        "linux-settings-import-check",
        "the settings' import from Thorium (P3.14)",
        settings_import::cli,
    ),
    (
        "linux-sse4-smoke-check",
        "the SSE4 package on a processor without AVX (P2.7)",
        sse4::cli,
    ),
    (
        "netlog-hosts",
        "the outside hosts a fresh profile contacts (S.10, S.15)",
        netlog::cli,
    ),
    (
        "crash-no-upload",
        "deliberate tab crash writes a local dump and uploads nothing (Q.5)",
        crash_no_upload::cli,
    ),
    (
        "widevine-check",
        "Widevine fetched and working when a site needs it (P2.6)",
        widevine::cli,
    ),
    (
        "about-updater-check",
        "the About page's update line and what the updater asks (P3.9)",
        about_updater::cli,
    ),
    (
        "http-server",
        "the files of a folder over HTTP (python3 -m http.server)",
        http_server::cli,
    ),
];

fn usage() -> String {
    let mut text = format!(
        "usage: {} <command> [arguments]\n\n\
         Thoron's Linux packages on throwaway Ubuntu test machines, 1:1 with the Python checks of tools/qa,\n\
         and what runs inside them:\n",
        cli::PROGRAM
    );
    for (name, what, _) in COMMANDS {
        text.push_str(&format!("    {name:<30}{what}\n"));
    }
    text.push_str(&format!("\n{} <command> -h shows a command's own help.", cli::PROGRAM));
    text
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
    match COMMANDS.iter().find(|(n, _, _)| *n == name) {
        Some((_, _, run)) => {
            let code = run(&argv[1..], &mut io::stdout(), &mut io::stderr());
            let _ = io::stdout().flush();
            ExitCode::from(code)
        }
        None => {
            eprintln!("{}: unknown command {command}\n\n{}", cli::PROGRAM, usage());
            ExitCode::from(2)
        }
    }
}
