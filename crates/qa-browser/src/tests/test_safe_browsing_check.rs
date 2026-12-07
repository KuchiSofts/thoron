// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser safe-browsing-check`: phishing and malware test pages are blocked, and by what, the
//! online check's decisions (ROADMAP S.14).

use std::collections::BTreeMap;

use thoron_common::pyjson::{json, Value};

use crate::safe_browsing_check::{self as sb, Visit};

/// What a tab showed in the measurement of 2026-11-16 (Thoron build 158.0.8127.3010).
fn warning() -> Value {
    json!({"title": "Security error", "address": "chrome-error://chromewebdata/", "ready": "complete",
           "kind": "SAFEBROWSING", "error": "net::ERR_BLOCKED_BY_CLIENT"})
}

fn opened() -> Value {
    json!({"title": "", "address": format!("{}phishing.html", sb::TEST_SITE), "ready": "complete", "kind": "",
           "error": ""})
}

fn adblock_page() -> Value {
    json!({"title": "Thoron blocked this page", "address": "chrome-error://chromewebdata/", "ready": "complete",
           "kind": "", "error": "net::ERR_BLOCKED_BY_CLIENT"})
}

fn no_network() -> Value {
    json!({"title": "testsafebrowsing.appspot.com", "address": "chrome-error://chromewebdata/",
           "ready": "complete", "kind": "", "error": "net::ERR_NAME_NOT_RESOLVED"})
}

fn with(mut seen: Value, changes: Value) -> Value {
    for (k, v) in changes.as_object().unwrap() {
        seen[k] = v.clone();
    }
    seen
}

fn result(name: &str, by: &str, counted: bool) -> Visit {
    Visit {
        name: name.into(),
        address: format!("{}{name}.html", sb::TEST_SITE),
        counted,
        by: by.into(),
        after: None,
        detail: String::new(),
    }
}

#[test]
fn test_safe_browsing_s_warning() {
    assert_eq!(sb::blocked_by(&warning()).unwrap(), sb::SAFE_BROWSING);
    // a page that sends on to a listed page: the warning comes without an error of the first address
    assert_eq!(
        sb::blocked_by(&with(warning(), json!({"error": ""}))).unwrap(),
        sb::SAFE_BROWSING
    );
}

#[test]
fn test_thoron_adblock_s_page() {
    assert_eq!(sb::blocked_by(&adblock_page()).unwrap(), sb::ADBLOCK);
}

#[test]
fn test_a_page_that_opened() {
    assert_eq!(sb::blocked_by(&opened()).unwrap(), sb::OPEN);
}

#[test]
fn test_a_page_that_did_not_load_is_not_called_blocked() {
    assert_eq!(sb::blocked_by(&no_network()).unwrap(), sb::UNREACHABLE);
    assert_eq!(
        sb::blocked_by(&json!({"address": "chrome-error://chromewebdata/"})).unwrap(),
        sb::UNREACHABLE
    );
    // another security page of the browser (a bad certificate) is not Safe Browsing's
    let certificate = with(warning(), json!({"kind": "SSL", "error": "net::ERR_CERT_DATE_INVALID"}));
    assert_eq!(sb::blocked_by(&certificate).unwrap(), sb::UNREACHABLE);
}

#[test]
fn test_only_the_two_warnings_count_as_blocked() {
    assert!(sb::is_blocked(sb::SAFE_BROWSING));
    assert!(sb::is_blocked(sb::ADBLOCK));
    assert!(!sb::is_blocked(sb::OPEN));
    assert!(!sb::is_blocked(sb::UNREACHABLE));
}

#[test]
fn test_passes_when_phishing_and_malware_are_blocked_by_either() {
    let found = [
        result("phishing", sb::SAFE_BROWSING, true),
        result("malware", sb::ADBLOCK, true),
        result("unwanted", sb::OPEN, false),
    ];
    assert_eq!(sb::problems(&found), Vec::<String>::new());
}

#[test]
fn test_an_open_counted_page_fails() {
    let found = [
        result("phishing", sb::SAFE_BROWSING, true),
        result("malware", sb::OPEN, true),
    ];
    assert_eq!(sb::problems(&found), ["malware: not blocked"]);
}

#[test]
fn test_a_page_that_did_not_load_fails_and_says_why() {
    let found = [
        Visit {
            detail: "net::ERR_NAME_NOT_RESOLVED".into(),
            ..result("phishing", sb::UNREACHABLE, true)
        },
        result("malware", sb::SAFE_BROWSING, true),
    ];
    assert_eq!(sb::problems(&found).len(), 1);
    assert!(sb::problems(&found)[0].contains("net::ERR_NAME_NOT_RESOLVED"));
    assert!(sb::problems(&found)[0].contains("online"));
}

#[test]
fn test_nothing_counted_is_not_a_pass() {
    assert!(!sb::problems(&[]).is_empty());
    assert!(!sb::problems(&[result("unwanted", sb::SAFE_BROWSING, false)]).is_empty());
}

#[test]
fn test_names_the_page_who_stopped_it_and_when() {
    let text = sb::line(&Visit {
        after: Some(219),
        ..result("phishing", sb::SAFE_BROWSING, true)
    });
    assert!(text.starts_with("BLOCKED"));
    assert!(text.contains("phishing: safe-browsing, 219 s after the start"));
    assert!(text.contains(&format!("{}phishing.html", sb::TEST_SITE)));
    assert!(!text.contains("not counted"));
}

#[test]
fn test_open_unknown_and_not_counted() {
    assert!(sb::line(&result("malware", sb::OPEN, true)).starts_with("OPEN"));
    let text = sb::line(&Visit {
        detail: "net::ERR_FAILED".into(),
        ..result("x", sb::UNREACHABLE, false)
    });
    assert!(text.starts_with("UNKNOWN"));
    assert!(text.contains("(net::ERR_FAILED)"));
    assert!(text.contains("[not counted]"));
}

fn base() -> BTreeMap<String, String> {
    [
        ("PATH", "x"),
        ("Google_Api_Key", "from the shell"),
        ("GOOGLE_DEFAULT_CLIENT_ID", "id"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

#[test]
fn test_the_build_s_own_keys_are_measured_unless_asked() {
    let env = sb::child_environment(&base(), false);
    assert_eq!(env, [("PATH".to_string(), "x".to_string())].into_iter().collect());
}

#[test]
fn test_the_placeholder_takes_the_place_of_every_key() {
    let original = base();
    let env = sb::child_environment(&original, true);
    let values: std::collections::BTreeSet<&str> = sb::KEY_VARIABLES.iter().map(|n| env[*n].as_str()).collect();
    assert_eq!(values, [sb::PLACEHOLDER].into_iter().collect());
    assert_eq!(env["PATH"], "x");
    assert!(!env.contains_key("Google_Api_Key"));
    assert_eq!(original["Google_Api_Key"], "from the shell"); // the caller's own is untouched
}

#[test]
fn test_a_saved_file_was_not_stopped() {
    assert_eq!(
        sb::download_outcome(true, Some(&json!({"state": 2, "danger": 0})))
            .unwrap()
            .0,
        sb::OPEN
    );
}

#[test]
fn test_a_verdict_of_download_protection() {
    let outcome = |listed: Value| sb::download_outcome(false, Some(&listed)).unwrap();
    assert_eq!(
        outcome(json!({"state": 4, "danger": 6})),
        (sb::SAFE_BROWSING.to_string(), "dangerous host".to_string())
    );
    assert_eq!(
        outcome(json!({"state": 4, "danger": 5})),
        (sb::SAFE_BROWSING.to_string(), "uncommon file".to_string())
    );
    assert_eq!(
        outcome(json!({"state": 4, "danger": 7})),
        (sb::SAFE_BROWSING.to_string(), "unwanted app".to_string())
    );
}

#[test]
fn test_the_file_type_question_is_not_safe_browsing() {
    let (by, detail) = sb::download_outcome(false, Some(&json!({"state": 4, "danger": sb::DANGER_FILE_TYPE}))).unwrap();
    assert_eq!(by, sb::OPEN);
    assert!(detail.contains("file type"));
}

#[test]
fn test_no_download_teaches_nothing() {
    assert_eq!(sb::download_outcome(false, None).unwrap().0, sb::UNREACHABLE);
    assert_eq!(
        sb::download_outcome(false, Some(&json!({"state": 5, "danger": 0})))
            .unwrap()
            .0,
        sb::UNREACHABLE
    );
}

#[test]
fn test_phishing_and_malware_count_and_nothing_else() {
    let counted: Vec<&str> = sb::PAGES.iter().filter(|(_, _, c)| *c).map(|(n, _, _)| *n).collect();
    assert_eq!(counted, ["phishing", "malware"]);
    assert!(sb::PAGES[0].2); // the page that is opened until a list arrived is a counted one
}

#[test]
fn test_every_address_is_on_google_s_test_site() {
    let addresses: Vec<&str> = sb::PAGES
        .iter()
        .map(|(_, a, _)| *a)
        .chain(sb::DOWNLOADS.iter().map(|(_, a)| *a))
        .collect();
    assert!(addresses
        .iter()
        .all(|a| a.starts_with("https://testsafebrowsing.appspot.com/s/")));
    let unique: std::collections::BTreeSet<&&str> = addresses.iter().collect();
    assert_eq!(unique.len(), addresses.len());
}

#[test]
fn test_it_says_that_it_is_online() {
    assert!(sb::DOC.contains("ONLINE"));
}

/// What the tab and chrome://downloads never give, read as Python 3.12 read it (its words recorded).
#[test]
fn test_an_answer_of_another_shape_fails_as_python_failed() {
    let line = |e: thoron_qa::error::Error| e.line();
    assert_eq!(
        line(sb::blocked_by(&json!([1])).unwrap_err()),
        "AttributeError: 'list' object has no attribute 'get'"
    );
    assert_eq!(
        line(sb::blocked_by(&json!("x")).unwrap_err()),
        "AttributeError: 'str' object has no attribute 'get'"
    );
    assert_eq!(
        line(sb::download_outcome(false, Some(&json!({"danger": [1]}))).unwrap_err()),
        "TypeError: unhashable type: 'list'"
    );
    assert_eq!(
        line(sb::download_outcome(false, Some(&json!({"danger": {"a": 1}}))).unwrap_err()),
        "TypeError: unhashable type: 'dict'"
    );
    // `in` and `==` as Python's: 3.0 is the verdict 3, true is the number 1 (the file type's own danger)
    assert_eq!(
        sb::download_outcome(false, Some(&json!({"danger": 3.0}))).unwrap(),
        (sb::SAFE_BROWSING.to_string(), "dangerous content".to_string())
    );
    assert_eq!(
        sb::download_outcome(false, Some(&json!({"danger": true}))).unwrap(),
        (sb::OPEN.to_string(), "kept back for its file type only".to_string())
    );
}
