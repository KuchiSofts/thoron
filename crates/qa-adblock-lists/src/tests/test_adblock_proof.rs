// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-lists adblock-proof`: native ad blocking, proof measurements: the offline comparison
//! (ROADMAP P5.17).

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::net::TcpStream;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::bench::Proc;
use thoron_qa::py;

use super::golden;
use crate::adblock_proof as ap;

/// A request with its own Host header, as urllib sends one; the status and the body of the answer.
fn request(port: u16, method: &str, host: &str, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nAccept-Encoding: identity\r\nHost: {host}\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    let text = String::from_utf8_lossy(&answer).into_owned();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    let end = text.find("\r\n\r\n").unwrap() + 4;
    (status, answer[end..].to_vec())
}

fn get(port: u16, host: &str, path: &str) -> (u16, Vec<u8>) {
    request(port, "GET", host, path, b"")
}

fn has(body: &[u8], words: &str) -> bool {
    String::from_utf8_lossy(body).contains(words)
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// PageTests

#[test]
fn test_every_resource_id_is_unique_and_every_child_exists() {
    let ids: Vec<&str> = ap::RESOURCES.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), ids.iter().collect::<BTreeSet<_>>().len());
    for r in &ap::RESOURCES {
        for child in r.children {
            assert!(ids.contains(child));
        }
    }
}

#[test]
fn test_every_page_has_ads_trackers_and_needed_resources() {
    for (name, _) in ap::PAGES {
        let groups: BTreeSet<&str> = ap::expected(name).iter().map(|i| ap::by_id(i).unwrap().group).collect();
        assert_eq!(groups, ["ad", "tracker", "needed"].into_iter().collect(), "{name}");
    }
}

#[test]
fn test_expected_includes_the_resources_that_ad_scripts_load_themselves() {
    assert!(ap::PAGES[0].1.contains(&"gpt"));
    assert!(!ap::PAGES[0].1.contains(&"dc-pixel"));
    assert!(ap::expected("news").contains(&"dc-pixel"));
}

#[test]
fn test_the_page_asks_for_its_resources_with_the_run_id_and_never_for_children() {
    let html = ap::page_html("news", "run7", 4321);
    assert!(html.contains("http://securepubads.g.doubleclick.net/tag/js/gpt.js?r=run7"));
    assert!(!html.contains("ad.doubleclick.net"));
    assert!(html.contains("/result"));
}

#[test]
fn test_only_the_test_hosts_resolve_and_all_go_to_the_local_server() {
    let rules = ap::resolver_rules(4321);
    assert!(rules.contains("MAP securepubads.g.doubleclick.net 127.0.0.1:4321"));
    assert!(rules.contains("MAP * ~NOTFOUND"));
    assert!(rules.ends_with("EXCLUDE 127.0.0.1"));
}

// ServerTests

#[test]
fn test_requests_are_recorded_per_run_and_scripts_ask_for_their_children() {
    let s = ap::ProofServer::start(0).unwrap();
    let (code, body) = get(s.port, "securepubads.g.doubleclick.net", "/tag/js/gpt.js?r=a");
    assert_eq!(code, 200);
    assert!(has(&body, "http://ad.doubleclick.net/ddm/ad/x.gif?r=a"));
    get(s.port, "ad.doubleclick.net", "/ddm/ad/x.gif?r=a");
    get(s.port, "cdn.jsdelivr.net", "/npm/lib@1/lib.min.js?r=b");
    assert_eq!(s.hits("a"), set(&["gpt", "dc-pixel"]));
    assert_eq!(s.hits("b"), set(&["jsdelivr"]));
}

#[test]
fn test_the_page_result_is_kept_per_run() {
    let s = ap::ProofServer::start(0).unwrap();
    let body = py::dumps(&json!({"run": "a", "load": 123.4}));
    let host = format!("127.0.0.1:{}", s.port);
    request(s.port, "POST", &host, "/result", body.as_bytes());
    assert_eq!(s.result("a").unwrap()["load"], json!(123.4));
}

#[test]
fn test_the_ublock_probe_is_ready_after_three_sockets_in_a_row_did_not_arrive() {
    let s = ap::ProofServer::start(0).unwrap();
    let host = format!("127.0.0.1:{}", s.port);
    let tick = |n: i64| {
        let (code, _) = request(s.port, "POST", &host, &format!("/tick?n={n}"), b"");
        assert_eq!(code, 200);
    };
    // an HTTPError: the socket's address answers 404
    assert_eq!(get(s.port, "pagead2.googlesyndication.com", "/ws?n=0").0, 404);
    // 0 arrived: the count starts again
    for n in [0, 1, 2] {
        tick(n);
    }
    assert!(!s.ready.is_set());
    tick(3);
    assert!(s.ready.is_set());
}

#[test]
fn test_run_names_in_urls_have_no_plus() {
    let html = ap::page_html("news", "native-ubo-news-0", 1);
    let after: String = html.split("?r=").nth(1).unwrap().chars().take(20).collect();
    assert!(!after.contains('+'));
}

#[test]
fn test_pages_are_served_only_on_the_local_host_name() {
    let s = ap::ProofServer::start(0).unwrap();
    let (_, body) = get(s.port, &format!("127.0.0.1:{}", s.port), "/page/recipe?r=x");
    assert!(has(&body, "<title>recipe</title>"));
    assert_eq!(get(s.port, "cdn.jsdelivr.net", "/page/recipe?r=x").0, 404);
}

// StandInTests

#[test]
fn test_page_scripts_report_how_they_ended() {
    let html = ap::page_html("news", "run7", 4321);
    assert!(html.contains("__ok('chartbeat')"));
    assert!(html.contains("__er('chartbeat')"));
    // before any script loads
    assert!(html.find("window.__ok").unwrap() < html.find("<script src=").unwrap());
    assert!(html.contains("ok: window.__okl"));
}

#[test]
fn test_a_real_ad_script_marks_itself() {
    let s = ap::ProofServer::start(0).unwrap();
    let (_, body) = get(s.port, "static.chartbeat.com", "/js/chartbeat.js?r=a");
    assert!(has(&body, "window.__real || []).push(\"chartbeat\")"));
}

#[test]
fn test_stand_ins_are_scripts_that_loaded_without_reaching_the_server() {
    let result = json!({"ok": ["jquery", "chartbeat", "gpt"], "er": ["taboola"], "real": ["jquery"]});
    assert_eq!(
        ap::stand_ins(&result, &set(&["jquery"])).unwrap(),
        vec!["chartbeat", "gpt"]
    );
    assert!(ap::stand_ins(&json!({}), &set(&[])).unwrap().is_empty());
    // a script the server answered is never a stand-in, even when its marker is missing
    assert!(ap::stand_ins(&json!({"ok": ["gpt"], "real": []}), &set(&["gpt"]))
        .unwrap()
        .is_empty());
    // only scripts are judged this way
    assert!(
        ap::stand_ins(&json!({"ok": ["ytimg", "nonsense"], "real": []}), &set(&[]))
            .unwrap()
            .is_empty()
    );
}

// CountTests

#[test]
fn test_no_test_host_is_one_the_browser_forces_to_https() {
    let preloaded = [
        "google-analytics.com",
        "facebook.com",
        "facebook.net",
        "bing.com",
        "cloudflare.com",
        "unpkg.com",
        "stats.g.doubleclick.net",
    ];
    for r in &ap::RESOURCES {
        assert!(!preloaded.iter().any(|p| r.host.ends_with(p)), "{}", r.host);
    }
}

#[test]
fn test_reached_counts_split_ads_trackers_and_missing_needed() {
    let hits: BTreeSet<String> = ap::expected("blog")
        .into_iter()
        .filter(|i| !["gtm", "jsdelivr"].contains(i))
        .map(String::from)
        .collect();
    let c = ap::count("blog", &hits);
    let want = ap::expected("blog");
    let ads = want.iter().filter(|i| ap::by_id(i).unwrap().group != "needed").count();
    assert_eq!(c["possible"], json!(ads));
    assert_eq!(c["reached"], json!(ads - 1));
    assert_eq!(c["needed_missing"], json!(["jsdelivr"]));
}

// SettleTests

// VerdictTests

fn mode(reached: i64, load: f64, cpu: f64, mem1: f64, mem20: f64, missing: i64) -> Value {
    json!({"valid": true, "reached": reached, "possible": 40, "needed_missing": missing, "load_ms": load,
           "cpu_s_per_load": cpu, "memory_mb_1": mem1, "memory_mb_20": mem20})
}

fn met(rows: &[Value]) -> Map {
    rows.iter()
        .map(|t| (t["target"].as_str().unwrap().to_string(), t["met"].clone()))
        .collect()
}

#[test]
fn test_all_targets_met() {
    let v = ap::verdict(
        &mode(2, 80.0, 0.20, 300.0, 900.0, 0),
        &mode(2, 100.0, 0.30, 400.0, 1000.0, 0),
    )
    .unwrap();
    assert!(v.iter().all(|t| t["met"] == json!(true)));
    let targets: Vec<&str> = v.iter().map(|t| t["target"].as_str().unwrap()).collect();
    assert_eq!(
        targets,
        [
            "blocking",
            "load time",
            "cpu",
            "memory, 1 tab",
            "memory, 20 tabs",
            "breakage (test pages)",
            "stand-ins"
        ]
    );
}

#[test]
fn test_load_time_needs_ten_percent() {
    let v = met(&ap::verdict(
        &mode(2, 95.0, 0.20, 300.0, 900.0, 0),
        &mode(2, 100.0, 0.30, 400.0, 1000.0, 0),
    )
    .unwrap());
    assert_eq!(v["load time"], json!(false));
    assert_eq!(v["blocking"], json!(true));
}

#[test]
fn test_more_ads_through_more_memory_or_new_breakage_fail() {
    let v = met(&ap::verdict(
        &mode(3, 80.0, 0.20, 401.0, 900.0, 1),
        &mode(2, 100.0, 0.30, 400.0, 1000.0, 0),
    )
    .unwrap());
    assert_eq!(v["blocking"], json!(false));
    assert_eq!(v["memory, 1 tab"], json!(false));
    assert_eq!(v["memory, 20 tabs"], json!(true));
    assert_eq!(v["breakage (test pages)"], json!(false));
}

#[test]
fn test_fewer_stand_ins_than_ublock_origin_fail() {
    let with = |m: Value, n: i64| {
        let mut m = m;
        m["stand_ins"] = json!(n);
        m
    };
    let ubo = with(mode(2, 100.0, 0.30, 400.0, 1000.0, 0), 5);
    let fewer = with(mode(2, 80.0, 0.20, 300.0, 900.0, 0), 3);
    let same = with(mode(2, 80.0, 0.20, 300.0, 900.0, 0), 5);
    assert_eq!(met(&ap::verdict(&fewer, &ubo).unwrap())["stand-ins"], json!(false));
    assert_eq!(met(&ap::verdict(&same, &ubo).unwrap())["stand-ins"], json!(true));
}

#[test]
fn test_an_invalid_run_meets_nothing() {
    let mut bad = mode(2, 80.0, 0.20, 300.0, 900.0, 0);
    bad["valid"] = json!(false);
    let v = ap::verdict(&bad, &mode(2, 100.0, 0.30, 400.0, 1000.0, 0)).unwrap();
    assert!(!v.iter().any(|t| t["met"] == json!(true)));
}

// TurnTests

#[test]
fn test_the_measured_loads_are_split_into_turns_of_nearly_equal_size() {
    assert_eq!(ap::turn_sizes(15, 3).unwrap(), [5, 5, 5]);
    assert_eq!(ap::turn_sizes(16, 3).unwrap(), [6, 5, 5]);
    assert_eq!(ap::turn_sizes(5, 5).unwrap(), [1, 1, 1, 1, 1]);
    assert_eq!(ap::turn_sizes(15, 1).unwrap(), [15]);
    assert_eq!(ap::turn_sizes(17, 4).unwrap().iter().sum::<i64>(), 17);
}

#[test]
fn test_more_turns_than_loads_or_none_is_an_error() {
    for (runs, turns) in [(3, 4), (5, 0), (5, -1)] {
        assert!(matches!(ap::turn_sizes(runs, turns), Err(thoron_qa::Error::Value(_))));
    }
}

#[test]
fn test_every_turn_starts_with_another_configuration() {
    let modes: Vec<String> = ["control", "ubo", "native"].iter().map(|s| s.to_string()).collect();
    assert_eq!(ap::turn_order(&modes, 0), ["control", "ubo", "native"]);
    assert_eq!(ap::turn_order(&modes, 1), ["ubo", "native", "control"]);
    assert_eq!(ap::turn_order(&modes, 2), ["native", "control", "ubo"]);
    assert_eq!(ap::turn_order(&modes, 3), ["control", "ubo", "native"]);
    assert_eq!(ap::turn_order(&["ubo".to_string()], 5), ["ubo"]);
}

#[test]
fn test_cpu_of_a_turn_is_the_growth_of_one_browser_between_two_looks() {
    let p = |pid, ppid, cpu| Proc { pid, ppid, cpu, ws: 0 };
    let before = [p(1, 0, 10.0), p(2, 1, 4.0), p(9, 0, 100.0)];
    let after = [p(1, 0, 11.0), p(2, 1, 6.5), p(3, 1, 0.5), p(9, 0, 150.0)];
    // the browser's own tree only; a child that started in between counts with all it used
    assert!((ap::cpu_between(&before, &after, 1).unwrap() - 4.0).abs() < 1e-7);
    assert!((ap::cpu_between(&before, &after, 9).unwrap() - 50.0).abs() < 1e-7);
}

// ReportTests

fn report_mode() -> Value {
    json!({"valid": true, "reached": 2, "possible": 40, "needed_missing": 0, "load_ms": 80.0,
           "load_spread_pct": 4.0, "cpu_s_per_load": 0.2, "memory_mb_1": 300.0, "memory_mb_20": 900.0})
}

#[test]
fn test_markdown_names_every_mode_and_target_and_uses_only_short_dashes() {
    let m = report_mode();
    let modes: Map = ap::MODES.iter().map(|k| (k.to_string(), m.clone())).collect();
    let results = json!({"browser_version": "158.0.0.0", "runs": 5, "remote_delay_ms": 40, "modes": modes,
                         "verdicts": {"native": ap::verdict(&m, &m).unwrap(), "native+ubo": ap::verdict(&m, &m).unwrap()}});
    let md = ap::to_markdown(&results).unwrap();
    for k in ap::MODES {
        assert!(md.contains(&format!("| {k} |")));
    }
    assert!(md.contains("load time"));
    for dash in ['\u{2013}', '\u{2014}'] {
        assert!(!md.contains(dash));
    }
    assert!(!md.contains("in turns"));
}

#[test]
fn test_markdown_says_when_the_configurations_were_measured_in_turns() {
    let m = report_mode();
    let results = json!({"browser_version": "158.0.0.0", "runs": 15, "remote_delay_ms": 40, "turns": 3,
                         "modes": {"ubo": m.clone(), "native": m.clone()}, "verdicts": {"native": ap::verdict(&m, &m).unwrap()}});
    let md = ap::to_markdown(&results).unwrap();
    assert!(md.contains("in 3 turns"));
}

// what the Python check gave

#[test]
fn test_the_texts_are_the_python_checks() {
    assert_eq!(ap::page_html("news", "run7", 4321), golden::PROOF_PAGE_NEWS);
    assert_eq!(
        ap::page_html("recipe", "native-ubo-recipe-0", 1),
        golden::PROOF_PAGE_RECIPE
    );
    assert_eq!(ap::page_html("blog", "x\u{e9}", 1), golden::PROOF_PAGE_BLOG);
    assert_eq!(ap::resolver_rules(4321), golden::PROOF_RULES);
    let expected: Vec<String> = ap::PAGES
        .iter()
        .map(|(p, _)| {
            let ids: Vec<String> = ap::expected(p).iter().map(|s| s.to_string()).collect();
            format!("'{p}': {}", super::repr(&ids))
        })
        .collect();
    assert_eq!(format!("{{{}}}", expected.join(", ")), golden::PROOF_EXPECTED);
    let urls: Vec<String> = ap::RESOURCES.iter().map(|r| ap::url(r.id, "r1")).collect();
    assert_eq!(super::repr(&urls), golden::PROOF_URLS);

    let m = json!({"valid": true, "reached": 2, "possible": 40, "needed_missing": 0, "load_ms": 80.0,
                   "load_spread_pct": 4.0, "cpu_s_per_load": 0.2, "memory_mb_1": 300.0, "memory_mb_20": 900.0,
                   "stand_ins": 12});
    let mut native = m.clone();
    native["load_ms"] = json!(70.5);
    let results = json!({"browser_version": "158.0.0.0", "runs": 15, "remote_delay_ms": 40, "turns": 3,
                         "modes": {"control": {"valid": false, "error": "the control run is invalid"}, "ubo": m,
                                   "native": native},
                         "verdicts": {"native": ap::verdict(&native, &m).unwrap()}});
    assert_eq!(ap::to_markdown(&results).unwrap(), golden::PROOF_MD_TURNS);
    let results = json!({"browser_version": "", "runs": 5, "remote_delay_ms": 0, "modes": {"ubo": {"valid": false}},
                         "verdicts": {}});
    assert_eq!(ap::to_markdown(&results).unwrap(), golden::PROOF_MD_PLAIN);
    assert_eq!(
        py::dumps(&Value::List(ap::verdict(&native, &m).unwrap())),
        golden::PROOF_VERDICT
    );
    let count = ap::count("news", &set(&["gpt", "dc-pixel", "jquery", "fonts"]));
    assert_eq!(py::dumps(&Value::Map(count)), golden::PROOF_COUNT);
}

#[test]
fn test_a_configurations_result_is_the_python_checks() {
    let s = ap::ProofServer::start(0).unwrap();
    {
        let mut seen = s.seen.lock().unwrap();
        seen.hits
            .insert("control-news-0".into(), set(&["gpt", "jquery", "fonts"]));
        seen.hits.insert("control-recipe-1".into(), set(&["taboola"]));
        seen.hits.insert("control-blog-2".into(), set(&["fonts", "gtm"]));
        seen.results.insert(
            "control-news-0".into(),
            json!({"run": "control-news-0", "load": 10, "ok": ["gpt", "chartbeat", "jquery"], "real": ["gpt"]}),
        );
        seen.results
            .insert("control-blog-1".into(), json!({"ok": ["segment"], "real": []}));
    }
    let loads: std::collections::BTreeMap<&str, Vec<f64>> = [
        ("news", vec![100.0, 120.5, 90.25]),
        ("recipe", vec![80.0, 80.0, 81.0]),
        ("blog", vec![50.0, 60.0, 55.55]),
    ]
    .into_iter()
    .collect();
    let memory = (vec![300.123, 310.0, 305.55], vec![900.0, 950.25, 925.0]);
    let control = ap::result(&s, "control", 3, &loads, 12.3456, &memory).unwrap();
    assert_eq!(py::dumps_indent(&control, 2), golden::PROOF_RESULT_CONTROL);
    let native = ap::result(&s, "native+ubo", 3, &loads, 1.0, &memory).unwrap();
    assert_eq!(py::dumps(&native), golden::PROOF_RESULT_NATIVE);
}

/// What a page never posts, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_result_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let none = set(&[]);
    assert_eq!(
        line(ap::stand_ins(&json!({"ok": 5}), &none)),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        line(ap::stand_ins(&json!({"ok": [[1]]}), &none)),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert!(ap::stand_ins(&json!({"ok": "gpt"}), &none).unwrap().is_empty());
    assert_eq!(
        ap::stand_ins(&json!({"ok": ["gpt", 5, "gpt"], "real": {"x": 1}}), &none).unwrap(),
        ["gpt"]
    );
    assert_eq!(
        line(ap::stand_ins(&json!([]), &none)),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
}
