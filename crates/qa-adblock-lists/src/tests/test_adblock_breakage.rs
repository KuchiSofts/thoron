// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-breakage`: native ad blocking, breakage on popular sites (ROADMAP
//! P5.17).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::py;

use super::golden;
use crate::adblock_breakage::{self as ab, Answer};

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn no_exclude() -> BTreeSet<String> {
    BTreeSet::new()
}

// SiteTests

#[test]
fn test_site_of_keeps_the_registrable_part() {
    assert_eq!(ab::site_of("www.bbc.co.uk"), "bbc.co.uk");
    assert_eq!(ab::site_of("static.xx.fbcdn.net"), "fbcdn.net");
    assert_eq!(ab::site_of("en.wikipedia.org"), "wikipedia.org");
    assert_eq!(ab::site_of("WWW.Example.COM."), "example.com");
    assert_eq!(ab::site_of("127.0.0.1"), "127.0.0.1");
}

#[test]
fn test_tranco_csv_is_read_in_rank_order() {
    let rows = ab::read_tranco("2,b.com\n1,a.com\n\n3,c.org\n");
    assert_eq!(rows, ["a.com", "b.com", "c.org"]);
}

#[test]
fn test_only_sites_that_serve_their_own_page_are_picked() {
    let big = 50000;
    let answers: BTreeMap<&str, Option<Answer>> = [
        (
            "a.com",
            Some(Answer::new(
                "https://www.a.com/",
                200,
                "text/html; charset=utf-8",
                big,
                "A",
            )),
        ),
        (
            "cdn.net",
            Some(Answer::new("https://cdn.net/", 403, "text/html", big, "Forbidden")),
        ),
        (
            "short.ly",
            Some(Answer::new("https://other.com/landing", 200, "text/html", big, "Other")),
        ),
        (
            "api.io",
            Some(Answer::new("https://api.io/", 200, "application/json", big, "")),
        ),
        (
            "tiny.net",
            Some(Answer::new("https://tiny.net/", 200, "text/html", 900, "Parked")),
        ),
        (
            "untitled.net",
            Some(Answer::new("https://untitled.net/", 200, "text/html", big, "")),
        ),
        (
            "astrumu.io",
            Some(Answer::new("https://astrumu.io/", 200, "text/html", big, "astrumu.io")),
        ),
        (
            "b.org",
            Some(Answer::new("https://b.org/home", 200, "text/html", big, "B")),
        ),
        ("c.com", None),
    ]
    .into_iter()
    .collect();
    // in the order the Python test lists them
    let order = texts(&[
        "a.com",
        "cdn.net",
        "short.ly",
        "api.io",
        "tiny.net",
        "untitled.net",
        "astrumu.io",
        "b.org",
        "c.com",
    ]);
    let picked = ab::pick_sites(&order, &|d| answers[d].clone(), 5, 16, &no_exclude()).unwrap();
    assert_eq!(picked, ["a.com", "b.org"]);
}

#[test]
fn test_title_is_read_and_unescaped() {
    assert_eq!(
        ab::page_title(b"<html><TITLE lang=en> Fish &amp; Chips </title>"),
        "Fish & Chips"
    );
    assert_eq!(ab::page_title(b"<html>"), "");
}

fn answer(d: &str) -> Option<Answer> {
    Some(Answer::new(&format!("https://{d}/"), 200, "text/html", 50000, d))
}

#[test]
fn test_domains_can_be_left_out_on_request_without_being_named_in_the_list() {
    let exclude: BTreeSet<String> = ["b.com".to_string()].into_iter().collect();
    let picked = ab::pick_sites(&texts(&["a.com", "b.com", "c.com"]), &answer, 5, 16, &exclude).unwrap();
    assert_eq!(picked, ["a.com", "c.com"]);
    let text = ab::site_list_text(&picked, "Y895G", "2026-11-10", 1);
    assert!(text.contains("1 more"));
    assert!(!text.contains("b.com"));
    assert_eq!(ab::read_site_list(&text), ["a.com", "c.com"]);
    assert!(!ab::site_list_text(&picked, "Y895G", "2026-11-10", 0).contains("more left out"));
}

#[test]
fn test_picking_stops_at_n() {
    assert_eq!(
        ab::pick_sites(&texts(&["a.com", "b.com", "c.com"]), &answer, 2, 16, &no_exclude()).unwrap(),
        ["a.com", "b.com"]
    );
}

#[test]
fn test_site_list_file_round_trip_ignores_comments() {
    let text = ab::site_list_text(&texts(&["a.com", "b.org"]), "Y895G", "2026-11-10", 0);
    assert!(text.contains("Tranco"));
    assert_eq!(ab::read_site_list(&text), ["a.com", "b.org"]);
}

// EventTests

fn events() -> Vec<Value> {
    vec![
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "1", "request": {"url": "https://www.a.com/app.js"}}}),
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "2", "request": {"url": "https://ads.x.net/ad.js"}}}),
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "3", "request": {"url": "https://static.a.com/ads/banner.js"}}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "2", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "3", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "1", "errorText": "net::ERR_CONNECTION_RESET"}}),
        json!({"method": "Runtime.exceptionThrown", "params": {}}),
        json!({"method": "Page.loadEventFired", "params": {}}),
    ]
}

#[test]
fn test_summary_counts_blocked_first_party_and_errors() {
    let s = ab::summarise("a.com", &events(), 1234).unwrap();
    assert_eq!(s["blocked"], json!(2));
    assert_eq!(s["first_party_blocked"], json!(["static.a.com/ads/banner.js"]));
    assert_eq!(s["exceptions"], json!(1));
    assert_eq!(s["loaded"], json!(true));
    assert_eq!(s["text"], json!(1234));
}

#[test]
fn test_ids_in_first_party_paths_are_replaced() {
    assert_eq!(
        ab::id_free("/b/ss/store/1/JS-2.23.0/s45682505144145"),
        "/b/ss/store/1/JS-2.23.0/s*"
    );
    assert_eq!(
        ab::id_free("/clientlibs/v1.ACSHASHbf7b336dbb370c984e1bf.js"),
        "/clientlibs/v1.ACSHASH*.js"
    );
    assert_eq!(ab::id_free("/youtubei/v1/log_event"), "/youtubei/v1/log_event");
}

#[test]
fn test_first_party_urls_are_kept_without_query() {
    let ev = vec![
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "9", "request": {
            "url": "https://a.com/t.gif?uid=secret&x=1"}}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "9", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
    ];
    assert_eq!(
        ab::summarise("a.com", &ev, 0).unwrap()["first_party_blocked"],
        json!(["a.com/t.gif"])
    );
}

// ReadyTests

#[test]
fn test_a_block_or_an_extension_stand_in_means_the_blocker_acted() {
    let blocked = [json!({"method": "Network.loadingFailed", "params": {"errorText": "net::ERR_BLOCKED_BY_CLIENT"}})];
    let stand_in = [json!({"method": "Network.requestWillBeSent",
                           "params": {"request": {"url": "chrome-extension://abc/web_accessible_resources/noop.js"}}})];
    let other = [json!({"method": "Network.loadingFailed", "params": {"errorText": "net::ERR_NAME_NOT_RESOLVED"}})];
    assert!(ab::blocker_acted(&blocked).unwrap());
    assert!(ab::blocker_acted(&stand_in).unwrap());
    assert!(!ab::blocker_acted(&other).unwrap());
}

#[test]
fn test_the_browser_is_not_started_with_a_user_agent_switch() {
    for mode in ["ubo", "native", "native+ubo", "none"] {
        let args = ab::launch_command(
            Path::new("thoron.exe"),
            Path::new("profile"),
            mode,
            Some(Path::new("ubo")),
        );
        assert!(!args.iter().any(|a| a.contains("--user-agent")), "{mode}");
    }
    // a checkout with Windows line ends (CI) reads the same
    let source = include_str!("../adblock_breakage.rs").replace("\r\n", "\n");
    let launch = &source[source.find("pub fn launch_command").unwrap()..];
    // the end of the function, with the line ends of the checkout (LF, or CRLF where git writes them)
    let end = launch.find("\n}\n").or_else(|| launch.find("\r\n}\r\n")).unwrap();
    let launch = &launch[..end];
    assert!(!launch.contains("--user-agent"));
}

// CompareTests

fn run_(loaded: bool, blocked: i64, fp: &[&str], exc: i64, text: i64) -> Value {
    json!({"loaded": loaded, "blocked": blocked, "first_party_blocked": fp, "exceptions": exc, "text": text,
           "error": null})
}

fn plain() -> Value {
    run_(true, 10, &[], 0, 5000)
}

#[test]
fn test_same_result_has_no_flag() {
    assert_eq!(ab::compare(&plain(), &plain()), Some(Vec::new()));
}

#[test]
fn test_each_kind_of_breakage_is_flagged() {
    let ubo = plain();
    assert!(ab::compare(&run_(false, 10, &[], 0, 5000), &ubo).unwrap()[0].contains("did not load"));
    assert!(ab::compare(&run_(true, 10, &["a.com/x.js"], 0, 5000), &ubo).unwrap()[0].contains("first-party"));
    assert!(ab::compare(&run_(true, 10, &[], 3, 5000), &ubo).unwrap()[0].contains("script errors"));
    assert!(ab::compare(&run_(true, 10, &[], 0, 2000), &ubo).unwrap()[0].contains("less text"));
}

#[test]
fn test_small_differences_are_not_breakage() {
    let ubo = run_(true, 10, &[], 2, 5000);
    assert_eq!(ab::compare(&run_(true, 10, &[], 3, 4000), &ubo), Some(Vec::new()));
    // both nearly empty
    assert_eq!(
        ab::compare(&run_(true, 10, &[], 0, 50), &run_(true, 10, &[], 0, 150)),
        Some(Vec::new())
    );
}

#[test]
#[allow(non_snake_case)]
fn test_first_party_blocks_uBlock_also_makes_are_not_new() {
    assert_eq!(
        ab::compare(
            &run_(true, 10, &["a.com/ads.js"], 0, 5000),
            &run_(true, 10, &["a.com/ads.js", "a.com/b.js"], 0, 5000)
        ),
        Some(Vec::new())
    );
}

#[test]
fn test_a_site_that_failed_for_the_reference_is_not_judged() {
    let mut reference = run_(false, 10, &[], 0, 5000);
    reference["error"] = json!("timeout");
    assert_eq!(ab::compare(&plain(), &reference), None);
}

#[test]
fn test_flags_must_repeat_to_count() {
    assert_eq!(
        ab::confirmed(
            &texts(&["less text (2000 vs 5000)"]),
            &texts(&["less text (2100 vs 5000)", "script errors"])
        ),
        ["less text (2000 vs 5000)"]
    );
    assert!(ab::confirmed(&texts(&["did not load"]), &[]).is_empty());
}

// ReportTests

#[test]
fn test_markdown_lists_flagged_sites_and_uses_short_dashes() {
    let results = json!({"list": "Tranco Y895G", "browser_version": "158", "sites": 2,
                         "modes": ["ubo", "native"],
                         "per_site": {"a.com": {"ubo": {"loaded": true, "blocked": 4, "exceptions": 0, "text": 900,
                                                        "first_party_blocked": [], "error": null},
                                                "native": {"loaded": true, "blocked": 6, "exceptions": 0, "text": 300,
                                                           "first_party_blocked": [], "error": null}}},
                         "flags": {"native": {"a.com": ["less text (300 vs 900)"]}},
                         "judged": {"native": 1}});
    let md = ab::to_markdown(&results).unwrap();
    assert!(md.contains("a.com"));
    assert!(md.contains("less text"));
    for dash in ['\u{2013}', '\u{2014}'] {
        assert!(!md.contains(dash));
    }
}

// InnerAndTimeTests

#[test]
fn test_a_list_holds_domains_or_addresses() {
    assert_eq!(ab::page_url("example.com"), "https://example.com/");
    assert_eq!(
        ab::page_url("https://news.example.com/a/story-1"),
        "https://news.example.com/a/story-1"
    );
    assert_eq!(
        ab::entry_host("https://news.example.com/a/story-1").unwrap(),
        "news.example.com"
    );
    assert_eq!(ab::entry_host("example.com").unwrap(), "example.com");
}

#[test]
fn test_the_inner_list_names_the_sites_without_a_page() {
    let pages = vec![
        ("a.example".to_string(), "https://a.example/news/one-story".to_string()),
        ("b.example".to_string(), String::new()),
    ];
    let text = ab::inner_list_text(&pages, "top.txt");
    assert_eq!(ab::read_site_list(&text), ["https://a.example/news/one-story"]);
    assert!(text.contains("No such link on: b.example."));
}

#[test]
fn test_the_inner_link_never_keeps_a_query() {
    assert!(crate::texts::BREAKAGE_INNER_LINK_JS.contains("u.origin + p"));
    assert!(!crate::texts::BREAKAGE_INNER_LINK_JS.contains("u.search"));
}

#[test]
fn test_the_public_report_names_no_page() {
    let flag = "first-party requests blocked: www.example.com/xx-yy/ads/one.js, cdn.example.com/p.js";
    assert_eq!(
        ab::public_flag(flag),
        "first-party requests blocked: cdn.example.com, www.example.com"
    );
    assert_eq!(
        ab::public_flag("more script errors (5 vs 1)"),
        "more script errors (5 vs 1)"
    );
    assert_eq!(
        ab::public_name("https://news.example.com/xx-yy/story").unwrap(),
        "news.example.com (a page beyond the home page)"
    );
    assert_eq!(ab::public_name("example.com").unwrap(), "example.com");
    let results = json!({"sites": 1, "list": "a list", "browser_version": "", "modes": ["ubo", "native"],
                         "judged": {"native": 1},
                         "flags": {"native": {"https://news.example.com/xx-yy/story": [flag]}},
                         "per_site": {"https://news.example.com/xx-yy/story": {"ubo": {"blocked": 1}, "native": {"blocked": 2}}}});
    let md = ab::to_markdown(&results).unwrap();
    assert!(!md.contains("xx-yy"));
    assert!(!md.contains("/story"));
}

#[test]
fn test_median() {
    assert_eq!(ab::median(&[]), Value::Null);
    assert!(py::eq(&ab::median(&[json!(3), json!(1), json!(2)]), &json!(2)));
    assert!(py::eq(
        &ab::median(&[json!(4), json!(1), json!(2), json!(3)]),
        &json!(2.5)
    ));
}

#[test]
fn test_timing_summary_compares_pages_both_loaded() {
    let times = json!({"ubo": {"p1": [1000, 800], "p2": [2000, null], "p3": [500, 400]},
                       "native": {"p1": [900, 820], "p2": [1800, 1700], "p3": [null, 380]}});
    let summary = ab::timing_summary(&times, 2);
    let (first, second) = (&summary[0], &summary[1]);
    // p3 failed for native in round 1
    assert_eq!(
        (first["pages"].clone(), first["native_faster"].clone()),
        (json!(2), json!(2))
    );
    assert!(py::eq(&first["ubo_ms"], &json!(1500)));
    assert!((first["ratio"].as_f64().unwrap() - (0.9 + 0.9) / 2.0).abs() < 1e-7);
    // p2 failed for uBlock Origin
    assert_eq!(
        (second["pages"].clone(), second["native_faster"].clone()),
        (json!(2), json!(1))
    );
    let md = ab::timing_markdown(&summary, "the 3 pages", "Thoron 1");
    assert!(md.contains("| 1 | 2 |"));
    for dash in ['\u{2013}', '\u{2014}'] {
        assert!(!md.contains(dash));
    }
}

#[test]
fn test_timing_ratios_divide_ints_exactly() {
    // Python: (2**53 + 3) / (2**53 + 1) is 1.0000000000000002; through floats it would be 1.0000000000000004
    let (u, n) = (9_007_199_254_740_993i64, 9_007_199_254_740_995i64);
    let times = json!({"ubo": {"p": [u]}, "native": {"p": [n]}});
    let summary = ab::timing_summary(&times, 1);
    assert_eq!(summary[0]["ratio"], json!(1.0000000000000002));
    // and a float on either side divides as floats
    let times = json!({"ubo": {"p": [4.0]}, "native": {"p": [1]}});
    assert_eq!(ab::timing_summary(&times, 1)[0]["ratio"], json!(0.25));
}

// what the Python check gave

#[test]
fn test_the_texts_are_the_python_checks() {
    assert_eq!(
        ab::site_list_text(&texts(&["a.com", "b.org"]), "Y895G", "2026-11-10", 2),
        golden::BREAKAGE_SITE_LIST
    );
    let pages = vec![
        ("b.example".to_string(), String::new()),
        ("a.example".to_string(), "https://a.example/x/one-story".to_string()),
        ("c.example".to_string(), String::new()),
    ];
    assert_eq!(ab::inner_list_text(&pages, "top.txt"), golden::BREAKAGE_INNER_LIST);
    let times = json!({"ubo": {"p1": [1000, 800], "p2": [2000, null], "p3": [500, 400]},
                       "native": {"p1": [900, 820], "p2": [1800, 1700], "p3": [null, 380]}});
    let summary = ab::timing_summary(&times, 3);
    assert_eq!(
        py::dumps(&Value::List(summary.clone())),
        golden::BREAKAGE_TIMING_SUMMARY
    );
    assert_eq!(
        ab::timing_markdown(&summary, "the 3 pages of top.txt", ""),
        golden::BREAKAGE_TIMING_MD
    );
    let results = json!({"list": "Tranco list Y895G", "browser_version": "158", "sites": 3,
                         "modes": ["ubo", "native", "native+ubo"],
                         "per_site": {"b.com": {"ubo": {"blocked": 4}, "native": {"blocked": 6}, "native+ubo": {"blocked": 7}},
                                      "https://a.com/x-1/story": {"ubo": {"blocked": 1}, "native": {"blocked": 2},
                                                                  "native+ubo": {"blocked": 3}},
                                      "c.com": {"ubo": {"blocked": 0}, "native": {"blocked": 0}}},
                         "flags": {"native": {"https://a.com/x-1/story": ["first-party requests blocked: www.a.com/x.js, a.com/y",
                                                                         "less text (300 vs 900)"],
                                              "b.com": ["more script errors (5 vs 1)"]},
                                   "native+ubo": {}},
                         "judged": {"native": 3, "native+ubo": 2}});
    assert_eq!(ab::to_markdown(&results).unwrap(), golden::BREAKAGE_MD);
    let events = vec![
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "1", "request": {"url": "https://WWW.A.com:443/app.js?x=1"}}}),
        json!({"method": "Network.requestWillBeSent", "params": {"requestId": "3", "request": {"url": "https://static.a.com/ads/s45682505144145/b.js#f"}}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "3", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "1", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
        json!({"method": "Network.loadingFailed", "params": {"requestId": "9", "errorText": "net::ERR_BLOCKED_BY_CLIENT"}}),
    ];
    assert_eq!(
        py::dumps(&Value::Map(ab::summarise("a.com", &events, 7).unwrap())),
        golden::BREAKAGE_SUMMARY
    );
    let titles: Vec<Value> = [
        &b"<title>&nbsp;</title>"[..],
        b"<TITLE>a &amp b &#x41;&#65;&#0;&#128;&notit; &ampx</title>",
        b"<title x>\xff caf\xc3\xa9 </title>",
        b"<title>&#xD800;&#1114112;&#11;&lt</title>",
    ]
    .iter()
    .map(|b| json!(ab::page_title(b)))
    .collect();
    assert_eq!(py::dumps(&Value::List(titles)), golden::BREAKAGE_TITLES);
}

#[cfg(windows)]
#[test]
fn the_browser_and_the_extension_are_named_as_pathlib_names_them() {
    // _launch(): str(browser), --user-data-dir={profile}, --load-extension={extension}, all pathlib's text
    let args = ab::launch_command(
        Path::new("C:/b//thoron.exe"),
        Path::new("C:/w/./p/"),
        "native+ubo",
        Some(Path::new("C:/ext/ubo/")),
    );
    assert_eq!(args[0], "C:\\b\\thoron.exe");
    assert!(args.contains(&"--user-data-dir=C:\\w\\p".to_string()), "{args:?}");
    assert!(args.contains(&"--load-extension=C:\\ext\\ubo".to_string()), "{args:?}");
    let proof = crate::adblock_proof::launch_command(
        Path::new("C:/b//thoron.exe"),
        Path::new("C:/w/./p/"),
        8080,
        "ubo",
        Some(Path::new("C:/ext/ubo/")),
    );
    assert_eq!(proof[0], "C:\\b\\thoron.exe");
    assert!(proof.contains(&"--user-data-dir=C:\\w\\p".to_string()), "{proof:?}");
    assert!(
        proof.contains(&"--load-extension=C:\\ext\\ubo".to_string()),
        "{proof:?}"
    );
}

/// Events a browser never sends, judged as Python 3.12 judged them (its words recorded).
#[test]
fn test_events_of_another_shape_end_as_python_ended() {
    use thoron_common::pyjson::json;
    let line = |r: thoron_qa::error::Result<thoron_common::pyjson::Map>| r.map(|_| ()).map_err(|e| e.line());
    let blocked = "net::ERR_BLOCKED_BY_CLIENT";
    let sent = |url: Value| json!({"method": "Network.requestWillBeSent", "params": {"requestId": 1, "request": {"url": url}}});
    let failed = json!({"method": "Network.loadingFailed", "params": {"requestId": 1, "errorText": blocked}});
    assert_eq!(
        line(ab::summarise("a.com", &[json!([1])], 0)),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(ab::summarise(
            "a.com",
            &[json!({"method": "Network.requestWillBeSent", "params": {"requestId": [1], "request": {"url": "x"}}})],
            0
        )),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(
        line(ab::summarise("a.com", &[sent(json!(5)), failed.clone()], 0)),
        Err("AttributeError: 'int' object has no attribute 'decode'".into())
    );
    assert_eq!(
        ab::summarise("a.com", &[sent(Value::Null), failed], 0).unwrap()["blocked"],
        json!(1)
    );
    assert_eq!(
        ab::summarise("a.com", &[json!({"method": "x", "params": 5})], 0).unwrap()["loaded"],
        json!(false)
    );
    assert_eq!(
        line(ab::summarise(
            "a.com",
            &[json!({"method": "Network.loadingFailed", "params": 5})],
            0
        )),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    assert_eq!(
        ab::blocker_acted(&[json!({"method": "Network.requestWillBeSent", "params": {"request": {"url": 5}}})])
            .map_err(|e| e.line()),
        Err("AttributeError: 'int' object has no attribute 'startswith'".into())
    );
    assert_eq!(
        ab::blocker_acted(&[json!("x")]).map_err(|e| e.line()),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
}
