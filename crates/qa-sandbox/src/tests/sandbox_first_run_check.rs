// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_first_run_check.py: the parts of the check that do not need Windows Sandbox.

use serde_json::{json, Map, Value};

use super::{merge, object};
use crate::sandbox_first_run_check::*;

fn before() -> Value {
    json!({"http": "", "https": "", "html": ""})
}

fn good() -> Map<String, Value> {
    object(json!({"installed": true, "choices_before": before(),
        "first_tabs": ["chrome://thoron-welcome/", "chrome://newtab/"],
        "default_state": "{\"id\":1,\"result\":{\"result\":{\"type\":\"string\",\"value\":\"{\\\"button\\\":true,\\\"already\\\":false}\"}}}",
        "default_settings_opened": true, "choices_after_default": before(),
        "import_tabs": ["chrome://settings/importData", "chrome://newtab/"],
        "second_tabs": ["chrome://newtab/"], "choices_after": before(), "done": true}))
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

#[test]
fn test_a_first_start_that_did_what_the_page_says() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_promise_that_is_not_kept() {
    let with = |key: &str, value: Value| {
        let mut b = before().as_object().unwrap().clone();
        b.insert(key.into(), value);
        Value::Object(b)
    };
    let cases = [
        (
            json!({"first_tabs": ["chrome://newtab/"]}),
            "first start",
            "not the welcome page",
        ),
        (json!({"first_tabs": []}), "first start", "not the welcome page"),
        (
            json!({"default_state": "{\"value\":\"{\\\"button\\\":false,\\\"already\\\":true}\"}"}),
            "default",
            "does not offer",
        ),
        (
            json!({"default_settings_opened": false}),
            "default",
            "settings page did not open",
        ),
        (
            json!({"choices_after_default": with("http", json!("ThoronHTML"))}),
            "default",
            "changed without the person",
        ),
        (
            json!({"import_tabs": ["chrome://thoron-welcome/"]}),
            "import",
            "import dialog did not open",
        ),
        (
            json!({"second_tabs": ["chrome://thoron-welcome/"]}),
            "declined",
            "came again",
        ),
        (json!({"second_tabs": []}), "declined", "did not start"),
        (
            json!({"choices_after": with("html", json!("ThoronHTML"))}),
            "declined",
            "changed",
        ),
    ];
    for (change, name, words) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change}: {found:?}");
        assert!(step(&found, name)[0].contains(words), "{change}: {found:?}");
        assert_eq!(count(&found), 1, "{change}: {found:?}");
    }
}

#[test]
fn test_a_single_tab_saved_as_a_string_still_counts() {
    let found = problems(&merge(&[
        &good(),
        &object(json!({"first_tabs": "chrome://thoron-welcome/"})),
    ]));
    assert!(step(&found, "first start").is_empty());
}

#[test]
fn test_the_check_presses_the_page_by_its_element_ids_and_reads_tabs_by_address() {
    assert!(RUN.contains("getElementById('make-default').click()"));
    assert!(RUN.contains("getElementById('import').click()"));
    assert!(RUN.contains("/json/list"));
    assert!(RUN.contains("127.0.0.1"));
}

#[test]
fn test_it_never_confirms_a_default_browser_itself() {
    assert!(!RUN.contains("UserChoice' -Name")); // it only reads the person's choice
    assert!(RUN.contains("Stop-Process -Force"));
}
