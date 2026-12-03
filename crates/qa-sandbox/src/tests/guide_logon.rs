// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `guide-logon` (tools/qa/sandbox_chrome_passwords/run.ps1): its steps with a made-up system, the
//! programs it starts and the lines it leaves in reached.txt for the check.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};

use super::Temp;
use crate::guide_logon::*;

/// A system that starts nothing: it keeps what it was asked and gives the answers it was given.
#[derive(Default)]
struct Made {
    runs: RefCell<Vec<Launch>>,
    codes: RefCell<VecDeque<Option<i64>>>,
    /// How many look-ups of the name fail before one works (None: none works).
    failed_lookups: Option<u32>,
    lookups: Cell<u32>,
    downloads: RefCell<VecDeque<Result<(), String>>>,
    fetched: RefCell<Vec<(String, PathBuf)>>,
    existing: Vec<PathBuf>,
    slept: RefCell<Vec<f64>>,
}

impl System for Made {
    fn clock(&self) -> String {
        "10:00:00".into()
    }

    fn run(&self, launch: &Launch) -> Option<i64> {
        self.runs.borrow_mut().push(launch.clone());
        self.codes.borrow_mut().pop_front().unwrap_or(Some(0))
    }

    fn resolves(&self, _host: &str) -> bool {
        self.lookups.set(self.lookups.get() + 1);
        self.failed_lookups.is_some_and(|n| self.lookups.get() > n)
    }

    fn download(&self, url: &str, file: &Path) -> Result<(), String> {
        self.fetched.borrow_mut().push((url.into(), file.into()));
        self.downloads.borrow_mut().pop_front().unwrap_or(Ok(()))
    }

    fn exists(&self, path: &Path) -> bool {
        self.existing.iter().any(|p| p == path)
    }

    fn sleep(&self, seconds: f64) {
        self.slept.borrow_mut().push(seconds);
    }
}

/// The Sandbox's folders made up in a test folder: the installer and known.txt in `in`, an empty `out`.
fn sandbox(temp: &Temp, user: &str) -> Places {
    let root = temp.path();
    let places = Places {
        user: user.into(),
        input: root.join("in"),
        output: root.join("out"),
        temp: root.join("temp"),
        local: root.join("local"),
    };
    for folder in [places.input.join("install"), places.output.clone(), places.temp.clone()] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(
        places
            .input
            .join("install")
            .join("thoron_159.0.8154.3401_AVX2_mini_installer.exe"),
        b"MZ setup",
    )
    .unwrap();
    fs::write(places.input.join("known.txt"), "thoron0123456789ab").unwrap();
    places
}

fn logon_with(system: &Made, places: &Places) -> (u8, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = logon(system, places, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap())
}

/// reached.txt as the check reads it back: the lines after the BOM.
fn reached(places: &Places) -> Vec<String> {
    let bytes = fs::read(places.output.join("reached.txt")).unwrap();
    assert!(bytes.starts_with(b"\xef\xbb\xbf"));
    let text = String::from_utf8(bytes[3..].to_vec()).unwrap();
    assert!(text.ends_with("\r\n") && !text.contains("\r\r"));
    text.split_terminator("\r\n").map(String::from).collect()
}

fn launch(program: impl Into<PathBuf>, args: &[&str], wait: Option<f64>) -> Launch {
    Launch {
        program: program.into(),
        args: args.iter().map(|a| a.to_string()).collect(),
        quiet: false,
        errors: None,
        wait,
    }
}

#[test]
fn test_run_ps1_checks_the_account_first() {
    // it installs Chrome, changes the account's password and shuts the PC down: anywhere else it does nothing
    let temp = Temp::new("logon-account");
    let places = sandbox(&temp, "someone");
    let system = Made::default();
    assert_eq!(
        logon_with(&system, &places),
        (1, "only inside Windows Sandbox\n".into())
    );
    assert!(system.runs.borrow().is_empty());
    assert!(system.fetched.borrow().is_empty());
    assert!(!places.output.join("reached.txt").exists());
    assert_eq!(fs::read_dir(&places.temp).unwrap().count(), 0);
}

#[test]
fn test_the_logon_installs_both_sets_the_password_runs_the_guide_and_shuts_down() {
    let temp = Temp::new("logon-all");
    let places = sandbox(&temp, "WDAGUtilityAccount");
    let thoron = places.local.join("Thoron").join("Application").join("thoron.exe");
    let system = Made {
        failed_lookups: Some(0),
        existing: vec![thoron, PathBuf::from(crate::guide_run::CHROME)],
        ..Made::default()
    };
    assert_eq!(logon_with(&system, &places), (0, String::new()));
    assert_eq!(
        reached(&places),
        [
            "10:00:00 start",
            "10:00:00 thoron install exit 0; thoron.exe: True",
            "10:00:00 chrome msiexec exit 0; chrome.exe: True",
            "10:00:00 account password set: 0",
            "10:00:00 done",
        ]
    );
    let copy = places.temp.join("thoron_159.0.8154.3401_AVX2_mini_installer.exe");
    assert_eq!(fs::read(&copy).unwrap(), b"MZ setup");
    let msi = places.temp.join("chrome.msi");
    assert_eq!(*system.fetched.borrow(), [(CHROME_MSI.to_string(), msi.clone())]);
    let mut net = launch("net", &["user", "WDAGUtilityAccount", "thoron0123456789ab"], None);
    net.quiet = true;
    let mut guide = launch(
        places.input.join("tools").join("thoron-qa-sandbox-inside.exe"),
        &["guide-run"],
        Some(1200.0),
    );
    guide.errors = Some(places.output.join("guide-err.txt"));
    assert_eq!(
        *system.runs.borrow(),
        [
            launch(copy, &["--silent", "--do-not-launch-chrome"], Some(600.0)),
            launch(
                "msiexec.exe",
                &["/i", &format!("\"{}\"", msi.display()), "/qn", "/norestart"],
                Some(900.0)
            ),
            net,
            guide,
            launch("shutdown.exe", &["/s", "/t", "0"], None),
        ]
    );
    assert_eq!(*system.slept.borrow(), [2.0]);
}

#[test]
fn test_run_ps1_starts_the_program_inside() {
    let temp = Temp::new("logon-guide");
    let places = sandbox(&temp, "wdagutilityaccount");
    let system = Made::default();
    logon_with(&system, &places);
    let runs = system.runs.borrow();
    let guide = runs.iter().find(|l| l.args == ["guide-run"]).unwrap();
    assert_eq!(guide.program, guide_program(&places));
    assert!(guide.program.ends_with("tools/thoron-qa-sandbox-inside.exe"));
    assert_eq!(guide.errors, Some(places.output.join("guide-err.txt")));
    assert_eq!(guide.wait, Some(1200.0));
    assert!(runs.iter().all(|l| !l.program.to_string_lossy().contains("powershell")));
}

#[test]
fn test_each_failed_step_is_said_and_the_next_one_runs() {
    let temp = Temp::new("logon-fails");
    let places = sandbox(&temp, "WDAGUtilityAccount");
    let system = Made {
        failed_lookups: Some(3),
        // the installer still running at the limit, msiexec's failure, net's
        codes: RefCell::new(VecDeque::from([None, Some(1603), Some(2)])),
        downloads: RefCell::new(VecDeque::from([
            Err("Unable to connect to the remote server".into()),
            Err("x".into()),
            Err("y".into()),
        ])),
        ..Made::default()
    };
    assert_eq!(logon_with(&system, &places).0, 0);
    assert_eq!(
        reached(&places),
        [
            "10:00:00 start",
            "10:00:00 thoron install exit ; thoron.exe: False",
            "10:00:00 download try 1: Unable to connect to the remote server",
            "10:00:00 download try 2: x",
            "10:00:00 download try 3: y",
            "10:00:00 chrome msiexec exit 1603; chrome.exe: False",
            "10:00:00 account password set: 2",
            "10:00:00 done",
        ]
    );
    assert_eq!(system.lookups.get(), 4);
    assert_eq!(*system.slept.borrow(), [2.0, 2.0, 2.0, 10.0, 10.0, 10.0, 2.0]);
    assert_eq!(system.fetched.borrow().len(), 3);
    assert_eq!(system.runs.borrow()[1].program, PathBuf::from("msiexec.exe"));
}

#[test]
fn test_the_name_is_looked_up_150_times_at_most() {
    let temp = Temp::new("logon-dns");
    let places = sandbox(&temp, "WDAGUtilityAccount");
    let system = Made::default();
    logon_with(&system, &places);
    assert_eq!(system.lookups.get(), 150);
    assert_eq!(system.slept.borrow()[..150], [2.0; 150]);
    assert_eq!(system.fetched.borrow().len(), 1);
}

#[test]
fn test_without_an_installer_or_a_password_the_steps_go_on() {
    let temp = Temp::new("logon-missing");
    let places = sandbox(&temp, "WDAGUtilityAccount");
    fs::remove_file(
        places
            .input
            .join("install")
            .join("thoron_159.0.8154.3401_AVX2_mini_installer.exe"),
    )
    .unwrap();
    fs::write(places.input.join("install").join("notes.txt"), "x").unwrap();
    fs::remove_file(places.input.join("known.txt")).unwrap();
    let system = Made {
        failed_lookups: Some(0),
        ..Made::default()
    };
    logon_with(&system, &places);
    assert_eq!(reached(&places)[1], "10:00:00 thoron install exit ; thoron.exe: False");
    let runs = system.runs.borrow();
    assert_eq!(runs[0].program, PathBuf::from("msiexec.exe"));
    // `net user <account>` without the password, as PowerShell called it with an empty variable
    assert_eq!(runs[1].args, ["user", "WDAGUtilityAccount"]);
}

#[test]
fn test_reached_lines_are_added_as_add_content_adds_them() {
    let temp = Temp::new("logon-lines");
    let file = temp.path().join("reached.txt");
    add_line(&file, "10:00:00 start").unwrap();
    add_line(&file, "10:00:01 \u{e9}").unwrap();
    assert_eq!(
        fs::read(&file).unwrap(),
        b"\xef\xbb\xbf10:00:00 start\r\n10:00:01 \xc3\xa9\r\n"
    );
    // a file that is there but empty gets the BOM too
    let empty = temp.path().join("empty.txt");
    fs::write(&empty, b"").unwrap();
    add_line(&empty, "x").unwrap();
    assert_eq!(fs::read(&empty).unwrap(), b"\xef\xbb\xbfx\r\n");
}

#[test]
fn test_the_command_is_guide_logon() {
    let names: Vec<&str> = INSIDE.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["guide-logon"]);
}
