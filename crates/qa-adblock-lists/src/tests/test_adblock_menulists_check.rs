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
    assert!(mc::shown_problems(&seen).unwrap().is_empty());
    let mut bad = rows[0].clone();
    bad["box"] = json!(false);
    bad["n"] = json!("");
    assert_eq!(
        mc::shown_problems(&json!({"count": "", "rows": [bad]})).unwrap().len(),
        4
    );
    assert_eq!(mc::row(&seen, "EasyPrivacy").unwrap()["n"], json!("56,631"));
    assert_eq!(mc::row(&seen, "nothing").unwrap(), json!({}));
}

#[test]
fn test_the_added_list_is_a_list() {
    assert!(mc::EXTRA_TEXT.starts_with("! Title: "));
    assert!(mc::EXTRA_TEXT.contains("||"));
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let seen = json!({"count": null, "rows": [{"name": "a", "box": false, "n": ""}]});
    assert_eq!(repr(&mc::shown_problems(&seen).unwrap()), golden::MENULISTS_SHOWN);
}

/// What the menu never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_menu_of_another_shape_ends_as_python_ended() {
    use crate::adblock_menulists_check::{row, shown_problems};
    use thoron_common::pyjson::json;
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(shown_problems(&json!([1]))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        line(shown_problems(&json!({"rows": 5}))),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        line(shown_problems(&json!({"rows": ["ab", "cd"]}))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        shown_problems(&json!({"rows": [{"box": 1, "n": 1}, {"box": 1, "n": 0}], "count": 7})).unwrap(),
        [
            "shown: a list has no rule count",
            "shown: the section says 7 about how many are on"
        ]
    );
    assert_eq!(
        row(&json!({"rows": [1]}), "x").map_err(|e| e.line()),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    assert_eq!(row(&json!({"rows": 0}), "x").unwrap(), json!({}));
    assert_eq!(
        row(&json!({"rows": [{"name": "x", "on": 1}]}), "x").unwrap(),
        json!({"name": "x", "on": 1})
    );
}
