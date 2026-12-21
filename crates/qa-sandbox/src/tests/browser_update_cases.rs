// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the cases of `sandbox-browser-update-check` beside the update (`--modes`, `--metered`,
//! `--every-user`; ROADMAP P3.26, P3.32, P3.33): what they find wrong, and their steps on a fake Sandbox.

use thoron_common::pyjson::{json, Value};
use thoron_qa::about_updater_states_check::test_key;
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::{FakeSystem, SID};
use super::{object, Temp};
use crate::browser_update_cases::*;
use crate::logon::System;
use crate::sandbox_browser_update_check::logon;

const OLDER: &str = "160.0.8195.4501";
const NEWER: &str = "160.0.8195.4502";
const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const SERVED: &str = r"C:\ThoronTest\out\served.txt";
const PIN: &str = "pin-of-the-stand-in";
const MANIFEST: &str = "200 /KuchiSofts/thoron/releases/latest/download/update.json";
const PACKAGE: &str = "200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-installer.exe";
const DAY: i64 = 86_400_000;

const OFF_LINE: &str = "Updates are off, so Thoron didn't look for a new version. Press Check again to look now, or \
                        choose Automatic under Updates below.";
const OFF_TOLD: &str = "Thoron 0.1.2 is available. Updates are off, so it isn't installed: choose Automatic under \
                        Updates below to install it.";
const TOLD: &str = "Thoron 0.1.2 is available. Updates are set to tell you only, so it isn't installed: choose \
                    Automatic under Updates below to install it.";
const RELAUNCH: &str = "Nearly up to date! Relaunch Thoron to finish updating.";
const VERIFIED: &str = "Update information last verified on December 20, 2026.";
const BLOCKED: &str = "Thoron couldn't check for updates. Check your internet connection, then try again \
                       (network_error_105).";
const OVERDUE: &str = "Thoron hasn't been able to verify its update information since December 20, 2026, so it may \
                       be missing security fixes.";
const METERED_LINE: &str = "Thoron 0.1.2 is available: it downloads once this computer is on a network that isn't \
                            metered.";
const EVERY_USER_LINE: &str = "Important security update. Thoron 0.1.2 is available: this copy is installed for every \
                               user of this computer, so someone with administrator rights installs the update with \
                               Thoron's installer.";

fn clock(before: i64) -> Value {
    json!({"before": before, "services_stopped": [0, 0], "moved": "moved", "after": before + 20 * DAY,
           "after_look": before + 20 * DAY + 60_000})
}

fn modes_found() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true,
        "off": {"started": true, "opened": {"line": OFF_LINE, "switch": "off"}, "asked_opened": [],
                "task": {"run": 0, "ended": "20261220T120000Z setup_ended scheduled=yes exit=9 reason=mode_off \
                                             installed=160.0.8195.4501"},
                "pressed": {"line": OFF_TOLD, "pressed": "pressed"}, "asked": [MANIFEST]},
        "notify": {"set": {"set": "set"}, "file": "notify", "restarted": true,
                   "opened": {"line": TOLD, "switch": "notify"},
                   "task": {"run": 0, "ended": "20261220T120100Z setup_ended scheduled=yes exit=9 \
                                                reason=mode_notify installed=160.0.8195.4501"},
                   "asked": [MANIFEST], "folders": [OLDER]},
        "off_chosen": {"set": {"set": "set"}, "file": "off", "restarted": true,
                       "opened": {"line": OFF_LINE, "switch": "off"}, "asked": []},
        "auto": {"set": {"set": "set"}, "file": "auto", "opened": {"line": RELAUNCH}, "asked": [MANIFEST, PACKAGE],
                 "new_exe": true, "folders": [OLDER, NEWER]},
        "relaunch": {"restarted": true, "running": NEWER, "after": {"line": "Thoron is up to date", "note": VERIFIED},
                     "closed": true},
        "not_overdue": {"started": true, "look": {"line": BLOCKED, "note": VERIFIED, "errors": []}, "closed": true},
        "overdue": {"clock": clock(1_000), "started": true, "look": {"line": BLOCKED, "note": OVERDUE},
                    "update_folder": true, "log_failed": true, "log_problems": []},
    }))
}

fn metered_found() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true,
        "cost": {"before": 1, "after": 2},
        "look": {"started": true, "look": {"line": METERED_LINE},
                 "menu": {"buttons": ["Update"], "items": ["New tab", "Thoron 0.1.2 is available"], "notes": []},
                 "asked": [MANIFEST], "new_exe": false, "folders": [OLDER]},
    }))
}

fn every_user_found() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true,
        "look": {"started": true, "look": {"line": EVERY_USER_LINE, "switch": "", "errors": []},
                 "menu": {"buttons": ["Update"], "items": ["Important security update: Thoron 0.1.2"], "notes": []},
                 "asked": [MANIFEST], "new_exe": false, "folders": [OLDER]},
        "not_overdue": {"started": true, "look": {"line": BLOCKED, "note": "", "errors": []}, "closed": true},
        "overdue": {"clock": clock(1_000), "started": true, "look": {"line": BLOCKED, "note": "", "errors": []},
                    "update_folder": false, "log_failed": false, "log_problems": ["the log is empty"]},
        "program_update_folder": false,
    }))
}

fn set(r: &mut Results, path: &[&str], value: Value) {
    let (last, parents) = path.split_last().unwrap();
    let mut at = r.get_mut(parents[0]).unwrap();
    for key in &parents[1..] {
        at = at.as_object_mut().unwrap().get_mut(*key).unwrap();
    }
    at.as_object_mut().unwrap().insert((*last).into(), value);
}

#[test]
fn test_good_runs_of_each_case_pass() {
    assert_eq!(
        problems(&modes_found(), Case::Modes, OLDER, NEWER),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(&metered_found(), Case::Metered, OLDER, NEWER),
        Vec::<String>::new()
    );
    assert_eq!(
        problems(&every_user_found(), Case::EveryUser, OLDER, NEWER),
        Vec::<String>::new()
    );
}

#[test]
fn test_what_each_mode_did_wrong_is_named() {
    let cases: Vec<(&[&str], Value, &str)> = vec![
        (
            &["off", "asked_opened"],
            json!([MANIFEST]),
            "off: opening the page asked for",
        ),
        (
            &["off", "opened", "line"],
            json!(TOLD),
            "off: opening the page did not say it did not look",
        ),
        (
            &["off", "task", "ended"],
            json!("x setup_ended scheduled=yes exit=4 reason=network_error"),
            "off: the daily task did not end as off",
        ),
        (
            &["off", "pressed", "pressed"],
            json!("hidden"),
            "off: Check again ('hidden') did not look and tell",
        ),
        (
            &["off", "asked"],
            json!([MANIFEST, PACKAGE]),
            "off: Check again asked for",
        ),
        (
            &["notify", "file"],
            json!("off"),
            "notify: choosing notify on the page ('set') left the file 'off'",
        ),
        (
            &["off_chosen", "file"],
            json!("notify"),
            "off_chosen: choosing off on the page ('set') left the file 'notify'",
        ),
        (
            &["off_chosen", "asked"],
            json!([MANIFEST]),
            "off_chosen: the next look did not stay off",
        ),
        (
            &["off_chosen", "opened", "line"],
            json!(TOLD),
            "off_chosen: the next look did not stay off",
        ),
        (
            &["notify", "opened", "switch"],
            json!("auto"),
            "notify: the next look did not only tell",
        ),
        (
            &["notify", "task", "ended"],
            json!(""),
            "notify: the daily task did not end as notify",
        ),
        (
            &["notify", "folders"],
            json!([OLDER, NEWER]),
            "notify: it installed or downloaded",
        ),
        (
            &["notify", "restarted"],
            json!(false),
            "notify: the next look did not only tell",
        ),
        (&["auto", "folders"], json!([OLDER]), "auto: the look did not install"),
        (&["relaunch", "running"], json!(OLDER), "relaunch: thoron.exe is"),
        (
            &["relaunch", "after", "note"],
            json!(""),
            "relaunch: the About page said",
        ),
        (
            &["overdue", "look", "note"],
            json!(VERIFIED),
            "overdue: no notice since the last verified look",
        ),
        (
            &["overdue", "log_failed"],
            json!(false),
            "overdue: update.log does not name the failure",
        ),
        (
            &["overdue", "log_problems"],
            json!(["the log holds a path"]),
            "overdue: the log holds a path",
        ),
        (
            &["overdue", "clock", "moved"],
            json!("Access is denied."),
            "overdue: the clock was not moved",
        ),
        (
            &["overdue", "clock", "after_look"],
            json!(2_000),
            "overdue: the clock did not stay 20 days ahead",
        ),
        (
            &["overdue", "look", "line"],
            json!(VERIFIED),
            "overdue: the look did not fail as blocked",
        ),
        // P3.32: a failed look before the days have passed gives no notice
        (
            &["not_overdue", "look", "note"],
            json!(OVERDUE),
            "not_overdue: a failed look gave the notice before the days had passed",
        ),
        (
            &["not_overdue", "look", "note"],
            json!(""),
            "not_overdue: a failed look gave the notice before the days had passed",
        ),
        (
            &["not_overdue", "look", "line"],
            json!(VERIFIED),
            "not_overdue: the look before the clock moved did not fail as blocked",
        ),
    ];
    for (path, value, words) in cases {
        let mut r = modes_found();
        set(&mut r, path, value);
        let found = problems(&r, Case::Modes, OLDER, NEWER);
        assert_eq!(found.len(), 1, "{path:?}: {found:?}");
        assert!(found[0].starts_with(words), "{path:?}: {found:?}");
    }
}

#[test]
fn test_what_a_metered_or_every_user_copy_did_wrong_is_named() {
    let mut r = metered_found();
    set(&mut r, &["cost", "after"], json!(1));
    set(&mut r, &["look", "menu", "buttons"], json!(["Error"]));
    set(&mut r, &["look", "asked"], json!([MANIFEST, PACKAGE]));
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with("metered: the Sandbox's network did not read as metered (cost Some(1))"));
    assert!(found[1].starts_with("menu: no button 'Update' with the item 'Thoron 0.1.2 is available'"));
    assert!(found[2].starts_with("look: it installed or downloaded"));

    let mut r = every_user_found();
    set(&mut r, &["look", "look", "line"], json!(METERED_LINE));
    set(&mut r, &["look", "look", "switch"], json!("auto"));
    set(&mut r, &["look", "menu", "items"], json!(["Thoron 0.1.2 is available"]));
    set(&mut r, &["overdue", "look", "note"], json!(OVERDUE));
    set(&mut r, &["overdue", "update_folder"], json!(true));
    let found = problems(&r, Case::EveryUser, OLDER, NEWER);
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found[0].starts_with("look: the line does not say a critical release is for an administrator"));
    assert!(found[1].starts_with("look: a copy for every user shows the mode switch"));
    assert!(found[2].starts_with("menu: no button 'Update' with the item 'Important security update: Thoron 0.1.2'"));
    assert!(found[3].starts_with("overdue: a copy for every user says its information is overdue"));
    assert_eq!(found[4], "overdue: a copy for every user made an update folder");
}

#[test]
fn test_an_every_user_page_that_was_not_read_or_an_update_folder_in_program_files_fails() {
    // "no notice" and "no switch" count only on a page that was read
    for step in ["look", "not_overdue", "overdue"] {
        let mut r = every_user_found();
        set(&mut r, &[step, "look", "errors"], json!(["Runtime.evaluate: no page"]));
        let found = problems(&r, Case::EveryUser, OLDER, NEWER);
        assert_eq!(
            found,
            [format!(
                "{step}: the About page was not read (Runtime.evaluate: no page)"
            )],
            "{step}"
        );
    }
    // the copy's own update folder would be next to its program, in Program Files
    let mut r = every_user_found();
    r.insert("program_update_folder".into(), json!(true));
    assert_eq!(
        problems(&r, Case::EveryUser, OLDER, NEWER),
        [r"overdue: a copy for every user made an update folder in Program Files (True)"]
    );
    // a run that did not look there does not pass
    let mut r = every_user_found();
    r.remove("program_update_folder");
    assert_eq!(
        problems(&r, Case::EveryUser, OLDER, NEWER),
        [r"overdue: a copy for every user made an update folder in Program Files (None)"]
    );
    // the look before the clock moved gave the notice
    let mut r = every_user_found();
    set(&mut r, &["not_overdue", "look", "note"], json!(OVERDUE));
    assert_eq!(problems(&r, Case::EveryUser, OLDER, NEWER).len(), 1);
}

#[test]
fn test_a_run_that_stopped_or_installed_another_version_fails() {
    let mut r = metered_found();
    r.insert(
        "error".into(),
        json!("the Sandbox's network does not read as metered (cost 1)"),
    );
    r.insert("installed_version".into(), json!(""));
    r.remove("look");
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(
        found[0],
        "the steps stopped: the Sandbox's network does not read as metered (cost 1)"
    );
    assert_eq!(found[1], format!("install: the installed version is '', not {OLDER}"));
}

#[test]
fn test_a_cost_is_metered_as_chromium_reads_it() {
    // NLM_CONNECTION_COST_UNKNOWN, _UNRESTRICTED (with a congestion flag too) are not; _FIXED, _VARIABLE and
    // _UNRESTRICTED | _ROAMING are not unrestricted alone
    assert!(!metered(None));
    assert!(!metered(Some(0)));
    assert!(!metered(Some(1)));
    assert!(!metered(Some(1 | 0x20000)));
    assert!(metered(Some(2)));
    assert!(metered(Some(4)));
    assert!(metered(Some(2 | 0x40000)));
}

#[test]
fn test_a_log_line_gives_its_values() {
    let line = "20261220T120000Z setup_ended scheduled=yes exit=9 reason=mode_notify installed=160.0.8195.4501";
    assert_eq!(log_value(line, "exit"), "9");
    assert_eq!(log_value(line, "reason"), "mode_notify");
    assert_eq!(log_value(line, "installed"), "160.0.8195.4501");
    assert_eq!(log_value(line, "version"), "");
    assert_eq!(log_value(line, "exi"), "");
}

#[test]
fn test_the_words_a_drive_waits_for() {
    assert!(words_of("off_not_looked", OFF_LINE));
    assert!(words_of("off_told", OFF_TOLD));
    assert!(!words_of("off_told", OFF_LINE));
    assert!(words_of("tell_only", TOLD));
    assert!(words_of("relaunch", RELAUNCH));
    assert!(words_of("up_to_date", "Thoron is up to date"));
    assert!(words_of("blocked", BLOCKED));
    assert!(words_of("metered", METERED_LINE));
    assert!(words_of("every_user", EVERY_USER_LINE));
    assert!(!words_of("something else", EVERY_USER_LINE));
}

// --- the steps, on a fake Sandbox ---------------------------------------------------------------------------------

fn drive_file(name: &str) -> String {
    format!(r"C:\ThoronTest\out\drive-{name}.json")
}

/// The lines of the stand-in's log, one more.
fn serve(s: &FakeSystem, line: &str) {
    let mut text = s.text(SERVED).unwrap_or_default();
    text.push_str(line);
    text.push_str("\r\n");
    s.put(SERVED, text.as_bytes());
}

/// A Sandbox where a case does what it should: the installer installs A into `app`, the stand-in serves, each
/// drive finds what `drives` gives it, and `drive close` ends the browser.
fn sandbox(app: &str, drives: Vec<(&str, Value)>) -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    s.env.push(("ProgramFiles", r"C:\Program Files".into()));
    s.put(r"C:\ThoronTest\in\install\thoron-installer.exe", b"MZ");
    s.run_codes.push(("schtasks.exe", 0));
    s.window_programs = vec![r"Application\thoron.exe"];
    s.running_starts = vec![1];
    s.rest = Some(Box::new(|s: &FakeSystem, _url: &str| {
        if s.running("thoron") {
            Ok(json!([{"type": "page", "url": "chrome://newtab/"}]))
        } else {
            Err("Unable to connect to the remote server".into())
        }
    }));
    for (name, seen) in drives {
        s.put(&drive_file(name), thoron_qa::py::compact(&seen).as_bytes());
    }
    let exe = format!(r"{app}\thoron.exe");
    let pin = format!(r"{}\github-spki.txt", s.env("TEMP"));
    let app = app.to_string();
    s.on_args = vec![
        (
            "installer.exe --silent",
            Box::new(move |s: &FakeSystem| {
                s.put(&exe, b"MZ");
                s.put(&format!(r"{app}\{OLDER}\thoron.dll"), b"MZ");
                s.versions.borrow_mut().push((exe.clone(), OLDER.into()));
            }),
        ),
        (
            "serve-github",
            Box::new(move |s: &FakeSystem| s.put(&pin, format!("{PIN}\r\n").as_bytes())),
        ),
        (
            "drive close",
            Box::new(|s: &FakeSystem| {
                s.browsers.set(0);
                s.windows.borrow_mut().clear();
            }),
        ),
    ];
    s
}

fn results(s: &FakeSystem) -> Results {
    let text = s.text(RESULTS).unwrap();
    object(thoron_common::pyjson::loads(text.trim_start_matches('\u{feff}')).unwrap())
}

fn done(s: &FakeSystem) -> Vec<String> {
    s.done.borrow().clone()
}

/// Where `line` is among the steps (it must be there).
fn step(s: &FakeSystem, line: &str) -> usize {
    done(s)
        .iter()
        .position(|l| l == line)
        .unwrap_or_else(|| panic!("no step {line:?}"))
}

fn starts_of(s: &FakeSystem, part: &str) -> Vec<String> {
    done(s)
        .into_iter()
        .filter(|l| l.starts_with("start ") && l.contains(part))
        .collect()
}

/// A Sandbox where `--modes` does what it should: its copy's folder, its update folder, and the Sandbox. Each
/// blocked look logs its failure, as the browser does.
fn modes_sandbox() -> (FakeSystem, String, String) {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let update = format!(r"{local}\Thoron\Update");
    let mut s = sandbox(
        &app,
        vec![
            ("off-opened", json!({"last": OFF_LINE, "note": "", "switch": "off"})),
            (
                "off-pressed",
                json!({"last": OFF_TOLD, "pressed": "pressed", "note": "", "switch": "off"}),
            ),
            ("set-notify", json!({"set": "set", "last": TOLD, "switch": "notify"})),
            ("notify-opened", json!({"last": TOLD, "note": "", "switch": "notify"})),
            ("set-off", json!({"set": "set", "last": TOLD, "switch": "off"})),
            (
                "off-chosen-opened",
                json!({"last": OFF_LINE, "note": "", "switch": "off"}),
            ),
            (
                "set-auto",
                json!({"set": "set", "last": "Checking for updates", "switch": "auto"}),
            ),
            ("auto-opened", json!({"last": RELAUNCH, "switch": "auto"})),
            (
                "after",
                json!({"last": "Thoron is up to date", "note": VERIFIED, "switch": "auto"}),
            ),
            (
                "not-yet-overdue",
                json!({"last": BLOCKED, "note": VERIFIED, "switch": "auto"}),
            ),
            ("overdue", json!({"last": BLOCKED, "note": OVERDUE, "switch": "auto"})),
        ],
    );
    let (mode_file, log, exe) = (
        format!(r"{app}\update-mode"),
        format!(r"{update}\update.log"),
        format!(r"{app}\thoron.exe"),
    );
    let (mode_a, mode_b, mode_c) = (mode_file.clone(), mode_file.clone(), mode_file.clone());
    let (log_a, app_b, exe_b, log_b) = (log.clone(), app.clone(), exe, log.clone());
    s.on_args.extend([
        (
            "drive-set-notify",
            Box::new(move |s: &FakeSystem| s.put(&mode_a, b"notify\n")) as Box<dyn Fn(&FakeSystem)>,
        ),
        (
            "drive-set-auto",
            Box::new(move |s: &FakeSystem| s.put(&mode_b, b"auto\n")),
        ),
        (
            "drive-set-off",
            Box::new(move |s: &FakeSystem| s.put(&mode_c, b"off\n")),
        ),
        ("drive-off-pressed", Box::new(|s: &FakeSystem| serve(s, MANIFEST))),
        ("drive-notify-opened", Box::new(|s: &FakeSystem| serve(s, MANIFEST))),
        (
            "drive-auto-opened",
            Box::new(move |s: &FakeSystem| {
                serve(s, MANIFEST);
                serve(s, PACKAGE);
                s.put(&format!(r"{app_b}\{NEWER}\thoron.dll"), b"MZ");
                s.put(&format!(r"{app_b}\new_thoron.exe"), b"MZ");
                s.versions.borrow_mut().push((exe_b.clone(), NEWER.into()));
            }),
        ),
        (
            // the daily task's Setup reads the mode and ends at once; a failed look is logged on the moved clock
            "schtasks.exe /Run /I",
            Box::new(move |s: &FakeSystem| {
                let mode = s.text(&mode_file).unwrap_or_default();
                let mut text = s.text(&log_a).unwrap_or_default();
                text.push_str(&format!(
                    "20261220T120000Z setup_ended scheduled=yes exit=9 reason=mode_{} installed={OLDER}\n",
                    mode.trim()
                ));
                s.put(&log_a, text.as_bytes());
            }),
        ),
        (
            "drive-not-yet-overdue",
            Box::new(move |s: &FakeSystem| {
                let mut text = s.text(&log_b).unwrap_or_default();
                text.push_str(&format!(
                    "20261220T120200Z failed reason=network_error_105 installed={NEWER}\n"
                ));
                s.put(&log_b, text.as_bytes());
            }),
        ),
        (
            "drive-overdue",
            Box::new(move |s: &FakeSystem| {
                let mut text = s.text(&log).unwrap_or_default();
                text.push_str(&format!(
                    "20270109T120000Z failed reason=network_error_105 installed={NEWER}\n"
                ));
                s.put(&log, text.as_bytes());
            }),
        ),
    ]);
    (s, app, update)
}

#[test]
fn test_the_modes_steps_choose_each_mode_run_the_daily_task_and_move_the_clock() {
    let (s, app, update) = modes_sandbox();
    let before = s.now_ms();
    assert_eq!(logon(&s, Some("modes"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Modes, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );

    // off was the copy's mode before its first start, and the share 0 there before any look
    let first = done(&s)
        .iter()
        .position(|l| l.starts_with(&format!(r"start {app}\thoron.exe")))
        .unwrap();
    assert!(step(&s, &format!(r"write {app}\update-mode")) < first);
    assert_eq!(s.text(&format!(r"{update}\take-up")).unwrap(), "share 0\n");
    // the daily task run twice, as Task Scheduler runs it
    let task = format!("schtasks.exe /Run /I /TN ThoronUpdateTaskUser{SID}");
    assert_eq!(done(&s).iter().filter(|l| **l == task).count(), 2);
    // the drives, each with its words or its mode
    let drives: Vec<String> = starts_of(&s, " drive ")
        .iter()
        .map(|l| {
            l.split(" drive ")
                .nth(1)
                .unwrap()
                .split(" -NoNewWindow")
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    let drive = |what: &str, name: &str, arg: &str| format!(r#"{what} 9335 "{}" {arg}"#, drive_file(name));
    assert_eq!(
        drives,
        vec![
            drive("look", "off-opened", "off_not_looked"),
            drive("press", "off-pressed", "off_told"),
            drive("mode", "set-notify", "notify"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "notify-opened", "tell_only"),
            drive("mode", "set-off", "off"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "off-chosen-opened", "off_not_looked"),
            drive("mode", "set-auto", "auto"),
            drive("look", "auto-opened", "relaunch"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "after", "up_to_date"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "not-yet-overdue", "blocked"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "overdue", "blocked"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
        ]
    );
    // the clock moved 20 days in the Sandbox, its time services stopped first, then the look with every name
    // refused (no way to the stand-in)
    let moved = step(&s, "Set-Date -Adjust 1728000s");
    assert!(step(&s, "sc.exe stop vmictimesync") < moved && step(&s, "sc.exe stop w32time") < moved);
    let thoron = starts_of(&s, r"Application\thoron.exe");
    assert_eq!(thoron.len(), 6);
    assert!(thoron[..4].iter().all(|l| l.contains("MAP github.com 127.0.0.1:4443")));
    for blocked in &thoron[4..] {
        assert!(blocked.contains(r#""--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1""#));
        assert!(!blocked.contains("MAP github.com"));
    }
    // the same blocked look before the clock moved, which gives no notice yet
    let not_yet = done(&s)
        .iter()
        .position(|l| l.contains("drive-not-yet-overdue"))
        .unwrap();
    assert!(not_yet < moved);
    assert_eq!(found["not_overdue"]["look"]["note"], json!(VERIFIED));
    // update.log is read for the failure only after the lines it had before the clock moved
    assert_eq!(found["overdue"]["log_from"], json!(3));
    assert!(found["overdue"]["clock"]["after"].as_i64().unwrap() - before >= 20 * DAY);
    assert_eq!(found["overdue"]["log_problems"], json!([]));
    assert_eq!(found["reached"], json!("overdue"));
}

#[test]
fn test_a_failure_logged_before_the_clock_moved_does_not_count_for_the_overdue_look() {
    let (mut s, _, update) = modes_sandbox();
    // the look on the moved clock logs nothing; a look before the clock moved did
    s.on_args.retain(|(part, _)| *part != "drive-overdue");
    let log = format!(r"{update}\update.log");
    s.on_args.push((
        "drive-after",
        Box::new(move |s: &FakeSystem| {
            let mut text = s.text(&log).unwrap_or_default();
            text.push_str(&format!(
                "20261220T120100Z failed reason=network_error_105 installed={NEWER}\n"
            ));
            s.put(&log, text.as_bytes());
        }),
    ));
    assert_eq!(logon(&s, Some("modes"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Modes, OLDER, NEWER),
        ["overdue: update.log does not name the failure (failed reason=network_error_105)"]
    );
}

#[test]
fn test_the_metered_steps_mark_the_network_and_stop_when_it_does_not_read_metered() {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let mut s = sandbox(
        &app,
        vec![("metered", json!({"last": METERED_LINE, "note": "", "switch": "auto"}))],
    );
    s.registry
        .borrow_mut()
        .insert(format!(r"{INTERFACES}\{{1111}}"), Vec::new());
    s.registry
        .borrow_mut()
        .insert(r"HKLM:\SOFTWARE\Microsoft\DusmSvc\Profiles\{2222}\*".into(), Vec::new());
    s.cost_on_restart = Some(2);
    s.menu = (
        vec!["Update".into()],
        vec!["Thoron 0.1.2 is available".into()],
        Vec::new(),
    );
    s.on_args
        .push(("drive-metered", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Metered, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
    // the daily task off (the network is on), each interface marked, the service started again, the cost read
    // back, all before Thoron starts
    let task = step(
        &s,
        &format!("schtasks.exe /Change /TN ThoronUpdateTaskUser{SID} /Disable"),
    );
    let marked = |interface: &str| {
        step(
            &s,
            &format!(
                r"reg.exe add HKLM\SOFTWARE\Microsoft\DusmSvc\Profiles\{interface}\* /v UserCost /t REG_DWORD /d 2 /f"
            ),
        )
    };
    let (first, second) = (marked("{1111}"), marked("{2222}"));
    let restart = step(&s, "net.exe start DusmSvc");
    let start = done(&s)
        .iter()
        .position(|l| l.starts_with(&format!(r"start {app}\thoron.exe")))
        .unwrap();
    assert!(task < first && first < second && step(&s, "net.exe stop DusmSvc /y") < restart && restart < start);
    assert_eq!(found["cost"]["before"], json!(1));
    assert_eq!(found["cost"]["after"], json!(2));
    assert_eq!(found["cost"]["metered_by"], json!("user cost"));
    let cost = found["cost"].as_object().unwrap();
    assert!(
        !cost.contains_key("after_wcm") && !cost.contains_key("after_media_cost"),
        "{cost:?}"
    );
    assert!(done(&s).iter().any(|l| l == "app menu of thoron"));
    // metered at once: the adapters are left alone
    assert!(!done(&s).iter().any(|l| l.contains("Disable-NetAdapter")));
    let wsb = wsb(std::path::Path::new(r"C:\work"), Case::Metered);
    assert!(wsb.contains("<Networking>Enable</Networking>") && !wsb.contains("<Networking>Disable"));

    // the network is on: a daily task that cannot be switched off ends the steps before the stand-in and Thoron
    let mut s = sandbox(&app, Vec::new());
    s.run_codes.clear();
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        found["error"],
        json!(format!(
            "the daily task ThoronUpdateTaskUser{SID} could not be switched off"
        ))
    );
    assert_eq!(found["task_off"], json!(1));
    assert!(starts_of(&s, "serve-github").is_empty() && starts_of(&s, r"Application\thoron.exe").is_empty());

    // a network that never reads metered: what Windows shows is kept, the adapters go off and on, and the steps
    // end before Thoron starts
    let s = sandbox(&app, Vec::new());
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        found["error"],
        json!("the Sandbox's network does not read as metered (cost 1)")
    );
    assert!(starts_of(&s, r"Application\thoron.exe").is_empty());
    assert_eq!(found["reached"], json!("metered"));
    let cost = &found["cost"];
    assert_eq!((&cost["after_service"], &cost["after"]), (&json!(1), &json!(1)));
    for key in [
        "kept_before",
        "kept_after",
        "network",
        "adapters_again",
        "network_again",
    ] {
        assert!(cost[key].is_string(), "{key}: {cost:?}");
    }
    let cost_map = cost.as_object().unwrap();
    for key in ["wcm", "after_wcm", "media_cost", "media_cost_wcm", "after_media_cost"] {
        assert!(cost_map.contains_key(key), "{key}: {cost:?}");
    }
    assert_eq!(cost["metered_by"], json!(null));
    let shell = |script: &str| step(&s, &format!("powershell.exe -NoProfile -Command {script} 2>&1"));
    assert!(step(&s, "net.exe start DusmSvc") < shell(NETWORK_SHOWN) && shell(NETWORK_SHOWN) < shell(ADAPTERS_AGAIN));
    let script = crate::logon::join(&s.env("TEMP"), MEDIA_COST_FILE);
    let media_cost_step = step(
        &s,
        &format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File {script} 2>&1"),
    );
    assert!(media_cost_step < shell(ADAPTERS_AGAIN));

    // metered only once the adapters came up again: the steps go on to Thoron
    let mut s = sandbox(
        &app,
        vec![("metered", json!({"last": METERED_LINE, "note": "", "switch": "auto"}))],
    );
    s.on_args
        .push(("Disable-NetAdapter", Box::new(|s: &FakeSystem| s.cost.set(Some(2)))));
    s.on_args
        .push(("drive-metered", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    s.menu = (
        vec!["Update".into()],
        vec!["Thoron 0.1.2 is available".into()],
        Vec::new(),
    );
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        (&found["cost"]["after_service"], &found["cost"]["after"]),
        (&json!(1), &json!(2))
    );
    assert_eq!(found["cost"]["metered_by"], json!("adapters"));
    assert_eq!(
        problems(&found, Case::Metered, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
}

#[test]
fn test_the_metered_steps_ask_the_connection_manager_again() {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let mut s = sandbox(
        &app,
        vec![("metered", json!({"last": METERED_LINE, "note": "", "switch": "auto"}))],
    );
    s.menu = (
        vec!["Update".into()],
        vec!["Thoron 0.1.2 is available".into()],
        Vec::new(),
    );
    s.on_args
        .push(("drive-metered", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    s.on_args
        .push(("net.exe start Wcmsvc", Box::new(|s: &FakeSystem| s.cost.set(Some(2)))));
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Metered, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
    assert_eq!(found["cost"]["after_service"], json!(1));
    assert_eq!(found["cost"]["after_wcm"], json!(2));
    assert_eq!(found["cost"]["metered_by"], json!("connection manager"));
    let cost = found["cost"].as_object().unwrap();
    assert!(
        !cost.contains_key("media_cost") && !cost.contains_key("after_media_cost"),
        "{cost:?}"
    );
    let dusm = step(&s, "net.exe start DusmSvc");
    let stop = step(&s, "net.exe stop Wcmsvc /y");
    let start = step(&s, "net.exe start Wcmsvc");
    assert!(dusm < stop && stop < start);
    let script = crate::logon::join(&s.env("TEMP"), MEDIA_COST_FILE);
    assert!(!done(&s).iter().any(|l| l.contains(MEDIA_COST_FILE)), "{:?}", done(&s));
    assert!(s.text(&script).is_none());
    assert!(!done(&s).iter().any(|l| l.contains("Disable-NetAdapter")));
    assert!(!starts_of(&s, r"Application\thoron.exe").is_empty());
}

#[test]
fn test_the_metered_steps_set_the_cost_of_every_ethernet_network() {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let mut s = sandbox(
        &app,
        vec![("metered", json!({"last": METERED_LINE, "note": "", "switch": "auto"}))],
    );
    s.menu = (
        vec!["Update".into()],
        vec!["Thoron 0.1.2 is available".into()],
        Vec::new(),
    );
    s.on_args
        .push(("drive-metered", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    s.on_args
        .push((MEDIA_COST_FILE, Box::new(|s: &FakeSystem| s.cost.set(Some(2)))));
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Metered, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
    let script = crate::logon::join(&s.env("TEMP"), MEDIA_COST_FILE);
    let written = s.text(&script).unwrap();
    // Set-Content writes a CRLF after the text; the script's own line end must stay as it is
    assert_eq!(
        written.trim_start_matches('\u{feff}'),
        format!("{MEDIA_COST_SCRIPT}\r\n")
    );
    assert_eq!(found["cost"]["after_service"], json!(1));
    assert_eq!(found["cost"]["after_wcm"], json!(1));
    assert!(found["cost"]["media_cost"].is_string(), "{:?}", found["cost"]);
    assert_eq!(found["cost"]["after_media_cost"], json!(2));
    assert_eq!(found["cost"]["metered_by"], json!("media cost"));
    // the browser's look records the cost too, so a cost that changed back shows as the Sandbox's
    assert_eq!(found["look"]["cost"], json!(2));
    let dusm = step(&s, "net.exe start DusmSvc");
    let starts: Vec<usize> = done(&s)
        .iter()
        .enumerate()
        .filter(|(_, line)| *line == "net.exe start Wcmsvc")
        .map(|(at, _)| at)
        .collect();
    assert_eq!(starts.len(), 2, "{:?}", done(&s));
    let script_step = step(
        &s,
        &format!("powershell.exe -NoProfile -ExecutionPolicy Bypass -File {script} 2>&1"),
    );
    assert!(dusm < starts[0] && starts[0] < script_step && script_step < starts[1]);
    assert!(!done(&s).iter().any(|l| l.contains("Disable-NetAdapter")));
}

#[test]
fn test_a_media_cost_script_that_cannot_be_written_is_recorded_and_the_steps_go_on() {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let s = sandbox(&app, Vec::new());
    let script = crate::logon::join(&s.env("TEMP"), MEDIA_COST_FILE);
    s.held.borrow_mut().push(script.clone());
    assert_eq!(logon(&s, Some("metered"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        found["error"],
        json!("the Sandbox's network does not read as metered (cost 1)")
    );
    let cost = &found["cost"];
    assert_eq!(
        cost["media_cost"],
        json!(crate::logon::system_message(&std::io::Error::from_raw_os_error(32)))
    );
    assert_eq!(
        (&cost["after_service"], &cost["after_media_cost"]),
        (&json!(1), &json!(1))
    );
    assert!(cost["adapters_again"].is_string(), "{cost:?}");
    assert!(!done(&s).iter().any(|line| line.contains(" -File ")), "{:?}", done(&s));
    let found = problems(&found, Case::Metered, OLDER, NEWER);
    assert!(
        found
            .iter()
            .any(|p| p.ends_with("tried user cost, connection manager, media cost, adapters")),
        "{found:?}"
    );
}

#[test]
fn test_a_metered_problem_names_the_steps_tried() {
    let mut r = metered_found();
    r.insert(
        "cost".into(),
        json!({"before": 1, "after_service": 1, "adapters_again": "", "after": 1}),
    );
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0],
        "metered: the Sandbox's network did not read as metered (cost Some(1)); tried user cost, adapters"
    );
    let mut r = metered_found();
    r.insert(
        "cost".into(),
        json!({
            "before": 1,
            "after_service": 1,
            "wcm": [1, 1],
            "after_wcm": 1,
            "media_cost": "",
            "media_cost_wcm": [1, 1],
            "after_media_cost": 1,
            "adapters_again": "",
            "metered_by": null,
            "after": 1
        }),
    );
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0],
        "metered: the Sandbox's network did not read as metered (cost Some(1)); \
         tried user cost, connection manager, media cost, adapters"
    );
    let mut r = metered_found();
    r.insert("cost".into(), json!({"before": 1, "after": 1}));
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0],
        "metered: the Sandbox's network did not read as metered (cost Some(1)); tried none"
    );
}

#[test]
fn test_the_media_cost_script_sets_ethernet_and_prints_the_key() {
    for words in [
        "DefaultMediaCost",
        "-Name Ethernet -Value 2",
        "RtlAdjustPrivilege",
        "S-1-5-32-544",
    ] {
        assert!(MEDIA_COST_SCRIPT.contains(words), "{words}: {MEDIA_COST_SCRIPT}");
    }
    assert!(MEDIA_COST_SCRIPT.is_ascii(), "{MEDIA_COST_SCRIPT}");
    assert!(
        !MEDIA_COST_SCRIPT.contains('\u{2013}') && !MEDIA_COST_SCRIPT.contains('\u{2014}'),
        "{MEDIA_COST_SCRIPT}"
    );
    for line in MEDIA_COST_SCRIPT.lines() {
        assert!(line.chars().count() <= 120, "{}: {line}", line.chars().count());
    }
}

fn every_user_sandbox() -> FakeSystem {
    let app = r"C:\Program Files\Thoron\Application";
    let mut s = sandbox(
        app,
        vec![
            ("every-user", json!({"last": EVERY_USER_LINE, "note": "", "switch": ""})),
            ("not-yet-overdue", json!({"last": BLOCKED, "note": "", "switch": ""})),
            ("overdue", json!({"last": BLOCKED, "note": "", "switch": ""})),
        ],
    );
    s.menu = (
        vec!["Update".into()],
        vec!["Important security update: Thoron 0.1.2".into()],
        Vec::new(),
    );
    s.on_args
        .push(("drive-every-user", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    s
}

#[test]
fn test_the_every_user_steps_install_for_every_user_and_make_no_update_folder() {
    let s = every_user_sandbox();
    assert_eq!(logon(&s, Some("every-user"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::EveryUser, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );
    let temp = s.env("TEMP");
    assert_eq!(
        starts_of(&s, "installer.exe"),
        vec![format!(
            r"start {temp}\installer.exe --silent --do-not-launch-chrome --system-level"
        )]
    );
    assert_eq!(starts_of(&s, r"Program Files\Thoron\Application\thoron.exe").len(), 3);
    assert!(!done(&s).iter().any(|l| l.contains("take-up") || l.contains("schtasks")));
    assert_eq!(found["overdue"]["update_folder"], json!(false));
    assert_eq!(found["program_update_folder"], json!(false));

    // an update folder next to the program, where a copy for every user keeps none
    let s = every_user_sandbox();
    s.dirs.borrow_mut().push(r"C:\Program Files\Thoron\Update".into());
    assert_eq!(logon(&s, Some("every-user"), &mut Vec::new()), 0);
    assert_eq!(results(&s)["program_update_folder"], json!(true));
}

#[test]
fn test_nothing_changes_windows_outside_the_sandbox() {
    for case in Case::ALL {
        let s = FakeSystem::elsewhere();
        assert_eq!(logon(&s, Some(case.name()), &mut Vec::new()), 2);
        assert!(done(&s).is_empty(), "{case:?}: {:?}", done(&s));
    }
}

#[test]
fn test_every_user_is_offered_a_critical_release_and_the_others_a_normal_one() {
    for case in Case::ALL {
        let temp = Temp::new("cases");
        let (older, newer) = (
            temp.path().join("older.exe"),
            temp.path().join("thoron_160_AVX2_installer.exe"),
        );
        std::fs::write(&older, b"MZ older").unwrap();
        std::fs::write(&newer, b"MZ newer").unwrap();
        let work = temp.path().join("work");
        prepare(case, &older, &newer, &work, &test_key(), OLDER, NEWER, None).unwrap();
        let manifest = thoron_qa::py::loads_bytes(&std::fs::read(work.join("in/www/update.json")).unwrap()).unwrap();
        assert_eq!(manifest["critical"], json!(case == Case::EveryUser), "{case:?}");
        assert_eq!(
            manifest["thoron_version"],
            json!(crate::sandbox_browser_update_check::NEWER_THORON)
        );
        let config = std::fs::read_to_string(work.join("thoron-test.wsb")).unwrap();
        assert!(
            config.contains(&format!("browser-update-logon {}", case.name())),
            "{config}"
        );
    }
}

#[test]
fn test_a_drive_with_its_words_saves_what_threw_for_each_kind() {
    use std::net::TcpListener;
    let temp = Temp::new("drive-with");
    let gone = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = gone.local_addr().unwrap().port();
    drop(gone);
    for (what, arg) in [("look", "tell_only"), ("press", "off_told"), ("mode", "notify")] {
        let mut drive = crate::sandbox_browser_update_check::Drive {
            port,
            read: String::new(),
            app: temp.path().join("app"),
            out: temp.path().join(format!("{what}.json")),
            trace: temp.path().join("trace.txt"),
            served: temp.path().join("served.txt"),
            found: Default::default(),
        };
        // no browser: what threw is noted under the kind of drive, and the file saved
        drive.run_with(what, arg).unwrap();
        let saved: Value = thoron_common::pyjson::loads(&std::fs::read_to_string(&drive.out).unwrap()).unwrap();
        let errors = saved["errors"].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{what}: {saved:?}");
        assert!(
            errors[0].as_str().unwrap().starts_with(&format!("{what}: ")),
            "{saved:?}"
        );
        assert!(
            saved.get("last").is_none() && saved.get("switch").is_none(),
            "{saved:?}"
        );
    }
}

#[test]
fn test_a_case_takes_one_case_an_installer_and_none_of_the_other_options() {
    let run = |args: &[&str]| {
        let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::sandbox_browser_update_check::main(&argv, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap() + &String::from_utf8(err).unwrap())
    };
    let with = |more: &[&str]| {
        let mut args = vec!["--newer", "b.exe", "--work", "w"];
        args.extend_from_slice(more);
        run(&args)
    };
    for (more, words) in [
        (
            &["--modes", "--metered", "--installer", "a.exe"][..],
            "give one of --modes, --metered and --every-user, not 2",
        ),
        (&["--modes", "--portable", "a.zip"][..], "--modes takes no --portable"),
        (
            &["--every-user", "--installer", "a.exe", "--report", "r.json"][..],
            "--every-user takes no --report",
        ),
        (
            &["--metered", "--installer", "a.exe", "--through-ntlm-proxy"][..],
            "--metered takes no --through-ntlm-proxy",
        ),
        (&["--metered"][..], "--metered needs --installer"),
    ] {
        let (code, said) = with(more);
        assert_eq!(code, 2, "{more:?}: {said}");
        assert!(said.contains(words), "{more:?}: {said}");
    }
}
