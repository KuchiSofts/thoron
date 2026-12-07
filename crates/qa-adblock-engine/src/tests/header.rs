// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-header-check`.

use serde_json::{json, Map, Value};

use crate::header::*;

const LISTS: &str = r"! thoron-list: ublock-filters
! ||commented.example/*.min.js|$script,xhr,3p,header=x-commented
||cdn.example/*.min.js|$script,xhr,3p,header=popads-node
||cdn.example/*.min.js|$script,xhr,3p,header=x-77-pop
||cdn.example/*.min.js|$script,xhr,3p,header=link:*adsco.re*
||com/script/*.js|$script,3p,header=location:https://stg.*
/^https?:\/\/[a-z]{7,}\.com\/[+\/0-9a-zA-Z]{19,}$/$frame,3p,match-case,header=x-amz-cf-pop,to=com,from=info|me|pm|site|~edu.me|~proton.me
/^https:\/\/www\.[a-z]{8,14}\.com\/[a-z]{1,4}\.js$/$script,3p,match-case,header=x-powered-by:Express
";

fn found() -> Map<String, Value> {
    cases(LISTS)
}

fn header<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

fn text(case: &Value, side: &str, key: &str) -> String {
    case[side][key].as_str().unwrap_or_default().to_string()
}

#[test]
fn test_the_first_rule_of_each_kind_is_taken() {
    let found = found();
    assert_eq!(
        found.keys().collect::<Vec<_>>(),
        vec!["name", "value", "redirect", "frame"]
    );
    let name = &found["name"];
    assert_eq!(name["type"], "script");
    assert_eq!(
        name["with"],
        json!({"host": "with-name.cdn.example", "path": "/lib.min.js", "headers": {"popads-node": "1"}})
    );
    assert_eq!(
        name["without"],
        json!({"host": "without-name.cdn.example", "path": "/lib.min.js", "headers": {}})
    );
}

#[test]
fn test_the_value_case_has_the_header_on_both_sides_with_another_value() {
    let value = &found()["value"];
    assert_eq!(
        value["with"]["headers"],
        json!({"link": "<https://adsco.re/>;rel=preconnect"})
    );
    assert_eq!(
        value["without"]["headers"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["link"]
    );
    assert!(!value["without"]["headers"]["link"]
        .as_str()
        .unwrap()
        .contains("adsco.re"));
}

#[test]
fn test_the_redirect_case_is_judged_by_the_location_of_the_redirect() {
    let redirect = &found()["redirect"];
    assert_eq!(redirect["type"], "script");
    let host_re = regex::Regex::new(r"^[a-z-]+\.com$").unwrap();
    for side in ["with", "without"] {
        assert!(host_re.is_match(&text(redirect, side, "host")), "{side}");
        assert_eq!(text(redirect, side, "path"), "/script/lib.js");
        // both go on to a plain address of the same host, which the local server answers
        let start = format!("http://{}/landed.js", text(redirect, side, "host"));
        assert!(text(redirect, side, "redirect").starts_with(&start), "{side}");
    }
    assert!(text(redirect, "with", "redirect").contains("https://stg."));
    assert!(!text(redirect, "without", "redirect").contains("https://stg."));
}

#[test]
fn test_the_frame_case_fits_the_rules_own_expression_and_its_sites() {
    let found = found();
    let frame = &found["frame"];
    assert_eq!(frame["type"], "frame");
    let rule = regex::Regex::new(r"^https?:\/\/[a-z]{7,}\.com\/[+\/0-9a-zA-Z]{19,}$").unwrap();
    for side in ["with", "without"] {
        let address = format!("http://{}{}", text(frame, side, "host"), text(frame, side, "path"));
        assert!(rule.is_match(&address), "{side}");
    }
    assert_eq!(frame["with"]["headers"], json!({"x-amz-cf-pop": "FRA56-P1"}));
    assert_eq!(frame["without"]["headers"], json!({}));
    // the rule is for pages of sites under ".info" (the first it names)
    assert_eq!(page_host(&found), "hdr-check.info");
    let only_name: Map<String, Value> = [("name".to_string(), found["name"].clone())].into_iter().collect();
    assert_eq!(page_host(&only_name), "hdr-check.info");
}

#[test]
fn test_lists_without_such_rules_give_no_case() {
    assert!(cases("||ads.example^\n||x.example^$script\n").is_empty());
}

#[test]
fn test_the_names_to_send_to_the_local_server() {
    let found = found();
    let names = hosts(&found);
    assert!(names.contains(&"hdr-check.info".to_string()));
    assert!(names.contains(&"with-name.cdn.example".to_string()));
    let unique: std::collections::BTreeSet<&String> = names.iter().collect();
    assert_eq!(names.len(), unique.len());
    assert_eq!(names.len(), 1 + 2 * found.len());
}

#[test]
fn test_a_script_is_answered_with_the_headers_of_its_side() {
    let found = found();
    let (status, headers, _body) = answer(&found, "with-name.cdn.example", "/lib.min.js").unwrap();
    assert_eq!((status, header(&headers, "popads-node")), (200, Some("1")));
    assert_eq!(header(&headers, "Content-Type"), Some("text/javascript"));
    let (status, headers, _) = answer(&found, "without-name.cdn.example", "/lib.min.js").unwrap();
    assert_eq!(status, 200);
    assert_eq!(header(&headers, "popads-node"), None);
}

#[test]
fn test_a_redirect_carries_its_location() {
    let found = found();
    let side = &found["redirect"]["with"];
    let (host, path, redirect) = (
        side["host"].as_str().unwrap(),
        side["path"].as_str().unwrap(),
        side["redirect"].as_str().unwrap(),
    );
    let (status, headers, _) = answer(&found, host, path).unwrap();
    assert_eq!((status, header(&headers, "Location")), (302, Some(redirect)));
    let (status, headers, _) = answer(&found, host, "/landed.js?from=https://stg.example").unwrap();
    assert_eq!(
        (status, header(&headers, "Content-Type")),
        (200, Some("text/javascript"))
    );
}

#[test]
fn test_a_frame_tells_the_page_it_is_there() {
    let found = found();
    let side = &found["frame"]["with"];
    let (status, headers, body) =
        answer(&found, side["host"].as_str().unwrap(), side["path"].as_str().unwrap()).unwrap();
    assert_eq!((status, header(&headers, "x-amz-cf-pop")), (200, Some("FRA56-P1")));
    let body = String::from_utf8(body).unwrap();
    assert!(body.contains("postMessage"));
    assert!(body.contains("frame:with"));
}

#[test]
fn test_the_page_asks_for_both_sides_of_every_case() {
    let found = found();
    let (status, _, body) = answer(&found, "hdr-check.info", "/page.html").unwrap();
    assert_eq!(status, 200);
    let html = String::from_utf8(body).unwrap();
    for (kind, case) in &found {
        for side in SIDES {
            let address = format!("http://{}{}", text(case, side, "host"), text(case, side, "path"));
            assert!(html.contains(&address), "{kind} {side}");
        }
    }
    assert!(html.contains("/result"));
}

#[test]
fn test_anything_else_is_not_found() {
    let found = found();
    assert_eq!(answer(&found, "other.example", "/lib.min.js").unwrap().0, 404);
    assert_eq!(answer(&found, "with-name.cdn.example", "/other.js").unwrap().0, 404);
}

fn all_loaded(found: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for kind in found.keys() {
        for side in SIDES {
            out.insert(format!("{kind}:{side}"), json!("loaded"));
        }
    }
    Value::Object(out)
}

fn acted(found: &Map<String, Value>) -> Value {
    let mut out = all_loaded(found);
    for kind in found.keys() {
        out[format!("{kind}:with")] = json!("blocked");
    }
    out
}

#[test]
fn test_with_blocking_on_the_answer_with_the_header_ends_the_request() {
    let found = found();
    assert!(problems("native", &found, Some(&acted(&found))).unwrap().is_empty());
    let named = problems("native", &found, Some(&all_loaded(&found))).unwrap();
    assert_eq!(named.len(), found.len());
    assert!(named.contains(&"name: the answer with the header was let through".to_string()));
}

#[test]
fn test_the_answer_without_the_header_must_get_through() {
    let found = found();
    let mut results = acted(&found);
    results["value:without"] = json!("blocked");
    assert_eq!(
        problems("native", &found, Some(&results)).unwrap(),
        vec!["value: the answer without the header was stopped"]
    );
}

#[test]
fn test_with_blocking_off_everything_loads() {
    let found = found();
    for mode in ["control", "site-off"] {
        assert!(
            problems(mode, &found, Some(&all_loaded(&found))).unwrap().is_empty(),
            "{mode}"
        );
        let named = problems(mode, &found, Some(&acted(&found))).unwrap();
        assert_eq!(named.len(), found.len(), "{mode}");
        assert!(named[0].contains("though blocking is off here"), "{mode}");
    }
}

#[test]
fn test_a_missing_result_is_a_problem() {
    let found = found();
    let mut results = acted(&found);
    results.as_object_mut().unwrap().remove("frame:without");
    assert_eq!(
        problems("native", &found, Some(&results)).unwrap(),
        vec!["frame: the page did not say what became of it"]
    );
    assert_eq!(problems("native", &found, None).unwrap().len(), found.len());
}

#[test]
fn test_an_unknown_mode_is_an_error() {
    let found = found();
    let named = problems("other", &found, Some(&acted(&found)));
    assert_eq!(named.unwrap_err(), thoron_qa::Error::Value("other".into()));
}
