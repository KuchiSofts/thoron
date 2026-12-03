// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_portable_traces.py: the parts of the check that do not need Windows Sandbox.

use std::collections::BTreeMap;

use crate::sandbox_portable_traces::*;

const BEFORE: &str = "Windows Registry Editor Version 5.00

[HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer]
\"Seen\"=dword:00000001

[HKEY_CURRENT_USER\\Software\\Other]
\"kept\"=\"same\"
";

fn after() -> String {
    BEFORE.replace("\"Seen\"=dword:00000001", "\"Seen\"=dword:00000002")
        + "
[HKEY_CURRENT_USER\\Software\\Thoron]
\"usagestats\"=dword:00000000
\"long\"=hex:01,02,\\
  03,04

[HKEY_CURRENT_USER\\Software\\Thoron\\BLBeacon]
\"state\"=dword:00000000
"
}

fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

#[test]
fn test_a_registry_export_is_read_with_its_long_values() {
    let entries = reg_entries(&after());
    assert_eq!(
        entries["HKEY_CURRENT_USER\\Software\\Thoron"],
        values(&[("\"usagestats\"", "dword:00000000"), ("\"long\"", "hex:01,02,03,04")])
    );
    assert_eq!(
        entries["HKEY_CURRENT_USER\\Software\\Other"],
        values(&[("\"kept\"", "\"same\"")])
    );
}

#[test]
fn test_new_and_changed_keys_and_values() {
    let changes = reg_changes(&reg_entries(BEFORE), &reg_entries(&after()));
    assert_eq!(
        changes,
        vec![
            "changed value HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer \"Seen\"",
            "new key HKEY_CURRENT_USER\\Software\\Thoron (2 value(s))",
            "new key HKEY_CURRENT_USER\\Software\\Thoron\\BLBeacon (1 value(s))",
        ]
    );
    let thorons: Vec<&String> = changes.iter().filter(|c| !WINDOWS_OWN.is_match(c)).collect();
    assert_eq!(thorons.len(), 2); // Explorer's record is Windows' own
}

#[test]
fn test_tasks_are_compared_by_name() {
    let before = "\"\\Microsoft\\A\",\"18/11/2026 03:05:48\",\"Ready\"\n";
    let after = "\"\\Microsoft\\A\",\"19/11/2026 01:00:00\",\"Ready\"\n\"\\Thoron\\Update\",\"N/A\",\"Ready\"\n";
    assert_eq!(task_changes(before, after), vec!["\\Thoron\\Update"]);
}

#[test]
fn test_the_report() {
    let text = report(&Traces {
        registry: vec!["new key X".into()],
        registry_windows_own: vec!["a".into(), "b".into()],
        tasks: Vec::new(),
        folders: Vec::new(),
    });
    assert!(text.contains("Registry under HKEY_CURRENT_USER: \n- new key X"));
    assert!(text.contains("Scheduled tasks: none"));
    assert!(text.contains("2 registry change(s)"));
}
