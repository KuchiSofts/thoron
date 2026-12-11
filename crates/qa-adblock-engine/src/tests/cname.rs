// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-cname-check`.

use thoron_common::pyjson::json;

use crate::cname::*;

fn seen(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

#[test]
fn test_the_hosts_and_their_names() {
    let metrics = ALIASES
        .iter()
        .find(|(host, _)| *host == format!("metrics.{SITE}"))
        .unwrap();
    assert_eq!(metrics.1, TRACKER);
    assert!(MY_FILTERS.contains(&format!("||{TRACKER}^")));
    assert!(MY_FILTERS.contains(&format!("@@||spared.{SITE}^")));
    assert!(PNG.starts_with(b"\x89PNG"));
}

#[test]
fn test_the_page_s_script() {
    let script = load_images(&json!({"a": "http://x.test/a.png"}));
    assert!(script.contains(r#"{"a": "http://x.test/a.png"}"#));
    assert!(script.contains("'blocked'"));
}

#[test]
fn test_hidden() {
    let log = seen(&["metrics.example.com/p1.png"]);
    assert!(hidden_problems(&json!({"metrics": "blocked"}), &log)
        .unwrap()
        .is_empty());
    assert!(!hidden_problems(&json!({"metrics": "loaded"}), &log).unwrap().is_empty());
    assert!(!hidden_problems(&json!({"metrics": "blocked"}), &[]).unwrap().is_empty());
}

#[test]
fn test_learned() {
    assert!(
        learned_problems(&json!({"again": "blocked"}), &seen(&["metrics.example.com/p1.png"]))
            .unwrap()
            .is_empty()
    );
    assert!(
        !learned_problems(&json!({"again": "blocked"}), &seen(&["metrics.example.com/p2.png"]))
            .unwrap()
            .is_empty()
    );
    assert!(!learned_problems(&json!({"again": "loaded"}), &[]).unwrap().is_empty());
}

#[test]
fn test_kept() {
    assert!(
        kept_problems(&json!({"static": "loaded", "img": "loaded", "spared": "loaded"}))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        kept_problems(&json!({"static": "loaded", "img": "blocked"}))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn test_cost() {
    assert_eq!(middle(&[3.0, 1.0, 2.0]), 2.0);
    assert_eq!(middle(&[1.0, 2.0, 3.0, 4.0]), 2.5);
    assert!(cost_problems(&json!({"named": [5.0, 6.0], "plain": [4.0, 5.0]}))
        .unwrap()
        .is_empty());
    assert!(!cost_problems(&json!({"named": [40.0, 50.0], "plain": [4.0, 5.0]}))
        .unwrap()
        .is_empty());
    assert!(!cost_problems(&json!({"named": [], "plain": [4.0]})).unwrap().is_empty());
    assert!(timed_images("static.example.com", "plain.example.com", 3).contains("plain.example.com"));
}

#[test]
fn test_off() {
    assert!(
        off_problems(&json!({"metrics": "loaded"}), &json!({"metrics": "blocked"}))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        off_problems(&json!({"metrics": "blocked"}), &json!({"metrics": "loaded"}))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn the_cost_is_written_as_python_writes_it() {
    let found = cost_problems(&json!({"named": [40.25, 50.0], "plain": [4.0, 5]})).unwrap();
    assert_eq!(
        found,
        vec!["cost: an answer with a canonical name took 45.1 ms, one without 4.5 ms"]
    );
}

/// What the page's own script never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_an_answer_of_another_shape_ends_as_python_ended() {
    use crate::cname::{cost_problems, hidden_problems};
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    assert_eq!(
        line(hidden_problems(&json!(["x"]), &[])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(cost_problems(&json!({"named": ["a"], "plain": [1]}))),
        Err("TypeError: unsupported operand type(s) for -: 'str' and 'int'".into())
    );
    assert_eq!(
        line(cost_problems(&json!({"named": [5], "plain": ["x"]}))),
        Err("TypeError: unsupported operand type(s) for -: 'int' and 'str'".into())
    );
    assert_eq!(
        line(cost_problems(&json!({"named": ["a", "b"], "plain": [1]}))),
        Err("TypeError: unsupported operand type(s) for /: 'str' and 'int'".into())
    );
    assert_eq!(
        line(cost_problems(&json!({"named": 5, "plain": [1]}))),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        cost_problems(&json!({"named": [50], "plain": [1]})).unwrap(),
        ["cost: an answer with a canonical name took 50.0 ms, one without 1.0 ms"]
    );
}
