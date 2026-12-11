// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser credits-check`: chrome://credits lists what Thoron is built from, the offline check
//! (ROADMAP P2.5).

use thoron_common::pyjson::{json, Value};

use crate::credits_check as cc;

fn page() -> Value {
    Value::List(page_list())
}

fn page_list() -> Vec<Value> {
    cc::ENTRIES
        .iter()
        .map(|name| {
            let wants: &[&str] = cc::TEXTS
                .iter()
                .find(|(n, _)| n == name)
                .map_or(&["Mozilla Public License"], |(_, w)| w);
            let text = format!("{} {}", wants.join(" "), "x".repeat(100));
            json!({"name": name, "text": text})
        })
        .collect()
}

#[test]
fn test_a_complete_page_passes() {
    assert_eq!(cc::listed_problems(&page()).unwrap(), Vec::<String>::new());
    assert_eq!(cc::texts_problems(&page()).unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_missing_entry_or_an_empty_text_fails() {
    assert_eq!(
        cc::listed_problems(&Value::List(page_list()[1..].to_vec()))
            .unwrap()
            .len(),
        1
    );
    let mut short = page();
    short[0]["text"] = json!("BSD");
    assert_eq!(cc::listed_problems(&short).unwrap().len(), 1);
}

#[test]
fn test_a_text_without_what_it_must_hold_fails() {
    let mut wrong = page();
    wrong[1]["text"] = json!("x".repeat(200));
    assert_eq!(cc::texts_problems(&wrong).unwrap().len(), 2);
}

/// What the page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_page_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(cc::listed_problems(&json!({"a": 1}))),
        err("TypeError: string indices must be integers, not 'str'")
    );
    assert_eq!(
        line(cc::listed_problems(&json!(5))),
        err("TypeError: 'int' object is not iterable")
    );
    assert_eq!(
        line(cc::listed_problems(&json!([[1]]))),
        err("TypeError: list indices must be integers or slices, not str")
    );
    assert_eq!(
        line(cc::listed_problems(&json!([{"name": 5}]))),
        err("AttributeError: 'int' object has no attribute 'strip'")
    );
    assert_eq!(
        line(cc::listed_problems(&json!([{"text": ""}]))),
        err("KeyError: 'name'")
    );
    assert_eq!(
        line(cc::listed_problems(&json!([{"name": "Thorium", "text": 5}]))),
        err("AttributeError: 'int' object has no attribute 'strip'")
    );
    assert_eq!(cc::listed_problems(&json!({})).unwrap().len(), 5);
    let name = "Patches from other browser projects";
    assert_eq!(
        line(cc::texts_problems(&json!([{"name": name, "text": 5}]))),
        err("TypeError: argument of type 'int' is not iterable")
    );
    assert_eq!(
        cc::texts_problems(&json!([{"name": name, "text": ["ungoogled-chromium"]}])).unwrap(),
        [
            "texts: 'Patches from other browser projects' does not hold 'Bromite and Cromite'",
            "texts: 'Patches from other browser projects' does not hold 'PATCH_LICENSES.md'"
        ]
    );
    assert_eq!(
        line(cc::texts_problems(&json!([{"name": name}]))),
        err("KeyError: 'text'")
    );
}
