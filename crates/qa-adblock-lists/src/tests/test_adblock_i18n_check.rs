// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-i18n-check`: native ad blocking, its pages in the browser's language:
//! the offline check (ROADMAP P5.51).

use thoron_common::pyjson::{json, Value};

use super::{golden, repr};
use crate::adblock_i18n_check as ic;

fn english() -> Vec<Value> {
    ic::english_set(&json!([
        "Save",
        "Block element",
        "JavaScript",
        "Sites",
        "Allow: example.com on this site",
        "Thoron"
    ]))
    .unwrap()
}

// TextTests

#[test]
fn test_names_and_rules_are_not_words() {
    for text in [
        "JavaScript",
        "uBlock Origin",
        "Ctrl+Alt+Z",
        "12 KB",
        "||ads.example^",
        "Thoron",
    ] {
        assert!(!ic::has_words(text), "{text}");
    }
    assert!(ic::has_words("Save now"));
}

#[test]
fn test_english_left() {
    let texts = json!([
        "Guardar",
        "Block element",
        "JavaScript",
        "Sites",
        "Permitir: example.com en este sitio"
    ]);
    assert_eq!(ic::english_left(&texts, &english()).unwrap(), [json!("Block element")]);
}

#[test]
fn test_the_steps() {
    let good = json!({"lang": "es", "dir": "ltr", "texts": ["Guardar", "uBlock Origin"]});
    assert!(ic::lang_problems("es", "menu", &good, &english()).unwrap().is_empty());
    let bad = json!({"lang": "en-US", "dir": "ltr", "texts": ["Save"]});
    assert_eq!(ic::lang_problems("es", "menu", &bad, &english()).unwrap().len(), 2);
    let many: Vec<&str> = vec!["x"; 30];
    assert!(
        ic::english_problems("menu", &json!({"lang": "en-US", "dir": "ltr", "texts": many}))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        ic::english_problems("menu", &json!({"lang": "es", "dir": "ltr", "texts": []}))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let saves: Vec<String> = (0..18).map(|i| format!("Save {i}")).collect();
    let seen = json!({"lang": "EN", "dir": null, "texts": saves});
    let english = ic::english_set(&json!(saves)).unwrap();
    assert_eq!(
        repr(&ic::lang_problems("es", "menu", &seen, &english).unwrap()),
        golden::I18N_LANG
    );
    assert_eq!(
        repr(&ic::english_problems("menu", &json!({"lang": "es"})).unwrap()),
        golden::I18N_ENGLISH
    );
}

/// What a page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_page_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    let e = ic::english_set(&json!(["Save", "Block element"])).unwrap();
    assert_eq!(
        line(ic::english_problems("menu", &json!([1]))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        line(ic::english_problems(
            "menu",
            &json!({"lang": "en", "dir": "ltr", "texts": 5})
        )),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        line(ic::english_problems("menu", &json!({"lang": null, "texts": null}))),
        err("TypeError: object of type 'NoneType' has no len()")
    );
    assert_eq!(
        line(ic::lang_problems(
            "es",
            "menu",
            &json!({"lang": "es", "dir": "ltr", "texts": [["a"]]}),
            &e
        )),
        err("TypeError: unhashable type: 'list'")
    );
    assert_eq!(
        ic::lang_problems(
            "es",
            "menu",
            &json!({"lang": "es", "dir": "ltr", "texts": [1, "Save"]}),
            &e
        )
        .unwrap(),
        ["es: menu: not translated: 'Save'"]
    );
    assert_eq!(
        ic::lang_problems("es", "menu", &json!({"lang": 5, "dir": "ltr", "texts": "Save"}), &e).unwrap(),
        ["es: menu: the page is lang 5, dir 'ltr'"]
    );
    let with_one = ic::english_set(&json!([1, "Save"])).unwrap();
    assert_eq!(
        line(ic::lang_problems(
            "es",
            "menu",
            &json!({"lang": "es", "dir": "ltr", "texts": [1]}),
            &with_one
        )),
        err("TypeError: expected string or bytes-like object, got 'int'")
    );
    assert_eq!(
        ic::english_set(&json!([[1]])).map_err(|e| e.line()),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
}
