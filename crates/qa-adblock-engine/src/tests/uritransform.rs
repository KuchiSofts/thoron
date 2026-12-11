// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-uritransform-check`.

use thoron_common::pyjson::{json, Value};

use crate::uritransform::*;

const LISTS: &str = r"! thoron-list: ublock-filters
! ||commented.example/*adblock%3Dtrue$doc,uritransform=/adblock%3Dtrue/adblock%3Dfalse/
||regex.example/*x$doc,uritransform=/\/ref=[^\/?#]+//
||validate.example/*adblock%3Dtrue$doc,uritransform=/adblock%3Dtrue/adblock%3Dfalse/
||other.example/*check%3Dtrue$doc,uritransform=/check%3Dtrue/check%3Dfalse/
||news.example/_media/video.aspx$script,uritransform=/reklama=1/reklama=0/
";

fn seen(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(h, p)| (h.to_string(), p.to_string())).collect()
}

#[test]
fn test_the_first_plain_rule_of_each_kind_is_taken() {
    let found = cases(LISTS);
    assert_eq!(
        found["page"],
        json!({"host": "validate.example", "path": "/check", "from": "adblock%3Dtrue", "to": "adblock%3Dfalse"})
    );
    assert_eq!(
        found["script"],
        json!({"host": "news.example", "path": "/_media/video.aspx", "from": "reklama=1", "to": "reklama=0"})
    );
}

#[test]
fn test_a_rule_whose_pattern_differs_from_what_it_replaces_is_not_used() {
    assert!(cases("||x.example/*abc$doc,uritransform=/abd/abe/\n").is_empty());
    assert!(cases("||ads.example^\n").is_empty());
}

#[test]
fn test_the_addresses() {
    let found = cases(LISTS);
    assert_eq!(
        address(&found["page"], "from"),
        "http://validate.example/check?q=adblock%3Dtrue"
    );
    assert_eq!(
        address(&found["script"], "to"),
        "http://news.example/_media/video.aspx?reklama=0"
    );
    let mut want = vec!["validate.example", "news.example", PAGE_HOST];
    want.sort();
    assert_eq!(hosts(&found), want);
}

#[test]
fn test_a_page_whose_address_was_changed() {
    let page = &cases(LISTS)["page"];
    let log = seen(&[("validate.example", "/check?q=adblock%3Dfalse")]);
    let false_url = json!("http://validate.example/check?q=adblock%3Dfalse");
    let shown = Some(&false_url);
    assert!(problems("page", page, true, &log, shown).unwrap().is_empty());
}

#[test]
fn test_a_page_that_was_asked_for_as_it_was() {
    let page = &cases(LISTS)["page"];
    let log = seen(&[("validate.example", "/check?q=adblock%3Dtrue")]);
    let true_url = json!("http://validate.example/check?q=adblock%3Dtrue");
    let shown = Some(&true_url);
    let found = problems("page", page, true, &log, shown).unwrap();
    assert_eq!(found.len(), 3);
    assert!(found[0].contains("asked for as it was"));
    assert!(problems("page", page, false, &log, shown).unwrap().is_empty());
}

#[test]
fn test_with_blocking_off_nothing_may_change() {
    let page = &cases(LISTS)["page"];
    let log = seen(&[("validate.example", "/check?q=adblock%3Dfalse")]);
    let false_url = json!("http://validate.example/check?q=adblock%3Dfalse");
    let shown = Some(&false_url);
    assert_eq!(problems("page", page, false, &log, shown).unwrap().len(), 3);
}

#[test]
fn test_a_script_must_also_have_run() {
    let script = &cases(LISTS)["script"];
    let log = seen(&[
        (PAGE_HOST, "/page.html"),
        ("news.example", "/_media/video.aspx?reklama=0"),
    ]);
    assert!(problems("script", script, true, &log, Some(&json!("loaded")))
        .unwrap()
        .is_empty());
    assert_eq!(
        problems("script", script, true, &log, Some(&json!("blocked"))).unwrap(),
        vec!["the script did not run"]
    );
}

#[test]
fn test_no_request_at_all() {
    let script = &cases(LISTS)["script"];
    let found = problems("script", script, true, &[], None).unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0].contains("never asked for"));
    assert_eq!(found[1], "the script did not run");
}

/// The tab's address of another type is judged with Python's `in`, as Python 3.12 judged it (its words recorded).
#[test]
fn test_an_address_of_another_type_is_judged_as_python_judged() {
    let case = json!({"host": "validate.example", "from": "adblock%3Dtrue", "to": "adblock%3Dfalse"});
    let log = seen(&[("validate.example", "/check?q=adblock%3Dfalse")]);
    let judged = |o: Value| problems("page", &case, true, &log, Some(&o)).map_err(|e| e.line());
    assert_eq!(
        judged(json!(5)),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        judged(json!(["x?q=adblock%3Dfalse"])),
        Ok(vec![
            "the page shows ['x?q=adblock%3Dfalse'], not the address with 'adblock%3Dfalse'".to_string()
        ])
    );
    assert_eq!(judged(json!(["adblock%3Dfalse"])), Ok(vec![]));
    assert_eq!(judged(json!({"adblock%3Dfalse": 1})), Ok(vec![]));
}
