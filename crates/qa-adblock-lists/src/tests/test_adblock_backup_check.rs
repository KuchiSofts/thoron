// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-backup-check`: native ad blocking, back up, reset and restore: the
//! offline check (ROADMAP P5.40).

use thoron_common::pyjson::{json, Value};
use thoron_qa::py;

use super::{golden, repr};
use crate::adblock_backup_check as bc;

fn changed() -> Value {
    json!({"disabled": [bc::LIST_OFF], "myFilters": bc::MINE, "allowed": [format!("[*.]{}", bc::ALLOWED)],
           "switches": {bc::SWITCH_HOST: bc::SWITCHES.to_vec()},
           "settings": {"badge": true, "block-csp-reports": true, "default-fonts": true, "webrtc": false}})
}

// ChangedTests

#[test]
fn test_the_changed_state() {
    assert!(bc::changed_problems("x", &changed()).is_empty());
}

#[test]
fn test_each_part_that_differs_is_named() {
    let mut got = changed();
    got["settings"]["default-fonts"] = json!(false);
    got["myFilters"] = json!("");
    got["switches"] = json!({});
    let found = bc::changed_problems("restore", &got);
    assert_eq!(found.len(), 3);
    assert!(found.contains(&"restore: the setting default-fonts is not on".to_string()));
}

#[test]
fn test_the_backup_file_reads_like_the_page() {
    let backup = json!({"format": "thoron-adblock-backup", "version": 1,
                        "lists": {"disabled": [bc::LIST_OFF], "added": []}, "myFilters": bc::MINE,
                        "allowed": [format!("[*.]{}", bc::ALLOWED)], "switches": {bc::SWITCH_HOST: ["popups", "-fonts"]},
                        "settings": {"badge": true, "block-csp-reports": true, "default-fonts": true}});
    assert!(bc::changed_problems("backup", &bc::backup_as_read(&backup)).is_empty());
}

// DefaultsTests

#[test]
fn test_the_defaults() {
    let mut got = json!({"disabled": [], "myFilters": "", "allowed": [], "switches": {},
                         "settings": {"badge": true, "webrtc": false, "auto-update": true, "context-menu": true,
                                      "advanced": true, "media-kb": 50, "shortcuts": {"zapper": "Ctrl+Alt+Z"},
                                      "colorblind": false, "version": "158.0.8127.3006", "theme": "auto"}});
    assert!(bc::default_problems(&got).is_empty());
    got["settings"]["auto-update"] = json!(false);
    got["settings"]["media-kb"] = json!(300);
    got["settings"]["theme"] = json!("dark");
    assert_eq!(bc::default_problems(&got).len(), 3);
}

#[test]
fn test_the_switch_for_every_site_is_left_as_it_is() {
    // P5.70: not in a backup, and a reset does not touch it, either way
    for (on, back) in [(true, 0), (false, 0), (false, -1)] {
        let got = json!({"disabled": [], "myFilters": "", "allowed": [], "switches": {},
                         "settings": {"badge": true, "auto-update": true, "context-menu": true, "advanced": true,
                                      "blocking": on, "blocking-back": back}});
        assert!(bc::default_problems(&got).is_empty());
    }
}

#[test]
fn test_whatever_is_left_is_named() {
    let found = bc::default_problems(&changed());
    assert_eq!(found.len(), 6);
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let got = json!({"disabled": ["easyprivacy"], "myFilters": bc::MINE, "allowed": ["[*.]allowed-backup.test"],
                     "switches": {bc::SWITCH_HOST: ["-fonts", "popups"]},
                     "settings": {"badge": true, "block-csp-reports": true, "default-fonts": true, "webrtc": false,
                                  "media-kb": 300, "theme": "dark", "accent": "#fff", "toolbar-position": "menu",
                                  "address-position": "icons", "auto-update": 0, "context-menu": 1}});
    assert_eq!(repr(&bc::default_problems(&got)), golden::BACKUP_DEFAULT_PROBLEMS);
    assert_eq!(
        repr(&bc::changed_problems(
            "x",
            &json!({"settings": {"badge": 1}, "switches": {}})
        )),
        golden::BACKUP_CHANGED_PROBLEMS
    );
    // the made-up uBlock Origin file, as json.dumps(..., indent=2) writes it
    assert_eq!(py::dumps_indent(&bc::ubo_backup(), 2), golden::BACKUP_UBO_FILE);
    let got =
        json!({"settings": {"badge": 0, "media-kb": 80.0}, "disabled": ["x"], "allowed": ["moz-extension-scheme"]});
    assert_eq!(
        repr(&bc::ublock_problems(&got, "nothing")),
        golden::BACKUP_UBLOCK_PROBLEMS
    );
}
