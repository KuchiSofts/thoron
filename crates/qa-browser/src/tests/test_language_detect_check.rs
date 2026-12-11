// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser language-detect-check`: a page's language is found without a download, the offline
//! check (ROADMAP S.15).

use crate::language_detect_check::{self as ld, Row};

fn row(path: &str, detected: &str, adopted: &str) -> Row {
    Row {
        url: format!("http://127.0.0.1:5000{path}"),
        declared: String::new(),
        detected: detected.into(),
        by: ld::BUILT_IN.into(),
        adopted: adopted.into(),
    }
}

fn rows_value(rows: &[Row]) -> thoron_common::pyjson::Value {
    thoron_common::pyjson::Value::List(rows.iter().map(Row::value).collect())
}

fn good() -> Vec<Row> {
    vec![
        row("/plain-fr", "fr - French", "fr - French"),
        row("/plain-en", "en - English", "en - English"),
        Row {
            declared: "es - Spanish".into(),
            ..row("/declared-es", "es - Spanish", "es - Spanish")
        },
    ]
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn test_a_page_says_its_language_or_not() {
    assert!(contains(&ld::page("es", "hola"), b"<html lang=\"es\">"));
    assert!(contains(&ld::page("", "hello"), b"<html><head>"));
    assert!(contains(&ld::page("", ld::FRENCH), "rivière".as_bytes()));
}

#[test]
fn test_the_pages() {
    let languages: std::collections::BTreeSet<&str> = ld::PAGES.iter().map(|(_, v)| v.2).collect();
    assert_eq!(languages, ["fr", "en", "es"].into_iter().collect());
    let declared: Vec<&str> = ld::PAGES
        .iter()
        .filter(|(_, v)| !v.0.is_empty())
        .map(|(p, _)| *p)
        .collect();
    assert_eq!(declared, ["/declared-es"]);
    for (_, (_, text, _)) in ld::PAGES {
        assert!(text.chars().count() > 300);
    }
}

#[test]
fn test_code() {
    assert_eq!(ld::code("fr - French"), "fr");
    assert_eq!(ld::code("pt-BR - Portuguese"), "pt");
    assert_eq!(ld::code(" EN "), "en");
    assert_eq!(ld::code(""), "");
}

#[test]
fn test_all_as_wanted() {
    assert_eq!(ld::plain_problems(&rows_value(&good())).unwrap(), Vec::<String>::new());
    assert_eq!(
        ld::declared_problems(&rows_value(&good())).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        ld::built_in_problems(&rows_value(&good())).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_a_language_not_found() {
    let all = good();
    let rows = [row("/plain-fr", "", "und - Unknown"), all[1].clone(), all[2].clone()];
    let found = ld::plain_problems(&rows_value(&rows)).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/plain-fr"));
}

#[test]
fn test_a_page_not_listed() {
    let all = good();
    assert_eq!(ld::plain_problems(&rows_value(&all[2..])).unwrap().len(), 2);
    assert_eq!(ld::declared_problems(&rows_value(&all[..2])).unwrap().len(), 1);
    assert_eq!(
        ld::built_in_problems(&rows_value(&[])).unwrap(),
        ["built-in: no detection was listed"]
    );
}

#[test]
fn test_the_declared_page() {
    let mut rows = good()[..2].to_vec();
    rows.push(Row {
        declared: "es - Spanish".into(),
        ..row("/declared-es", "es - Spanish", "en - English")
    });
    assert_eq!(ld::declared_problems(&rows_value(&rows)).unwrap().len(), 1);
}

#[test]
fn test_another_detector() {
    let mut rows = good()[..2].to_vec();
    rows.push(Row {
        by: "TFLite_v1".into(),
        ..row("/declared-es", "es - Spanish", "es - Spanish")
    });
    let found = ld::built_in_problems(&rows_value(&rows)).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("TFLite_v1"));
    // a row of another page (the internals page lists every tab) is not counted
    let other = Row {
        url: "https://example.com/".into(),
        ..Row::default()
    };
    let mut all = good();
    all.push(other);
    assert_eq!(ld::built_in_problems(&rows_value(&all)).unwrap(), Vec::<String>::new());
}

#[test]
fn test_the_last_row_of_a_page_counts() {
    let rows = [row("/plain-fr", "", ""), row("/plain-fr", "fr - French", "fr - French")];
    let rows = rows_value(&rows);
    let found = ld::row_for(&rows, "/plain-fr").unwrap().unwrap();
    assert_eq!(
        found.get("detected"),
        Some(&thoron_common::pyjson::json!("fr - French"))
    );
    assert!(ld::row_for(&rows, "/plain-en").unwrap().is_none());
}

/// What the internals page's script never gives, read as Python 3.12 read it (its words recorded).
#[test]
fn test_rows_of_another_shape_fail_as_python_failed() {
    use thoron_common::pyjson::json;
    let fails = |rows: thoron_common::pyjson::Value| ld::plain_problems(&rows).unwrap_err().line();
    assert_eq!(fails(json!(5)), "TypeError: 'int' object is not iterable");
    assert_eq!(
        fails(json!(["a"])),
        "AttributeError: 'str' object has no attribute 'get'"
    );
    assert_eq!(
        fails(json!({"a": 1})),
        "AttributeError: 'str' object has no attribute 'get'"
    );
    assert_eq!(
        fails(json!([{"url": 5}])),
        "AttributeError: 'int' object has no attribute 'split'"
    );
    assert_eq!(fails(json!([{"url": "/plain-fr"}])), "KeyError: 'detected'");
    assert_eq!(
        fails(json!([{"url": "/plain-fr", "detected": 1, "adopted": "fr"}])),
        "AttributeError: 'int' object has no attribute 'strip'"
    );
    assert_eq!(
        ld::shown(&json!([{"url": 1}])).unwrap_err().line(),
        "AttributeError: 'int' object has no attribute 'rsplit'"
    );
}
