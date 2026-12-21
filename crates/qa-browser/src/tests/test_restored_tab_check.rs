// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser restored-tab-check`: a discarded tab comes back with the same scroll position and
//! form input (ROADMAP Q.13).

use std::path::Path;

use thoron_common::pyjson::{self, json, Value};
use thoron_qa::http;

use super::Temp;
use crate::restored_tab_check as rc;

fn state(y: i64, value: &str, discarded: bool) -> rc::State {
    rc::State {
        y,
        value: Some(value.to_string()),
        checked: rc::CHECKED,
        choice: rc::CHOICE.into(),
        notes: rc::NOTES.into(),
        path: rc::RESTORED_PATH.into(),
        discarded,
        ready: "complete".into(),
    }
}

fn info(state: i64, discard_count: i64, reasons: &[&str]) -> Value {
    let reasons: Vec<Value> = reasons.iter().map(|r| json!(*r)).collect();
    json!({
        "tabUrl": "http://127.0.0.1:1234/restored",
        "state": state,
        "discardCount": discard_count,
        "canDiscard": reasons.is_empty(),
        "cannotDiscardReasons": reasons,
        "visibility": 0,
    })
}

fn discard_info(reasons: &[&str]) -> Value {
    info(5, 1, reasons)
}

fn typed_discard_info(reasons: &[&str]) -> Value {
    info(0, 0, reasons)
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
                "before": typed_discard_info(&[rc::TYPED_REASONS[0]]),
                "after": typed_discard_info(&[rc::TYPED_REASONS[0]])
            }
        })),
        discard_error: None,
    }
}

#[test]
fn test_state_is_read_from_json_text() {
    let parsed = rc::state_of(
        r#"{"y": 2400, "value": "set-by-script", "checked": true, "choice": "third",
            "notes": "line one\nline two", "path": "/restored", "discarded": true, "ready": "complete"}"#,
    )
    .unwrap();
    assert_eq!(parsed, state(2400, "set-by-script", true));
    assert_eq!(parsed.path, "/restored");
    let no_field = rc::state_of(
        r#"{"y": 0, "value": null, "checked": false, "choice": "", "notes": "", "path": "/",
            "discarded": false, "ready": "complete"}"#,
    )
    .unwrap();
    assert_eq!(no_field.value, None);
    assert!(rc::state_of("not json").is_none());
    assert!(rc::state_of(
        r#"{"y": 0, "value": "", "checked": true, "choice": "", "notes": "", "path": "/restored",
            "discarded": 1, "ready": "complete"}"#
    )
    .is_none());
    assert!(rc::state_of(
        r#"{"y": 0, "value": "", "checked": true, "choice": "", "notes": "", "path": "/restored",
            "discarded": "true", "ready": "complete"}"#
    )
    .is_none());
    assert!(rc::state_of(
        r#"{"value": "", "checked": true, "choice": "", "notes": "", "path": "/restored",
            "discarded": true, "ready": "complete"}"#
    )
    .is_none());
}

#[test]
fn test_ready_needs_the_finished_page_and_the_path_when_given() {
    let complete = state(rc::RESTORED_Y, rc::RESTORED_TEXT, false);
    assert!(!rc::ready(&complete, Some(rc::TYPED_PATH)));
    let mut loading = complete.clone();
    loading.ready = "loading".into();
    assert!(!rc::ready(&loading, Some(rc::RESTORED_PATH)));
    assert!(rc::ready(&complete, Some(rc::RESTORED_PATH)));
    let mut other = complete.clone();
    other.path = rc::TYPED_PATH.into();
    assert!(rc::ready(&other, None));
}

fn with_after(restored_after: Value, typed_after: Value) -> rc::Outcome {
    let mut outcome = good_outcome();
    outcome.discard = Some(json!({
        "/restored": {
            "before": discard_info(&[]),
            "after": restored_after
        },
        "/typed": {
            "before": typed_discard_info(&[rc::TYPED_REASONS[0]]),
            "after": typed_after
        }
    }));
    outcome
}

#[test]
fn test_a_good_run_has_no_problems() {
    assert!(rc::problems(&good_outcome()).is_empty());
}

#[test]
fn test_a_restored_tab_with_zero_discards_is_a_problem() {
    let outcome = with_after(info(5, 0, &[]), typed_discard_info(&[rc::TYPED_REASONS[0]]));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards counted 0 discard(s) of the /restored tab, wanted 1"
    );
}

#[test]
fn test_a_restored_tab_with_two_discards_is_a_problem() {
    let outcome = with_after(info(5, 2, &[]), typed_discard_info(&[rc::TYPED_REASONS[0]]));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards counted 2 discard(s) of the /restored tab, wanted 1"
    );
}

#[test]
fn test_a_restored_tab_not_in_state_5_is_a_problem() {
    let outcome = with_after(info(3, 1, &[]), typed_discard_info(&[rc::TYPED_REASONS[0]]));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards shows the /restored tab in state 3 after the discard, wanted 5 (discarded)"
    );
}

#[test]
fn test_a_restored_tab_with_no_discard_info_is_one_problem() {
    let outcome = with_after(Value::Null, typed_discard_info(&[rc::TYPED_REASONS[0]]));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards gave no discard info for the /restored tab, wanted 1"
    );
    let mut outcome = outcome;
    outcome.restored_after = Some(state(rc::RESTORED_Y, rc::RESTORED_TEXT, false));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("not discarded"));
}

#[test]
fn test_a_typed_tab_with_one_discard_is_a_problem() {
    let outcome = with_after(discard_info(&[]), info(0, 1, &[rc::TYPED_REASONS[0]]));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards counted 1 discard(s) of the /typed tab, wanted 0"
    );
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
            "before": typed_discard_info(&[rc::TYPED_REASONS[0]]),
            "after": typed_discard_info(&[rc::TYPED_REASONS[0]])
        }
    }));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("not discarded"));
    assert!(found[0].contains("proactive-discard reasons"));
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
fn test_a_restored_tab_that_lost_its_check_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after.as_mut().unwrap().checked = false;
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("checkbox"));
}

#[test]
fn test_a_restored_tab_that_lost_its_choice_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after.as_mut().unwrap().choice = "first".into();
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("choice"));
}

#[test]
fn test_a_restored_tab_that_lost_a_line_of_its_textarea_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.restored_after.as_mut().unwrap().notes = "line one".into();
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/restored"));
    assert!(found[0].contains("textarea"));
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
fn test_a_typed_tab_is_kept_with_either_form_reason() {
    for reason in rc::TYPED_REASONS {
        let mut outcome = good_outcome();
        outcome.discard = Some(json!({
            "/restored": {
                "before": discard_info(&[]),
                "after": discard_info(&[])
            },
            "/typed": {
                "before": typed_discard_info(&[reason]),
                "after": typed_discard_info(&[reason])
            }
        }));
        assert!(rc::problems(&outcome).is_empty(), "reason {reason}");
    }
}

#[test]
fn test_a_typed_tab_without_a_form_reason_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.discard = Some(json!({
        "/restored": {
            "before": discard_info(&[]),
            "after": discard_info(&[])
        },
        "/typed": {
            "before": typed_discard_info(&["Not in background"]),
            "after": typed_discard_info(&["Not in background"])
        }
    }));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("not seen as typed into"));
    assert!(found[0].contains("Not in background"));
}

#[test]
fn test_a_typed_tab_with_no_discard_info_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.discard = Some(json!({
        "/restored": {
            "before": discard_info(&[]),
            "after": discard_info(&[])
        },
        "/typed": {
            "before": null,
            "after": null
        }
    }));
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/typed"));
    assert!(found[0].contains("not seen as typed into"));
    assert!(found[0].contains("no reasons"));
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

/// A control's name and the change that undoes its set-up.
type Undo = (&'static str, fn(&mut rc::State));

#[test]
fn test_a_tab_whose_other_control_was_not_set_up_is_a_problem() {
    let cases: [Undo; 3] = [
        ("checkbox", |s| s.checked = false),
        ("choice", |s| s.choice = "first".into()),
        ("notes", |s| s.notes = "line one".into()),
    ];
    for (name, break_it) in cases {
        let mut outcome = good_outcome();
        let mut before = state(rc::RESTORED_Y, rc::RESTORED_TEXT, false);
        break_it(&mut before);
        outcome.restored_before = Some(before);
        outcome.restored_after = Some(state(0, "", false));
        let found = rc::problems(&outcome);
        assert_eq!(found.len(), 1, "{name}");
        assert!(found[0].contains("/restored"), "{name}");
        assert!(found[0].contains("not set up"), "{name}");
    }
}

#[test]
fn test_a_discard_page_that_did_not_answer_is_a_problem() {
    let mut outcome = good_outcome();
    outcome.discard = None;
    outcome.discard_error = Some("the page threw: Uncaught Error: not chrome://discards".into());
    let found = rc::problems(&outcome);
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "chrome://discards did not answer: the page threw: Uncaught Error: not chrome://discards"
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
    assert!(text.contains("| Discards |"));
    assert!(text.contains("| /restored | yes | 1 |"));
    assert!(text.contains("| /typed | no | 0 |"));
    assert!(text.contains("Form before"));
    assert!(text.contains("Proactive-discard reasons"));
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
    assert!(rc::PAGE.contains("<input type=\"checkbox\" id=\"agree\">"));
    assert!(rc::PAGE.contains("<select id=\"choice\">"));
    assert!(rc::PAGE.contains("<textarea id=\"notes\"></textarea>"));
    let posted = http::fetch("POST", &site.url("/restored"), Some(b"x"), &[], 5.0).unwrap();
    assert_eq!(posted.status, 501);
    site.shutdown();
}

#[test]
fn test_the_scripts_name_the_paths_and_the_discard_reason() {
    assert!(rc::DISCARD.contains("discardById(id, 1)"));
    assert!(rc::DISCARD.contains(rc::RESTORED_PATH));
    assert!(rc::DISCARD.contains(rc::TYPED_PATH));
    assert!(rc::DISCARD.contains("location.host !== 'discards'"));
    assert!(rc::DISCARD.contains("chrome://discards/discards.mojom-webui.js"));
    assert!(rc::DISCARD.contains("DetailsProvider.getRemote()"));
    assert!(!rc::DISCARD.contains("getOrCreateDetailsProvider"));
    assert!(rc::STATE.contains("wasDiscarded"));
    assert!(rc::STATE.contains("checked"));
    assert!(rc::STATE.contains("choice"));
    assert!(rc::STATE.contains("notes"));
    assert!(rc::STATE.contains("location.pathname"));
}

#[test]
fn test_the_local_state_enables_internal_pages() {
    let tmp = Temp::new("restored-local-state");
    rc::seed_local_state(&tmp.0).unwrap();
    let text = std::fs::read_to_string(tmp.0.join("Local State")).unwrap();
    let state = pyjson::loads(&text).unwrap();
    assert_eq!(state, json!({"internal_only_uis_enabled": true}));
}

#[test]
fn test_browser_args_keep_the_network_on_this_pc() {
    let args = rc::browser_args(
        Path::new("browser"),
        Path::new("profile"),
        "http://127.0.0.1:1234/restored",
    );
    let rule = "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";
    assert_eq!(args.iter().filter(|arg| arg.as_str() == rule).count(), 1);
}
