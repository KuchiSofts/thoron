// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_chrome_passwords/click.ps1, the `guide-click` command of `thoron-qa-sandbox-inside`: a control
//! of a browser page found by its HTML id (Chromium gives it as the UI Automation ID) in any top-level window of a
//! program, and pressed: Invoke, or focus and Enter when it has no Invoke. `guide-run` starts it as
//! `guide-click -Process <name> -Id <id> -Seconds <n>` (the script's parameters, `-Seconds` 60 when not given).
//!
//! It says what it did and ends with 0 (pressed), 1 (not found in time; the IDs each window of the program has) or
//! 2 (found but not pressed). Like the other commands of the guide it runs only inside Windows Sandbox.

use std::io::Write;

use crate::shared::Inside;
use thoron_qa::uia::{bind, control_type_name, int_param, Condition, Desktop, Element, Scope};

/// What runs inside the Sandbox for the check.
pub const INSIDE: &[Inside] = &[("guide-click", main)];

/// The script's parameters, in their order.
pub const PARAMS: [&str; 3] = ["Process", "Id", "Seconds"];

/// What to press: the program's name (as Get-Process takes it), the control's ID and how long to look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Args {
    pub process: String,
    pub id: String,
    pub seconds: i32,
}

/// The command line read as the script's `param([string]$Process, [string]$Id, [int]$Seconds = 60)`.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut values = bind(args, &PARAMS)?.into_iter();
    let mut next = || values.next().flatten();
    let (process, id, seconds) = (next(), next(), next());
    Ok(Args {
        process: process.unwrap_or_default(),
        id: id.unwrap_or_default(),
        seconds: match seconds {
            Some(text) => int_param("Seconds", &text)?,
            None => 60,
        },
    })
}

/// `guide-click`: the exit status.
pub fn main(args: &[String]) -> u8 {
    let user = std::env::var("USERNAME").unwrap_or_default();
    if let Some(why) = crate::guide_run::refusal(&user) {
        eprintln!("{why}");
        return 1;
    }
    let parsed = match parse(args) {
        Ok(parsed) => parsed,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    run(&parsed)
}

#[cfg(windows)]
fn run(parsed: &Args) -> u8 {
    match thoron_qa::uia::com::ComDesktop::new() {
        Ok(desktop) => click(&desktop, parsed, &mut std::io::stdout()),
        Err(failure) => {
            eprintln!("{failure}");
            1
        }
    }
}

#[cfg(not(windows))]
fn run(_parsed: &Args) -> u8 {
    eprintln!("guide-click is Windows only");
    1
}

/// The top-level windows (the desktop's children) of the processes named `process`.
fn windows<D: Desktop>(desktop: &D, process: &str) -> Vec<D::Element> {
    let ids = desktop.pids(process);
    let all = desktop
        .root()
        .and_then(|root| root.find_all(Scope::Children, Condition::True));
    match all {
        Ok(all) => all
            .into_iter()
            .filter(|win| win.process_id().is_ok_and(|pid| ids.contains(&pid)))
            .collect(),
        Err(_) => Vec::new(),
    }
}

/// The control with `args.id` looked for every 2 s in each window of the program until `args.seconds` have
/// passed, and pressed; what happened is written to `out`. The exit status.
pub fn click<D: Desktop>(desktop: &D, args: &Args, out: &mut dyn Write) -> u8 {
    let id = &args.id;
    let until = desktop.now() + f64::from(args.seconds);
    let mut tries = 0;
    while desktop.now() < until {
        tries += 1;
        for win in windows(desktop, &args.process) {
            let Some(e) = win
                .find_first(Scope::Descendants, Condition::AutomationId(id))
                .unwrap_or(None)
            else {
                continue;
            };
            let kind = e.control_type().map(control_type_name).unwrap_or("");
            if e.invoke().is_ok() {
                let _ = writeln!(out, "invoked {id} ({kind}) after {tries} tries");
                return 0;
            }
            let pressed = e.set_focus().and_then(|()| {
                desktop.sleep(0.3);
                desktop.enter()
            });
            return match pressed {
                Ok(()) => {
                    let _ = writeln!(out, "focused {id} ({kind}), Enter, after {tries} tries");
                    0
                }
                Err(failure) => {
                    let _ = writeln!(out, "found {id} ({kind}) but could not press it: {}", failure.message);
                    2
                }
            };
        }
        desktop.sleep(2.0);
    }
    // the IDs each window has (the first 25 that are not empty), to show what was there instead
    let report: Vec<String> = windows(desktop, &args.process)
        .iter()
        .filter_map(|win| {
            let all = win.find_all(Scope::Descendants, Condition::NotAutomationId("")).ok()?;
            let ids: Vec<String> = all.iter().filter_map(|e| e.automation_id().ok()).take(25).collect();
            Some(format!("[{}]", ids.join(",")))
        })
        .collect();
    let _ = writeln!(
        out,
        "not found: {id} after {tries} tries; windows: {}",
        report.join(" ")
    );
    1
}
