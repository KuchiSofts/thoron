// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of a setting under test (ROADMAP Q.12 to Q.15): its file, the command line it makes, the preferences
//! it writes into a new profile and what a result keeps of it.

use std::fs;

use thoron_common::pyjson::{json, Value};

use super::Temp;
use crate::py;
use crate::setting::*;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn test_a_setting_file_is_read() {
    let s = Setting::parse(
        r#"{"name": "memory-saver", "about": "Memory Saver on", "switches": ["--enable-features=A"],
            "local_state": {"performance_tuning.high_efficiency_mode.state": 1}}"#,
    )
    .unwrap();
    assert_eq!(s.name, "memory-saver");
    assert_eq!(s.switches, strings(&["--enable-features=A"]));
    assert_eq!(
        s.local_state.get("performance_tuning.high_efficiency_mode.state"),
        Some(&json!(1))
    );
    assert!(s.preferences.is_empty());
}

#[test]
fn test_a_setting_that_could_mislead_or_touch_a_real_profile_is_refused() {
    for (text, why) in [
        (
            r#"{"name": "a", "switches": ["--user-data-dir=C:\\real"]}"#,
            "the harness gives --user-data-dir",
        ),
        (
            r#"{"name": "a", "switches": ["--Remote-Debugging-Port=9222"]}"#,
            "the harness gives",
        ),
        (r#"{"name": "a", "switches": ["enable-features=A"]}"#, "is not a switch"),
        (r#"{"name": "A b", "switches": ["--a"]}"#, "a setting's name is"),
        (r#"{"switches": ["--a"]}"#, "a setting's name is"),
        (r#"{"name": "a"}"#, "changes nothing"),
        (r#"{"name": "a", "local-state": {"x": 1}}"#, "has no key 'local-state'"),
        (r#"{"name": "a", "switches": "--a"}"#, "a list of strings"),
        (r#"{"name": "a", "preferences": [1]}"#, "an object of preferences"),
        ("[1]", "a JSON object"),
    ] {
        let e = Setting::parse(text).unwrap_err().to_string();
        assert!(e.contains(why), "{text}: {e}");
    }
    assert!(Setting::of_switches(&strings(&["--profile-directory=Profile 1"])).is_err());
}

#[test]
fn test_chromium_reads_a_list_switch_once_so_the_lists_are_joined() {
    let base = strings(&[
        "b.exe",
        "--disable-features=CalculateNativeWinOcclusion",
        "--no-first-run",
        "about:blank",
    ]);
    let merged = merge_switches(&base, &strings(&["--disable-features=Foo:p/1", "--js-flags=--x"]));
    assert_eq!(
        merged,
        strings(&[
            "b.exe",
            "--no-first-run",
            "about:blank",
            "--js-flags=--x",
            "--disable-features=CalculateNativeWinOcclusion,Foo:p/1"
        ])
    );
    assert_eq!(merged.iter().filter(|a| a.starts_with("--disable-features")).count(), 1);
}

#[test]
fn test_what_the_setting_names_wins_over_the_base() {
    let base = strings(&["b.exe", "--disable-features=A,B", "--enable-blink-features=C"]);
    let merged = merge_switches(
        &base,
        &strings(&["--enable-features=*A<Trial", "--disable-blink-features=C"]),
    );
    assert_eq!(
        merged,
        strings(&[
            "b.exe",
            "--enable-features=*A<Trial",
            "--disable-features=B",
            "--disable-blink-features=C"
        ])
    );
    // the same entry given twice is kept once; a setting without switches leaves the command line as it was
    assert_eq!(
        merge_switches(&strings(&["--enable-features=A"]), &strings(&["--enable-features=A,B"])),
        strings(&["--enable-features=A,B"])
    );
    assert_eq!(Setting::default().args(&base), base);
}

#[test]
fn test_the_preferences_go_into_a_new_profile_and_keep_what_is_there() {
    let tmp = Temp::new("setting-prefs");
    let s = Setting::parse(
        r#"{"name": "p", "local_state": {"performance_tuning.high_efficiency_mode.state": 1},
            "preferences": {"net.network_prediction_options": 2}}"#,
    )
    .unwrap();
    s.write_prefs(tmp.path(), "Default").unwrap();
    let read = |path: &std::path::Path| py::loads(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        read(&tmp.path().join("Local State")),
        json!({"performance_tuning": {"high_efficiency_mode": {"state": 1}}})
    );
    assert_eq!(
        read(&tmp.path().join("Default").join("Preferences")),
        json!({"net": {"network_prediction_options": 2}})
    );
    // a profile a browser made already (bench's start-up copies) keeps its own values
    fs::write(
        tmp.path().join("Local State"),
        r#"{"browser": {"x": 1}, "performance_tuning": {"other": true}}"#,
    )
    .unwrap();
    let again = Setting::parse(
        r#"{"name": "p", "local_state": {"performance_tuning.high_efficiency_mode.state": 1},
            "preferences": {"x": 1}}"#,
    )
    .unwrap();
    again.write_prefs(tmp.path(), "Profile 1").unwrap();
    assert_eq!(
        read(&tmp.path().join("Local State")),
        json!({"browser": {"x": 1}, "performance_tuning": {"other": true, "high_efficiency_mode": {"state": 1}}})
    );
    assert_eq!(read(&tmp.path().join("Profile 1").join("Preferences")), json!({"x": 1}));
    // a value in the way of a dotted name is not replaced
    fs::write(tmp.path().join("Local State"), r#"{"performance_tuning": 3}"#).unwrap();
    assert!(again.write_prefs(tmp.path(), "Default").is_err());
}

#[test]
fn test_a_result_keeps_the_setting_and_the_build_as_it_ships_keeps_none() {
    assert_eq!(Setting::default().record(), None);
    assert_eq!(Setting::of_switches(&[]).unwrap().record(), None);
    let s = Setting::of_switches(&strings(&["--disable-quic"])).unwrap();
    let record = s.record().unwrap();
    assert_eq!(record.get("name"), Some(&json!("switches")));
    assert_eq!(Setting::of_record(&record), s);
    assert_eq!(s.said(), "switches: --disable-quic");
    let file = Setting::parse(r#"{"name": "q", "switches": ["--a"], "preferences": {"b.c": true}}"#)
        .unwrap()
        .with_switches(&strings(&["--d"]))
        .unwrap();
    assert_eq!(file.name, "q");
    assert_eq!(file.said(), "q: --a, --d, Preferences b.c = true");
    let back = py::loads(&py::dumps(&file.record().unwrap())).unwrap();
    assert_eq!(Setting::of_record(&back), file);
    assert!(matches!(back.get("local_state"), Some(Value::Map(_))));
}

#[test]
fn test_every_setting_of_the_plan_is_a_good_file() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/qa/settings");
    let mut names = Vec::new();
    for entry in fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let setting = Setting::read(&path).unwrap();
        assert_eq!(
            Some(setting.name.as_str()),
            path.file_stem().and_then(|s| s.to_str()),
            "{}: the name is the file's",
            path.display()
        );
        names.push(setting.name);
    }
    assert!(!names.is_empty());
}
