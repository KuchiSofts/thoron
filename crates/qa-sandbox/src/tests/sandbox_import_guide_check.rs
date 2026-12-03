// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_import_guide_check.py: the parts of the check that do not need Windows Sandbox.
//! Its test of `copy_python` is not here: the check never copied Python, and the Sandbox checks that did copy
//! Thoron's Rust programs now.

use std::fs;

use serde_json::{json, Value};

use super::{merge, object, Temp};
use crate::sandbox_import_guide_check::*;
use thoron_qa::sandbox_install_check::Results;

fn good() -> Results {
    object(json!({
        "installed": true, "thorium_window": true,
        "detect_running": {"exit": 0, "text": "Thorium (C:\\x\\User Data) (running: close it before an import)\n  Default"}, // privacy-check: allow
        "import_running": {"exit": 1, "text": "refused: the source browser is running; close it completely first"},
        "import_too_soon": {"exit": 1, "text": "refused: the source was written a moment ago (x), so its browser may still be closing; wait half a minute and import again"},
        "detect": {"exit": 0, "text": "Thorium (C:\\x\\User Data)\n  Default: Person 1"}, // privacy-check: allow
        "import": {"exit": 0, "text": "Imported 1 profile"}, "report": true, "marker_copied": true,
        "thoron_window": true, "marker_kept": true,
        "import_again": {"exit": 1, "text": "refused: C:\\y already holds a profile; nothing was changed"}, // privacy-check: allow
        "marker_after_again": true, "done": true}))
}

fn count(found: &Steps) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

fn step<'a>(found: &'a Steps, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

#[test]
fn test_a_run_that_followed_the_guide() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_step_that_differs_from_the_guide() {
    let cases: Vec<(Value, &str)> = vec![
        (
            json!({"detect_running": {"exit": 0, "text": "Thorium\n  Default"}}),
            "detect, running",
        ),
        (json!({"import_running": {"exit": 0, "text": ""}}), "import, running"),
        (
            json!({"import_too_soon": {"exit": 0, "text": "Imported"}}),
            "import, too soon",
        ),
        (
            json!({"detect": {"exit": 0, "text": "Thorium (running: close it before an import)\n  Default"}}),
            "detect",
        ),
        (json!({"import": {"exit": 1, "text": "refused"}}), "import"),
        (json!({"report": false}), "import"),
        (json!({"marker_copied": false}), "import"),
        (json!({"marker_kept": false}), "first start"),
        (
            json!({"import_again": {"exit": 0, "text": "Imported"}}),
            "import, again",
        ),
        (json!({"marker_after_again": false}), "import, again"),
        (json!({"installed": false}), "setup"),
    ];
    for (change, name) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change}: {found:?}");
        assert_eq!(count(&found), 1, "{change}: {found:?}");
    }
}

#[test]
fn test_the_programs_are_run_as_the_guide_runs_them() {
    // in the folder that holds them, with no Python on the clean Windows
    assert!(RUN.contains("Tool 'thoron-detect.exe' @()"));
    assert_eq!(RUN.matches("Tool 'thoron-import-profile.exe' @('--from', ").count(), 4);
    assert!(RUN.contains("Set-Location $programs"));
    assert!(!RUN.to_lowercase().contains("python"));
}

#[test]
fn test_the_sandbox_gets_the_installer_and_the_two_programs() {
    let temp = Temp::new("import-guide");
    let root = temp.path();
    let (installer, tools, work) = (
        root.join("thoron_installer.exe"),
        root.join("release"),
        root.join("work"),
    );
    fs::write(&installer, b"installer").unwrap();
    fs::create_dir(&tools).unwrap();
    fs::write(tools.join("thoron-detect.exe"), b"detect").unwrap();
    let refused = prepare(&installer, &tools, &work).unwrap_err();
    assert!(refused.0.contains("thoron-import-profile.exe"), "{}", refused.0);
    fs::write(tools.join("thoron-import-profile.exe"), b"import").unwrap();
    prepare(&installer, &tools, &work).unwrap();
    let mut names: Vec<String> = fs::read_dir(work.join("in/programs"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, PROGRAMS.to_vec());
    assert!(work.join("in/install/thoron_installer.exe").is_file());
    assert!(fs::read(work.join("in/run.ps1")).unwrap().starts_with(b"\xef\xbb\xbf"));
    assert!(!work.join("in/python").exists());
}

#[test]
fn test_the_steps_are_reported_in_their_order() {
    let mut out = Vec::new();
    let found = problems(&merge(&[&good(), &object(json!({"report": false}))]));
    assert_eq!(report(&found, "IMPORT GUIDE CHECK", &mut out), 1);
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("PASS  setup\nPASS  detect, running\n"));
    assert!(text.contains("FAIL  import\n      no Thoron import report.json beside the destination\n"));
    assert!(text.ends_with("IMPORT GUIDE CHECK: FAILED (1 problem(s))\n"));
}

#[test]
fn test_a_missing_program_of_tools_is_named_with_its_package() {
    let temp = Temp::new("need");
    let refused = need(temp.path(), &[("thoron-qa-sandbox-inside", "thoron-qa-sandbox")]).unwrap_err();
    assert_eq!(
        refused.0,
        format!(
            "--tools {} has no thoron-qa-sandbox-inside.exe (cargo build --release -p thoron-qa-sandbox builds it)",
            temp.path().display()
        )
    );
    assert_eq!(head("abcdef", 2), "ab");
    assert_eq!(tail("abcdef", 2), "ef");
    assert_eq!(tail("ab", 5), "ab");
}
