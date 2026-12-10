// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-settings-check`: the settings page of native ad blocking (ROADMAP P5.30).

use std::collections::HashSet;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};

use crate::adblock_settings_check as sc;

#[test]
fn test_the_served_easylist_gains_the_probe_rule_and_keeps_its_rules() {
    let served = sc::served_lists(
        &[
            ("easylist".into(), "||ads.example^\n".into()),
            ("easyprivacy".into(), "||track.example^\n".into()),
        ]
        .into_iter()
        .collect(),
    );
    assert_eq!(
        served.get("easylist").map(String::as_str),
        Some("||ads.example^\n||easy-host.test^\n")
    );
    assert_eq!(
        served.get("easyprivacy").map(String::as_str),
        Some("||track.example^\n")
    );
}

#[test]
fn test_the_extra_list_has_a_title_a_rule_and_a_rule_that_asks_for_trust() {
    let text = sc::EXTRA_LIST;
    assert!(text.contains("! Title: Extra test list\n"));
    assert!(text.contains("||list-host.test^\n"));
    assert!(text.contains("##+js(trusted-set-cookie,"));
}

#[test]
fn test_the_page_asks_every_probe_host() {
    let page = sc::page_html(8123);
    for (_, host) in sc::HOSTS {
        assert!(page.contains(host), "{host}");
    }
    assert!(page.contains(":8123/probe.js"));
    assert!(page.contains(r#"for (const host of ["easy-host.test", "list-host.test", "mine-host.test"]) {"#));
}

#[test]
fn test_blocked_reads_the_pages_results() {
    let results = json!({"easy-host.test": "blocked", "list-host.test": "loaded"});
    assert_eq!(
        sc::blocked(&results).unwrap(),
        json!({"easy": true, "list": false, "mine": null})
    );
}

#[test]
fn test_a_step_that_matches_has_no_problems() {
    let got = json!({"blocked": {"easy": true, "list": false, "mine": true},
                     "message": "Your filters were saved and are in use.", "bad": false, "rows": 8, "custom": 0,
                     "cookie": ""});
    let want = json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "saved", "bad": false,
                      "rows": 8});
    assert_eq!(
        sc::step_problems("my filters", &want, &got).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_each_difference_is_named() {
    let got = json!({"blocked": {"easy": false, "list": null, "mine": true}, "message": "Working...", "bad": true,
                     "rows": 9, "custom": 1, "cookie": "thoron_trusted=yes", "checked": {"easylist": true},
                     "not_applied": false});
    let want = json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "saved", "bad": false,
                      "rows": 8, "custom": 0, "no_cookie": "thoron_trusted", "checked": {"easylist": false},
                      "not_applied": true});
    let problems = sc::step_problems("s", &want, &got).unwrap();
    let text = problems.join("\n");
    for word in [
        "easy",
        "list",
        "message",
        "error",
        "rows",
        "added",
        "cookie",
        "easylist",
        "not in use",
    ] {
        assert!(text.contains(word), "{word}");
    }
    assert!(!text.contains("mine"));
    assert!(problems.iter().all(|p| p.starts_with("s: ")));
    assert_eq!(
        problems,
        [
            "s: easy-host.test is not blocked, expected blocked",
            "s: the test page has no answer for list-host.test",
            "s: message is 'Working...', expected one with 'saved'",
            "s: the page shows an error",
            "s: rows: 9 lists are shown, expected 8",
            "s: added lists shown: 1, expected 0",
            "s: a cookie was set by a rule that needs trust: 'thoron_trusted=yes'",
            "s: easylist is shown on, expected off",
            "s: the notice that the settings are not in use is missing",
        ]
    );
}

#[test]
fn test_an_undecided_probe_is_a_problem_not_a_pass() {
    let got = json!({"blocked": {"easy": null}, "message": "", "bad": false, "rows": 8});
    assert_eq!(
        sc::step_problems("s", &json!({"blocked": {"easy": false}}), &got)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_an_interrupted_state_names_the_settings_as_being_read() {
    let state = json!({"version": "1", "engine": true, "settings": "abc123", "result": "x", "lists": {}});
    let faked = sc::interrupted(&state).unwrap();
    assert_eq!(faked["building"], json!("abc123"));
    assert_ne!(faked["settings"], json!("abc123"));
    assert_eq!(state["settings"], json!("abc123")); // the original is left alone
    assert_eq!(faked["engine"], json!(true));
}

#[test]
fn test_a_state_of_another_version_keeps_everything_but_its_version() {
    let state = json!({"version": "158.0.1.2", "engine": true, "settings": "abc", "lists": {"easylist": {}}});
    let other = sc::other_version(&state).unwrap();
    assert_ne!(other["version"], state["version"]);
    let without = |v: &Value| -> Map {
        v.as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| *k != "version")
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    assert_eq!(without(&other), without(&state));
}

#[test]
fn test_the_steps_cover_what_a_person_can_do() {
    let names: Vec<&str> = sc::steps().iter().map(|s| s.name).collect();
    for name in [
        "default",
        "my filters",
        "refused rule",
        "add a list",
        "refused list",
        "not https",
        "list off",
        "after a restart",
        "list on",
        "after an update",
        "remove the list",
        "no filters",
        "after an interruption",
        "change after it",
    ] {
        assert!(names.contains(&name), "{name}");
    }
    assert_eq!(names.len(), names.iter().collect::<HashSet<_>>().len());
}

#[test]
fn the_browser_is_started_as_the_python_check_starts_it() {
    let args = sc::launch_command(Path::new("b.exe"), Path::new("p"), 8123);
    assert_eq!(args[0], "b.exe");
    assert!(
        args.contains(&"--host-resolver-rules=MAP *.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_string())
    );
    assert!(args.contains(&"--thoron-adblock-lists-url-for-testing=http://127.0.0.1:8123/lists/".to_string()));
    assert_eq!(args.last().unwrap(), "about:blank");
}

/// What a page never shows, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_page_of_another_shape_ends_as_python_ended() {
    let line = |want: Value, got: Value| sc::step_problems("s", &want, &got).map_err(|e| e.line());
    let not_iterable = || Err("TypeError: argument of type 'int' is not iterable".to_string());
    assert_eq!(line(json!({"message": "saved"}), json!({"message": 5})), not_iterable());
    assert_eq!(line(json!({"title": "T"}), json!({"titles": 5})), not_iterable());
    assert_eq!(
        line(json!({"checked": {"easylist": true}}), json!({"checked": [1]})),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    // `in` on a text is Python's substring test
    assert_eq!(line(json!({"title": "T"}), json!({"titles": "xTx"})), Ok(vec![]));
}

/// A state file or page answer of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_state_or_answer_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Value>| r.map_err(|e| e.line());
    let no = |t: &str| Err(format!("AttributeError: '{t}' object has no attribute 'get'"));
    assert_eq!(line(sc::interrupted(&json!([]))), no("list"));
    assert_eq!(line(sc::interrupted(&json!(5))), no("int"));
    assert_eq!(
        line(sc::other_version(&json!([]))),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        line(sc::other_version(&json!("x"))),
        Err("TypeError: 'str' object does not support item assignment".into())
    );
    assert_eq!(line(sc::blocked(&json!([1]))), no("list"));
    assert_eq!(
        line(sc::blocked(&json!({"easy-host.test": ["blocked"]}))),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(
        line(sc::blocked(&json!({"easy-host.test": 5}))),
        Ok(json!({"easy": null, "list": null, "mine": null}))
    );
}
