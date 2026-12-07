// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-engine adblock-htmlfilter-check`.

use thoron_common::pyjson::json;

use crate::htmlfilter::*;

#[test]
fn test_html() {
    assert!(html_problems(&json!({"detector": null, "inPage": false, "kept": "x"})).is_empty());
    assert_eq!(
        html_problems(&json!({"detector": "thoron-detector", "inPage": true, "kept": null})).len(),
        2
    );
}

#[test]
fn test_stay_and_replace() {
    assert!(stay_problems("meta", "/meta.html", "/meta.html").is_empty());
    assert_eq!(stay_problems("meta", "/gone.html", "/meta.html").len(), 1);
    let new = json!({"kept": "thoronNewWord", "word": "thoronNewWord", "lib": "thoronNewWord"});
    assert!(replace_problems(&new).is_empty());
    let mut old = new.clone();
    old["lib"] = json!("thoronOldWord");
    assert_eq!(replace_problems(&old).len(), 1);
}

#[test]
fn test_logger_and_others() {
    let rows = json!(["##^script:has-text(thoron-detector)", "$replace=/thoronOldWord/"]);
    assert!(logger_problems(&rows).is_empty());
    assert_eq!(logger_problems(&json!([])).len(), 2);
    assert!(other_problems(
        "other",
        &json!({"detector": "thoron-detector", "kept": "thoronOldWord"})
    )
    .is_empty());
    assert_eq!(
        other_problems("other", &json!({"detector": null, "kept": "thoronOldWord"})).len(),
        1
    );
}

#[test]
fn test_structure() {
    let gone = json!({"structured": null, "gtm": null});
    let ran = json!({"structured": "thoron-structure", "gtm": "thoron-gtm"});
    assert!(structure_problems(&gone, &ran).is_empty());
    assert_eq!(structure_problems(&ran, &gone).len(), 4);
    assert!(RECIPES.contains("href=\"/recipes/1\""));
}

#[test]
fn test_the_rules_and_pages() {
    assert!(MY_FILTERS.contains(&format!("{SPARED}#@#^script:has-text(thoron-detector)")));
    assert!(PAGE.contains("thoron-detector"));
    assert!(META_PAGE.contains("http-equiv=\"refresh\""));
}
