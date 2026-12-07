// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-portable portable-drive-events` that run without Windows Sandbox: EventsTests, DiskTests,
//! PulledTests and EndedTests of the Python tests of `thoron-qa-sandbox sandbox-portable-drive-check`.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use thoron_common::pyjson::{json, Value};
use thoron_qa::error::{Error, Result};

#[cfg(windows)]
use super::text;
use super::{args, Temp};
use crate::portable_check::Found;
use crate::portable_drive_events::{self as ev, Events, Held, Launched, Machine, Options, Seen};
use thoron_release::portable as po;

const EVENTS_ARGS: [&str; 8] = ["--chrome-bin", "c", "--launcher", "l", "--updater", "u", "--work", "w"];

/// A machine that answers as it is told and records what it is asked.
#[derive(Default)]
struct FakeMachine {
    username: Option<String>,
    temp: PathBuf,
    vhd: PathBuf,
    codes: RefCell<Vec<i64>>,
    runs: RefCell<Vec<Vec<String>>>,
    file_system: String,
    asked_fs: RefCell<Vec<String>>,
    letters: RefCell<Vec<bool>>,
    always_there: bool,
}

impl Machine for FakeMachine {
    fn username(&self) -> Option<String> {
        self.username.clone()
    }

    fn temp(&self) -> PathBuf {
        self.temp.clone()
    }

    fn run(&self, args: &[String]) -> i64 {
        self.runs.borrow_mut().push(args.to_vec());
        let mut codes = self.codes.borrow_mut();
        if codes.len() > 1 {
            codes.remove(0)
        } else {
            codes.first().copied().unwrap_or(0)
        }
    }

    fn file_system(&self, letter: &str) -> String {
        self.asked_fs.borrow_mut().push(letter.to_string());
        self.file_system.clone()
    }

    fn letter_there(&self) -> bool {
        if self.always_there {
            return true;
        }
        let mut letters = self.letters.borrow_mut();
        if letters.is_empty() {
            false
        } else {
            letters.remove(0)
        }
    }

    fn sleep(&self, _seconds: f64) {}

    fn vhd(&self) -> PathBuf {
        self.vhd.clone()
    }
}

fn someone() -> FakeMachine {
    FakeMachine {
        username: Some("someone".into()),
        ..FakeMachine::default()
    }
}

#[test]
fn test_the_events_refuse_outside_windows_sandbox() {
    let machine = someone();
    let hooks = ev::Hooks {
        machine: &machine,
        run: &|_, _, _| panic!("run may not be called"),
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = ev::main_with(&hooks, &args(&EVENTS_ARGS), &mut out, &mut err);
    assert_eq!(code, if cfg!(windows) { 2 } else { 0 });
}

#[test]
fn test_run_itself_refuses_outside_windows_sandbox() {
    let machine = someone();
    let options = Options {
        chrome_bin: "c".into(),
        launcher: "l".into(),
        updater: "u".into(),
        work: "w".into(),
        variant: "win-x64-avx2".into(),
    };
    let found = ev::run(&machine, &options, &mut Vec::new()).unwrap();
    assert_eq!(found, ["refused: it runs only in Windows Sandbox"]);
    assert!(machine.runs.borrow().is_empty()); // neither make_disk nor diskpart
    assert!(!Path::new("w").exists());
}

#[cfg(windows)]
#[test]
fn test_main_works_when_its_output_cannot_be_reconfigured() {
    let machine = FakeMachine {
        username: Some(ev::SANDBOX_ACCOUNT.into()),
        ..FakeMachine::default()
    };
    let called = Cell::new(0);
    let run = |_: &dyn Machine, _: &Options, _: &mut dyn std::io::Write| {
        called.set(called.get() + 1);
        Ok(Vec::new())
    };
    let hooks = ev::Hooks {
        machine: &machine,
        run: &run,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(ev::main_with(&hooks, &args(&EVENTS_ARGS), &mut out, &mut err), 0);
    assert_eq!(called.get(), 1);
    assert!(text(&out).contains("PORTABLE DRIVE EVENTS: PASSED"));
}

#[test]
fn test_diskpart_tells_its_exit_status_and_its_words_are_not_read() {
    let tmp = Temp::new("diskpart");
    let machine = FakeMachine {
        temp: tmp.path().to_path_buf(),
        codes: RefCell::new(vec![0]),
        ..FakeMachine::default()
    };
    assert_eq!(
        ev::diskpart(&machine, &args(&["select vdisk file=x", "detach vdisk"])),
        0
    );
    *machine.codes.borrow_mut() = vec![2];
    assert_eq!(ev::diskpart(&machine, &args(&["list disk"])), 2);
    assert_eq!(
        fs::read(tmp.path().join("thoron-diskpart.txt")).unwrap(),
        b"list disk\r\n"
    );
    let script = tmp.path().join("thoron-diskpart.txt").display().to_string();
    assert_eq!(machine.runs.borrow()[1], args(&["diskpart", "/s", &script]));
}

#[test]
fn test_a_disk_is_made_when_diskpart_ends_with_0_and_windows_reports_fat32() {
    let tmp = Temp::new("make-disk");
    for (code, name, made) in [
        (0, "FAT32", true),
        (0, "NTFS", false),
        (0, "", false),
        (1, "FAT32", false),
    ] {
        let machine = FakeMachine {
            temp: tmp.path().to_path_buf(),
            vhd: tmp.path().join("usb.vhdx"),
            codes: RefCell::new(vec![code]),
            file_system: name.into(),
            ..FakeMachine::default()
        };
        assert_eq!(ev::make_disk(&machine), made, "{code} {name}");
        if code == 0 {
            assert_eq!(machine.asked_fs.borrow().last().map(String::as_str), Some(ev::LETTER));
        }
    }
}

#[test]
fn test_detach_says_whether_the_drive_letter_went() {
    let tmp = Temp::new("detach");
    let stuck = FakeMachine {
        temp: tmp.path().to_path_buf(),
        always_there: true,
        ..FakeMachine::default()
    };
    assert!(!ev::detach(&stuck)); // diskpart did nothing: the letter stays
    let going = FakeMachine {
        temp: tmp.path().to_path_buf(),
        letters: RefCell::new(vec![true, true, false]),
        ..FakeMachine::default()
    };
    assert!(ev::detach(&going));
}

#[cfg(windows)]
#[test]
fn test_the_file_system_is_read_from_windows() {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    assert!(!ev::file_system(&system[..1]).is_empty());
    if let Some(free) = crate::portable_check::free_letter() {
        assert_eq!(ev::file_system(&free.to_string()), "");
    }
}

/// A held process: ends after `runs` looks (None: never).
struct FakeProcess {
    runs: Cell<Option<u32>>,
    closed: Rc<Cell<bool>>,
}

impl FakeProcess {
    fn new(runs: Option<u32>) -> FakeProcess {
        FakeProcess {
            runs: Cell::new(runs),
            closed: Rc::new(Cell::new(false)),
        }
    }
}

impl Held for FakeProcess {
    fn wait(&self, timeout: Option<f64>) -> Result<i64> {
        match self.runs.get() {
            None => Err(crate::winsys::expired(0, timeout)),
            Some(n) if n > 0 => {
                self.runs.set(Some(n - 1));
                Err(crate::winsys::expired(0, timeout))
            }
            Some(_) => Ok(0),
        }
    }

    fn close(&mut self) {
        self.closed.set(true);
    }
}

struct Quiet;

impl Launched for Quiet {
    fn wait(&mut self, _timeout: f64) -> Result<i64> {
        Ok(0)
    }
}

/// What the launcher's start does to the profile, in a test.
type OnStart = Box<dyn Fn(&Path)>;

/// pulled() with the drive, the browser and the processes stood in for.
struct Stage {
    profile: PathBuf,
    detaches: Vec<bool>,
    detach_calls: usize,
    processes: Vec<(u32, u32)>,
    ended_s: Option<f64>,
    ended_asked: Vec<(usize, f64)>,
    again: Option<Found>,
    on_start: Option<OnStart>,
    events: Vec<(String, String)>,
    runs: Vec<Vec<String>>,
    closed: Vec<Rc<Cell<bool>>>,
}

impl Events for Stage {
    fn detach(&mut self) -> bool {
        self.detach_calls += 1;
        if self.detaches.is_empty() {
            true
        } else {
            self.detaches.remove(0)
        }
    }

    fn attach(&mut self, _readonly: bool) -> bool {
        true
    }

    fn launch(&mut self, _package: &Path, _working: &Path, _temp: &Path, _said: &Path) -> Result<Box<dyn Launched>> {
        if let Some(on_start) = &self.on_start {
            on_start(&self.profile);
        }
        Ok(Box::new(Quiet))
    }

    fn set_setting(&mut self, _profile: &Path, _value: i64) -> Result<Value> {
        Ok(json!(33))
    }

    fn sleep(&mut self, _seconds: f64) {}

    fn own_processes(&mut self, _belongs: &dyn Fn(&str) -> bool) -> Result<Vec<(u32, u32)>> {
        Ok(self.processes.clone())
    }

    fn hold(&mut self, _pid: u32) -> Result<Box<dyn Held>> {
        let process = FakeProcess::new(None);
        self.closed.push(process.closed.clone());
        Ok(Box::new(process))
    }

    fn ended_within(&mut self, held: &[Box<dyn Held>], limit_s: f64) -> Option<f64> {
        self.ended_asked.push((held.len(), limit_s));
        self.ended_s
    }

    fn stop_own(&mut self, _belongs: &dyn Fn(&str) -> bool, _scratch: &Path, _patience_s: f64) -> Result<i64> {
        Ok(0)
    }

    fn run(&mut self, args: &[String]) {
        self.runs.push(args.to_vec());
    }

    fn one_start(
        &mut self,
        _package: &Path,
        _working: &Path,
        _temp: &Path,
        _change: Option<i64>,
        _belongs: &dyn Fn(&str) -> bool,
    ) -> Result<Found> {
        let prefs = self.profile.join("Default").join("Preferences");
        self.events.push(("start".into(), fs::read_to_string(&prefs).unwrap()));
        fs::write(&prefs, "{}").unwrap(); // a start rewrites it
        Ok(self.again.clone().unwrap_or(Found {
            before: Some(json!(21)),
            ..Found::default()
        }))
    }
}

struct Pulled {
    tmp: Temp,
    package: PathBuf,
    profile: PathBuf,
}

impl Pulled {
    fn new() -> Pulled {
        let tmp = Temp::new("pulled");
        let package = tmp.path().join("ThoronPortable");
        let profile = package.join(po::PROFILE_DIR);
        fs::create_dir_all(profile.join("Default")).unwrap();
        let p = Pulled { tmp, package, profile };
        p.write_key("S3CRET-KEY-1");
        fs::write(p.profile.join("Default").join("Preferences"), "{}").unwrap();
        p
    }

    fn write_key(&self, key: &str) {
        write_key(&self.profile, key);
    }

    fn stage(&self) -> Stage {
        Stage {
            profile: self.profile.clone(),
            detaches: vec![true, true],
            detach_calls: 0,
            processes: vec![(101, 1), (102, 101)],
            ended_s: None,
            ended_asked: Vec::new(),
            again: None,
            on_start: None,
            events: Vec::new(),
            runs: Vec::new(),
            closed: Vec::new(),
        }
    }

    fn pull(&self, stage: &mut Stage) -> (Vec<String>, String) {
        let temp = self.tmp.path().join("temp");
        ev::pulled(stage, &self.package, self.tmp.path(), &temp, &|_| true).unwrap()
    }
}

fn write_key(profile: &Path, key: &str) {
    fs::write(
        profile.join("Local State"),
        thoron_qa::py::compact(&json!({"os_crypt": {"encrypted_key": key}})),
    )
    .unwrap();
}

#[test]
fn test_a_pull_thoron_outlives_is_reported_not_judged() {
    let p = Pulled::new();
    let mut stage = p.stage();
    let (found, detail) = p.pull(&mut stage);
    assert!(found.is_empty(), "{found:?}");
    assert!(
        detail.contains("2 Thoron processes ran; the drive detached; Thoron still ran 30 s after"),
        "{detail}"
    );
    assert!(detail.contains("the key the same as before the pull"));
    assert_eq!(stage.ended_asked, [(2, ev::PULL_WAIT_S)]);
    assert!(stage.closed.iter().all(|c| c.get()));
    assert_eq!(
        stage.runs.last().unwrap(),
        &args(&["taskkill", "/F", "/IM", po::PROGRAM])
    );
}

#[test]
fn test_a_pull_thoron_ends_is_reported() {
    let p = Pulled::new();
    let mut stage = p.stage();
    stage.ended_s = Some(2.5);
    let (found, detail) = p.pull(&mut stage);
    assert!(found.is_empty());
    assert!(detail.contains("the drive detached; Thoron ended 2.5 s after"));
}

#[test]
fn test_a_drive_that_was_not_detached_fails() {
    let p = Pulled::new();
    let mut stage = p.stage();
    stage.detaches = vec![true, false];
    let (found, detail) = p.pull(&mut stage);
    let words = format!("the drive was not detached ({}: was still there)", ev::LETTER);
    assert!(found.contains(&format!("{words}, so nothing was pulled from under Thoron")));
    assert!(detail.contains(&words));
    assert!(stage.ended_asked.is_empty());
}

#[test]
fn test_with_no_thoron_running_nothing_is_pulled() {
    let p = Pulled::new();
    let mut stage = p.stage();
    stage.processes = Vec::new();
    let (found, detail) = p.pull(&mut stage);
    assert!(found.contains(&"RuntimeError: no Thoron process ran from the drive before the pull".to_string()));
    assert_eq!(stage.detach_calls, 1); // only the one before the start
    assert!(detail.contains("the drive was not pulled"));
}

#[test]
fn test_the_profile_files_are_read_before_thoron_starts_again() {
    let p = Pulled::new();
    let mut stage = p.stage();
    // the pull leaves Preferences cut short
    stage.on_start = Some(Box::new(|profile: &Path| {
        fs::write(profile.join("Default").join("Preferences"), "{\"webkit\": ").unwrap();
    }));
    let (found, detail) = p.pull(&mut stage);
    // the next start saw it broken
    assert_eq!(stage.events, [("start".to_string(), "{\"webkit\": ".to_string())]);
    assert_eq!(found, ["Default/Preferences is not whole JSON after the pull"]);
    assert!(detail.contains("Local State and Preferences whole: False"));
}

#[test]
fn test_a_key_changed_by_the_pull_fails_and_is_never_printed() {
    let p = Pulled::new();
    let mut stage = p.stage();
    stage.on_start = Some(Box::new(|profile: &Path| write_key(profile, "S3CRET-KEY-2")));
    let (found, detail) = p.pull(&mut stage);
    assert_eq!(
        found,
        ["the profile's key in Local State is not the one from before the pull"]
    );
    for text in std::iter::once(&detail).chain(found.iter()) {
        assert!(!text.contains("S3CRET-KEY-1"));
        assert!(!text.contains("S3CRET-KEY-2"));
    }
}

#[test]
fn test_a_profile_without_a_key_fails() {
    let p = Pulled::new();
    fs::write(p.profile.join("Local State"), "{}").unwrap();
    let mut stage = p.stage();
    let (found, _) = p.pull(&mut stage);
    assert_eq!(found, ["the profile's key in Local State is not there before the pull"]);
}

#[test]
fn test_the_next_start_must_read_a_setting_from_before() {
    let p = Pulled::new();
    let mut stage = p.stage();
    stage.again = Some(Found {
        before: Some(json!(16)),
        error: Some("the launcher started nothing".into()),
        ..Found::default()
    });
    let (found, _) = p.pull(&mut stage);
    assert_eq!(
        found,
        [
            "the next start: the launcher started nothing",
            "the setting reads 16, neither the one from before nor the new one"
        ]
    );
}

fn clock(times: Vec<f64>) -> impl FnMut() -> f64 {
    let mut times = times.into_iter();
    move || times.next().unwrap()
}

#[test]
fn test_processes_that_end_are_seen_ending() {
    let held: Vec<Box<dyn Held>> = vec![Box::new(FakeProcess::new(Some(0))), Box::new(FakeProcess::new(Some(2)))];
    let found = ev::ended_within(&held, 30.0, &mut clock(vec![0.0, 0.0, 0.5, 1.0]), &mut |_| {});
    assert_eq!(found, Some(1.0));
}

#[test]
fn test_a_process_that_still_runs_is_reported() {
    let held: Vec<Box<dyn Held>> = vec![Box::new(FakeProcess::new(Some(0))), Box::new(FakeProcess::new(None))];
    assert_eq!(
        ev::ended_within(&held, 30.0, &mut clock(vec![0.0, 0.0, 31.0]), &mut |_| {}),
        None
    );
}

#[test]
fn test_a_process_is_held_by_its_number() {
    let mut asked = Vec::new();
    let held = ev::hold(&[5, 7, 9], &mut |pid| {
        asked.push(pid);
        if pid == 7 {
            return Err(Error::Os("process 7 is not there any more".into()));
        }
        Ok(Box::new(FakeProcess::new(Some(0))))
    });
    assert_eq!(held.len(), 2);
    assert_eq!(asked, [5, 7, 9]);
}

#[test]
fn test_the_problems_of_a_good_pull() {
    let seen = Seen {
        detached: Some(true),
        ended_s: None,
        back: true,
        whole: Some(vec![("Local State".into(), true), ("Default/Preferences".into(), true)]),
        key: Some(ev::KEPT.into()),
        again: Some(Found {
            before: Some(json!(33)),
            ..Found::default()
        }),
    };
    assert!(ev::pulled_problems(&seen).is_empty());
    let not_back = Seen { back: false, ..seen };
    assert_eq!(ev::pulled_problems(&not_back), ["the drive was not attached again"]);
}
