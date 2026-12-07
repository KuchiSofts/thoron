// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-popup-check`: native ad blocking, pop-ups: the offline check (ROADMAP
//! P5.36).

use thoron_common::pyjson::{json, Value};

use crate::adblock_popup_check as pc;

const LISTS: &str = "! thoron-list: ublock-filters
||early.example^$popup
! thoron-list: easylist
||ads.example^
||script.example^$popup,third-party
||pop.example^$popup
||second.example^$popup
";

#[test]
fn test_the_first_plain_popup_host_rule_of_easylist() {
    assert_eq!(pc::popup_host(LISTS).as_deref(), Some("pop.example"));
    assert_eq!(pc::popup_host("! thoron-list: easylist\n||x.example^\n"), None);
}

#[test]
fn test_the_page_opens_the_ad_and_the_plain_host() {
    let html = pc::page_html("pop.example");
    assert!(html.contains("window.open('http://pop.example/window')"));
    assert!(html.contains("w.location.href = 'http://pop.example/later'"));
    assert!(html.contains("href=\"http://pop.example/link\" target=\"_blank\""));
    assert!(html.contains(&format!("window.open('http://{}/window.html')", pc::PLAIN_HOST)));
    assert!(!html.contains("AD/"));
    assert!(!html.contains("PLAIN/"));
}

fn good() -> Value {
    json!({"ad": "null", "blank": "opened", "leftover": [], "count": 3, "plain": "opened",
           "switch_plain": "null", "asked": [[pc::PLAIN_HOST, "/window.html"]]})
}

fn ask(seen: &mut Value, more: &[(&str, &str)]) {
    let asked = seen["asked"].as_array_mut().unwrap();
    for (name, path) in more {
        asked.push(json!([name, path]));
    }
}

#[test]
fn test_everything_as_it_should_be() {
    assert_eq!(pc::native_problems(&good(), "pop.example"), Vec::<String>::new());
}

#[test]
fn test_each_way_to_the_ad_host_is_named() {
    let mut seen = good();
    ask(
        &mut seen,
        &[
            ("pop.example", "/window"),
            ("pop.example", "/link"),
            ("pop.example", "/later"),
        ],
    );
    let found = pc::native_problems(&seen, "pop.example");
    assert_eq!(found.len(), 3);
    assert!(found.contains(&"the ad window reached the ad host".to_string()));
    assert!(found.contains(&"the blank window sent to the ad reached the ad host".to_string()));
}

#[test]
fn test_a_window_left_open_and_a_short_count() {
    let mut seen = good();
    seen["leftover"] = json!(["about:blank"]);
    seen["count"] = json!(2);
    let found = pc::native_problems(&seen, "pop.example");
    assert_eq!(
        found,
        [
            "windows left open: ['about:blank']",
            "the menu counts 2 blocked on the page, not 3"
        ]
    );
}

#[test]
fn test_the_plain_window_and_the_switch() {
    let mut seen = good();
    seen["plain"] = json!("null");
    seen["switch_plain"] = json!("opened");
    seen["asked"] = json!([[pc::PLAIN_HOST, "/link.html"]]);
    let found = pc::native_problems(&seen, "pop.example");
    assert_eq!(found.len(), 3);
    assert!(found.contains(&"the plain window did not open".to_string()));
    assert!(found.contains(&"with no pop-ups on, the plain link opened a window".to_string()));
}

#[test]
fn test_with_blocking_off_or_ads_allowed_the_ad_window_opens() {
    assert_eq!(
        pc::opened_problems(
            &json!({"ad": "opened", "asked": [["pop.example", "/window"]]}),
            "pop.example"
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        pc::opened_problems(&json!({"ad": "null", "asked": []}), "pop.example").len(),
        1
    );
    assert_eq!(
        pc::opened_problems(&json!({"ad": "opened", "asked": []}), "pop.example").len(),
        1
    );
}

#[test]
fn the_texts_are_pythons() {
    assert_eq!(
        pc::opened_problems(&json!({}), "pop.example"),
        ["the ad window did not open (window.open: None), though the blocker should let it"]
    );
    let found = pc::native_problems(&json!({"ad": "opened"}), "pop.example");
    assert_eq!(found[0], "window.open() of the ad address gave 'opened', not null");
    assert_eq!(found[1], "the menu counts None blocked on the page, not 3");
}
