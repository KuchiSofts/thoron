// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-logger-check`: native ad blocking, the logger: the offline check (ROADMAP
//! P5.42).

use thoron_common::pyjson::{json, Value};

use crate::adblock_logger_check as lc;

#[test]
fn test_both_images_in_their_kind() {
    let rows = [
        json!({"kind": "blocked", "url": "http://ads.example/ad.png", "button": "Allow"}),
        json!({"kind": "allowed", "url": format!("http://{}/pic.png", lc::PLAIN_HOST), "button": "Block"}),
    ];
    assert_eq!(lc::rows_problems(&rows, "ads.example").unwrap(), Vec::<String>::new());
}

#[test]
fn test_a_missing_or_wrong_kind_is_named() {
    let rows = [json!({"kind": "allowed", "url": "http://ads.example/ad.png", "button": "Block"})];
    assert_eq!(lc::rows_problems(&rows, "ads.example").unwrap().len(), 2);
}

#[test]
fn test_the_filter_shows_one_kind() {
    assert_eq!(
        lc::filter_problems(&[json!({"kind": "allowed"})]).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::filter_problems(&[json!({"kind": "allowed"}), json!({"kind": "blocked"})])
            .unwrap()
            .len(),
        1
    );
    assert_eq!(lc::filter_problems(&[]).unwrap().len(), 1);
    assert_eq!(
        lc::filter_problems(&[json!({"kind": "allowed"}), json!({"kind": "blocked"})]).unwrap(),
        ["filter: 'Let through' shows ['allowed', 'blocked']"]
    );
}

#[test]
fn test_why_names_the_rule() {
    assert_eq!(
        lc::why_problems("blocked", "Blocked by ||ads.example^ (EasyList)", "ads.example"),
        Vec::<String>::new()
    );
    let allowed = format!("Let through by @@||ads.example^$domain={} (My filters)", lc::PAGE_HOST);
    assert_eq!(
        lc::why_problems("allowed", &allowed, "ads.example"),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::why_problems(
            "allowed",
            &format!("{allowed}, which wins over ||ads.example^ (EasyList)"),
            "ads.example"
        ),
        Vec::<String>::new()
    );
    for (step, text) in [
        ("blocked", "Looking it up..."),
        ("blocked", "Blocked by a rule that is not in the lists"),
        ("allowed", "No rule matched"),
    ] {
        assert_eq!(lc::why_problems(step, text, "ads.example").len(), 1, "{text}");
    }
}

#[test]
fn test_the_page() {
    let html = lc::page_html("ads.example");
    assert!(html.contains("src=\"http://ads.example/ad.png\""));
    assert!(html.contains(&format!("src=\"http://{}/pic.png\"", lc::PLAIN_HOST)));
    assert!(html.contains("src=\"/first.png\""));
}

fn rows(urls_and_parties: &[(&str, &str)]) -> Value {
    Value::List(
        urls_and_parties
            .iter()
            .map(|(u, p)| json!({"kind": "allowed", "url": u, "party": p, "button": ""}))
            .collect(),
    )
}

#[test]
fn test_party() {
    let plain_url = format!("http://{}/pic.png", lc::PLAIN_HOST);
    let (ad, plain, first) = (
        ("http://ads.example/ad.png", "3p"),
        (plain_url.as_str(), "3p"),
        (lc::FIRST, ""),
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain]), &rows(&[first]), "ads.example").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad]), &rows(&[first]), "ads.example")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain, (lc::FIRST, "")]), &rows(&[first]), "ads.example")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain]), &rows(&[ad]), "ads.example")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain]), &rows(&[ad]), "ads.example").unwrap(),
        ["party: 'First party' shows [('http://ads.example/ad.png', '3p')]"]
    );
}

#[test]
fn test_words() {
    let plain_url = format!("http://{}/pic.png", lc::PLAIN_HOST);
    let (ad, plain, first) = (
        ("http://ads.example/ad.png", "3p"),
        (plain_url.as_str(), "3p"),
        (lc::FIRST, ""),
    );
    assert_eq!(
        lc::words_problems(&rows(&[ad, first]), &rows(&[first]), "ads.example").unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::words_problems(&rows(&[ad, first, plain]), &rows(&[first]), "ads.example")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        lc::words_problems(&rows(&[ad]), &rows(&[ad]), "ads.example")
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn test_the_scripts() {
    assert!(lc::show("log-filter", "png").contains("new Event(\"input\")"));
    assert!(lc::show("log-party", "third").contains("new Event(\"change\")"));
    assert_eq!(lc::FIRST, format!("http://{}/first.png", lc::PAGE_HOST));
    assert!(lc::choose_tab().contains("o.textContent.includes(\"Thoron logger check\")"));
    assert_eq!(
        lc::why_row("blocked", "//a/ad.png", "X"),
        "(() => { const tr = Array.from(document.querySelectorAll('#log-rows tr')).find((t) =>\n  \
         t.className === \"blocked\" && t.querySelector('td.url').firstChild.textContent.includes(\"//a/ad.png\"));\n  \
         if (!tr) return null;\n  X })()"
    );
}

/// What the logger never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_rows_of_another_shape_end_as_python_ended() {
    use crate::adblock_logger_check::{filter_problems, rows_problems};
    use thoron_common::pyjson::json;
    let rows = |r: thoron_common::pyjson::Value| -> Vec<thoron_common::pyjson::Value> { r.into_list().unwrap() };
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    assert_eq!(
        line(rows_problems(&rows(json!([null])), "ads.example")),
        Err("TypeError: 'NoneType' object is not subscriptable".into())
    );
    assert_eq!(
        line(rows_problems(&rows(json!(["ab"])), "ads.example")),
        Err("TypeError: string indices must be integers, not 'str'".into())
    );
    assert_eq!(
        line(rows_problems(
            &rows(json!([{"kind": "blocked", "url": 5}])),
            "ads.example"
        )),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        filter_problems(&rows(json!([{"kind": "blocked", "url": 5}]))).unwrap(),
        ["filter: 'Let through' shows ['blocked']"]
    );
    assert_eq!(
        line(filter_problems(&rows(json!([null])))),
        Err("TypeError: 'NoneType' object is not subscriptable".into())
    );
}
