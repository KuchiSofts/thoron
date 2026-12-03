// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_thoron_setup_check.py: the parts of the check that run without Windows Sandbox;
//! and `signed()` of about_updater_states_check, which it uses.

use std::cell::Cell;
use std::fs;
use std::path::Path;

use serde_json::{json, Value};
use thoron_qa::about_updater_states_check as st;
use thoron_qa::error::Error;
use thoron_update_manifest as mf;

use super::{object, Temp};
use crate::sandbox_thoron_setup_check::*;

const FIRST: &str = "thoron_159.0.8154.3400_AVX2_mini_installer.exe";
const NEXT: &str = "thoron_159.0.8154.3401_AVX2_mini_installer.exe";

fn passed() -> Value {
    json!({"done": true,
        "first": {"exit": "0", "said": "Thoron 0.1.1 is installed.", "folders": "159.0.8154.3400",
                  "temp_left": "0"},
        "next": {"exit": "0", "said": "Thoron 0.1.2 is installed.", "folders": "159.0.8154.3401", "temp_left": "0"},
        "changed": {"exit": "5", "said": "The download is not the installer Thoron's signed release names, so it \
                                          was deleted and nothing was installed.", "folders": "159.0.8154.3401",
                    "temp_left": "0"},
        "forged": {"exit": "2", "said": "Thoron Setup cannot verify the release (bad_signature).",
                   "folders": "159.0.8154.3401", "temp_left": "0"}})
}

fn versions() -> Versions {
    Versions {
        first: "159.0.8154.3400".into(),
        next: "159.0.8154.3401".into(),
        newer: "159.0.8154.3402".into(),
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    thoron_common::sha256::hex(&thoron_common::sha256::digest(bytes))
}

// --- StepFolderTests -----------------------------------------------------------------------------------------------

fn load(www: &Path, step: &str) -> (Vec<u8>, Vec<u8>, std::path::PathBuf) {
    let folder = www.join(step);
    let raw = fs::read(folder.join(mf::MANIFEST_NAME)).unwrap();
    let sig = fs::read(folder.join(mf::SIGNATURE_NAME)).unwrap();
    (raw, sig, folder)
}

fn release<'a>(step: &'a str, version: &'a str, thoron: &'a str, installer: &'a [u8], name: &'a str) -> Release<'a> {
    Release {
        step,
        version,
        thoron,
        installer,
        name,
        min_updater: "159.0.8154.3400",
        named: None,
        forge: false,
    }
}

fn full_entry(raw: &[u8]) -> Value {
    let data = thoron_qa::py::loads_bytes(raw).unwrap();
    data["packages"][VARIANT]["installed"]["full"].clone()
}

#[test]
fn test_a_release_names_its_installer_and_holds_its_signature() {
    let temp = Temp::new("setup-first");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &release("first", "159.0.8154.3400", "0.1.1", b"installer A", "a.exe"),
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, folder) = load(www, "first");
    assert!(mf::signature_holds(&raw, &sig, &public));
    let entry = full_entry(&raw);
    assert_eq!(entry["sha256"], json!(sha256_hex(b"installer A")));
    assert_eq!(
        entry["url"],
        json!("https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/a.exe")
    );
    let mut names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["a.exe", mf::MANIFEST_NAME, mf::SIGNATURE_NAME]);
}

#[test]
fn test_a_changed_installer_differs_from_what_the_signed_manifest_names() {
    let temp = Temp::new("setup-changed");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &Release {
            named: Some(b"installer B."),
            ..release("changed", "159.0.8154.3402", "0.1.3", b"installer B!", "b.exe")
        },
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, folder) = load(www, "changed");
    assert!(mf::signature_holds(&raw, &sig, &public));
    let entry = full_entry(&raw);
    assert_eq!(entry["size"], json!(fs::metadata(folder.join("b.exe")).unwrap().len()));
    assert_ne!(
        entry["sha256"],
        json!(sha256_hex(&fs::read(folder.join("b.exe")).unwrap()))
    );
}

#[test]
fn test_a_forged_manifest_does_not_hold_its_signature() {
    let temp = Temp::new("setup-forged");
    let www = temp.path();
    let public = mf::public_key_of(&st::test_key());
    step_folder(
        www,
        &Release {
            forge: true,
            ..release("forged", "159.0.8154.3402", "0.1.3", b"installer B", "b.exe")
        },
        &st::test_key(),
    )
    .unwrap();
    let (raw, sig, _) = load(www, "forged");
    assert!(!mf::signature_holds(&raw, &sig, &public));
}

// --- ProblemTests --------------------------------------------------------------------------------------------------

#[test]
fn test_a_run_where_every_step_did_what_it_should_passes() {
    assert_eq!(problems(&object(passed()), &versions()), Vec::<String>::new());
}

#[test]
fn test_each_wrong_outcome_is_named() {
    let mut bad = passed();
    bad["changed"] = json!({"exit": "0", "folders": "159.0.8154.3401,159.0.8154.3402", "said": "is installed",
                            "temp_left": "0"});
    bad["next"] = json!({"exit": "4", "folders": "159.0.8154.3401", "said": "could not reach", "temp_left": "0"});
    bad["forged"]["said"] = json!("something else");
    let found = problems(&object(bad), &versions());
    assert_eq!(found.len(), 4, "{found:?}");
    assert!(found.contains(
        &"changed: the version folders are ['159.0.8154.3401', '159.0.8154.3402'], not ['159.0.8154.3401'] as after \
          next"
            .to_string()
    ));
    assert!(found.iter().any(|f| f.contains("could not reach")));
    assert!(found.contains(
        &"forged: Setup's message does not say 'cannot verify the release (bad_signature)': 'something else'"
            .to_string()
    ));
}

#[test]
fn test_forged_needs_a_bad_signature_not_any_failed_verification() {
    let mut bad = passed();
    bad["forged"]["said"] = json!("Thoron Setup cannot verify the release (expired).");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec![
            "forged: Setup's message does not say 'cannot verify the release (bad_signature)': 'Thoron Setup cannot \
             verify the release (expired).'"
        ]
    );
}

#[test]
fn test_changed_and_forged_may_not_remove_a_version_either() {
    let mut bad = passed();
    bad["forged"]["folders"] = json!("");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec!["forged: the version folders are [], not ['159.0.8154.3401'] as after next"]
    );
}

#[test]
fn test_a_download_left_in_setups_folder_is_named() {
    let mut bad = passed();
    bad["changed"]["temp_left"] = json!("1");
    bad["forged"].as_object_mut().unwrap().remove("temp_left");
    assert_eq!(
        problems(&object(bad), &versions()),
        vec![
            "changed: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it ('1' left)",
            "forged: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it (None left)",
        ]
    );
}

#[test]
fn test_the_sandbox_script_records_what_setup_left_behind() {
    assert!(RUN.contains("temp_left = \"$left\""));
    assert!(RUN.contains("Join-Path $env:TEMP 'ThoronSetup'"));
    assert!(RUN.starts_with(&format!("{GUARD}\n$ErrorActionPreference = 'Continue'\n")));
}

#[test]
fn test_the_version_comes_from_the_installers_name() {
    assert_eq!(
        installer_version(Path::new("thoron_159.0.8154.3401_AVX2_mini_installer.exe")).unwrap(),
        "159.0.8154.3401"
    );
    assert!(matches!(
        installer_version(Path::new("mini_installer.exe")),
        Err(Error::Value(_))
    ));
}

// --- PrepareTests --------------------------------------------------------------------------------------------------

struct Prepared {
    temp: Temp,
}

impl Prepared {
    fn new(name: &str) -> Prepared {
        let temp = Temp::new(name);
        fs::write(temp.path().join("thoron_setup_for_tests.exe"), b"setup").unwrap();
        for name in [FIRST, NEXT] {
            fs::write(temp.path().join(name), format!("installer {name}")).unwrap();
        }
        Prepared { temp }
    }

    fn work(&self) -> std::path::PathBuf {
        self.temp.path().join("work")
    }

    fn prepare(&self, first: &str, nxt: &str) -> thoron_qa::Result<Versions> {
        let root = self.temp.path();
        prepare(
            &self.work(),
            &root.join("thoron_setup_for_tests.exe"),
            &root.join(first),
            &root.join(nxt),
            &st::test_key(),
        )
    }
}

fn value_error(result: thoron_qa::Result<Versions>) -> String {
    match result {
        Err(Error::Value(text)) => text,
        other => panic!("not a ValueError: {other:?}"),
    }
}

#[test]
fn test_the_sandbox_script_stops_outside_the_sandbox_account() {
    let p = Prepared::new("setup-guard");
    assert_eq!(p.prepare(FIRST, NEXT).unwrap(), versions());
    let bytes = fs::read(p.work().join("in").join("run.ps1")).unwrap();
    let text = String::from_utf8(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap().to_vec()).unwrap();
    assert_eq!(
        text.lines().next().unwrap(),
        "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }"
    );
    assert!(text.contains("\r\n"));
}

#[test]
fn test_next_must_be_newer_than_first() {
    let p = Prepared::new("setup-newer");
    fs::create_dir_all(p.work().join("keep")).unwrap();
    for (first, nxt) in [(FIRST, FIRST), (NEXT, FIRST)] {
        assert!(value_error(p.prepare(first, nxt)).contains("is not newer than"));
    }
    assert!(p.work().join("keep").is_dir()); // refused before anything was deleted
}

#[test]
fn test_a_work_folder_with_other_files_is_not_deleted() {
    let p = Prepared::new("setup-others");
    fs::create_dir_all(p.work().join("in")).unwrap();
    fs::write(p.work().join("notes.txt"), "mine").unwrap();
    assert!(value_error(p.prepare(FIRST, NEXT)).contains("holds more than this check writes there (notes.txt)"));
    assert_eq!(fs::read_to_string(p.work().join("notes.txt")).unwrap(), "mine");
}

#[test]
fn test_a_work_folder_that_is_a_file_is_refused() {
    let p = Prepared::new("setup-file");
    fs::write(p.work(), "a file").unwrap();
    assert!(value_error(p.prepare(FIRST, NEXT)).contains("is not a folder"));
    assert!(p.work().is_file());
}

#[test]
fn test_a_work_folder_of_an_earlier_run_is_made_again() {
    let p = Prepared::new("setup-again");
    fs::create_dir_all(p.work().join("out")).unwrap();
    fs::write(p.work().join("out").join("results.json"), "{}").unwrap();
    fs::create_dir_all(p.work().join("in")).unwrap();
    fs::write(p.work().join("thoron-setup.wsb"), "<Configuration/>").unwrap();
    p.prepare(FIRST, NEXT).unwrap();
    let mut names: Vec<String> = fs::read_dir(p.work())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, vec!["in", "out"]);
    assert_eq!(fs::read_dir(p.work().join("out")).unwrap().count(), 0);
}

// --- SandboxGuardTests ---------------------------------------------------------------------------------------------

const ARGS: [&str; 8] = ["--setup", "s.exe", "--first", FIRST, "--next", NEXT, "--work", "w"];

fn args() -> Vec<String> {
    ARGS.iter().map(|a| a.to_string()).collect()
}

/// What a test saw: the calls of each hook.
#[derive(Default)]
struct Calls {
    running: Cell<usize>,
    prepare: Cell<usize>,
    start: Cell<usize>,
    close: Cell<usize>,
}

fn bump(cell: &Cell<usize>) {
    cell.set(cell.get() + 1);
}

#[test]
fn test_a_sandbox_that_already_runs_is_not_touched() {
    let temp = Temp::new("setup-running");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let calls = Calls::default();
    let running = || {
        bump(&calls.running);
        true
    };
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        bump(&calls.prepare);
        Ok(versions())
    };
    let start = |_: &Path| -> std::io::Result<()> {
        bump(&calls.start);
        Ok(())
    };
    let close = || bump(&calls.close);
    let hooks = Hooks {
        sandbox,
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(
        run(&hooks, temp.path(), 1.0)["error"],
        json!("a Windows Sandbox already runs; only one can, and this check closes its own at the end")
    );
    assert_eq!(calls.prepare.get(), 0);
    assert_eq!(calls.start.get(), 0);
    assert_eq!(calls.close.get(), 0);
    let said = String::from_utf8(out).unwrap();
    assert!(said.lines().next().unwrap().contains("refused"));
}

#[test]
fn test_nothing_starts_without_windows_sandbox() {
    let temp = Temp::new("setup-off");
    let calls = Calls::default();
    let running = || {
        bump(&calls.running);
        false
    };
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        bump(&calls.prepare);
        Ok(versions())
    };
    let start = |_: &Path| -> std::io::Result<()> { Ok(()) };
    let close = || {};
    let hooks = Hooks {
        sandbox: temp.path().join("missing.exe"),
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(calls.running.get(), 0);
    assert_eq!(calls.prepare.get(), 0);
}

#[test]
fn test_a_refused_work_folder_ends_the_check() {
    let temp = Temp::new("setup-refused");
    let sandbox = temp.path().join("WindowsSandbox.exe");
    fs::write(&sandbox, b"").unwrap();
    let calls = Calls::default();
    let running = || false;
    let prepare = |_: &Path, _: &Path, _: &Path, _: &Path| -> thoron_qa::Result<Versions> {
        Err(Error::Value("--work w holds more".into()))
    };
    let start = |_: &Path| -> std::io::Result<()> {
        bump(&calls.start);
        Ok(())
    };
    let close = || bump(&calls.close);
    let hooks = Hooks {
        sandbox,
        sandbox_running: &running,
        prepare: &prepare,
        start: &start,
        close: &close,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main_with(&hooks, &args(), &mut out, &mut err), 2);
    assert_eq!(calls.start.get(), 0);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "THORON SETUP CHECK: refused (--work w holds more)\n"
    );
}

// --- about_updater_states_check.signed -----------------------------------------------------------------------------

#[test]
fn test_signed_makes_a_manifest_its_key_signs() {
    use crate::about_updater_states_check::signed;
    use thoron_update_manifest::json::Value as Manifest;
    let packages = Manifest::map([(
        VARIANT,
        Manifest::map([(
            "installed",
            Manifest::map([(
                "full",
                Manifest::map([
                    (
                        "url",
                        Manifest::from("https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/a.exe"),
                    ),
                    ("size", Manifest::from(3)),
                    ("sha256", Manifest::from(sha256_hex(b"abc"))),
                ]),
            )]),
        )]),
    )]);
    let (raw, sig) = signed("159.0.8154.3400", packages, None, &st::test_key(), st::THORON_VERSION).unwrap();
    assert!(mf::signature_holds(&raw, &sig, &mf::public_key_of(&st::test_key())));
    let data = thoron_qa::py::loads_bytes(&raw).unwrap();
    assert_eq!(data["channel"], json!("stable"));
    assert_eq!(data["version"], json!("159.0.8154.3400"));
    assert_eq!(data["min_updater_version"], json!("159.0.8154.3400")); // the version itself when not given
    assert_eq!(data["thoron_version"], json!("0.1.1"));
    assert_eq!(data["critical"], json!(false));
}
