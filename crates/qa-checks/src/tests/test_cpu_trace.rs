// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of the CPU trace that do not need a browser (tools/qa/tests/test_cpu_trace.py).

use crate::cpu_trace as ct;
use crate::cpu_trace::{Point, Row, Sample};
use thoron_common::pyjson::{dumps, Style, Value};

/// Processor time and timestamps come in 100 ns.
const SECOND: f64 = 10_000_000.0;

fn sample(t: f64, rows: &[(i64, &str, f64)]) -> Sample {
    Sample {
        t: (t * SECOND) as i64,
        rows: rows
            .iter()
            .map(|(pid, kind, cpu)| Row {
                pid: *pid,
                kind: kind.to_string(),
                cpu: (cpu * SECOND) as i64,
                ws: 0,
            })
            .collect(),
    }
}

fn close(a: f64, b: f64) -> bool {
    // assertAlmostEqual: equal to 7 places
    ((a - b) * 1e7).round() == 0.0
}

#[test]
fn test_usage_is_the_share_of_one_core() {
    let points = ct::usage(&[
        sample(0.0, &[(1, "browser", 0.0), (2, "gpu-process", 1.0)]),
        sample(
            10.0,
            &[(1, "browser", 1.0), (2, "gpu-process", 6.0), (3, "renderer", 9.0)],
        ),
    ]);
    let by_pid = |pid: i64| points.iter().find(|p| p.pid == pid);
    assert!(close(by_pid(1).unwrap().pct, 10.0));
    assert!(close(by_pid(2).unwrap().pct, 50.0));
    assert_eq!(by_pid(2).unwrap().kind, "gpu");
    assert!(by_pid(3).is_none()); // seen first in the last sample: nothing to compare
}

#[test]
fn test_a_process_that_stays_busy_is_a_runaway_and_bursts_are_not() {
    let (mut busy, mut bursts) = (Vec::new(), Vec::new());
    for i in 0..40 {
        // 40 intervals of 5 s
        let at = f64::from(i) * 5.0;
        busy.push(Point {
            at,
            pid: 7,
            kind: "utility",
            pct: 80.0,
            seconds: 5.0,
        });
        bursts.push(Point {
            at,
            pid: 8,
            kind: "renderer",
            pct: if i % 10 < 4 { 95.0 } else { 3.0 },
            seconds: 5.0,
        });
    }
    let all: Vec<Point> = busy.iter().chain(&bursts).cloned().collect();
    let found = ct::runaways(&all, 50.0, 120.0);
    let pairs: Vec<(i64, &str)> = found.iter().map(|r| (r.pid, r.kind)).collect();
    assert_eq!(pairs, [(7, "utility")]);
    assert_eq!(found[0].seconds, 200);
    assert_eq!(found[0].median_pct, 80.0);
    assert_eq!(ct::runaways(&bursts, 50.0, 120.0), []);
}

#[test]
fn test_summary() {
    let samples = [
        sample(0.0, &[(1, "browser", 0.0)]),
        sample(5.0, &[(1, "browser", 0.5)]),
        sample(10.0, &[(1, "browser", 0.5), (2, "renderer", 0.0)]),
    ];
    let result = ct::summary(&samples, &ct::usage(&samples));
    assert_eq!(
        result.get("processes").unwrap(),
        &crate::dict! {"fewest" => 1usize, "most" => 2usize}
    );
    let browser = result.get("kinds").unwrap().get("browser").unwrap();
    assert_eq!(browser.get("most_pct").unwrap(), &Value::Float(10.0));
    assert_eq!(browser.get("median_pct").unwrap(), &Value::Float(5.0));
    // the report, as json.dumps(result, indent=1) printed it
    assert_eq!(
        dumps(&result, Style::default().indent(1)),
        "{\n \"minutes\": 0.2,\n \"samples\": 3,\n \"processes\": {\n  \"fewest\": 1,\n  \"most\": 2\n },\n \"kinds\": \
         {\n  \"browser\": {\n   \"median_pct\": 5.0,\n   \"p95_pct\": 10.0,\n   \"most_pct\": 10.0\n  }\n }\n}"
    );
}

#[test]
fn test_kinds() {
    assert_eq!(ct::kind_of("browser"), "browser");
    assert_eq!(ct::kind_of("crashpad-handler"), "crashpad");
    assert_eq!(ct::kind_of("broker"), "other");
}

#[test]
fn a_sample_as_the_script_prints_it() {
    let one = thoron_common::pyjson::loads(r#"{"rows":{"kind":"renderer","cpu":50,"pid":4,"ws":9},"t":7}"#).unwrap();
    let sample = ct::sample_of(&one).unwrap();
    assert_eq!((sample.t, sample.rows.len(), sample.rows[0].pid), (7, 1, 4));
    let none = thoron_common::pyjson::loads(r#"{"rows":null,"t":8}"#).unwrap();
    assert!(ct::sample_of(&none).unwrap().rows.is_empty());
}

#[test]
fn the_csv_is_written_as_the_csv_module_writes_it() {
    let points = [Point {
        at: 5.04,
        pid: 3,
        kind: "gpu",
        pct: 12.3456,
        seconds: 5.0,
    }];
    assert_eq!(ct::csv(&points), "at,pid,kind,pct,seconds\r\n5.0,3,gpu,12.35,5.0\r\n");
}
