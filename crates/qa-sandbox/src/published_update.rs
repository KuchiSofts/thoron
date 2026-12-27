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
//!
//! Then the way back (ROADMAP P3.27), pressed on the About page: the copy's own ThoronSetup downloads the older
//! release from GitHub again, installs it and starts it, and the daily task after it leaves the newer one alone. A
//! copy goes back only to a release it has a record of, and one installed by hand from the full installer has none of
//! its first release. So the check puts the record there that ThoronSetup writes, made from that release's manifest.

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
use thoron_qa::{files, py, way_back_page};

use crate::browser_update_cases::{
    daily_task, log_value, mode_file, seed_share, seen, shown, text_at, texts, texts_at, yes_at, Copy,
};
use crate::install_logon::module_version;
use crate::logon::{self, System};
use crate::sandbox_browser_update_check::{self as bu, Step, PROGRAMS};
use crate::sandbox_go_back_check::drive_page;
use crate::update_checks::{self as uc, Hooks};

/// The logon's mode, and the option without its dashes.
pub const MODE: &str = "published";
/// The newest release's manifest, where the browser and ThoronSetup look (`kManifestUrl`).
pub const MANIFEST: &str = "https://github.com/KuchiSofts/thoron/releases/latest/download/update.json";
/// How long the Sandbox's network may take to reach it, in milliseconds.
pub const NETWORK_LIMIT: i64 = 300_000;
/// How long the daily task may take to download the installer (over 200 MB) and install it, in milliseconds.
pub const TASK_LIMIT: i64 = 1_800_000;
/// How long the way back's Setup may take to download the older installer and install it, in milliseconds.
pub const WAY_BACK_LIMIT: i64 = 1_800_000;
/// The whole run's time, in seconds: every step at its own limit fits in it.
pub const TIMEOUT: f64 = 7800.0;
/// The copy's records of the release it runs and of the one before it (`release_record.h`).
pub const INSTALLED_RELEASE: &str = "installed-release";
const PREVIOUS_RELEASE: &str = "previous-release";
/// The way back's name in the results and in its drive's file.
const WAY_BACK: &str = "way-back";
/// What a pass does not show, said with every report.
pub const SHARE_NOTE: &str = "the check set this copy's share of the staged take-up (ROADMAP P3.29): 1 while its \
                              browser ran, so the browser left the release to the daily task, and 0 before the task \
                              ran. A copy nobody touches waits its own share of up to 48 hours first";

/// What the way back's part does not show either.
pub const RECORD_NOTE: &str = "the check wrote the older release's record (installed-release), as ThoronSetup does \
                               when it installs a release. Without it the About page would offer no way back here: a \
                               copy installed by hand from the full installer gets its first one with its second \
                               update";

/// The Sandbox's configuration: thoron-qa's with the network on, and the steps of `--published` at logon.
pub fn wsb(work: &Path) -> String {
    bu::wsb(work, MODE).replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>")
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// The build and the Thoron version GitHub's newest release names, once the network is up. Its signature is not checked here: the copy does
/// that, and this only says what the copy is offered. Err: no answer, or a critical release, for which no copy waits
/// its turn, so the browser would install it before the daily task.
fn offered(system: &dyn System) -> Step<(String, String)> {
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
    Ok((
        py::str_of(manifest.get("version")),
        py::str_of(manifest.get("thoron_version")),
    ))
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
    let (build, thoron) = offered(system)?;
    r.set("offered", Ps::Str(build));
    r.set("offered_thoron", Ps::Str(thoron));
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
    let record = system
        .read(&logon::inside_path(&["in", INSTALLED_RELEASE]))
        .and_then(|record| {
            system.write_bytes(&logon::join(&copy.update, INSTALLED_RELEASE), &record)?;
            Ok(record)
        })
        .map_err(|e| format!("the older release's record: {}", logon::system_message(&e)))?;
    r.set("record", Ps::Str(String::from_utf8_lossy(&record).trim().into()));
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
    if !closed {
        return Err("Thoron did not close, so its way back would not be the only browser of the copy".into());
    }
    way_back(system, &copy, &flags, r)
}

/// The way back pressed on the About page, what ThoronSetup made of it, and the daily task after it.
fn way_back(system: &dyn System, copy: &Copy, flags: &[String], r: &mut Ps) -> Step<()> {
    bu::mark(system, r, "way back");
    let record = |name: &str| {
        logon::read_text(system, &logon::join(&copy.update, name)).map_or(Ps::Null, |text| Ps::Str(text.trim().into()))
    };
    let log =
        || logon::lines_of(&logon::read_text(system, &logon::join(&copy.update, "update.log")).unwrap_or_default());
    let way_back_line = |line: &String| line.contains(" way_back");
    let before = record(PREVIOUS_RELEASE);
    let started = bu::start_thoron(system, &copy.exe, flags)?;
    drive_page(system, WAY_BACK, way_back_page::INSTALLED)?;
    let page = bu::drive_found(system, WAY_BACK).unwrap_or(Ps::Null);
    // a page that was not confirmed starts no Setup
    let confirmed = matches!(page.get("closed"), Some(Ps::Bool(true)));
    let end = system.now_ms() + if confirmed { WAY_BACK_LIMIT } else { 0 };
    let ended = |line: &String| {
        [" way_back_done ", " way_back_failed "]
            .iter()
            .any(|word| line.contains(word))
    };
    while !log().iter().any(ended) && system.now_ms() < end {
        system.sleep(2000);
    }
    // Setup starts Thoron again itself, so without this run's DevTools port
    let window = uc::wait_window(system, if confirmed { 90 } else { 0 });
    system.sleep(20_000);
    let running = running_versions(system);
    let closed = uc::close_browser(system);
    let lines = log();
    // the older version's own line, not the one of its start before the update
    let start = lines
        .iter()
        .skip_while(|line| !(way_back_line(line) && line.contains(" step=installed ")))
        .find(|line| line.contains(" start_good "))
        .map_or(Ps::Null, |line| Ps::Str(line.clone()));
    r.set(
        "way_back",
        Ps::ordered([
            ("previous", before),
            ("started", Ps::Bool(started)),
            ("page", page),
            ("log", texts(lines.into_iter().filter(way_back_line).collect())),
            ("window", Ps::Bool(window)),
            ("start", start),
            ("running", texts(running)),
            ("closed", Ps::Bool(closed)),
            ("version", bu::version_of(system, &copy.exe)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
            ("passed_over", record("passed-over")),
            ("installed_release", record(INSTALLED_RELEASE)),
            ("previous_release", record(PREVIOUS_RELEASE)),
        ]),
    );

    bu::mark(system, r, "task after the way back");
    let task = daily_task(system, &copy.update, 300_000)?;
    r.set("task_after", task);
    r.set("version_after", bu::version_of(system, &copy.exe));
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
    out.extend(way_back_problems(r, older, newer));
    out
}

/// What went wrong on the way back and in the daily task after it.
fn way_back_problems(r: &Results, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    let at = |key: &str| text_at(r, &["way_back", key]);
    let record = text_at(r, &["record"]);
    if record.split(' ').next() != Some(older) || at("previous") != record {
        out.push(format!(
            "way back: after the update the copy's release before is {}, not the one it was given ({})",
            shown(&at("previous")),
            shown(&record)
        ));
    }
    if !yes_at(r, &["way_back", "started"]) {
        out.push("way back: Thoron did not start for it".into());
    }
    let nothing = Value::Null;
    let page = r.get("way_back").and_then(|o| o.get("page")).unwrap_or(&nothing);
    let (new, old) = (
        text_at(r, &["offered_thoron"]),
        record.split(' ').nth(1).unwrap_or_default(),
    );
    out.extend(
        way_back_page::installed_problems(page, &new, old)
            .into_iter()
            .map(|p| format!("way back: {p}")),
    );
    // each line: its time, the event, step=, from=, to=, exit=
    let log = texts_at(r, &["way_back", "log"]);
    let steps: Vec<&str> = log.iter().map(|line| log_value(line, "step")).collect();
    let both = |line: &String| log_value(line, "from") == newer && log_value(line, "to") == older;
    let wanted = [
        "started",
        "downloaded",
        "closed",
        "passed_over",
        "installed",
        "downgrade_version_deleted",
    ];
    if !wanted.iter().all(|step| steps.contains(step)) || steps.last() != Some(&"back") || !log.iter().all(both) {
        out.push(format!(
            "way back: update.log does not say that {older} was downloaded and installed over {newer}: {}",
            thoron_common::python::list(&log)
        ));
    }
    let running = texts_at(r, &["way_back", "running"]);
    if running != [older] || at("version") != older {
        out.push(format!(
            "way back: Thoron runs from {} and thoron.exe is {}, not {older}",
            thoron_common::python::list(&running),
            shown(&at("version"))
        ));
    }
    let folders = texts_at(r, &["way_back", "folders"]);
    if !folders.iter().any(|f| f == older) || folders.iter().any(|f| f == newer) || yes_at(r, &["way_back", "new_exe"])
    {
        out.push(format!(
            "way back: the folders are {} after it (new_thoron.exe: {}), not {older} without {newer}",
            thoron_common::python::list(&folders),
            yes_at(r, &["way_back", "new_exe"])
        ));
    }
    // the older version's first start since it left, so its start guard watches it to its first idle moment
    let start = at("start");
    if !yes_at(r, &["way_back", "window"]) || log_value(&start, "running") != older {
        out.push(format!(
            "way back: Thoron {older} did not come up with a window (its good start in update.log: {})",
            shown(&start)
        ));
    }
    if !yes_at(r, &["way_back", "closed"]) {
        out.push("way back: the Thoron that Setup started did not close when asked".into());
    }
    let (over, now, before) = (at("passed_over"), at("installed_release"), at("previous_release"));
    if over != newer || now != record || !before.is_empty() {
        out.push(format!(
            "way back: the copy's records are passed-over {}, installed-release {} and previous-release {}, not \
             {newer}, the older release and none",
            shown(&over),
            shown(&now),
            shown(&before)
        ));
    }
    let (run, ended) = (text_at(r, &["task_after", "run"]), text_at(r, &["task_after", "ended"]));
    let version = text_at(r, &["version_after"]);
    let left_alone = [
        ("scheduled", "yes"),
        ("exit", "8"),
        ("reason", "passed_over"),
        ("version", newer),
        ("installed", older),
    ]
    .iter()
    .all(|(name, value)| log_value(&ended, name) == *value);
    if run != "0" || !left_alone || version != older {
        out.push(format!(
            "way back: the daily task after it did not pass {newer} over (schtasks {run}, update.log {}, thoron.exe {})",
            shown(&ended),
            shown(&version)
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

/// The line ThoronSetup keeps of the release whose installer this is (`ReleaseRecordText`), from the release's
/// update.json beside it. ValueError: there is none, or it names another installer.
pub fn release_record(installer: &Path, sha256: &str) -> Result<String> {
    let name = installer.file_name().unwrap_or_default().to_string_lossy();
    let file = installer.with_file_name("update.json");
    let text = fs::read_to_string(&file)
        .map_err(|e| Error::Value(format!("no update.json of the release can be read beside {name} ({e})")))?;
    let manifest = py::loads(&text)?;
    let package = manifest
        .get("packages")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|packages| packages.values())
        .filter_map(|package| package.get("installed")?.get("full"))
        .find(|full| full.get("sha256").and_then(Value::as_str) == Some(sha256))
        .ok_or_else(|| {
            Error::Value(format!(
                "the update.json beside {name} does not name its SHA-256 {sha256}"
            ))
        })?;
    let critical = manifest.get("critical") == Some(&Value::Bool(true));
    Ok(format!(
        "{} {} {} {sha256} {} {}\n",
        py::str_of(manifest.get("version")),
        py::str_of(manifest.get("thoron_version")),
        py::str_of(package.get("size")),
        if critical { "critical" } else { "normal" },
        py::str_of(package.get("url"))
    ))
}

/// Why the check cannot judge this pair of releases, or None: its way back is told for two releases of one Chromium
/// major version, from Thoron 0.1.12 on, the first that offers it.
pub fn pair_refusal(record: &str, older: &str, newer: &str) -> Option<String> {
    let numbers = |text: &str| -> Vec<u32> { text.split('.').map_while(|part| part.parse().ok()).collect() };
    if numbers(older).first() != numbers(newer).first() {
        return Some(format!(
            "{older} and {newer} are not of one Chromium major version: the way back then also puts the profile back, \
             which this check does not know"
        ));
    }
    let thoron = record.split(' ').nth(1).unwrap_or_default();
    (numbers(thoron) < vec![0, 1, 12])
        .then(|| format!("Thoron {thoron} has no way back: --installer is 0.1.12 or later"))
}

/// The run in Windows Sandbox: its findings, and the two builds (older, newer). ValueError, before --work is touched
/// or anything started: a Sandbox is open already, a file is not a published one, or [`pair_refusal`].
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
    let record = release_record(installer, &published_sha256(installer)?)?;
    published_sha256(newer_installer)?;
    let (older, newer) = bu::versions(installer, newer_installer)?;
    if let Some(why) = pair_refusal(&record, &older, &newer) {
        return Err(Error::Value(why));
    }
    prepare(installer, &record, work, tools)?;
    let found = uc::run(hooks, work, "thoron-test.wsb", &wsb(work), timeout);
    Ok((found, older, newer))
}

/// The Sandbox's folders: the older installer and its release's record, the script that reads the About page, and
/// the program inside.
pub fn prepare(installer: &Path, record: &str, work: &Path, tools: &Path) -> Result<()> {
    uc::prepare_work(work, tools, &PROGRAMS[..1])?;
    let folder = work.join("in/install");
    fs::create_dir_all(&folder)?;
    files::copy2(installer, &folder.join(installer.file_name().unwrap_or_default()))?;
    // byte for byte: a record with another line end is no record
    fs::write(work.join("in").join(INSTALLED_RELEASE), record)?;
    files::write_text(&work.join("in/read_status.js"), READ_STATUS)?;
    Ok(())
}

/// The check's lines for a run: its findings, each problem, what the check itself set, and the verdict; the exit
/// status.
pub fn report(r: &Results, older: &str, newer: &str, out: &mut dyn Write) -> u8 {
    let found = problems(r, older, newer);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(r.clone()), 1));
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let _ = writeln!(out, "NOTE  {SHARE_NOTE}");
    if r.contains_key("record") {
        let _ = writeln!(out, "NOTE  {RECORD_NOTE}");
    }
    let (verdict, code) = uc::verdict(&found);
    let _ = writeln!(
        out,
        "SANDBOX BROWSER UPDATE CHECK (--{MODE}, {older} to {newer}): {verdict}"
    );
    code
}
