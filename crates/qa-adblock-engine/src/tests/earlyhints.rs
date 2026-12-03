// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_earlyhints_check.py.

use serde_json::{json, Value};

use crate::earlyhints::*;

const LISTS: &str = "! thoron-list: easylist
||xxxads.example^
||ads.example/path^
||track.example^$image
||ads.example^
||second.example^
! thoron-list: ublock-filters
||other.example^
";

fn asked(ad: bool, plain: bool, page: bool) -> Value {
    json!({"ads.example": ad, PLAIN_HOST: plain, "page": page})
}

#[test]
fn test_the_first_plain_host_rule_of_easylist_is_the_ad_host() {
    assert_eq!(ad_host(LISTS).as_deref(), Some("ads.example"));
    assert_eq!(ad_host("! thoron-list: easylist\n||x.example^$script\n"), None);
}

#[test]
fn test_the_hint_names_both_preloads() {
    let hint = early_hints(
        &format!("http://ads.example{AD_PATH}"),
        &format!("http://{PLAIN_HOST}{PLAIN_PATH}"),
    );
    let text = String::from_utf8(hint).unwrap();
    assert!(text.starts_with("HTTP/1.1 103 Early Hints\r\n"));
    assert!(text.contains("Link: <http://ads.example/early.js>; rel=preload; as=script\r\n"));
    assert!(text.contains(&format!(
        "Link: <http://{PLAIN_HOST}/early.css>; rel=preload; as=style\r\n"
    )));
    assert!(text.ends_with("\r\n\r\n"));
}

#[test]
fn test_with_blocking_on_only_the_ad_preload_is_not_made() {
    assert!(problems(true, &asked(false, true, true), "ads.example").is_empty());
    assert_eq!(
        problems(true, &asked(true, true, true), "ads.example"),
        vec!["the preload from the ad host was made"]
    );
    assert_eq!(
        problems(true, &asked(false, false, true), "ads.example"),
        vec!["the plain preload was not made"]
    );
}

#[test]
fn test_with_blocking_off_both_are_made() {
    assert!(problems(false, &asked(true, true, true), "ads.example").is_empty());
    assert_eq!(
        problems(false, &asked(false, true, true), "ads.example"),
        vec!["the preload from the ad host was not made, though blocking is off"]
    );
}

#[test]
fn test_the_page_must_have_loaded() {
    assert_eq!(
        problems(true, &asked(false, true, false), "ads.example"),
        vec!["the page itself did not load"]
    );
}
