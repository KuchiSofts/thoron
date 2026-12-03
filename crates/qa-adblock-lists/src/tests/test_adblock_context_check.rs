// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_context_check.py: native ad blocking, "Block element..." in the context menu: the
//! offline check (ROADMAP P5.41).

use serde_json::{json, Value};

use super::{golden, repr};
use crate::adblock_context_check as cc;

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// RuleTests

#[test]
fn test_a_rule_for_the_clicked_element_and_it_hidden() {
    assert!(cc::rule_problems(&format!("{}###promo-box\n", cc::PAGE_HOST), &json!("hidden")).is_empty());
}

#[test]
fn test_no_rule_or_still_shown() {
    let found = cc::rule_problems("", &json!("shown"));
    assert_eq!(found.len(), 2);
    assert_eq!(
        &cc::rule_problems("other.test###promo-box\n", &json!("hidden"))[0][..7],
        "no rule"
    );
}

#[test]
fn test_the_page_has_the_element_and_the_item_is_named() {
    assert!(crate::texts::CONTEXT_PAGE.contains("id=\"promo-box\""));
    assert!(cc::INVOKE.contains(cc::ITEM));
}

// NewItemsTests

#[test]
fn test_subscribe() {
    let asked = json!({"shown": true, "url": cc::LIST_URL});
    assert!(cc::subscribe_problems(&texts(&["Back", "Subscribe to filter list\u{2026}"]), &asked).is_empty());
    assert_eq!(cc::subscribe_problems(&texts(&["Back"]), &asked).len(), 1);
    assert_eq!(
        cc::subscribe_problems(&texts(&["Subscribe to filter list"]), &json!({"shown": false})).len(),
        1
    );
}

#[test]
fn test_frame() {
    assert!(cc::frame_problems(&format!("{}###in-frame\n", cc::FRAME_HOST)).is_empty());
    assert_eq!(cc::frame_problems(&format!("{}###in-frame\n", cc::PAGE_HOST)).len(), 1);
}

#[test]
fn test_the_page_has_the_link_and_the_frame() {
    let page = crate::texts::CONTEXT_PAGE;
    assert!(page.contains("href=\"abp:subscribe?location=https%3A%2F%2Flists.example%2Fcheck.txt"));
    assert!(page.contains(&format!("src=\"http://{}/frame.html\"", cc::FRAME_HOST)));
    assert!(crate::texts::CONTEXT_FRAME.contains("id=\"in-frame\""));
    assert!(cc::invoke_script(cc::SUBSCRIBE).contains("StartsWith('Subscribe to filter list')"));
}

// LargeMediaTests

#[test]
fn test_the_item_lets_the_video_through() {
    let names = texts(&["Back", "Temporarily allow large media elements"]);
    let (f, t) = (json!(false), json!(true));
    assert!(cc::large_media_problems(
        &names,
        (&json!(1), &json!(0)),
        (&[f.clone(), t.clone()], &[f.clone(), t.clone(), f.clone()])
    )
    .is_empty());
    assert_eq!(
        cc::large_media_problems(&texts(&["Back"]), (&json!(1), &json!(0)), (&[], &[])).len(),
        1
    );
    assert_eq!(
        cc::large_media_problems(&names, (&json!(1), &json!(1)), (&[f.clone(), t.clone()], &[f, t])).len(),
        2
    );
    assert!(crate::texts::CONTEXT_PAGE.contains("src=\"/big.mp4\""));
}

// what the Python check gave

#[test]
fn test_the_texts_are_the_python_checks() {
    let t = json!(true);
    let all = [
        cc::subscribe_problems(&texts(&["Back"]), &json!({})),
        cc::subscribe_problems(
            &texts(&["Subscribe to filter list"]),
            &json!({"shown": true, "url": "x"}),
        ),
        cc::frame_problems(" a\n"),
        cc::large_media_problems(
            &texts(&["Temporarily allow large media"]),
            (&Value::Null, &json!(0)),
            (std::slice::from_ref(&t), std::slice::from_ref(&t)),
        ),
        cc::off_problems(&texts(&["Block element..."])),
        cc::off_problems(&[]),
        cc::rule_problems("x\n", &Value::Null),
    ];
    let shown: Vec<String> = all.iter().map(|f| repr(f)).collect();
    assert_eq!(format!("[{}]", shown.join(", ")), golden::CONTEXT_PROBLEMS);
    assert_eq!(cc::invoke_script(cc::IN_FRAME), golden::CONTEXT_INVOKE_FRAME);
}

#[test]
fn test_the_server_hands_out_the_pages_and_the_video() {
    let server = cc::start_server().unwrap();
    let get = |host: &str, path: &str| {
        thoron_qa::http::fetch(
            "GET",
            &format!("http://127.0.0.1:{}{path}", server.port()),
            None,
            &[],
            10.0,
        )
        .map(|r| {
            (
                r.status,
                String::from_utf8_lossy(&r.body).into_owned(),
                r.body.len(),
                host.to_string(),
            )
        })
        .unwrap()
    };
    assert!(get("x", "/page.html").1.contains("Thoron context menu check"));
    assert!(get("x", "/warm.html").1.contains("warm-up"));
    assert_eq!(get("x", "/big.mp4").2, cc::VIDEO_BYTES);
}
