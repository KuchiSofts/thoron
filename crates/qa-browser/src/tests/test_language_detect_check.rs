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
    assert_eq!(ld::plain_problems(&good()), Vec::<String>::new());
    assert_eq!(ld::declared_problems(&good()), Vec::<String>::new());
    assert_eq!(ld::built_in_problems(&good()), Vec::<String>::new());
}

#[test]
fn test_a_language_not_found() {
    let all = good();
    let rows = [row("/plain-fr", "", "und - Unknown"), all[1].clone(), all[2].clone()];
    let found = ld::plain_problems(&rows);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("/plain-fr"));
}

#[test]
fn test_a_page_not_listed() {
    let all = good();
    assert_eq!(ld::plain_problems(&all[2..]).len(), 2);
    assert_eq!(ld::declared_problems(&all[..2]).len(), 1);
    assert_eq!(ld::built_in_problems(&[]), ["built-in: no detection was listed"]);
}

#[test]
fn test_the_declared_page() {
    let mut rows = good()[..2].to_vec();
    rows.push(Row {
        declared: "es - Spanish".into(),
        ..row("/declared-es", "es - Spanish", "en - English")
    });
    assert_eq!(ld::declared_problems(&rows).len(), 1);
}

#[test]
fn test_another_detector() {
    let mut rows = good()[..2].to_vec();
    rows.push(Row {
        by: "TFLite_v1".into(),
        ..row("/declared-es", "es - Spanish", "es - Spanish")
    });
    let found = ld::built_in_problems(&rows);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("TFLite_v1"));
    // a row of another page (the internals page lists every tab) is not counted
    let other = Row {
        url: "https://example.com/".into(),
        ..Row::default()
    };
    let mut all = good();
    all.push(other);
    assert_eq!(ld::built_in_problems(&all), Vec::<String>::new());
}

#[test]
fn test_the_last_row_of_a_page_counts() {
    let rows = [row("/plain-fr", "", ""), row("/plain-fr", "fr - French", "fr - French")];
    assert_eq!(ld::row_for(&rows, "/plain-fr").unwrap().detected, "fr - French");
    assert!(ld::row_for(&rows, "/plain-en").is_none());
}
