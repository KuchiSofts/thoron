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
    assert_eq!(
        lc::update_problems(&json!(""), &Value::List(lists().clone())).unwrap(),
        NONE
    );
    let mut failed = vec![lists()[0].clone(), lists()[1].clone()];
    failed[0]["note"] = json!("kept: download failed");
    assert_eq!(
        lc::update_problems(&json!(""), &Value::List(failed.clone()))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::update_problems(&json!("No list could be downloaded."), &Value::List(lists().clone()))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::update_problems(&json!(""), &Value::List(vec![lists()[2].clone()]))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_rules() {
    assert_eq!(lc::rules_problems(&Value::List(lists().clone())).unwrap(), NONE);
    let mut few = vec![lists()[0].clone(), lists()[1].clone()];
    few[0]["rules"] = json!(12);
    few[1]["rules"] = json!(50);
    assert_eq!(lc::rules_problems(&Value::List(few.clone())).unwrap().len(), 3);
}

// MenuTests

#[test]
fn test_switch() {
    assert_eq!(
        lc::switch_problems(
            &json!({"state": "EasyPrivacy is switched off."}),
            &json!(false),
            &json!(true)
        )
        .unwrap(),
        NONE
    );
    assert_eq!(
        lc::switch_problems(&json!({"state": ""}), &json!(true), &json!(false))
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn test_add() {
    let new = vec![json!({"name": "uBlock filters - LAN", "remove": true})];
    assert_eq!(
        lc::add_problems(&json!("The list was added and is in use."), &new, Some(true)).unwrap(),
        NONE
    );
    assert_eq!(
        lc::add_problems(&json!("Not a filter list."), &[], None).unwrap().len(),
        3
    );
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
        repr(&lc::update_problems(&Value::Null, &Value::List(lists.clone())).unwrap()),
        golden::LIVE_UPDATE_PROBLEMS
    );
    assert_eq!(
        repr(&lc::rules_problems(&Value::List(lists.clone())).unwrap()),
        golden::LIVE_RULES_PROBLEMS
    );
    assert_eq!(
        repr(&lc::switch_problems(&json!({"state": null}), &json!(0), &Value::Null).unwrap()),
        golden::LIVE_SWITCH_PROBLEMS
    );
    assert_eq!(
        repr(&lc::add_problems(&json!("x"), &[json!({"name": "a", "remove": false})], Some(false)).unwrap()),
        golden::LIVE_ADD_PROBLEMS
    );
}

/// What the page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(lc::update_problems(&json!(""), &json!(5))),
        err("TypeError: 'int' object is not iterable")
    );
    assert_eq!(
        line(lc::update_problems(&json!(""), &json!("ab"))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        lc::update_problems(&json!(""), &json!({})).unwrap(),
        ["update: no list is in use"]
    );
    assert_eq!(
        line(lc::rules_problems(&json!([{"enabled": 1, "id": "a", "rules": true}]))),
        Ok(vec![
            "rules: a holds only True rules".to_string(),
            "rules: the lists hold 1 rules together".to_string()
        ])
    );
    assert_eq!(
        line(lc::switch_problems(&json!([]), &json!(false), &json!(true))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        line(lc::add_problems(&json!("x"), &[json!(3)], Some(true))),
        err("AttributeError: 'int' object has no attribute 'get'")
    );
}

/// A count past 64 bits is an int to Python too: no problem, and it is in the total.
#[test]
fn test_a_count_past_64_bits_is_an_int() {
    let lists = thoron_qa::py::loads(r#"[{"enabled": true, "id": "x", "rules": 100000000000000000000}]"#).unwrap();
    assert_eq!(lc::rules_problems(&lists).unwrap(), Vec::<String>::new());
}
