// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows SSE4 check under Intel SDE (ROADMAP P2.7): what passes and what fails, from made-up results and
//! chip-check reports (the real run is in Windows Sandbox). The Python tests of `thoron-sandbox-sse4-sde-check`.

use super::{json, Temp};
use crate::sandbox_sse4_sde_check as sc;
use std::fs;
use std::path::{Path, PathBuf};
use thoron_common::powershell::Ps;
use thoron_common::pyjson::Value;

const ERROR: &str =
    "TID 0 SDE-ERROR: Executed instruction not valid for specified chip (WESTMERE): 0x1: vxorps xmm0, xmm0, xmm0\n";

fn good() -> Value {
    json(r#"{"done": true, "sse4-native-png": 1846, "sse4-sde-png": 0, "avx2-sde-png": 0}"#)
}

fn reports(out: &Path, build: &str, texts: &[&str]) {
    for (n, text) in texts.iter().enumerate() {
        fs::write(out.join(format!("{build}-chip-check.{n}.txt")), text).unwrap();
    }
}

fn step<'a>(found: &'a [(&'static str, Vec<String>)], name: &str) -> &'a Vec<String> {
    &found.iter().find(|(n, _)| *n == name).unwrap().1
}

#[test]
fn test_a_clean_sse4_build_and_a_refused_avx2_build_pass() {
    let out = Temp::new("sde-clean");
    reports(out.path(), "sse4", &["# $eof\n"; 5]);
    reports(out.path(), "avx2", &[ERROR]);
    let none: Vec<String> = Vec::new();
    assert_eq!(
        sc::problems(&good(), out.path()).unwrap(),
        [
            ("sse4, native", none.clone()),
            ("sse4, Westmere", none.clone()),
            ("avx2, control", none)
        ]
    );
}

#[test]
fn test_one_invalid_instruction_in_any_process_fails() {
    let out = Temp::new("sde-invalid");
    reports(
        out.path(),
        "sse4",
        &["# $eof\n", "# $eof\n", "# $eof\n", "# $eof\n", ERROR],
    );
    reports(out.path(), "avx2", &[ERROR]);
    let found = sc::problems(&good(), out.path()).unwrap();
    assert!(step(&found, "sse4, Westmere").contains(&"1 instruction(s) a Westmere lacks".to_string()));
}

#[test]
fn test_an_emulation_that_refuses_nothing_or_follows_no_child_fails() {
    let out = Temp::new("sde-nothing");
    reports(out.path(), "sse4", &["# $eof\n"]);
    reports(out.path(), "avx2", &["# $eof\n"]);
    let found = sc::problems(&good(), out.path()).unwrap();
    assert!(!step(&found, "avx2, control").is_empty());
    assert!(!step(&found, "sse4, Westmere").is_empty());
}

#[test]
fn test_no_page_on_the_real_processor_fails() {
    let out = Temp::new("sde-no-page");
    reports(out.path(), "sse4", &["# $eof\n"; 5]);
    reports(out.path(), "avx2", &[ERROR]);
    let mut found = good();
    found.set("sse4-native-png", Value::int(0));
    assert!(!step(&sc::problems(&found, out.path()).unwrap(), "sse4, native").is_empty());
}

#[test]
fn test_the_sandbox_has_no_network_and_reads_the_builds_only() {
    let folders = [r"C:\w\in", r"C:\sde", r"C:\a", r"C:\b"].map(PathBuf::from);
    let names = ["in", "sde", "sse4", "avx2"];
    let read_only: Vec<(&str, &Path)> = names
        .iter()
        .copied()
        .zip(folders.iter().map(PathBuf::as_path))
        .collect();
    let config = sc::wsb(&read_only, Path::new(r"C:\o"));
    assert!(config.contains("<Networking>Disable</Networking>"));
    assert_eq!(config.matches("<ReadOnly>true</ReadOnly>").count(), 4);
    assert_eq!(config.matches("<ReadOnly>false</ReadOnly>").count(), 1);
    assert!(config.contains("<HostFolder>C:\\w\\in</HostFolder><SandboxFolder>C:\\Check\\in</SandboxFolder>"));
    assert!(
        sc::wsb(&[("in", Path::new("a&b<c>"))], Path::new("o")).contains("<HostFolder>a&amp;b&lt;c&gt;</HostFolder>")
    );
    // the program inside starts at logon, where PowerShell ran run.ps1
    assert!(config
        .contains(r"<LogonCommand><Command>C:\Check\in\thoron-sandbox-sse4-sde-inside.exe</Command></LogonCommand>"));
    assert!(!config.to_lowercase().contains("powershell"), "{config}");
}

// --- inside the Sandbox (run.ps1 was) -------------------------------------------------------------------------------

/// The Sandbox as the program inside sees it: who runs it, which processes end in time, which screenshots there
/// are; and what it did, in order.
#[derive(Default)]
struct Fake {
    user: &'static str,
    /// The processes (by their order of start) that end in time; None: none starts.
    ending: Option<Vec<bool>>,
    /// The starts (by their order) whose program does not start.
    failing: Vec<usize>,
    shots: Vec<(&'static str, i64)>,
    done: std::cell::RefCell<Vec<String>>,
    saved: std::cell::RefCell<Vec<String>>,
}

impl sc::Sandbox for Fake {
    fn user(&self) -> String {
        self.user.to_string()
    }
    fn start(&self, program: &str, args: &[String], stdout: &str, stderr: &str) -> std::io::Result<usize> {
        let mut done = self.done.borrow_mut();
        done.push(format!("start {program} {} > {stdout} 2> {stderr}", args.join(" ")));
        let n = done.iter().filter(|line| line.starts_with("start ")).count() - 1;
        match &self.ending {
            Some(_) if !self.failing.contains(&n) => Ok(n),
            _ => Err(std::io::ErrorKind::NotFound.into()),
        }
    }
    fn wait(&self, process: usize, ms: u64) -> bool {
        self.done.borrow_mut().push(format!("wait {process} {ms}"));
        self.ending.as_ref().unwrap()[process]
    }
    fn kill(&self, process: usize) {
        self.done.borrow_mut().push(format!("kill {process}"));
    }
    fn kill_browsers(&self) {
        self.done.borrow_mut().push("kill thoron".into());
    }
    fn sleep(&self, seconds: u64) {
        self.done.borrow_mut().push(format!("sleep {seconds}"));
    }
    fn size(&self, path: &str) -> Ps {
        self.shots
            .iter()
            .find(|(shot, _)| *shot == path)
            .map_or(Ps::Int(0), |(_, size)| Ps::Int(*size))
    }
    fn save(&self, path: &str, text: &str) {
        self.done.borrow_mut().push(format!("save {path}"));
        self.saved.borrow_mut().push(text.to_string());
    }
    fn stop_computer(&self) {
        self.done.borrow_mut().push("Stop-Computer -Force".into());
    }
}

const SSE4_NATIVE: &str = r"start C:\Check\sse4\thoron.exe --no-sandbox --headless=new --disable-gpu --no-first-run --user-data-dir=C:\prof-sse4-native --screenshot=C:\Check\out\sse4-native.png --window-size=480,200 file:///C:/Check/in/page.html > C:\Check\out\sse4-native-out.txt 2> C:\Check\out\sse4-native-err.txt";
const SSE4_SDE: &str = r"start C:\Check\sde\sde.exe -wsm -chip_check_die 0 -chip_check_emit_file 1 -chip_check_file C:\Check\out\sse4-chip-check.txt -- C:\Check\sse4\thoron.exe --no-sandbox --headless=new --disable-gpu --no-first-run --user-data-dir=C:\prof-sse4-sde --screenshot=C:\Check\out\sse4-sde.png --window-size=480,200 file:///C:/Check/in/page.html > C:\Check\out\sse4-sde-out.txt 2> C:\Check\out\sse4-sde-err.txt";
const AVX2_SDE: &str = r"start C:\Check\sde\sde.exe -wsm -chip_check_die 0 -chip_check_emit_file 1 -chip_check_file C:\Check\out\avx2-chip-check.txt -- C:\Check\avx2\thoron.exe --no-sandbox --headless=new --disable-gpu --no-first-run --user-data-dir=C:\prof-avx2-sde --screenshot=C:\Check\out\avx2-sde.png --window-size=480,200 file:///C:/Check/in/page.html > C:\Check\out\avx2-sde-out.txt 2> C:\Check\out\avx2-sde-err.txt";
const RESULTS: &str = r"save C:\Check\out\results.json";

#[test]
fn test_the_program_inside_takes_the_scripts_steps_in_order() {
    let sandbox = Fake {
        user: "WDAGUtilityAccount",
        ending: Some(vec![true, true, true]),
        shots: vec![(r"C:\Check\out\sse4-native.png", 1846)],
        ..Fake::default()
    };
    let mut out = Vec::new();
    assert_eq!(sc::inside(&sandbox, &mut out), 0);
    assert!(out.is_empty());
    assert_eq!(
        *sandbox.done.borrow(),
        [
            SSE4_NATIVE,
            "wait 0 1200000",
            "sleep 3",
            RESULTS,
            SSE4_SDE,
            "wait 1 1200000",
            "sleep 3",
            RESULTS,
            AVX2_SDE,
            "wait 2 300000",
            "sleep 3",
            RESULTS,
            RESULTS,
            "Stop-Computer -Force",
        ]
    );
    // ConvertTo-Json -Depth 3 as Windows PowerShell 5.1 wrote it, after each step and at the end
    let saved = sandbox.saved.borrow();
    assert_eq!(
        saved[0],
        "{\r\n    \"done\":  false,\r\n    \"sse4-native-png\":  1846\r\n}"
    );
    let last = "{\r\n    \"done\":  true,\r\n    \"sse4-native-png\":  1846,\r\n    \"sse4-sde-png\":  0,\r\n    \
                \"avx2-sde-png\":  0\r\n}";
    assert_eq!(saved.len(), 4);
    assert_eq!(saved[3], last);
    // and the check reads it as it read the script's
    let t = Temp::new("sse4-inside");
    let found = json(last);
    assert_eq!(found, good());
    reports(&t.0, "sse4", &["", "", ""]);
    reports(&t.0, "avx2", &[ERROR]);
    assert!(sc::problems(&found, &t.0)
        .unwrap()
        .iter()
        .all(|(_, issues)| issues.is_empty()));
}

#[test]
fn test_a_browser_that_does_not_end_in_time_is_ended_with_every_other() {
    let sandbox = Fake {
        user: "WDAGUtilityAccount",
        ending: Some(vec![true, true, false]),
        ..Fake::default()
    };
    assert_eq!(sc::inside(&sandbox, &mut Vec::new()), 0);
    let done = sandbox.done.borrow();
    let at = done.iter().position(|line| line == "wait 2 300000").unwrap();
    assert_eq!(done[at + 1..at + 4], ["kill 2", "kill thoron", "sleep 3"]);

    // a program that does not start: every browser is ended, the step is saved, the next one runs
    let sandbox = Fake {
        user: "WDAGUtilityAccount",
        ending: None,
        ..Fake::default()
    };
    assert_eq!(sc::inside(&sandbox, &mut Vec::new()), 0);
    let done = sandbox.done.borrow();
    assert_eq!(done[..4], [SSE4_NATIVE, "kill thoron", "sleep 3", RESULTS]);
    assert_eq!(done.last().unwrap(), "Stop-Computer -Force");
    assert!(sandbox
        .saved
        .borrow()
        .last()
        .unwrap()
        .starts_with("{\r\n    \"done\":  true,"));
}

#[test]
fn test_a_later_program_that_does_not_start_leaves_the_browsers_as_the_script_did() {
    // $p and $ended kept the step before's: its process had ended, so nothing was ended
    let sandbox = Fake {
        user: "WDAGUtilityAccount",
        ending: Some(vec![true, true, true]),
        failing: vec![1],
        ..Fake::default()
    };
    assert_eq!(sc::inside(&sandbox, &mut Vec::new()), 0);
    let done = sandbox.done.borrow();
    assert_eq!(done[4..8], [SSE4_SDE, "wait 0 1200000", "sleep 3", RESULTS]);
    assert!(!done.iter().any(|line| line.starts_with("kill")));

    // the first one not started: $ended was $null, so every browser was ended, and again for the next
    let sandbox = Fake {
        user: "WDAGUtilityAccount",
        ending: Some(vec![true, true, true]),
        failing: vec![0, 1],
        ..Fake::default()
    };
    assert_eq!(sc::inside(&sandbox, &mut Vec::new()), 0);
    let done = sandbox.done.borrow();
    assert_eq!(
        done[..9],
        [
            SSE4_NATIVE,
            "kill thoron",
            "sleep 3",
            RESULTS,
            SSE4_SDE,
            "kill thoron",
            "sleep 3",
            RESULTS,
            AVX2_SDE
        ]
    );
    assert_eq!(done[9], "wait 2 300000");
}

#[test]
fn test_the_program_inside_does_nothing_outside_the_sandbox() {
    // it ends every browser and shuts the PC down: anywhere else it stops at once
    for user in ["someone", ""] {
        let sandbox = Fake {
            user,
            ending: Some(vec![true; 3]),
            ..Fake::default()
        };
        let mut out = Vec::new();
        assert_eq!(sc::inside(&sandbox, &mut out), 2);
        assert_eq!(out, b"only inside Windows Sandbox\n");
        assert!(sandbox.done.borrow().is_empty());
    }
}
