// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-theme-check`: native ad blocking, the theme of its pages: the offline
//! check (ROADMAP P5.59).

use std::collections::HashSet;

use thoron_common::pyjson::json;

use crate::adblock_theme_check as tc;

const LIGHT_TEXT: &str = "rgb(230, 230, 234)";
const DARK_TEXT: &str = "rgb(31, 31, 36)";

#[test]
fn test_a_page_is_told_by_its_text() {
    assert_eq!(tc::kind_of(LIGHT_TEXT).unwrap(), tc::DARK);
    assert_eq!(tc::kind_of(DARK_TEXT).unwrap(), tc::LIGHT);
    assert_eq!(tc::kind_of("rgba(255, 255, 255, 0.87)").unwrap(), tc::DARK);
    assert_eq!(tc::kind_of("color(srgb 0.12 0.12 0.14)").unwrap(), tc::LIGHT);
    assert_eq!(tc::kind_of("canvastext").unwrap(), "");
}

#[test]
fn test_as_wanted() {
    assert_eq!(
        tc::colour_problems(
            "dark",
            "menu",
            &json!({"theme": "dark", "text": LIGHT_TEXT}),
            tc::DARK,
            "dark"
        )
        .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        tc::colour_problems("auto", "menu", &json!({"theme": "", "text": DARK_TEXT}), tc::LIGHT, "").unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_what_differs_is_named() {
    let found = tc::colour_problems(
        "dark",
        "settings",
        &json!({"theme": "", "text": DARK_TEXT}),
        tc::DARK,
        "dark",
    )
    .unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0].contains("is light, not dark"));
    assert_eq!(
        found,
        [
            "dark: the settings is light, not dark ({'theme': '', 'text': 'rgb(31, 31, 36)'})",
            "dark: the settings was served with the theme '', not 'dark'"
        ]
    );
}

#[test]
fn test_the_pages() {
    let pages: HashSet<&str> = tc::PAGES.iter().map(|(name, _)| *name).collect();
    assert_eq!(pages, HashSet::from(["settings", "menu"]));
    assert!(tc::READ.contains("data-theme"));
    assert_eq!(
        tc::READ,
        "JSON.stringify({theme: document.documentElement.getAttribute('data-theme') || '', \
         text: getComputedStyle(document.body).color, browserDark: matchMedia('(prefers-color-scheme: dark)').matches})"
    );
}

#[test]
fn a_number_that_is_no_number_is_a_value_error() {
    assert!(tc::kind_of("rgb(1.2.3, 4, 5)").is_err());
}
