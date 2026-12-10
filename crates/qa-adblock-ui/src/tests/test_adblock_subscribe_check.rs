// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-subscribe-check`: native ad blocking, subscribe links: the offline check
//! (ROADMAP P5.53).

use thoron_common::pyjson::json;

use crate::adblock_subscribe_check as sc;

#[test]
fn test_the_links() {
    let html = sc::page_html(8123);
    assert!(html.contains(
        "href=\"abp:subscribe?location=http%3A%2F%2F127.0.0.1%3A8123%2Flists%2Fcheck.txt&title=Check%20list\""
    ));
    assert!(html.contains("href=\"https://subscribe.adblockplus.org/?location="));
}

#[test]
fn test_the_question() {
    let url = sc::list_url(8123, "check");
    let seen = json!({"shown": true, "title": "Add the filter list \"Check list\"?", "url": url});
    assert_eq!(
        sc::ask_problems("abp", &seen, "Check list", &url).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_what_differs_is_named() {
    assert_eq!(
        sc::ask_problems("abp", &json!({"shown": false}), "Check list", "x")
            .unwrap()
            .len(),
        1
    );
    let seen = json!({"shown": true, "title": "Add this filter list?", "url": "y"});
    assert_eq!(sc::ask_problems("abp", &seen, "Check list", "x").unwrap().len(), 2);
    assert_eq!(
        sc::ask_problems("abp", &seen, "Check list", "x").unwrap(),
        [
            "abp: the page asks 'Add this filter list?'",
            "abp: the page names 'y', not 'x'"
        ]
    );
}

/// An answer a page never gives ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_an_answer_of_another_shape_ends_as_python_ended() {
    assert_eq!(
        sc::ask_problems("s", &json!("x"), "T", "u").map_err(|e| e.line()),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
}
