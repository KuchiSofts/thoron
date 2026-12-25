// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `sandbox-browser-update-check --published` (ROADMAP P3.26): the last published release, installed by its own
//! installer in Windows Sandbox with the network on, set to Automatic on its About page, closed, and then updated by
//! its registered daily task from the real GitHub releases. No stand-in serves anything and the browser gets no
//! certificate or name rule.
//!
//! The daily task, not the browser, has to be what installs: choosing Automatic is a look of the browser too. So the
//! copy's share of the staged take-up (P3.29) is 1 while the browser runs, which leaves the release to the copy's
//! turn, and 0 once Thoron is closed, so that the task does not wait.

use std::fs;
use std::io::Write;
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyjson::{loads, Value};
use thoron_common::sha256;
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{self as st, says, waits_its_turn};
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::{files, py};

use crate::browser_update_cases::{
    daily_task, log_value, mode_file, seed_share, seen, shown, text_at, texts, texts_at, yes_at, Copy,
};
use crate::install_logon::module_version;
use crate::logon::{self, System};
use crate::sandbox_browser_update_check::{self as bu, Step, PROGRAMS};
use crate::update_checks::{self as uc, Hooks};

/// The logon's mode, and the option without its dashes.
pub const MODE: &str = "published";
/// The newest release's manifest, where the browser and ThoronSetup look (`kManifestUrl`).
pub const MANIFEST: &str = "https://github.com/KuchiSofts/thoron/releases/latest/download/update.json";
/// How long the Sandbox's network may take to reach it, in milliseconds.
pub const NETWORK_LIMIT: i64 = 300_000;
/// How long the daily task may take to download the installer (over 200 MB) and install it, in milliseconds.
pub const TASK_LIMIT: i64 = 1_800_000;
/// The whole run's time, in seconds: every step at its own limit fits in it.
pub const TIMEOUT: f64 = 4500.0;
/// What a pass does not show, said with every report.
pub const SHARE_NOTE: &str = "the check set this copy's share of the staged take-up (ROADMAP P3.29): 1 while its \
                              browser ran, so the browser left the release to the daily task, and 0 before the task \
                              ran. A copy nobody touches waits its own share of up to 48 hours first";

/// The Sandbox's configuration: thoron-qa's with the network on, and the steps of `--published` at logon.
pub fn wsb(work: &Path) -> String {
    bu::wsb(work, MODE).replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>")
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// The build GitHub's newest release names, once the network is up. Its signature is not checked here: the copy does
/// that, and this only says what the copy is offered. Err: no answer, or a critical release, for which no copy waits
/// its turn, so the browser would install it before the daily task.
fn offered(system: &dyn System) -> Step<String> {
    let end = system.now_ms() + NETWORK_LIMIT;
    let text = loop {
        match system.web_text(MANIFEST, 20.0) {
            Ok(text) => break text,
            Err(why) if system.now_ms() >= end => return Err(format!("GitHub's newest release was not read: {why}")),
            Err(_) => system.sleep(5000),
        }
    };
    let manifest = loads(&text).map_err(|e| format!("GitHub's update.json is not JSON: {e:?}"))?;
    if !matches!(manifest.get("critical"), Some(Value::Bool(false))) {
        return Err(
            "the newest release is critical: no copy waits its turn for it, so the browser would install it before \
             the daily task"
                .into(),
        );
    }
    Ok(py::str_of(manifest.get("version")))
}

/// The version folders the running browser loaded its files from.
fn running_versions(system: &dyn System) -> Vec<String> {
    let mut found: Vec<String> = system
        .pids("thoron")
        .into_iter()
        .flat_map(|pid| system.modules(pid))
        .filter_map(|file| module_version(&file))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The steps of `--published`. Err: what stopped them.
pub fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let flags = bu::plain_flags();
    bu::mark(system, r, "network");
    r.set("offered", Ps::Str(offered(system)?));
    bu::install(system, r, &[], &copy.exe)?;

    bu::mark(system, r, "page");
    // tell me only, as a person left it: Automatic is then a choice, and the browser leaves the release to its turn
    seed_share(system, &copy.update, 1.0);
    system
        .write_bytes(&logon::join(&copy.app, "update-mode"), b"notify\n")
        .map_err(|e| logon::system_message(&e))?;
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("tell_only"), "told", 120)?;
    let set = bu::drive_as(system, "mode", Some("auto"), "set-auto", 30)?;
    let file = mode_file(system, &copy.app);
    let waits = bu::drive_as(system, "look", Some("take_up"), "waits", 120)?;
    let closed = bu::stop_thoron(system)?;
    r.set(
        "page",
        Ps::ordered([
            ("share", Ps::Int(1)),
            ("started", Ps::Bool(started)),
            ("opened", seen(opened.as_ref())),
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("waits", seen(waits.as_ref())),
            ("closed", Ps::Bool(closed)),
            ("version", bu::version_of(system, &copy.exe)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );
    if !closed {
        return Err("Thoron did not close, so the daily task would not be alone in installing".into());
    }

    bu::mark(system, r, "task");
    seed_share(system, &copy.update, 0.0);
    let task = daily_task(system, &copy.update, TASK_LIMIT)?;
    r.set("task", task);
    r.set("after_task", {
        Ps::ordered([
            ("share", Ps::Int(0)),
            ("version", bu::version_of(system, &copy.exe)),
            ("folders", bu::folders_in(system, &copy.app)),
        ])
    });
    let log = logon::read_text(system, &logon::join(&copy.update, "update.log")).unwrap_or_default();
    r.set("update_log", texts(logon::lines_of(&log)));

    bu::mark(system, r, "next start");
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let running = running_versions(system);
    let after = bu::drive_as(system, "look", Some("up_to_date"), "after", 120)?;
    let closed = bu::stop_thoron(system)?;
    r.set(
        "next",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("running", texts(running)),
            ("after", seen(after.as_ref())),
            ("closed", Ps::Bool(closed)),
        ]),
    );
    Ok(())
}

// --- the findings ---------------------------------------------------------------------------------------------------

/// What went wrong, in the order of the steps.
pub fn problems(r: &Results, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the steps stopped: {}", py::str_of(r.get("error"))));
    }
    let offered = text_at(r, &["offered"]);
    if offered != newer {
        out.push(format!(
            "GitHub's newest release is {}, not {newer}: --newer is to be the newest release's installer",
            shown(&offered)
        ));
    }
    let installed = text_at(r, &["installed_version"]);
    if installed != older {
        out.push(format!(
            "install: the installed version is {}, not {older}",
            shown(&installed)
        ));
    }
    if !yes_at(r, &["page", "started"]) || !yes_at(r, &["page", "closed"]) {
        out.push("page: Thoron did not start and close".into());
    }
    let line = text_at(r, &["page", "opened", "line"]);
    if !says(&line, st::TELL_ONLY) {
        out.push(format!(
            "page: set to tell, the About page did not say so of the new release ({})",
            shown(&line)
        ));
    }
    let (set, file) = (text_at(r, &["page", "set", "set"]), text_at(r, &["page", "file"]));
    if set != "set" || file != "auto" {
        out.push(format!(
            "page: choosing Automatic ({}) left the mode file {}",
            shown(&set),
            shown(&file)
        ));
    }
    let line = text_at(r, &["page", "waits", "line"]);
    if !waits_its_turn(&line) {
        out.push(format!(
            "page: set to Automatic, the browser did not leave the release to the copy's turn ({})",
            shown(&line)
        ));
    }
    let version = text_at(r, &["page", "version"]);
    let folders = texts_at(r, &["page", "folders"]);
    if version != older || yes_at(r, &["page", "new_exe"]) || folders.iter().any(|f| f == newer) {
        out.push(format!(
            "page: the browser installed the release itself, before the daily task (thoron.exe {}, folders {})",
            shown(&version),
            thoron_common::python::list(&folders)
        ));
    }
    let (run, ended) = (text_at(r, &["task", "run"]), text_at(r, &["task", "ended"]));
    let as_installed = [
        ("scheduled", "yes"),
        ("exit", "0"),
        ("reason", "installed"),
        ("version", newer),
        ("installed", older),
    ]
    .iter()
    .all(|(name, value)| log_value(&ended, name) == *value);
    if run != "0" || !as_installed {
        out.push(format!(
            "task: the daily task did not install {newer} over {older} (schtasks {run}, update.log {})",
            shown(&ended)
        ));
    }
    let version = text_at(r, &["after_task", "version"]);
    if version != newer {
        out.push(format!("task: thoron.exe is {} after it, not {newer}", shown(&version)));
    }
    if !yes_at(r, &["next", "started"]) || !yes_at(r, &["next", "closed"]) {
        out.push("next start: Thoron did not start and close".into());
    }
    let running = texts_at(r, &["next", "running"]);
    if running != [newer] {
        out.push(format!(
            "next start: Thoron runs from {}, not {newer}",
            thoron_common::python::list(&running)
        ));
    }
    let line = text_at(r, &["next", "after", "line"]);
    if !st::up_to_date(&line) {
        out.push(format!(
            "next start: the About page said {}, not up to date",
            shown(&line)
        ));
    }
    out
}

// --- on this PC -----------------------------------------------------------------------------------------------------

/// The SHA-256 of a published file, which the release's SHA256SUMS beside it names. ValueError: it does not, so the
/// file is not the one the release published (a build made again has the same name and version).
pub fn published_sha256(file: &Path) -> Result<String> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let sums = fs::read_to_string(file.with_file_name("SHA256SUMS"))
        .map_err(|e| Error::Value(format!("no SHA256SUMS of the release can be read beside {name} ({e})")))?;
    let sha256 = sha256::hex(&sha256::file(file)?);
    let named = sums.lines().any(|line| {
        line.split_once(char::is_whitespace).is_some_and(|(sum, of)| {
            sum.eq_ignore_ascii_case(&sha256) && of.trim_start().trim_start_matches('*') == name
        })
    });
    if named {
        Ok(sha256)
    } else {
        Err(Error::Value(format!(
            "{name} is not the published file: the SHA256SUMS beside it does not name its SHA-256 {sha256}"
        )))
    }
}

/// The run in Windows Sandbox: its findings, and the two builds (older, newer). ValueError, before --work is touched
/// or anything started: a Sandbox is open already, or a file is not a published one.
pub fn run(
    hooks: &Hooks,
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    timeout: f64,
    tools: &Path,
) -> Result<(Results, String, String)> {
    if let Some(why) = uc::sandbox_refusal(hooks) {
        return Err(Error::Value(why));
    }
    published_sha256(installer)?;
    published_sha256(newer_installer)?;
    let (older, newer) = bu::versions(installer, newer_installer)?;
    prepare(installer, work, tools)?;
    let found = uc::run(hooks, work, "thoron-test.wsb", &wsb(work), timeout);
    Ok((found, older, newer))
}

/// The Sandbox's folders: the older installer, the script that reads the About page, and the program inside.
pub fn prepare(installer: &Path, work: &Path, tools: &Path) -> Result<()> {
    uc::prepare_work(work, tools, &PROGRAMS[..1])?;
    let folder = work.join("in/install");
    fs::create_dir_all(&folder)?;
    files::copy2(installer, &folder.join(installer.file_name().unwrap_or_default()))?;
    files::write_text(&work.join("in/read_status.js"), READ_STATUS)?;
    Ok(())
}

/// The check's lines for a run: its findings, each problem, the share the check set, and the verdict; the exit status.
pub fn report(r: &Results, older: &str, newer: &str, out: &mut dyn Write) -> u8 {
    let found = problems(r, older, newer);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(r.clone()), 1));
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let _ = writeln!(out, "NOTE  {SHARE_NOTE}");
    let (verdict, code) = uc::verdict(&found);
    let _ = writeln!(
        out,
        "SANDBOX BROWSER UPDATE CHECK (--{MODE}, {older} to {newer}): {verdict}"
    );
    code
}
