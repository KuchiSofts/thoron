// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the Sandbox runs at logon in place of a check's PowerShell script: the parts the logon commands of
//! `thoron-qa-sandbox-inside` share. A check's configuration (.wsb) had PowerShell run `in\run.ps1` at logon; it
//! now starts a command of the program inside, which does what the script did, step by step.
//!
//! What is not as PowerShell did it, on purpose: a log file that `*>` filled (PowerShell 5.1 wrote it as UTF-16,
//! a program's errors framed as PowerShell errors) holds the program's own bytes. No check reads such a log; it is
//! there for a person.

use std::fs::File;
use std::io::{self, Write};
use std::process::Command;

use thoron_qa::sandbox_install_check::{escape, INSIDE};

use crate::shared::{INSIDE_PROGRAM, TOOLS_INSIDE};

/// The logon command the Sandbox configurations had: PowerShell running the check's script.
pub fn powershell_logon() -> String {
    format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File {INSIDE}\\in\\run.ps1")
}

/// The program inside, where the checks copy it (`$in\tools` of the scripts).
pub fn inside_program() -> String {
    format!("{TOOLS_INSIDE}\\{INSIDE_PROGRAM}.exe")
}

/// The logon command that starts `command` of the program inside.
pub fn logon_command(command: &str) -> String {
    format!("{} {command}", inside_program())
}

/// `wsb`, a configuration that ran in\run.ps1 at logon, starting `command` of the program inside instead.
pub fn with_logon(wsb: &str, command: &str) -> String {
    wsb.replace(
        &format!("<Command>{}</Command>", powershell_logon()),
        &format!("<Command>{}</Command>", escape(&logon_command(command))),
    )
}

/// What a logon command does to the system; the tests give their own.
pub trait System {
    /// `$env:USERNAME`.
    fn user(&self) -> String;
    /// `& program args *> log`: the program run and waited for, all it writes kept in `log`; its exit code. Err:
    /// it could not start (PowerShell wrote that into the log too, and went on).
    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64>;
    /// `Stop-Computer -Force`: the PC shut down, programs that still run closed.
    fn stop_computer(&self);
}

/// The system itself.
pub struct Real;

impl System for Real {
    fn user(&self) -> String {
        std::env::var("USERNAME").unwrap_or_default()
    }

    fn run_logged(&self, program: &str, args: &[&str], log: &str) -> io::Result<i64> {
        let mut file = File::create(log)?;
        let status = Command::new(program)
            .args(args)
            .stdout(file.try_clone()?)
            .stderr(file.try_clone()?)
            .status();
        match status {
            Ok(status) => Ok(status.code().map_or(-1, i64::from)),
            Err(error) => {
                let _ = writeln!(file, "{program} : {error}");
                Err(error)
            }
        }
    }

    fn stop_computer(&self) {
        let _ = Command::new("shutdown.exe").args(["/s", "/f", "/t", "0"]).status();
    }
}

/// `if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }`: the exit status when
/// the logon runs anywhere but in Windows Sandbox (whose account is WDAGUtilityAccount), after saying so.
pub fn outside_sandbox(system: &dyn System, out: &mut dyn Write) -> Option<u8> {
    if system.user().to_lowercase() == "wdagutilityaccount" {
        return None;
    }
    let _ = writeln!(out, "only inside Windows Sandbox");
    Some(2)
}

/// `& "$in\tools\thoron-qa-sandbox-inside.exe" <args> *> '<log>'`, then `Stop-Computer -Force`: a command of the
/// program inside run with its output kept, and the PC shut down whatever came of it.
pub fn run_then_stop(system: &dyn System, args: &[&str], log: &str) {
    let _ = system.run_logged(&inside_program(), args, log);
    system.stop_computer();
}

/// A path inside the Sandbox under its shared folder (`C:\ThoronTest\<parts>`), written as Windows writes it on
/// every system the tests run on.
pub fn inside_path(parts: &[&str]) -> String {
    let mut path = INSIDE.to_string();
    for part in parts {
        path.push('\\');
        path.push_str(part);
    }
    path
}
