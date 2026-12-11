// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-shortcuts-check`: native ad blocking, keyboard shortcuts: the offline
//! check (ROADMAP P5.50).

use thoron_common::pyjson::json;

use crate::adblock_shortcuts_check as sc;

#[test]
fn test_the_boxes() {
    assert_eq!(
        sc::set_problems(&json!({"zapper": "Ctrl+Alt+Z", "javascript": "Ctrl+Alt+J", "picker": ""})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(sc::set_problems(&json!({"zapper": "Ctrl+Z"})).unwrap().len(), 2);
    assert_eq!(
        sc::set_problems(&json!({"zapper": "Ctrl+Z"})).unwrap(),
        [
            "set: the box for zapper shows 'Ctrl+Z', not 'Ctrl+Alt+Z'",
            "set: the box for javascript shows None, not 'Ctrl+Alt+J'"
        ]
    );
}

#[test]
fn test_the_page() {
    assert_eq!(
        sc::page_problems(
            "zapper",
            &json!({"title": "script ran", "zapped": true}),
            true,
            Some(true),
            None
        )
        .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        sc::page_problems("off", &json!({"title": "no script"}), false, None, None).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        sc::page_problems(
            "unset",
            &json!({"title": "script ran", "keys": ["KeyQ", "KeyZ"]}),
            true,
            None,
            Some(&["KeyQ", "KeyZ"])
        )
        .unwrap(),
        Vec::<String>::new()
    );
    let found = sc::page_problems(
        "zapper",
        &json!({"title": "no script", "zapped": false, "keys": []}),
        true,
        Some(true),
        Some(&["KeyQ"]),
    )
    .unwrap();
    assert_eq!(found.len(), 3);
    assert_eq!(
        found,
        [
            "zapper: the page's script did not run ('no script')",
            "zapper: the element is still there",
            "zapper: the page got the keys [], not ['KeyQ']"
        ]
    );
}

#[test]
fn test_the_test_page() {
    assert!(sc::PAGE.contains("id=\"zap-me\""));
    assert!(sc::PAGE.contains("document.title = 'script ran'"));
}
