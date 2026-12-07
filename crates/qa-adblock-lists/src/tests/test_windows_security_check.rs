// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists windows-security-check`: Windows Security prompts brought to the front: the
//! offline check (ROADMAP P5.74).

use super::{golden, repr};
use crate::windows_security_check as wc;

fn order(places: &[(&str, i64)]) -> Vec<(String, i64)> {
    places.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

// StepTests

#[test]
fn test_brought_to_the_front() {
    assert!(wc::zorder_problems(&order(&[("prompt", 3), ("browser", 7), ("other", 8)])).is_empty());
}

#[test]
fn test_left_behind() {
    let found = wc::zorder_problems(&order(&[("prompt", 8), ("browser", 7), ("other", 9)]));
    assert_eq!(found.len(), 1);
    assert!(found[0].starts_with("front:"));
}

#[test]
fn test_an_ordinary_window_is_not_raised() {
    let found = wc::zorder_problems(&order(&[("prompt", 3), ("browser", 7), ("other", 2)]));
    assert_eq!(found.len(), 1);
    assert!(found[0].starts_with("others:"));
}

#[test]
fn test_windows_not_found() {
    assert!(wc::zorder_problems(&order(&[("browser", 1)]))[0].contains("not found"));
}

#[test]
fn test_the_window_kind_windows_uses() {
    assert_eq!(wc::PROMPT_CLASS, "Credential Dialog Xaml Host");
}

#[test]
fn test_the_texts_are_the_python_checks() {
    let places = order(&[("prompt", 8), ("browser", 7), ("other", 2)]);
    assert_eq!(repr(&wc::zorder_problems(&places)), golden::WINSEC);
    assert_eq!(wc::repr_order(&places), "{'prompt': 8, 'browser': 7, 'other': 2}");
}
