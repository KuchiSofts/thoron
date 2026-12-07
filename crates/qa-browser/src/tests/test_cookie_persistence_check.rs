// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser cookie-persistence-check`: sign-ins survive restarts and updates, the offline
//! check's judge (ROADMAP P5.9).

use thoron_common::pyjson::{json, Value};

use crate::cookie_persistence_check as cc;

fn kept() -> Value {
    json!({"cookie": cc::LASTING, "stored": cc::STORED.1})
}

fn with(changes: Value) -> Value {
    let mut seen = kept();
    for (k, v) in changes.as_object().unwrap() {
        seen[k] = v.clone();
    }
    seen
}

#[test]
fn test_after_a_restart() {
    assert_eq!(
        cc::kept_problems("restart", &kept(), cc::LASTING, false),
        Vec::<String>::new()
    );
}

#[test]
fn test_while_the_session_lasts() {
    let both = format!("{}; {}", cc::LASTING, cc::SESSION);
    assert_eq!(
        cc::kept_problems("set", &with(json!({"cookie": both})), &both, true),
        Vec::<String>::new()
    );
    assert_eq!(cc::kept_problems("set", &kept(), cc::LASTING, true).len(), 1);
}

#[test]
fn test_a_lost_sign_in() {
    let found = cc::kept_problems("update", &json!({"cookie": "", "stored": cc::STORED.1}), "", false);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("sign-in would be lost"));
}

#[test]
fn test_lost_storage() {
    assert_eq!(
        cc::kept_problems("update", &with(json!({"stored": null})), cc::LASTING, false).len(),
        1
    );
}

#[test]
fn test_a_session_cookie_that_outlived_its_session() {
    let both = format!("{}; {}", cc::LASTING, cc::SESSION);
    assert_eq!(
        cc::kept_problems("restart", &with(json!({"cookie": both})), &both, false).len(),
        1
    );
}

#[test]
fn test_the_site_is_made_up() {
    assert!(cc::HOST.ends_with(".test"));
    assert!(cc::LASTING.contains("made-up"));
}
