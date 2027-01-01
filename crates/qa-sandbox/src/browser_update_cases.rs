// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The cases of `sandbox-browser-update-check` beside the update itself (ROADMAP P3.26, P3.29, P3.32, P3.33), each
//! on an installed copy of the older build, offered the newer one by the stand-in for github.com:
//!
//! * `--modes`: the update mode chosen on the About page, and what the next look and the daily task then do (off
//!   asks nothing until Check again, tell me only tells, automatic installs); then, with the update addresses
//!   blocked and the Sandbox's clock moved past the 14 days, the notice under the status and in the app menu
//!   (ROADMAP P3.44), the failure in update.log and a log with no path, name or address in it.
//! * `--metered`: a build made for tests is told by a switch that its network is metered (Windows Sandbox's own
//!   network never read as metered, whatever Windows was told, ROADMAP P3.33); the look tells, the app menu shows
//!   the release, and nothing is downloaded.
//! * `--every-user`: a copy installed for every user, offered a critical release: the look tells, the release
//!   stands out on the page and in the app menu, nothing is installed, and with the clock moved the same notice on
//!   the page and in the app menu (its date is in Local State, as it has no update folder; ROADMAP P3.44).
//! * `--halt`: a bad release is halted by a signed manifest with a higher serial that names the last good release;
//!   the copy on the good release installs nothing, and the copy on the halted release stays on it and says so
//!   (ROADMAP P3.29).

use std::io::Write;
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyjson::Value;
use thoron_qa::about_updater_states_check::{self as st, asks_relaunch, says};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{folders as list_of, Results};
use thoron_update_manifest as mf;

use crate::install_logon::TASK;
use crate::logon::{self, System};
use crate::sandbox_browser_update_check::{self as bu, Step};
use crate::shared;

/// A case of the check, by its option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Modes,
    Metered,
    EveryUser,
    Halt,
}

impl Case {
    pub const ALL: [Case; 4] = [Case::Modes, Case::Metered, Case::EveryUser, Case::Halt];

    /// Its name: its option without the dashes, and the logon's mode.
    pub fn name(self) -> &'static str {
        match self {
            Case::Modes => "modes",
            Case::Metered => "metered",
            Case::EveryUser => "every-user",
            Case::Halt => "halt",
        }
    }

    pub fn option(self) -> String {
        format!("--{}", self.name())
    }

    pub fn of(name: &str) -> Option<Case> {
        Case::ALL.into_iter().find(|case| case.name() == name)
    }
}

/// How far the Sandbox's clock is moved (ROADMAP P3.32): past the 14 days after which a copy gives its notice.
pub const MOVED_DAYS: i64 = 20;
/// The services that set the Sandbox's clock from the host's, stopped before it is moved.
pub const TIME_SERVICES: [&str; 2] = ["vmictimesync", "w32time"];
/// Every name refused, so no look reaches the stand-in (the update addresses blocked).
pub const BLOCKED_RULES: &str = "\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"";
/// What a look that failed with no name resolved leaves in update.log.
pub const LOGGED_FAILURE: &str = " failed reason=network_error_105";
/// The switch that tells a build made for tests its network is metered. It is in no release and not in `source/`:
/// the hook is a local edit of the test build, in `is_metered` of `thoron_update_win.cc`.
pub const TEST_METERED: &str = "--thoron-test-metered";

/// Whether `line` says the words of `key`, which a drive waits for.
pub fn words_of(key: &str, line: &str) -> bool {
    match key {
        "off_not_looked" => says(line, st::OFF_NOT_LOOKED),
        "off_told" => says(line, st::OFF_TOLD),
        "tell_only" => says(line, st::TELL_ONLY),
        "halted" => says(line, st::HALTED),
        "relaunch" => asks_relaunch(line),
        "up_to_date" => st::up_to_date(line),
        "blocked" => says(line, st::BLOCKED),
        "metered" => says(line, st::METERED),
        "every_user" => says(line, st::EVERY_USER),
        "take_up" => st::waits_its_turn(line),
        _ => false,
    }
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// The folders of the installed copy.
pub struct Copy {
    pub app: String,
    pub exe: String,
    pub new_exe: String,
    /// Its update folder (%LOCALAPPDATA%\Thoron\Update); a copy for every user has none.
    pub update: String,
}

impl Copy {
    fn in_folder(system: &dyn System, app: String) -> Copy {
        Copy {
            exe: logon::join(&app, "thoron.exe"),
            new_exe: logon::join(&app, "new_thoron.exe"),
            update: logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Update"),
            app,
        }
    }

    /// The copy installed for this user (%LOCALAPPDATA%\Thoron\Application).
    pub fn per_user(system: &dyn System) -> Copy {
        Copy::in_folder(system, logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Application"))
    }

    /// The copy installed for every user (%ProgramFiles%\Thoron\Application).
    pub fn every_user(system: &dyn System) -> Copy {
        Copy::in_folder(system, logon::join(&system.env("ProgramFiles"), r"Thoron\Application"))
    }
}

/// The steps of a case. Err: what threw.
pub fn steps(system: &dyn System, case: Case, r: &mut Ps) -> Step<()> {
    match case {
        Case::Modes => modes(system, r),
        Case::Metered => metered_steps(system, r),
        Case::EveryUser => every_user(system, r),
        Case::Halt => halt_steps(system, r),
    }
}

/// What changes Windows itself (its clock) runs only in Windows Sandbox, whose account is
/// this one; the logon has stopped already under any other.
fn in_sandbox(system: &dyn System) -> Step<()> {
    if system.user().eq_ignore_ascii_case("WDAGUtilityAccount") {
        Ok(())
    } else {
        Err("only inside Windows Sandbox".into())
    }
}

/// The lines of the stand-in's log (out\served.txt): "200 /path" for each file asked for.
fn served(system: &dyn System) -> Vec<String> {
    logon::read_text(system, &bu::out_path("served.txt"))
        .map(|text| logon::lines_of(&text))
        .unwrap_or_default()
}

pub(crate) fn texts(items: Vec<String>) -> Ps {
    Ps::List(items.into_iter().map(Ps::Str).collect())
}

/// What the stand-in was asked for after the first `from` lines of its log.
fn asked_since(system: &dyn System, from: usize) -> Ps {
    texts(served(system).into_iter().skip(from).collect())
}

/// What a drive with an argument saw: its last line, the note under it, the mode switch, what it pressed or set,
/// and what went wrong.
pub(crate) fn seen(d: Option<&Ps>) -> Ps {
    let get = |key: &str| d.and_then(|d| d.get(key)).cloned().unwrap_or(Ps::Null);
    Ps::ordered([
        ("line", get("last")),
        ("note", get("note")),
        ("switch", get("switch")),
        ("pressed", get("pressed")),
        ("set", get("set")),
        ("errors", Ps::List(bu::list_at(d, "errors"))),
    ])
}

/// The app menu read as a person opens it (ROADMAP P3.33): the buttons pressed, its items, what stopped a read.
fn menu(system: &dyn System) -> Ps {
    let (buttons, items, notes) = system.app_menu("thoron");
    Ps::ordered([
        ("buttons", texts(buttons)),
        ("items", texts(items)),
        ("notes", texts(notes)),
    ])
}

/// P3.29: the copy's take-up share: with 0 a look that installs by itself does so at once, with 1 it waits the whole
/// limit.
pub(crate) fn seed_share(system: &dyn System, update: &str, share: f64) {
    if let Err(e) = system.make_dirs(update).and_then(|()| {
        system.write_bytes(
            &logon::join(update, st::TAKE_UP_FILE),
            st::take_up_record(share).as_bytes(),
        )
    }) {
        eprintln!("take-up : {}", logon::system_message(&e));
    }
}

/// The copy's `update-mode` file, trimmed ("" when it is not there).
pub(crate) fn mode_file(system: &dyn System, app: &str) -> String {
    logon::read_text(system, &logon::join(app, "update-mode"))
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

/// The daily task run by Task Scheduler at once (`schtasks /Run /I`: without /I its run waits for a network, and
/// the Sandbox has none), then up to `limit` milliseconds for the line its ThoronSetup adds to update.log: schtasks'
/// exit code and that line ("" when none came).
pub(crate) fn daily_task(system: &dyn System, update: &str, limit: i64) -> Step<Ps> {
    let log = logon::join(update, "update.log");
    let lines = || {
        logon::read_text(system, &log)
            .map(|text| logon::lines_of(&text))
            .unwrap_or_default()
    };
    let from = lines().len();
    let name = format!("{TASK}{}", system.user_sid());
    let run = system
        .run_quiet("schtasks.exe", &["/Run", "/I", "/TN", &name])
        .map_err(|e| logon::start_failed(&e))?;
    // a task that was not started adds no line
    let end = system.now_ms() + if run == 0 { limit } else { 0 };
    let ended = loop {
        let found = lines()
            .into_iter()
            .skip(from)
            .find(|line| line.contains(" setup_ended "));
        if found.is_some() || system.now_ms() >= end {
            break found.unwrap_or_default();
        }
        system.sleep(2000);
    };
    Ok(Ps::ordered([("run", Ps::Int(run)), ("ended", Ps::Str(ended))]))
}

/// The steps of `--modes` (ROADMAP P3.26, then P3.32's notice). Err: what threw.
fn modes(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &[], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));
    seed_share(system, &copy.update, 0.0);
    // off, as a person left it, before the first start
    if let Err(e) = system.write_bytes(&logon::join(&copy.app, "update-mode"), b"off\n") {
        eprintln!("update-mode : {}", logon::system_message(&e));
    }

    bu::mark(system, r, "off");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("off_not_looked"), "off-opened", 120)?;
    let asked_opened = asked_since(system, from);
    let task = daily_task(system, &copy.update, 120_000)?;
    let pressed = bu::drive_as(system, "press", Some("off_told"), "off-pressed", 120)?;
    r.set(
        "off",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("opened", seen(opened.as_ref())),
            ("asked_opened", asked_opened),
            ("task", task),
            ("pressed", seen(pressed.as_ref())),
            ("asked", asked_since(system, from)),
        ]),
    );

    bu::mark(system, r, "notify");
    let set = bu::drive_as(system, "mode", Some("notify"), "set-notify", 30)?;
    let file = mode_file(system, &copy.app);
    // the next look: the browser started again, and About opened
    let closed = bu::stop_thoron(system)?;
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("tell_only"), "notify-opened", 120)?;
    let task = daily_task(system, &copy.update, 120_000)?;
    r.set(
        "notify",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("restarted", Ps::Bool(closed && started)),
            ("opened", seen(opened.as_ref())),
            ("task", task),
            ("asked", asked_since(system, from)),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    // off, chosen on the page this time: the next look asks nothing again
    bu::mark(system, r, "off_chosen");
    let set = bu::drive_as(system, "mode", Some("off"), "set-off", 30)?;
    let file = mode_file(system, &copy.app);
    let closed = bu::stop_thoron(system)?;
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("off_not_looked"), "off-chosen-opened", 120)?;
    r.set(
        "off_chosen",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("restarted", Ps::Bool(closed && started)),
            ("opened", seen(opened.as_ref())),
            ("asked", asked_since(system, from)),
        ]),
    );

    bu::mark(system, r, "auto");
    let from = served(system).len();
    let set = bu::drive_as(system, "mode", Some("auto"), "set-auto", 30)?;
    let file = mode_file(system, &copy.app);
    let opened = bu::drive_as(system, "look", Some("relaunch"), "auto-opened", 960)?;
    r.set(
        "auto",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("opened", seen(opened.as_ref())),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    bu::mark(system, r, "relaunch");
    let closed = bu::stop_thoron(system)?;
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let running = bu::version_of(system, &copy.exe);
    let after = bu::drive_as(system, "look", Some("up_to_date"), "after", 120)?;
    let closed_again = bu::stop_thoron(system)?;
    r.set(
        "relaunch",
        Ps::ordered([
            ("restarted", Ps::Bool(closed && started)),
            ("running", running),
            ("after", seen(after.as_ref())),
            ("closed", Ps::Bool(closed_again)),
        ]),
    );

    overdue(system, r, &copy, &flags)
}

/// The Sandbox's clock moved [`MOVED_DAYS`] ahead, its time services stopped first so it stays there: the time
/// before and after (ms since 1970), the services' exit codes, and "moved" or why it was not.
fn move_clock(system: &dyn System) -> Step<(i64, Ps, String, i64)> {
    in_sandbox(system)?;
    let before = system.now_ms();
    let stopped = Ps::List(
        TIME_SERVICES
            .iter()
            .map(|service| system.run_quiet("sc.exe", &["stop", service]).map_or(Ps::Null, Ps::Int))
            .collect(),
    );
    let moved = match system.move_clock(MOVED_DAYS * 86_400) {
        Ok(()) => "moved".to_string(),
        Err(e) => logon::system_message(&e),
    };
    Ok((before, stopped, moved, system.now_ms()))
}

/// P3.32: a look with every name refused, first on the Sandbox's own clock (no notice yet), then with the clock
/// moved: each look's line, note and app menu (P3.44), whether the clock stayed moved, and the copy's update.log:
/// whether the lines it gained after the clock moved name the failure, and what a read of it finds that it must
/// not hold (a path, a name, an address). Err: what threw.
fn overdue(system: &dyn System, r: &mut Ps, copy: &Copy, flags: &[String]) -> Step<()> {
    let mut blocked: Vec<String> = flags
        .iter()
        .filter(|flag| !flag.contains("--host-resolver-rules="))
        .cloned()
        .collect();
    blocked.push(BLOCKED_RULES.into());
    let log_path = logon::join(&copy.update, "update.log");
    let read_log = || logon::read_text(system, &log_path).unwrap_or_default();

    bu::mark(system, r, "not_overdue");
    let started = bu::start_thoron(system, &copy.exe, &blocked)?;
    let look = bu::drive_as(system, "look", Some("blocked"), "not-yet-overdue", 120)?;
    let read = menu(system);
    let closed = bu::stop_thoron(system)?;
    r.set(
        "not_overdue",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("closed", Ps::Bool(closed)),
        ]),
    );

    bu::mark(system, r, "overdue");
    // what the look on the moved clock logs comes after these lines
    let log_from = logon::lines_of(&read_log()).len();
    let (before, stopped, moved, after) = move_clock(system)?;
    let started = bu::start_thoron(system, &copy.exe, &blocked)?;
    let look = bu::drive_as(system, "look", Some("blocked"), "overdue", 120)?;
    let after_look = system.now_ms();
    let read = menu(system);
    let closed = bu::stop_thoron(system)?;
    let log = read_log();
    let failed = logon::lines_of(&log)
        .iter()
        .skip(log_from)
        .any(|line| line.contains(LOGGED_FAILURE));
    let root = logon::join(&system.env("LOCALAPPDATA"), "Thoron");
    let found = st::log_problems_of(&log, &root, &system.env("USERNAME"), &system.env("COMPUTERNAME"));
    r.set(
        "overdue",
        Ps::ordered([
            (
                "clock",
                Ps::ordered([
                    ("before", Ps::Int(before)),
                    ("services_stopped", stopped),
                    ("moved", Ps::Str(moved)),
                    ("after", Ps::Int(after)),
                    ("after_look", Ps::Int(after_look)),
                ]),
            ),
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("closed", Ps::Bool(closed)),
            ("update_folder", Ps::Bool(system.exists(&copy.update))),
            ("log_from", Ps::Int(log_from as i64)),
            ("log_lines", Ps::Int(logon::lines_of(&log).len() as i64)),
            ("log_failed", Ps::Bool(failed)),
            ("log_problems", texts(found)),
        ]),
    );
    Ok(())
}

/// The steps of `--metered` (ROADMAP P3.33): Thoron, a build made for tests, started with [`TEST_METERED`]. A build
/// without that hook installs the release, which the findings name. Err: what threw.
fn metered_steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let mut flags = bu::browser_flags(false);
    flags.push(TEST_METERED.into());
    bu::install(system, r, &[], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));
    seed_share(system, &copy.update, 0.0);

    bu::mark(system, r, "look");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("metered"), "metered", 120)?;
    let read = menu(system);
    r.set(
        "look",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );
    r.set("closed", Ps::Bool(bu::stop_thoron(system)?));
    Ok(())
}

/// The steps of `--every-user` (ROADMAP P3.33, P3.32): installed for every user, offered a critical release, then
/// the clock moved. Err: what threw.
fn every_user(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::every_user(system);
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &["--system-level"], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));

    bu::mark(system, r, "look");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("every_user"), "every-user", 120)?;
    let read = menu(system);
    r.set(
        "look",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );
    r.set("closed", Ps::Bool(bu::stop_thoron(system)?));
    overdue(system, r, &copy, &flags)?;
    // its own update folder would be next to its program, where it is not to be made either
    let beside = logon::join(&system.env("ProgramFiles"), r"Thoron\Update");
    r.set("program_update_folder", Ps::Bool(system.exists(&beside)));
    Ok(())
}

/// Copies the `n`th manifest of `--halt` (`in\halt\<n>`) into out\www, where the stand-in serves it in place of
/// in\www. Run only while no look runs: the manifest and its signature are two writes. Err: what threw. out\www is
/// a folder of this PC too (the run's work folder): `bu::signed_folders` names it, so the copy goes with the rest
/// when the run is over.
fn publish(system: &dyn System, n: &str) -> Step<()> {
    let out = logon::inside_path(&["out", "www"]);
    system.make_dirs(&out).map_err(|e| logon::system_message(&e))?;
    let from = logon::inside_path(&["in", "halt", n]);
    for name in ["update.json", "update.json.sig"] {
        let bytes = system
            .read(&logon::join(&from, name))
            .map_err(|e| logon::system_message(&e))?;
        system
            .write_bytes(&logon::join(&out, name), &bytes)
            .map_err(|e| logon::system_message(&e))?;
    }
    Ok(())
}

/// The lines of the update.log at `path` after its first `from`.
fn log_since(system: &dyn System, path: &str, from: usize) -> Vec<String> {
    let log = logon::read_text(system, path).unwrap_or_default();
    logon::lines_of(&log).into_iter().skip(from).collect()
}

/// The steps of `--halt` (ROADMAP P3.29): the newer release offered, then the halt that names the last good
/// release, then the newer release again, then the halt of that. Err: what threw.
fn halt_steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let log = logon::join(&copy.update, "update.log");
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &[], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));
    seed_share(system, &copy.update, 0.0);
    // tell me only, as a person left it, before the first start
    if let Err(e) = system.write_bytes(&logon::join(&copy.app, "update-mode"), b"notify\n") {
        eprintln!("update-mode : {}", logon::system_message(&e));
    }

    bu::mark(system, r, "look");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("tell_only"), "told", 120)?;
    let read = menu(system);
    r.set(
        "look",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    // the browser whose menu offers the release stays open: the look that reads the halt takes the offer away
    bu::mark(system, r, "halted");
    publish(system, "1")?;
    let from = served(system).len();
    let log_from = log_since(system, &log, 0).len();
    let look = bu::drive_as(system, "look", Some("up_to_date"), "halted", 120)?;
    let read = menu(system);
    let told = log_since(system, &log, log_from);
    let auto_from = log_from + told.len();
    let set = bu::drive_as(system, "mode", Some("auto"), "set-auto", 30)?;
    let file = mode_file(system, &copy.app);
    let auto = bu::drive_as(system, "look", Some("up_to_date"), "halted-auto", 120)?;
    r.set(
        "halted",
        Ps::ordered([
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("auto", seen(auto.as_ref())),
            ("asked", asked_since(system, from)),
            ("log", texts(told)),
            ("auto_log", texts(log_since(system, &log, auto_from))),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    bu::mark(system, r, "installed");
    let closed = bu::stop_thoron(system)?;
    publish(system, "2")?;
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("relaunch"), "installed", 960)?;
    let closed_again = bu::stop_thoron(system)?;
    let started_again = bu::start_thoron(system, &copy.exe, &flags)?;
    let running = bu::version_of(system, &copy.exe);
    let after = bu::drive_as(system, "look", Some("up_to_date"), "runs", 120)?;
    r.set(
        "installed",
        Ps::ordered([
            ("restarted", Ps::Bool(closed && started)),
            ("look", seen(look.as_ref())),
            ("relaunched", Ps::Bool(closed_again && started_again)),
            ("running", running),
            ("after", seen(after.as_ref())),
        ]),
    );

    bu::mark(system, r, "halted_version");
    let closed = bu::stop_thoron(system)?;
    publish(system, "3")?;
    let log_from = log_since(system, &log, 0).len();
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("halted"), "halted-version", 120)?;
    let read = menu(system);
    let running = bu::version_of(system, &copy.exe);
    r.set(
        "halted_version",
        Ps::ordered([
            ("restarted", Ps::Bool(closed && started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
            ("running", running),
            ("log", texts(log_since(system, &log, log_from))),
        ]),
    );
    r.set("closed", Ps::Bool(bu::stop_thoron(system)?));
    Ok(())
}

// --- the findings -----------------------------------------------------------------------------------------------

/// `r[path...]`: a finding inside the findings of a step.
fn at<'a>(r: &'a Results, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = r.get(*first)?;
    for key in rest {
        value = value.as_object()?.get(*key)?;
    }
    Some(value)
}

pub(crate) fn text_at(r: &Results, path: &[&str]) -> String {
    at(r, path)
        .filter(|v| !matches!(v, Value::Null))
        .map(py::str)
        .unwrap_or_default()
}

pub(crate) fn texts_at(r: &Results, path: &[&str]) -> Vec<String> {
    list_of(at(r, path))
        .iter()
        .filter(|v| !matches!(v, Value::Null))
        .map(py::str)
        .collect()
}

pub(crate) fn yes_at(r: &Results, path: &[&str]) -> bool {
    matches!(at(r, path), Some(Value::Bool(true)))
}

pub(crate) fn shown(text: &str) -> String {
    thoron_common::python::repr(text)
}

/// `name=value` of an update.log line ("" when it has none).
pub fn log_value<'a>(line: &'a str, name: &str) -> &'a str {
    line.split(' ')
        .find_map(|word| word.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')))
        .unwrap_or_default()
}

/// What the stand-in was asked for: whether the manifest, and whether a package.
fn asked(r: &Results, path: &[&str]) -> (bool, bool) {
    let lines = texts_at(r, path);
    (
        lines.iter().any(|line| line.ends_with("/update.json")),
        lines.iter().any(|line| line.ends_with(".exe")),
    )
}

/// The daily task's run in a mode that does not install: it ended at once, as that mode.
fn task_problems(r: &Results, step: &str, mode: &str, out: &mut Vec<String>) {
    let ended = text_at(r, &[step, "task", "ended"]);
    let as_mode = log_value(&ended, "scheduled") == "yes"
        && log_value(&ended, "exit") == "9"
        && log_value(&ended, "reason") == format!("mode_{mode}");
    if !as_mode {
        out.push(format!(
            "{step}: the daily task did not end as {mode} (schtasks {}, update.log {})",
            text_at(r, &[step, "task", "run"]),
            shown(&ended)
        ));
    }
}

/// The app menu read in `step`: its button named `label` and an item `item`.
fn menu_problems(r: &Results, step: &str, label: &str, item: &str, out: &mut Vec<String>) {
    let buttons = texts_at(r, &[step, "menu", "buttons"]);
    let items = texts_at(r, &[step, "menu", "items"]);
    // "Update" as a word: "Updates not verified" is another notice.
    let named = |b: &String| match label {
        st::MENU_LABEL => st::says_update(b),
        _ => b.contains(label),
    };
    if !buttons.iter().any(named) || !items.iter().any(|i| i.contains(item)) {
        out.push(format!(
            "{step}, menu: no button {} with the item {} (buttons {}, items {}, notes {})",
            shown(label),
            shown(item),
            thoron_common::python::list(&buttons),
            thoron_common::python::list(&items),
            thoron_common::python::list(&texts_at(r, &[step, "menu", "notes"]))
        ));
    }
}

/// A look that tells and installs nothing: no package asked for, no newer folder, no new_thoron.exe.
fn installs_nothing(r: &Results, step: &str, newer: &str, out: &mut Vec<String>) {
    let (_, package) = asked(r, &[step, "asked"]);
    let folders = texts_at(r, &[step, "folders"]);
    if package || folders.iter().any(|f| f == newer) || yes_at(r, &[step, "new_exe"]) {
        out.push(format!(
            "{step}: it installed or downloaded {newer} (asked for {}, folders {})",
            thoron_common::python::list(&texts_at(r, &[step, "asked"])),
            thoron_common::python::list(&folders)
        ));
    }
}

const DAY_MS: i64 = 86_400_000;

/// P3.32: the clock moved and kept there through the look, a look that failed, and the notice on the page and in the
/// app menu (P3.44).
fn overdue_problems(r: &Results, out: &mut Vec<String>) {
    let clock = |key: &str| at(r, &["overdue", "clock", key]).and_then(Value::as_i64);
    let moved = text_at(r, &["overdue", "clock", "moved"]);
    if moved != "moved" {
        out.push(format!("overdue: the clock was not moved ({})", shown(&moved)));
    }
    let gone = |key: &str| match (clock("before"), clock(key)) {
        (Some(before), Some(then)) => then - before >= (MOVED_DAYS - 1) * DAY_MS,
        _ => false,
    };
    if !(gone("after") && gone("after_look")) {
        out.push(format!(
            "overdue: the clock did not stay {MOVED_DAYS} days ahead through the look (before {:?}, after {:?}, \
             after the look {:?})",
            clock("before"),
            clock("after"),
            clock("after_look")
        ));
    }
    let line = text_at(r, &["overdue", "look", "line"]);
    if !says(&line, st::BLOCKED) {
        out.push(format!("overdue: the look did not fail as blocked ({})", shown(&line)));
    }
    let note = text_at(r, &["overdue", "look", "note"]);
    if !says(&note, st::NOTE_OVERDUE) {
        out.push(format!(
            "overdue: no notice since the last verified look ({})",
            shown(&note)
        ));
    }
    menu_problems(r, "overdue", st::OVERDUE_MENU_LABEL, st::OVERDUE_MENU_ITEM, out);
}

/// P3.32: the blocked look before the clock moved failed as blocked, with the date of the last one and no notice
/// yet, on the page or in the app menu (P3.44).
fn not_overdue_problems(r: &Results, out: &mut Vec<String>) {
    let line = text_at(r, &["not_overdue", "look", "line"]);
    if !says(&line, st::BLOCKED) {
        out.push(format!(
            "not_overdue: the look before the clock moved did not fail as blocked ({})",
            shown(&line)
        ));
    }
    let note = text_at(r, &["not_overdue", "look", "note"]);
    if !says(&note, st::NOTE_VERIFIED) || says(&note, st::NOTE_OVERDUE) {
        out.push(format!(
            "not_overdue: a failed look gave the notice before the days had passed ({})",
            shown(&note)
        ));
    }
    let buttons = texts_at(r, &["not_overdue", "menu", "buttons"]);
    if buttons.is_empty() || buttons.iter().any(|b| b.contains(st::OVERDUE_MENU_LABEL)) {
        out.push(format!(
            "not_overdue, menu: its button was not read, or gives the notice before the days had passed ({}, notes {})",
            thoron_common::python::list(&buttons),
            thoron_common::python::list(&texts_at(r, &["not_overdue", "menu", "notes"]))
        ));
    }
}

/// What `--modes` found wrong.
fn modes_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    // off: opening the page asks nothing, the daily task ends at once, Check again looks and only tells
    let opened = text_at(r, &["off", "opened", "line"]);
    if !says(&opened, st::OFF_NOT_LOOKED) {
        out.push(format!(
            "off: opening the page did not say it did not look ({})",
            shown(&opened)
        ));
    }
    let asked_opened = texts_at(r, &["off", "asked_opened"]);
    if !asked_opened.is_empty() {
        out.push(format!(
            "off: opening the page asked for {}",
            thoron_common::python::list(&asked_opened)
        ));
    }
    task_problems(r, "off", "off", out);
    let pressed = text_at(r, &["off", "pressed", "pressed"]);
    let told = text_at(r, &["off", "pressed", "line"]);
    if pressed != "pressed" || !says(&told, st::OFF_TOLD) {
        out.push(format!(
            "off: Check again ({}) did not look and tell ({})",
            shown(&pressed),
            shown(&told)
        ));
    }
    let (manifest, package) = asked(r, &["off", "asked"]);
    if !manifest || package {
        out.push(format!(
            "off: Check again asked for {}, not the manifest only",
            thoron_common::python::list(&texts_at(r, &["off", "asked"]))
        ));
    }
    // tell me, off and automatic: each chosen on the page and written to the mode file
    for (step, mode) in [("notify", "notify"), ("off_chosen", "off"), ("auto", "auto")] {
        let set = text_at(r, &[step, "set", "set"]);
        let file = text_at(r, &[step, "file"]);
        if set != "set" || file != mode {
            out.push(format!(
                "{step}: choosing {mode} on the page ({}) left the file {}",
                shown(&set),
                shown(&file)
            ));
        }
    }
    // off chosen on the page: the next start's look asks nothing
    let line = text_at(r, &["off_chosen", "opened", "line"]);
    let asked_off = texts_at(r, &["off_chosen", "asked"]);
    if !yes_at(r, &["off_chosen", "restarted"]) || !says(&line, st::OFF_NOT_LOOKED) || !asked_off.is_empty() {
        out.push(format!(
            "off_chosen: the next look did not stay off ({}; asked for {})",
            shown(&line),
            thoron_common::python::list(&asked_off)
        ));
    }
    let line = text_at(r, &["notify", "opened", "line"]);
    let switch = text_at(r, &["notify", "opened", "switch"]);
    if !yes_at(r, &["notify", "restarted"]) || !says(&line, st::TELL_ONLY) || switch != "notify" {
        out.push(format!(
            "notify: the next look did not only tell ({}; the switch {})",
            shown(&line),
            shown(&switch)
        ));
    }
    task_problems(r, "notify", "notify", out);
    let (manifest, _) = asked(r, &["notify", "asked"]);
    if !manifest {
        out.push("notify: the next look did not ask for the manifest".into());
    }
    installs_nothing(r, "notify", newer, out);
    // automatic: the look installs
    let line = text_at(r, &["auto", "opened", "line"]);
    let (_, package) = asked(r, &["auto", "asked"]);
    let folders = texts_at(r, &["auto", "folders"]);
    if !asks_relaunch(&line) || !package || !folders.iter().any(|f| f == newer) {
        out.push(format!(
            "auto: the look did not install {newer} ({}; folders {})",
            shown(&line),
            thoron_common::python::list(&folders)
        ));
    }
    if !yes_at(r, &["relaunch", "restarted"]) || text_at(r, &["relaunch", "running"]) != newer {
        out.push(format!(
            "relaunch: thoron.exe is {}, not {newer}",
            shown(&text_at(r, &["relaunch", "running"]))
        ));
    }
    let after = text_at(r, &["relaunch", "after", "line"]);
    let note = text_at(r, &["relaunch", "after", "note"]);
    if !st::up_to_date(&after) || !says(&note, st::NOTE_VERIFIED) {
        out.push(format!(
            "relaunch: the About page said {} with the note {}, not up to date and verified",
            shown(&after),
            shown(&note)
        ));
    }
    // P3.32: no notice from a failed look alone, then the notice once the days have passed, the failure in the
    // log, and nothing in the log that it must not hold
    not_overdue_problems(r, out);
    overdue_problems(r, out);
    if !yes_at(r, &["overdue", "log_failed"]) {
        out.push(format!(
            "overdue: update.log does not name the failure ({})",
            LOGGED_FAILURE.trim()
        ));
    }
    for found in texts_at(r, &["overdue", "log_problems"]) {
        out.push(format!("overdue: {found}"));
    }
}

/// What `--metered` found wrong.
fn metered_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    let line = text_at(r, &["look", "look", "line"]);
    if !says(&line, st::METERED) {
        out.push(format!(
            "look: the line does not wait for a network that isn't metered ({})",
            shown(&line)
        ));
    }
    menu_problems(r, "look", st::MENU_LABEL, st::MENU_ITEM, out);
    installs_nothing(r, "look", newer, out);
}

/// A halted copy's app menu: it was read, its button is not [`st::MENU_LABEL`], and no item offers a release,
/// neither the halted one nor the one the halt names.
fn halt_menu_problems(r: &Results, step: &str, out: &mut Vec<String>) {
    let buttons = texts_at(r, &[step, "menu", "buttons"]);
    let items = texts_at(r, &[step, "menu", "items"]);
    let notes = texts_at(r, &[step, "menu", "notes"]);
    if buttons.is_empty() || items.is_empty() {
        out.push(format!(
            "{step}: the app menu was not read (buttons {}, notes {})",
            thoron_common::python::list(&buttons),
            thoron_common::python::list(&notes)
        ));
        return;
    }
    let labelled = buttons.iter().any(|b| st::says_update(b));
    let offered = items.iter().any(|item| item.contains(" is available"));
    if labelled || offered {
        out.push(format!(
            "{step}: the app menu still offers the update (buttons {}, items {}, notes {})",
            thoron_common::python::list(&buttons),
            thoron_common::python::list(&items),
            thoron_common::python::list(&notes)
        ));
    }
}

/// What `--halt` found wrong.
fn halt_problems(r: &Results, older: &str, newer: &str, out: &mut Vec<String>) {
    for path in [
        &["look", "started"][..],
        &["installed", "restarted"],
        &["installed", "relaunched"],
        &["halted_version", "restarted"],
        &["closed"],
    ] {
        if !yes_at(r, path) {
            out.push(format!("{}: Thoron did not close or start", path.join(", ")));
        }
    }
    // the manifest of a halt was read and its signature was good, not only a line that says so
    let verified = format!(" manifest_verified version={older} ");
    let halt_read = |log: &[String]| log.iter().any(|line| line.contains(&verified));
    let line = text_at(r, &["look", "look", "line"]);
    if !says(&line, st::TELL_ONLY) {
        out.push(format!(
            "look: the line does not say updates are set to tell you only ({})",
            shown(&line)
        ));
    }
    menu_problems(r, "look", st::MENU_LABEL, st::MENU_ITEM, out);
    installs_nothing(r, "look", newer, out);

    for (key, log, which) in [
        ("look", "log", "look after the halt"),
        ("auto", "auto_log", "look after choosing automatic"),
    ] {
        let line = text_at(r, &["halted", key, "line"]);
        if !st::up_to_date(&line) {
            out.push(format!(
                "halted: the {which} did not say it is up to date ({})",
                shown(&line)
            ));
        }
        let log = texts_at(r, &["halted", log]);
        if !halt_read(&log) {
            out.push(format!(
                "halted: update.log does not say that the {which} verified the manifest naming {older} ({})",
                thoron_common::python::list(&log)
            ));
        }
    }
    let set = text_at(r, &["halted", "set", "set"]);
    let file = text_at(r, &["halted", "file"]);
    if set != "set" || file != "auto" {
        out.push(format!(
            "halted: choosing auto on the page ({}) left the file {}",
            shown(&set),
            shown(&file)
        ));
    }
    halt_menu_problems(r, "halted", out);
    installs_nothing(r, "halted", newer, out);

    let line = text_at(r, &["installed", "look", "line"]);
    if !asks_relaunch(&line) {
        out.push(format!(
            "installed: the look did not ask for a relaunch ({})",
            shown(&line)
        ));
    }
    let running = text_at(r, &["installed", "running"]);
    if running != newer {
        out.push(format!("installed: thoron.exe is {}, not {newer}", shown(&running)));
    }
    let after = text_at(r, &["installed", "after", "line"]);
    if !st::up_to_date(&after) {
        out.push(format!(
            "installed: the About page after the relaunch did not say up to date ({})",
            shown(&after)
        ));
    }

    let line = text_at(r, &["halted_version", "look", "line"]);
    if !says(&line, st::HALTED) {
        out.push(format!(
            "halted_version: the line did not say this version is newer than the one on offer ({})",
            shown(&line)
        ));
    }
    halt_menu_problems(r, "halted_version", out);
    let (_, package) = asked(r, &["halted_version", "asked"]);
    if package {
        out.push(format!(
            "halted_version: it asked for a package ({})",
            thoron_common::python::list(&texts_at(r, &["halted_version", "asked"]))
        ));
    }
    if yes_at(r, &["halted_version", "new_exe"]) {
        out.push("halted_version: it made new_thoron.exe".into());
    }
    let running = text_at(r, &["halted_version", "running"]);
    if running != newer {
        out.push(format!(
            "halted_version: thoron.exe is {}, not {newer}",
            shown(&running)
        ));
    }
    let log = texts_at(r, &["halted_version", "log"]);
    let downgrade = log.iter().any(|line| line.contains(" reason=downgrade "));
    if !halt_read(&log) || !downgrade {
        out.push(format!(
            "halted_version: update.log does not say that the manifest naming {older} was verified and refused as a \
             downgrade ({})",
            thoron_common::python::list(&log)
        ));
    }
}

/// What `--every-user` found wrong.
fn every_user_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    // "no switch" counts only on a page that was read
    for step in ["look", "not_overdue", "overdue"] {
        let errors = texts_at(r, &[step, "look", "errors"]);
        if !errors.is_empty() {
            out.push(format!("{step}: the About page was not read ({})", errors.join("; ")));
        }
    }
    let line = text_at(r, &["look", "look", "line"]);
    if !says(&line, st::EVERY_USER) || !says(&line, st::CRITICAL) {
        out.push(format!(
            "look: the line does not say a critical release is for an administrator to install ({})",
            shown(&line)
        ));
    }
    let switch = text_at(r, &["look", "look", "switch"]);
    if !switch.is_empty() {
        out.push(format!(
            "look: a copy for every user shows the mode switch ({})",
            shown(&switch)
        ));
    }
    menu_problems(r, "look", st::MENU_LABEL, st::CRITICAL_MENU_ITEM, out);
    installs_nothing(r, "look", newer, out);
    not_overdue_problems(r, out);
    overdue_problems(r, out);
    if yes_at(r, &["overdue", "update_folder"]) {
        out.push("overdue: a copy for every user made an update folder".into());
    }
    if !matches!(at(r, &["program_update_folder"]), Some(Value::Bool(false))) {
        out.push(format!(
            "overdue: a copy for every user made an update folder in Program Files ({})",
            py::str_of(r.get("program_update_folder"))
        ));
    }
}

/// What a case found wrong.
pub fn problems(r: &Results, case: Case, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the steps stopped: {}", py::str_of(r.get("error"))));
    }
    let installed = text_at(r, &["installed_version"]);
    if installed != older {
        out.push(format!(
            "install: the installed version is {}, not {older}",
            shown(&installed)
        ));
    }
    if !yes_at(r, &["server_running"]) {
        out.push("the stand-in for github.com did not start".into());
    }
    match case {
        Case::Modes => modes_problems(r, newer, &mut out),
        Case::Metered => metered_problems(r, newer, &mut out),
        Case::EveryUser => every_user_problems(r, newer, &mut out),
        Case::Halt => halt_problems(r, older, newer, &mut out),
    }
    out
}

// --- on this PC -------------------------------------------------------------------------------------------------

/// The folders of the three manifests of `--halt`, from the run's work folder with `/` (`in\halt\<n>` in the
/// Sandbox): they are written here and removed when the run is over (`bu::forget_signed`).
pub const HALT_FOLDERS: [&str; 3] = ["in/halt/1", "in/halt/2", "in/halt/3"];

/// The three manifests of `--halt`: the halt of the newer release that in\www names (in\halt\1), the newer release
/// again after that halt (in\halt\2), and the halt of that (in\halt\3). Each is signed with `key`. Err: what threw.
fn halt_manifests(work: &Path, installer: &Path, key: &[u8; 32], older: &str) -> Result<()> {
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).map_err(st::manifest_error)?;
    let now = py::time().floor() as i64;
    let published = now - 60;
    let m1 = std::fs::read(work.join("in/www/update.json"))?;
    let m1_parsed = mf::parse(&m1, &hosts).map_err(st::manifest_error)?;
    // named as a release names it: the file on this PC may have a name no manifest takes
    let variant = bu::variant_of(installer);
    let name = format!("thoron-{older}-{variant}-installer.exe");
    let (good, _) = st::signed_release(
        older,
        bu::packages_named(installer, &name, variant, "installed")?,
        Some(older),
        key,
        bu::OLDER_THORON,
        false,
    )?;
    let sign = |manifest: &[u8]| -> Result<Vec<u8>> {
        mf::sign(manifest, key, &mf::public_key_of(key), &hosts, now).map_err(st::manifest_error)
    };
    let m2 = mf::halt(&m1, &good, published, &hosts, mf::DEFAULT_VALID_DAYS).map_err(st::manifest_error)?;
    let m2_sig = sign(&m2)?;
    let m2_parsed = mf::parse(&m2, &hosts).map_err(st::manifest_error)?;
    let field = |name: &str| m1_parsed.get(name).cloned().unwrap_or(Value::Null);
    let m3 = mf::build(
        &mf::NewManifest {
            channel: field("channel"),
            version: field("version"),
            thoron_version: field("thoron_version"),
            critical: field("critical"),
            min_updater_version: field("min_updater_version"),
            packages: field("packages"),
            published,
            valid_days: mf::DEFAULT_VALID_DAYS,
            previous: Some(&m2_parsed),
        },
        &hosts,
    )
    .map_err(st::manifest_error)?;
    let m3_sig = sign(&m3)?;
    let m4 = mf::halt(&m3, &good, published, &hosts, mf::DEFAULT_VALID_DAYS).map_err(st::manifest_error)?;
    let m4_sig = sign(&m4)?;
    for (folder, (raw, sig)) in HALT_FOLDERS
        .into_iter()
        .zip([(&m2, &m2_sig), (&m3, &m3_sig), (&m4, &m4_sig)])
    {
        let folder = work.join(folder);
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("update.json"), raw)?;
        std::fs::write(folder.join("update.json.sig"), sig)?;
    }
    Ok(())
}

/// [`bu::prepare`] for a case: for `--every-user` the release is critical; for `--halt` the manifests that halt it
/// follow; the Sandbox's configuration is the case's.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    case: Case,
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    older: &str,
    newer: &str,
    tools: Option<&Path>,
) -> Result<()> {
    bu::prepare(installer, newer_installer, work, key, older, newer, tools, false)?;
    if case == Case::EveryUser {
        let package = work.join("in/www").join(format!(
            "thoron-{newer}-{}-installer.exe",
            bu::variant_of(newer_installer)
        ));
        let (raw, sig) = st::signed_release(
            newer,
            bu::packages(&package, bu::variant_of(newer_installer), "installed")?,
            Some(older),
            key,
            bu::NEWER_THORON,
            true,
        )?;
        std::fs::write(work.join("in/www/update.json"), raw)?;
        std::fs::write(work.join("in/www/update.json.sig"), sig)?;
    }
    if case == Case::Halt {
        halt_manifests(work, installer, key, older)?;
    }
    files::write_text(&work.join("thoron-test.wsb"), &bu::wsb(work, case.name()))?;
    Ok(())
}

/// The run of a case in Windows Sandbox: its findings and the two builds (older, newer).
pub fn run(
    case: Case,
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    timeout: f64,
    tools: &Path,
) -> Result<(Results, String, String)> {
    let (older, newer) = bu::versions(installer, newer_installer)?;
    prepare(case, installer, newer_installer, work, key, &older, &newer, Some(tools))?;
    shared::start(&work.join("thoron-test.wsb"))?;
    let found = shared::wait(&work.join("out/results.json"), timeout);
    Ok((found, older, newer))
}

/// The check's lines for a case run: its findings, each problem of `found` ([`problems`], and what the run left
/// behind), and the verdict; the exit status.
pub fn report(r: &Results, case: Case, older: &str, newer: &str, found: &[String], out: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(r.clone()), 1));
    for problem in found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if found.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", found.len())
    };
    let _ = writeln!(
        out,
        "SANDBOX BROWSER UPDATE CHECK ({}, {older} to {newer}): {verdict}",
        case.option()
    );
    u8::from(!found.is_empty())
}
