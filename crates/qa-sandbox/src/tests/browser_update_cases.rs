// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the cases of `sandbox-browser-update-check` beside the update (`--modes`, `--metered`,
//! `--every-user`, `--halt`; ROADMAP P3.26, P3.29, P3.32, P3.33): what they find wrong, and their steps on a fake
//! Sandbox.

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
const OVERDUE_ITEM: &str = "Updates not verified since December 20, 2026";
/// The app menu's button with nothing to say.
const PLAIN_BUTTON: &str = "Thoron";
const METERED_LINE: &str = "Thoron 0.1.2 is available: it downloads once this computer is on a network that isn't \
                            metered.";
const EVERY_USER_LINE: &str = "Important security update. Thoron 0.1.2 is available: this copy is installed for every \
                               user of this computer, so someone with administrator rights installs the update with \
                               Thoron's installer.";
const HALTED_LINE: &str = "This version of Thoron is newer than the release Thoron offers now, for example because it \
                           was halted after its release, so nothing was installed. The fix or the next release comes \
                           through updates.";
/// What update.log gets when the copy on the halted release looks: update_client.cc's lines.
const HALT_TOLD: &str =
    "20261220T120200Z manifest_verified version=160.0.8195.4501 thoron=0.1.1 serial=2 installed=160.0.8195.4501";
const HALT_VERIFIED: &str =
    "20261220T120500Z manifest_verified version=160.0.8195.4501 thoron=0.1.1 serial=1 installed=160.0.8195.4502";
const HALT_REFUSED: &str = "20261220T120500Z cannot_verify version=160.0.8195.4501 thoron=0.1.1 reason=downgrade \
                            installed=160.0.8195.4502";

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
        "not_overdue": {"started": true, "look": {"line": BLOCKED, "note": VERIFIED, "errors": []},
                        "menu": {"buttons": [PLAIN_BUTTON], "items": ["New tab"], "notes": []}, "closed": true},
        "overdue": {"clock": clock(1_000), "started": true, "look": {"line": BLOCKED, "note": OVERDUE},
                    "menu": {"buttons": ["Updates not verified"], "items": ["New tab", OVERDUE_ITEM], "notes": []},
                    "update_folder": true, "log_failed": true, "log_problems": []},
    }))
}

fn metered_found() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true,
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
        "not_overdue": {"started": true, "look": {"line": BLOCKED, "note": VERIFIED, "errors": []},
                        "menu": {"buttons": [PLAIN_BUTTON], "items": ["New tab"], "notes": []}, "closed": true},
        "overdue": {"clock": clock(1_000), "started": true, "look": {"line": BLOCKED, "note": OVERDUE, "errors": []},
                    "menu": {"buttons": ["Updates not verified"], "items": ["New tab", OVERDUE_ITEM], "notes": []},
                    "update_folder": false, "log_failed": false, "log_problems": ["the log is empty"]},
        "program_update_folder": false,
    }))
}

fn halt_found() -> Results {
    object(json!({
        "installed_version": OLDER, "server_running": true,
        "look": {"started": true, "look": {"line": TOLD, "note": "", "switch": "notify"},
                 "menu": {"buttons": ["Update"], "items": ["New tab", "Thoron 0.1.2 is available"], "notes": []},
                 "asked": [MANIFEST], "new_exe": false, "folders": [OLDER]},
        "halted": {"look": {"line": "Thoron is up to date", "note": VERIFIED, "switch": "notify"},
                   "menu": {"buttons": ["Thoron"], "items": ["New tab"], "notes": []},
                   "set": {"set": "set", "last": "Checking for updates", "switch": "auto"},
                   "file": "auto",
                   "auto": {"line": "Thoron is up to date", "note": VERIFIED, "switch": "auto"},
                   "asked": [MANIFEST, MANIFEST], "log": [HALT_TOLD], "auto_log": [HALT_TOLD],
                   "new_exe": false, "folders": [OLDER]},
        "installed": {"restarted": true,
                      "look": {"line": RELAUNCH, "switch": "auto"},
                      "relaunched": true, "running": NEWER,
                      "after": {"line": "Thoron is up to date", "note": VERIFIED, "switch": "auto"}},
        "halted_version": {"restarted": true,
                           "look": {"line": HALTED_LINE, "note": VERIFIED, "switch": "auto"},
                           "menu": {"buttons": ["Thoron"], "items": ["New tab"], "notes": []},
                           "asked": [MANIFEST], "new_exe": false, "folders": [OLDER, NEWER],
                           "running": NEWER,
                           "log": [HALT_VERIFIED, HALT_REFUSED]},
        "closed": true,
    }))
}

fn set(r: &mut Results, path: &[&str], value: Value) {
    let (last, parents) = path.split_last().unwrap();
    let Some((first, rest)) = parents.split_first() else {
        r.insert((*last).into(), value);
        return;
    };
    let mut at = r.get_mut(*first).unwrap();
    for key in rest {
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
    assert_eq!(problems(&halt_found(), Case::Halt, OLDER, NEWER), Vec::<String>::new());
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
        // P3.44: the notice in the app menu, under a label of its own
        (
            &["overdue", "menu", "buttons"],
            json!(["Update"]),
            "overdue, menu: no button 'Updates not verified' with the item 'Updates not verified since '",
        ),
        (
            &["overdue", "menu", "items"],
            json!(["New tab"]),
            "overdue, menu: no button 'Updates not verified' with the item 'Updates not verified since '",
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
        (
            &["not_overdue", "menu", "buttons"],
            json!(["Updates not verified"]),
            "not_overdue, menu: its button was not read, or gives the notice before the days had passed",
        ),
        (
            &["not_overdue", "menu", "buttons"],
            json!([]),
            "not_overdue, menu: its button was not read, or gives the notice before the days had passed",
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
    set(&mut r, &["look", "look", "line"], json!(RELAUNCH));
    set(&mut r, &["look", "menu", "buttons"], json!(["Error"]));
    set(&mut r, &["look", "asked"], json!([MANIFEST, PACKAGE]));
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with("look: the line does not wait for a network that isn't metered"));
    assert!(found[1].starts_with("look, menu: no button 'Update' with the item 'Thoron 0.1.2 is available'"));
    assert!(found[2].starts_with("look: it installed or downloaded"));

    let mut r = every_user_found();
    set(&mut r, &["look", "look", "line"], json!(METERED_LINE));
    set(&mut r, &["look", "look", "switch"], json!("auto"));
    set(&mut r, &["look", "menu", "items"], json!(["Thoron 0.1.2 is available"]));
    set(&mut r, &["overdue", "look", "note"], json!(VERIFIED));
    set(&mut r, &["overdue", "update_folder"], json!(true));
    let found = problems(&r, Case::EveryUser, OLDER, NEWER);
    assert_eq!(found.len(), 5, "{found:?}");
    assert!(found[0].starts_with("look: the line does not say a critical release is for an administrator"));
    assert!(found[1].starts_with("look: a copy for every user shows the mode switch"));
    assert!(
        found[2].starts_with("look, menu: no button 'Update' with the item 'Important security update: Thoron 0.1.2'")
    );
    assert!(found[3].starts_with("overdue: no notice since the last verified look"));
    assert_eq!(found[4], "overdue: a copy for every user made an update folder");
}

#[test]
fn test_what_a_halted_copy_did_wrong_is_named() {
    let cases: Vec<(&[&str], Value, &str)> = vec![
        (
            &["look", "look", "line"],
            json!(RELAUNCH),
            "look: the line does not say updates are set to tell you only",
        ),
        (
            &["look", "menu", "buttons"],
            json!(["Error"]),
            "look, menu: no button 'Update' with the item 'Thoron 0.1.2 is available'",
        ),
        (
            &["look", "asked"],
            json!([MANIFEST, PACKAGE]),
            "look: it installed or downloaded",
        ),
        (
            &["halted", "asked"],
            json!([MANIFEST, PACKAGE]),
            "halted: it installed or downloaded",
        ),
        (
            &["halted", "folders"],
            json!([OLDER, NEWER]),
            "halted: it installed or downloaded",
        ),
        (
            &["halted", "new_exe"],
            json!(true),
            "halted: it installed or downloaded",
        ),
        (
            &["halted", "look", "line"],
            json!("Thoron 0.1.2 is available"),
            "halted: the look after the halt did not say it is up to date",
        ),
        (
            &["halted", "auto", "line"],
            json!(RELAUNCH),
            "halted: the look after choosing automatic did not say it is up to date",
        ),
        (
            &["halted", "file"],
            json!("notify"),
            "halted: choosing auto on the page",
        ),
        (
            &["halted", "menu", "items"],
            json!(["New tab", "Thoron 0.1.2 is available"]),
            "halted: the app menu still offers the update",
        ),
        (
            &["halted", "menu", "buttons"],
            json!([]),
            "halted: the app menu was not read",
        ),
        (
            &["halted", "menu", "items"],
            json!([]),
            "halted: the app menu was not read (buttons ['Thoron']",
        ),
        (
            &["halted", "menu", "buttons"],
            json!(["Update"]),
            "halted: the app menu still offers the update",
        ),
        (
            &["halted", "set", "set"],
            json!("no switch"),
            "halted: choosing auto on the page",
        ),
        (
            &["halted", "log"],
            json!([]),
            "halted: update.log does not say that the look after the halt verified the manifest naming \
             160.0.8195.4501",
        ),
        (
            &["halted", "auto_log"],
            json!([]),
            "halted: update.log does not say that the look after choosing automatic verified the manifest naming \
             160.0.8195.4501",
        ),
        (&["look", "started"], json!(false), "look, started: Thoron did not"),
        (
            &["installed", "restarted"],
            json!(false),
            "installed, restarted: Thoron did not",
        ),
        (
            &["halted_version", "restarted"],
            json!(false),
            "halted_version, restarted: Thoron did not",
        ),
        (&["closed"], json!(false), "closed: Thoron did not"),
        (
            &["installed", "relaunched"],
            json!(false),
            "installed, relaunched: Thoron did not",
        ),
        (
            &["installed", "look", "line"],
            json!(TOLD),
            "installed: the look did not ask for a relaunch",
        ),
        (&["installed", "running"], json!(OLDER), "installed: thoron.exe is"),
        (
            &["installed", "after", "line"],
            json!(RELAUNCH),
            "installed: the About page after the relaunch did not say up to date",
        ),
        (
            &["halted_version", "look", "line"],
            json!("Thoron is up to date"),
            "halted_version: the line did not say this version is newer than the one on offer",
        ),
        (
            &["halted_version", "menu", "items"],
            json!(["Thoron 0.1.1 is available"]),
            "halted_version: the app menu still offers the update",
        ),
        (
            &["halted_version", "menu", "buttons"],
            json!([]),
            "halted_version: the app menu was not read",
        ),
        (
            &["halted_version", "asked"],
            json!([MANIFEST, PACKAGE]),
            "halted_version: it asked for a package",
        ),
        (
            &["halted_version", "new_exe"],
            json!(true),
            "halted_version: it made new_thoron.exe",
        ),
        (
            &["halted_version", "running"],
            json!(OLDER),
            "halted_version: thoron.exe is",
        ),
        (
            &["halted_version", "log"],
            json!([HALT_VERIFIED]),
            "halted_version: update.log does not say that the manifest naming 160.0.8195.4501 was verified",
        ),
        (
            &["halted_version", "log"],
            json!([HALT_VERIFIED.replace(OLDER, NEWER), HALT_REFUSED]),
            "halted_version: update.log does not say that the manifest naming 160.0.8195.4501 was verified",
        ),
    ];
    for (path, value, words) in cases {
        let mut r = halt_found();
        set(&mut r, path, value);
        let found = problems(&r, Case::Halt, OLDER, NEWER);
        assert_eq!(found.len(), 1, "{path:?}: {found:?}");
        assert!(found[0].starts_with(words), "{path:?}: {found:?}");
    }
}

#[test]
fn test_an_every_user_page_that_was_not_read_or_an_update_folder_in_program_files_fails() {
    // "no switch" counts only on a page that was read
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
    r.insert("error".into(), json!("installing thoron took too long"));
    r.insert("installed_version".into(), json!(""));
    r.remove("look");
    let found = problems(&r, Case::Metered, OLDER, NEWER);
    assert_eq!(found[0], "the steps stopped: installing thoron took too long");
    assert_eq!(found[1], format!("install: the installed version is '', not {OLDER}"));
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
    assert!(words_of("halted", HALTED_LINE));
    assert!(!words_of("halted", "Thoron is up to date"));
    assert!(words_of("relaunch", RELAUNCH));
    assert!(words_of("up_to_date", "Thoron is up to date"));
    assert!(!words_of("up_to_date", RELAUNCH));
    assert!(words_of("blocked", BLOCKED));
    assert!(words_of("metered", METERED_LINE));
    assert!(words_of("every_user", EVERY_USER_LINE));
    assert!(words_of(
        "take_up",
        "Thoron 0.1.2 is available: it installs by itself within 48 hours, as copies take a new version in turns; \
         press Check again to install it now."
    ));
    assert!(!words_of("take_up", TOLD));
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
    *s.menu.get_mut() = (vec![PLAIN_BUTTON.into()], vec!["New tab".into()], Vec::new());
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
                overdue_menu(s);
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
    s.on_args.push(("drive-overdue", Box::new(overdue_menu)));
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

/// A look that reads the halt `manifest` and logs it as verified.
fn halt_look(manifest: &'static str, log: String) -> impl Fn(&FakeSystem) {
    move |s: &FakeSystem| {
        assert_eq!(s.text(r"C:\ThoronTest\out\www\update.json").unwrap(), manifest);
        serve(s, MANIFEST);
        let mut text = s.text(&log).unwrap_or_default();
        text.push_str(&format!("{HALT_TOLD}\n"));
        s.put(&log, text.as_bytes());
    }
}

/// A Sandbox where `--halt` does what it should: the copy's folder and update folder, the manifests of in\halt,
/// and each look's answer and log line.
fn halt_sandbox() -> FakeSystem {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let update = format!(r"{local}\Thoron\Update");
    let mut s = sandbox(
        &app,
        vec![
            ("told", json!({"last": TOLD, "note": "", "switch": "notify"})),
            (
                "halted",
                json!({"last": "Thoron is up to date", "note": VERIFIED, "switch": "notify"}),
            ),
            (
                "set-auto",
                json!({"set": "set", "last": "Checking for updates", "switch": "auto"}),
            ),
            (
                "halted-auto",
                json!({"last": "Thoron is up to date", "note": VERIFIED, "switch": "auto"}),
            ),
            ("installed", json!({"last": RELAUNCH, "switch": "auto"})),
            (
                "runs",
                json!({"last": "Thoron is up to date", "note": VERIFIED, "switch": "auto"}),
            ),
            (
                "halted-version",
                json!({"last": HALTED_LINE, "note": VERIFIED, "switch": "auto"}),
            ),
        ],
    );
    *s.menu.borrow_mut() = (vec!["Thoron".into()], vec!["New tab".into()], Vec::new());
    s.menus.borrow_mut().push((
        vec!["Update".into()],
        vec!["New tab".into(), "Thoron 0.1.2 is available".into()],
        Vec::new(),
    ));
    for (n, text) in [("1", "m2"), ("2", "m3"), ("3", "m4")] {
        let dir = format!(r"C:\ThoronTest\in\halt\{n}");
        s.put(&format!(r"{dir}\update.json"), text.as_bytes());
        s.put(&format!(r"{dir}\update.json.sig"), format!("sig {text}").as_bytes());
    }
    let mode_file = format!(r"{app}\update-mode");
    let log = format!(r"{update}\update.log");
    let log_after = log.clone();
    let new_exe = format!(r"{app}\new_thoron.exe");
    let renamed = new_exe.clone();
    let exe = format!(r"{app}\thoron.exe");
    s.on_args.extend([
        (
            "drive-told.json",
            Box::new(|s: &FakeSystem| serve(s, MANIFEST)) as Box<dyn Fn(&FakeSystem)>,
        ),
        ("drive-halted.json", Box::new(halt_look("m2", log.clone()))),
        ("drive-halted-auto.json", Box::new(halt_look("m2", log.clone()))),
        (
            "drive-set-auto.json",
            Box::new(move |s: &FakeSystem| s.put(&mode_file, b"auto\n")),
        ),
        (
            "drive-installed.json",
            Box::new(move |s: &FakeSystem| {
                serve(s, MANIFEST);
                assert_eq!(s.text(r"C:\ThoronTest\out\www\update.json").unwrap(), "m3");
                serve(s, PACKAGE);
                s.put(&format!(r"{app}\{NEWER}\thoron.dll"), b"MZ");
                s.put(&new_exe, b"MZ");
                s.versions.borrow_mut().push((exe.clone(), NEWER.into()));
                let mut text = s.text(&log).unwrap_or_default();
                text.push_str(&format!(
                    "20261220T120300Z installed version={NEWER} reason=update installed={OLDER}\n"
                ));
                s.put(&log, text.as_bytes());
            }),
        ),
        (
            "drive-runs.json",
            Box::new(move |s: &FakeSystem| {
                s.files.borrow_mut().remove(&renamed);
            }),
        ),
        (
            "drive-halted-version.json",
            Box::new(move |s: &FakeSystem| {
                serve(s, MANIFEST);
                let mut text = s.text(&log_after).unwrap_or_default();
                text.push_str(&format!("{HALT_VERIFIED}\n{HALT_REFUSED}\n"));
                s.put(&log_after, text.as_bytes());
            }),
        ),
    ]);
    s
}

#[test]
fn test_every_manifest_the_halt_steps_write_is_in_a_folder_the_run_clears() {
    let s = halt_sandbox();
    assert_eq!(logon(&s, Some("halt"), &mut Vec::new()), 0);
    // out is the one folder of this PC the Sandbox can write to
    let out = r"C:\ThoronTest\out\";
    let written: Vec<String> = done(&s)
        .iter()
        .filter_map(|line| line.strip_prefix("write "))
        .filter(|path| path.starts_with(out))
        .filter(|path| path.rsplit('\\').next().unwrap_or_default().starts_with("update.json"))
        .map(str::to_string)
        .collect();
    // the three manifests of --halt, each with its signature
    assert_eq!(written.len(), 6, "{written:?}");
    let cleared = crate::sandbox_browser_update_check::signed_folders();
    for path in &written {
        let (folder, _) = path.strip_prefix(r"C:\ThoronTest\").unwrap().rsplit_once('\\').unwrap();
        assert!(cleared.contains(&folder.replace('\\', "/").as_str()), "{path}");
    }
}

#[test]
fn test_the_halt_steps_publish_each_manifest_before_the_look_that_reads_it() {
    let s = halt_sandbox();
    assert_eq!(logon(&s, Some("halt"), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(
        problems(&found, Case::Halt, OLDER, NEWER),
        Vec::<String>::new(),
        "{found:?}"
    );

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
            drive("look", "told", "tell_only"),
            drive("look", "halted", "up_to_date"),
            drive("mode", "set-auto", "auto"),
            drive("look", "halted-auto", "up_to_date"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "installed", "relaunch"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "runs", "up_to_date"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
            drive("look", "halted-version", "halted"),
            format!(r#"close 9335 "{}""#, drive_file("close")),
        ]
    );

    // published three times: the first halt into the open browser, the others between a close and the next start
    let exe = format!(r"{}\Thoron\Application\thoron.exe", s.env("LOCALAPPDATA"));
    let events: Vec<&str> = done(&s)
        .iter()
        .filter_map(|line| {
            if line.contains(" drive close ") {
                Some("close")
            } else if line == r"write C:\ThoronTest\out\www\update.json" {
                Some("publish")
            } else if line.starts_with(&format!("start {exe}")) {
                Some("start")
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        events,
        vec!["start", "publish", "close", "publish", "start", "close", "start", "close", "publish", "start", "close"]
    );
    assert_eq!(
        done(&s)
            .iter()
            .filter(|l| *l == r"write C:\ThoronTest\out\www\update.json")
            .count(),
        3
    );
    assert_eq!(
        done(&s)
            .iter()
            .filter(|l| *l == r"write C:\ThoronTest\out\www\update.json.sig")
            .count(),
        3
    );
    assert_eq!(
        done(&s).iter().filter(|l| *l == r"mkdir C:\ThoronTest\out\www").count(),
        3
    );
    assert_eq!(s.text(r"C:\ThoronTest\out\www\update.json").unwrap(), "m4");
    assert_eq!(s.text(r"C:\ThoronTest\out\www\update.json.sig").unwrap(), "sig m4");
    // each look's own line in update.log, not both lines from one of them
    for log in ["log", "auto_log"] {
        assert_eq!(found["halted"][log], json!([HALT_TOLD]), "{log}");
    }

    // update-mode was written before the first start, and the share was 0 before any look
    let first = done(&s)
        .iter()
        .position(|l| l.starts_with(&format!("start {exe}")))
        .unwrap();
    let mode = done(&s)
        .iter()
        .position(|l| *l == format!(r"write {}\Thoron\Application\update-mode", s.env("LOCALAPPDATA")))
        .unwrap();
    assert!(mode < first);
    assert_eq!(
        s.text(&format!(r"{}\Thoron\Update\take-up", s.env("LOCALAPPDATA")))
            .unwrap(),
        "share 0\n"
    );
}

#[test]
fn test_the_metered_steps_tell_a_build_made_for_tests_and_leave_windows_alone() {
    let local = FakeSystem::sandbox().env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let mut s = sandbox(
        &app,
        vec![("metered", json!({"last": METERED_LINE, "note": "", "switch": "auto"}))],
    );
    *s.menu.get_mut() = (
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
    let thoron = starts_of(&s, r"Application\thoron.exe");
    assert!(thoron.len() == 1 && thoron[0].contains(TEST_METERED), "{thoron:?}");
    assert!(done(&s).iter().any(|l| l == "app menu of thoron"));
    assert!(!done(&s).iter().any(|l| l.contains("reg.exe") || l.contains("net.exe")));
}

/// The app menu of a copy whose update information is overdue (P3.44).
fn overdue_menu(s: &FakeSystem) {
    *s.menu.borrow_mut() = (
        vec!["Updates not verified".into()],
        vec!["New tab".into(), OVERDUE_ITEM.into()],
        Vec::new(),
    );
}

fn every_user_sandbox() -> FakeSystem {
    let app = r"C:\Program Files\Thoron\Application";
    let mut s = sandbox(
        app,
        vec![
            ("every-user", json!({"last": EVERY_USER_LINE, "note": "", "switch": ""})),
            (
                "not-yet-overdue",
                json!({"last": BLOCKED, "note": VERIFIED, "switch": ""}),
            ),
            ("overdue", json!({"last": BLOCKED, "note": OVERDUE, "switch": ""})),
        ],
    );
    *s.menu.get_mut() = (
        vec!["Update".into()],
        vec!["Important security update: Thoron 0.1.2".into()],
        Vec::new(),
    );
    s.on_args
        .push(("drive-every-user", Box::new(|s: &FakeSystem| serve(s, MANIFEST))));
    s.on_args.push(("drive-overdue", Box::new(overdue_menu)));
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
fn test_the_halt_case_prepares_four_signed_manifests_and_leaves_the_older_package_out() {
    let temp = Temp::new("halt-manifests");
    let (older_path, newer_path) = (
        temp.path().join("older.exe"),
        temp.path().join("thoron_160_AVX2_installer.exe"),
    );
    std::fs::write(&older_path, b"MZ older").unwrap();
    std::fs::write(&newer_path, b"MZ newer").unwrap();
    let work = temp.path().join("work");
    let key = test_key();
    prepare(Case::Halt, &older_path, &newer_path, &work, &key, OLDER, NEWER, None).unwrap();
    let hosts = thoron_update_manifest::Hosts::new(thoron_update_manifest::DEFAULT_HOSTS).unwrap();
    let public = thoron_update_manifest::public_key_of(&key);
    let read = |folder: &std::path::Path| -> Value {
        let raw = std::fs::read(folder.join("update.json")).unwrap();
        let sig = std::fs::read(folder.join("update.json.sig")).unwrap();
        thoron_update_manifest::verify(&raw, &sig, &public, &hosts).unwrap()
    };
    let m1 = read(&work.join("in/www"));
    let m2 = read(&work.join("in/halt/1"));
    let m3 = read(&work.join("in/halt/2"));
    let m4 = read(&work.join("in/halt/3"));
    let serials: Vec<i64> = [&m1, &m2, &m3, &m4]
        .into_iter()
        .map(|m| m.get("serial").and_then(Value::as_int).unwrap())
        .collect();
    assert!(serials.windows(2).all(|pair| pair[0] < pair[1]), "{serials:?}");
    let versions = [&m1, &m2, &m3, &m4].map(|m| m.get("version").and_then(Value::as_str).unwrap());
    assert_eq!(versions, [NEWER, OLDER, NEWER, OLDER]);
    let packages = |manifest: &Value| manifest.get("packages").cloned().unwrap();
    // under the name a release gives it, whatever the file on this PC is called
    let good = crate::sandbox_browser_update_check::packages_named(
        &older_path,
        &format!("thoron-{OLDER}-win-x64-avx2-installer.exe"),
        "win-x64-avx2",
        "installed",
    )
    .unwrap();
    assert_eq!(packages(&m2), good);
    assert_eq!(packages(&m4), good);
    assert_eq!(packages(&m3), packages(&m1));
    // in/www holds no package of the older version
    for entry in std::fs::read_dir(work.join("in/www")).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(!name.contains(OLDER), "{name}");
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
fn test_a_look_before_the_page_was_drawn_is_no_problem_once_its_line_was_read() {
    // as the drive noted it on the first look at a page that was still being drawn
    let early = r#"line not shown: {"found":false,"based":""}"#;
    let mut errors = vec![json!(early), json!("Runtime.evaluate: no page")];
    let mut r = every_user_found();
    set(&mut r, &["look", "look", "errors"], json!([early]));
    assert_eq!(problems(&r, Case::EveryUser, OLDER, NEWER).len(), 1);
    crate::sandbox_browser_update_check::drop_not_shown(&mut errors);
    assert_eq!(errors, [json!("Runtime.evaluate: no page")]);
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
            "give one of --modes, --metered, --every-user and --halt, not 2",
        ),
        (&["--halt"][..], "--halt needs --installer"),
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
