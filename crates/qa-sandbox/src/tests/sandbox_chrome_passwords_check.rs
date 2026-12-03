// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_chrome_passwords_check.py: the parts of the check that run without Windows
//! Sandbox. The Sandbox gets the program `thoron-qa-sandbox-inside` (its `guide-run` command) where it got Python
//! and guide_run.py; the tests of what runs inside are in guide_run.rs.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use super::{object, Temp};
use crate::sandbox_chrome_passwords_check::*;

fn passed() -> Value {
    json!({"finished": true, "seed": "added", "export_pressed": true, "password_question": true,
        "password_answered": true, "saved": true, "import_pressed": true, "open_dialog": true, "tool_exit": 0,
        "file_left": false,
        "tool_said": "2. The file holds 1 saved password(s).\n4. The file was overwritten and deleted (1 file(s)).",
        "thoron_logins": [["https://example.org/login", "guide-check"]]})
}

// --- ProblemTests --------------------------------------------------------------------------------------------------

#[test]
fn test_a_run_that_followed_every_step_passes() {
    assert_eq!(problems(&object(passed())), Vec::<String>::new());
}

#[test]
fn test_each_missed_step_is_named() {
    let mut bad = passed();
    bad["password_answered"] = json!(false);
    bad["file_left"] = json!(true);
    bad["thoron_logins"] = json!([]);
    bad["tool_exit"] = json!(1);
    let found = problems(&object(bad));
    assert!(found.contains(&"password: Windows' password question was not answered".to_string()));
    assert!(found.contains(&"wiped: the password file was left".to_string()));
    assert!(found.contains(&"tool: the tool ended with 1".to_string()));
    assert!(found.contains(&"thoron: the made-up login is not in its password store (0 login(s))".to_string()));
    assert_eq!(found.len(), 4);
}

#[test]
fn test_a_run_that_stopped_says_why() {
    let found = problems(&object(json!({"error": "OSError: x"})));
    assert_eq!(found[0], "the script stopped: OSError: x");
    assert!(found.contains(&"tool: it did not count the 1 password".to_string()));
    assert!(found.contains(&"tool: the tool ended with None".to_string()));
}

// --- PrepareTests --------------------------------------------------------------------------------------------------

/// A release folder with the program inside, as cargo builds it.
fn tools(root: &Path) -> PathBuf {
    let tools = root.join("release");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"MZ inside").unwrap();
    tools
}

#[test]
fn test_the_sandbox_gets_the_scripts_and_a_password_of_its_own() {
    let temp = Temp::new("cc-prepare");
    let installer = temp.path().join("thoron_159.0.8154.3401_AVX2_mini_installer.exe");
    fs::write(&installer, b"MZ").unwrap();
    let tools = tools(temp.path());
    let work = temp.path().join("work");
    prepare(&installer, &work, &installer, &tools).unwrap();
    for name in [
        "tools/thoron-qa-sandbox-inside.exe".to_string(),
        "click.ps1".into(),
        "setpw.ps1".into(),
        "run.ps1".into(),
        "known.txt".into(),
        format!("install/{}", installer.file_name().unwrap().to_string_lossy()),
        "thoron-chrome-passwords.exe".into(),
    ] {
        assert!(work.join("in").join(&name).is_file(), "{name}");
    }
    let first = fs::read_to_string(work.join("in/known.txt")).unwrap();
    assert!(first.starts_with("thoron") && first.len() == 18, "{first}");
    assert!(work.join(WSB).is_file());
    prepare(&installer, &work, &installer, &tools).unwrap(); // a work folder of this check is made again
    assert_ne!(fs::read_to_string(work.join("in/known.txt")).unwrap(), first);
    let script = fs::read(work.join("in/run.ps1")).unwrap();
    assert!(script.starts_with(b"\xef\xbb\xbf"));
    let script = String::from_utf8(script[3..].to_vec()).unwrap();
    assert!(script.contains("\r\n") && !script.contains("\r\r\n"));
    // the scripts are copied as they are
    assert_eq!(fs::read(work.join("in/click.ps1")).unwrap(), SCRIPTS[0].1);
    assert_eq!(fs::read(work.join("in/setpw.ps1")).unwrap(), SCRIPTS[1].1);
    assert_eq!(
        fs::read(work.join("in/tools/thoron-qa-sandbox-inside.exe")).unwrap(),
        b"MZ inside"
    );
}

#[test]
fn test_a_read_only_file_of_an_earlier_run_is_removed() {
    let temp = Temp::new("cc-readonly");
    let installer = temp.path().join("thoron_mini_installer.exe");
    fs::write(&installer, b"MZ").unwrap();
    let tools = tools(temp.path());
    let work = temp.path().join("work");
    prepare(&installer, &work, &installer, &tools).unwrap();
    let python = work.join("in/python/Lib/os.py");
    fs::create_dir_all(python.parent().unwrap()).unwrap();
    fs::write(&python, "x").unwrap();
    let mut permissions = fs::metadata(&python).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&python, permissions).unwrap();
    prepare(&installer, &work, &installer, &tools).unwrap();
    assert!(!work.join("in/python").exists());
}

#[test]
fn test_a_folder_of_something_else_is_not_emptied() {
    let temp = Temp::new("cc-other");
    let installer = temp.path().join("thoron_mini_installer.exe");
    fs::write(&installer, b"MZ").unwrap();
    let tools = tools(temp.path());
    let work = temp.path().join("Documents");
    fs::create_dir_all(work.join("sub")).unwrap();
    let kept = work.join("sub").join("letter.txt");
    fs::write(&kept, "mine").unwrap();
    match prepare(&installer, &work, &installer, &tools) {
        Err(Refused::NotAWorkFolder(why)) => assert!(why.contains(WSB), "{why}"),
        other => panic!("not refused: {other:?}"),
    }
    assert_eq!(fs::read_to_string(&kept).unwrap(), "mine");
    let names: Vec<String> = fs::read_dir(&work)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["sub"]);
    // a file is not a folder to fill either
    assert!(matches!(
        prepare(&installer, &kept, &installer, &tools),
        Err(Refused::NotAWorkFolder(_))
    ));
    assert!(kept.is_file());
}

#[test]
fn test_a_missing_program_inside_is_refused() {
    let temp = Temp::new("cc-notools");
    let installer = temp.path().join("thoron_mini_installer.exe");
    fs::write(&installer, b"MZ").unwrap();
    let empty = temp.path().join("empty");
    fs::create_dir_all(&empty).unwrap();
    match prepare(&installer, &temp.path().join("work"), &installer, &empty) {
        Err(Refused::Exit(stop)) => assert!(stop.0.contains("has no thoron-qa-sandbox-inside.exe"), "{}", stop.0),
        other => panic!("not refused: {other:?}"),
    }
}

// --- StartTests ----------------------------------------------------------------------------------------------------

const ARGS: [&str; 6] = ["--installer", "setup.exe", "--tool", "tool.exe", "--work", "work"];

fn args() -> Vec<String> {
    ARGS.iter().map(|a| a.to_string()).collect()
}

/// main() with a Sandbox program that is there or not and one running or not: its exit status and what it said;
/// nothing is prepared or run.
fn main_with_sandbox(sandbox: PathBuf, running: bool) -> (u8, String) {
    let calls = Cell::new(0);
    let is_running = || running;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path| -> Result<(), Refused> {
        calls.set(calls.get() + 1);
        Ok(())
    };
    let run = |_: &Path, _: f64| -> Map<String, Value> {
        calls.set(calls.get() + 1);
        Map::new()
    };
    let hooks = Hooks {
        sandbox,
        sandbox_running: &is_running,
        prepare: &prepare,
        run: &run,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = main_with(&hooks, &args(), &mut out, &mut err);
    assert_eq!(calls.get(), 0);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn test_no_sandbox_starts_when_it_is_off() {
    let temp = Temp::new("cc-off");
    let (code, said) = main_with_sandbox(temp.path().join("no-WindowsSandbox.exe"), false);
    assert_eq!(code, 1);
    assert!(said.contains("Windows Sandbox is not on"));
}

#[test]
fn test_no_sandbox_starts_when_one_is_open() {
    let temp = Temp::new("cc-open");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let (code, said) = main_with_sandbox(sandbox, true);
    assert_eq!(code, 1);
    assert!(said.contains("open already"));
}

#[test]
fn test_a_folder_of_something_else_stops_the_check() {
    let temp = Temp::new("cc-stops");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let runs = Cell::new(0);
    let is_running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path| -> Result<(), Refused> {
        Err(Refused::NotAWorkFolder("not ours".into()))
    };
    let run = |_: &Path, _: f64| -> Map<String, Value> {
        runs.set(runs.get() + 1);
        Map::new()
    };
    let hooks = Hooks {
        sandbox,
        sandbox_running: &is_running,
        prepare: &prepare,
        run: &run,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 1);
    assert_eq!(runs.get(), 0);
    assert!(String::from_utf8(out).unwrap().contains("NOT STARTED (not ours)"));
}

#[test]
fn test_the_report_shows_the_timeline_and_the_verdict() {
    let mut found = object(passed());
    found.insert("reached".into(), json!("10:00:01 start\n10:20:00 done\n"));
    found.insert(
        "timeline".into(),
        json!([
            [0.0, "chrome and thoron open"],
            [12.34, ["export", 0, "invoked exportPasswordsButton"]],
            [123.5, ["seed", "\u{e9}t\u{e9}"]]
        ]),
    );
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "10:00:01 start\n10:20:00 done\n    0.0  \"chrome and thoron open\"\n   12.3  [\"export\", 0, \"invoked \
         exportPasswordsButton\"]\n  123.5  [\"seed\", \"\\u00e9t\\u00e9\"]\nCHROME PASSWORDS GUIDE CHECK: PASSED\n"
    );
    found.remove("finished");
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out), 1);
    assert!(String::from_utf8(out)
        .unwrap()
        .ends_with("CHROME PASSWORDS GUIDE CHECK: NOT FINISHED\n"));
}

// --- InsideTests ---------------------------------------------------------------------------------------------------

/// The scripts that run inside the Sandbox install Chrome, change the account's password, copy a profile over
/// Chrome's own and shut the PC down: they stop at once anywhere else.
#[test]
fn test_run_ps1_checks_the_account_first() {
    let first = RUN_PS1
        .lines()
        .find(|line| !line.trim().is_empty() && !line.trim_start().starts_with('#'))
        .unwrap();
    assert_eq!(
        first.trim_end_matches('\r'),
        "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 1 }"
    );
}

#[test]
fn test_run_ps1_starts_the_program_inside() {
    assert!(RUN_PS1.contains("$guide = Join-Path $in 'tools\\thoron-qa-sandbox-inside.exe'"));
    assert!(RUN_PS1.contains("$p = Start-Process $guide -ArgumentList 'guide-run' -PassThru"));
    assert!(!RUN_PS1.contains("python"));
}

#[test]
fn test_guide_run_checks_the_account_before_it_reads_anything() {
    // with any other account it says so and ends before known.txt or the environment is read
    let mut err = Vec::new();
    assert_eq!(crate::guide_run::main_with("someone", &mut err), 1);
    assert_eq!(String::from_utf8(err).unwrap(), "only inside Windows Sandbox\n");
    assert_eq!(crate::guide_run::refusal("WDAGUtilityAccount"), None);
}
