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
    assert_eq!(sc::ask_problems("abp", &seen, "Check list", &url), Vec::<String>::new());
}

#[test]
fn test_what_differs_is_named() {
    assert_eq!(
        sc::ask_problems("abp", &json!({"shown": false}), "Check list", "x").len(),
        1
    );
    let seen = json!({"shown": true, "title": "Add this filter list?", "url": "y"});
    assert_eq!(sc::ask_problems("abp", &seen, "Check list", "x").len(), 2);
    assert_eq!(
        sc::ask_problems("abp", &seen, "Check list", "x"),
        [
            "abp: the page asks 'Add this filter list?'",
            "abp: the page names 'y', not 'x'"
        ]
    );
}
