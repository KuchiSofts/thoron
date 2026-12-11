// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-guides-check`: the Windows user guides followed step by step on a clean Windows, in
//! Windows Sandbox (ROADMAP D.2). Its whole description is [`DOC`], its help.
//!
//! The portable package is made with thoron-release's library (`portable::build`, the code of `thoron-release
//! portable`), where the Python check ran the Python tool as a program.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `guides-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools`. The dialogs are found and pressed, and
//! the zip is extracted by the shell's own zip folder, through the same Windows calls the script made.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Value};
use thoron_common::sha256;
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb as sandbox_wsb, Results};
use thoron_qa::uia::{self, Condition, Desktop, Element, Failure, Scope};

use crate::logon::{self, Start, System};
use crate::sandbox_portable_traces::make_package;
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The Windows user guides followed step by step on a clean Windows (ROADMAP D.2). Windows only.

Windows Sandbox (a clean Windows, gone when it closes; networking off) gets the installer, the portable
package and a SHA256SUMS for both. A program in it does what docs/user/INSTALL.md and UPDATES.md tell a
person to do, the clicks included, and writes down what each step showed. Windows names a dialog's buttons
in its own language, so they are pressed by their IDs (the installer's task dialogs) or with Enter (the
default button of the uninstall question; pressed again while the question stays open, then its first button
by UI Automation, the left one or the right one in a right-to-left language), never by their words; UI Automation reads what the dialogs say.

    install, step 3   the installer started from a folder it may not write to stops with a message that
                      names the code 109
    install, steps 3 to 7  copied to Downloads and started: it asks (an Install button), installs, says so
                      (an OK button); then Thoron is in %LOCALAPPDATA%\Thoron\Application, in the list of
                      installed apps with its version, and its daily update task is there
    first start       Thoron starts with a window and makes its profile
    updates, section 4  the guide's Set-Content command writes `update-mode`; the daily look then does
                      nothing (ThoronSetup --scheduled ends with 9)
    remove, installed  the profile copied first (step 2), then what Settings' Uninstall runs (the entry's
                      UninstallString): Thoron's own question, its box that deletes browsing data unticked
                      (step 4), Uninstall pressed; the program, its entry and its task gone, the profile kept
    portable, steps 2 to 4  the zip's SHA-256 matches its line in SHA256SUMS; Extract All (the shell's own
                      unzip) into Documents; Thoron.exe starts with a window and makes User Data in the folder
    remove, portable  the folder deleted: nothing of it is left

Not followed here: downloading from GitHub and the minisign check (no network, no published key yet),
and "Windows protected your PC" (the files carry no mark of a download in the Sandbox).

    thoron-qa-sandbox sandbox-guides-check --installer <thoron_AVX2_mini_installer.exe>
        --chrome-bin <Chrome-bin> --launcher <thoron_launcher.exe> --updater <thoron_update.exe> --work <scratch>
        [--tools <target>\release]
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "guides-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program copied into the Sandbox from `--tools`, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];

/// The task dialog buttons the script pressed by their IDs.
pub const IDOK: i32 = 1;
pub const IDYES: i32 = 6;
pub const IDCLOSE: i32 = 8;
/// Where the installed apps' entries are (the user's own).
pub const UNINSTALL: &str = r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// The name of the daily update task, without the account's SID.
pub const TASK: &str = "ThoronUpdateTaskUser";
/// What Start-Process threw for a program that is $null or "" (measured).
pub const NO_FILE_PATH: &str = "Cannot validate argument on parameter 'FilePath'. The argument is null or empty. \
                                Provide an argument that is not null or empty, and then try the command again.";
/// What Start-Process threw for an argument list of "" (measured; it is checked before the program).
pub const NO_ARGUMENTS: &str = "Cannot validate argument on parameter 'ArgumentList'. The argument is null or \
                                empty. Provide an argument that is not null or empty, and then try the command \
                                again.";

/// A step's outcome: Err is the message of what threw.
type Step<T> = std::result::Result<T, String>;

/// `guides-logon`, what the Sandbox runs at logon (run.ps1 was): the guides' steps in order (each section in a try
/// of its own, its error kept as `error_<section>`, the last one's as `error`), the findings written to
/// out\results.json as each step is reached (its time to out\trace.txt), then the PC shut down. Under any other
/// account than the Sandbox's it stops at once.
pub fn logon<D: Desktop>(system: &dyn System, desktop: &D, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    // Add-Type -AssemblyName UIAutomationClient, then [bool] of its two types
    trace(system, "ui automation: True True");
    steps(system, desktop, &mut r);
    r.set("done", Ps::Bool(true));
    save(system, &r);
    trace(system, "done");
    system.stop_computer();
    0
}

#[cfg(windows)]
fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &logon::screen(), &mut io::stdout())
}

/// UI Automation is Windows' own, and so is the Sandbox.
#[cfg(not(windows))]
fn logon_main(_args: &[String]) -> u8 {
    let _ = writeln!(io::stdout(), "only inside Windows Sandbox");
    2
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 6.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 6);
}

fn trace(system: &dyn System, text: &str) {
    logon::trace(system, &logon::inside_path(&["out"]), text);
}

/// The script's `Mark`: the step reached, saved and traced.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    trace(system, &format!("step: {step}"));
}

/// The script's `WaitDialog`: up to `seconds` (while the process runs) for a dialog of the process, looked for
/// every 500 ms; none ([IntPtr]::Zero) when none came.
fn wait_dialog(system: &dyn System, p: usize, seconds: i64) -> Option<isize> {
    let until = system.now_ms() + seconds * 1000;
    while system.now_ms() < until && !system.wait(p, Some(0)) {
        if let Some(dialog) = system.find_dialog(system.process_id(p)) {
            return Some(dialog);
        }
        system.sleep(500);
    }
    None
}

/// The script's `Inside`: everything UI Automation sees in a window, each as its kind and its name, joined with
/// " | "; "ui automation error: ..." when it could not be read.
fn inside<D: Desktop>(desktop: &D, window: Option<isize>) -> String {
    let read = || -> std::result::Result<String, Failure> {
        let found = desktop
            .window_element(window.unwrap_or(0))?
            .find_all(Scope::Descendants, Condition::True)?;
        let mut shown = Vec::new();
        for element in found {
            let kind = uia::control_type_name(element.control_type()?).replace("ControlType.", "");
            shown.push(format!("{kind}: {}", element.name()?));
        }
        Ok(shown.join(" | "))
    };
    read().unwrap_or_else(|failure| format!("ui automation error: {failure}"))
}

/// The script's `Waited`: the exit code of a process that ends within `seconds`, else it is ended and "timeout".
fn waited(system: &dyn System, p: usize, seconds: u64) -> Ps {
    if system.wait(p, Some(seconds * 1000)) {
        return system.exit_code(p).map_or(Ps::Null, Ps::Int);
    }
    system.kill(p);
    Ps::from("timeout")
}

/// The script's `StartAndClose`: Thoron started with no first run on about:blank, 25 s, whether it showed a
/// window; its windows closed, up to 30 s for it to end, what is left ended, then 3 s. Err: it did not start.
fn start_and_close(system: &dyn System, exe: &str) -> Step<bool> {
    let args = ["--no-first-run", "about:blank"].map(String::from);
    system
        .start(exe, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    let shown = !system.main_windows("thoron").is_empty();
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    let end = system.now_ms() + 30_000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    system.kill_named("thoron");
    system.sleep(3000);
    Ok(shown)
}

/// An installed app's entry: its name, its version and the command Settings runs to remove it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub name: String,
    pub version: String,
    pub uninstall: String,
}

/// The script's `Entry`: the first of the user's installed apps (in the registry's order) whose name holds
/// "Thoron", case ignored.
fn entry(system: &dyn System) -> Option<Entry> {
    let names = system.subkeys(UNINSTALL).unwrap_or_default();
    names.into_iter().find_map(|name| {
        let key = format!(r"{UNINSTALL}\{name}");
        let display = system.registry_text(&key, "DisplayName");
        display.to_lowercase().contains("thoron").then(|| Entry {
            name: display,
            version: system.registry_text(&key, "DisplayVersion"),
            uninstall: system.registry_text(&key, "UninstallString"),
        })
    })
}

/// The script's `TaskThere`: `schtasks.exe /Query /TN <task>` ends with 0. Err: schtasks.exe did not start.
fn task_there(system: &dyn System, task: &str) -> Step<bool> {
    system
        .run_quiet("schtasks.exe", &["/Query", "/TN", task])
        .map(|code| code == 0)
        .map_err(|e| logon::not_run("schtasks.exe", &e))
}

/// `$s -match '^"([^"]+)"\s*(.*)$'`: a command line's quoted program and the rest after the spaces; else the
/// whole text and "" (a rest with a line break in it does not match: `.` stops at one, and `$` matches only
/// before a last one).
pub fn split_command(command: &str) -> (String, String) {
    let whole = (command.to_string(), String::new());
    let Some(after) = command.strip_prefix('"') else {
        return whole;
    };
    let Some(end) = after.find('"').filter(|&end| end > 0) else {
        return whole;
    };
    let rest = after[end + 1..].trim_start_matches(char::is_whitespace);
    let rest = rest.strip_suffix('\n').unwrap_or(rest);
    if rest.contains('\n') {
        return whole;
    }
    (after[..end].to_string(), rest.to_string())
}

/// `Join-Path <parent> <child>`: EMPTY_PATH for an empty parent.
fn join(parent: &str, child: &str) -> Step<String> {
    if parent.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    Ok(logon::join(parent, child))
}

/// The script's sections, each in a try of its own.
fn steps<D: Desktop>(system: &dyn System, desktop: &D, r: &mut Ps) {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let data = logon::join(&local, r"Thoron\User Data");
    let docs = system.special_folder("MyDocuments");
    let task = format!("{TASK}{}", system.user_sid());
    let mut installer: Option<String> = None;
    if let Err(e) = read_only(system, desktop, r, &mut installer) {
        r.set("error_readonly", Ps::Str(e));
    }
    if let Err(e) = install(system, desktop, r, installer.as_deref(), &app, &task) {
        r.set("error_install", Ps::Str(e));
    }
    if let Err(e) = first_start(system, r, &app, &data) {
        r.set("error_first_start", Ps::Str(e));
    }
    if let Err(e) = update_mode(system, r, &local, &app) {
        r.set("error_mode", Ps::Str(e));
    }
    if let Err(e) = remove_installed(system, desktop, r, &app, &data, &docs, &task) {
        r.set("error_remove", Ps::Str(e));
    }
    if let Err(e) = portable(system, r, &docs) {
        r.set("error", Ps::Str(e));
    }
}

/// Install, step 3: the installer started from the read-only folder it came in; its question answered with
/// Install, then its result page closed.
fn read_only<D: Desktop>(system: &dyn System, desktop: &D, r: &mut Ps, installer: &mut Option<String>) -> Step<()> {
    *installer = logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe");
    mark(system, r, "install, step 3: from a read-only folder");
    let program = installer.clone().ok_or(NO_FILE_PATH)?;
    let p = system
        .start(&program, &[], &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let d = wait_dialog(system, p, 90);
    r.set("readonly_question", Ps::Str(inside(desktop, d)));
    if let Some(d) = d {
        system.click(d, IDYES);
        system.sleep(15_000);
        let d = wait_dialog(system, p, 120);
        r.set("readonly_result", Ps::Str(inside(desktop, d)));
        if let Some(d) = d {
            system.click(d, IDOK);
            system.click(d, IDCLOSE);
        }
    }
    r.set("readonly_exit", waited(system, p, 60));
    Ok(())
}

/// Install, steps 3 to 7: the installer copied to Downloads and started there; Install pressed, the result page
/// waited for and closed; then the program, its entry and its task looked for.
fn install<D: Desktop>(
    system: &dyn System,
    desktop: &D,
    r: &mut Ps,
    installer: Option<&str>,
    app: &str,
    task: &str,
) -> Step<()> {
    mark(system, r, "install, steps 3 to 7");
    let downloads = logon::join(&system.env("USERPROFILE"), "Downloads");
    if let Err(e) = system.make_dirs(&downloads) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }
    // Copy-Item $installer.FullName: $null when there was no installer
    let installer = installer.ok_or(logon::NULL_PATH)?;
    let name = installer.rsplit('\\').next().unwrap_or(installer);
    let copy = logon::join(&downloads, name);
    if let Err(e) = system.copy(installer, &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let p = system
        .start(&copy, &[], &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let d = wait_dialog(system, p, 90);
    r.set("install_question", Ps::Str(inside(desktop, d)));
    r.set("install_question_found", Ps::Bool(d.is_some()));
    if let Some(d) = d {
        system.click(d, IDYES);
        // the result page comes when setup has started and ended
        let until = system.now_ms() + 90_000;
        while system.now_ms() < until && !system.running("setup") {
            system.sleep(500);
        }
        let until = system.now_ms() + 300_000;
        while system.now_ms() < until && system.running("setup") {
            system.sleep(2000);
        }
        system.sleep(5000);
        let d = wait_dialog(system, p, 60);
        r.set("install_done", Ps::Str(inside(desktop, d)));
        r.set("install_done_found", Ps::Bool(d.is_some()));
        // OK on the result page; a press while it still installs is ignored by the installer
        let until = system.now_ms() + 60_000;
        while system.now_ms() < until && !system.wait(p, Some(0)) {
            if let Some(d) = system.find_dialog(system.process_id(p)) {
                system.click(d, IDOK);
            }
            system.sleep(2000);
        }
    }
    r.set("install_exit", waited(system, p, 120));
    r.set(
        "install_folder",
        Ps::Bool(system.exists(&logon::join(app, "thoron.exe"))),
    );
    let shown = entry(system).map_or(Ps::Null, |e| Ps::Str(format!("{} {}", e.name, e.version)));
    r.set("install_entry", shown);
    r.set("install_task", Ps::Bool(task_there(system, task)?));
    Ok(())
}

/// First start: Thoron shows a window and makes its profile.
fn first_start(system: &dyn System, r: &mut Ps, app: &str, data: &str) -> Step<()> {
    mark(system, r, "first start");
    r.set(
        "first_window",
        Ps::Bool(start_and_close(system, &logon::join(app, "thoron.exe"))?),
    );
    r.set(
        "first_profile",
        Ps::Bool(system.exists(&logon::join(data, "Local State"))),
    );
    Ok(())
}

/// Updates, section 4: the guide's command writes update-mode; the scheduled look then runs.
fn update_mode(system: &dyn System, r: &mut Ps, local: &str, app: &str) -> Step<()> {
    mark(system, r, "updates, section 4: update-mode");
    // the guide's command, as it is written there: Set-Content -Path "$env:LOCALAPPDATA\...\update-mode" -Value off
    let file = format!(r"{local}\Thoron\Application\update-mode");
    if let Err(e) = logon::set_content_ascii(system, &file, "off") {
        eprintln!("Set-Content : {}", logon::system_message(&e));
    }
    // "$(Get-Content ...)": the lines joined with spaces
    let lines = logon::read_text_default(system, &logon::join(app, "update-mode"))
        .map(|text| logon::lines_of(&text))
        .unwrap_or_default();
    r.set("mode_file", Ps::Str(lines.join(" ").trim().to_string()));
    if !system.exists(app) {
        eprintln!("Get-ChildItem : Cannot find path '{app}' because it does not exist.");
    }
    let setup = logon::walk(system, app)
        .into_iter()
        .find(|(_, item)| item.name.eq_ignore_ascii_case("ThoronSetup.exe"))
        .map(|(path, _)| path);
    if let Some(setup) = setup {
        let args = ["--scheduled", "--variant=win-x64-avx2"].map(String::from);
        let p = system
            .start(&setup, &args, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        r.set("mode_scheduled_exit", waited(system, p, 120));
    }
    Ok(())
}

/// Thoron's own uninstall question (its browser shows it): the window of a thoron process with a check box.
fn uninstall_question<D: Desktop>(desktop: &D) -> Step<Option<D::Element>> {
    let windows = desktop
        .root()
        .and_then(|root| root.find_all(Scope::Children, Condition::True))
        .map_err(|f| f.to_string())?;
    let mut question = None;
    for window in windows {
        let asks = (|| -> std::result::Result<bool, Failure> {
            if !desktop.pids("thoron").contains(&window.process_id()?) {
                return Ok(false);
            }
            Ok(window
                .find_first(Scope::Descendants, Condition::ControlType(uia::CHECK_BOX))?
                .is_some())
        })();
        if asks == Ok(true) {
            question = Some(window);
        }
    }
    Ok(question)
}

/// Whether the uninstall question closed within `seconds`, looked at once a second: gone at two looks in a row
/// (a look that fails to read a window that is busy does not count as closed).
fn question_closed<D: Desktop>(desktop: &D, seconds: f64) -> Step<bool> {
    let until = desktop.now() + seconds;
    let mut gone = 0;
    loop {
        if uninstall_question(desktop)?.is_none() {
            gone += 1;
            if gone == 2 {
                return Ok(true);
            }
        } else {
            gone = 0;
        }
        // one more look when it was just seen gone
        if desktop.now() >= until && gone == 0 {
            return Ok(false);
        }
        desktop.sleep(1.0);
    }
}

/// Remove, installed: the profile copied first (step 2); what Settings runs for Uninstall (step 3); Thoron's own
/// question found, its boxes read and left as they are (step 4), Uninstall pressed with Enter; then what is gone
/// and what is kept.
fn remove_installed<D: Desktop>(
    system: &dyn System,
    desktop: &D,
    r: &mut Ps,
    app: &str,
    data: &str,
    docs: &str,
    task: &str,
) -> Step<()> {
    mark(system, r, "remove, installed");
    let found = entry(system);
    // step 2: the profile copied somewhere first
    let backup = join(docs, "User Data backup")?;
    if let Err(e) = system.copy_tree(data, &backup) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    r.set(
        "remove_backup",
        Ps::Bool(system.exists(&logon::join(&backup, "Local State"))),
    );
    // step 3: what Windows Settings runs for Uninstall
    let command = found.map(|e| e.uninstall).unwrap_or_default();
    r.set("remove_command_found", Ps::Bool(!command.is_empty()));
    let (exe, rest) = split_command(&command);
    if rest.is_empty() {
        return Err(NO_ARGUMENTS.into());
    }
    if exe.is_empty() {
        return Err(NO_FILE_PATH.into());
    }
    let p = system
        .start(&exe, &[rest], &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let mut question = None;
    let until = desktop.now() + 120.0;
    while desktop.now() < until && question.is_none() {
        question = uninstall_question(desktop)?;
        if question.is_none() {
            desktop.sleep(1.0);
        }
    }
    r.set("remove_question", Ps::Bool(question.is_some()));
    if let Some(question) = question {
        // step 4: the box that also deletes browsing data, left as it is (its state is read, not its words)
        let boxes = question
            .find_all(Scope::Descendants, Condition::ControlType(uia::CHECK_BOX))
            .map_err(|f| f.to_string())?;
        let mut states = Vec::new();
        for check in boxes {
            let state = check.toggle_state().map_err(|f| f.to_string())?;
            states.push(Ps::Str(format!("box = {}", uia::toggle_state_name(state))));
        }
        r.set("remove_boxes", Ps::List(states));
        let buttons = question
            .find_all(Scope::Descendants, Condition::ControlType(uia::BUTTON))
            .map_err(|f| f.to_string())?;
        r.set("remove_buttons", Ps::Int(buttons.len() as i64));
        // Uninstall is the question's default button: Enter presses it once the question has the focus. An Enter
        // that came before the focus is lost (seen once), so Enter is pressed again while the question stays
        // open, and at last its Uninstall button (the first, where Windows places a dialog's OK) by UI Automation
        let mut pressed = String::from("nothing: the question stayed open");
        for attempt in 1..=3 {
            let _ = question.set_focus();
            desktop.sleep(0.5);
            desktop.enter().map_err(|f| f.to_string())?;
            if question_closed(desktop, 10.0)? {
                pressed = if attempt == 1 {
                    "enter".into()
                } else {
                    format!("enter, {attempt} tries")
                };
                break;
            }
        }
        if pressed.starts_with("nothing") {
            let first = logon::leading_button(buttons, system.right_to_left());
            if first.is_some_and(|b| b.invoke().is_ok()) && question_closed(desktop, 10.0)? {
                pressed = "the Uninstall button".into();
            }
        }
        let open = pressed.starts_with("nothing");
        r.set("remove_pressed", Ps::Str(pressed));
        if open {
            // nothing will uninstall: no 300 s wait for it
            system.kill(p);
            system.kill_named("thoron");
            r.set("remove_exit", Ps::from("question left open"));
        }
    }
    if r.get("remove_exit").is_none() {
        r.set("remove_exit", waited(system, p, 300));
    }
    let exe = logon::join(app, "thoron.exe");
    let end = system.now_ms() + 60_000;
    while system.exists(&exe) && system.now_ms() < end {
        system.sleep(2000);
    }
    r.set("remove_program_gone", Ps::Bool(!system.exists(&exe)));
    r.set("remove_entry_gone", Ps::Bool(entry(system).is_none()));
    r.set("remove_task_gone", Ps::Bool(!task_there(system, task)?));
    r.set(
        "remove_profile_kept",
        Ps::Bool(system.exists(&logon::join(data, "Local State"))),
    );
    Ok(())
}

/// Portable, steps 2 to 4: the zip's SHA-256 against its line in SHA256SUMS; Extract All into Documents; Thoron.exe
/// started and closed. Remove, portable: the folder deleted.
fn portable(system: &dyn System, r: &mut Ps, docs: &str) -> Step<()> {
    mark(system, r, "portable, steps 2 to 4");
    let zip = logon::first_named(system, &logon::inside_path(&["in", "portable"]), ".zip");
    let sums = logon::inside_path(&["in", "SHA256SUMS"]);
    let lines = match logon::read_text_default(system, &sums) {
        Some(text) => logon::lines_of(&text),
        None => {
            eprintln!("Get-Content : Cannot find path '{sums}' because it does not exist.");
            Vec::new()
        }
    };
    // -match [regex]::Escape($zip.Name): the name anywhere in the line, case ignored ("" for no zip: any line)
    let name = zip
        .as_deref()
        .map(|zip| zip.rsplit('\\').next().unwrap_or(zip).to_lowercase())
        .unwrap_or_default();
    let line = lines.into_iter().find(|line| line.to_lowercase().contains(&name));
    // Get-FileHash $zip.FullName: $null when there was no zip
    let zip = zip.ok_or(logon::NULL_PATH)?;
    let bytes = system.read(&zip).map_err(|_| logon::NULL_METHOD.to_string())?;
    let hash = sha256::hex(&sha256::digest(&bytes));
    let matches = line.is_some_and(|line| !line.is_empty() && line.starts_with(&hash));
    r.set("portable_hash_matches", Ps::Bool(matches));
    system.shell_copy_here(&zip, docs)?;
    let folder = join(docs, "ThoronPortable")?;
    let exe = logon::join(&folder, "Thoron.exe");
    let end = system.now_ms() + 120_000;
    while !system.exists(&exe) && system.now_ms() < end {
        system.sleep(2000);
    }
    system.sleep(5000);
    r.set("portable_extracted", Ps::Bool(system.exists(&exe)));
    r.set("portable_window", Ps::Bool(start_and_close(system, &exe)?));
    r.set(
        "portable_profile",
        Ps::Bool(system.exists(&logon::join(&folder, r"User Data\Local State"))),
    );

    mark(system, r, "remove, portable");
    system.remove_tree(&folder);
    r.set("portable_gone", Ps::Bool(!system.exists(&folder)));
    Ok(())
}

/// What each step found wrong, by step, in the order the steps were checked.
pub type Problems = Vec<(String, Vec<String>)>;

/// What each guide step showed that the guide does not say, by step.
pub fn problems(r: &Results) -> Problems {
    let mut out: Problems = Vec::new();
    let mut check = |step: &str, ok: bool, text: String| {
        let at = match out.iter().position(|(s, _)| s == step) {
            Some(at) => at,
            None => {
                out.push((step.to_string(), Vec::new()));
                out.len() - 1
            }
        };
        if !ok {
            out[at].1.push(text);
        }
    };
    let mut errors: Vec<&thoron_common::pyjson::Text> = r.keys().filter(|k| k.starts_with("error")).collect();
    errors.sort();
    for key in errors {
        check("script", false, format!("{key}: {}", py::str_of(r.get(key))));
    }
    check(
        "install, step 3: read-only folder",
        py::str_of(r.get("readonly_result")).contains("109"),
        format!(
            "the message does not name the code 109: {}",
            py::repr_of(r.get("readonly_result"))
        ),
    );
    check(
        "install, step 3: read-only folder",
        !(py::eq_of(r.get("readonly_exit"), &json!(0)) || py::eq_of(r.get("readonly_exit"), &json!("timeout"))),
        format!(
            "from a read-only folder the installer ended with {}",
            py::str_of(r.get("readonly_exit"))
        ),
    );
    check(
        "install, step 4",
        py::truthy_of(r.get("install_question_found")),
        "no question before installing".into(),
    );
    check(
        "install, step 4",
        py::truthy_of(r.get("install_done_found")),
        "no message at the end".into(),
    );
    check(
        "install, step 4",
        py::eq_of(r.get("install_exit"), &json!(0)),
        format!("the installer ended with {}", py::str_of(r.get("install_exit"))),
    );
    check(
        "install, step 5",
        py::truthy_of(r.get("install_folder")),
        "no thoron.exe in %LOCALAPPDATA%\\Thoron\\Application".into(),
    );
    let entry = r
        .get("install_entry")
        .filter(|e| py::truthy(e))
        .map(py::str)
        .unwrap_or_default();
    check(
        "install, step 6",
        entry.starts_with("Thoron "),
        format!(
            "the list of installed apps shows {}",
            py::repr_of(r.get("install_entry"))
        ),
    );
    check(
        "install, step 7",
        py::truthy_of(r.get("install_task")),
        "no daily update task".into(),
    );
    check(
        "first start",
        py::truthy_of(r.get("first_window")) && py::truthy_of(r.get("first_profile")),
        "Thoron did not start with a window and make its profile".into(),
    );
    check(
        "updates, section 4",
        py::eq_of(r.get("mode_file"), &json!("off")),
        format!("update-mode holds {}", py::repr_of(r.get("mode_file"))),
    );
    check(
        "updates, section 4",
        py::str_of(r.get("mode_scheduled_exit")) == "9",
        format!(
            "the daily look ended with {} (9: not automatic)",
            py::str_of(r.get("mode_scheduled_exit"))
        ),
    );
    check(
        "remove, installed, step 2",
        py::truthy_of(r.get("remove_backup")),
        "the profile was not copied".into(),
    );
    check(
        "remove, installed, step 3",
        py::truthy_of(r.get("remove_question")),
        "no Uninstall question".into(),
    );
    check(
        "remove, installed, step 4",
        !py::str_of(r.get("remove_pressed")).starts_with("nothing"),
        "Uninstall could not be pressed: Enter (3 tries) and its Uninstall button left the question open".into(),
    );
    // `boxes = r.get("remove_boxes") or []`, a text made a list; a dict is gone through by its keys and printed
    // as it is
    let shown = match r.get("remove_boxes").filter(|b| py::truthy(b)) {
        Some(Value::Str(b)) => Value::List(vec![Value::Str(b.clone())]),
        Some(other) => other.clone(),
        None => Value::List(Vec::new()),
    };
    let boxes: Vec<Value> = match &shown {
        Value::List(items) => items.clone(),
        Value::Map(map) => map.keys().map(|k| Value::Str(k.clone())).collect(),
        _ => Vec::new(),
    };
    check(
        "remove, installed, step 4",
        !boxes.is_empty() && boxes.iter().all(|b| b.as_str().is_some_and(|b| b.ends_with("= Off"))),
        format!(
            "the box that deletes browsing data is not unticked: {}",
            py::repr(&shown)
        ),
    );
    for (key, text) in [
        ("remove_program_gone", "the program is still there"),
        ("remove_entry_gone", "the entry is still in the list of installed apps"),
        ("remove_task_gone", "the daily task is still there"),
        ("remove_profile_kept", "the profile was not kept"),
    ] {
        check("remove, installed", py::truthy_of(r.get(key)), text.into());
    }
    check(
        "portable, step 2",
        py::truthy_of(r.get("portable_hash_matches")),
        "the SHA-256 is not the one in SHA256SUMS".into(),
    );
    check(
        "portable, step 3",
        py::truthy_of(r.get("portable_extracted")),
        "Extract All gave no ThoronPortable\\Thoron.exe".into(),
    );
    check(
        "portable, step 4",
        py::truthy_of(r.get("portable_window")) && py::truthy_of(r.get("portable_profile")),
        "Thoron.exe did not start with a window and make User Data in the folder".into(),
    );
    check(
        "remove, portable",
        py::truthy_of(r.get("portable_gone")),
        "the folder could not be deleted".into(),
    );
    out
}

/// The Sandbox run: the installer, the portable package and their SHA256SUMS put in, the Sandbox started, its
/// findings read until it is done or `timeout` seconds have passed, then the Sandbox closed.
#[allow(clippy::too_many_arguments)]
pub fn run(
    installer: &Path,
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    tools: &Path,
    timeout: f64,
) -> Result<Results> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/install", "in/portable", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    let installed = work.join("in/install").join(installer.file_name().unwrap_or_default());
    files::copy2(installer, &installed)?;
    let made = match make_package(chrome_bin, launcher, updater, &work.join("dist"), true) {
        Ok(made) => made,
        Err(why) => {
            let mut found = Map::new();
            found.insert("error".into(), json!(why));
            return Ok(found);
        }
    };
    let package = made.zip.unwrap_or_default();
    let portable = work.join("in/portable").join(package.file_name().unwrap_or_default());
    files::copy2(&package, &portable)?;
    let mut sums = String::new();
    for file in [&installed, &portable] {
        let digest = sha256::digest(&fs::read(file)?);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        sums.push_str(&format!("{}  {name}\n", sha256::hex(&digest)));
    }
    fs::write(work.join("in/SHA256SUMS"), sums)?;
    fs::create_dir_all(work.join("in").join("tools"))?;
    for (name, _) in PROGRAMS {
        let file = format!("{name}.exe");
        files::copy2(&tools.join(&file), &work.join("in").join("tools").join(&file))?;
    }
    let config = work.join("thoron-guides.wsb");
    fs::write(&config, wsb(work))?;
    shared::start(&config)?;
    let results = work.join("out/results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    Ok(found)
}

/// What the run found (`json.dumps(found, indent=1)`), then each step's verdict and problems and the total; the
/// exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(
            out,
            "GUIDES CHECK: NOT FINISHED (reached {}; {error})",
            py::str_of(found.get("reached"))
        );
        return 1;
    }
    let by_step = problems(found);
    for (step, issues) in &by_step {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
    }
    let count: usize = by_step.iter().map(|(_, v)| v.len()).sum();
    let verdict = if count == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({count} problem(s))")
    };
    let _ = writeln!(out, "GUIDES CHECK: {verdict}");
    if count == 0 {
        0
    } else {
        1
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-guides-check";
    let help = DOC;
    let a = match shared::parse(command, help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let tools = shared::tools_folder(&a);
    if let Err(stop) = shared::check_tools(&tools, &PROGRAMS) {
        return stop.exit(err);
    }
    match run(
        &path("--installer"),
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work"),
        &tools,
        a.float("--timeout").unwrap_or(1500.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
