// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa bench`: the offline benchmark harness (ROADMAP Q.1).

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Map, Value};

use super::Temp;
use crate::bench::*;
use crate::error::Error;
use crate::http;
use crate::process::Process;
use crate::py;

fn procs() -> Vec<Proc> {
    let p = |pid, ppid, ws, cpu| Proc { pid, ppid, ws, cpu };
    vec![
        p(1, 0, 100, 5.0),
        p(10, 1, 1000, 1.0),  // browser
        p(11, 10, 200, 0.5),  // renderer
        p(12, 10, 300, 0.25), // gpu
        p(13, 11, 50, 0.25),  // grandchild
        p(20, 1, 9999, 9.0),  // unrelated
    ]
}

fn pids(found: Vec<&Proc>) -> Vec<u64> {
    let mut pids: Vec<u64> = found.iter().map(|p| p.pid).collect();
    pids.sort();
    pids
}

#[test]
fn test_tree_includes_every_descendant_and_nothing_else() {
    assert_eq!(pids(tree(&procs(), 10).unwrap()), vec![10, 11, 12, 13]);
}

#[test]
fn test_totals() {
    assert_eq!(total(&procs(), 10, "ws").unwrap(), 1550.0);
    assert_eq!(total(&procs(), 10, "cpu").unwrap(), 2.0);
}

#[test]
fn test_linux_private_memory_is_read_from_smaps_rollup_and_an_unreadable_one_is_never_counted_as_nothing() {
    let rollup = "55d0c0de0000-7ffd0000f000 ---p 00000000 fd:01 0                          [rollup]\n\
                  Rss:              204800 kB\nPss:              150000 kB\nShared_Clean:      80000 kB\n\
                  Shared_Dirty:       4000 kB\nPrivate_Clean:      20000 kB\nPrivate_Dirty:     100800 kB\n\
                  Swap:                  0 kB\n";
    assert_eq!(smaps_private(rollup), Some(120800 * 1024));
    assert_eq!(smaps_private("Rss: 1 kB\nPrivate_Dirty: 2 kB\n"), None);
    assert_eq!(smaps_private("Private_Clean: x kB\nPrivate_Dirty: 2 kB\n"), None);
    // what a read of the file says (seen on Linux 6.18): a process that ended and is not yet reaped fails with
    // ESRCH and holds nothing; a reaped one is gone; one the system refuses (EACCES) is marked
    let os = |code| Err(std::io::Error::from_raw_os_error(code));
    assert_eq!(private_of(Ok(rollup.to_string())), Some(120800 * 1024));
    assert_eq!(private_of(os(3)), Some(0)); // ESRCH
    assert_eq!(
        private_of(Err(std::io::Error::from(std::io::ErrorKind::NotFound))),
        None
    );
    assert_eq!(private_of(os(13)), Some(UNREADABLE)); // EACCES
    assert_eq!(private_of(Ok(String::new())), Some(UNREADABLE));
    // a renderer whose memory the system would not show stops the measure; one outside the tree does not
    let mut all = procs();
    all.push(Proc {
        pid: 14,
        ppid: 11,
        ws: UNREADABLE,
        cpu: 0.0,
    });
    let e = total(&all, 10, "ws").unwrap_err().to_string();
    assert!(e.contains("process 14 could not be read"), "{e}");
    all.last_mut().unwrap().ppid = 1;
    assert_eq!(total(&all, 10, "ws").unwrap(), 1550.0);
    assert_eq!(total(&all, 10, "cpu").unwrap(), 2.0);
}

#[test]
fn test_missing_root_is_an_error() {
    assert!(matches!(tree(&procs(), 99), Err(Error::Bench(_))));
}

#[test]
fn test_a_cycle_of_reused_ids_ends() {
    // Windows reuses ids: 30 names 31 as its parent and 31 names 30 (a stuck benchmark run, 2026-11-20)
    let mut all = procs();
    all.extend([
        Proc {
            pid: 30,
            ppid: 31,
            ws: 1,
            cpu: 0.0,
        },
        Proc {
            pid: 31,
            ppid: 30,
            ws: 2,
            cpu: 0.0,
        },
        Proc {
            pid: 32,
            ppid: 32,
            ws: 4,
            cpu: 0.0,
        },
    ]);
    assert_eq!(pids(tree(&all, 30).unwrap()), vec![30, 31]);
    assert_eq!(total(&all, 31, "ws").unwrap(), 3.0);
    assert_eq!(
        tree(&all, 32).unwrap().iter().map(|p| p.pid).collect::<Vec<_>>(),
        vec![32]
    );
}

fn number(s: &Map, key: &str) -> f64 {
    s[key].as_f64().unwrap()
}

#[test]
fn test_median_and_spread() {
    let s = summarise(&[100.0, 102.0, 98.0, 101.0, 99.0], 0.0).unwrap();
    assert_eq!(number(&s, "median"), 100.0);
    assert!((number(&s, "spread_pct") - 4.0).abs() < 1e-7);
    assert_eq!(s["runs"], json!(5));
    assert_eq!(s["repeatable"], json!(false)); // 4 % > 3 %
}

#[test]
fn test_repeatable_within_three_percent() {
    assert_eq!(
        summarise(&[100.0, 101.0, 99.5], 0.0).unwrap()["repeatable"],
        json!(true)
    );
}

#[test]
fn test_near_zero_measure_uses_its_floor() {
    let values = [0.10, 0.14, 0.12, 0.11, 0.13]; // 33 % spread, 0.04 points apart
    assert_eq!(summarise(&values, 0.0).unwrap()["repeatable"], json!(false));
    let s = summarise(&values, repeatable_floor("idle_cpu_pct")).unwrap();
    assert_eq!(s["repeatable"], json!(true));
    assert!((number(&s, "range") - 0.04).abs() < 1e-7);
    assert_eq!(summarise(&[0.1, 0.5, 0.3], 0.1).unwrap()["repeatable"], json!(false));
    // 0.4 points apart
}

#[test]
fn test_zero_median_runs_use_the_unrounded_cpu_range() {
    let floor = repeatable_floor("idle_cpu_pct");
    for (peak, expected) in [(0.0, true), (0.1, true), (0.101, false), (5.0, false)] {
        let s = summarise(&[0.0, 0.0, peak], floor).unwrap();
        assert_eq!(s["repeatable"], json!(expected), "peak {peak}");
    }
}

fn results(entries: Vec<(&str, Value)>) -> Map {
    entries.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

#[test]
fn test_markdown_names_the_floor() {
    let md = to_markdown(&results(vec![
        ("browser", json!("thoron")),
        ("version", json!("158")),
        ("idle_cpu_pct", Value::Map(summarise(&[0.10, 0.14, 0.12], 0.1).unwrap())),
    ]));
    assert!(
        md.contains("the unrounded range across runs is at most 0.1 percentage points"),
        "{md}"
    );
}

#[test]
fn test_markdown_names_the_floor_of_a_busy_tabs_measure() {
    let md = to_markdown(&results(vec![
        ("browser", json!("thoron")),
        ("version", json!("158")),
        (
            "idle_cpu_20_busy_tabs_pct",
            Value::Map(summarise(&[0.10, 0.14, 0.12], 0.1).unwrap()),
        ),
    ]));
    assert!(
        md.contains(
            "idle_cpu_20_busy_tabs_pct also counts as repeatable if the unrounded range across runs is at most 0.1 percentage points."
        ),
        "{md}"
    );
}

#[test]
fn test_a_busy_tabs_measure_near_zero_has_the_idle_cpu_floor() {
    assert_eq!(repeatable_floor("idle_cpu_20_busy_tabs_pct"), 0.1);
    assert_eq!(repeatable_floor("memory_20_tabs_mb"), 0.0);
}

#[test]
fn test_needs_three_runs() {
    assert!(matches!(summarise(&[1.0, 2.0], 0.0), Err(Error::Bench(_))));
}

#[test]
fn test_series_agree_although_a_single_run_was_thrown_off() {
    // one slow run in the second series (another program's work) makes the per-run spread large; the medians of
    // the three series still agree within 3 %
    let s = summarise_series(
        &[
            vec![250.0, 252.0, 255.0, 251.0, 253.0],
            vec![251.0, 297.0, 254.0, 250.0, 252.0],
            vec![249.0, 253.0, 252.0, 251.0, 254.0],
        ],
        0.0,
    )
    .unwrap();
    assert_eq!(s["series_medians"], json!([252.0, 252.0, 252.0]));
    assert_eq!(s["series_repeatable"], json!(true));
    assert_eq!(s["repeatable"], json!(false)); // the per-run spread is still reported, and above 3 %
    assert_eq!(s["runs"], json!(15));
}

#[test]
fn test_series_that_disagree_are_not_repeatable() {
    let s = summarise_series(&[vec![100.0, 101.0, 102.0], vec![110.0, 111.0, 112.0]], 0.0).unwrap();
    assert_eq!(number(&s, "series_spread_pct"), py::round(10.0 / 106.0 * 100.0, 1));
    assert_eq!(s["series_repeatable"], json!(false));
}

#[test]
fn test_an_empty_series_among_full_ones_is_refused_as_statistics_refused_it() {
    let e = summarise_series(&[vec![100.0, 101.0, 102.0], vec![]], 0.0).unwrap_err();
    assert_eq!(e.line(), "statistics.StatisticsError: no median for empty data");
    // fewer than 3 runs in all is still bench.py's own refusal, met first
    let e = summarise_series(&[vec![100.0], vec![]], 0.0).unwrap_err();
    assert_eq!(e.line(), "BenchError: at least 3 runs are needed");
}

#[test]
fn test_a_measure_near_zero_uses_its_floor_across_series() {
    let s = summarise_series(&[vec![0.0, 0.1, 0.0], vec![0.1, 0.1, 0.0]], 0.1).unwrap();
    assert_eq!(s["series_repeatable"], json!(true));
}

#[test]
fn test_zero_median_series_use_the_range_of_the_medians() {
    let floor = repeatable_floor("idle_cpu_20_busy_tabs_pct");
    for (peak, expected) in [(0.0, true), (0.1, true), (0.101, false), (5.0, false)] {
        // The spike in the first series changes the range of the runs but leaves its median at zero.
        let series = [vec![0.0, 0.0, 8.0], vec![0.0; 3], vec![peak; 3]];
        let s = summarise_series(&series, floor).unwrap();
        assert_eq!(s["series_repeatable"], json!(expected), "peak median {peak}");
    }
}

#[test]
fn test_zero_median_spread_is_distinct_from_no_variation() {
    let zeros = summarise(&[0.0; 3], 0.1).unwrap();
    assert_eq!(number(&zeros, "spread_pct"), 0.0);
    assert!(!zeros.contains_key("spread_defined"));
    let small = summarise(&[0.01, 0.02, 0.03], 0.1).unwrap();
    assert_eq!(number(&small, "spread_pct"), 100.0);
    assert!(!small.contains_key("spread_defined"));
    let negative = summarise(&[-1.0, -1.0, 0.0], 0.1).unwrap();
    assert_eq!(number(&negative, "spread_pct"), 100.0);
    assert_eq!(negative["repeatable"], json!(false));

    let runs = summarise(&[0.0, 0.0, 0.101], 0.1).unwrap();
    assert_eq!(runs.get("spread_defined"), Some(&json!(false)));
    assert_eq!(number(&runs, "spread_pct"), 0.0);
    let md = to_markdown(&results(vec![("idle_cpu_pct", Value::Map(runs))]));
    assert!(md.contains("| idle_cpu_pct | 0.0 | n/a | 3 | no |"), "{md}");
    assert!(md.contains("unrounded range across runs"), "{md}");

    // The pooled median is positive even though two of the three series have a median of zero.
    let series = [vec![0.0, 0.0, 1.0], vec![0.0, 0.0, 1.0], vec![1.0; 3]];
    let summary = summarise_series(&series, 0.1).unwrap();
    assert!(!summary.contains_key("spread_defined"));
    assert_eq!(summary.get("series_spread_defined"), Some(&json!(false)));
    let md = to_markdown(&results(vec![("idle_cpu_pct", Value::Map(summary))]));
    assert!(md.contains("| 100.0 % | 9 | 0.0, 0.0, 1.0 | n/a | no |"), "{md}");
    assert!(md.contains("unrounded range across series medians"), "{md}");
}

#[test]
fn test_the_report_shows_both_spreads() {
    let md = to_markdown(&results(vec![
        ("browser", json!("thoron.exe")),
        ("version", json!("")),
        (
            "startup_ms",
            Value::Map(
                summarise_series(
                    &[
                        vec![250.0, 252.0, 255.0],
                        vec![251.0, 297.0, 254.0],
                        vec![249.0, 253.0, 252.0],
                    ],
                    0.0,
                )
                .unwrap(),
            ),
        ),
    ]));
    assert!(md.contains("Medians of the series"));
    assert!(md.contains("252.0, 254.0, 252.0"));
    assert!(md.starts_with("# Benchmark: thoron.exe\n\n"));
}

#[test]
fn test_records_the_first_ping_and_serves_the_page() {
    let server = PingServer::new().unwrap();
    let page = String::from_utf8(http::get(&server.url("page"), 5.0).unwrap()).unwrap();
    assert!(page.contains("/ping"));
    assert!(!page.replace(&server.base, "").contains("http://")); // nothing outside the local server
    let t0 = py::perf_counter();
    http::get(&server.url("ping"), 5.0).unwrap();
    assert!(server.wait(5.0));
    assert!(server.first_ping().unwrap() >= t0);
}

#[test]
fn test_the_first_ping_is_timed_with_the_fine_clock() {
    // monotonic() ticks only every 15.6 ms on Windows, 5 % of a start; perf_counter() does not
    let server = PingServer::with_clock(|| 1234.5).unwrap();
    http::get(&server.url("ping"), 5.0).unwrap();
    assert!(server.wait(5.0));
    assert_eq!(server.first_ping(), Some(1234.5));
}

#[test]
fn test_a_page_server_counts_the_different_pages_that_pinged() {
    let server = PingServer::new().unwrap();
    let ping = server.url("ping");
    let one = [("Referer", "http://site-1.test:1/page?1")];
    let two = [("Referer", "http://site-2.test:1/page?2")];
    http::fetch("GET", &ping, None, &one, 5.0).unwrap();
    http::fetch("GET", &ping, None, &one, 5.0).unwrap();
    http::fetch("GET", &ping, None, &two, 5.0).unwrap();
    http::get(&server.url("page"), 5.0).unwrap();
    assert_eq!(server.loaded(), 2);
}

#[test]
fn test_the_busy_page_pings_only_while_hidden_and_keeps_its_work() {
    let html = busy_page();
    assert!(html.contains("setInterval"), "timer");
    assert!(html.contains("requestAnimationFrame"), "frame loop");
    assert!(
        html.contains("@keyframes") && html.contains("animation:"),
        "css animation"
    );
    assert!(html.contains("visibilitychange"), "visibility change");
    assert_eq!(html.matches("/ping").count(), 1, "{html}");
    let at = html.find("/ping").unwrap();
    let start = html[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = html[at..].find('\n').map_or(html.len(), |i| at + i);
    let line = &html[start..end];
    assert!(
        line.contains("document.hidden") && line.contains("fetch('/ping')"),
        "{line}"
    );
}

#[test]
fn test_the_page_server_serves_the_busy_page_at_busy_and_the_still_page_elsewhere() {
    let server = PingServer::new().unwrap();
    let busy = String::from_utf8(http::get(&server.url("busy?3"), 5.0).unwrap()).unwrap();
    let still = String::from_utf8(http::get(&server.url("page"), 5.0).unwrap()).unwrap();
    assert_eq!(busy, busy_page());
    assert_eq!(still, page());
    assert!(busy.contains("requestAnimationFrame"));
    assert!(!still.contains("requestAnimationFrame"));
}

#[test]
fn test_each_start_opens_a_copy_of_the_one_prepared_profile() {
    let tmp = Temp::new("bench-copies");
    let work = tmp.path().to_path_buf();
    let template = work.join("template");
    fs::create_dir_all(&template).unwrap();
    fs::write(template.join("made-by-a-start"), "yes").unwrap();
    let seen: Rc<RefCell<Vec<(String, PathBuf)>>> = Rc::default();
    let seen_by_launch = seen.clone();
    let given = template.clone();
    let env = Env {
        startup_template: Box::new(move |_, _, _, _| Ok(given.clone())),
        launch: Box::new(move |_, profile, urls, _| {
            seen_by_launch.borrow_mut().push((
                fs::read_to_string(profile.join("made-by-a-start")).unwrap(),
                profile.to_path_buf(),
            ));
            http::get(&urls[0].replace("/page", "/ping"), 5.0)?;
            Ok(Process::fake(1))
        }),
        stop: Box::new(|_, profile| fs::remove_dir_all(profile).unwrap()),
        ..Env::default()
    };
    let values = run_startup_with(&env, Path::new("thoron.exe"), &work, 3, 60.0).unwrap();
    assert_eq!(values.len(), 3);
    let seen = seen.borrow();
    assert_eq!(
        seen.iter().map(|(made, _)| made.as_str()).collect::<Vec<_>>(),
        vec!["yes"; 3]
    );
    let profiles: std::collections::HashSet<&PathBuf> = seen.iter().map(|(_, p)| p).collect();
    assert_eq!(profiles.len(), 3); // a copy of its own each time
    assert!(!profiles.contains(&template)); // never the prepared one itself
    assert!(!template.exists()); // removed at the end
}

/// A page server that never sees its page load (or does), for the template's failures.
struct Never(bool);

impl Pages for Never {
    fn url(&self, _: &str) -> String {
        "http://127.0.0.1:1/page".into()
    }

    fn wait(&self, _: f64) -> bool {
        self.0
    }

    fn first_ping(&self) -> Option<f64> {
        None
    }

    fn loaded(&self) -> usize {
        0
    }
}

#[test]
fn test_a_template_that_fails_is_stopped_and_removed() {
    // a page that never loads, DevTools that do not answer, a launch that fails: a clear error, the browser's
    // tree stopped and no half-made profile left in the work folder
    for (name, want) in [
        ("never loads", "did not load"),
        ("devtools", "DevTools did not"),
        ("launch", "no such program"),
    ] {
        let tmp = Temp::new(&format!("bench-template-{}", name.replace(' ', "-")));
        let work = tmp.path().to_path_buf();
        let stopped = Rc::new(RefCell::new(0));
        let counted = stopped.clone();
        let loads = name != "never loads";
        let fails = name == "launch";
        let env = Env {
            ping_server: Box::new(move || Ok(Box::new(Never(loads)) as Box<dyn Pages>)),
            launch: Box::new(move |_, _, _, _| {
                if fails {
                    Err(Error::Os("no such program".into()))
                } else {
                    Ok(Process::fake(1))
                }
            }),
            port_file: Box::new(|_, _| Err(Error::Os("DevTools did not answer".into()))),
            sleep: Box::new(|_| {}),
            stop: Box::new(move |_, profile| {
                *counted.borrow_mut() += 1;
                fs::remove_dir_all(profile).unwrap();
            }),
            ..Env::default()
        };
        let err = startup_template_with(&env, Path::new("thoron.exe"), &work, 1.0).unwrap_err();
        assert!(matches!(err, Error::Bench(_)), "{name}");
        assert!(err.to_string().contains(want), "{name}: {err}");
        assert_eq!(fs::read_dir(&work).unwrap().count(), 0, "{name}");
        assert_eq!(*stopped.borrow(), if name == "launch" { 0 } else { 1 }, "{name}");
    }
}

/// A page server that names its pages after the path asked for, for the memory run's addresses.
struct Named;

impl Pages for Named {
    fn url(&self, name: &str) -> String {
        format!("http://127.0.0.1:1/{name}")
    }

    fn wait(&self, _: f64) -> bool {
        true
    }

    fn first_ping(&self) -> Option<f64> {
        None
    }

    fn loaded(&self) -> usize {
        0
    }
}

#[test]
fn test_the_memory_run_starts_on_a_site_of_its_own() {
    let tmp = Temp::new("bench-memory-sites");
    for (sites, want) in [
        (true, "http://site-0.test:1/page?0"),
        (false, "http://127.0.0.1:1/page?0"),
    ] {
        let seen: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let recorded = seen.clone();
        let env = Env {
            ping_server: Box::new(|| Ok(Box::new(Named) as Box<dyn Pages>)),
            launch: Box::new(move |_, _, urls, _| {
                recorded.borrow_mut().push(urls.to_vec());
                Err(Error::Os("stop here".into()))
            }),
            ..Env::default()
        };
        // the harness's own measures, as main calls them: only the launch is replaced
        let measure = if sites { &env.run_memory_sites } else { &env.run_memory };
        let err = measure(&env, Path::new("thoron.exe"), tmp.path(), 1, 1).unwrap_err();
        assert_eq!(err.to_string(), "stop here");
        assert_eq!(seen.borrow()[0], vec![want.to_string()]);
    }
}

#[test]
fn test_a_site_address_names_a_site_of_its_own() {
    assert_eq!(
        site_url("http://127.0.0.1:8123/page?7", 7).unwrap(),
        "http://site-7.test:8123/page?7"
    );
    assert_eq!(
        site_url("http://127.0.0.1:9000/page?12", 12).unwrap(),
        "http://site-12.test:9000/page?12"
    );
    let err = site_url("http://example.com/page?1", 1).unwrap_err();
    assert!(matches!(err, Error::Bench(_)));
    assert!(err.to_string().contains("http://example.com/page?1"), "{err}");
}

#[test]
fn test_tab_addresses_are_a_site_of_their_own() {
    let urls = tab_urls(&Named, 3, true).unwrap();
    assert_eq!(
        urls,
        vec![
            "http://site-0.test:1/page?0",
            "http://site-1.test:1/page?1",
            "http://site-2.test:1/page?2",
        ]
    );
    let distinct: std::collections::HashSet<&String> = urls.iter().collect();
    assert_eq!(distinct.len(), urls.len());
    let urls = tab_urls(&Named, 3, false).unwrap();
    assert_eq!(
        urls,
        vec![
            "http://127.0.0.1:1/page?0",
            "http://127.0.0.1:1/page?1",
            "http://127.0.0.1:1/page?2",
        ]
    );
}

#[test]
fn test_a_memory_run_fails_when_the_tabs_did_not_load_their_pages() {
    let tmp = Temp::new("bench-memory-unloaded");
    let env = Env {
        ping_server: Box::new(|| Ok(Box::new(Named) as Box<dyn Pages>)),
        launch: Box::new(|_, _, _, _| Ok(Process::fake(1))),
        sleep: Box::new(|_| {}),
        stop: Box::new(|_, _| {}),
        ..Env::default()
    };
    let err = run_memory_with(&env, Path::new("thoron.exe"), tmp.path(), 1, 1, 0.0, false).unwrap_err();
    assert_eq!(err.to_string(), "only 0 of the 1 tabs loaded their page");
}

/// A page server that says `loaded` pages pinged, for the busy-tab run's failure.
struct Loaded(usize);

impl Pages for Loaded {
    fn url(&self, name: &str) -> String {
        format!("http://127.0.0.1:1/{name}")
    }

    fn wait(&self, _: f64) -> bool {
        true
    }

    fn first_ping(&self) -> Option<f64> {
        None
    }

    fn loaded(&self) -> usize {
        self.0
    }
}

#[test]
fn test_a_busy_tab_run_fails_when_a_busy_tab_is_not_in_the_background() {
    let tmp = Temp::new("bench-busy-short");
    let devtools = http::Server::start(|_, reply| {
        let _ = reply.send(200, &[("Content-Type", "application/json")], b"{}");
    })
    .unwrap();
    let port = devtools.port();
    let sleeps: Rc<RefCell<Vec<f64>>> = Rc::default();
    let slept = sleeps.clone();
    let env = Env {
        ping_server: Box::new(|| Ok(Box::new(Loaded(2)) as Box<dyn Pages>)),
        launch: Box::new(move |_, profile, _, _| {
            fs::write(profile.join("DevToolsActivePort"), format!("{port}\n")).unwrap();
            Ok(Process::fake(1))
        }),
        sleep: Box::new(move |seconds| slept.borrow_mut().push(seconds)),
        stop: Box::new(|_, _| {}),
        ..Env::default()
    };
    let err = run_busy_tabs_with(&env, Path::new("thoron.exe"), tmp.path(), 1, 2, 30.0, 5.0).unwrap_err();
    assert_eq!(err.to_string(), "only 1 of the 2 busy tabs are in the background");
    assert_eq!(*sleeps.borrow(), vec![5.0]);
}

/// A page server whose first page never loads.
struct Stuck;

impl Pages for Stuck {
    fn url(&self, name: &str) -> String {
        Loaded(0).url(name)
    }

    fn wait(&self, _: f64) -> bool {
        false
    }

    fn first_ping(&self) -> Option<f64> {
        None
    }

    fn loaded(&self) -> usize {
        0
    }
}

#[test]
fn test_a_first_page_that_never_loads_is_opened_through_devtools() {
    let tmp = Temp::new("bench-first-page");
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = asked.clone();
    let devtools = http::Server::start(move |request, reply| {
        heard
            .lock()
            .unwrap()
            .push(format!("{} {}", request.method, request.path));
        let body: &[u8] = if request.path == "/json/list" {
            br#"[{"type": "service_worker", "id": "W"}, {"type": "page", "id": "T"}]"#
        } else {
            b"{}"
        };
        let _ = reply.send(200, &[("Content-Type", "application/json")], body);
    })
    .unwrap();
    let port = devtools.port();
    let env = Env {
        ping_server: Box::new(|| Ok(Box::new(Stuck) as Box<dyn Pages>)),
        launch: Box::new(move |_, profile, _, _| {
            fs::write(profile.join("DevToolsActivePort"), format!("{port}\n")).unwrap();
            Ok(Process::fake(1))
        }),
        sleep: Box::new(|_| {}),
        stop: Box::new(|_, _| {}),
        ..Env::default()
    };
    run_memory_with(&env, Path::new("chrome.exe"), tmp.path(), 1, 2, 0.0, false).unwrap_err();
    assert_eq!(
        *asked.lock().unwrap(),
        vec![
            "GET /json/list",
            "PUT /json/new?http://127.0.0.1:1/page?0",
            "GET /json/close/T",
            "PUT /json/new?http://127.0.0.1:1/page?1",
        ]
    );
}

#[test]
fn test_the_launch_maps_test_names_to_this_pc() {
    let args = launch_command(
        Path::new("thoron.exe"),
        Path::new("p"),
        &["http://site-0.test:1/page?0".into()],
        false,
    );
    let rule = "--host-resolver-rules=MAP *.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1";
    assert_eq!(args.iter().filter(|a| a.as_str() == rule).count(), 1);
    let no_https_first = format!("--disable-features={}", crate::adblock_cosmetic_check::NO_HTTPS_FIRST);
    assert_eq!(args.iter().filter(|a| a.as_str() == no_https_first.as_str()).count(), 1);
    let args = launch_command(
        Path::new("thoron.exe"),
        Path::new("p"),
        &["http://127.0.0.1:1/page".into()],
        false,
    );
    assert!(!args.iter().any(|a| a.contains("--host-resolver-rules")));
    assert!(!args.iter().any(|a| a.contains("--disable-features")));
}

#[test]
fn test_the_browsers_look_for_no_proxy() {
    // Windows' proxy detection (WPAD) held some starts 400 ms; the harness's pages are all on 127.0.0.1
    let args = launch_command(
        Path::new("thoron.exe"),
        Path::new("p"),
        &["http://127.0.0.1:1/page".into()],
        false,
    );
    assert!(args.contains(&"--no-proxy-server".to_string()));
    // each of the five command lines the harness starts
    assert_eq!(include_str!("../bench.rs").matches("NO_PROXY.into(),").count(), 5);
}

#[test]
fn test_listens_on_loopback_only() {
    let server = PingServer::new().unwrap();
    assert!(server.base.starts_with("http://127.0.0.1:"));
}

#[test]
fn test_markdown_and_json() {
    let results = results(vec![
        ("browser", json!("thoron.exe")),
        ("version", json!("158.0.8127.30")),
        (
            "startup_ms",
            Value::Map(summarise(&[500.0, 505.0, 495.0], 0.0).unwrap()),
        ),
    ]);
    let md = to_markdown(&results);
    assert!(md.contains("| startup_ms | 500.0 | 2.0 % | 3 | yes |"), "{md}");
    py::loads(&py::dumps(&Value::Map(results))).unwrap();
}

fn options(work: &Path, out: &Path, runs: i64, startup_runs: i64, warmup: i64) -> Options {
    Options {
        browser: PathBuf::from("b.exe"),
        work: work.to_path_buf(),
        runs,
        startup_runs,
        warmup,
        profiles: false,
        profile_windows: false,
        series: 1,
        tabs: None,
        busy_tabs: None,
        different_sites: false,
        label: String::new(),
        out: out.to_path_buf(),
        md: None,
    }
}

#[test]
fn test_start_up_takes_its_own_number_of_runs() {
    let tmp = Temp::new("bench-warmup");
    let asked: Rc<RefCell<Vec<(&'static str, i64)>>> = Rc::default();
    let fake = |name: &'static str, asked: Rc<RefCell<Vec<(&'static str, i64)>>>| {
        move |runs: i64| {
            asked.borrow_mut().push((name, runs));
            Ok(vec![100.0; runs as usize])
        }
    };
    let (s, m, i) = (
        fake("startup", asked.clone()),
        fake("memory", asked.clone()),
        fake("idle", asked.clone()),
    );
    let env = Env {
        run_startup: Box::new(move |_, _, _, runs| s(runs)),
        run_memory: Box::new(move |_, _, _, runs, _| m(runs)),
        run_idle_cpu: Box::new(move |_, _, _, runs| i(runs)),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        main(
            &env,
            &options(tmp.path(), &out, 5, STARTUP_RUNS, 2),
            &mut printed,
            &mut err
        ),
        0
    );
    let last = |name: &str| asked.borrow().iter().rev().find(|(n, _)| *n == name).map(|(_, r)| *r);
    assert_eq!(
        (last("startup"), last("memory"), last("idle")),
        (Some(STARTUP_RUNS + 2), Some(7), Some(7))
    );
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(written["startup_ms"]["runs"], json!(STARTUP_RUNS));
    main(&env, &options(tmp.path(), &out, 5, 9, 1), &mut printed, &mut err);
    assert_eq!(last("startup"), Some(10));
}

#[test]
fn test_the_warmup_runs_are_dropped() {
    assert_eq!(
        without_warmup(&[1469.0, 515.0, 563.0, 719.0, 672.0, 600.0], 1),
        vec![515.0, 563.0, 719.0, 672.0, 600.0]
    );
    assert_eq!(without_warmup(&[1.0, 2.0, 3.0], 0), vec![1.0, 2.0, 3.0]);
}

#[test]
fn test_the_report_files_and_what_is_printed() {
    let tmp = Temp::new("bench-report");
    let env = Env {
        run_startup: Box::new(|_, _, _, runs| Ok((0..runs).map(|i| 300.0 + i as f64).collect())),
        run_memory: Box::new(|_, _, _, runs, tabs| Ok(vec![100.0 * tabs as f64; runs as usize])),
        run_idle_cpu: Box::new(|_, _, _, runs| Ok(vec![0.1; runs as usize])),
        ..Env::default()
    };
    let out = tmp.path().join("perf").join("r.json");
    let md = tmp.path().join("r.md");
    let mut a = options(tmp.path(), &out, 3, 3, 1);
    a.md = Some(md.clone());
    a.label = "Thoron 159".into();
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(main(&env, &a, &mut printed, &mut err), 0);
    let json_text = fs::read_to_string(&out).unwrap();
    let want_start = if cfg!(windows) {
        "{\r\n  \"browser\": \"Thoron 159\",\r\n  \"version\": \"\",\r\n  \"binary_sha256\": \"\",\r\n  \"warmup\": 1,\r\n  \"startup_ms\": {\r\n    \"median\": 302.0,"
    } else {
        "{\n  \"browser\": \"Thoron 159\",\n  \"version\": \"\",\n  \"binary_sha256\": \"\",\n  \"warmup\": 1,\n  \"startup_ms\": {\n    \"median\": 302.0,"
    };
    assert!(json_text.starts_with(want_start), "{json_text}");
    let md_text = fs::read_to_string(&md).unwrap();
    assert!(!md_text.contains('\r'));
    assert_eq!(String::from_utf8(printed).unwrap(), format!("{md_text}\n"));
    assert!(
        md_text.contains("| memory_20_tabs_mb | 2000.0 | 0.0 % | 3 | yes |"),
        "{md_text}"
    );
    assert!(md_text.ends_with(
        "idle_cpu_pct also counts as repeatable if the unrounded range across runs is at most 0.1 percentage points.\n"
    ));
}

#[test]
fn test_a_failed_measure_is_reported_as_bench_says_it() {
    let tmp = Temp::new("bench-fails");
    let env = Env {
        run_startup: Box::new(|_, _, _, _| Err(Error::Bench("the page did not load within 60 s".into()))),
        ..Env::default()
    };
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        main(
            &env,
            &options(tmp.path(), &tmp.path().join("r.json"), 5, 30, 1),
            &mut printed,
            &mut err
        ),
        1
    );
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "bench: the page did not load within 60 s\n"
    );
    assert!(!tmp.path().join("r.json").exists());
}

#[test]
fn test_the_picker_is_told_by_its_address() {
    assert!(picker_ready(&json!([{"type": "browser_ui", "url": "chrome://profile-picker/"}])).unwrap());
    assert!(!picker_ready(&json!([{"type": "page", "url": "chrome://newtab/"}])).unwrap());
    assert!(!picker_ready(&json!([])).unwrap());
    assert_eq!(PROFILES.len(), 4);
}

#[test]
fn test_four_windows_are_four_pages() {
    let pages = vec![json!({"type": "page", "url": "chrome://newtab/"}); 3];
    assert!(!profile_windows_ready(&Value::List(pages.clone())).unwrap());
    let mut more = pages.clone();
    more.push(json!({"type": "service_worker", "url": "x"}));
    assert!(!profile_windows_ready(&Value::List(more)).unwrap());
    let mut four = pages;
    four.push(json!({"type": "page", "url": "about:blank"}));
    assert!(profile_windows_ready(&Value::List(four)).unwrap());
}

/// A Local State of another shape ends as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_local_state_of_another_shape_ends_as_python_ended() {
    let tmp = Temp::new("bench-windows-shape");
    let root = tmp.path();
    let ended = |text: &str| {
        fs::write(root.join("Local State"), text).unwrap();
        windows_template(root).map_err(|e| e.line())
    };
    assert_eq!(
        ended("[1]"),
        Err("AttributeError: 'list' object has no attribute 'setdefault'".into())
    );
    assert_eq!(
        ended(r#"{"profile": [1]}"#),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        ended(r#"{"profile": "x"}"#),
        Err("TypeError: 'str' object does not support item assignment".into())
    );
    assert_eq!(
        ended(r#"{"profile": null}"#),
        Err("TypeError: 'NoneType' object does not support item assignment".into())
    );
}

#[test]
fn test_the_four_profiles_open_together() {
    let tmp = Temp::new("bench-windows");
    let root = tmp.path();
    fs::write(
        root.join("Local State"),
        r#"{"profile": {"info_cache": {}}, "other": 1}"#,
    )
    .unwrap();
    windows_template(root).unwrap();
    let state = py::loads(&fs::read_to_string(root.join("Local State")).unwrap()).unwrap();
    assert_eq!(state["profile"]["show_picker_on_startup"], json!(false));
    assert_eq!(state["profile"]["last_active_profiles"], json!(PROFILES));
    assert!(state["profile"].get("info_cache").is_some());
    // written as json.dumps writes it, the keys in their order
    assert_eq!(
        fs::read_to_string(root.join("Local State")).unwrap(),
        r#"{"profile": {"info_cache": {}, "show_picker_on_startup": false, "last_active_profiles": ["Default", "Profile 1", "Profile 2", "Profile 3"]}, "other": 1}"#
    );
}

#[test]
fn test_an_empty_file_is_waited_for() {
    // the port file is read only once the browser has written it (an empty file is still being written)
    let tmp = Temp::new("bench-port");
    let port_file = tmp.path().join("DevToolsActivePort");
    fs::write(&port_file, "").unwrap();
    let later = port_file.clone();
    let writer = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        fs::write(later, "9\n/devtools/browser/x\n").unwrap();
    });
    let started = std::time::Instant::now();
    open_tabs(tmp.path(), &[], 10.0).unwrap();
    writer.join().unwrap();
    assert!(started.elapsed().as_secs_f64() >= 0.4);
}

#[test]
fn test_no_file_in_time() {
    let tmp = Temp::new("bench-noport");
    assert!(matches!(open_tabs(tmp.path(), &[], 0.5), Err(Error::Bench(_))));
}

#[test]
fn test_the_port_file_gives_the_first_line() {
    let tmp = Temp::new("bench-portfile");
    fs::write(tmp.path().join("DevToolsActivePort"), "9222\n/devtools/browser/x").unwrap();
    assert_eq!(port_file(tmp.path(), 1.0).unwrap(), 9222);
    let missing = Temp::new("bench-portfile-missing");
    assert_eq!(
        port_file(missing.path(), 0.1).unwrap_err(),
        Error::Bench("DevTools did not start".into())
    );
}

/// A DevTools listing of another shape, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_listing_of_another_shape_ends_as_python_ended() {
    let line = |r: crate::error::Result<bool>| r.map_err(|e| e.line());
    let no_get = || Err("AttributeError: 'str' object has no attribute 'get'".to_string());
    assert_eq!(
        line(picker_ready(&json!(5))),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(line(picker_ready(&json!(["x"]))), no_get());
    assert_eq!(line(picker_ready(&json!({"a": 1}))), no_get());
    // any() stops at the first target that holds the picker
    assert_eq!(
        line(picker_ready(&json!([{"url": "chrome://profile-picker/"}, "x"]))),
        Ok(true)
    );
    assert_eq!(line(picker_ready(&json!([{"url": null}]))), Ok(false));
    // sum() reads every target
    assert_eq!(line(profile_windows_ready(&json!([{"type": "page"}, "x"]))), no_get());
}

#[test]
fn test_many_tabs_measure_only_the_memory_with_them() {
    // ROADMAP Q.13: 50 tabs against Chrome of the same version, read as the 20 tabs are
    let tmp = Temp::new("bench-tabs");
    let asked: Rc<RefCell<Vec<i64>>> = Rc::default();
    let seen = asked.clone();
    let env = Env {
        run_startup: Box::new(|_, _, _, _| panic!("only the memory is measured")),
        run_idle_cpu: Box::new(|_, _, _, _| panic!("only the memory is measured")),
        run_memory: Box::new(move |_, _, _, runs, tabs| {
            seen.borrow_mut().push(tabs);
            Ok(vec![10.0 * tabs as f64; runs as usize])
        }),
        run_memory_sites: Box::new(|_, _, _, _, _| panic!("only the one-site memory is measured")),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let mut a = options(tmp.path(), &out, 3, 30, 1);
    a.tabs = Some(50);
    a.profiles = true;
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        main(&env, &a, &mut printed, &mut err),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert_eq!(*asked.borrow(), vec![50]);
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(written["memory_50_tabs_mb"]["median"], json!(500.0));
    for key in [
        "startup_ms",
        "memory_20_tabs_mb",
        "idle_cpu_pct",
        "startup_4_profiles_ms",
        "setting",
    ] {
        assert!(written.get(key).is_none(), "{key}");
    }
}

#[test]
fn test_busy_tabs_measures_only_the_idle_cpu_with_them() {
    let tmp = Temp::new("bench-busy-tabs");
    let asked: Rc<RefCell<Vec<(i64, i64)>>> = Rc::default();
    let seen = asked.clone();
    let env = Env {
        run_startup: Box::new(|_, _, _, _| panic!("only the busy-tab CPU is measured")),
        run_memory: Box::new(|_, _, _, _, _| panic!("only the busy-tab CPU is measured")),
        run_memory_sites: Box::new(|_, _, _, _, _| panic!("only the busy-tab CPU is measured")),
        run_idle_cpu: Box::new(|_, _, _, _| panic!("only the busy-tab CPU is measured")),
        run_busy_tabs: Box::new(move |_, _, _, runs, tabs| {
            seen.borrow_mut().push((tabs, runs));
            Ok(vec![0.1; runs as usize])
        }),
        run_startup_profiles: Box::new(|_, _, _, _| panic!("only the busy-tab CPU is measured")),
        run_startup_profile_windows: Box::new(|_, _, _, _| panic!("only the busy-tab CPU is measured")),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let mut a = options(tmp.path(), &out, 3, 30, 1);
    a.busy_tabs = Some(20);
    a.profiles = true;
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        main(&env, &a, &mut printed, &mut err),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert_eq!(*asked.borrow(), vec![(20, 4)]);
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(written["idle_cpu_20_busy_tabs_pct"]["median"], json!(0.1));
    for key in [
        "startup_ms",
        "memory_1_tab_mb",
        "memory_20_tabs_mb",
        "idle_cpu_pct",
        "startup_4_profiles_ms",
    ] {
        assert!(written.get(key).is_none(), "{key}");
    }
}

#[test]
fn test_different_sites_measure_the_tabs_on_sites_of_their_own() {
    let tmp = Temp::new("bench-tabs-sites");
    let asked: Rc<RefCell<Vec<i64>>> = Rc::default();
    let seen = asked.clone();
    let env = Env {
        run_startup: Box::new(|_, _, _, _| panic!("only the memory is measured")),
        run_idle_cpu: Box::new(|_, _, _, _| panic!("only the memory is measured")),
        run_memory: Box::new(|_, _, _, _, _| panic!("only the different-sites memory is measured")),
        run_memory_sites: Box::new(move |_, _, _, runs, tabs| {
            seen.borrow_mut().push(tabs);
            Ok(vec![10.0 * tabs as f64; runs as usize])
        }),
        ..Env::default()
    };
    let out = tmp.path().join("r.json");
    let mut a = options(tmp.path(), &out, 3, 30, 1);
    a.tabs = Some(50);
    a.different_sites = true;
    let (mut printed, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        main(&env, &a, &mut printed, &mut err),
        0,
        "{}",
        String::from_utf8_lossy(&err)
    );
    assert_eq!(*asked.borrow(), vec![50]);
    let written = py::loads(&fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(written["memory_50_tabs_50_sites_mb"]["median"], json!(500.0));
    for key in ["memory_50_tabs_mb", "memory_20_tabs_mb", "startup_ms"] {
        assert!(written.get(key).is_none(), "{key}");
    }
}

#[test]
fn test_the_report_names_a_setting_under_test() {
    let results = results(vec![
        ("browser", json!("Thoron")),
        ("version", json!("160.0.8195.4500")),
        ("setting", json!({"name": "memory-saver", "switches": []})),
        (
            "memory_50_tabs_mb",
            Value::Map(summarise(&[500.0, 505.0, 495.0], 0.0).unwrap()),
        ),
    ]);
    let md = to_markdown(&results);
    assert!(
        md.starts_with("# Benchmark: Thoron 160.0.8195.4500 with the setting under test memory-saver\n"),
        "{md}"
    );
    assert!(md.contains("| memory_50_tabs_mb | 500.0 | 2.0 % | 3 | yes |"), "{md}");
}

#[cfg(target_os = "linux")]
#[test]
fn test_this_process_has_private_memory_on_linux() {
    // the reader itself, on a real system: this process is always readable to itself
    let procs = processes().unwrap();
    let me = u64::from(std::process::id());
    let mine = procs.iter().find(|p| p.pid == me).expect("this process is listed");
    assert!(mine.ws > 0 && mine.ws != UNREADABLE, "{}", mine.ws);
    assert!(total(&procs, me, "ws").unwrap() >= mine.ws as f64);
}
