// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-site-switch-check`, but for the setting tests thoron-qa has already;
//! and the ad test page of `thoron-browser-checks mv2-check` this check loads.

use thoron_common::pyjson::{json, Value};

use crate::site_switch::*;

#[test]
fn test_settings_page_says_what_the_switch_does() {
    let text = "Ads and trackers\nAds and many trackers are blocked before they load\nBlock ads and trackers\n";
    assert!(label_problems(&json!(text)).unwrap().is_empty());
}

#[test]
fn test_upstream_intrusive_ads_wording_is_a_problem() {
    let text = "Intrusive ads\nAds are blocked on sites known to show intrusive or misleading ads\n";
    let found = label_problems(&json!(text)).unwrap();
    assert!(!found.is_empty());
    assert!(found.iter().any(|p| p.contains("Intrusive ads")));
}

const LOG: &str = concat!(
    "[1:2:1109/1.0:VERBOSE1:components\\thoron_adblock\\blocked_count.cc:30] ",
    "Thoron native ad blocking: blocked on this page: 1\n",
    "noise\n",
    "[1:2:1109/1.1:VERBOSE1:blocked_count.cc:30] Thoron native ad blocking: blocked on this page: 10\n",
);

#[test]
fn test_the_highest_page_count_is_read_from_the_log() {
    assert_eq!(blocked_count(LOG), 10);
    assert_eq!(blocked_count("nothing here"), 0);
}

#[test]
fn test_the_badge_count_must_cover_every_blocked_request() {
    let run = json!({"ok": true, "page": {"attempts": 10, "loaded": 0, "errors": 10}});
    assert!(count_problems(&run, 10).unwrap().is_empty());
    assert!(!count_problems(&run, 3).unwrap().is_empty());
    assert!(!count_problems(&run, 0).unwrap().is_empty());
}

#[test]
fn test_requests_answered_with_a_stand_in_count_as_blocked() {
    let run = json!({"ok": true, "page": {"attempts": 10, "loaded": 0, "errors": 2, "stand_ins": 8}});
    assert!(count_problems(&run, 10).unwrap().is_empty());
    assert!(!count_problems(&run, 5).unwrap().is_empty());
}

fn run_result(loaded: i64, errors: i64) -> Value {
    json!({"ok": true, "page": {"attempts": 10, "loaded": loaded, "errors": errors}})
}

#[test]
fn test_blocked_and_allowed_runs() {
    assert!(problems("none", &run_result(0, 10)).unwrap().is_empty());
    assert!(!problems("none", &run_result(10, 0)).unwrap().is_empty());
    for mode in ["site", "everywhere", "restart"] {
        assert!(problems(mode, &run_result(10, 0)).unwrap().is_empty(), "{mode}");
        assert!(!problems(mode, &run_result(0, 10)).unwrap().is_empty(), "{mode}");
    }
}

#[test]
fn test_a_run_without_a_page_result_fails() {
    let found = problems("site", &json!({"ok": false, "error": "timed out"})).unwrap();
    assert_eq!(found, vec!["the run failed: timed out"]);
}

#[test]
fn test_the_browser_logs_the_count_only_when_asked() {
    let args = launch_command(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("p"),
        8080,
        true,
    );
    assert!(args.contains(&"--vmodule=blocked_count=1".to_string()));
    assert!(args.contains(&format!(
        "--host-resolver-rules=MAP {} 127.0.0.1:8080, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        thoron_browser_checks::mv2_check::AD_HOST
    )));
    assert_eq!(args.last().unwrap(), "about:blank");
    let quiet = launch_command(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("p"),
        8080,
        false,
    );
    assert!(!quiet.iter().any(|a| a.starts_with("--enable-logging")));
}

/// What a page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let count = |page: Value| line(count_problems(&json!({"page": page}), 1));
    assert_eq!(
        count(json!({"errors": "a", "stand_ins": "b"})),
        Err("TypeError: '<' not supported between instances of 'int' and 'str'".into())
    );
    assert_eq!(
        count(json!({"errors": 1, "stand_ins": "b"})),
        Err("TypeError: unsupported operand type(s) for +: 'int' and 'str'".into())
    );
    assert_eq!(
        count(json!([1])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        count(json!({"errors": [1], "stand_ins": [2]})),
        Err("TypeError: '<' not supported between instances of 'int' and 'list'".into())
    );
    assert_eq!(
        count(json!({"errors": 2.5})),
        Ok(vec![
            "the page counted 1 blocked requests, but 2.5 ad requests were blocked".to_string()
        ])
    );
    assert_eq!(
        line(count_problems(&json!({"page": {"errors": true}}), 0)),
        Ok(vec![
            "the page counted 0 blocked requests, but 1 ad requests were blocked".to_string()
        ])
    );
    assert_eq!(
        line(count_problems(&json!([1]), 1)),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        problems("none", &json!({"ok": 1, "page": {"loaded": "x", "attempts": 1}})).unwrap(),
        ["x of 1 ad requests loaded with no choice made"]
    );
    assert_eq!(
        line(problems("site", &json!([1]))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        problems("none", &json!({"ok": 1, "page": [1]})).unwrap(),
        ["the run failed: no page result"]
    );
    assert_eq!(
        line(label_problems(&json!(5))),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
}
