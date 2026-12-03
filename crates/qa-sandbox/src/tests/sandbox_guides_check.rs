// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_guides_check.py: the parts of the check that do not need Windows Sandbox.

use serde_json::{json, Map, Value};

use super::{merge, object};
use crate::sandbox_guides_check::*;

fn good() -> Map<String, Value> {
    object(
        json!({"readonly_result": "Image: x | Text: Thoron could not be installed | Text: 109 | Pane: ",
        "readonly_exit": 109, "install_question_found": true, "install_done_found": true, "install_exit": 0,
        "install_folder": true, "install_entry": "Thoron 0.1.1", "install_task": true, "first_window": true,
        "first_profile": true, "mode_file": "off", "mode_scheduled_exit": 9, "remove_backup": true,
        "remove_question": true, "remove_boxes": ["box = Off"], "remove_program_gone": true,
        "remove_entry_gone": true, "remove_task_gone": true, "remove_profile_kept": true,
        "portable_hash_matches": true, "portable_extracted": true, "portable_window": true,
        "portable_profile": true, "portable_gone": true, "done": true}),
    )
}

fn step<'a>(found: &'a Problems, name: &str) -> &'a Vec<String> {
    &found.iter().find(|(s, _)| s == name).unwrap().1
}

fn count(found: &Problems) -> usize {
    found.iter().map(|(_, v)| v.len()).sum()
}

#[test]
fn test_a_run_that_followed_every_step() {
    let found = problems(&good());
    assert_eq!(count(&found), 0, "{found:?}");
}

#[test]
fn test_each_step_that_differs_from_its_guide() {
    let cases = [
        (
            json!({"readonly_result": "Text: something else"}),
            "install, step 3: read-only folder",
            "109",
        ),
        (
            json!({"readonly_exit": 0}),
            "install, step 3: read-only folder",
            "ended with 0",
        ),
        (
            json!({"install_question_found": false}),
            "install, step 4",
            "no question",
        ),
        (
            json!({"install_done_found": false}),
            "install, step 4",
            "no message at the end",
        ),
        (
            json!({"install_exit": "timeout"}),
            "install, step 4",
            "ended with timeout",
        ),
        (json!({"install_folder": false}), "install, step 5", "no thoron.exe"),
        (
            json!({"install_entry": null}),
            "install, step 6",
            "list of installed apps",
        ),
        (
            json!({"install_task": false}),
            "install, step 7",
            "no daily update task",
        ),
        (json!({"first_profile": false}), "first start", "make its profile"),
        (json!({"mode_file": ""}), "updates, section 4", "update-mode holds"),
        (json!({"mode_scheduled_exit": 4}), "updates, section 4", "ended with 4"),
        (
            json!({"remove_question": false}),
            "remove, installed, step 3",
            "no Uninstall question",
        ),
        (
            json!({"remove_boxes": ["box = On"]}),
            "remove, installed, step 4",
            "not unticked",
        ),
        (json!({"remove_boxes": []}), "remove, installed, step 4", "not unticked"),
        (
            json!({"remove_profile_kept": false}),
            "remove, installed",
            "profile was not kept",
        ),
        (json!({"remove_task_gone": false}), "remove, installed", "daily task"),
        (json!({"portable_hash_matches": false}), "portable, step 2", "SHA-256"),
        (json!({"portable_extracted": false}), "portable, step 3", "Extract All"),
        (json!({"portable_profile": false}), "portable, step 4", "User Data"),
        (
            json!({"portable_gone": false}),
            "remove, portable",
            "could not be deleted",
        ),
        (json!({"error_install": "boom"}), "script", "error_install: boom"),
    ];
    for (change, name, words) in cases {
        let found = problems(&merge(&[&good(), &object(change.clone())]));
        assert_eq!(step(&found, name).len(), 1, "{change}: {found:?}");
        assert!(step(&found, name)[0].contains(words), "{change}: {found:?}");
        assert_eq!(count(&found), 1, "{change}: {found:?}");
    }
}

#[test]
fn test_a_single_box_saved_as_a_string_still_counts() {
    let found = problems(&merge(&[&good(), &object(json!({"remove_boxes": "box = Off"}))]));
    assert!(step(&found, "remove, installed, step 4").is_empty());
}

#[test]
fn test_buttons_are_pressed_by_id_or_by_default_never_by_their_words() {
    // Windows names the buttons in its own language: the script does not depend on their text
    assert!(RUN.contains("[Dialogs]::Click($d, 6)")); // IDYES, the installer's Install
    assert!(RUN.contains("[Dialogs]::Click($d, 1)")); // IDOK
    assert!(RUN.contains("SendWait('{ENTER}')")); // the uninstall question's default button
    assert!(!RUN.contains("FindButton 'OK'"));
    assert!(!RUN.contains("FindButton 'Uninstall'"));
}

#[test]
fn test_the_guide_command_is_run_as_the_guide_writes_it() {
    assert!(RUN.contains("Set-Content -Path \"$env:LOCALAPPDATA\\Thoron\\Application\\update-mode\" -Value off"));
}

#[test]
fn test_the_boxes_are_printed_as_python_printed_them() {
    // `boxes = r.get("remove_boxes") or []`: a dict is gone through by its keys and printed as it is
    let mut r = good();
    r.insert("remove_boxes".into(), json!({"box = On": 1}));
    let found = problems(&r);
    assert_eq!(
        step(&found, "remove, installed, step 4"),
        &vec!["the box that deletes browsing data is not unticked: {'box = On': 1}".to_string()]
    );
    r.insert("remove_boxes".into(), json!("box = On"));
    assert_eq!(
        step(&problems(&r), "remove, installed, step 4"),
        &vec!["the box that deletes browsing data is not unticked: ['box = On']".to_string()]
    );
}
