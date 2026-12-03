// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_chrome_passwords/setpw.ps1, the `guide-setpw` command of `thoron-qa-sandbox-inside`: Windows'
//! password question ("Windows Security", a XAML dialog) answered with UI Automation: the password set into its
//! PasswordBox and OK invoked by its automation ID; no keystrokes, no button text. `guide-run` starts it as
//! `guide-setpw -Password <password>`.
//!
//! It ends with 0 (OK invoked), 1 (no dialog), 2 (no password box) or 3 (no OK button). A value or a press that
//! fails is written to stderr and the next step still runs, as in the script. Like the other commands of the guide
//! it runs only inside Windows Sandbox.

use std::io::Write;

use crate::shared::Inside;
use thoron_qa::uia::{bind, Condition, Desktop, Element, Scope};

/// What runs inside the Sandbox for the check.
pub const INSIDE: &[Inside] = &[("guide-setpw", main)];

/// The script's parameter.
pub const PARAMS: [&str; 1] = ["Password"];
/// The class of the password question's top-level window.
pub const DIALOG: &str = "Credential Dialog Xaml Host";
/// The automation ID of its OK button.
pub const OK: &str = "OkButton";

/// The command line read as the script's `param([string]$Password)`.
pub fn parse(args: &[String]) -> Result<String, String> {
    Ok(bind(args, &PARAMS)?.pop().flatten().unwrap_or_default())
}

/// `guide-setpw`: the exit status.
pub fn main(args: &[String]) -> u8 {
    let user = std::env::var("USERNAME").unwrap_or_default();
    if let Some(why) = crate::guide_run::refusal(&user) {
        eprintln!("{why}");
        return 1;
    }
    let password = match parse(args) {
        Ok(password) => password,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    run(&password)
}

#[cfg(windows)]
fn run(password: &str) -> u8 {
    match thoron_qa::uia::com::ComDesktop::new() {
        Ok(desktop) => setpw(&desktop, password, &mut std::io::stdout(), &mut std::io::stderr()),
        Err(failure) => {
            eprintln!("{failure}");
            1
        }
    }
}

#[cfg(not(windows))]
fn run(_password: &str) -> u8 {
    eprintln!("guide-setpw is Windows only");
    1
}

/// The password set into the dialog's password box and its OK invoked; what happened is written to `out`, what
/// failed on the way to `err`. The exit status.
pub fn setpw<D: Desktop>(desktop: &D, password: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let win = desktop
        .root()
        .and_then(|root| root.find_first(Scope::Children, Condition::ClassName(DIALOG)));
    let win = win.unwrap_or_else(|failure| {
        let _ = writeln!(err, "{failure}");
        None
    });
    let Some(win) = win else {
        let _ = writeln!(out, "no dialog");
        return 1;
    };
    let all = win
        .find_all(Scope::Descendants, Condition::True)
        .unwrap_or_else(|failure| {
            let _ = writeln!(err, "{failure}");
            Vec::new()
        });
    let Some(field) = all.iter().find(|e| e.is_password().unwrap_or(false)) else {
        let _ = writeln!(out, "no password box");
        return 2;
    };
    let _ = field.set_focus();
    if let Err(failure) = field.set_value(password) {
        let _ = writeln!(err, "{failure}");
    }
    desktop.sleep(0.7);
    // PowerShell's -eq: the ID in any case
    let Some(ok) = all
        .iter()
        .find(|e| e.automation_id().is_ok_and(|id| id.to_lowercase() == OK.to_lowercase()))
    else {
        let _ = writeln!(out, "no {OK}");
        return 3;
    };
    if let Err(failure) = ok.invoke() {
        let _ = writeln!(err, "{failure}");
    }
    let _ = writeln!(out, "password set, OK invoked");
    0
}
