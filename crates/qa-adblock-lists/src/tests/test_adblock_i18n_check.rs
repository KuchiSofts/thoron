// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-i18n-check`: native ad blocking, its pages in the browser's language:
//! the offline check (ROADMAP P5.51).

use std::collections::BTreeSet;

use thoron_common::pyjson::json;

use super::{golden, repr};
use crate::adblock_i18n_check as ic;

fn english() -> BTreeSet<String> {
    [
        "Save",
        "Block element",
        "JavaScript",
        "Sites",
        "Allow: example.com on this site",
        "Thoron",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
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
    let texts: Vec<String> = [
        "Guardar",
        "Block element",
        "JavaScript",
        "Sites",
        "Permitir: example.com en este sitio",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(ic::english_left(&texts, &english()), ["Block element"]);
}

#[test]
fn test_the_steps() {
    let good = json!({"lang": "es", "dir": "ltr", "texts": ["Guardar", "uBlock Origin"]});
    assert!(ic::lang_problems("es", "menu", &good, &english()).is_empty());
    let bad = json!({"lang": "en-US", "dir": "ltr", "texts": ["Save"]});
    assert_eq!(ic::lang_problems("es", "menu", &bad, &english()).len(), 2);
    let many: Vec<&str> = vec!["x"; 30];
    assert!(ic::english_problems("menu", &json!({"lang": "en-US", "dir": "ltr", "texts": many})).is_empty());
    assert_eq!(
        ic::english_problems("menu", &json!({"lang": "es", "dir": "ltr", "texts": []})).len(),
        2
    );
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let saves: Vec<String> = (0..18).map(|i| format!("Save {i}")).collect();
    let seen = json!({"lang": "EN", "dir": null, "texts": saves});
    let english: BTreeSet<String> = saves.iter().cloned().collect();
    assert_eq!(
        repr(&ic::lang_problems("es", "menu", &seen, &english)),
        golden::I18N_LANG
    );
    assert_eq!(
        repr(&ic::english_problems("menu", &json!({"lang": "es"}))),
        golden::I18N_ENGLISH
    );
}
