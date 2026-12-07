// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-menulists-check`: native ad blocking, the filter lists in the
//! blocker's menu: the offline check (ROADMAP P5.71).

use thoron_common::pyjson::json;

use super::{golden, repr};
use crate::adblock_menulists_check as mc;

// StepTests

#[test]
fn test_shown() {
    let rows = vec![
        json!({"name": "EasyList", "box": true, "on": true, "remove": false, "n": "78,126"}),
        json!({"name": "EasyPrivacy", "box": true, "on": true, "remove": false, "n": "56,631"}),
    ];
    let seen = json!({"count": "(2 of 2 on)", "rows": rows});
    assert!(mc::shown_problems(&seen).is_empty());
    let mut bad = rows[0].clone();
    bad["box"] = json!(false);
    bad["n"] = json!("");
    assert_eq!(mc::shown_problems(&json!({"count": "", "rows": [bad]})).len(), 4);
    assert_eq!(mc::row(&seen, "EasyPrivacy")["n"], json!("56,631"));
    assert_eq!(mc::row(&seen, "nothing"), json!({}));
}

#[test]
fn test_the_added_list_is_a_list() {
    assert!(mc::EXTRA_TEXT.starts_with("! Title: "));
    assert!(mc::EXTRA_TEXT.contains("||"));
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let seen = json!({"count": null, "rows": [{"name": "a", "box": false, "n": ""}]});
    assert_eq!(repr(&mc::shown_problems(&seen)), golden::MENULISTS_SHOWN);
}
