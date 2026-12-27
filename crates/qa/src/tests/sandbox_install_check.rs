// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa sandbox-install-check`: the parts of the check that do not need Windows Sandbox.

use std::fs;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};

use super::Temp;
use crate::sandbox_install_check::*;

const OLD: &str = "158.0.8127.3010";
const NEW: &str = "158.0.8127.6500";

fn object(value: Value) -> Results {
    value.into_object().unwrap_or_default()
}

/// `{**a, **b}`.
fn merge(parts: &[&Results]) -> Results {
    let mut out = Map::new();
    for part in parts {
        for (k, v) in part.iter() {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

fn good() -> Results {
    object(
        json!({"install_exit": 0, "program": true, "version_folders": ["158.0.8127.6500"], "entry": true,
        "entry_name": "Thoron", "entry_version": "0.1.1", "started": true, "window": true,
        "closed_by_itself": true, "profile": true, "setup_found": true,
        "uninstall_exit": 19, "program_after": false, "entry_after": false, "profile_after": true,
        "local_state_after": true, "snapshots_after": true}),
    )
}

fn updated() -> Results {
    object(
        json!({"update_started": true, "update_from": OLD, "update_exit": 0, "update_status": 30,
        "update_new_exe_while_running": true,
        "update_folders_while_running": [OLD, NEW], "update_closed_by_itself": true,
        "update_new_exe_after_close": false, "update_restarted": true, "update_to": NEW,
        "update_new_exe_after": false, "update_folders_after": [NEW], "update_marker_kept": true,
        "update_local_state": true}),
    )
}

fn steps(found: &Problems) -> Vec<&str> {
    found.iter().map(|(s, _)| s.as_str()).collect()
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

#[test]
fn test_a_clean_run_has_no_problems() {
    let found = problems(&good());
    assert_eq!(steps(&found), vec!["install", "start", "uninstall"]);
    assert_eq!(count(&found), 0);
}

/// The file types as a good install registers them (`listed`) and as uninstall leaves them (nothing).
fn file_types(installed: bool) -> Value {
    let mut types = Map::new();
    for (extension, _, index) in FILE_TYPES {
        let icon = if installed {
            format!(r"C:\Program Files\Thoron\Application\thoron.exe,{index}")
        } else {
            String::new()
        };
        types.insert(extension.into(), json!({"icon": icon, "listed": installed}));
    }
    Value::Map(types)
}

#[test]
fn test_each_file_type_shows_its_own_icon_and_is_gone_after_uninstall() {
    let mut r = good();
    r.insert("file_types".into(), file_types(true));
    r.insert("file_types_after".into(), file_types(false));
    assert_eq!(file_type_problems(&r), Vec::<String>::new());
    let steps: Vec<String> = problems(&r).into_iter().map(|(step, _)| step).collect();
    assert_eq!(steps[..2], ["install".to_string(), "file types".to_string()]);

    let mut wrong = file_types(true).into_object().unwrap();
    wrong.insert(".svg".into(), json!({"icon": r"C:\x\thoron.exe,3", "listed": true}));
    wrong.insert(".webp".into(), json!({"icon": r"C:\x\thoron.exe,11", "listed": false}));
    let mut left = file_types(false).into_object().unwrap();
    left.insert(".mhtml".into(), json!({"icon": r"C:\x\thoron.exe,9", "listed": true}));
    r.insert("file_types".into(), Value::Map(wrong));
    r.insert("file_types_after".into(), Value::Map(left));
    assert_eq!(
        file_type_problems(&r),
        [
            "ThoronMHT is still there after uninstall",
            ".mhtml still offers ThoronMHT after uninstall",
            r#"ThoronSVG's icon is "C:\\x\\thoron.exe,3", not thoron.exe's icon 10"#,
            ".webp does not offer ThoronWEBP",
        ]
    );

    // results from before B.5 have no file types: no step for them
    assert!(!problems(&good()).iter().any(|(step, _)| step == "file types"));
}

#[test]
fn test_each_failure_lands_in_its_step() {
    let cases = [
        (json!({"install_exit": 7}), "install", "ended with 7"),
        (json!({"install_exit": 4}), "install", "ended with 4"), // a newer version is there already
        (json!({"install_exit": "timeout"}), "install", "ended with timeout"),
        (json!({"program": false}), "install", "no thoron.exe"),
        (
            json!({"version_folders": ["1.0.0.0", "2.0.0.0"]}),
            "install",
            "version folders",
        ),
        (json!({"entry": false}), "install", "no entry"),
        (json!({"started": false}), "start", "did not start"),
        (json!({"window": false}), "start", "without a window"),
        (json!({"closed_by_itself": false}), "start", "did not close"),
        (json!({"profile": false}), "start", "no profile"),
        (json!({"setup_found": false}), "uninstall", "no uninstaller"),
        (json!({"uninstall_exit": 20}), "uninstall", "ended with 20"),
        (json!({"program_after": true}), "uninstall", "still there"),
        (
            json!({"entry_after": true}),
            "uninstall",
            "entry among the installed programs is still there",
        ),
        (json!({"profile_after": false}), "uninstall", "profile was not kept"),
        (json!({"local_state_after": false}), "uninstall", "profile was not kept"),
        (
            json!({"snapshots_after": false}),
            "uninstall",
            "snapshots were not kept",
        ),
    ];
    for (change, name, words) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change:?}: {found:?}");
        assert!(step(&found, name)[0].contains(words), "{change:?}: {found:?}");
        assert_eq!(count(&found), 1, "{change:?}: {found:?}");
    }
    let found = problems(&merge(&[
        &good(),
        &object(json!({"version_folders": ["1.0.0.0", "2.0.0.0"]})),
    ]));
    assert_eq!(step(&found, "install")[0], "version folders: ['1.0.0.0', '2.0.0.0']");
}

#[test]
fn test_a_list_of_one_saved_as_a_string_still_counts_as_one_folder() {
    assert!(step(
        &problems(&merge(&[&good(), &object(json!({"version_folders": OLD}))])),
        "install"
    )
    .is_empty());
    let changed = object(json!({"update_folders_while_running": NEW, "update_from": OLD}));
    assert_eq!(update_problems(&merge(&[&updated(), &changed])), Vec::<String>::new());
}

#[test]
fn test_the_steps_are_reported_in_the_order_they_run() {
    assert_eq!(steps(&problems(&good())), vec!["install", "start", "uninstall"]);
    assert_eq!(
        steps(&problems(&merge(&[&good(), &updated()]))),
        vec!["install", "start", "update", "uninstall"]
    );
}

#[test]
fn test_an_in_use_update_that_worked() {
    assert_eq!(update_problems(&updated()), Vec::<String>::new());
    let no_status = merge(&[&updated(), &object(json!({"update_status": null}))]);
    assert_eq!(update_problems(&no_status), Vec::<String>::new()); // no status kept
}

#[test]
fn test_what_an_in_use_update_can_get_wrong() {
    let cases = [
        (
            json!({"update_from": ""}),
            "did not start before the update".to_string(),
        ),
        (
            json!({"update_browser_before": 6, "update_browser_after": 0}),
            "ended the running browser".into(),
        ),
        (json!({"update_exit": 7}), "the update ended with 7".into()),
        (
            json!({"update_exit": "timeout"}),
            "the update ended with timeout".into(),
        ),
        (json!({"update_status": 2}), "kept status 2, not 30".into()),
        (
            json!({"update_new_exe_while_running": false}),
            "no new_thoron.exe".into(),
        ),
        (
            json!({"update_folders_while_running": [OLD]}),
            "no newer version folder".into(),
        ),
        (
            json!({"update_folders_while_running": [OLD, "158.0.8127.1000"]}),
            "no newer version folder".into(),
        ),
        (json!({"update_closed_by_itself": false}), "did not close".into()),
        (json!({"update_restarted": false}), "did not start again".into()),
        (json!({"update_to": OLD}), format!("runs {OLD}, not {NEW}")),
        (
            json!({"update_new_exe_after": true}),
            "still there after the restart".into(),
        ),
        (
            json!({"update_marker_kept": false}),
            "not kept through the update".into(),
        ),
        (
            json!({"update_local_state": false}),
            "not kept through the update".into(),
        ),
    ];
    for (change, words) in cases {
        let found = update_problems(&merge(&[&updated(), &object(change.clone())]));
        assert!(found.iter().any(|f| f.contains(&words)), "{change:?}: {found:?}");
    }
}

#[test]
fn test_an_update_for_every_user_ends_the_browser_and_updates_in_place() {
    let system = merge(&[
        &updated(),
        &object(
            json!({"system_level": true, "update_status": 2, "update_new_exe_while_running": false,
            "update_browser_before": 6, "update_browser_after": 0}),
        ),
    ]);
    assert_eq!(update_problems(&system), Vec::<String>::new());
    assert_eq!(
        update_problems(&merge(&[&system, &object(json!({"update_exit_type": "SessionEnded"}))])),
        Vec::<String>::new()
    );
    let killed = update_problems(&merge(&[&system, &object(json!({"update_exit_type": "Crashed"}))]));
    assert_eq!(killed.len(), 1, "{killed:?}");
    assert!(killed[0].contains("without saving its session first (exit type Crashed"));
    let found = update_problems(&merge(&[
        &system,
        &object(json!({"update_browser_after": 6, "update_status": 30, "update_new_exe_while_running": true})),
    ]));
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found.iter().any(|f| f.contains("left the older browser running")));
    assert!(found.iter().any(|f| f.contains("kept status 30, not 2")));
    assert!(found
        .iter()
        .any(|f| f.contains("new_thoron.exe after the update of an install for every user")));
}

#[test]
fn test_the_newest_folder_is_found_by_number_not_by_text() {
    let changed = object(json!({"update_from": "158.0.8127.999",
        "update_folders_while_running": ["158.0.8127.999", NEW], "update_to": NEW}));
    assert_eq!(update_problems(&merge(&[&updated(), &changed])), Vec::<String>::new());
}

#[test]
fn test_a_script_that_stopped_counts_everywhere_it_left_gaps() {
    let found = problems(&object(json!({"error": "boom", "install_exit": "timeout"})));
    assert!(step(&found, "install").contains(&"the script stopped: boom".to_string()));
    assert!(!step(&found, "start").is_empty() && !step(&found, "uninstall").is_empty());
}

fn task() -> Results {
    let task = json!({"found": true, "Command": r"C:\Thoron\Application\158.0.8127.6500\ThoronSetup.exe",
        "Arguments": "--scheduled --variant=win-x64-avx2", "LogonType": "InteractiveToken",
        "RunLevel": "LeastPrivilege", "StartWhenAvailable": "true"});
    let mut again = task.clone();
    again["Enabled"] = json!("false");
    object(json!({"task": task,
        "task_run": {"run_exit": 0, "status": "Queued", "last_result": "0"}, "task_direct": 4, "task_after": false,
        "task_switched_off": 0, "task_install_again": 0, "task_again": again}))
}

#[test]
fn test_a_task_that_worked_and_its_place_among_the_steps() {
    let found = problems(&merge(&[&good(), &task()]));
    assert_eq!(steps(&found), vec!["install", "task", "start", "uninstall"]);
    assert!(step(&found, "task").is_empty());
}

#[test]
fn test_what_the_task_can_get_wrong() {
    let t = task()["task"].clone();
    let with = |key: &str, value: Value| {
        let mut changed = t.clone();
        changed[key] = value;
        changed
    };
    let command = t["Command"].as_str().unwrap().to_string();
    let cases = [
        (json!({"task": {"found": false}}), "registered no update task"),
        (
            json!({"task": with("Command", json!(command.replace("6500", "3010")))}),
            "not the installed version's",
        ),
        (json!({"task": with("Arguments", json!("--scheduled"))}), "arguments"),
        (
            json!({"task": with("LogonType", json!("Password"))}),
            "user's own rights",
        ),
        (
            json!({"task": with("RunLevel", json!("HighestAvailable"))}),
            "user's own rights",
        ),
        (
            json!({"task": with("StartWhenAvailable", json!("false"))}),
            "is skipped",
        ),
        (
            json!({"task_run": {"status": "Ready", "last_result": "267011"}}),
            "not held for the network",
        ),
        (json!({"task_direct": 0}), "ended with 0"),
        (json!({"task_after": true}), "uninstall left the update task"),
        (json!({"task_switched_off": 1}), "could not switch the task off"),
        (json!({"task_install_again": 7}), "installing again ended with 7"),
        (
            json!({"task_again": {"found": true, "Command": r"C:\Windows\System32\where.exe", "Enabled": "false"}}),
            "did not register Thoron's task again",
        ),
        (
            json!({"task_again": with("Enabled", json!("true"))}),
            "switched the task back on",
        ),
    ];
    for (change, words) in cases {
        let found = task_problems(&merge(&[&good(), &task(), &object(change.clone())]));
        assert_eq!(found.len(), 1, "{change:?}: {found:?}");
        assert!(found[0].contains(words), "{change:?}: {found:?}");
    }
    let found = task_problems(&merge(&[
        &good(),
        &task(),
        &object(json!({"task": with("Arguments", json!("--scheduled"))})),
    ]));
    assert_eq!(found, vec!["the task's arguments are '--scheduled'"]);
    let found = task_problems(&merge(&[
        &good(),
        &task(),
        &object(json!({"task_run": {"status": "Ready", "last_result": "267011"}})),
    ]));
    assert_eq!(
        found,
        vec!["the task's run was not held for the network ('Ready', last result '267011')"]
    );
}

#[test]
fn test_an_install_for_every_user_has_no_task() {
    let system = object(json!({"system_level": true, "task": {"found": false}}));
    assert_eq!(task_problems(&merge(&[&good(), &system])), Vec::<String>::new());
    let registered = merge(&[&good(), &task(), &object(json!({"system_level": true}))]);
    assert!(task_problems(&registered)[0].contains("every user"));
}

#[test]
fn test_after_an_update_the_task_runs_the_newer_version() {
    let t = task()["task"].clone();
    let mut first = t.clone();
    first["Command"] = json!(t["Command"].as_str().unwrap().replace(NEW, OLD));
    let newer = merge(&[
        &good(),
        &task(),
        &updated(),
        &object(json!({"version_folders": [OLD], "task": first, "update_task": t.clone()})),
    ]);
    assert_eq!(task_problems(&newer), Vec::<String>::new());
    let mut stale_task = t.clone();
    stale_task["Command"] = json!(t["Command"].as_str().unwrap().replace(NEW, OLD));
    let stale = merge(&[&newer, &object(json!({"update_task": stale_task}))]);
    assert!(task_problems(&stale)[0].contains("after the update"));
}

/// ROADMAP P3.54: an update without administrator rights, which Windows refused the first task.
#[test]
fn test_what_the_update_s_own_task_can_get_wrong() {
    let runs = |version: &str, enabled: &str| {
        let mut task = task()["task"].clone();
        task["Command"] = json!(format!(r"C:\Thoron\Application\{version}\ThoronSetup.exe"));
        task["Enabled"] = json!(enabled);
        task
    };
    let right = merge(&[
        &good(),
        &task(),
        &updated(),
        &object(
            json!({"version_folders": [OLD], "task": runs(OLD, "true"), "update_first_task": runs(OLD, "false"),
            "update_task": runs(NEW, "false"), "update_task_on": 0,
            "update_task_run": {"run_exit": 0, "status": "Queued", "last_result": "267011"}, "update_task_direct": 4,
            "update_again": 0, "update_task_again": runs(NEW, "false"),
            "update_admin": 0, "update_admin_task": runs(NEW, "false"), "update_admin_own": {"found": false},
            "update_last": 0, "update_last_task": runs(NEW, "false"), "update_last_own": {"found": false},
            "update_log_task": ["20261226T000001Z daily_task state=second_name code=80070005",
                "20261226T000101Z daily_task state=second_name code=80070005"]}),
        ),
    ]);
    assert_eq!(task_problems(&right), Vec::<String>::new());
    let with = |field: &str, value: &str| {
        let mut task = runs(NEW, "false");
        task[field] = json!(value);
        task
    };
    let one_line = json!(["20261226T000001Z daily_task state=second_name code=80070005"]);
    for (key, value, says) in [
        (
            "update_task",
            with("RunLevel", "HighestAvailable"),
            "own task does not run with the user's own rights",
        ),
        (
            "update_task",
            with("LogonType", "Password"),
            "own task does not run with the user's own rights",
        ),
        ("update_task", with("Arguments", "--other"), "own task's arguments"),
        (
            "update_task",
            with("StartWhenAvailable", "false"),
            "skipped by the update's own task",
        ),
        ("update_task_direct", json!(0), "ended with 0 (4 expected"),
        ("update_again", json!(1), "the next update without them (exit 1)"),
        ("update_task_again", runs(NEW, "true"), "the next update without them"),
        (
            "update_task_again",
            json!({"found": false}),
            "the next update without them",
        ),
        (
            "update_admin_task",
            runs(OLD, "false"),
            "with administrator rights (exit 0)",
        ),
        (
            "update_admin_task",
            runs(NEW, "true"),
            "with administrator rights (exit 0)",
        ),
        ("update_admin_own", runs(NEW, "false"), "own task beside the first"),
        ("update_last_task", runs(OLD, "false"), "without them after it (exit 0)"),
        ("update_last_own", runs(NEW, "false"), "own task beside the first"),
        ("update_log_task", one_line, "update.log does not say twice"),
        ("update_first_task", runs(NEW, "false"), "shows nothing about a refusal"),
        (
            "update_first_task",
            json!({"found": false}),
            "shows nothing about a refusal",
        ),
        ("update_task", runs(NEW, "true"), "switched on"),
        ("update_task", runs(OLD, "false"), "after the update"),
        ("update_task_on", json!(1), "does not run once it is on"),
        (
            "update_task_run",
            json!({"status": "Ready", "last_result": "1"}),
            "does not run once it is on",
        ),
        ("update_log_task", json!([]), "update.log does not say"),
        (
            "update_log_task",
            json!(["20261226T000001Z daily_task state=none code=80070005"]),
            "update.log does not say",
        ),
    ] {
        let wrong = merge(&[&right, &object(json!({key: value}))]);
        let found = task_problems(&wrong);
        assert_eq!(found.len(), 1, "{key}: {found:?}");
        assert!(found[0].contains(says), "{key}: {found:?}");
    }
}

#[test]
fn test_partial_and_half_written_results() {
    let tmp = Temp::new("sandbox-results");
    let path = tmp.path().join("results.json");
    assert_eq!(read_results(&path), Map::new());
    fs::write(&path, r#"{"reached": "upd"#).unwrap();
    assert_eq!(read_results(&path), Map::new());
    fs::write(&path, b"\xef\xbb\xbf{\"reached\": \"uninstall\"}").unwrap();
    assert_eq!(read_results(&path), object(json!({"reached": "uninstall"})));
}

fn delta_good() -> Results {
    object(
        json!({"delta_from": OLD, "delta_to": NEW, "delta_exit": 0, "delta_folders": [OLD, NEW],
        "delta_staging_left": false, "delta_started": true, "delta_runs": NEW, "delta_marker_kept": true}),
    )
}

#[test]
fn test_a_delta_that_worked() {
    assert_eq!(delta_problems(&delta_good()), Vec::<String>::new());
    assert!(steps(&problems(&merge(&[&good(), &delta_good()]))).contains(&"delta"));
}

#[test]
fn test_what_a_delta_can_get_wrong() {
    let cases = [
        (json!({"delta_exit": 12}), "ended with 12".to_string()),
        (json!({"delta_folders": [OLD]}), "no folder".into()),
        (json!({"delta_staging_left": true}), "staged files".into()),
        (json!({"delta_started": false}), "did not start".into()),
        (json!({"delta_runs": OLD}), format!("runs {OLD}, not {NEW}")),
        (json!({"delta_marker_kept": false}), "profile".into()),
    ];
    for (change, words) in cases {
        let found = delta_problems(&merge(&[&delta_good(), &object(change.clone())]));
        assert_eq!(found.len(), 1, "{change:?}: {found:?}");
        assert!(found[0].contains(&words), "{change:?}: {found:?}");
    }
}

/// The text of the first element `name` among the children of `parent` in the configuration.
fn element<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    xml.split(open.as_str())
        .skip(1)
        .filter_map(|rest| rest.split(close.as_str()).next())
        .collect()
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

#[test]
fn test_the_sandbox_is_shut_off_from_the_network_and_the_installer_folder_is_read_only() {
    let work = if cfg!(windows) { r"C:\work & co" } else { "/work & co" };
    let config = wsb(Path::new(work), "any-logon");
    assert!(config.starts_with("<Configuration>") && config.ends_with("</Configuration>"));
    assert_eq!(element(&config, "Networking"), vec!["Disable"]);
    assert_eq!(element(&config, "VGpu"), vec!["Disable"]);
    assert_eq!(element(&config, "ClipboardRedirection"), vec!["Disable"]);
    let folders: Vec<(String, String, String)> = element(&config, "MappedFolder")
        .into_iter()
        .map(|f| {
            (
                element(f, "SandboxFolder")[0].to_string(),
                unescape(element(f, "HostFolder")[0]),
                element(f, "ReadOnly")[0].to_string(),
            )
        })
        .collect();
    let sep = std::path::MAIN_SEPARATOR;
    assert_eq!(
        folders[0],
        (format!(r"{INSIDE}\in"), format!("{work}{sep}in"), "true".into())
    );
    assert_eq!(
        folders[1],
        (format!(r"{INSIDE}\out"), format!("{work}{sep}out"), "false".into())
    );
    assert_eq!(element(&config, "Command"), vec!["any-logon"]);
}

#[test]
fn test_the_sandbox_starts_the_program_inside_at_logon() {
    // the same Sandbox as the other checks', with the steps done by the program copied in, not by a script
    let work = if cfg!(windows) { r"C:\work & co" } else { "/work & co" };
    let config = install_wsb(Path::new(work));
    assert_eq!(
        element(&config, "Command"),
        vec![r"C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe install-logon"]
    );
    let base = wsb(Path::new(work), "any-logon");
    assert_eq!(
        config.split("<LogonCommand>").next(),
        base.split("<LogonCommand>").next()
    );
}

#[test]
fn test_the_work_folder_gets_the_installers_and_the_program_inside_and_no_script() {
    let tmp = Temp::new("sandbox-prepare");
    let given = tmp.path().join("given");
    fs::create_dir_all(given.join("release")).unwrap();
    for (name, bytes) in [
        ("mini.exe", "older"),
        ("newer.exe", "newer"),
        ("x.delta", "delta"),
        ("upd.exe", "upd"),
    ] {
        fs::write(given.join(name), bytes).unwrap();
    }
    fs::write(given.join("release").join("thoron-qa-sandbox-inside.exe"), "inside").unwrap();
    let work = tmp.path().join("work");
    fs::create_dir_all(work.join("in").join("old")).unwrap();
    fs::write(work.join("in").join("old").join("left.txt"), "from before").unwrap();
    let delta = Delta {
        delta: given.join("x.delta"),
        updater: given.join("upd.exe"),
        to: NEW.into(),
    };
    let config = prepare(
        &given.join("mini.exe"),
        &work,
        Some(&given.join("newer.exe")),
        true,
        Some(&delta),
        &given.join("release"),
        true,
    )
    .unwrap();
    let read = |parts: &[&str]| fs::read_to_string(parts.iter().fold(work.clone(), |p, part| p.join(part))).unwrap();
    assert_eq!(read(&["in", "install", "mini.exe"]), "older");
    assert_eq!(read(&["in", "update", "newer.exe"]), "newer");
    assert_eq!(read(&["in", "update-without-admin"]), "");
    assert_eq!(read(&["in", "delta", "x.delta"]), "delta");
    assert_eq!(read(&["in", "delta", "thoron_update.exe"]), "upd");
    assert_eq!(read(&["in", "delta", "to.txt"]), NEW);
    assert_eq!(read(&["in", "system-level"]), "");
    assert_eq!(read(&["in", "tools", "thoron-qa-sandbox-inside.exe"]), "inside");
    assert!(work.join("out").is_dir());
    assert!(!work.join("in").join("run.ps1").exists());
    assert!(
        !work.join("in").join("old").exists(),
        "the work folder is emptied first"
    );
    assert_eq!(config, work.join("thoron-test.wsb"));
    assert_eq!(fs::read_to_string(&config).unwrap(), install_wsb(&work));
}

#[test]
fn test_without_the_program_inside_the_check_says_what_to_build() {
    let tmp = Temp::new("sandbox-tools");
    let text = check_tools(tmp.path()).unwrap_err();
    assert_eq!(
        text,
        format!(
            "--tools {} has no thoron-qa-sandbox-inside.exe (cargo build --release -p thoron-qa-sandbox builds it)",
            tmp.path().display()
        )
    );
    fs::write(tmp.path().join("thoron-qa-sandbox-inside.exe"), "x").unwrap();
    assert_eq!(
        check_tools(tmp.path()),
        Ok(tmp.path().join("thoron-qa-sandbox-inside.exe"))
    );
}

#[test]
fn test_the_report_prints_the_findings_and_each_steps_verdict() {
    let found = merge(&[&good(), &object(json!({"uninstall_exit": 20, "temp_listing": ["a 1"]}))]);
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(
        text.starts_with(
            "{\n \"install_exit\": 0,\n \"program\": true,\n \"version_folders\": [\n  \"158.0.8127.6500\"\n ],"
        ),
        "{text}"
    );
    assert!(text.ends_with(
        "PASS  install\nPASS  start\nFAIL  uninstall\n      the uninstaller ended with 20\nSANDBOX INSTALL CHECK: FAILED (1 problem(s))\n"
    ));
    let mut out = Vec::new();
    assert_eq!(report(&good(), &mut out), 0);
    assert!(String::from_utf8(out)
        .unwrap()
        .ends_with("SANDBOX INSTALL CHECK: PASSED\n"));
}

#[cfg(windows)]
#[test]
fn the_shared_folders_are_named_as_python_writes_them() {
    // str(work / name): "/" becomes "\", empty and "." parts go (as the restored Python tool wrote the
    // configuration)
    let config = wsb(Path::new("C:/a//b/./w"), "any-logon");
    assert!(config.contains("<HostFolder>C:\\a\\b\\w\\in</HostFolder>"), "{config}");
    assert!(config.contains("<HostFolder>C:\\a\\b\\w\\out</HostFolder>"), "{config}");
}

#[test]
fn test_an_open_sandbox_is_seen_whichever_windows_opened_it() {
    let list = |name: &str| {
        format!("\"System\",\"4\",\"Services\",\"0\",\"1 K\"\r\n\"{name}\",\"9\",\"Console\",\"1\",\"2 K\"\r\n")
    };
    for name in SANDBOX_PROCESSES {
        assert!(lists_a_sandbox(&list(name)), "{name}");
    }
    // another program's own sandbox service, and an empty list
    for other in ["another-windows-sandbox-service.exe", "WindowsSandboxHelper.exe"] {
        assert!(!lists_a_sandbox(&list(other)), "{other}");
    }
    assert!(!lists_a_sandbox(""));
}
