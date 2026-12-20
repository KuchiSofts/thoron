// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser page-load` (ROADMAP Q.11): the archive, the summaries and the release gate,
//! without a browser or the network.

use super::Temp;
use crate::page_load as pl;
use thoron_common::pyjson::{self, Map, Value};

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
            load: 410.25,
            hidden: false,
        })
    );
    assert_eq!(pl::load_of("not json"), None);
}

#[test]
fn test_a_load_of_a_hidden_page_is_not_counted() {
    // a page that was hidden paints nothing: its load ends, with no paint to report
    let hidden = pl::load_of(r#"{"fcp": 0, "lcp": 0, "load": 142.6, "hidden": 1}"#).unwrap();
    assert!(hidden.hidden);
    let why = pl::not_shown("https://example.org/", &hidden).unwrap();
    assert!(
        why.starts_with("https://example.org/ was hidden while it loaded"),
        "{why}"
    );
    // a page that was shown all along is a measurement, also when it reports no largest paint
    let shown = pl::load_of(r#"{"fcp": 0, "lcp": 0, "load": 142.6, "hidden": 0}"#).unwrap();
    assert_eq!(pl::not_shown("https://example.org/", &shown), None);
    // a tool of before the field existed says nothing of it: not hidden
    assert!(!pl::load_of(r#"{"fcp": 1, "lcp": 2, "load": 3}"#).unwrap().hidden);
    // the page keeps the fact from the first moment, and the answer carries it
    assert!(pl::OBSERVER.contains("visibilitychange"));
    assert!(pl::READ.contains("hidden"));
}

/// The pages of one browser, each with one cold load of the given largest contentful paint.
fn sites_with(cold_lcps: &[f64]) -> Map {
    let mut sites = Map::new();
    for (i, lcp) in cold_lcps.iter().enumerate() {
        let loads = [pl::Load {
            fcp: lcp / 2.0,
            lcp: *lcp,
            load: lcp + 100.0,
            hidden: false,
        }];
        let mut site = Map::new();
        site.insert("cold".into(), Value::Map(pl::medians(&loads)));
        sites.insert(format!("https://{i}.example/").as_str().into(), Value::Map(site));
    }
    sites
}

/// A replayed run of one browser, put together as `run` does it.
fn run_with(label: &str, cold_lcps: &[f64]) -> Value {
    let mut browsers = Map::new();
    let entry = pl::browser_entry("160.0.8195.1901", sites_with(cold_lcps), 0);
    browsers.insert(label.into(), Value::Map(entry));
    pl::results_of(true, 1, cold_lcps.len(), browsers)
}

/// What a file written by `run --json` gives when it is read again.
fn written_and_read(results: &Value) -> Value {
    pyjson::loads(&format!("{}\n", thoron_qa::py::dumps_indent(results, 1))).unwrap()
}

#[test]
fn test_a_run_names_the_build_it_measured_and_a_release_reads_it() {
    use thoron_release::page_load_gate as gate;
    let run = written_and_read(&run_with("Thoron 0.1.11", &[400.0, 600.0]));
    assert_eq!(gate::build(&run), Some("160.0.8195.1901"));
    assert_eq!(run.get("mode").and_then(Value::as_str), Some("replay"));
    // the file the tool writes is one the release's follow-up takes: compared with itself, nothing is said
    assert!(gate::problems(&run, &run, "0.1.11", "").is_empty());
    assert_eq!(
        gate::summary(&run, &run),
        "median cold largest contentful paint 500 ms over 2 page(s), 500 ms for build 160.0.8195.1901 \
         (docs/perf/page-load-baseline.json)"
    );
    // a run of the live network is said, in the result and by the gate
    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("160.0.8195.1901", sites_with(&[400.0]), 0)),
    );
    let online = written_and_read(&pl::results_of(false, 1, 1, browsers));
    assert_eq!(online.get("mode").and_then(Value::as_str), Some("online"));
    assert_eq!(gate::unlike(&online, &online).len(), 2);
    // a browser whose build could not be read names none
    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("", sites_with(&[400.0]), 0)),
    );
    assert_eq!(gate::build(&pl::results_of(true, 1, 1, browsers)), None);
}

#[test]
fn test_the_first_browser_of_a_run_is_the_one_a_release_reads() {
    use thoron_release::page_load_gate as gate;
    // the order the browsers were given in is kept, whatever their names: the release's browser goes first
    let mut browsers = Map::new();
    for (label, build, lcp) in [
        ("Thoron 0.1.11", "160.0.8195.4500", 400.0),
        ("Chrome", "160.0.8195.45", 300.0),
        ("Another", "159.0.8154.3405", 900.0),
    ] {
        browsers.insert(
            label.into(),
            Value::Map(pl::browser_entry(build, sites_with(&[lcp]), 0)),
        );
    }
    let run = written_and_read(&pl::results_of(true, 10, 1, browsers));
    assert_eq!(gate::build(&run), Some("160.0.8195.4500"));
    assert_eq!(gate::cold_lcp(&run, None), Some(400.0));
    assert_eq!(gate::cold_lcp(&run, Some("Chrome")), Some(300.0));
}

#[test]
fn test_the_summary_is_the_median_of_the_pages() {
    let run = run_with("Thoron", &[100.0, 300.0, 200.0]);
    assert_eq!(pl::cold_lcp(&run, None), Some(200.0));
    assert_eq!(pl::cold_lcp(&run, Some("Thoron")), Some(200.0));
    assert_eq!(pl::cold_lcp(&run, Some("Chrome")), None);
    let report = pl::report_of(&run);
    assert!(
        report.contains("| Thoron | 100 | 200 | 300 | - | - | - | 3 of 3 | 0 |"),
        "{report}"
    );
    assert!(
        report.contains("| Page | Thoron |\n|---|---:|\n| https://0.example/ | 100 |\n"),
        "{report}"
    );
}

#[test]
fn test_a_paint_that_was_not_reported_is_not_a_measurement() {
    let load = |lcp: f64| pl::Load {
        fcp: 50.0,
        lcp,
        load: 400.0,
        hidden: false,
    };
    // two of three loads reported the paint: the median is theirs, not pulled down by a 0
    let m = pl::medians(&[load(300.0), load(0.0), load(500.0)]);
    assert_eq!(m.get("lcp").and_then(pl::number), Some(400.0));
    assert_eq!(m.get("fcp").and_then(pl::number), Some(50.0));
    // no load reported it: the page has no such number at all
    let m = pl::medians(&[load(0.0), load(0.0)]);
    assert!(m.get("lcp").is_none());
    assert_eq!(m.get("load").and_then(pl::number), Some(400.0));
    // such a page is not in the browser's median, and the report says how many pages are
    let run = run_with("Thoron", &[100.0, 0.0, 300.0]);
    assert_eq!(pl::cold_lcp(&run, None), Some(200.0));
    let report = pl::report_of(&run);
    assert!(report.contains("| 2 of 3 | 0 |"), "{report}");
    assert!(report.contains("| https://1.example/ | - |"), "{report}");
    // a run written before this, with a 0 kept as a number, reads the same way
    let old = pyjson::loads(
        r#"{"mode": "replay", "runs": 1, "pages": 2, "browsers": {"Thoron": {"summary": {"cold": {"lcp": 150.0}},
            "sites": {"https://a.example/": {"cold": {"lcp": 0.0}}, "https://b.example/": {"cold": {"lcp": 300.0}}}}}}"#,
    )
    .unwrap();
    assert_eq!(pl::cold_lcp(&old, None), Some(300.0));
}

#[test]
fn test_a_recorded_page_that_is_not_a_page_is_said() {
    assert!(pl::weak_page(Some(200), 200, 196.0, "Web browser - Wikipedia").is_empty());
    assert_eq!(
        pl::weak_page(Some(202), 202, 24.0, ""),
        vec!["the site answered 202, not 200"]
    );
    assert_eq!(
        pl::weak_page(Some(200), 200, 0.0, "YouTube"),
        vec!["it reported no largest contentful paint"]
    );
    assert_eq!(
        pl::weak_page(Some(200), 200, 64.0, "Reddit - Prove your humanity"),
        vec!["its title says \"prove your humanity\""]
    );
    assert_eq!(pl::weak_page(Some(403), 403, 0.0, "Just a moment...").len(), 3);
    assert_eq!(
        pl::weak_page(Some(200), 200, 420.0, "Let's confirm you are human"),
        vec!["its title says \"confirm you are human\""]
    );
}

#[test]
fn test_a_page_that_was_first_answered_by_a_challenge_is_said() {
    // the browser passed the challenge while recording, so the page shown was the real one
    assert_eq!(
        pl::weak_page(Some(202), 200, 1068.0, "Amazon.com. Spend less. Smile more."),
        vec!["the site first answered 202 and then the page: a replay gives the first answer"]
    );
    assert_eq!(pl::weak_page(Some(403), 200, 500.0, "A question").len(), 1);
    // a redirect to the page is the page, and so is an address the archive does not hold
    assert!(pl::weak_page(Some(301), 200, 300.0, "Rust").is_empty());
    assert!(pl::weak_page(Some(302), 200, 300.0, "CNN").is_empty());
    assert!(pl::weak_page(None, 200, 300.0, "A page").is_empty());
}

#[test]
fn test_the_archive_says_what_a_page_was_first_answered_with_and_keeps_its_title() {
    let t = Temp::new("page-load-first");
    let mut archive = pl::Archive::new(&t.0);
    let page = "https://example.com/";
    archive.add("GET", page, 202, &[], Some(b"wait")).unwrap();
    archive.add("GET", page, 200, &[], Some(b"<p>shop</p>")).unwrap();
    archive.add("GET", "https://example.com/go", 301, &[], None).unwrap();
    archive.titles.insert(page.into(), "The shop".into());
    archive.save().unwrap();

    let read = pl::Archive::load(&t.0).unwrap();
    assert_eq!(read.first_status(page), Some(202));
    assert_eq!(read.first_status("https://example.com/go"), Some(301));
    assert_eq!(read.first_status("https://example.org/"), None);
    assert_eq!(read.titles.get(page).map(String::as_str), Some("The shop"));

    assert_eq!(read.setting, None);

    // the setting under test of the recording browser is kept beside the titles, and is not a page
    let setting = thoron_qa::setting::Setting::of_switches(&["--disable-quic".to_string()]).unwrap();
    assert_eq!(pl::Archive::recorded_with(&t.0, &setting).setting, setting.record());
    assert_eq!(pl::Archive::recorded_with(&t.0, &Default::default()).setting, None);
    let mut recorded = read;
    recorded.setting = setting.record();
    recorded.save().unwrap();
    let again = pl::Archive::load(&t.0).unwrap();
    assert_eq!(again.setting, setting.record());
    assert_eq!(again.titles.len(), 1);

    // an archive made before the titles were kept is still read
    std::fs::remove_file(t.0.join("pages.json")).unwrap();
    assert!(pl::Archive::load(&t.0).unwrap().titles.is_empty());
}

#[test]
fn test_the_origin_of_an_address() {
    assert_eq!(
        pl::origin_of("https://en.wikipedia.org/wiki/Web_browser"),
        Some("https://en.wikipedia.org")
    );
    assert_eq!(pl::origin_of("https://example.com"), Some("https://example.com"));
    assert_eq!(
        pl::origin_of("http://127.0.0.1:8080/?q=1#top"),
        Some("http://127.0.0.1:8080")
    );
    assert_eq!(pl::origin_of("https://example.com?x=1"), Some("https://example.com"));
    assert_eq!(pl::origin_of("about:blank"), None);
    assert_eq!(pl::origin_of("null"), None);
    assert_eq!(pl::origin_of("https://"), None);
}

#[test]
fn test_a_replay_that_shows_another_page_is_said() {
    assert_eq!(pl::other_page(Some("YouTube"), "YouTube"), None);
    assert_eq!(pl::other_page(Some(""), ""), None);
    assert_eq!(pl::other_page(None, "Any page"), None);
    assert_eq!(
        pl::other_page(Some("Amazon.com. Spend less. Smile more."), ""),
        Some("its title is \"\", the recorded page's was \"Amazon.com. Spend less. Smile more.\"".into())
    );
    // a bot check is said even when the archive does not know the page's title
    assert_eq!(
        pl::other_page(None, "Just a moment..."),
        Some("its title says \"just a moment\"".into())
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

#[test]
fn test_the_gate_compares_the_same_pages_on_both_sides() {
    let before = run_with("Thoron", &[100.0, 200.0, 300.0]);
    // a page the new run did not measure: the runs are not compared
    let lost = pl::compare(&run_with("Thoron", &[100.0, 200.0, 0.0]), &before, None, 5.0);
    assert_eq!(lost.len(), 1);
    assert!(
        lost[0].contains("1 page(s) the previous run measured have no cold largest contentful paint in the new run")
            && lost[0].contains("https://2.example/"),
        "{lost:?}"
    );
    // a page only the new run measured is not in either median
    let before = run_with("Thoron", &[100.0, 200.0, 0.0]);
    assert!(pl::compare(&run_with("Thoron", &[100.0, 200.0, 9000.0]), &before, None, 5.0).is_empty());
    let slower = pl::compare(&run_with("Thoron", &[120.0, 220.0, 9000.0]), &before, None, 5.0);
    assert_eq!(slower.len(), 1);
    assert!(
        slower[0].contains("170 ms, 13.3 % slower than the previous 150 ms"),
        "{slower:?}"
    );
}

/// A run of the same build twice, the second browser with a setting under test, as `run --setting` makes it.
fn run_with_setting(first_has_it: bool) -> Value {
    let setting = thoron_qa::setting::Setting::of_switches(&["--disable-quic".to_string()]).unwrap();
    let mut browsers = Map::new();
    for (label, lcp, with) in [
        ("Thoron", 400.0, first_has_it),
        ("Thoron quic-off", 380.0, !first_has_it),
    ] {
        let mut entry = pl::browser_entry("160.0.8195.4500", sites_with(&[lcp]), 0);
        if with {
            entry.insert("setting".into(), setting.record().unwrap());
        }
        browsers.insert(label.into(), Value::Map(entry));
    }
    written_and_read(&pl::results_of(true, 10, 1, browsers))
}

#[test]
fn test_a_setting_under_test_is_named_and_never_taken_for_the_build() {
    use thoron_release::page_load_gate as gate;
    let run = run_with_setting(false);
    assert_eq!(gate::setting(&run, None), None);
    assert_eq!(
        gate::setting(&run, Some("Thoron quic-off")),
        Some("switches".to_string())
    );
    let report = pl::report_of(&run);
    assert!(
        report.contains("\nThoron quic-off ran with the setting under test switches: --disable-quic.\n"),
        "{report}"
    );
    // the release reads the first browser, which is the build as it ships: nothing is said
    assert!(gate::problems(&run, &run, "0.1.12", "").is_empty());
    // a run whose first browser had a setting is no release's run, nor a baseline
    let first = run_with_setting(true);
    let unlike = gate::unlike(&run, &first);
    assert_eq!(unlike.len(), 1, "{unlike:?}");
    assert!(
        unlike[0].starts_with("the release's run's first browser was measured with the setting under test switches")
    );
    assert_eq!(gate::unlike(&first, &run).len(), 1);
    // compare: a setting only with itself
    let mixed = pl::compare(&run, &run, Some("Thoron quic-off"), 5.0);
    assert!(mixed.is_empty(), "{mixed:?}");
    let mixed = pl::compare(&first, &run, None, 5.0);
    assert_eq!(
        mixed,
        vec![
            "the new run was measured with the setting under test switches and the previous one as the build \
              ships: compare a setting only with itself"
                .to_string()
        ]
    );
    // two sets of --switch have the same name: the switches themselves are compared
    let mut other = first.clone();
    let entry = other.get_mut("browsers").and_then(|b| b.get_mut("Thoron")).unwrap();
    let record = thoron_qa::setting::Setting::of_switches(&["--enable-quic".to_string()])
        .unwrap()
        .record()
        .unwrap();
    entry.set("setting", record);
    let mixed = pl::compare(&other, &first, None, 5.0);
    assert_eq!(mixed.len(), 1);
    assert!(
        mixed[0].ends_with("switches, another one of that name: compare a setting only with itself"),
        "{mixed:?}"
    );
}
