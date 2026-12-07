// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-live-update-check`: native ad blocking, filter list updates from the
//! real list servers: the online check (ROADMAP P5.70).

use thoron_common::pyjson::{json, Value};

use super::{golden, repr};
use crate::adblock_live_update_check as lc;

fn lists() -> Vec<Value> {
    vec![
        json!({"id": "easylist", "enabled": true, "note": "updated", "rules": 78000}),
        json!({"id": "urlhaus-1", "enabled": true, "note": "unchanged", "rules": 109000}),
        json!({"id": "off-list", "enabled": false, "note": "", "rules": 0}),
    ]
}

const NONE: [String; 0] = [];

// StepTests

#[test]
fn test_update() {
    assert_eq!(lc::update_problems(&json!(""), &lists()), NONE);
    let mut failed = vec![lists()[0].clone(), lists()[1].clone()];
    failed[0]["note"] = json!("kept: download failed");
    assert_eq!(lc::update_problems(&json!(""), &failed).len(), 1);
    assert_eq!(
        lc::update_problems(&json!("No list could be downloaded."), &lists()).len(),
        1
    );
    assert_eq!(lc::update_problems(&json!(""), &[lists()[2].clone()]).len(), 1);
}

#[test]
fn test_rules() {
    assert_eq!(lc::rules_problems(&lists()), NONE);
    let mut few = vec![lists()[0].clone(), lists()[1].clone()];
    few[0]["rules"] = json!(12);
    few[1]["rules"] = json!(50);
    assert_eq!(lc::rules_problems(&few).len(), 3);
}

// MenuTests

#[test]
fn test_switch() {
    assert_eq!(
        lc::switch_problems(
            &json!({"state": "EasyPrivacy is switched off."}),
            &json!(false),
            &json!(true)
        ),
        NONE
    );
    assert_eq!(
        lc::switch_problems(&json!({"state": ""}), &json!(true), &json!(false)).len(),
        3
    );
}

#[test]
fn test_add() {
    let new = vec![json!({"name": "uBlock filters - LAN", "remove": true})];
    assert_eq!(
        lc::add_problems(&json!("The list was added and is in use."), &new, Some(true)),
        NONE
    );
    assert_eq!(lc::add_problems(&json!("Not a filter list."), &[], None).len(), 3);
    assert!(lc::ADDED_LIST.starts_with("https://"));
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let lists = vec![
        json!({"id": "easylist", "enabled": true, "note": "kept: download failed", "rules": 12}),
        json!({"id": "x", "enabled": 1, "note": null, "rules": true}),
        json!({"id": "y", "enabled": true, "rules": 50.5}),
    ];
    assert_eq!(
        repr(&lc::update_problems(&Value::Null, &lists)),
        golden::LIVE_UPDATE_PROBLEMS
    );
    assert_eq!(repr(&lc::rules_problems(&lists)), golden::LIVE_RULES_PROBLEMS);
    assert_eq!(
        repr(&lc::switch_problems(&json!({"state": null}), &json!(0), &Value::Null)),
        golden::LIVE_SWITCH_PROBLEMS
    );
    assert_eq!(
        repr(&lc::add_problems(
            &json!("x"),
            &[json!({"name": "a", "remove": false})],
            Some(false)
        )),
        golden::LIVE_ADD_PROBLEMS
    );
}
