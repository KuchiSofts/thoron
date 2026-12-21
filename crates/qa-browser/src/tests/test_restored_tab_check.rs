// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser restored-tab-check`: a discarded tab comes back with the same scroll position and
//! form input (ROADMAP Q.13).

use thoron_common::pyjson::{json, Value};
use thoron_qa::http;

use crate::restored_tab_check as rc;

fn state(y: i64, value: &str, discarded: bool) -> rc::State {
    rc::State {
        y,
        value: Some(value.to_string()),
        discarded,
        ready: "complete".into(),
    }
}

fn discard_info(reasons: &[&str]) -> Value {
    let reasons: Vec<Value> = reasons.iter().map(|r| json!(*r)).collect();
    json!({
        "tabUrl": "http://127.0.0.1:1234/restored",
        "state": 5,
        "discardCount": 1,
        "canDiscard": reasons.is_empty(),
        "cannotDiscardReasons": reasons,
        "visibility": 0,
    })
}

fn good_outcome() -> rc::Outcome {
    rc::Outcome {
        restored_before: Some(state(rc::RESTORED_Y, rc::RESTORED_TEXT, false)),
        restored_after: Some(state(rc::RESTORED_Y, rc::RESTORED_TEXT, true)),
        typed_before: Some(state(rc::TYPED_Y, rc::TYPED_TEXT, false)),
        typed_after: Some(state(rc::TYPED_Y, rc::TYPED_TEXT, false)),
        discard: Some(json!({
            "/restored": {
                "before": discard_info(&[]),
                "after": discard_info(&[])
            },
            "/typed": {
                "before": discard_info(&["Form interactions"]),
                "after": discard_info(&["Form interactions"])
            }
        })),
    }
}

#[test]
fn test_state_is_read_from_json_text() {
    let parsed =
        rc::state_of(r#"{"y": 2400, "value": "set-by-script", "discarded": true, "ready": "complete"}"#).unwrap();
    assert_eq!(parsed, state(2400, "set-by-script", true));
    let no_field = rc::state_of(r#"{"y": 0, "value": null, "discarded": false, "ready": "complete"}"#).unwrap();
    assert_eq!(no_field.value, None);
    assert!(rc::state_of("not json").is_none());
    assert!(rc::state_of(r#"{"y": 0, "value": "", "discarded": 1, "ready": "complete"}"#).is_none());
    assert!(rc::state_of(r#"{"y": 0, "value": "", "discarded": "true", "ready": "complete"}"#).is_none());
    assert!(rc::state_of(r#"{"value": "", "discarded": true, "ready": "complete"}"#).is_none());
}

#[test]
fn test_a_good_run_has_no_problems() {
    assert!(rc::problems(&good_outcome()).is_empty());
}

#[test]
fn test_a_restored_tab_that_was_not_discarded_names_its_reasons() {
    let mut outcome = good_outcome();
    outcome.restored_after = Some(state(rc::RESTORED_Y, rc::RESTORED_TEXT, false));
    outcome.discard = Some(json!({
        "/restored": {
            "before": discard_info(&["Form interactions"]),
            "after": discard_info(&["Form interactions"])
        },
        "/typed": {
            "before": discard_info(&["Form interactions"]),
            "after": discard_info(&["Form interactions"])
        }
    }));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("not discarded"));
    assert!(found[0].contains("Form interactions"));
}

#[test]
fn test_a_restored_tab_that_lost_its_scroll_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after = Some(state(0, rc::RESTORED_TEXT, true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("scroll"));
}

#[test]
fn test_a_restored_tab_that_lost_its_value_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after = Some(state(rc::RESTORED_Y, "", true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("field value"));
}

#[test]
fn test_a_typed_tab_that_was_discarded_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.typed_after = Some(state(rc::TYPED_Y, rc::TYPED_TEXT, true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("discarded"));
}

#[test]
fn test_a_typed_tab_that_lost_its_value_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.typed_after = Some(state(rc::TYPED_Y, "", false));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("field value"));
}

#[test]
fn test_a_typed_tab_whose_scroll_changed_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.typed_after = Some(state(0, rc::TYPED_TEXT, false));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("scroll"));
}

#[test]
fn test_a_restored_tab_whose_field_was_not_set_up_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_before = Some(state(rc::RESTORED_Y, "", false));
    outcome.restored_after = Some(state(0, "", true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("not set up"));
}

#[test]
fn test_a_restored_tab_whose_scroll_was_not_set_up_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_before = Some(state(0, rc::RESTORED_TEXT, false));
    outcome.restored_after = Some(state(0, "", false));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("not set up"));
}

#[test]
fn test_a_typed_tab_whose_field_was_not_set_up_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.typed_before = Some(state(rc::TYPED_Y, "", false));
    outcome.typed_after = Some(state(0, "", true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("not set up"));
}

#[test]
fn test_a_typed_tab_whose_scroll_was_not_set_up_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.typed_before = Some(state(0, rc::TYPED_TEXT, false));
    outcome.typed_after = Some(state(0, "", true));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("not set up"));
}

#[test]
fn test_a_discard_page_that_did_not_answer_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.discard = None;
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards did not answer: the tabs were not asked to be discarded"
    );
}

#[test]
fn test_a_state_that_could_not_be_read_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after = None;
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("after"));
    let mut outcome = good_outcome();
    outcome.typed_before = None;
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("before"));
}

#[test]
fn test_one_pixel_of_scroll_is_allowed_and_two_are_not() {
    let mut outcome = good_outcome();
    outcome.restored_after.as_mut().unwrap().y = rc::RESTORED_Y + 1;
    assert!(rc::problems(&outcome).is_empty());
    outcome.restored_after.as_mut().unwrap().y = rc::RESTORED_Y + 2;
    assert_eq!(rc::problems(&outcome).len(), 1);
}

#[test]
fn test_report_ends_with_the_verdict() {
    assert!(rc::report(&good_outcome()).ends_with("RESTORED TAB CHECK: PASSED"));
    let mut outcome = good_outcome();
    outcome.restored_after.as_mut().unwrap().y = 0;
    outcome.typed_after.as_mut().unwrap().value = Some(String::new());
    assert_eq!(rc::problems(&outcome).len(), 2);
    let text = rc::report(&outcome);
    assert!(text.ends_with("RESTORED TAB CHECK: FAILED (2 problem(s))"));
    assert!(text.contains("| /restored |"));
    assert!(text.contains("| /typed |"));
}

#[test]
fn test_the_site_serves_the_page_for_any_get() {
    let mut site = rc::Site::new().unwrap();
    let reply = http::fetch("GET", &site.url("/restored"), None, &[], 5.0).unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("Content-Type"), Some("text/html"));
    assert_eq!(reply.body, rc::PAGE.as_bytes());
    assert_eq!(http::get(&site.url("/anything?x=1"), 5.0).unwrap(), rc::PAGE.as_bytes());
    assert!(rc::PAGE.contains("<input id=\"note\" name=\"note\">"));
    let posted = http::fetch("POST", &site.url("/restored"), Some(b"x"), &[], 5.0).unwrap();
    assert_eq!(posted.status, 501);
    site.shutdown();
}

#[test]
fn test_the_scripts_name_the_paths_and_the_discard_reason() {
    assert!(rc::DISCARD.contains("discardById(id, 1)"));
    assert!(rc::DISCARD.contains(rc::RESTORED_PATH));
    assert!(rc::DISCARD.contains(rc::TYPED_PATH));
    assert!(rc::STATE.contains("wasDiscarded"));
}
