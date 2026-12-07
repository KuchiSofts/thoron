// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-policy-netlog`: the parts of the check that do not need Windows Sandbox.

use std::fs;
use std::path::Path;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Value};
use thoron_qa::sandbox_install_check::read_results;

use super::fake_system::FakeSystem;
use super::Temp;
use crate::logon;
use crate::sandbox_policy_netlog::*;

fn hosts(pairs: &[(&str, i64)]) -> Hosts {
    pairs.iter().map(|(h, n)| (h.to_string(), *n)).collect()
}

fn without() -> Hosts {
    hosts(&[
        ("www.google.com", 2),
        ("update.googleapis.com", 20),
        ("edgedl.me.gvt1.com", 19),
        ("safebrowsing.googleapis.com", 1),
        ("clients2.google.com", 1),
    ])
}

fn none() -> Vec<String> {
    Vec::new()
}

#[test]
fn test_policies_that_switch_their_hosts_off() {
    assert_eq!(
        compare(&without(), &hosts(&[("clients2.google.com", 1)])),
        (none(), none())
    );
    // fewer is what it does
    assert_eq!(
        compare(&without(), &hosts(&[("update.googleapis.com", 3)])),
        (none(), none())
    );
}

#[test]
fn test_a_host_still_asked_or_never_asked() {
    let (problems, _) = compare(
        &without(),
        &hosts(&[("update.googleapis.com", 20), ("safebrowsing.googleapis.com", 1)]),
    );
    assert_eq!(
        problems,
        vec![
            "ComponentUpdatesEnabled: update.googleapis.com was asked as often with the policy (20 against 20)",
            "SafeBrowsingProtectionLevel: safebrowsing.googleapis.com was still asked with the policy (1 request(s))",
        ]
    );
    let mut quiet = without();
    quiet.remove("safebrowsing.googleapis.com");
    let (problems, notes) = compare(&quiet, &Hosts::new());
    assert_eq!(problems, none());
    assert_eq!(
        notes,
        vec![
            "SafeBrowsingProtectionLevel: safebrowsing.googleapis.com was not asked even without the policy; \
             nothing to switch off here"
        ]
    );
}

#[test]
fn test_the_report_lists_every_host_of_both_runs() {
    let text = report(&hosts(&[("a.example", 2)]), &hosts(&[("b.example", 1)]), 240.0);
    assert!(text.contains("| `a.example` | 2 | 0 |"));
    assert!(text.contains("| `b.example` | 0 | 1 |"));
    assert!(text.contains("`ComponentUpdatesEnabled` = 0"));
}

#[test]
fn test_the_sandbox_is_online_and_the_policies_go_where_thoron_reads_them() {
    let config = wsb(Path::new(r"C:\work")); // privacy-check: allow
    assert!(config.contains("<Networking>Default</Networking>"));
    assert_eq!(config.matches("<Networking>").count(), 1);
    assert!(
        config.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe policy-netlog-logon</Command>")
    );
    assert!(!config.contains("powershell"));
    assert_eq!(POLICY_KEY, r"HKLM:\SOFTWARE\Policies\Chromium");
    let (system, _) = logged_on(&FakeSystem::sandbox, |_| {});
    assert!(system
        .done
        .borrow()
        .iter()
        .any(|step| step.contains(r"--log-net-log=C:\ThoronTest\out\netlog-with.json")));
    assert_eq!(system.done.borrow().last().unwrap(), "Stop-Computer -Force");
    let names: Vec<&str> = INSIDE_COMMANDS.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, [LOGON]);
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const HOME: &str = r"C:\Users\WDAGUtilityAccount\AppData\Local"; // privacy-check: allow (the Sandbox's account)
const INSTALLER: &str = r"C:\ThoronTest\in\thoron_AVX2_mini_installer.exe";
const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const TRACE: &str = r"C:\ThoronTest\out\trace.txt";

/// The Sandbox as the check leaves it at logon: the installer, the program inside, 240 seconds and the policies;
/// `change` changes it before the logon runs. The system and the logon's exit status.
fn logged_on(make: &dyn Fn() -> FakeSystem, change: impl FnOnce(&mut FakeSystem)) -> (FakeSystem, u8) {
    let mut system = make();
    system.put(INSTALLER, b"MZ");
    system.put(r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe", b"MZ");
    system.put(r"C:\ThoronTest\in\seconds.txt", b"240");
    system.put(r"C:\ThoronTest\in\policies.txt", policies_text().as_bytes());
    change(&mut system);
    let mut out = Vec::new();
    let code = logon(&system, &mut out);
    assert!(out.is_empty() || code == 2);
    (system, code)
}

/// out\results.json as the logon left it, as a value.
fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').expect("a BOM first");
    let text = text.strip_suffix("\r\n").expect("a CRLF last");
    let value: Value = thoron_common::pyjson::loads(text).unwrap();
    // the same text as ConvertTo-Json -Depth 4 writes for the value it holds
    let ps = ps_of(&value);
    assert_eq!(powershell::convert_to_json(&ps, 4), text);
    ps
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Null => Ps::Null,
        Value::Bool(b) => Ps::Bool(*b),
        n @ (Value::Int(_) | Value::Float(_)) => n.as_i64().map_or_else(|| Ps::Double(n.as_f64().unwrap()), Ps::Int),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        Value::List(items) => Ps::List(items.iter().map(ps_of).collect()),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
    }
}

fn browser(run: &str) -> String {
    [
        format!(r"start {HOME}\Thoron\Application\thoron.exe --headless=new"),
        format!(r"--user-data-dir={HOME}\Temp\profile-{run} --no-first-run --no-default-browser-check"),
        format!(r"--log-net-log=C:\ThoronTest\out\netlog-{run}.json --net-log-capture-mode=Default about:blank"),
    ]
    .join(" ")
}

#[test]
fn test_the_logon_installs_and_runs_without_then_with_the_policies() {
    let (system, code) = logged_on(&FakeSystem::sandbox, |_| {});
    assert_eq!(code, 0);
    let key = POLICY_KEY;
    let mut steps = vec![
        format!(r"copy {INSTALLER} {HOME}\Temp\thoron_AVX2_mini_installer.exe"),
        format!(r"start {HOME}\Temp\thoron_AVX2_mini_installer.exe --silent --do-not-launch-chrome"),
        "wait 0 300000".to_string(),
        browser("without"),
        "sleep 240000".into(),
        "kill thoron".into(),
        "sleep 5000".into(),
        format!("New-Item {key} -Force"),
    ];
    for (name, value, _, _) in POLICIES {
        steps.push(format!("New-ItemProperty {key} {name}={value}"));
    }
    steps.extend([
        browser("with"),
        "sleep 240000".into(),
        "kill thoron".into(),
        "sleep 5000".into(),
        format!("Set-Content {RESULTS}"),
        "Stop-Computer -Force".into(),
    ]);
    assert_eq!(*system.done.borrow(), steps);
    // the order of [ordered]@{}, the policies in Get-Member's order, the launch times in seconds
    let expected = Ps::ordered([
        ("install_exit", Ps::Int(0)),
        ("launched_without", Ps::Double(1_764_763_200.25)),
        (
            "policies",
            Ps::List(
                [
                    "AIModeSettings",
                    "BlockExternalExtensions",
                    "BrowserNetworkTimeQueriesEnabled",
                    "ComponentUpdatesEnabled",
                    "SafeBrowsingProtectionLevel",
                ]
                .map(Ps::from)
                .to_vec(),
            ),
        ),
        ("launched_with", Ps::Double(1_764_763_445.25)),
        ("done", Ps::Bool(true)),
    ]);
    assert_eq!(results(&system), expected);
    assert_eq!(
        system.text(TRACE).unwrap(),
        "\u{feff}12:34:56 install\r\n12:34:56 run without\r\n12:34:56 run with\r\n12:34:56 done\r\n"
    );
    let registry = system.registry.borrow();
    let values: Vec<(String, i32)> = POLICIES.iter().map(|(n, v, _, _)| (n.to_string(), *v as i32)).collect();
    assert_eq!(registry[key], values);
}

#[test]
fn test_the_check_reads_what_the_logon_writes() {
    let (system, _) = logged_on(&FakeSystem::sandbox, |_| {});
    let work = Temp::new("policy-netlog-results");
    let path = work.path().join("results.json");
    fs::write(&path, system.files.borrow()[RESULTS].clone()).unwrap();
    let found = read_results(&path);
    assert_eq!(found["done"], json!(true));
    assert_eq!(found["install_exit"], json!(0));
    assert_eq!(found["launched_without"].as_f64(), Some(1_764_763_200.25));
    assert_eq!(found["policies"].as_array().map(Vec::len), Some(POLICIES.len()));
}

#[test]
fn test_a_step_that_threw_ends_the_runs_with_its_message() {
    // no installer in `in`: Copy-Item $null threw
    let (system, code) = logged_on(&FakeSystem::sandbox, |s| {
        s.files.borrow_mut().remove(INSTALLER);
    });
    assert_eq!(code, 0);
    assert_eq!(
        results(&system),
        Ps::ordered([("error", Ps::from(NO_INSTALLER)), ("done", Ps::Bool(true))])
    );
    assert_eq!(system.text(TRACE).unwrap(), "\u{feff}12:34:56 done\r\n");
    assert_eq!(
        *system.done.borrow(),
        [format!("Set-Content {RESULTS}"), "Stop-Computer -Force".to_string()]
    );

    // the install did not leave thoron.exe: Start-Process threw, after the run's time was kept
    let exe = format!(r"{HOME}\Thoron\Application\thoron.exe");
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.not_starting.push(exe.clone()));
    let found = results(&system);
    assert_eq!(found.get("install_exit"), Some(&Ps::Int(0)));
    assert!(found.get("launched_without").is_some());
    assert!(found.get("launched_with").is_none());
    let missing = std::io::Error::from_raw_os_error(2);
    assert_eq!(found.get("error"), Some(&Ps::Str(crate::logon::start_failed(&missing))));

    // more than one `=`, no name, a value that is no number: [int] or New-ItemProperty threw
    for (line, error) in [
        ("AIModeSettings=1=2", LIST_VALUE.to_string()),
        ("=1", NO_NAME.to_string()),
        ("AIModeSettings=one", logon::to_int("one").unwrap_err()),
    ] {
        let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
            s.put(
                r"C:\ThoronTest\in\policies.txt",
                format!("A=1\n{line}\nB=0\n").as_bytes(),
            )
        });
        let found = results(&system);
        assert_eq!(found.get("error"), Some(&Ps::Str(error)), "{line}");
        assert!(found.get("policies").is_none());
        assert_eq!(system.registry.borrow()[POLICY_KEY], [("A".to_string(), 1)]);
        assert!(!system.done.borrow().contains(&browser("with")));
    }
}

#[test]
fn test_the_run_length_and_the_installer_that_does_not_end() {
    // no number in seconds.txt: $seconds never set, Start-Sleep threw after the first launch
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(r"C:\ThoronTest\in\seconds.txt", b"soon")
    });
    assert_eq!(results(&system).get("error"), Some(&Ps::Str(NO_SECONDS.into())));
    assert!(system.done.borrow().contains(&browser("without")));
    assert!(!system.done.borrow().contains(&"kill thoron".to_string()));
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.put(r"C:\ThoronTest\in\seconds.txt", b"-5"));
    let error = results(&system).get("error").map(Ps::text).unwrap_or_default();
    assert!(error.starts_with("Cannot validate argument on parameter 'Seconds'. The -5 argument is less than"));
    // more than Start-Sleep takes (measured in Windows PowerShell 5.1)
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(r"C:\ThoronTest\in\seconds.txt", b"2147484")
    });
    assert_eq!(
        results(&system).get("error"),
        Some(&Ps::from(
            "Cannot validate argument on parameter 'Seconds'. The 2147484 argument is greater than the maximum \
             allowed range of 2147483. Supply an argument that is less than or equal to 2147483 and then try the \
             command again."
        ))
    );
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.put(r"C:\ThoronTest\in\seconds.txt", b"2147483")
    });
    assert!(results(&system).get("error").is_none());
    assert!(system.done.borrow().contains(&"sleep 2147483000".to_string()));
    // no seconds.txt at all: [int]$null is 0
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| {
        s.files.borrow_mut().remove(r"C:\ThoronTest\in\seconds.txt");
    });
    assert!(results(&system).get("error").is_none());
    assert!(system.done.borrow().contains(&"sleep 0".to_string()));

    // an installer still running after five minutes is ended, and its exit code is then -1
    let installer = format!(r"{HOME}\Temp\thoron_AVX2_mini_installer.exe");
    let (system, _) = logged_on(&FakeSystem::sandbox, |s| s.hanging.push(installer.clone()));
    assert_eq!(results(&system).get("install_exit"), Some(&Ps::Int(-1)));
    let done = system.done.borrow();
    let wait = done.iter().position(|step| step == "wait 0 300000").unwrap();
    assert_eq!(done[wait + 1], "kill 0");
}

#[test]
fn test_the_logon_stops_outside_the_sandbox() {
    let (system, code) = logged_on(&FakeSystem::elsewhere, |_| {});
    assert_eq!(code, 2);
    assert!(system.done.borrow().is_empty());
    assert!(system.text(RESULTS).is_none());
    assert!(system.registry.borrow().is_empty());
}

#[test]
fn test_launch_times_divide_as_powershell_divides() {
    assert_eq!(unix_seconds(1_764_763_200_000), Ps::Int(1_764_763_200));
    assert_eq!(unix_seconds(1_764_763_200_250), Ps::Double(1_764_763_200.25));
    assert_eq!(powershell::double_json(1_764_763_200.001), "1764763200.001");
}

#[test]
fn test_the_check_puts_the_program_inside_under_in_tools() {
    let work = Temp::new("policy-netlog-prepare");
    let tools = work.path().join("tools");
    fs::create_dir_all(&tools).unwrap();
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"MZ").unwrap();
    let installer = work.path().join("thoron_AVX2_mini_installer.exe");
    fs::write(&installer, b"MZ").unwrap();
    let scratch = work.path().join("work");
    let config = prepare(&installer, &scratch, &tools, 240.9).unwrap();
    let input = scratch.join("in");
    assert!(input.join("tools").join("thoron-qa-sandbox-inside.exe").is_file());
    assert!(input.join("thoron_AVX2_mini_installer.exe").is_file());
    assert!(!input.join("run.ps1").exists());
    assert_eq!(fs::read_to_string(input.join("seconds.txt")).unwrap(), "240");
    assert!(fs::read_to_string(config).unwrap().contains("policy-netlog-logon"));
    // the only program in `in` itself is the installer, so the logon takes it
    let programs: Vec<String> = fs::read_dir(&input)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".exe"))
        .collect();
    assert_eq!(programs, ["thoron_AVX2_mini_installer.exe"]);
}
