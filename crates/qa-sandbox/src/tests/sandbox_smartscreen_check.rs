// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-sandbox sandbox-smartscreen-check`: the install guide's SmartScreen step (ROADMAP D.2), the
//! reading of the results.

use std::path::Path;

use thoron_common::powershell::{self, Ps};
use thoron_common::pyjson::{json, Value};
use thoron_qa::uia::fake::{Node, World};

use super::fake_system::FakeSystem;
use super::{merge, object, Temp};
use crate::logon;
use crate::sandbox_smartscreen_check::*;

#[test]
fn test_the_warning_and_run_anyway_pass() {
    let found = object(
        json!({"marked": "[ZoneTransfer]\nZoneId=3", "warning": true, "more_info": true,
        "run_anyway": true, "installer_started": true}),
    );
    assert_eq!(problems(&found), Vec::<String>::new());
}

#[test]
fn test_no_warning_but_the_installer_started_passes() {
    let found = object(json!({"marked": "ZoneId=3", "warning": false, "started_without_warning": true}));
    assert_eq!(problems(&found), Vec::<String>::new());
}

#[test]
fn test_each_failure_is_named() {
    let base = object(
        json!({"marked": "ZoneId=3", "warning": true, "more_info": true, "run_anyway": true,
        "installer_started": true}),
    );
    assert_eq!(
        problems(&merge(&[&base, &object(json!({"run_anyway": false}))])).len(),
        1
    );
    assert_eq!(
        problems(&merge(&[&base, &object(json!({"installer_started": false}))])).len(),
        1
    );
    assert_eq!(problems(&object(json!({"marked": "", "warning": false}))).len(), 2);
}

#[test]
fn test_the_download_is_marked_with_the_release_address() {
    assert_eq!(
        zone_identifier(),
        format!(
            "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://github.com/KuchiSofts/thoron/releases\r\nHostUrl={RELEASE_URL}"
        )
    );
}

// --- inside the Sandbox --------------------------------------------------------------------------------------------

const RESULTS: &str = r"C:\ThoronTest\out\results.json";
const WINDOW: i32 = 50032;
const TEXT: i32 = 50020;
const DOWNLOAD: &str = r"C:\Users\WDAGUtilityAccount\Downloads\thoron_AVX2_mini_installer.exe"; // privacy-check: allow

fn file() -> String {
    DOWNLOAD.into()
}

/// The Sandbox with the installer in `in` and the processes Get-Process names; `change` changes it.
fn sandbox(change: impl FnOnce(&mut FakeSystem)) -> FakeSystem {
    let mut system = FakeSystem::sandbox();
    system.env.push(("USERPROFILE", r"C:\Users\WDAGUtilityAccount".into())); // privacy-check: allow
    system.put(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe", b"MZ");
    system.names = vec![
        (0, "Idle"),
        (4, "System"),
        (100, "explorer"),
        (300, "smartscreen"),
        (400, "thoron_AVX2_mini_installer"),
        (500, "svchost"),
        (501, "svchost"),
    ];
    change(&mut system);
    system
}

/// The taskbar; SmartScreen's warning (a link, a button, and the button the link adds, which shows from
/// `added_at` on); the installer's question (with a text of a process that is gone).
fn desktop(added_at: f64) -> Vec<Node> {
    vec![
        Node::new("").pid(100).class("Shell_TrayWnd").kind(WINDOW),
        Node::new("")
            .pid(300)
            .class("Windows.UI.Core.CoreWindow")
            .kind(WINDOW)
            .with(vec![
                Node::new("MoreInfoLink").pid(300).kind(HYPERLINK).invokable(),
                Node::new("CancelButton").named("Don't run").pid(300),
                Node::new("RunAnywayButton")
                    .named("Run anyway")
                    .pid(300)
                    .invokable()
                    .from(added_at),
            ]),
        Node::new("")
            .pid(400)
            .class("#32770")
            .kind(WINDOW)
            .with(vec![Node::new("").pid(999).kind(TEXT)]),
    ]
}

fn ps_of(value: &Value) -> Ps {
    match value {
        Value::Bool(b) => Ps::Bool(*b),
        Value::Str(s) => Ps::Str(s.to_string_lossy()),
        n @ (Value::Int(_) | Value::Float(_)) => Ps::Int(n.as_i64().unwrap()),
        Value::List(items) => Ps::List(items.iter().map(ps_of).collect()),
        Value::Map(map) => Ps::Ordered(map.iter().map(|(k, v)| (k.to_string_lossy(), ps_of(v))).collect()),
        Value::Null => Ps::Null,
    }
}

/// out\results.json as the logon left it, checked to be what ConvertTo-Json -Depth 5 wrote for it.
fn results(system: &FakeSystem) -> Ps {
    let text = system.text(RESULTS).expect("results.json");
    let text = text.strip_prefix('\u{feff}').expect("a BOM first");
    let text = text.strip_suffix("\r\n").expect("a CRLF last");
    let ps = ps_of(&thoron_common::pyjson::loads(text).unwrap());
    assert_eq!(powershell::convert_to_json(&ps, 5), text);
    ps
}

fn strings(items: &[&str]) -> Ps {
    Ps::List(items.iter().map(|s| Ps::from(*s)).collect())
}

fn windows_seen() -> Ps {
    strings(&[
        "explorer: Shell_TrayWnd [] {}",
        "smartscreen: Windows.UI.Core.CoreWindow [smartscreen] {Hyperlink=1 Button=1}",
        "thoron_AVX2_mini_installer: #32770 [] {Text=1}",
    ])
}

#[test]
fn test_the_logon_presses_more_info_then_run_anyway() {
    let system = sandbox(|_| {});
    let world = World::new(desktop(2.5))
        .process("smartscreen", &[300])
        .process("thoron_AVX2_mini_installer", &[400]);
    let mut out = Vec::new();
    assert_eq!(logon(&system, &world, &mut out), 0);
    assert!(out.is_empty());
    let mut marked = zone_identifier();
    marked.push_str("\r\n");
    assert_eq!(
        results(&system),
        Ps::ordered([
            ("reached", Ps::from("run anyway")),
            ("marked", Ps::Str(marked.clone())),
            ("warning", Ps::Bool(true)),
            (
                "processes",
                strings(&[
                    "explorer",
                    "Idle",
                    "smartscreen",
                    "svchost",
                    "System",
                    "thoron_AVX2_mini_installer"
                ]),
            ),
            ("windows", windows_seen()),
            ("started_without_warning", Ps::Bool(false)),
            ("buttons_before", Ps::Int(1)),
            ("more_info", Ps::Bool(true)),
            ("buttons_after", Ps::Int(2)),
            ("run_anyway", Ps::Bool(true)),
            ("installer_started", Ps::Bool(true)),
            ("installer_windows", Ps::Int(1)),
            ("done", Ps::Bool(true)),
        ])
    );
    // the download's mark, written as Set-Content writes it
    assert_eq!(system.text(&format!("{}:Zone.Identifier", file())).unwrap(), marked);
    assert_eq!(world.log(), ["invoke MoreInfoLink", "invoke Run anyway"]);
    assert_eq!(world.slept(), [1.0, 2.0, 1.0, 5.0, 2.0]);
    let steps = system.done.borrow().clone();
    let order = [
        "resolve www.microsoft.com".to_string(),
        r"mkdir C:\Users\WDAGUtilityAccount\Downloads".into(), // privacy-check: allow
        format!(
            r"copy C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe {}",
            file()
        ),
        format!("start explorer.exe \"{}\"", file()),
        "kill thoron_AVX2_mini_installer".into(),
        "kill setup".into(),
        format!("Set-Content {RESULTS}"),
        "shutdown.exe /s /t 0".into(),
    ];
    let mut last = 0;
    for line in &order {
        last += steps[last..]
            .iter()
            .position(|s| s == line)
            .unwrap_or_else(|| panic!("{line} after step {last}\n{steps:#?}"))
            + 1;
    }
    assert_eq!(steps.last().unwrap(), "shutdown.exe /s /t 0");
}

#[test]
fn test_what_the_logon_wrote_is_what_the_check_reads() {
    let system = sandbox(|_| {});
    let world = World::new(desktop(2.5))
        .process("smartscreen", &[300])
        .process("thoron_AVX2_mini_installer", &[400]);
    logon(&system, &world, &mut Vec::new());
    let temp = Temp::new("smartscreen-read");
    let path = temp.path().join("results.json");
    std::fs::write(&path, system.files.borrow()[RESULTS].clone()).unwrap();
    let found = thoron_qa::sandbox_install_check::read_results(&path);
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out), 0, "{}", String::from_utf8_lossy(&out));
}

#[test]
fn test_an_installer_that_starts_without_a_warning_is_recorded() {
    let system = sandbox(|_| {});
    let world = World::new(desktop(0.0)).process("thoron_AVX2_mini_installer", &[400]);
    logon(&system, &world, &mut Vec::new());
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("open")));
    assert_eq!(found.get("warning"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("started_without_warning"), Some(&Ps::Bool(true)));
    assert_eq!(found.get("buttons_before"), None);
    assert_eq!(found.get("installer_started"), Some(&Ps::Bool(true)));
    assert!(world.log().is_empty());
    assert_eq!(world.slept(), [1.0, 5.0, 2.0]);
}

#[test]
fn test_neither_the_warning_nor_the_installer_is_waited_for_three_minutes() {
    let system = sandbox(|s| s.unresolved.set(3));
    let world = World::new(desktop(0.0));
    logon(&system, &world, &mut Vec::new());
    let found = results(&system);
    assert_eq!(found.get("warning"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("started_without_warning"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("installer_started"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("installer_windows"), Some(&Ps::Int(0)));
    // three tries of the name before it resolved, 2 s apart; then 180 s, a second at a time
    let slept = world.slept();
    assert_eq!(&slept[..3], [2.0, 2.0, 2.0]);
    assert_eq!(slept[3..].iter().filter(|s| **s == 1.0).count(), 180);
    assert_eq!(&slept[slept.len() - 2..], [5.0, 2.0]);
}

#[test]
fn test_a_warning_without_its_link_is_recorded_and_the_installer_waited_for() {
    let system = sandbox(|_| {});
    let warning = Node::new("")
        .pid(300)
        .class("Windows.UI.Core.CoreWindow")
        .kind(WINDOW)
        .with(vec![Node::new("CancelButton").named("Don't run").pid(300)]);
    let world = World::new(vec![warning]).process("smartscreen", &[300]);
    logon(&system, &world, &mut Vec::new());
    let found = results(&system);
    assert_eq!(found.get("more_info"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("buttons_after"), Some(&Ps::Int(1)));
    assert_eq!(found.get("run_anyway"), Some(&Ps::Bool(false)));
    assert_eq!(found.get("installer_started"), Some(&Ps::Bool(false)));
    assert_eq!(world.slept().iter().filter(|s| **s == 1.0).count(), 61);
}

#[test]
fn test_what_threw_ends_the_steps_and_the_pc_still_shuts_down() {
    // UI Automation's desktop could not be had while SmartScreen ran
    let system = sandbox(|_| {});
    let world = World::new(Vec::new()).process("smartscreen", &[300]).without_root();
    logon(&system, &world, &mut Vec::new());
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("open")));
    assert_eq!(
        found.get("error"),
        Some(&Ps::from(
            "Exception calling \"get_RootElement\" with \"0\" argument(s): \"no desktop\""
        ))
    );
    assert_eq!(system.done.borrow().last().unwrap(), "shutdown.exe /s /t 0");
    // no installer in `in`: Copy-Item was given a null path
    let system = sandbox(|s| {
        s.files
            .borrow_mut()
            .remove(r"C:\ThoronTest\in\install\thoron_AVX2_mini_installer.exe");
    });
    logon(&system, &World::new(Vec::new()), &mut Vec::new());
    let found = results(&system);
    assert_eq!(found.get("reached"), Some(&Ps::from("download")));
    assert_eq!(found.get("error"), Some(&Ps::from(logon::NULL_PATH)));
    // Explorer that does not start is written down and the steps go on
    let system = sandbox(|s| s.not_starting = vec!["explorer.exe".into()]);
    logon(&system, &World::new(Vec::new()), &mut Vec::new());
    let found = results(&system);
    assert_eq!(
        found.get("open_error"),
        Some(&Ps::Str(logon::start_failed(&std::io::Error::from_raw_os_error(2))))
    );
    assert_eq!(found.get("error"), None);
}

#[test]
fn test_names_are_sorted_and_kept_once_as_sort_object_unique_keeps_them() {
    let names = ["svchost", "Idle", "svchost", "explorer", "System"]
        .map(String::from)
        .to_vec();
    assert_eq!(sort_unique(names), ["explorer", "Idle", "svchost", "System"]);
    // measured: an empty list and a list of one, as ConvertTo-Json writes them
    let found = Ps::ordered([("a", Ps::List(Vec::new())), ("b", strings(&["x"])), ("c", Ps::Int(0))]);
    assert_eq!(
        powershell::convert_to_json(&found, 5),
        "{\r\n    \"a\":  [\r\n\r\n          ],\r\n    \"b\":  [\r\n              \"x\"\r\n          ],\r\n    \"c\":  0\r\n}"
    );
}

#[test]
fn test_the_logon_refuses_outside_the_sandbox() {
    let system = FakeSystem::elsewhere();
    let world = World::new(Vec::new());
    let mut out = Vec::new();
    assert_eq!(logon(&system, &world, &mut out), 2);
    assert_eq!(String::from_utf8(out).unwrap(), "only inside Windows Sandbox\n");
    assert!(system.text(RESULTS).is_none());
    assert!(world.slept().is_empty());
}

#[test]
fn test_the_sandbox_starts_the_steps_at_logon_with_the_program_from_tools() {
    let wsb = crate::sandbox_smartscreen_check::wsb(Path::new("work"));
    assert!(
        wsb.contains(r"<Command>C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe smartscreen-logon</Command>"),
        "{wsb}"
    );
    assert!(crate::inside_commands().iter().any(|(name, _)| *name == LOGON));
    // a --tools without the program is refused before anything is made
    let temp = Temp::new("smartscreen-tools");
    let work = temp.path().join("work");
    let argv: Vec<String> = [
        "--installer",
        "i.exe",
        "--work",
        work.to_str().unwrap(),
        "--tools",
        temp.path().to_str().unwrap(),
    ]
    .map(String::from)
    .to_vec();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_ne!(main(&argv, &mut out, &mut err), 0);
    assert!(String::from_utf8(err)
        .unwrap()
        .contains("has no thoron-qa-sandbox-inside.exe"));
    assert!(!work.exists());
}

/// SmartScreen's warning as it sometimes comes: already open, no More info link, Don't run on the right and Run
/// anyway on the left (listed first or second in the tree).
fn expanded_warning(run_anyway_first: bool) -> Node {
    let run = Node::new("RunAnywayButton")
        .named("Run anyway")
        .pid(300)
        .at(500.0, 600.0, 120.0, 32.0)
        .invokable();
    let cancel = Node::new("CancelButton")
        .named("Don't run")
        .pid(300)
        .at(640.0, 600.0, 120.0, 32.0)
        .invokable();
    let buttons = if run_anyway_first {
        vec![run, cancel]
    } else {
        vec![cancel, run]
    };
    Node::new("")
        .pid(300)
        .class("Windows.UI.Core.CoreWindow")
        .kind(WINDOW)
        .with(buttons)
}

#[test]
fn test_a_warning_that_came_open_gets_run_anyway_pressed_in_either_tree_order() {
    for first in [true, false] {
        let system = sandbox(|_| {});
        let installer = Node::new("").pid(400).class("#32770").kind(WINDOW);
        let world = World::new(vec![expanded_warning(first), installer])
            .process("smartscreen", &[300])
            .process("thoron_AVX2_mini_installer", &[400]);
        logon(&system, &world, &mut Vec::new());
        let found = results(&system);
        assert_eq!(found.get("expanded"), Some(&Ps::Bool(true)), "first={first}");
        assert_eq!(found.get("more_info"), None);
        assert_eq!(found.get("buttons_before"), Some(&Ps::Int(2)));
        assert_eq!(found.get("run_anyway"), Some(&Ps::Bool(true)));
        assert_eq!(found.get("installer_started"), Some(&Ps::Bool(true)));
        assert_eq!(world.log(), ["invoke Run anyway"], "first={first}");
    }
}

#[test]
fn test_a_warning_that_came_open_and_run_anyway_passes() {
    let found = object(
        json!({"marked": "ZoneId=3", "warning": true, "expanded": true, "run_anyway": true,
        "installer_started": true}),
    );
    assert_eq!(problems(&found), Vec::<String>::new());
    let found = object(
        json!({"marked": "ZoneId=3", "warning": true, "expanded": true, "run_anyway": false,
        "installer_started": false, "buttons_before": 2, "buttons_after": 2}),
    );
    assert_eq!(
        problems(&found),
        [
            "no Run anyway button came (2 buttons, then 2)",
            "Run anyway did not start the installer"
        ]
    );
}

#[test]
fn test_a_mirrored_warning_gets_its_right_button_pressed_in_a_right_to_left_language() {
    let system = sandbox(|s| s.right_to_left = true);
    let warning = Node::new("")
        .pid(300)
        .class("Windows.UI.Core.CoreWindow")
        .kind(WINDOW)
        .with(vec![
            Node::new("CancelButton")
                .named("Don't run")
                .pid(300)
                .at(500.0, 600.0, 120.0, 32.0)
                .invokable(),
            Node::new("RunAnywayButton")
                .named("Run anyway")
                .pid(300)
                .at(640.0, 600.0, 120.0, 32.0)
                .invokable(),
        ]);
    let world = World::new(vec![warning])
        .process("smartscreen", &[300])
        .process("thoron_AVX2_mini_installer", &[400]);
    logon(&system, &world, &mut Vec::new());
    assert_eq!(world.log(), ["invoke Run anyway"]);
}

#[test]
fn test_a_button_without_a_size_is_never_the_one_pressed() {
    let system = sandbox(|_| {});
    let warning = Node::new("")
        .pid(300)
        .class("Windows.UI.Core.CoreWindow")
        .kind(WINDOW)
        .with(vec![
            Node::new("Hidden")
                .named("hidden")
                .pid(300)
                .at(0.0, 0.0, 0.0, 0.0)
                .invokable(),
            Node::new("RunAnywayButton")
                .named("Run anyway")
                .pid(300)
                .at(500.0, 600.0, 120.0, 32.0)
                .invokable(),
            Node::new("CancelButton")
                .named("Don't run")
                .pid(300)
                .at(640.0, 600.0, 120.0, 32.0)
                .invokable(),
        ]);
    let world = World::new(vec![warning])
        .process("smartscreen", &[300])
        .process("thoron_AVX2_mini_installer", &[400]);
    logon(&system, &world, &mut Vec::new());
    assert_eq!(world.log(), ["invoke Run anyway"]);
}
