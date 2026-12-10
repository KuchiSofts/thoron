// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-trust-check`: native ad blocking, trust for My filters: the offline
//! check (ROADMAP P5.48).

use thoron_common::pyjson::json;

use super::{golden, repr};
use crate::adblock_trust_check as tc;

// StepTests

#[test]
fn test_each_step_as_wanted() {
    assert!(
        tc::step_problems("off", false, &json!({"plain": "yes", "trusted": null}))
            .unwrap()
            .is_empty()
    );
    assert!(
        tc::step_problems("on", true, &json!({"plain": "yes", "trusted": "yes"}))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_what_differs_is_named() {
    assert_eq!(
        tc::step_problems("off", false, &json!({"plain": null, "trusted": "yes"}))
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        tc::step_problems("on", true, &json!({"plain": "yes", "trusted": null}))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_the_filters() {
    assert!(tc::MY_FILTERS.contains(&format!(
        "{}##+js(trusted-set-local-storage-item, thoron-trusted, yes)",
        tc::PAGE_HOST
    )));
    assert!(tc::MY_FILTERS.contains(&format!(
        "{}##+js(set-local-storage-item, thoron-plain, yes)",
        tc::PAGE_HOST
    )));
}

#[test]
fn test_the_texts_are_the_python_checks() {
    assert_eq!(
        repr(&tc::step_problems("off", false, &json!({"plain": null, "trusted": "yes"})).unwrap()),
        golden::TRUST_STEP
    );
}
