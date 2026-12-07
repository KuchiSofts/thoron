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
    assert_eq!(gc::component_problems(&[pdf()]), Vec::<String>::new());
    assert_eq!(gc::component_problems(&[gemini(), pdf()]).len(), 1);
    assert_eq!(gc::component_problems(&[json!({"name": "Glic helper"})]).len(), 1);
    assert_eq!(gc::component_problems(&[]).len(), 1);
}

#[test]
fn test_settings() {
    assert_eq!(gc::settings_problems(&full()).unwrap(), Vec::<String>::new());
    assert_eq!(
        gc::settings_problems(&plus(full(), menu(&["ai"], &[]))).unwrap().len(),
        1
    );
    assert_eq!(
        gc::settings_problems(&plus(full(), menu(&["ai"], &["ai"]))).unwrap(),
        Vec::<String>::new()
    );
    let without: Vec<Value> = full()
        .into_iter()
        .filter(|m| m["id"] != json!("thoronAdblockLink"))
        .collect();
    assert_eq!(gc::settings_problems(&without).unwrap().len(), 1);
    assert_eq!(gc::settings_problems(&[]).unwrap().len(), 1);
}

#[test]
fn test_an_entry_is_known_by_its_address_too() {
    let other = plus(full(), vec![json!({"id": "renamed", "href": "/ai", "shown": true})]);
    assert_eq!(gc::settings_problems(&other).unwrap().len(), 1);
}

#[test]
fn test_switch() {
    assert_eq!(gc::switch_problems(&[gemini(), pdf()]), Vec::<String>::new());
    assert_eq!(gc::switch_problems(&[pdf()]).len(), 1);
}
