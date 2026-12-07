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
    assert_eq!(lc::rows_problems(&rows, "ads.example"), Vec::<String>::new());
}

#[test]
fn test_a_missing_or_wrong_kind_is_named() {
    let rows = [json!({"kind": "allowed", "url": "http://ads.example/ad.png", "button": "Block"})];
    assert_eq!(lc::rows_problems(&rows, "ads.example").len(), 2);
}

#[test]
fn test_the_filter_shows_one_kind() {
    assert_eq!(lc::filter_problems(&[json!({"kind": "allowed"})]), Vec::<String>::new());
    assert_eq!(
        lc::filter_problems(&[json!({"kind": "allowed"}), json!({"kind": "blocked"})]).len(),
        1
    );
    assert_eq!(lc::filter_problems(&[]).len(), 1);
    assert_eq!(
        lc::filter_problems(&[json!({"kind": "allowed"}), json!({"kind": "blocked"})]),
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

fn rows(urls_and_parties: &[(&str, &str)]) -> Vec<Value> {
    urls_and_parties
        .iter()
        .map(|(u, p)| json!({"kind": "allowed", "url": u, "party": p, "button": ""}))
        .collect()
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
        lc::party_problems(&rows(&[ad, plain]), &rows(&[first]), "ads.example"),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad]), &rows(&[first]), "ads.example").len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain, (lc::FIRST, "")]), &rows(&[first]), "ads.example").len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain]), &rows(&[ad]), "ads.example").len(),
        1
    );
    assert_eq!(
        lc::party_problems(&rows(&[ad, plain]), &rows(&[ad]), "ads.example"),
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
        lc::words_problems(&rows(&[ad, first]), &rows(&[first]), "ads.example"),
        Vec::<String>::new()
    );
    assert_eq!(
        lc::words_problems(&rows(&[ad, first, plain]), &rows(&[first]), "ads.example").len(),
        1
    );
    assert_eq!(lc::words_problems(&rows(&[ad]), &rows(&[ad]), "ads.example").len(), 2);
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
