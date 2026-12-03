// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_import_extensions_check.py: what the check makes of the Sandbox's results (I5 of
//! the threat model). Its test of data.py (Python run in the Sandbox) is a test of `extensions-data` here.

use std::fs;

use serde_json::{json, Value};

use super::{merge, object, Temp};
use crate::sandbox_import_extensions_check::*;
use thoron_qa::sandbox_install_check::Results;

fn good() -> Results {
    object(json!({
        "installed": true, "done": true,
        "thorium_before": json!({"listed": true, "disable_reasons": null, "state": 1}).to_string(),
        "status": "succeeded",
        "report": json!({"format": 1, "source": "Thorium", "imported": {"extensions_to_install_from_the_store": 1},
                         "left_out": {}}).to_string(),
        "extension": json!([{"name": "Dark Reader", "state": "DISABLED", "location": "FROM_STORE"}]).to_string(),
        "thoron_after": json!({"listed": true, "disable_reasons": [REMOTE_INSTALL], "state": null}).to_string(),
        "menu": ["Dark Reader was added remotely"], "bubble": [],
        "thorium_after": json!({"listed": true, "disable_reasons": null, "state": 1}).to_string(),
    }))
}

fn failures(changes: Value) -> Vec<String> {
    problems(&merge(&[&good(), &object(changes)]))
        .into_iter()
        .flat_map(|(_, issues)| issues)
        .collect()
}

#[test]
fn test_a_good_run_passes() {
    assert_eq!(failures(json!({})), Vec::<String>::new());
}

#[test]
fn test_an_extension_that_is_on_fails() {
    let found = failures(json!({"extension": json!([{"name": "Dark Reader", "state": "ENABLED"}]).to_string()}));
    assert!(found.iter().any(|f| f.contains("not off")), "{found:?}");
}

#[test]
fn test_another_disable_reason_is_not_enough() {
    let found = failures(json!({"thoron_after": json!({"listed": true, "disable_reasons": [1 << 2]}).to_string()}));
    assert!(found.iter().any(|f| f.contains("remote install")), "{found:?}");
}

#[test]
fn test_the_menu_must_name_the_extension() {
    let found = failures(json!({"menu": ["Other was added remotely"], "bubble": "Settings"}));
    assert!(
        found.iter().any(|f| f.contains("no menu entry names 'Dark Reader'")),
        "{found:?}"
    );
    assert_eq!(
        failures(json!({"menu": [], "bubble": "Dark Reader was added remotely"})),
        Vec::<String>::new()
    );
}

#[test]
fn test_no_extension_from_the_store_and_no_count_fail() {
    let found = failures(json!({"extension": "[]", "report": json!({"imported": {}}).to_string()}));
    assert!(
        found.iter().any(|f| f.contains("did not come from the store")),
        "{found:?}"
    );
    assert!(found.iter().any(|f| f.contains("counts no extension")), "{found:?}");
}

#[test]
fn test_the_source_must_keep_it() {
    let found = failures(json!({"thorium_after": json!({"listed": false}).to_string()}));
    assert!(
        found.iter().any(|f| f.contains("Thorium's profile no longer lists")),
        "{found:?}"
    );
}

#[test]
fn test_the_data_script_parses_and_the_run_names_the_extension() {
    // data.py is the inside program's extensions-data now: the script runs it, not Python
    assert!(RUN.contains(EXTENSION));
    assert!(!RUN.contains("@EXTENSION@"));
    assert!(RUN.contains("--lang=en-US"));
    assert!(!RUN.to_lowercase().contains("python"));
    assert_eq!(RUN.matches("Inside @('extensions-data', ").count(), 4);
    assert_eq!(INSIDE[0].0, "extensions-data");
}

fn data(argv: &[&str]) -> (u8, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let mut out = Vec::new();
    let code = extensions_data_to(&argv, &mut out, &mut Vec::new());
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn test_the_entry_is_written_and_read_as_data_py_did() {
    let temp = Temp::new("extensions-data");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    // nothing there yet: not listed
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": false, \"disable_reasons\": null, \"state\": null}\n".to_string()
        )
    );
    fs::write(profile.join("Preferences"), r#"{"browser": {"x": 1}}"#).unwrap();
    assert_eq!(data(&["write", &root]), (0, "written\n".to_string()));
    let written = fs::read_to_string(profile.join("Preferences")).unwrap();
    assert_eq!(
        written,
        format!(
            "{{\"browser\": {{\"x\": 1}}, \"extensions\": {{\"settings\": {{\"{EXTENSION}\": {{\"location\": 1, \
             \"from_webstore\": true, \"state\": 1, \"was_installed_by_default\": false, \"creation_flags\": 9, \
             \"path\": \"{EXTENSION}/4.9.0_0\"}}}}}}}}"
        )
    );
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": null, \"state\": 1}\n".to_string()
        )
    );
    // Secure Preferences comes first, where Chromium keeps the entry on Windows
    let secure = json!({"extensions": {"settings": {EXTENSION: {"disable_reasons": [REMOTE_INSTALL], "state": 0}}}});
    fs::write(profile.join("Secure Preferences"), secure.to_string()).unwrap();
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": [2048], \"state\": 0}\n".to_string()
        )
    );
    assert_eq!(data(&["read"]).0, 2);
}

fn data_err(argv: &[&str]) -> (u8, String, String) {
    let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = extensions_data_to(&argv, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn test_the_preferences_keep_what_python_kept_and_fail_where_it_failed() {
    let temp = Temp::new("extensions-data-python");
    let folder = temp.path().join("User Data");
    let profile = folder.join("Default");
    fs::create_dir_all(&profile).unwrap();
    let root = folder.display().to_string();
    // json.loads and json.dumps of data.py: integers of any size, NaN, lone surrogates kept as they were
    fs::write(
        profile.join("Preferences"),
        r#"{"b": 123456789012345678901234567890, "n": NaN, "s": "\ud800", "e": 1e100}"#,
    )
    .unwrap();
    assert_eq!(data(&["write", &root]), (0, "written\n".to_string()));
    let written = fs::read_to_string(profile.join("Preferences")).unwrap();
    assert!(
        written.starts_with(r#"{"b": 123456789012345678901234567890, "n": NaN, "s": "\ud800", "e": 1e+100, "#),
        "{written}"
    );
    // where data.py stopped with a traceback: its last line, exit status 1
    let cases = [
        (
            "[1]",
            "write",
            "AttributeError: 'list' object has no attribute 'setdefault'",
        ),
        (
            r#"{"extensions": null}"#,
            "write",
            "AttributeError: 'NoneType' object has no attribute 'setdefault'",
        ),
        (
            r#"{"extensions": {"settings": [1]}}"#,
            "write",
            "TypeError: list indices must be integers or slices, not str",
        ),
        (
            r#"{"extensions": {"settings": "x"}}"#,
            "write",
            "TypeError: 'str' object does not support item assignment",
        ),
        ("[1]", "read", "AttributeError: 'list' object has no attribute 'get'"),
        (
            r#"{"extensions": 5}"#,
            "read",
            "AttributeError: 'int' object has no attribute 'get'",
        ),
        (
            &format!(r#"{{"extensions": {{"settings": {{"{EXTENSION}": [1]}}}}}}"#),
            "read",
            "AttributeError: 'list' object has no attribute 'get'",
        ),
        (
            "{nope",
            "read",
            "json.decoder.JSONDecodeError: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
    ];
    for (text, mode, last) in cases {
        fs::write(profile.join("Preferences"), text).unwrap();
        assert_eq!(
            data_err(&[mode, &root]),
            (1, String::new(), format!("{last}\n")),
            "{text}"
        );
    }
    // a falsy entry is listed, with nothing known of it
    fs::write(
        profile.join("Preferences"),
        format!(r#"{{"extensions": {{"settings": {{"{EXTENSION}": 0}}}}}}"#),
    )
    .unwrap();
    assert_eq!(
        data(&["read", &root]),
        (
            0,
            "{\"listed\": true, \"disable_reasons\": null, \"state\": null}\n".to_string()
        )
    );
    // no profile folder: the file cannot be written
    let (code, _, err) = data_err(&["write", &temp.path().join("none").display().to_string()]);
    assert_eq!(code, 1);
    assert!(
        err.starts_with("FileNotFoundError: [Errno 2] No such file or directory: '"),
        "{err}"
    );
}

#[test]
fn test_the_menu_entries_are_printed_as_python_printed_them() {
    // `_names()` keeps what it is given (a dict as its keys), and the problem prints them as Python's list did
    let found = failures(json!({"menu": {"Other": 1}, "bubble": [1, null]}));
    assert!(
        found.contains(&"no menu entry names 'Dark Reader' as added remotely: ['Other', 1, None]".to_string()),
        "{found:?}"
    );
    assert_eq!(
        failures(json!({"menu": {"Dark Reader was added remotely": 1}, "bubble": []})),
        Vec::<String>::new()
    );
}
