// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_import_chrome_firefox_check.py: the Import guide's Chrome and Firefox sections on
//! a clean Windows (ROADMAP D.2): the reading of the results; and the page server handed in, not Python.

use serde_json::{json, Value};

use super::{merge, object};
use crate::sandbox_import_chrome_firefox_check::*;
use thoron_qa::sandbox_install_check::Results;

fn pages() -> Vec<String> {
    MARKS.iter().map(|m| format!("http://127.0.0.1:47640/p/{m}")).collect()
}

fn tabs() -> Vec<Value> {
    pages().iter().map(|u| json!({"navigations": [{"url": u}]})).collect()
}

fn chrome_reading() -> String {
    json!({"session": {"windows": [{"tabs": tabs()}]}}).to_string()
}

fn firefox_reading() -> String {
    json!({"format": 1, "source": "firefox", "windows": [{"tabs": tabs()}]}).to_string()
}

fn good() -> Results {
    let mut chrome_opened = pages();
    chrome_opened.push("chrome://newtab/".into());
    object(json!({"thoron_installed": true, "thoron_profile": true,
        "chrome_installed": true, "chrome_read_exit": 0, "chrome_read": chrome_reading(),
        "chrome_import_exit": 0, "chrome_opened": chrome_opened,
        "firefox_installed": true, "firefox_read_exit": 0, "firefox_read": firefox_reading(),
        "firefox_import_exit": 0, "firefox_opened": pages()}))
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

use crate::sandbox_import_guide_check::Steps;

#[test]
fn test_a_good_run_passes() {
    let found = problems(&good());
    assert!(found.iter().all(|(_, v)| v.is_empty()), "{found:?}");
}

#[test]
fn test_each_failure_is_named_for_its_browser() {
    let cases = [
        ("chrome", json!({"chrome_opened": [pages()[0].clone()]})),
        ("firefox", json!({"firefox_import_exit": 1})),
    ];
    for (name, change) in cases {
        assert!(
            !step(&problems(&merge(&[&good(), &object(change)])), name).is_empty(),
            "{name}"
        );
    }
    assert!(!step(
        &problems(&merge(&[&good(), &object(json!({"firefox_read": "{}"}))])),
        "firefox"
    )
    .is_empty());
    assert_eq!(
        step(
            &problems(&merge(&[&good(), &object(json!({"chrome_installed": false}))])),
            "chrome"
        ),
        &vec!["chrome was not installed in the Sandbox".to_string()]
    );
    assert!(!step(
        &problems(&merge(&[&good(), &object(json!({"thoron_profile": false}))])),
        "first start"
    )
    .is_empty());
}

#[test]
fn test_both_readings_give_their_addresses() {
    assert_eq!(all_urls(&chrome_reading()), pages());
    assert_eq!(all_urls(&firefox_reading()), pages());
    assert_eq!(all_urls("not json"), Vec::<String>::new());
}

#[test]
fn test_the_page_server_is_handed_in_not_python() {
    assert!(!RUN.to_lowercase().contains("python"));
    assert_eq!(
        RUN.matches("$server = Start-Process (Join-Path $programs 'thoron-qa-sandbox-inside.exe') -ArgumentList 'serve-pages', '47640'")
            .count(),
        2
    );
    assert!(PROGRAMS.contains(&"thoron-qa-sandbox-inside.exe"));
}

#[test]
fn test_what_the_steps_say() {
    let found = problems(&merge(&[
        &good(),
        &object(
            json!({"firefox_read_exit": "timeout", "firefox_import_exit": 2, "firefox_import": "refused",
            "chrome_opened": "x"}),
        ),
    ]));
    assert_eq!(
        step(&found, "firefox"),
        &vec![
            "read: exit 'timeout', the pages are not both listed".to_string(),
            "import: exit 2: refused".to_string(),
        ]
    );
    assert_eq!(
        step(&found, "chrome"),
        &vec!["Thoron's next start did not open both pages: x".to_string()]
    );
}
