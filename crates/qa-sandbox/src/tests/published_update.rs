// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `sandbox-browser-update-check --published` (ROADMAP P3.26, P3.27): its steps on a fake Sandbox, what
//! it finds wrong, and what it refuses before a Sandbox is started. None is ever started here.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_qa::sandbox_install_check::Results;

use super::fake_system::{FakeSystem, SID};
use super::{object, Temp};
use crate::logon::System;
use crate::published_update::*;
use crate::sandbox_browser_update_check::{logon, main};
use crate::update_checks::Hooks;

const OLDER: &str = "160.0.8195.4500";
const NEWER: &str = "160.0.8195.8000";
const TOLD: &str = "Thoron 0.1.13 is available. Updates are set to tell you only, so it isn't installed: choose \
                    Automatic under Updates below to install it.";
const WAITS: &str = "Thoron 0.1.13 is available: it installs by itself within 48 hours, as copies take a new version \
                     in turns; press Check again to install it now.";
const RESULTS: &str = r"C:\ThoronTest\out\results.json";
/// The older release's record: its line without the line end.
const RECORD: &str =
    "160.0.8195.4500 0.1.12 5 0123 normal https://github.com/KuchiSofts/thoron/releases/download/a.exe";

fn results(s: &FakeSystem) -> Results {
    let text = s.text(RESULTS).unwrap();
    object(thoron_common::pyjson::loads(text.trim_start_matches('\u{feff}')).unwrap())
}

fn done(s: &FakeSystem) -> Vec<String> {
    s.done.borrow().clone()
}

fn position(s: &FakeSystem, part: &str) -> usize {
    done(s)
        .iter()
        .position(|l| l.contains(part))
        .unwrap_or_else(|| panic!("no step {part:?} in {:?}", done(s)))
}

/// A Sandbox where the run does what it should: the daily task installs the newer build only in `auto`, with a share
/// of 0 and no browser running.
fn sandbox() -> FakeSystem {
    let mut s = FakeSystem::sandbox();
    let local = s.env("LOCALAPPDATA");
    let app = format!(r"{local}\Thoron\Application");
    let update = format!(r"{local}\Thoron\Update");
    let exe = format!(r"{app}\thoron.exe");
    s.put(r"C:\ThoronTest\in\install\thoron-installer.exe", b"MZ");
    s.web_texts = vec![(
        MANIFEST,
        Ok(format!(
            "{{\"critical\": false, \"thoron_version\": \"0.1.13\", \"version\": \"{NEWER}\"}}"
        )),
    )];
    s.put(r"C:\ThoronTest\in\installed-release", format!("{RECORD}\n").as_bytes());
    s.run_codes.push(("schtasks.exe", 0));
    s.window_programs = vec![r"Application\thoron.exe"];
    s.running_starts = vec![1];
    s.command_lines
        .borrow_mut()
        .push(("thoron.exe", 4000, "thoron.exe".into()));
    s.rest = Some(Box::new(|s: &FakeSystem, _url: &str| {
        if s.running("thoron") {
            Ok(json!([{"type": "page", "url": "chrome://newtab/"}]))
        } else {
            Err("Unable to connect to the remote server".into())
        }
    }));
    for (name, seen) in [
        ("told", json!({"last": TOLD, "switch": "notify"})),
        (
            "set-auto",
            json!({"set": "set", "last": "Checking for updates", "switch": "auto"}),
        ),
        ("waits", json!({"last": WAITS, "switch": "auto"})),
        ("after", json!({"last": "Thoron is up to date", "switch": "auto"})),
        (
            "way-back",
            thoron_qa::way_back_page::installed_as_wanted("0.1.13", "0.1.12"),
        ),
    ] {
        s.put(
            &format!(r"C:\ThoronTest\out\drive-{name}.json"),
            thoron_qa::py::compact(&seen).as_bytes(),
        );
    }
    let (app_a, exe_a) = (app.clone(), exe.clone());
    let mode = format!(r"{app}\update-mode");
    let mode_a = mode.clone();
    let (app_b, exe_b, update_b) = (app.clone(), exe.clone(), update.clone());
    // the way back confirmed: the browser closes, Setup installs the older release and starts it
    let go_back = move |s: &FakeSystem| {
        let file = |name: &str| format!(r"{update_b}\{name}");
        let record = s.text(&file("previous-release")).unwrap();
        s.put(&file("installed-release"), record.as_bytes());
        s.files.borrow_mut().remove(&file("previous-release"));
        s.put(&file("passed-over"), NEWER.as_bytes());
        s.modules.borrow_mut().clear();
        s.modules.borrow_mut().push(format!(r"{app_b}\{OLDER}\chrome.dll"));
        s.files.borrow_mut().remove(&format!(r"{app_b}\{NEWER}\chrome.dll"));
        s.versions.borrow_mut().retain(|(file, _)| *file != exe_b);
        s.versions.borrow_mut().push((exe_b.clone(), OLDER.into()));
        let mut log = s.text(&file("update.log")).unwrap();
        for step in [
            "started",
            "downloaded",
            "closed",
            "passed_over",
            "installed",
            "downgrade_version_deleted",
        ] {
            log += &format!("20261225T000100Z way_back step={step} from={NEWER} to={OLDER}\n");
        }
        log += &format!("20261225T000200Z way_back_done step=back from={NEWER} to={OLDER} exit=0\n");
        log += &format!("20261225T000210Z start_good running={OLDER} crashed=0\n");
        s.put(&file("update.log"), log.as_bytes());
    };
    s.on_args = vec![
        (
            "installer.exe --silent",
            Box::new(move |s: &FakeSystem| {
                s.put(&exe_a, b"MZ");
                s.put(&format!(r"{app_a}\{OLDER}\chrome.dll"), b"MZ");
                s.versions.borrow_mut().push((exe_a.clone(), OLDER.into()));
            }),
        ),
        (
            "drive-set-auto",
            Box::new(move |s: &FakeSystem| s.put(&mode_a, b"auto\n")),
        ),
        (
            "drive close",
            Box::new(|s: &FakeSystem| {
                s.browsers.set(0);
                s.windows.borrow_mut().clear();
            }),
        ),
        (
            "schtasks.exe /Run /I",
            Box::new(move |s: &FakeSystem| {
                assert!(!s.running("thoron"), "the browser runs beside the daily task");
                let file = |name: &str| format!(r"{update}\{name}");
                let ended = if s.text(&file("passed-over")).as_deref() == Some(NEWER) {
                    format!("exit=8 reason=passed_over version={NEWER} installed={OLDER}")
                } else if s.text(&mode).as_deref() != Some("auto\n") {
                    format!("exit=9 reason=mode_notify installed={OLDER}")
                } else if s.text(&format!(r"{update}\take-up")).as_deref() != Some("share 0\n") {
                    format!("exit=11 reason=take_up version={NEWER} installed={OLDER}")
                } else {
                    let dll = format!(r"{app}\{NEWER}\chrome.dll");
                    s.put(&dll, b"MZ");
                    s.modules.borrow_mut().push(dll);
                    s.versions.borrow_mut().retain(|(file, _)| *file != exe);
                    s.versions.borrow_mut().push((exe.clone(), NEWER.into()));
                    let record = s
                        .text(&file("installed-release"))
                        .expect("no record of the older release");
                    s.put(&file("previous-release"), record.as_bytes());
                    s.put(&file("installed-release"), b"the newer release's\n");
                    format!("exit=0 reason=installed version={NEWER} installed={OLDER}")
                };
                let log = s.text(&file("update.log")).unwrap_or_default();
                s.put(
                    &file("update.log"),
                    format!("{log}20261225T000000Z setup_ended scheduled=yes {ended}\n").as_bytes(),
                );
            }),
        ),
        ("go-back-drive installed", Box::new(go_back)),
    ];
    s
}

#[test]
fn test_automatic_is_chosen_thoron_closed_and_the_daily_task_installs() {
    let s = sandbox();
    assert_eq!(logon(&s, Some(MODE), &mut Vec::new()), 0);
    let found = results(&s);
    assert_eq!(problems(&found, OLDER, NEWER), Vec::<String>::new(), "{found:?}");
    let update = format!(r"{}\Thoron\Update", s.env("LOCALAPPDATA"));
    // the task run once, after Thoron closed, with a share of 0 by then
    let task = format!("schtasks.exe /Run /I /TN ThoronUpdateTaskUser{SID}");
    assert_eq!(done(&s).iter().filter(|l| **l == task).count(), 2);
    assert!(position(&s, "drive-waits") < position(&s, "drive close"));
    assert!(position(&s, "drive close") < position(&s, &task));
    assert_eq!(s.text(&format!(r"{update}\take-up")).unwrap(), "share 0\n");
    // the real releases: no stand-in, no name rule, no certificate
    let starts: Vec<String> = done(&s)
        .into_iter()
        .filter(|l| l.starts_with("start ") && l.contains(r"Application\thoron.exe"))
        .collect();
    assert_eq!(starts.len(), 3);
    for start in starts {
        assert!(
            !start.contains("host-resolver-rules") && !start.contains("certificate"),
            "{start}"
        );
    }
    assert!(!done(&s).iter().any(|l| l.contains("serve-github")));
    // the way back is pressed after that, and the task run once more after it
    let last_task = done(&s).iter().rposition(|l| *l == task).unwrap();
    assert!(position(&s, "drive-after") < position(&s, "go-back-drive installed"));
    assert!(position(&s, "go-back-drive installed") < last_task);
    assert_eq!(found["reached"], json!("task after the way back"));
}

#[test]
fn test_a_network_that_never_comes_or_a_critical_release_installs_nothing() {
    let mut s = sandbox();
    s.web_texts.clear();
    assert_eq!(logon(&s, Some(MODE), &mut Vec::new()), 0);
    let error = results(&s)["error"].as_str().unwrap().to_string();
    assert!(error.contains("GitHub's newest release was not read"), "{error}");
    let mut s = sandbox();
    s.web_texts = vec![(
        MANIFEST,
        Ok(format!("{{\"critical\": true, \"version\": \"{NEWER}\"}}")),
    )];
    assert_eq!(logon(&s, Some(MODE), &mut Vec::new()), 0);
    let error = results(&s)["error"].as_str().unwrap().to_string();
    assert!(error.contains("critical"), "{error}");
    assert!(!done(&s).iter().any(|l| l.contains("--silent")));
}

#[test]
fn test_a_browser_that_does_not_close_stops_the_check_before_the_task() {
    let mut s = sandbox();
    s.on_args.retain(|(part, _)| *part != "drive close");
    assert_eq!(logon(&s, Some(MODE), &mut Vec::new()), 0);
    assert!(results(&s)["error"].as_str().unwrap().contains("did not close"));
    assert!(!done(&s).iter().any(|l| l.contains("schtasks.exe /Run")));
}

#[test]
fn test_what_went_wrong_is_named() {
    let s = sandbox();
    logon(&s, Some(MODE), &mut Vec::new());
    let good = results(&s);
    let ended = |text: &str| json!(format!("x setup_ended scheduled=yes {text}"));
    for (path, value, words) in [
        (&["offered"][..], json!("160.0.8195.9000"), "GitHub's newest release is"),
        (&["installed_version"], json!(""), "install: the installed version"),
        (&["page", "closed"], json!(false), "page: Thoron did not start"),
        (
            &["page", "opened", "line"],
            json!(WAITS),
            "page: set to tell, the About page",
        ),
        (&["page", "file"], json!("notify"), "page: choosing Automatic"),
        (
            &["page", "waits", "line"],
            json!("Relaunch Thoron"),
            "did not leave the release",
        ),
        // the browser took the release first: the newer version then runs, and this must not pass for the task's work
        (
            &["page", "folders"],
            json!([OLDER, NEWER]),
            "the browser installed the release itself",
        ),
        (
            &["page", "new_exe"],
            json!(true),
            "the browser installed the release itself",
        ),
        (
            &["task", "ended"],
            ended(&format!("exit=8 reason=up_to_date version={NEWER} installed={NEWER}")),
            "task: the daily task did not install",
        ),
        (&["task", "ended"], json!(""), "task: the daily task did not install"),
        (&["task", "run"], json!(1), "(schtasks 1,"),
        (&["after_task", "version"], json!(OLDER), "task: thoron.exe is"),
        (&["next", "closed"], json!(false), "next start: Thoron did not start"),
        (&["next", "running"], json!([OLDER]), "next start: Thoron runs from"),
        (
            &["next", "after", "line"],
            json!(TOLD),
            "next start: the About page said",
        ),
    ] {
        let mut r = good.clone();
        let mut at: &mut Value = r.get_mut(path[0]).unwrap();
        for key in &path[1..] {
            at = &mut at[*key];
        }
        *at = value;
        let found = problems(&r, OLDER, NEWER);
        assert_eq!(found.len(), 1, "{path:?}: {found:?}");
        assert!(found[0].contains(words), "{path:?}: {found:?}");
    }
    let mut out = Vec::new();
    assert_eq!(report(&good, OLDER, NEWER, &mut out), 0);
    let said = String::from_utf8(out).unwrap();
    assert!(said.contains(SHARE_NOTE) && said.contains(RECORD_NOTE), "{said}");
    assert!(
        said.ends_with(&format!("(--published, {OLDER} to {NEWER}): PASSED\n")),
        "{said}"
    );
}

/// The way back's own findings: each thing that can go wrong is named, and only it.
#[test]
fn test_what_went_wrong_on_the_way_back_is_named() {
    let s = sandbox();
    logon(&s, Some(MODE), &mut Vec::new());
    let good = results(&s);
    let line = |step: &str, to: &str| format!("x way_back step={step} from={NEWER} to={to}");
    let log = |steps: &[&str]| json!(steps.iter().map(|step| line(step, OLDER)).collect::<Vec<_>>());
    let back = &["way_back"][..];
    for (path, value, words) in [
        (
            &["way_back", "previous"][..],
            json!(null),
            "the copy's release before is",
        ),
        (&["way_back", "started"], json!(false), "did not start for it"),
        (&["way_back", "page", "closed"], json!(false), "did not close after"),
        (&["way_back", "page", "page", "label"], json!(""), "page: label is"),
        (
            &["way_back", "page", "warning", "body"],
            json!("Go"),
            "warning: body is",
        ),
        (&["way_back", "log"], json!([]), "update.log does not say"),
        (
            &["way_back", "log"],
            log(&["started", "download_failed"]),
            "update.log does not say",
        ),
        // the newer version's folder was left
        (
            &["way_back", "log"],
            log(&[
                "started",
                "downloaded",
                "closed",
                "passed_over",
                "installed",
                "downgrade_version_left",
                "back",
            ]),
            "update.log does not say",
        ),
        (&["way_back", "folders"], json!([OLDER, NEWER]), "the folders are"),
        (&["way_back", "folders"], json!([]), "the folders are"),
        (&["way_back", "new_exe"], json!(true), "the folders are"),
        // an error box is a window that closes too, but no good start
        (&["way_back", "start"], json!(null), "did not come up with a window"),
        (
            &["way_back", "start"],
            json!(format!("x start_good running={NEWER} crashed=0")),
            "did not come up with a window",
        ),
        (&["way_back", "window"], json!(false), "did not come up with a window"),
        (
            &["way_back", "log"],
            log(&[
                "started",
                "downloaded",
                "closed",
                "passed_over",
                "installed",
                "install_failed",
            ]),
            "update.log does not say",
        ),
        (&["way_back", "running"], json!([NEWER]), "Thoron runs from"),
        (&["way_back", "running"], json!([OLDER, NEWER]), "Thoron runs from"),
        (&["way_back", "version"], json!(NEWER), "thoron.exe is"),
        (&["way_back", "closed"], json!(false), "did not close when asked"),
        (&["way_back", "passed_over"], json!(null), "records are passed-over ''"),
        (&["way_back", "installed_release"], json!("x"), "installed-release 'x'"),
        (&["way_back", "previous_release"], json!(RECORD), "and none"),
        (
            &["task_after", "ended"],
            json!(format!(
                "x setup_ended scheduled=yes exit=0 reason=installed version={NEWER}"
            )),
            "did not pass",
        ),
        (
            &["task_after", "ended"],
            json!(format!(
                "x setup_ended scheduled=no exit=8 reason=passed_over version={NEWER} installed={OLDER}"
            )),
            "did not pass",
        ),
        (&["version_after"], json!(NEWER), "did not pass"),
    ] {
        let mut r = good.clone();
        let mut at: &mut Value = r.get_mut(path[0]).unwrap();
        for key in &path[1..] {
            at = &mut at[*key];
        }
        *at = value;
        let found = problems(&r, OLDER, NEWER);
        assert_eq!(found.len(), 1, "{path:?}: {found:?}");
        assert!(found[0].contains(words), "{path:?}: {found:?}");
    }
    // a run that never came to it does not pass, and one that never wrote the record says nothing of it
    let mut r = good;
    r.remove(back[0]);
    assert!(problems(&r, OLDER, NEWER).len() > 5);
    r.remove("record");
    let mut out = Vec::new();
    assert_eq!(report(&r, OLDER, NEWER, &mut out), 1);
    assert!(!String::from_utf8(out).unwrap().contains(RECORD_NOTE));
}

/// The two releases are of one major version, and the older one has a way back at all.
#[test]
fn test_a_pair_the_way_back_cannot_be_judged_for_is_refused() {
    assert_eq!(pair_refusal(RECORD, OLDER, NEWER), None);
    let said = pair_refusal(RECORD, OLDER, "161.0.8300.8000").unwrap();
    assert!(said.contains("not of one Chromium major version"), "{said}");
    for (thoron, refused) in [("0.1.9", true), ("0.1.11", true), ("0.1.13", false), ("0.2.0", false)] {
        let record = RECORD.replace("0.1.12", thoron);
        assert_eq!(pair_refusal(&record, OLDER, NEWER).is_some(), refused, "{thoron}");
    }
}

/// A page whose way back was not confirmed starts no Setup, so nothing is waited for.
#[test]
fn test_a_way_back_that_was_not_confirmed_is_not_waited_for() {
    let mut s = sandbox();
    s.on_args.retain(|(part, _)| *part != "go-back-drive installed");
    s.put(
        r"C:\ThoronTest\out\drive-way-back.json",
        b"{\"error\": \"RuntimeError: nothing to press\"}",
    );
    let from = s.now_ms();
    assert_eq!(logon(&s, Some(MODE), &mut Vec::new()), 0);
    assert!(s.now_ms() - from < WAY_BACK_LIMIT, "{} ms", s.now_ms() - from);
    let found = problems(&results(&s), OLDER, NEWER);
    assert!(found.iter().any(|p| p.contains("the page's run stopped")), "{found:?}");
}

/// A release folder with one installer and its SHA256SUMS.
fn release(temp: &Temp, name: &str) -> PathBuf {
    let folder = temp.path().join(name);
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("thoron-win-x64-avx2-installer.exe");
    fs::write(&file, name).unwrap();
    let sum = thoron_common::sha256::hex(&thoron_common::sha256::digest(name.as_bytes()));
    fs::write(
        folder.join("SHA256SUMS"),
        format!("{sum}  thoron-win-x64-avx2-installer.exe\n"),
    )
    .unwrap();
    let full = json!({"sha256": sum, "size": name.len(), "url": "https://github.com/KuchiSofts/thoron/a.exe"});
    let manifest = json!({"version": OLDER, "thoron_version": "0.1.11", "critical": false,
        "packages": {"win-x64-sse4": {"portable": {}}, "win-x64-avx2": {"installed": {"full": full}}}});
    fs::write(folder.join("update.json"), thoron_qa::py::compact(&manifest)).unwrap();
    file
}

#[test]
fn test_only_a_file_its_release_names_is_taken() {
    let temp = Temp::new("published-sums");
    let file = release(&temp, "older");
    assert_eq!(published_sha256(&file).unwrap().len(), 64);
    fs::write(&file, "built again").unwrap();
    let said = published_sha256(&file).unwrap_err().to_string();
    assert!(said.contains("is not the published file"), "{said}");
    fs::remove_file(file.with_file_name("SHA256SUMS")).unwrap();
    let said = published_sha256(&file).unwrap_err().to_string();
    assert!(said.contains("no SHA256SUMS"), "{said}");
}

/// The record is the one line ThoronSetup reads: `ReleaseRecordText` of release_record.cc.
#[test]
fn test_the_older_release_s_record_is_made_from_its_manifest() {
    let temp = Temp::new("published-record");
    let file = release(&temp, "older");
    let sum = published_sha256(&file).unwrap();
    assert_eq!(
        release_record(&file, &sum).unwrap(),
        format!("{OLDER} 0.1.11 5 {sum} normal https://github.com/KuchiSofts/thoron/a.exe\n")
    );
    let said = release_record(&file, "00").unwrap_err().to_string();
    assert!(said.contains("does not name its SHA-256 00"), "{said}");
    fs::remove_file(file.with_file_name("update.json")).unwrap();
    let said = release_record(&file, &sum).unwrap_err().to_string();
    assert!(said.contains("no update.json"), "{said}");
}

#[test]
fn test_a_sandbox_that_is_open_is_left_alone_and_the_work_folder_with_it() {
    let temp = Temp::new("published-open");
    let work = temp.path().join("work");
    fs::create_dir_all(work.join("out")).unwrap();
    fs::write(work.join("out/results.json"), "{}").unwrap();
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"MZ").unwrap();
    let calls = Cell::new(0);
    let start = |_: &Path| -> io::Result<()> {
        calls.set(calls.get() + 1);
        Ok(())
    };
    let close = || calls.set(calls.get() + 1);
    let hooks = Hooks {
        sandbox,
        sandbox_running: &|| true,
        start: &start,
        close: &close,
    };
    let (older, newer) = (release(&temp, "older"), release(&temp, "newer"));
    let said = run(&hooks, &older, &newer, &work, 1.0, temp.path())
        .unwrap_err()
        .to_string();
    assert!(said.contains("already runs"), "{said}");
    assert_eq!(calls.get(), 0);
    assert!(work.join("out/results.json").is_file());
}

#[test]
fn test_the_sandbox_gets_the_older_installer_the_program_and_the_network() {
    let temp = Temp::new("published-work");
    fs::write(temp.path().join("thoron-qa-sandbox-inside.exe"), b"MZ").unwrap();
    let work = temp.path().join("work");
    prepare(&release(&temp, "older"), "a record\n", &work, temp.path()).unwrap();
    assert_eq!(fs::read(work.join("in/installed-release")).unwrap(), b"a record\n");
    assert!(work.join("in/install/thoron-win-x64-avx2-installer.exe").is_file());
    assert!(work.join("in/read_status.js").is_file());
    assert!(work.join("in/tools/thoron-qa-sandbox-inside.exe").is_file());
    assert!(!work.join("in/www").exists());
    let config = wsb(&work);
    assert!(config.contains("<Networking>Enable</Networking>"), "{config}");
    assert!(config.contains("browser-update-logon published"), "{config}");
}

#[test]
fn test_the_option_needs_an_installer_and_takes_no_other_mode() {
    let run = |more: &[&str]| {
        let argv: Vec<String> = ["--published", "--newer", "b.exe", "--work", "w"]
            .iter()
            .chain(more)
            .map(|a| a.to_string())
            .collect();
        let mut err = Vec::new();
        (main(&argv, &mut Vec::new(), &mut err), String::from_utf8(err).unwrap())
    };
    for (more, words) in [
        (&[][..], "--published needs --installer"),
        (&["--installer", "a.exe", "--modes"], "--published takes no --modes"),
        (
            &["--installer", "a.exe", "--manifest-key", "k"],
            "--published takes no --manifest-key",
        ),
    ] {
        let (code, said) = run(more);
        assert_eq!(code, 2, "{said}");
        assert!(said.contains(words), "{said}");
    }
}
