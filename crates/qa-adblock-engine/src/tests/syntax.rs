// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-syntax-check`, but for the test thoron-qa has already
//! (test_a_value_comes_back_from_the_page_and_an_exception_is_an_error).

use thoron_common::pyjson::{json, Map, Value};

use crate::syntax::*;

const LISTS: &str = r#"! thoron-list: easylist
news.example##.card:has-text(Sponsored)
news.example##.card:has-text(/regex/)
xxxtube.example##.card:has-text(Advert)
||video.example^$csp=worker-src 'none'
! thoron-list: ublock-filters
games.example###ad-top:upward(3)
far.example##.x:upward(9)
shop.example##.banner:remove()
blog.example##a.get-link.disabled:remove-class(disabled)
files.example###file:remove-attr(disabled)
locked.example###go[disabled]:remove-attr(disabled)
wall.example##.content:style(display: block !important;)
odd.example##.content:style(margin: 0 auto !important)
$removeparam=_hsenc
$removeparam=mtm_source
||msn.example^$doc,removeparam=ei
||xxxrec.example/rec$method=POST
||rec.example/api/rec$method=POST
||other.example/rec$method=get|post
$csp=child-src 'none'; frame-src 'self' *; worker-src 'none',domain=file.example|other.example
paper.example##[id^="widget_"].OUT[data-src]:has(:shadow(.ob > .items > a[data-adv-id][rel*="sponsored"]))
! thoron-list: ublock-privacy
*$permissions=idle-detection=(),from=~localhost|~127.0.0.1|~[::1]|~local
*$permissions=browsing-topics=(),from=~localhost|~127.0.0.1|~[::1]|~local
*$permissions=camera=*,from=~localhost
||one.example^$permissions=keyboard-map=()
@@||xxxcams.example^$permissions=browsing-topics=()
@@||shop.example^$permissions=browsing-topics=()
@@||late.example^$permissions=idle-detection=()
"#;

fn features() -> Value {
    json!(["idle-detection", "browsing-topics"])
}

fn found() -> Map {
    cases(LISTS)
}

fn simple(tag: &str, id: Option<&str>, classes: &[&str]) -> Option<Simple> {
    Some(Simple {
        tag: tag.into(),
        id: id.map(String::from),
        classes: classes.iter().map(|c| c.to_string()).collect(),
    })
}

// --- SelectorTests ---

#[test]
fn test_a_simple_selector_becomes_an_element() {
    assert_eq!(parse_simple(".banner"), simple("div", None, &["banner"]));
    assert_eq!(parse_simple("#ad-top"), simple("div", Some("ad-top"), &[]));
    assert_eq!(
        parse_simple("a.get-link.disabled"),
        simple("a", None, &["get-link", "disabled"])
    );
    assert_eq!(
        parse_simple("#rewarded.is-locked"),
        simple("div", Some("rewarded"), &["is-locked"])
    );
}

#[test]
fn test_anything_else_is_not_simple() {
    for selector in [
        "",
        "a > b",
        ".x .y",
        "#go[disabled]",
        ".a:not(.b)",
        "*",
        "a,b",
        ".x::before",
        "#a#b",
    ] {
        assert_eq!(parse_simple(selector), None, "{selector}");
    }
}

#[test]
fn test_an_element_is_written_as_html() {
    let html = element_html(".banner", "one", "ad", &[], None, true).unwrap();
    assert_eq!(html, r#"<div class="banner" data-check="one">ad</div>"#);
    let html = element_html(
        "a.get-link.disabled",
        "two",
        "",
        &[("disabled", "x")],
        Some("display: inline"),
        true,
    )
    .unwrap();
    assert_eq!(
        html,
        r#"<a class="get-link disabled" data-check="two" disabled="x" style="display: inline"></a>"#
    );
    assert_eq!(
        element_html("#file", "three", "", &[], None, true).unwrap(),
        r#"<div id="file" data-check="three"></div>"#
    );
}

// --- CaseTests ---

#[test]
fn test_one_rule_of_each_kind_is_picked() {
    let c = found();
    assert_eq!(
        c["has-text"],
        json!({"host": "news.example", "selector": ".card", "text": "Sponsored"})
    );
    assert_eq!(
        c["upward"],
        json!({"host": "games.example", "selector": "#ad-top", "levels": 3})
    );
    assert_eq!(c["remove"], json!({"host": "shop.example", "selector": ".banner"}));
    assert_eq!(
        c["remove-class"],
        json!({"host": "blog.example", "selector": "a.get-link.disabled", "name": "disabled"})
    );
    assert_eq!(
        c["remove-attr"],
        json!({"host": "files.example", "selector": "#file", "name": "disabled"})
    );
    assert_eq!(
        c["style"],
        json!({"host": "wall.example", "selector": ".content", "property": "display", "value": "block",
               "initial": "inline"})
    );
}

#[test]
fn test_removeparam_takes_the_first_rule_for_every_site() {
    assert_eq!(found()["removeparam"], json!({"host": PARAM_HOST, "name": "_hsenc"}));
}

#[test]
fn test_csp_takes_a_rule_a_page_can_show() {
    assert_eq!(
        found()["csp"],
        json!({"host": "video.example", "policy": "worker-src 'none'", "by_address": true})
    );
    let only_domain = cases("$csp=child-src 'none'; worker-src 'none',domain=~not.example|file.example\n");
    assert_eq!(
        only_domain["csp"],
        json!({"host": "file.example", "policy": "child-src 'none'; worker-src 'none'", "by_address": false})
    );
}

#[test]
fn test_permissions_takes_every_feature_the_lists_switch_off_everywhere() {
    assert_eq!(
        found()["permissions"],
        json!({"host": PERMISSIONS_HOST, "features": features()})
    );
}

#[test]
fn test_permissions_kept_takes_the_first_exception_for_one_of_them() {
    assert_eq!(
        found()["permissions-kept"],
        json!({"host": "shop.example", "kept": "browsing-topics", "features": features()})
    );
    // an exception for a feature that no rule switches off shows nothing
    assert!(!cases(
        "*$permissions=idle-detection=(),from=~localhost\n@@||shop.example^$permissions=browsing-topics=()\n"
    )
    .contains_key("permissions-kept"));
    assert!(!cases("@@||shop.example^$permissions=browsing-topics=()\n").contains_key("permissions"));
}

#[test]
fn test_method_takes_the_first_rule_for_post_alone() {
    assert_eq!(
        found()["method"],
        json!({"host": "rec.example", "path": "/api/rec", "method": "POST"})
    );
}

#[test]
fn test_shadow_takes_a_rule_whose_page_can_be_built() {
    assert_eq!(
        found()["shadow"],
        json!({"host": "paper.example", "outer": r#"[id^="widget_"].OUT[data-src]"#,
               "inner": r#".ob > .items > a[data-adv-id][rel*="sponsored"]"#})
    );
    assert!(!cases("x.example##div:has(:shadow(a:has-text(x)))\n").contains_key("shadow"));
}

#[test]
fn test_an_element_is_built_from_a_compound_selector() {
    assert_eq!(
        compound_html(r#"[id^="widget_"].OUT[data-src]"#, r#"data-check="w""#).unwrap(),
        r#"<div id="widget_1" class="OUT" data-src="1" data-check="w">"#
    );
    assert_eq!(
        compound_html(r#"a[data-adv-id][rel*="sponsored"]"#, "").unwrap(),
        r#"<a data-adv-id="1" rel="sponsored">"#
    );
    assert_eq!(compound_html("span#x.a.b", "").unwrap(), r#"<span id="x" class="a b">"#);
    for not_built in ["div > a", "a:not(.b)", "*", "[x~=y]", "a,b"] {
        assert_eq!(compound_html(not_built, ""), None, "{not_built}");
    }
    assert_eq!(
        chain_html(r#".ob > .items > a[rel*="x"]"#).unwrap(),
        r#"<div class="ob"><div class="items"><a rel="x"></a></div></div>"#
    );
    assert_eq!(chain_html(".ob .items"), None);
}

#[test]
fn test_hosts_not_fit_for_a_report_are_skipped() {
    assert!(!found().values().any(|c| c["host"] == "xxxtube.example"));
    assert!(!cases("xxxtube.example##.card:has-text(Advert)\n").contains_key("has-text"));
}

#[test]
fn test_a_kind_without_a_usable_rule_is_left_out() {
    assert!(cases("||ads.example^\nnews.example##.ad\n").is_empty());
}

#[test]
fn test_the_style_case_starts_from_another_value() {
    let found = cases("wall.example##.content:style(display: inline !important)\n");
    let style = &found["style"];
    assert_eq!(
        (&style["value"], &style["initial"]),
        (&json!("inline"), &json!("block"))
    );
}

#[test]
fn test_hosts_of_all_cases() {
    let mut want = vec![
        "blog.example",
        "files.example",
        "games.example",
        "news.example",
        "shop.example",
        "paper.example",
        PARAM_HOST,
        PERMISSIONS_HOST,
        "rec.example",
        "video.example",
        "wall.example",
    ];
    want.sort();
    assert_eq!(hosts(&found()), want);
}

// --- PageTests ---

#[test]
fn test_every_case_has_a_page_that_reports() {
    for (kind, case) in found() {
        let kind = kind.to_string_lossy();
        let html = page_html(&kind, &case).unwrap();
        assert!(html.contains(&format!("/result/{kind}")), "{kind}");
        assert!(html.starts_with("<!doctype html>"), "{kind}");
    }
}

#[test]
fn test_the_has_text_page_has_an_element_with_the_text_and_one_without() {
    let html = page_html("has-text", &found()["has-text"]).unwrap();
    assert!(html.contains(r#"<div class="card" data-check="yes">Sponsored</div>"#));
    assert!(html.contains(r#"<div class="card" data-check="no">plain words</div>"#));
}

#[test]
fn test_the_upward_page_nests_the_element_one_level_deeper_than_the_rule_climbs() {
    let html = page_html("upward", &found()["upward"]).unwrap();
    assert_eq!(html.matches("data-level=\"").count(), 4);
    assert!(html.contains(r#"<div id="ad-top" data-check="start">"#));
}

#[test]
fn test_the_removeparam_page_asks_with_the_parameter_in_every_way() {
    let html = page_html("removeparam", &found()["removeparam"]).unwrap();
    for path in [
        "/data.json?_hsenc=abc&keep=1",
        "/shape.gif?_hsenc=abc&keep=1",
        "/inner.html?_hsenc=abc&keep=1",
    ] {
        assert!(html.contains(path), "{path}");
    }
}

#[test]
fn test_the_shadow_page_has_an_open_a_closed_and_a_plain_widget() {
    let html = page_html("shadow", &found()["shadow"]).unwrap();
    assert!(html.contains("mode: 'open'"));
    assert!(html.contains("mode: 'closed'"));
    assert!(html.contains(r#"<a data-adv-id=\"1\" rel=\"sponsored\"></a>"#));
    assert_eq!(html.matches("attachShadow").count(), 1);
    assert!(html.contains("marked(q('closed'))"));
}

#[test]
fn test_the_method_page_asks_both_ways() {
    let html = page_html("method", &found()["method"]).unwrap();
    assert!(html.contains("fetch('/api/rec', {method: 'POST'"));
    assert!(html.contains("fetch('/api/rec')"));
}

#[test]
fn test_the_permissions_pages_ask_about_every_feature() {
    for kind in ["permissions", "permissions-kept"] {
        let html = page_html(kind, &found()[kind]).unwrap();
        assert!(html.contains(r#"["idle-detection", "browsing-topics"]"#), "{kind}");
        assert!(html.contains("allowsFeature"), "{kind}");
    }
}

#[test]
fn test_the_permissions_page_comes_with_the_sites_own_header() {
    // the site says the features are its own to use: the rules must win over that
    let c = found();
    assert_eq!(
        page_headers("permissions", &c["permissions"]),
        vec![(
            "Permissions-Policy".to_string(),
            "idle-detection=(self), browsing-topics=(self)".to_string()
        )]
    );
    for kind in ["permissions-kept", "csp", "remove"] {
        assert!(page_headers(kind, &c[kind]).is_empty(), "{kind}");
    }
}

#[test]
fn test_the_parent_page_frames_what_applies_inside_a_frame() {
    let c = found();
    let html = parent_html(&c);
    for host in ["news.example", "games.example", "shop.example", "video.example"] {
        assert!(html.contains(&format!("src=\"http://{host}/")), "{host}");
    }
    assert!(!html.contains(PARAM_HOST)); // the removeparam page brings its own frame
                                         // the permissions rules leave pages on this PC alone, and the parent page is one
    assert!(!html.contains(PERMISSIONS_HOST));
    assert!(html.contains(r#"src="http://paper.example/shadow.html""#));
    assert_eq!(html.matches("<iframe").count(), 8);
    // a csp rule that goes by the page's site does not apply to a frame of another page
    let mut by_domain = c.clone();
    by_domain.insert(
        "csp".into(),
        json!({"host": "file.example", "policy": "worker-src 'none'", "by_address": false}),
    );
    assert!(!parent_html(&by_domain).contains("file.example"));
}

// --- ProblemTests ---

fn good(kind: &str) -> Value {
    match kind {
        "has-text" => json!({"yes": true, "no": false}),
        "upward" => json!({"target": true, "above": false}),
        "remove" => json!({"present": false}),
        "remove-class" | "remove-attr" => json!({"has": false}),
        "style" => json!({"value": "block"}),
        "removeparam" => json!({"search": "?keep=1", "seen": {"/clean.html": "keep=1", "/data.json": "keep=1",
                                                              "/inner.html": "keep=1", "/shape.gif": "_hsenc=abc&keep=1"}}),
        "csp" => {
            json!({"worker": "refused", "violations": [{"directive": "worker-src", "policy": "worker-src 'none'"}]})
        }
        "method" => json!({"post": "blocked", "get": "loaded"}),
        "shadow" => json!({"open": true, "closed": true, "plain": false}),
        "permissions" => json!({"known": features(), "allowed": []}),
        _ => json!({"known": features(), "allowed": ["browsing-topics"]}),
    }
}

fn untouched(kind: &str) -> Value {
    let dirty = "_hsenc=abc&keep=1";
    match kind {
        "has-text" => json!({"yes": false, "no": false}),
        "upward" => json!({"target": false, "above": false}),
        "remove" => json!({"present": true}),
        "remove-class" | "remove-attr" => json!({"has": true}),
        "style" => json!({"value": "inline"}),
        "removeparam" => json!({"search": format!("?{dirty}"), "seen": {"/clean.html": dirty, "/data.json": dirty,
                                                                       "/inner.html": dirty, "/shape.gif": dirty}}),
        "csp" => json!({"worker": "started", "violations": []}),
        "method" => json!({"post": "loaded", "get": "loaded"}),
        "shadow" => json!({"open": false, "closed": false, "plain": false}),
        _ => json!({"known": features(), "allowed": features()}),
    }
}

#[test]
fn test_with_blocking_on_every_rule_must_have_acted() {
    for (kind, case) in found() {
        let kind = kind.to_string_lossy();
        assert_eq!(
            problems("native", &kind, &case, Some(&good(&kind))).unwrap(),
            Vec::<String>::new(),
            "{kind}"
        );
        assert!(
            !problems("native", &kind, &case, Some(&untouched(&kind)))
                .unwrap()
                .is_empty(),
            "{kind}"
        );
    }
}

#[test]
fn test_with_blocking_off_nothing_may_be_touched() {
    for mode in ["control", "site-off"] {
        for (kind, case) in found() {
            let kind = kind.to_string_lossy();
            assert!(
                problems(mode, &kind, &case, Some(&untouched(&kind)))
                    .unwrap()
                    .is_empty(),
                "{kind}"
            );
            assert!(
                !problems(mode, &kind, &case, Some(&good(&kind))).unwrap().is_empty(),
                "{kind}"
            );
        }
    }
}

#[test]
fn test_no_result_is_a_problem() {
    for (kind, case) in found() {
        let kind = kind.to_string_lossy();
        assert_eq!(
            problems("native", &kind, &case, None).unwrap(),
            vec!["the page gave no result"]
        );
    }
}

#[test]
fn test_has_text_must_leave_the_element_without_the_text() {
    let found = problems(
        "native",
        "has-text",
        &found()["has-text"],
        Some(&json!({"yes": true, "no": true})),
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("without the text"));
}

#[test]
fn test_upward_must_stop_at_the_level_the_rule_names() {
    let found = problems(
        "native",
        "upward",
        &found()["upward"],
        Some(&json!({"target": true, "above": true})),
    )
    .unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn test_removeparam_is_judged_request_by_request() {
    let case = &found()["removeparam"];
    let mut result = good("removeparam");
    result["seen"]["/data.json"] = json!("_hsenc=abc&keep=1");
    let found = problems("native", "removeparam", case, Some(&result)).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/data.json"));
    // an image is not a document, a frame or a fetch: its address must stay
    let mut result = good("removeparam");
    result["seen"]["/shape.gif"] = json!("keep=1");
    assert_eq!(problems("native", "removeparam", case, Some(&result)).unwrap().len(), 1);
    // the page itself must see the clean address too
    let mut result = good("removeparam");
    result["search"] = json!("?_hsenc=abc&keep=1");
    assert_eq!(problems("native", "removeparam", case, Some(&result)).unwrap().len(), 1);
}

#[test]
fn test_csp_needs_a_violation_of_the_rules_own_policy() {
    let other =
        json!({"worker": "refused", "violations": [{"directive": "worker-src", "policy": "worker-src 'self'"}]});
    assert!(!problems("native", "csp", &found()["csp"], Some(&other))
        .unwrap()
        .is_empty());
}

#[test]
fn test_a_rule_for_one_method_must_leave_the_other_alone() {
    let case = &found()["method"];
    let found = problems(
        "native",
        "method",
        case,
        Some(&json!({"post": "blocked", "get": "blocked"})),
    )
    .unwrap();
    assert_eq!(found, vec!["a request with GET was stopped"]);
    let found = problems("native", "method", case, Some(&json!({"post": "loaded"}))).unwrap();
    assert_eq!(found.len(), 2);
}

#[test]
fn test_a_closed_shadow_tree_counts_as_much_as_an_open_one() {
    let case = &found()["shadow"];
    let found = problems(
        "native",
        "shadow",
        case,
        Some(&json!({"open": true, "closed": false, "plain": false})),
    )
    .unwrap();
    assert_eq!(found, vec!["the widget whose shadow tree is closed is not marked"]);
    let found = problems(
        "native",
        "shadow",
        case,
        Some(&json!({"open": true, "closed": true, "plain": true})),
    )
    .unwrap();
    assert_eq!(found, vec!["the widget without the sponsored link is marked"]);
}

#[test]
fn test_permissions_are_judged_feature_by_feature() {
    let case = &found()["permissions"];
    let one = json!({"known": features(), "allowed": ["idle-detection"]});
    assert_eq!(
        problems("native", "permissions", case, Some(&one)).unwrap(),
        vec!["idle-detection is still allowed"]
    );
    let found = problems("control", "permissions", case, Some(&one)).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("browsing-topics is switched off"));
    // a feature this browser does not have cannot be on or off
    let only_one = json!({"known": ["idle-detection"], "allowed": []});
    assert!(problems("native", "permissions", case, Some(&only_one))
        .unwrap()
        .is_empty());
    // with none of them there is nothing to see, and that is a problem
    for mode in ["native", "control"] {
        let found = problems(mode, "permissions", case, Some(&json!({"known": [], "allowed": []}))).unwrap();
        assert_eq!(found.len(), 1, "{mode}");
        assert!(found[0].contains("knows none"), "{mode}");
    }
}

#[test]
fn test_an_exception_keeps_its_feature_and_only_that() {
    let case = &found()["permissions-kept"];
    let found = problems(
        "native",
        "permissions-kept",
        case,
        Some(&json!({"known": features(), "allowed": []})),
    )
    .unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("exception"));
    let found = problems(
        "native",
        "permissions-kept",
        case,
        Some(&json!({"known": features(), "allowed": features()})),
    )
    .unwrap();
    assert_eq!(found, vec!["idle-detection is still allowed"]);
}

#[test]
fn test_what_the_run_with_blocking_off_cannot_show_is_not_judged() {
    let c = found();
    let kept = &c["permissions-kept"];
    assert!(!judgeable("remove", &c["remove"], None).unwrap());
    assert!(judgeable("remove", &c["remove"], Some(&json!({"present": true}))).unwrap());
    assert!(judgeable(
        "permissions-kept",
        kept,
        Some(&json!({"known": features(), "allowed": features()}))
    )
    .unwrap());
    // the browser does not have the feature the exception is about
    assert!(!judgeable(
        "permissions-kept",
        kept,
        Some(&json!({"known": ["idle-detection"], "allowed": []}))
    )
    .unwrap());
    // the plain permissions case stays in: a browser without any of the features fails it
    assert!(judgeable(
        "permissions",
        &c["permissions"],
        Some(&json!({"known": [], "allowed": []}))
    )
    .unwrap());
}

#[test]
fn test_an_unknown_mode_is_an_error() {
    let found = problems("other", "remove", &found()["remove"], Some(&json!({"present": true})));
    assert_eq!(found.unwrap_err(), thoron_qa::Error::Value("other".into()));
}

// --- RunnerTests ---

#[test]
fn test_the_battery_hides_an_element_inside_a_shadow_tree() {
    let filters = runner_filters();
    let shadow: Vec<&Value> = filters
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["t"].as_array().unwrap().iter().any(|t| t[0] == "shadow"))
        .collect();
    assert_eq!(shadow.len(), 1);
    assert_eq!(shadow[0]["a"], json!(["mark", "m23", "display:none!important"]));
    assert!(RUNNER_HTML.contains("attachShadow"));
    assert_eq!(runner_state()["shadow"], "none");
}

#[test]
fn test_comment_lines_are_taken_out_as_the_engine_does() {
    let source = "// header\n(function(filters) {\n  // inside\n  return filters.length;  // kept\n})\n";
    assert_eq!(
        runner_code(source),
        "(function(filters) {\n  return filters.length;  // kept\n})"
    );
}

#[test]
fn test_every_filter_of_the_battery_has_its_own_mark_and_an_expectation() {
    let marks: Vec<String> = runner_filters()
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["a"][0] == "mark")
        .map(|f| f["a"][1].as_str().unwrap().to_string())
        .collect();
    let unique: std::collections::BTreeSet<&String> = marks.iter().collect();
    assert_eq!(marks.len(), unique.len());
    let mut expected: std::collections::BTreeSet<String> = runner_expect()
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.to_string_lossy())
        .collect();
    expected.extend(
        runner_expect_not_only()
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.to_string_lossy()),
    );
    let marks: std::collections::BTreeSet<String> = marks.into_iter().collect();
    assert_eq!(marks, expected);
    assert!(runner_expect_later()
        .as_object()
        .unwrap()
        .keys()
        .all(|k| marks.contains(&k.to_string_lossy())));
}

#[test]
fn test_marks_are_compared_as_sets() {
    let expect = json!({"m1": ["a", "b"], "m2": []});
    assert!(runner_problems(&expect, &json!({"m1": ["b", "a"], "m2": []}))
        .unwrap()
        .is_empty());
    let found = runner_problems(&expect, &json!({"m1": ["a"], "m2": ["x"]})).unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0].contains("m1"));
    assert_eq!(runner_problems(&expect, &json!({})).unwrap().len(), 1); // m1 missing; m2 expects nothing
}

/// Marks and results a page never gives, judged as Python 3.12 judged them (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let expect = json!({"a": ["x"]});
    let marks = |got: Value| runner_problems(&expect, &got).map_err(|e| e.line());
    assert_eq!(
        marks(json!([])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        marks(json!({"a": 5})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        marks(json!({"a": [[1]]})),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(marks(json!({"a": "x"})), Ok(vec![]));
    assert_eq!(
        marks(json!({"a": [1, "b"]})),
        Err("TypeError: '<' not supported between instances of 'str' and 'int'".into())
    );
    let csp = json!({"policy": "worker-src none"});
    let judged =
        |kind: &str, case: &Value, result: Value| problems("native", kind, case, Some(&result)).map_err(|e| e.line());
    assert_eq!(
        judged("csp", &csp, json!({"violations": 5})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        judged("csp", &csp, json!({"violations": [{"directive": "img"}, "x"]})),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        judged("csp", &csp, json!({"violations": [{"directive": "worker-src"}]})),
        Ok(vec![
            "nothing was refused under the rule's policy 'worker-src none': {'violations': [{'directive': 'worker-src'}]}"
                .to_string()
        ])
    );
    let perm = json!({"features": ["camera", "geolocation"], "kept": "camera"});
    let not_iterable = || Err("TypeError: argument of type 'int' is not iterable".to_string());
    assert_eq!(judged("permissions", &perm, json!({"known": 5})), not_iterable());
    assert_eq!(
        judged(
            "permissions",
            &perm,
            json!({"known": ["camera", "geolocation"], "allowed": 5})
        ),
        not_iterable()
    );
    // `in` on a text is Python's substring test
    assert_eq!(
        judged(
            "permissions",
            &perm,
            json!({"known": "camera geolocation", "allowed": "geolocation"})
        ),
        Ok(vec![
            "camera is switched off though the exception keeps it".to_string(),
            "geolocation is still allowed".to_string()
        ])
    );
    assert_eq!(
        judgeable("permissions-kept", &perm, Some(&json!({"known": 5}))).map_err(|e| e.line()),
        Err("TypeError: argument of type 'int' is not iterable".to_string())
    );
}
