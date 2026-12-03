// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_vivaldi_opera_check.py: the parts of the check that need no Sandbox, and what
//! runs in the Sandbox in place of Python.

use std::fs;

use serde_json::{json, Value};

use super::{object, Temp};
use crate::sandbox_vivaldi_opera_check::*;

fn reading(urls: &[&str]) -> String {
    let tabs: Vec<Value> = urls.iter().map(|u| json!({"navigations": [{"url": u}]})).collect();
    json!({"session": {"windows": [{"tabs": tabs}]}}).to_string()
}

fn steps<'a>(found: &'a [(String, Vec<String>)], name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_both_found_and_read() {
    let found = object(json!({"vivaldi_installed": true, "opera_installed": true,
        "detect": json!([{"browser": "Vivaldi"}, {"browser": "Opera"}]).to_string(),
        "vivaldi_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-one", "http://127.0.0.1:47640/p/thoron-tab-two"]),
        "opera_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-two", "http://127.0.0.1:47640/p/thoron-tab-one"])}));
    assert_eq!(
        problems(&found),
        vec![("Vivaldi".to_string(), vec![]), ("Opera".to_string(), vec![])]
    );
}

#[test]
fn test_missing_pieces_are_named() {
    let found = object(
        json!({"vivaldi_installed": true, "detect": json!([{"browser": "Vivaldi"}]).to_string(),
        "vivaldi_tabs": reading(&["http://127.0.0.1:47640/p/thoron-tab-one"]), "opera_tabs": "not json"}),
    );
    let result = problems(&found);
    assert_eq!(steps(&result, "Vivaldi").len(), 1);
    assert_eq!(steps(&result, "Opera").len(), 3);
    assert_eq!(steps(&result, "Opera")[1], "detect: Opera not listed (['Vivaldi'])");
    assert_eq!(
        steps(&result, "Vivaldi")[0],
        "tabs: Vivaldi's open tabs lack ['thoron-tab-two'] (files: None)"
    );
}

#[test]
fn test_tab_urls() {
    assert_eq!(tab_urls(&reading(&["a", "b"])), vec!["a", "b"]);
    assert_eq!(tab_urls("{}"), Vec::<String>::new());
    assert_eq!(tab_urls("x"), Vec::<String>::new());
}

#[test]
fn test_the_sandbox_runs_the_rust_programs_not_python() {
    assert!(!RUN.to_lowercase().contains("python"));
    assert!(RUN.contains("$tools = 'C:\\ThoronTest\\in\\tools'"));
    assert!(RUN.contains("(Join-Path $tools 'thoron-qa-sandbox-inside.exe') -ArgumentList 'serve-pages', '47640'"));
    assert!(RUN.contains("(Join-Path $tools 'thoron-qa-portable.exe') -ArgumentList $arguments"));
    assert!(RUN.contains("$g = Tool @('session-golden', '--browser', 'unused', '--work', $env:TEMP, '--out',"));
    assert!(RUN.contains("Program 'thoron-sessions.exe' @('read', '--profile',"));
}

#[test]
fn test_a_missing_program_is_refused_before_anything_is_started() {
    let temp = Temp::new("vivaldi");
    let root = temp.path();
    let (detect, sessions, tools, work) = (
        root.join("thoron-detect.exe"),
        root.join("thoron-sessions.exe"),
        root.join("release"),
        root.join("work"),
    );
    let refused = run(&detect, &sessions, &tools, &work, 1.0).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--detect {} is not there (cargo build --release -p thoron-detect builds it)",
            detect.display()
        )
    );
    fs::write(&detect, b"MZ").unwrap();
    fs::write(&sessions, b"MZ").unwrap();
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("thoron-qa-sandbox-inside.exe"), b"MZ").unwrap();
    let refused = run(&detect, &sessions, &tools, &work, 1.0).unwrap_err();
    assert!(refused
        .0
        .contains("no thoron-qa-portable.exe (cargo build --release -p thoron-qa-portable builds it)"));
    assert!(!work.exists());
}

#[test]
fn test_the_report_names_vivaldis_version() {
    let found = object(
        json!({"vivaldi_installed": true, "opera_installed": true, "vivaldi_version": "7.1",
        "detect": json!([{"browser": "Vivaldi"}, {"browser": "Opera"}]).to_string(),
        "vivaldi_tabs": reading(&["/p/thoron-tab-one", "/p/thoron-tab-two"]),
        "opera_tabs": reading(&["/p/thoron-tab-one"]), "opera_session_files": ["Session_1"]}),
    );
    let mut out = Vec::new();
    assert_eq!(report(&found, &mut out), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "PASS  Vivaldi 7.1\nFAIL  Opera\n    tabs: Opera's open tabs lack ['thoron-tab-two'] (files: ['Session_1'])\n\
         VIVALDI AND OPERA: FAILED\n"
    );
    let mut out = Vec::new();
    assert_eq!(report(&object(json!({"error": "no end"})), &mut out), 1);
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "VIVALDI AND OPERA: NOT CHECKED (no end)\n"
    );
}
