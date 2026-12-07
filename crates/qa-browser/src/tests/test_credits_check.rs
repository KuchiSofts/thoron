// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser credits-check`: chrome://credits lists what Thoron is built from, the offline check
//! (ROADMAP P2.5).

use thoron_common::pyjson::{json, Value};

use crate::credits_check as cc;

fn page() -> Vec<Value> {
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
    assert_eq!(cc::listed_problems(&page()[1..]).unwrap().len(), 1);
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
