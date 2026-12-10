// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-context-check`: native ad blocking, "Block element..." in the context
//! menu: the offline check (ROADMAP P5.41).

use thoron_common::pyjson::{json, Value};

use thoron_qa::uia::fake::{Node, World};
use thoron_qa::uia::{choose_menu_item, MENU_ITEM};

use super::{golden, repr};
use crate::adblock_context_check as cc;

fn texts(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// A made-up desktop with the test browser's context menu: its items (Chromium shows "..." as one character).
fn menu(items: &[&str]) -> World {
    let items = items
        .iter()
        .map(|name| Node::new("item").named(name).kind(MENU_ITEM).pid(7).invokable())
        .collect();
    World::new(vec![Node::new("menu").kind(50009).pid(7).with(items)])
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
    let world = menu(&["Back", "Block element\u{2026}"]);
    assert_eq!(choose_menu_item(&world, 7, cc::ITEM), "chosen");
    assert_eq!(world.log(), ["invoke Block element\u{2026}"]);
}

// NewItemsTests

#[test]
fn test_subscribe() {
    let asked = json!({"shown": true, "url": cc::LIST_URL});
    assert!(
        cc::subscribe_problems(&texts(&["Back", "Subscribe to filter list\u{2026}"]), &asked)
            .unwrap()
            .is_empty()
    );
    assert_eq!(cc::subscribe_problems(&texts(&["Back"]), &asked).unwrap().len(), 1);
    assert_eq!(
        cc::subscribe_problems(&texts(&["Subscribe to filter list"]), &json!({"shown": false}))
            .unwrap()
            .len(),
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
    let world = menu(&["Back", "Subscribe to filter list\u{2026}"]);
    assert_eq!(choose_menu_item(&world, 7, cc::SUBSCRIBE), "chosen");
    assert_eq!(world.log(), ["invoke Subscribe to filter list\u{2026}"]);
}

// LargeMediaTests

#[test]
fn test_the_item_lets_the_video_through() {
    let names = texts(&["Back", "Temporarily allow large media elements"]);
    let (f, t) = (json!(false), json!(true));
    assert!(cc::large_media_problems(
        &names,
        (&json!(1), &json!(0)),
        (
            &json!([f.clone(), t.clone()]),
            &json!([f.clone(), t.clone(), f.clone()])
        )
    )
    .unwrap()
    .is_empty());
    assert_eq!(
        cc::large_media_problems(&texts(&["Back"]), (&json!(1), &json!(0)), (&json!([]), &json!([])))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        cc::large_media_problems(
            &names,
            (&json!(1), &json!(1)),
            (&json!([f.clone(), t.clone()]), &json!([f, t]))
        )
        .unwrap()
        .len(),
        2
    );
    assert!(crate::texts::CONTEXT_PAGE.contains("src=\"/big.mp4\""));
}

// what the Python check gave

#[test]
fn test_the_texts_are_the_python_checks() {
    let t = json!(true);
    let all = [
        cc::subscribe_problems(&texts(&["Back"]), &json!({})).unwrap(),
        cc::subscribe_problems(
            &texts(&["Subscribe to filter list"]),
            &json!({"shown": true, "url": "x"}),
        )
        .unwrap(),
        cc::frame_problems(" a\n"),
        cc::large_media_problems(
            &texts(&["Temporarily allow large media"]),
            (&Value::Null, &json!(0)),
            (&json!([t.clone()]), &json!([t])),
        )
        .unwrap(),
        cc::off_problems(&texts(&["Block element..."])),
        cc::off_problems(&[]),
        cc::rule_problems("x\n", &Value::Null),
    ];
    let shown: Vec<String> = all.iter().map(|f| repr(f)).collect();
    assert_eq!(format!("[{}]", shown.join(", ")), golden::CONTEXT_PROBLEMS);
    // the item in a frame is the one whose name starts so, not the first "Block element"; none is "no item"
    let world = menu(&["Block element\u{2026}", "Block element in frame\u{2026}"]);
    assert_eq!(choose_menu_item(&world, 7, cc::IN_FRAME), "chosen");
    assert_eq!(world.log(), ["invoke Block element in frame\u{2026}"]);
    assert_eq!(choose_menu_item(&menu(&["Back"]), 7, cc::LARGE_MEDIA), "no item");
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

/// What the page and the logger never give, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    let sub = texts(&[cc::SUBSCRIBE]);
    assert_eq!(
        line(cc::subscribe_problems(&sub, &json!([]))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        cc::subscribe_problems(&sub, &json!({"shown": 1, "url": 5})).unwrap(),
        ["subscribe: the page does not ask about the list ({'shown': 1, 'url': 5})"]
    );
    let names = texts(&[&format!("{} x", cc::LARGE_MEDIA)]);
    let bars = (&json!(1), &json!(0));
    assert_eq!(
        line(cc::large_media_problems(&names, bars, (&Value::Null, &json!([])))),
        err("TypeError: object of type 'NoneType' has no len()")
    );
    assert_eq!(
        line(cc::large_media_problems(&names, bars, (&json!("ab"), &json!("abc")))),
        err("TypeError: must be str, not bool")
    );
    assert_eq!(
        cc::large_media_problems(&names, bars, (&json!([1]), &json!([1, true]))).unwrap(),
        ["large media: the video was not let through ([1] then [1, True])"]
    );
    assert_eq!(
        line(cc::large_media_problems(&names, bars, (&json!({}), &json!({"a": 1})))),
        err("AttributeError: 'dict' object has no attribute 'count'")
    );
}
