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
    pl::results_of(true, 1, cold_lcps.len(), browsers, None)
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
    let online = written_and_read(&pl::results_of(false, 1, 1, browsers, None));
    assert_eq!(online.get("mode").and_then(Value::as_str), Some("online"));
    assert_eq!(gate::unlike(&online, &online).len(), 2);
    // a browser whose build could not be read names none
    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("", sites_with(&[400.0]), 0)),
    );
    assert_eq!(gate::build(&pl::results_of(true, 1, 1, browsers, None)), None);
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
    let run = written_and_read(&pl::results_of(true, 10, 1, browsers, None));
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
fn test_page_samples_count_each_metric_separately_even_when_none_were_reported() {
    let load = |fcp, lcp| pl::Load {
        fcp,
        lcp,
        load: 0.0,
        hidden: false,
    };
    let cold = pl::medians(&[load(50.0, 300.0), load(0.0, 0.0), load(0.0, 500.0)]);
    assert_eq!(cold.get("fcp_samples"), Some(&json!(1)));
    assert_eq!(cold.get("lcp_samples"), Some(&json!(2)));
    assert_eq!(cold.get("load_samples"), Some(&json!(0)));
    assert_eq!(cold.get("lcp").and_then(pl::number), Some(400.0));
    assert!(cold.get("load").is_none());
    let empty = pl::medians(&[]);
    for key in ["fcp_samples", "lcp_samples", "load_samples"] {
        assert_eq!(empty.get(key), Some(&json!(0)), "{key}");
    }
}

#[test]
fn test_page_samples_show_short_cold_paints_against_the_requested_runs() {
    let load = |lcp| pl::Load {
        fcp: 50.0,
        lcp,
        load: 700.0,
        hidden: false,
    };
    let mut sites = Map::new();
    for (url, paints) in [
        ("https://partial.example/", [300.0, 0.0, 500.0]),
        ("https://missing.example/", [0.0; 3]),
    ] {
        let mut site = Map::new();
        site.insert("cold".into(), Value::Map(pl::medians(&paints.map(load))));
        sites.insert(url.into(), Value::Map(site));
    }
    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("160.0.8195.1901", sites, 0)),
    );
    let run = written_and_read(&pl::results_of(true, 3, 2, browsers, None));
    assert_eq!(pl::cold_lcp(&run, None), Some(400.0));
    let report = pl::report_of(&run);
    for (url, count) in [("partial.example", "2/3"), ("missing.example", "0/3")] {
        assert!(
            report.lines().any(|row| row.contains(url) && row.contains(count)),
            "{report}"
        );
    }
    assert!(report.contains("requested"), "{report}");
}

#[test]
fn test_page_samples_distinguish_a_rejected_replay_from_a_missing_paint() {
    let run = pyjson::loads(
        r#"{"mode":"replay","runs":3,"pages":1,"browsers":{"Thoron":{
            "sites":{"https://wrong.example/":{"other_page":"different title"}}}}}"#,
    )
    .unwrap();
    let report = pl::report_of(&run);
    assert!(report.contains("| https://wrong.example/ | rejected |"), "{report}");
    assert!(!report.contains("0/3"), "{report}");
}

#[test]
fn test_page_samples_do_not_guess_the_count_for_an_older_run() {
    let old = pyjson::loads(
        r#"{"mode":"replay","runs":3,"pages":1,"browsers":{"Thoron":{
            "sites":{"https://old.example/":{"cold":{"lcp":450.0}}}}}}"#,
    )
    .unwrap();
    let report = pl::report_of(&old);
    assert!(report.contains("| https://old.example/ | 450 |"), "{report}");
    assert!(report.contains("requested"), "{report}");
    assert!(!report.contains("/3"), "{report}");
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
    written_and_read(&pl::results_of(true, 10, 1, browsers, None))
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

#[test]
fn test_a_follow_link_list_has_a_page_and_its_next_page_on_each_line() {
    let links = pl::read_links(
        "# pages\nhttps://a.example/ https://a.example/next\n\n  https://b.example/  https://b.example/2  \n\
         https://d.example/ https://d.example/next#top\n# https://c.example/ https://c.example/2\n",
    )
    .unwrap();
    assert_eq!(
        links,
        vec![
            ("https://a.example/".to_string(), "https://a.example/next".to_string()),
            ("https://b.example/".to_string(), "https://b.example/2".to_string()),
            ("https://d.example/".to_string(), "https://d.example/next".to_string()),
        ]
    );
    let one = pl::read_links(concat!(
        "https://a.example/ https://a.example/next\n",
        "https://b.example/ https://b.example/next\n",
        "https://only.example/\n",
    ))
    .unwrap_err();
    assert_eq!(one, "line 3: write a page and the page it links to");
    let three = pl::read_links("https://a.example/ https://a.example/next extra\n").unwrap_err();
    assert_eq!(three, "line 1: write a page and the page it links to");
    let same = pl::read_links("https://same.example/ https://same.example/#top\n").unwrap_err();
    assert_eq!(same, "line 1: the page and the page it links to are the same address");
    let again = pl::read_links("https://a.example/ https://a.example/next\nhttps://a.example/ https://c.example/\n")
        .unwrap_err();
    assert_eq!(again, "line 2: https://a.example/ is on an earlier line already");
    // a page that is the next page of one line may be the first page of another
    let chain = pl::read_links("https://a.example/ https://b.example/\nhttps://b.example/ https://c.example/\n");
    assert_eq!(chain.map(|links| links.len()), Ok(2));
}

#[test]
fn test_a_replay_refuses_a_next_page_that_was_not_recorded() {
    let links = [("A".to_string(), "B".to_string()), ("C".to_string(), "D".to_string())];
    let mut titles = std::collections::BTreeMap::new();
    titles.insert("A".to_string(), "A page".to_string());
    titles.insert("B".to_string(), "B page".to_string());
    titles.insert("C".to_string(), "C page".to_string());
    assert_eq!(pl::unrecorded_next(&links, &titles), Some("D"));
    titles.insert("D".to_string(), "D page".to_string());
    assert_eq!(pl::unrecorded_next(&links, &titles), None);
}

#[test]
fn test_a_follow_link_recording_loads_each_address_once_in_order() {
    let pairs = [
        ("A".to_string(), "B".to_string()),
        ("C".to_string(), "B".to_string()),
        ("B".to_string(), "D".to_string()),
    ];
    assert_eq!(pl::link_pages(&pairs), vec!["A", "B", "C", "D"]);
}

#[test]
fn test_a_replay_makes_every_name_unreachable() {
    let rule = "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";
    let args = pl::browser_args(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("profile"),
        true,
    );
    assert_eq!(args.iter().filter(|a| a.as_str() == rule).count(), 1, "{args:?}");
    let at = args.iter().position(|a| a.as_str() == rule).unwrap();
    let blank = args.iter().position(|a| a.as_str() == "about:blank").unwrap();
    assert_eq!(args.last().map(String::as_str), Some("about:blank"));
    assert!(at < blank, "{args:?}");
    let args = pl::browser_args(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("profile"),
        false,
    );
    assert!(args.iter().all(|a| !a.starts_with("--host-resolver-rules")), "{args:?}");
    let setting = thoron_qa::setting::Setting {
        name: "hosts".into(),
        switches: vec!["--host-resolver-rules=MAP * 1.2.3.4".into()],
        ..thoron_qa::setting::Setting::default()
    };
    let t = Temp::new("page-load-network");
    let browser = t.0.join("thoron.exe");
    assert!(pl::check_browser(&browser, &setting, true).is_err());
    assert!(pl::check_browser(&browser, &setting, false).is_ok());
}

#[test]
fn test_a_replay_run_and_online_and_record_choose_the_network_setting_before_the_browser_starts() {
    let t = Temp::new("page-load-offline-run");
    let browser = t.0.join("missing-thoron.exe");
    let hosts = thoron_qa::setting::Setting {
        name: "hosts".into(),
        switches: vec!["--host-resolver-rules=MAP * 1.2.3.4".into()],
        ..thoron_qa::setting::Setting::default()
    };
    let run = |archive: Option<std::path::PathBuf>| {
        let options = pl::RunOptions {
            browsers: vec![("Thoron".into(), browser.clone())],
            sites: Vec::new(),
            archive,
            work: t.0.join("work"),
            runs: 1,
            json: None,
            report: None,
            settings: vec![("Thoron".into(), hosts.clone())],
            next_pages: None,
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = pl::run(&options, &mut out, &mut err);
        (code, String::from_utf8_lossy(&err).into_owned())
    };
    // a replay checks the setting with the network blocked, so one that sets --host-resolver-rules is refused
    // before anything starts; --online does not block it and goes on to start the browser
    let (code, err) = run(Some(t.0.join("archive")));
    assert_ne!(code, 0);
    assert!(err.contains("would be given --host-resolver-rules twice"), "{err}");
    let (code, err) = run(None);
    assert_ne!(code, 0);
    assert!(!err.contains("would be given --host-resolver-rules twice"), "{err}");
    // record never blocks the network
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let options = pl::RecordOptions {
        browser: browser.clone(),
        sites: Vec::new(),
        archive: t.0.join("recorded"),
        work: t.0.join("work"),
        setting: hosts.clone(),
    };
    let code = pl::record(&options, &mut out, &mut err);
    let err = String::from_utf8_lossy(&err).into_owned();
    assert_ne!(code, 0);
    assert!(!err.contains("would be given --host-resolver-rules twice"), "{err}");
}

#[test]
fn test_a_run_records_whether_the_network_was_blocked_and_compare_and_the_gate_refuse_a_mismatch() {
    use thoron_release::page_load_gate as gate;
    let blocked = written_and_read(&run_with("Thoron", &[100.0]));
    assert_eq!(blocked.get("network").and_then(Value::as_str), Some("blocked"));
    assert!(gate::network_blocked(&blocked));
    let online = written_and_read(&pl::results_of(false, 1, 1, Map::new(), None));
    assert_eq!(online.get("network").and_then(Value::as_str), Some("online"));
    assert!(!gate::network_blocked(&online));
    // a run made before the field existed counts as not blocked, as does --online
    let mut old = blocked.clone();
    if let Value::Map(map) = &mut old {
        map.remove("network");
    }
    assert!(!gate::network_blocked(&old));
    assert!(!gate::network_blocked(&pyjson::loads("{}").unwrap()));
    let mut online_run = blocked.clone();
    if let Value::Map(map) = &mut online_run {
        map.insert("network".into(), json!("online"));
    }

    // compare accepts two runs made with the same network setting
    assert!(pl::compare(&blocked, &blocked, None, 5.0).is_empty());
    assert!(pl::compare(&old, &old, None, 5.0).is_empty());
    assert!(pl::compare(&old, &online_run, None, 5.0).is_empty());
    // and refuses blocked against not blocked, naming both and telling the operator what to do
    let said = pl::compare(&blocked, &old, None, 5.0);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("the new run was measured with the network blocked")
            && said[0].contains("the previous one with the network not blocked")
            && said[0].contains("run the previous release again with the same tools"),
        "{said:?}"
    );
    let said = pl::compare(&old, &blocked, None, 5.0);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("the new run was measured with the network not blocked")
            && said[0].contains("the previous one with the network blocked"),
        "{said:?}"
    );
    let said = pl::compare(&blocked, &online_run, None, 5.0);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("the previous one with the network online"), "{said:?}");

    // the release gate refuses the same mismatch, naming the baseline and the release's run
    let unlike = gate::unlike(&old, &blocked);
    assert_eq!(unlike.len(), 1, "{unlike:?}");
    assert!(
        unlike[0].contains("the baseline was measured with the network not blocked")
            && unlike[0].contains("the release's run with the network blocked")
            && unlike[0].contains("run the previous release again with the same tools"),
        "{unlike:?}"
    );
    assert!(gate::unlike(&blocked, &blocked).is_empty());
    assert!(gate::unlike(&old, &old).is_empty());
    assert_eq!(
        gate::unlike(&old, &blocked),
        gate::problems(&old, &blocked, "0.1.12", "")
    );
}

#[test]
fn test_the_link_target_script_holds_the_address_and_scrolls_it_into_view() {
    let address = "https://example.com/a?x=1#top";
    let script = pl::link_target(address);
    assert!(script.contains(&thoron_qa::py::dumps(&json!(address))), "{script}");
    assert!(script.contains("HTMLAnchorElement"), "{script}");
    assert!(
        script.contains("if (target && target !== '_self') { newTab = true; continue; }"),
        "{script}"
    );
    assert!(
        script.contains("if (newTab) return JSON.stringify({newTab: true});"),
        "{script}"
    );
    assert!(
        script.contains("scrollIntoView({block: 'center', behavior: 'instant'})"),
        "{script}"
    );
}

#[test]
fn test_a_reading_is_the_page_wanted() {
    assert!(pl::is_page("https://a.example/next#top", "https://a.example/next"));
    assert!(!pl::is_page("https://a.example/other", "https://a.example/next"));
    assert!(!pl::is_page("chrome-error://chromewebdata/", "https://a.example/next"));
}

#[test]
fn test_the_next_page_is_measured_from_the_click() {
    let normal = r#"{"origin": 5000, "activation": 0, "fcp": 100, "lcp": 200, "load": 300,
                     "delivery": "", "hidden": 0, "href": "https://next.example/", "title": "Next page"}"#;
    assert_eq!(
        pl::next_of(1000.0, normal),
        Some(pl::Next {
            fcp: 4100.0,
            lcp: 4200.0,
            load: 4300.0,
            prerendered: false,
            prefetched: false,
            href: "https://next.example/".to_string(),
            title: "Next page".to_string(),
        })
    );
    let prerendered =
        r#"{"origin": 5000, "activation": 250, "fcp": 100, "lcp": 200, "load": 300, "delivery": "", "hidden": 0}"#;
    assert_eq!(
        pl::next_of(5100.0, prerendered),
        Some(pl::Next {
            fcp: 150.0,
            lcp: 150.0,
            load: 200.0,
            prerendered: true,
            prefetched: false,
            href: String::new(),
            title: String::new(),
        })
    );
    let prefetched = r#"{"origin": 5000, "activation": 0, "fcp": 100, "lcp": 200, "load": 300,
                        "delivery": "navigational-prefetch", "hidden": 0}"#;
    assert!(pl::next_of(1000.0, prefetched).unwrap().prefetched);
    let no_load = r#"{"origin": 5000, "activation": 0, "fcp": 100, "lcp": 200, "load": 0,
                      "delivery": "", "hidden": 0}"#;
    assert_eq!(pl::next_of(1000.0, no_load), None);
    let hidden = r#"{"origin": 5000, "activation": 0, "fcp": 100, "lcp": 200, "load": 300,
                     "delivery": "", "hidden": 1}"#;
    assert_eq!(pl::next_of(1000.0, hidden), None);
    assert_eq!(pl::next_of(1000.0, "not json"), None);
    let no_fcp = r#"{"origin": 5000, "activation": 0, "fcp": 0, "lcp": 200, "load": 300,
                     "delivery": "", "hidden": 0}"#;
    let got = pl::next_of(1000.0, no_fcp).unwrap();
    assert_eq!(got.fcp, 0.0);
    assert_eq!(got.lcp, 4200.0);
}

#[test]
fn test_going_back_is_measured_from_the_back() {
    let restored = r#"{"origin": 5000, "restored": 1200, "fcp": 100, "load": 300, "type": "navigate", "hidden": 0}"#;
    assert_eq!(
        pl::back_of(1000.0, restored),
        Some(pl::Back {
            shown: 200.0,
            restored: true,
        })
    );
    let again = r#"{"origin": 5000, "restored": 0, "fcp": 100, "load": 300, "type": "back_forward", "hidden": 0}"#;
    assert_eq!(
        pl::back_of(1000.0, again),
        Some(pl::Back {
            shown: 4100.0,
            restored: false,
        })
    );
    let not_back = r#"{"origin": 5000, "restored": 0, "fcp": 100, "load": 300, "type": "navigate", "hidden": 0}"#;
    assert_eq!(pl::back_of(1000.0, not_back), None);
    let old = r#"{"origin": 5000, "restored": 900, "fcp": 100, "load": 300, "type": "navigate", "hidden": 0}"#;
    assert_eq!(pl::back_of(1000.0, old), None);
    assert_eq!(pl::back_of(1000.0, "not json"), None);
    let hidden = r#"{"origin": 5000, "restored": 1200, "fcp": 100, "load": 300, "type": "navigate", "hidden": 1}"#;
    assert_eq!(pl::back_of(1000.0, hidden), None);
}

#[test]
fn test_the_reasons_the_cache_was_not_used_are_kept_once_in_order() {
    let events = vec![
        json!({"method": "Page.backForwardCacheNotUsed", "params": {"notRestoredExplanations": [
            {"type": "a", "reason": "blocked by script"},
            {"type": "b", "reason": "open connection"}
        ]}}),
        json!({"method": "Another.event", "params": {"notRestoredExplanations": [
            {"reason": "ignored"}
        ]}}),
        json!({"method": "Page.backForwardCacheNotUsed", "params": {"notRestoredExplanations": [
            {"reason": "blocked by script"},
            {"reason": "no store"}
        ]}}),
    ];
    assert_eq!(
        pl::not_restored(&events),
        vec!["blocked by script", "open connection", "no store"]
    );
}

#[test]
fn test_the_page_target_is_the_one_without_a_subtype_or_fragment() {
    let targets = json!({"targetInfos": [
        {"targetId": "P", "type": "page", "url": "https://a.example/next", "subtype": "prerender"},
        {"targetId": "B", "type": "page", "url": "https://b.example/"},
        {"targetId": "A", "type": "page", "url": "https://a.example/next#top"}
    ]});
    assert_eq!(
        pl::shown_page(&targets, Some("https://a.example/next#other")),
        Some("A".into())
    );
    assert_eq!(pl::shown_page(&targets, Some("https://missing.example/")), None);
}

#[test]
fn test_shown_page_without_an_address_takes_the_first_page_target() {
    let targets = json!({"targetInfos": [
        {"targetId": "P", "type": "page", "url": "https://p.example/", "subtype": "prerender"},
        {"targetId": "A", "type": "page", "url": "https://a.example/"},
        {"targetId": "B", "type": "page", "url": "https://b.example/", "subtype": ""}
    ]});
    assert_eq!(pl::shown_page(&targets, None), Some("A".into()));
}

#[test]
fn test_the_attached_sessions_leave_out_the_detached_one() {
    let events = vec![
        json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S1", "targetInfo": {"targetId": "T1", "type": "page"}}}),
        json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S2", "targetInfo": {"targetId": "T2", "type": "page"}}}),
        json!({"method": "Target.attachedToTarget", "params": {
            "sessionId": "S3", "targetInfo": {"targetId": "T3", "type": "page"}}}),
        json!({"method": "Target.detachedFromTarget", "params": {"sessionId": "S2"}}),
    ];
    assert_eq!(
        pl::attached(&events),
        vec![
            ("T1".to_string(), "S1".to_string(), "page".to_string()),
            ("T3".to_string(), "S3".to_string(), "page".to_string())
        ]
    );
}

#[test]
fn test_the_result_names_the_follow_link_mode() {
    let plain = pl::results_of(true, 1, 1, Map::new(), None);
    assert!(plain.get("navigation").is_none());
    let follow = pl::results_of(true, 1, 1, Map::new(), Some(pl::FOLLOW_LINK));
    assert_eq!(follow.get("navigation").and_then(Value::as_str), Some("follow-link"));
}

#[test]
fn test_compare_refuses_a_follow_link_run_on_either_side() {
    let plain = run_with("Thoron", &[100.0]);
    let mut sites = Map::new();
    sites.insert("https://0.example/".into(), Value::Map(follow_site(1, 0, 1)));
    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("160.0.8195.1901", sites, 0)),
    );
    let follow = written_and_read(&pl::results_of(true, 1, 1, browsers, Some(pl::FOLLOW_LINK)));
    let refused = "page-load compare does not judge follow-link runs yet: it compares the first page's cold LCP \
                   only; compare plain page-load runs";
    assert_eq!(pl::compare(&follow, &plain, None, 5.0), vec![refused.to_string()]);
    assert_eq!(pl::compare(&plain, &follow, None, 5.0), vec![refused.to_string()]);
    assert_eq!(pl::compare(&follow, &follow, None, 5.0), vec![refused.to_string()]);
    assert!(pl::compare(&plain, &plain, None, 5.0).is_empty());
}

/// The page of a follow-link run, as `run` writes it.
fn follow_site(prerendered: i64, prefetched: i64, restored: i64) -> Map {
    let cold = [pl::Load {
        fcp: 50.0,
        lcp: 100.0,
        load: 150.0,
        hidden: false,
    }];
    let next = [pl::Load {
        fcp: 100.0,
        lcp: 200.0,
        load: 300.0,
        hidden: false,
    }];
    let mut site = Map::new();
    site.insert("next_page".into(), json!("https://0.example/next"));
    site.insert("cold".into(), Value::Map(pl::medians(&cold)));
    site.insert("next".into(), Value::Map(pl::medians(&next)));
    let mut back = Map::new();
    back.insert("shown".into(), json!(40.0));
    site.insert("back".into(), Value::Map(back));
    site.insert("prerendered".into(), json!(prerendered));
    site.insert("prefetched".into(), json!(prefetched));
    site.insert("restored".into(), json!(restored));
    site.insert("not_restored".into(), Value::List(Vec::new()));
    site.insert("failed".into(), json!(0));
    site
}

#[test]
fn test_the_summary_and_report_of_a_follow_link_run_carry_the_next_and_back_measures() {
    let mut sites = Map::new();
    sites.insert("https://0.example/".into(), Value::Map(follow_site(1, 0, 1)));
    let summary = pl::summary(&sites);
    assert_eq!(
        summary.get("next").and_then(|n| n.get("fcp")).and_then(pl::number),
        Some(100.0)
    );
    assert_eq!(
        summary.get("next").and_then(|n| n.get("lcp")).and_then(pl::number),
        Some(200.0)
    );
    assert_eq!(
        summary.get("next").and_then(|n| n.get("load")).and_then(pl::number),
        Some(300.0)
    );
    assert_eq!(
        summary.get("back").and_then(|b| b.get("shown")).and_then(pl::number),
        Some(40.0)
    );
    let mut plain_sites = Map::new();
    let mut plain_site = Map::new();
    plain_site.insert(
        "cold".into(),
        Value::Map(pl::medians(&[pl::Load {
            fcp: 50.0,
            lcp: 100.0,
            load: 150.0,
            hidden: false,
        }])),
    );
    plain_sites.insert("https://0.example/".into(), Value::Map(plain_site));
    let plain_summary = pl::summary(&plain_sites);
    assert!(plain_summary.get("next").is_none());
    assert!(plain_summary.get("back").is_none());

    let mut browsers = Map::new();
    browsers.insert(
        "Thoron".into(),
        Value::Map(pl::browser_entry("160.0.8195.1901", sites, 0)),
    );
    let follow = written_and_read(&pl::results_of(true, 1, 1, browsers, Some(pl::FOLLOW_LINK)));
    let report = pl::report_of(&follow);
    assert!(report.contains("follow-link"), "{report}");
    assert!(
        report.contains("followed a link to the next page and went back"),
        "{report}"
    );
    assert!(
        report.contains(
            "| Browser | Next FCP | Next LCP | Next load | Back shown | Prerendered | Prefetched | Restored |"
        ),
        "{report}"
    );
    assert!(
        report.contains("| Thoron | 100 | 200 | 300 | 40 | 1 of 1 | 0 of 1 | 1 of 1 |"),
        "{report}"
    );
    let plain = run_with("Thoron", &[100.0]);
    let plain_report = pl::report_of(&plain);
    assert!(!plain_report.contains("follow-link"), "{plain_report}");
    assert!(!plain_report.contains("Next FCP"), "{plain_report}");
}

#[test]
fn test_the_scripts_keep_the_restore_and_read_the_next_page() {
    assert!(pl::OBSERVER.contains("window.addEventListener('pageshow'"));
    assert!(pl::OBSERVER.contains("pageshow"));
    assert!(pl::OBSERVER.contains("persisted"));
    assert!(pl::NEXT_READ.contains("activationStart"));
    assert!(pl::NEXT_READ.contains("deliveryType"));
    assert!(pl::NEXT_READ.contains("takeRecords"));
}

#[test]
fn the_list_of_links_to_follow_is_read() {
    let links = pl::read_links(include_str!("../../../../tools/qa/sites/follow-link-12.txt")).unwrap();
    assert_eq!(links.len(), 12);
    for (page, next) in &links {
        assert_eq!(pl::origin_of(page), pl::origin_of(next), "{page}");
    }
}
