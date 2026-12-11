// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser glic-check`: Chromium's Gemini plumbing is not loaded or shown, the offline check
//! (ROADMAP S.16).

use thoron_common::pyjson::{json, Value};

use crate::glic_check as gc;

fn pdf() -> Value {
    json!({"name": "Chromium PDF Viewer", "location": "COMPONENT"})
}

fn gemini() -> Value {
    json!({"name": "Gemini in Chrome", "location": "COMPONENT"})
}

fn menu(ids: &[&str], hidden: &[&str]) -> Vec<Value> {
    ids.iter()
        .map(|i| json!({"id": i, "href": format!("/{i}"), "shown": !hidden.contains(i)}))
        .collect()
}

fn full() -> Vec<Value> {
    menu(
        &[
            "people",
            "autofill",
            "privacy",
            "performance",
            "appearance",
            "search",
            "thoronAdblockLink",
        ],
        &[],
    )
}

fn plus(mut a: Vec<Value>, b: Vec<Value>) -> Vec<Value> {
    a.extend(b);
    a
}

#[test]
fn test_component() {
    assert_eq!(
        gc::component_problems(&Value::List(vec![pdf()])).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        gc::component_problems(&Value::List(vec![gemini(), pdf()]))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        gc::component_problems(&Value::List(vec![json!({"name": "Glic helper"})]))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(gc::component_problems(&Value::List(vec![])).unwrap().len(), 1);
}

#[test]
fn test_settings() {
    assert_eq!(
        gc::settings_problems(&Value::List(full().clone())).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        gc::settings_problems(&Value::List(plus(full(), menu(&["ai"], &[]))))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        gc::settings_problems(&Value::List(plus(full(), menu(&["ai"], &["ai"])))).unwrap(),
        Vec::<String>::new()
    );
    let without: Vec<Value> = full()
        .into_iter()
        .filter(|m| m["id"] != json!("thoronAdblockLink"))
        .collect();
    assert_eq!(gc::settings_problems(&Value::List(without.clone())).unwrap().len(), 1);
    assert_eq!(gc::settings_problems(&json!([])).unwrap().len(), 1);
}

#[test]
fn test_an_entry_is_known_by_its_address_too() {
    let other = plus(full(), vec![json!({"id": "renamed", "href": "/ai", "shown": true})]);
    assert_eq!(gc::settings_problems(&Value::List(other.clone())).unwrap().len(), 1);
}

#[test]
fn test_switch() {
    assert_eq!(
        gc::switch_problems(&Value::List(vec![gemini(), pdf()])).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(gc::switch_problems(&Value::List(vec![pdf()])).unwrap().len(), 1);
}

/// What the browser never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        gc::component_problems(&json!({})).unwrap(),
        ["component: the browser's list of extensions could not be read"]
    );
    assert_eq!(
        line(gc::component_problems(&json!({"a": 1}))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        line(gc::component_problems(&json!(5))),
        err("TypeError: 'int' object is not iterable")
    );
    assert_eq!(
        line(gc::component_problems(&json!([{"name": 5}]))),
        err("AttributeError: 'int' object has no attribute 'lower'")
    );
    assert_eq!(
        gc::component_problems(&json!([{"name": "Gemini X"}])).unwrap(),
        ["component: a new profile holds ['Gemini X']"]
    );
    assert_eq!(
        gc::settings_problems(&json!({})).unwrap(),
        ["settings: the side menu could not be read (0 entries)"]
    );
    assert_eq!(
        line(gc::settings_problems(&json!([{"shown": 1, "href": "/ai"}]))),
        err("KeyError: 'id'")
    );
    assert_eq!(
        line(gc::settings_problems(&json!("ab"))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        gc::switch_problems(&json!({})).unwrap(),
        ["switch: with the main switch on the component is not there, so the first step proves nothing"]
    );
}
