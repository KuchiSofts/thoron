// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-redirect-check`.

use std::collections::BTreeSet;

use thoron_common::pyjson::{json, Map, Value};

use crate::redirect::*;

const NAME: &str = "gbraid";
const DIRTY: &str = "gbraid=abc&keep=1";

/// `seen()`: a server log in which every hop was asked for.
fn seen(ad: &[&str], page: Value) -> Value {
    let mut log = Map::new();
    let hops: Vec<String> = HOPS.iter().map(|(to, _)| format!("to={to}")).collect();
    log.insert("/hop".into(), json!(hops));
    for (k, v) in page.as_object().cloned().unwrap_or_default() {
        log.insert(k, v);
    }
    let mut ad: Vec<&str> = ad.to_vec();
    ad.sort();
    json!({"ad": ad, "page": log})
}

fn blocked() -> (Value, Value) {
    let results = json!({"page": {"okScript": true, "okImage": true, "adScript": false},
                         "landing": {"search": "?keep=1"}, "insist": {"search": format!("?{DIRTY}")}});
    let log = seen(
        &[],
        json!({"/data.json": ["keep=1"], "/inner.html": ["keep=1"], "/landing.html": ["keep=1"],
               "/insist.html": [DIRTY, "keep=1", DIRTY]}),
    );
    (results, log)
}

fn untouched() -> (Value, Value) {
    let results = json!({"page": {"okScript": true, "okImage": true, "adScript": true},
                         "landing": {"search": format!("?{DIRTY}")}, "insist": {"search": format!("?{DIRTY}")}});
    let log = seen(
        &AD_PATHS,
        json!({"/data.json": [DIRTY], "/inner.html": [DIRTY], "/landing.html": [DIRTY], "/insist.html": [DIRTY]}),
    );
    (results, log)
}

fn found(mode: &str, case: &(Value, Value)) -> Vec<String> {
    problems(mode, NAME, &case.0, &case.1).unwrap()
}

#[test]
fn test_every_hop_has_a_target() {
    for (to, _) in HOPS {
        assert!(!hop_target(to, NAME).unwrap().is_empty(), "{to}");
    }
    assert_eq!(
        hop_target("nowhere", NAME).unwrap_err(),
        thoron_qa::Error::Key("'nowhere'".into())
    );
}

#[test]
fn test_hops_to_the_ad_host_name_it() {
    for to in ["far-script", "far-image", "far-data", "far-frame"] {
        assert!(
            hop_target(to, NAME).unwrap().starts_with(&format!("http://{AD_HOST}/")),
            "{to}"
        );
    }
    // a chain takes one more hop before it gets there
    assert_eq!(hop_target("chain", NAME).unwrap(), "/hop?to=far-chain");
    assert!(hop_target("far-chain", NAME)
        .unwrap()
        .starts_with(&format!("http://{AD_HOST}/")));
}

#[test]
fn test_hops_to_an_address_with_the_parameter() {
    assert_eq!(hop_target("clean-data", NAME).unwrap(), format!("/data.json?{DIRTY}"));
    assert_eq!(hop_target("clean-frame", NAME).unwrap(), format!("/inner.html?{DIRTY}"));
    assert_eq!(hop_target("landing", NAME).unwrap(), format!("/landing.html?{DIRTY}"));
}

#[test]
fn test_every_ad_path_is_reached_by_a_hop() {
    let prefix = format!("http://{AD_HOST}");
    let reached: BTreeSet<String> = HOPS
        .iter()
        .map(|(to, _)| hop_target(to, NAME).unwrap())
        .filter(|target| target.starts_with(&format!("{prefix}/")))
        .map(|target| target[prefix.len()..].to_string())
        .collect();
    let want: BTreeSet<String> = AD_PATHS.iter().map(|p| p.to_string()).collect();
    assert_eq!(reached, want);
}

#[test]
fn test_the_page_asks_through_a_hop_in_every_way() {
    let html = page_html();
    for to in [
        "far-script",
        "far-image",
        "far-data",
        "far-frame",
        "chain",
        "clean-data",
        "clean-frame",
        "ok-script",
        "ok-image",
    ] {
        assert!(html.contains(&format!("/hop?to={to}")), "{to}");
    }
    assert!(html.contains("/result/page"));
}

#[test]
fn test_the_landing_pages_report_their_address() {
    for name in ["landing", "insist"] {
        let html = report_html(name);
        assert!(html.contains(&format!("/result/{name}")), "{name}");
        assert!(html.contains("location.search"), "{name}");
    }
}

#[test]
fn test_with_blocking_on_every_redirect_was_judged() {
    assert!(found("native", &blocked()).is_empty());
    assert!(found("native", &untouched()).len() >= 5);
}

#[test]
fn test_with_blocking_off_every_redirect_is_followed() {
    for mode in ["control", "site-off"] {
        assert!(found(mode, &untouched()).is_empty(), "{mode}");
        assert!(!found(mode, &blocked()).is_empty(), "{mode}");
    }
}

#[test]
fn test_one_request_that_reached_the_ad_host_is_named() {
    let mut case = blocked();
    case.1["ad"] = json!(["/ad2.js"]);
    let found = found("native", &case);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/ad2.js"));
}

#[test]
fn test_a_redirect_that_must_work_is_checked_in_every_mode() {
    for (mode, mut case) in [("native", blocked()), ("control", untouched())] {
        case.0["page"]["okScript"] = json!(false);
        let found = found(mode, &case);
        assert_eq!(found.len(), 1, "{mode}");
        assert!(found[0].contains("harmless"), "{mode}");
    }
}

#[test]
fn test_a_parameter_that_reached_the_server_after_a_redirect_is_named() {
    let mut case = blocked();
    case.1["page"]["/inner.html"] = json!([DIRTY]);
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("/inner.html"));
    // not asked for at all is a problem too
    let mut case = blocked();
    case.1["page"].as_object_mut().unwrap().remove("/data.json");
    assert_eq!(found("native", &case).len(), 1);
}

#[test]
fn test_the_page_must_see_the_clean_address_after_a_redirect() {
    let mut case = blocked();
    case.0["landing"]["search"] = json!(format!("?{DIRTY}"));
    assert_eq!(found("native", &case).len(), 1);
}

#[test]
fn test_a_site_that_insists_still_loads() {
    // the browser cleaned once, the site sent it back, the page loaded with the parameter
    let mut case = blocked();
    assert!(found("native", &case).is_empty());
    // it must have tried
    case.1["page"]["/insist.html"] = json!([DIRTY]);
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("insist"));
    // and it must not hang or fail
    let mut case = blocked();
    case.0.as_object_mut().unwrap().remove("insist");
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("insist"));
}

#[test]
fn test_a_hop_that_was_never_asked_for_proves_nothing() {
    // a request blocked before its redirect would look like a blocked redirect
    for (mode, mut case) in [("native", blocked()), ("control", untouched())] {
        let hops = case.1["page"]["/hop"].as_array_mut().unwrap();
        hops.retain(|h| h != "to=far-script");
        let found = found(mode, &case);
        assert_eq!(found.len(), 1, "{mode}");
        assert!(found[0].contains("far-script"), "{mode}");
    }
}

#[test]
fn test_no_result_is_a_problem() {
    assert_eq!(
        problems("native", NAME, &json!({}), &seen(&[], json!({}))).unwrap(),
        vec!["the page gave no result"]
    );
}

#[test]
fn test_an_unknown_mode_is_an_error() {
    let found = problems("other", NAME, &json!({}), &seen(&[], json!({})));
    assert_eq!(found.unwrap_err(), thoron_qa::Error::Value("other".into()));
}

/// What the page posts of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_posted_address_of_another_shape_ends_as_python_ended() {
    let line = |results: Value| problems("native", NAME, &results, &json!({})).map_err(|e| e.line());
    assert_eq!(
        line(json!({"page": {}, "landing": [1]})),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(json!({"page": {}, "landing": {}, "insist": "x"})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
}
