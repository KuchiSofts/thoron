// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_portable_passphrase_check.py: the parts of the check that need no Sandbox.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::Temp;
use crate::sandbox_portable_passphrase_check::*;

fn write(folder: &Path, name: &str, data: Value) {
    fs::write(folder.join(name), thoron_qa::py::dumps(&data)).unwrap();
}

#[test]
fn test_kept_settings_pass() {
    let tmp = Temp::new("kept");
    let out = tmp.path();
    write(out, "Preferences.json", json!({"session": {"restore_on_startup": 4}}));
    write(
        out,
        "Secure-Preferences.json",
        json!({"homepage": HOME, "session": {"startup_urls": STARTUP}}),
    );
    assert_eq!(settings_problems(out).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_reset_is_found() {
    let tmp = Temp::new("reset");
    let out = tmp.path();
    write(
        out,
        "Preferences.json",
        json!({"prefs": {"preference_reset_time": "13400000000000000"}}),
    );
    write(out, "Secure-Preferences.json", json!({"session": {"startup_urls": []}}));
    let found = settings_problems(out).unwrap();
    assert_eq!(found.len(), 3, "{found:?}");
}

#[test]
fn test_nothing_saved_is_a_problem() {
    let tmp = Temp::new("nothing");
    assert_eq!(settings_problems(tmp.path()).unwrap().len(), 1);
}
