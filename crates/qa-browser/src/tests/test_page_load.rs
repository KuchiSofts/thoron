// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser page-load` (ROADMAP Q.11): the archive, the summaries and the release gate,
//! without a browser or the network.

use super::Temp;
use crate::page_load as pl;
use thoron_common::pyjson::{self, json, Map, Value};

fn headers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect()
}

#[test]
fn test_the_archive_keeps_responses_and_finds_them_again() {
    let t = Temp::new("page-load-archive");
    let mut archive = pl::Archive::new(&t.0);
    let page = "https://example.com/news?id=7";
    archive
        .add(
            "GET",
            page,
            200,
            &headers(&[
                ("Content-Type", "text/html"),
                ("Content-Encoding", "br"),
                ("content-length", "9"),
            ]),
            Some(b"<p>hi</p>"),
        )
        .unwrap();
    archive
        .add(
            "GET",
            "https://example.com/old",
            301,
            &headers(&[("Location", "/new")]),
            None,
        )
        .unwrap();
    // a second answer for the same address is kept but never replayed
    archive.add("GET", page, 200, &[], Some(b"other")).unwrap();
    archive.save().unwrap();

    let read = pl::Archive::load(&t.0).unwrap();
    assert_eq!(read.entries.len(), 3);
    let found = read.find("GET", "https://example.com/news?id=7#top").unwrap();
    assert_eq!(found.status, 200);
    // the body is decoded, so the headers of the bytes on the wire are left out
    assert_eq!(found.headers, headers(&[("Content-Type", "text/html")]));
    assert_eq!(read.body(found).unwrap(), b"<p>hi</p>");
    // a page that adds a time to a request is still answered
    assert_eq!(
        read.find("GET", "https://example.com/news?id=7&t=1734").unwrap().status,
        200
    );
    let moved = read.find("GET", "https://example.com/old").unwrap();
    assert_eq!((moved.status, moved.body.clone()), (301, None));
    assert!(read.body(moved).unwrap().is_empty());
    assert!(read.find("POST", page).is_none());
    assert!(read.find("GET", "https://example.org/").is_none());
}

#[test]
fn test_no_archive_is_said_plainly() {
    let t = Temp::new("page-load-none");
    let Err(e) = pl::Archive::load(&t.0) else {
        panic!("an empty folder is no archive")
    };
    assert!(e.to_string().contains("no archive here"), "{e}");
}

#[test]
fn test_the_list_of_pages_leaves_out_comments_and_empty_lines() {
    assert_eq!(
        pl::read_sites("# news\nhttps://a.example/\n\n  https://b.example/x  \n#https://c.example/\n"),
        vec!["https://a.example/", "https://b.example/x"]
    );
}

#[test]
fn test_a_measurement_is_read_from_the_page() {
    assert_eq!(
        pl::load_of(r#"{"fcp": 120.5, "lcp": 300, "load": 410.25}"#),
        Some(pl::Load {
            fcp: 120.5,
            lcp: 300.0,
            load: 410.25
        })
    );
    assert_eq!(pl::load_of("not json"), None);
}

fn run_with(label: &str, cold_lcps: &[f64]) -> Value {
    let mut sites = Map::new();
    for (i, lcp) in cold_lcps.iter().enumerate() {
        let loads = [pl::Load {
            fcp: lcp / 2.0,
            lcp: *lcp,
            load: lcp + 100.0,
        }];
        let mut site = Map::new();
        site.insert("cold".into(), Value::Map(pl::medians(&loads)));
        sites.insert(format!("https://{i}.example/").as_str().into(), Value::Map(site));
    }
    let mut b = Map::new();
    b.insert("summary".into(), Value::Map(pl::summary(&sites)));
    b.insert("missing_responses".into(), json!(0));
    b.insert("sites".into(), Value::Map(sites));
    let mut browsers = Map::new();
    browsers.insert(label.into(), Value::Map(b));
    json!({"mode": "replay", "runs": 1, "pages": cold_lcps.len(), "browsers": Value::Map(browsers)})
}

#[test]
fn test_the_summary_is_the_median_of_the_pages() {
    let run = run_with("Thoron", &[100.0, 300.0, 200.0]);
    assert_eq!(pl::cold_lcp(&run, None), Some(200.0));
    assert_eq!(pl::cold_lcp(&run, Some("Thoron")), Some(200.0));
    assert_eq!(pl::cold_lcp(&run, Some("Chrome")), None);
    let report = pl::report_of(&run);
    assert!(
        report.contains("| Thoron | 100 | 200 | 300 | - | - | - | 0 |"),
        "{report}"
    );
}

#[test]
fn test_the_gate_refuses_more_than_the_limit_slower() {
    let before = run_with("Thoron", &[1000.0]);
    assert!(pl::compare(&run_with("Thoron", &[1050.0]), &before, None, 5.0).is_empty());
    assert!(pl::compare(&run_with("Thoron", &[900.0]), &before, None, 5.0).is_empty());
    let slower = pl::compare(&run_with("Thoron", &[1060.0]), &before, None, 5.0);
    assert_eq!(slower.len(), 1);
    assert!(slower[0].contains("6.0 % slower"), "{slower:?}");
    let nothing = pl::compare(&pyjson::loads("{}").unwrap(), &before, None, 5.0);
    assert_eq!(nothing.len(), 1);
}
