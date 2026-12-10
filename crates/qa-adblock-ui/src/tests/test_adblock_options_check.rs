// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-options-check`: native ad blocking, the Settings section: the offline
//! check (ROADMAP P5.38).

use thoron_common::pyjson::{json, Map, Value};

use crate::adblock_options_check as oc;

#[test]
fn test_the_page_has_what_each_setting_acts_on() {
    let html = oc::page_html("ad-banner");
    assert!(html.contains("<div class=\"ad-banner\" id=\"generic\">"));
    assert!(html.contains("url(/check.woff2)"));
    assert!(html.contains("<img src=\"/forbidden.png\""));
    assert!(html.contains("document.title = 'script ran'"));
    assert!(oc::POLICY.contains("report-uri /csp-report"));
}

#[test]
fn test_every_setting_as_wanted() {
    let got: Map = oc::OPTIONS
        .iter()
        .map(|name| (name.to_string(), json!(*name == "badge")))
        .collect();
    assert_eq!(
        oc::settings_problems("defaults", &Value::Map(got), &["badge"]).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_a_setting_that_reads_wrong_or_is_missing() {
    let mut got: Map = oc::OPTIONS
        .iter()
        .filter(|name| **name != "webrtc")
        .map(|name| (name.to_string(), json!(false)))
        .collect();
    got.insert("prefetch".into(), json!(true));
    let found = oc::settings_problems("x", &Value::Map(got), &["badge"]).unwrap();
    assert_eq!(
        found,
        [
            "x: badge reads off",
            "x: prefetch reads on",
            "x: the setting webrtc is not on the page"
        ]
    );
}

#[test]
fn test_as_wanted() {
    let seen = json!({"generic": "hidden", "font": true, "report": true});
    assert_eq!(
        oc::page_problems("d", &seen, true, true, true).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_each_difference_is_named() {
    let seen = json!({"generic": "hidden", "font": true, "report": true});
    let found = oc::page_problems("on", &seen, false, false, false).unwrap();
    assert_eq!(
        found,
        [
            "on: the element of the generic rule is hidden, not shown",
            "on: the font was asked for",
            "on: the CSP report was sent"
        ]
    );
}

/// Answers a page never gives, judged as Python 3.12 judged them (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    assert_eq!(
        line(oc::settings_problems("d", &json!(["badge"]), &["badge"])),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        line(oc::settings_problems("d", &json!(5), &["badge"])),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        line(oc::settings_problems("d", &json!("badge"), &["badge"])),
        Err("TypeError: string indices must be integers, not 'str'".into())
    );
    assert_eq!(
        line(oc::page_problems("d", &json!([]), true, true, true)),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
}
