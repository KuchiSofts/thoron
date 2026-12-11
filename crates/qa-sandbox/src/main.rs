// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-sandbox: Thoron's checks in Windows Sandbox, one command a check, each with the arguments, output and
//! exit codes of the Python check it was (that check's script name, `sandbox_smartscreen_check.py` say, works as
//! its command too). A check copies the programs it runs inside the Sandbox from `--tools` (by default
//! the folder this program is in).

use std::io::{self, Write};
use std::process::ExitCode;

use thoron_qa_sandbox::shared::PROGRAM;
use thoron_qa_sandbox::CHECKS;

fn usage() -> String {
    let mut text = format!(
        "usage: {PROGRAM} <command> [arguments]\n\n\
         Thoron's checks in Windows Sandbox, one command a check:\n"
    );
    for (name, doc, _) in CHECKS {
        let first = doc.lines().next().unwrap_or("");
        let words: String = first
            .split(" (ROADMAP")
            .next()
            .unwrap_or(first)
            .chars()
            .take(80)
            .collect();
        text.push_str(&format!("    {name:<36}{words}\n"));
    }
    text.push_str(&format!("\n{PROGRAM} <command> -h shows a command's own help."));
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
    match CHECKS.iter().find(|(check, ..)| *check == name) {
        Some((_, _, run)) => {
            let code = run(&argv[1..], &mut io::stdout(), &mut io::stderr());
            let _ = io::stdout().flush();
            ExitCode::from(code)
        }
        None => {
            eprintln!("{PROGRAM}: unknown command {command}\n\n{}", usage());
            ExitCode::from(2)
        }
    }
}
