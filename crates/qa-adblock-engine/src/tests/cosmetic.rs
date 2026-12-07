// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-cosmetic-check`, but for the tests thoron-qa has already (the warm-up
//! page and the two https-first features).

use thoron_common::pyjson::{json, Value};

use crate::cosmetic::*;

const LISTS: &str = "! thoron-list: easylist
##.a-adhesion
##.above-header-advert
###top-ad
##.x > .y
news.example##.ad-box
shop.example###promo
shop.example##.x > .y
! thoron-list: ublock-filters
shop.example##+js(set, adsOff, true)
video.example##+js(set-constant, canRunAds, false)
video.example##.banner
blog.example##+js(set, a.b.c, true)
blog.example##.side
other.example##+js(nowoif)
xxxtube.example##+js(set, ads, true)
xxxtube.example##.ad
";

fn c() -> Value {
    json!({"host": "shop.example", "property": "adsOff", "value": "true", "selector": "#promo",
           "generic": "a-adhesion", "late": "above-header-advert"})
}

fn on() -> Value {
    json!({"early": "true", "hidden": true, "generic": true, "late": true})
}

fn off() -> Value {
    json!({"early": "undefined", "hidden": false, "generic": false, "late": false})
}

fn with(base: Value, key: &str, value: Value) -> Value {
    let mut out = base;
    out[key] = value;
    out
}

#[test]
fn test_a_candidate_has_a_simple_scriptlet_rule_and_a_simple_hide_rule() {
    let found = candidates(LISTS);
    let hosts: Vec<&Value> = found.iter().map(|c| &c["host"]).collect();
    assert_eq!(hosts, vec!["shop.example", "video.example"]);
    assert_eq!(found[0], c());
    assert_eq!(found[1]["selector"], ".banner");
    assert_eq!(found[1]["value"], "false");
}

#[test]
fn test_hosts_not_fit_for_a_report_are_skipped() {
    assert!(!candidates(LISTS).iter().any(|c| c["host"] == "xxxtube.example"));
}

#[test]
fn test_lists_without_a_pair_give_nothing() {
    assert!(candidates("news.example##.ad-box\n").is_empty());
}

#[test]
fn test_two_generic_class_rules_are_needed() {
    let one = "##.a-adhesion\nshop.example###promo\nshop.example##+js(set, adsOff, true)\n";
    assert!(candidates(one).is_empty());
    assert_eq!(generic_classes(LISTS), vec!["a-adhesion", "above-header-advert"]);
}

#[test]
fn test_the_page_reads_the_property_before_anything_else_and_holds_the_element() {
    let html = page_html(&c());
    assert!(html.find("window.__early").unwrap() < html.find("id=\"promo\"").unwrap());
    assert!(html.contains("class=\"a-adhesion\"")); // there from the start
    assert!(!html.contains("class=\"above-header-advert\"")); // added by the page later
    assert!(html.contains("\"above-header-advert\""));
    assert!(html.contains("String(window[\"adsOff\"])"));
    assert!(html.contains("document.querySelector(\"#promo\")"));
    let html = page_html(
        &json!({"host": "v.example", "property": "p", "value": "false", "selector": ".banner",
                                 "generic": "g", "late": "l"}),
    );
    assert!(html.contains("class=\"banner\""));
}

#[test]
fn test_the_parent_page_frames_the_candidate_host() {
    assert!(parent_html("shop.example").contains("<iframe src=\"http://shop.example/check.html?frame=1\""));
}

#[test]
fn test_with_blocking_on_the_scriptlet_ran_first_and_the_elements_are_hidden() {
    let first = |result: Value| problems("native", &c(), Some(&result)).unwrap()[0].clone();
    assert!(problems("native", &c(), Some(&on())).unwrap().is_empty());
    assert!(problems("frame", &c(), Some(&on())).unwrap().is_empty());
    assert!(first(with(on(), "early", json!("undefined"))).contains("scriptlet"));
    assert!(first(with(on(), "hidden", json!(false))).contains("not hidden"));
    assert!(first(with(on(), "generic", json!(false))).contains("generic"));
    assert!(first(with(on(), "late", json!(false))).contains("added later"));
}

#[test]
fn test_without_blocking_nothing_is_touched() {
    for mode in ["control", "site-off"] {
        assert!(problems(mode, &c(), Some(&off())).unwrap().is_empty(), "{mode}");
        for (key, value) in [
            ("early", json!("true")),
            ("hidden", json!(true)),
            ("generic", json!(true)),
            ("late", json!(true)),
        ] {
            let found = problems(mode, &c(), Some(&with(off(), key, value))).unwrap();
            assert!(!found.is_empty(), "{mode} {key}");
        }
    }
}

#[test]
fn test_no_result_is_a_failure() {
    assert!(!problems("native", &c(), None).unwrap().is_empty());
}
