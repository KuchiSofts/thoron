// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use thoron_common::pyjson::json;
use thoron_qa::error::Error;
use thoron_qa::py;

use super::Temp;
use crate::update_perf::{
    self, build_report_data, compare_metric, format_utc_date, render_chart_svg, render_markdown, report_main, run_main,
    ReportInputs, ReportOptions, RunOptions, Runner, Verdict, OFFLINE_METRICS, ONLINE_METRICS,
};

fn sample_offline(startup: f64, p4: f64, mem1: f64, mem20: f64, idle: f64, spread: f64) -> String {
    let doc = json!({
        "browser": "Thoron",
        "startup_ms": {"median": startup, "series_spread_pct": spread, "runs": 30},
        "startup_4_profiles_ms": {"median": p4, "series_spread_pct": spread, "runs": 5},
        "memory_1_tab_mb": {"median": mem1, "series_spread_pct": spread, "runs": 5},
        "memory_20_tabs_mb": {"median": mem20, "series_spread_pct": spread, "runs": 5},
        "idle_cpu_pct": {"median": idle, "series_spread_pct": 0.0, "runs": 5}
    });
    py::dumps_indent(&doc, 2)
}

fn sample_online(sp3: f64, js2: f64, mm: f64, spread: f64) -> String {
    let doc = json!({
        "browser": "Thoron",
        "speedometer3": {"median": sp3, "spread_pct": spread, "runs": 4},
        "jetstream2": {"median": js2, "spread_pct": spread, "runs": 4},
        "motionmark": {"median": mm, "spread_pct": spread, "runs": 4}
    });
    py::dumps_indent(&doc, 2)
}

#[test]
fn utc_date_conversion_handles_leap_years_and_epoch() {
    assert_eq!(format_utc_date(0), "1970-01-01");
    assert_eq!(format_utc_date(1_709_164_800), "2024-02-29");
    assert_eq!(format_utc_date(1_796_947_200), "2026-12-11");
}

#[test]
fn verdicts_and_q3_gate_follow_direction_and_noise() {
    let before_on = py::loads(&sample_online(28.0, 340.0, 3000.0, 2.0)).unwrap();
    let after_on = py::loads(&sample_online(31.0, 342.0, 2600.0, 2.0)).unwrap();

    let sp3 = compare_metric(ONLINE_METRICS[0], &before_on, &after_on).unwrap();
    assert_eq!(sp3.verdict, Verdict::Faster);
    assert!(!sp3.gate_regression);

    let js2 = compare_metric(ONLINE_METRICS[1], &before_on, &after_on).unwrap();
    assert_eq!(js2.verdict, Verdict::WithinNoise);

    let mm = compare_metric(ONLINE_METRICS[2], &before_on, &after_on).unwrap();
    assert_eq!(mm.verdict, Verdict::Slower);

    let before_off = py::loads(&sample_offline(320.0, 900.0, 300.0, 660.0, 0.05, 2.0)).unwrap();
    // memory_20_tabs jumps +80 MB (+12.1%), exceeding Q.3 limit (10% and 50 MB and 2*2% noise).
    // startup drops -40 ms (-12.5%), clearly faster.
    // idle_cpu moves +0.03 points, within 0.1 floor -> within noise.
    let after_off = py::loads(&sample_offline(280.0, 895.0, 298.0, 740.0, 0.08, 2.0)).unwrap();

    let startup = compare_metric(OFFLINE_METRICS[0], &before_off, &after_off).unwrap();
    assert_eq!(startup.verdict, Verdict::Faster);
    assert!(!startup.gate_regression);

    let mem20 = compare_metric(OFFLINE_METRICS[4], &before_off, &after_off).unwrap();
    assert_eq!(mem20.verdict, Verdict::Slower);
    assert!(mem20.gate_regression);

    let idle = compare_metric(OFFLINE_METRICS[5], &before_off, &after_off).unwrap();
    assert_eq!(idle.verdict, Verdict::WithinNoise);
    assert!(!idle.gate_regression);
}

#[test]
fn test_zero_median_comparison_marks_only_the_selected_spread_as_undefined() {
    let series = json!({"idle_cpu_pct": {
        "median": 0.0, "spread_pct": 75.0, "series_spread_pct": 0.0, "series_spread_defined": false
    }});
    let runs = json!({"idle_cpu_pct": {"median": 0.0, "spread_pct": 0.0, "spread_defined": false}});
    // A spike in one run need not change any of the series medians.
    let steady = json!({"idle_cpu_pct": {
        "median": 0.0, "spread_pct": 0.0, "spread_defined": false, "series_spread_pct": 0.0
    }});
    let limit = json!({"idle_cpu_pct": {"median": 0.5, "spread_pct": 0.0}});
    let above = json!({"idle_cpu_pct": {"median": 0.6, "spread_pct": 0.0}});
    for (before, after, cell, missing, defined, regression) in [
        (&series, &limit, "n/a / 0.0%", "before", "after", false),
        (&series, &above, "n/a / 0.0%", "before", "after", true),
        (&steady, &runs, "0.0% / n/a", "after", "before", false),
    ] {
        let data = build_report_data(ReportInputs {
            before_offline: Some(before),
            after_offline: Some(after),
            before_online: None,
            after_online: None,
            before_label: None,
            after_label: None,
            date: "2026-12-11".into(),
            notes: None,
        })
        .unwrap();
        assert_eq!(data.offline[0].gate_regression, regression);
        let md = render_markdown(&data, "report");
        assert!(md.contains(&format!("| {cell} |")), "{md}");
        let comparison = update_perf::comparison_json(&data);
        let row = &comparison.get("offline").unwrap().as_array().unwrap()[0];
        assert_eq!(row.get(format!("{missing}_spread_pct")), Some(&json!(0.0)));
        assert_eq!(row.get(format!("{missing}_spread_defined")), Some(&json!(false)));
        assert!(row.get(format!("{defined}_spread_defined")).is_none());
    }
}

#[test]
fn report_refuses_each_input_measured_with_a_setting_under_test() {
    let tmp = Temp::new("update-perf-setting");
    let paths = ["before-off.json", "after-off.json", "before-on.json", "after-on.json"].map(|n| tmp.0.join(n));
    let samples = [
        sample_offline(320.0, 910.0, 300.0, 660.0, 0.05, 1.5),
        sample_offline(285.0, 870.0, 295.0, 650.0, 0.05, 1.5),
        sample_online(28.5, 345.0, 3090.0, 2.0),
        sample_online(30.4, 348.0, 3110.0, 2.0),
    ];
    let out_md = tmp.0.join("report.md");
    for setting in [r#"{"name": "quic-off", "switches": ["--disable-quic"]}"#, "null"] {
        for bad in 0..4 {
            for (at, (path, sample)) in paths.iter().zip(&samples).enumerate() {
                let text = if at == bad {
                    sample.replacen('{', &format!("{{\"setting\": {setting}, "), 1)
                } else {
                    sample.clone()
                };
                fs::write(path, text).unwrap();
            }
            let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
            let code = report_main(
                &ReportOptions {
                    before_offline: Some(paths[0].clone()),
                    after_offline: Some(paths[1].clone()),
                    before_online: Some(paths[2].clone()),
                    after_online: Some(paths[3].clone()),
                    before_label: Some("Thoron 0.1.1".into()),
                    after_label: Some("Thoron 0.1.2".into()),
                    date: Some("2026-12-11".into()),
                    notes: None,
                    out: out_md.clone(),
                },
                &mut stdout,
                &mut stderr,
            );
            let said = String::from_utf8_lossy(&stderr);
            assert_ne!(code, 0, "{setting} in input {bad}");
            assert!(
                said.contains(&format!(
                    "{} was measured with a setting under test",
                    paths[bad].display()
                )),
                "{said}"
            );
            assert!(!out_md.exists());
        }
    }
}

#[test]
fn report_writes_markdown_svg_charts_and_json_cleanly() {
    let tmp = Temp::new("update-perf-report");
    let b_off = tmp.0.join("before-off.json");
    let a_off = tmp.0.join("after-off.json");
    let b_on = tmp.0.join("before-on.json");
    let a_on = tmp.0.join("after-on.json");
    let notes = tmp.0.join("why.md");
    let out_md = tmp.0.join("2026-12-11-0.1.1-to-0.1.2.md");

    fs::write(&b_off, sample_offline(320.0, 910.0, 300.0, 660.0, 0.05, 1.5)).unwrap();
    fs::write(&a_off, sample_offline(285.0, 870.0, 295.0, 650.0, 0.05, 1.5)).unwrap();
    fs::write(&b_on, sample_online(28.5, 345.0, 3090.0, 2.0)).unwrap();
    fs::write(&a_on, sample_online(30.4, 348.0, 3110.0, 2.0)).unwrap();
    fs::write(
        &notes,
        "Chromium 159.0.8154.34 PGO profile refresh \u{2014} faster start-up and Speedometer.\n",
    )
    .unwrap();

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let code = report_main(
        &ReportOptions {
            before_offline: Some(b_off),
            after_offline: Some(a_off),
            before_online: Some(b_on),
            after_online: Some(a_on),
            before_label: Some("Thoron 0.1.1".into()),
            after_label: Some("Thoron 0.1.2".into()),
            date: Some("2026-12-11".into()),
            notes: Some(notes),
            out: out_md.clone(),
        },
        &mut stdout,
        &mut stderr,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&stderr));

    let asset_dir = tmp.0.join("2026-12-11-0.1.1-to-0.1.2");
    let md = fs::read_to_string(&out_md).unwrap();
    let on_svg = fs::read_to_string(asset_dir.join("online-suites.svg")).unwrap();
    let off_svg = fs::read_to_string(asset_dir.join("offline-measures.svg")).unwrap();
    let cmp_json = fs::read_to_string(asset_dir.join("comparison.json")).unwrap();

    // House style: zero em/en dashes, LF endings.
    assert!(!md.contains(['\u{2013}', '\u{2014}', '\r']));
    assert!(!on_svg.contains(['\u{2013}', '\u{2014}', '\r']));
    assert!(!off_svg.contains(['\u{2013}', '\u{2014}', '\r']));
    assert!(md.contains("# Thoron 0.1.2 against Thoron 0.1.1 (ROADMAP Q.9), 2026-12-11"));
    assert!(md.contains("2026-12-11-0.1.1-to-0.1.2/online-suites.svg"));
    assert!(md.contains("2026-12-11-0.1.1-to-0.1.2/offline-measures.svg"));
    assert!(md.contains("2026-12-11-0.1.1-to-0.1.2/comparison.json"));
    assert!(md.contains("Chromium 159.0.8154.34 PGO profile refresh - faster start-up and Speedometer."));
    assert!(md.contains("Release performance gate (Q.3): no regression."));
    assert!(on_svg.starts_with("<svg ") && on_svg.ends_with("</svg>\n"));
    assert!(off_svg.contains("Start-up (4 profiles)"));

    let parsed = py::loads(&cmp_json).unwrap();
    assert_eq!(parsed.get("before").unwrap().as_str(), Some("Thoron 0.1.1"));
    assert_eq!(parsed.get("after").unwrap().as_str(), Some("Thoron 0.1.2"));
}

#[test]
fn svg_escapes_xml_special_characters() {
    let b = py::loads(&sample_online(25.0, 300.0, 2000.0, 1.0)).unwrap();
    let a = py::loads(&sample_online(27.0, 310.0, 2100.0, 1.0)).unwrap();
    let data = build_report_data(ReportInputs {
        before_offline: None,
        after_offline: None,
        before_online: Some(&b),
        after_online: Some(&a),
        before_label: Some("Old <A&B>"),
        after_label: Some("New \"C'D\""),
        date: "2026-12-11".into(),
        notes: None,
    })
    .unwrap();
    let svg = render_chart_svg(
        "Title <A&B>",
        "Sub \"quoted\"",
        &data.before_label,
        &data.after_label,
        &data.online,
    );
    assert!(svg.contains("Old &lt;A&amp;B&gt;"));
    assert!(svg.contains("New &quot;C&#39;D&quot;"));
    assert!(!svg.contains("<A&B>"));
    let md = render_markdown(&data, "stem");
    assert!(md.contains("No explanation note attached yet"));
}

#[test]
fn report_rejects_mismatched_pairs_bad_date_and_empty_notes() {
    let tmp = Temp::new("update-perf-errors");
    let b_off = tmp.0.join("b.json");
    fs::write(&b_off, sample_offline(300.0, 800.0, 300.0, 650.0, 0.0, 1.0)).unwrap();

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = report_main(
        &ReportOptions {
            before_offline: Some(b_off.clone()),
            after_offline: None,
            before_online: None,
            after_online: None,
            before_label: None,
            after_label: None,
            date: Some("2026-12-11".into()),
            notes: None,
            out: tmp.0.join("out.md"),
        },
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).contains("must be given together"));

    let mut err2 = Vec::new();
    let code2 = report_main(
        &ReportOptions {
            before_offline: Some(b_off.clone()),
            after_offline: Some(b_off.clone()),
            before_online: None,
            after_online: None,
            before_label: None,
            after_label: None,
            date: Some("12-11-2026".into()),
            notes: None,
            out: tmp.0.join("out.md"),
        },
        &mut out,
        &mut err2,
    );
    assert_eq!(code2, 1);
    assert!(String::from_utf8_lossy(&err2).contains("YYYY-MM-DD"));

    let empty_notes = tmp.0.join("empty.md");
    fs::write(&empty_notes, "   \n").unwrap();
    let mut err3 = Vec::new();
    let code3 = report_main(
        &ReportOptions {
            before_offline: Some(b_off.clone()),
            after_offline: Some(b_off),
            before_online: None,
            after_online: None,
            before_label: None,
            after_label: None,
            date: Some("2026-12-11".into()),
            notes: Some(empty_notes),
            out: tmp.0.join("out.md"),
        },
        &mut out,
        &mut err3,
    );
    assert_eq!(code3, 1);
    assert!(String::from_utf8_lossy(&err3).contains("is empty"));
}

#[test]
fn run_interleaves_online_suites_and_writes_full_report() {
    let tmp = Temp::new("update-perf-run");
    let out_md = tmp.0.join("docs").join("2026-12-11-0.1.1-to-0.1.2.md");
    let order = Rc::new(RefCell::new(Vec::<(String, String)>::new()));
    let order_cb = Rc::clone(&order);

    let runner = Runner {
        run_offline: Box::new(|opts, _out, _err| {
            let is_after = opts.label.contains("0.1.2");
            let json = if is_after {
                sample_offline(290.0, 860.0, 290.0, 640.0, 0.05, 1.5)
            } else {
                sample_offline(320.0, 910.0, 300.0, 660.0, 0.05, 1.5)
            };
            fs::write(&opts.out, json).unwrap();
            0
        }),
        run_online_suite: Box::new(move |bin, suite, _work| {
            let name = bin.file_name().unwrap().to_string_lossy().into_owned();
            order_cb.borrow_mut().push((suite.to_string(), name.clone()));
            let is_after = name.contains("new");
            let val = match (suite, is_after) {
                ("speedometer3", false) => 28.0,
                ("speedometer3", true) => 30.5,
                ("jetstream2", false) => 340.0,
                ("jetstream2", true) => 345.0,
                ("motionmark", false) => 3000.0,
                ("motionmark", true) => 3050.0,
                _ => 100.0,
            };
            Ok(val)
        }),
    };

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_main(
        &runner,
        &RunOptions {
            before: PathBuf::from("old-thoron.exe"),
            after: PathBuf::from("new-thoron.exe"),
            before_label: "Thoron 0.1.1".into(),
            after_label: "Thoron 0.1.2".into(),
            work: tmp.0.join("work"),
            out: out_md.clone(),
            offline_only: false,
            runs: 3,
            startup_runs: 3,
            online_runs: 2,
            series: 1,
            warmup: 0,
            date: Some("2026-12-11".into()),
            notes: None,
        },
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(out_md.is_file());

    // Round 0: old then new; Round 1: new then old (interleaved per suite).
    let calls = order.borrow();
    assert_eq!(calls.len(), 12);
    assert_eq!(calls[0], ("speedometer3".into(), "old-thoron.exe".into()));
    assert_eq!(calls[1], ("speedometer3".into(), "new-thoron.exe".into()));
    assert_eq!(calls[2], ("speedometer3".into(), "new-thoron.exe".into()));
    assert_eq!(calls[3], ("speedometer3".into(), "old-thoron.exe".into()));

    // Clean check of generated assets.
    let assets = tmp.0.join("docs").join("2026-12-11-0.1.1-to-0.1.2");
    assert!(assets.join("online-suites.svg").is_file());
    assert!(assets.join("offline-measures.svg").is_file());
    assert!(assets.join("comparison.json").is_file());
    assert!(tmp.0.join("work").join("before-online.json").is_file());
    assert!(tmp.0.join("work").join("after-online.json").is_file());
}

#[test]
fn run_runs_a_failed_online_run_again_once() {
    for fails in [1, 2] {
        let tmp = Temp::new("update-perf-again");
        let left = Rc::new(RefCell::new(fails));
        let left_cb = Rc::clone(&left);
        let calls = Rc::new(RefCell::new(0));
        let calls_cb = Rc::clone(&calls);
        let runner = Runner {
            run_offline: Box::new(|opts, _out, _err| {
                fs::write(&opts.out, sample_offline(300.0, 900.0, 300.0, 650.0, 0.05, 1.5)).unwrap();
                0
            }),
            run_online_suite: Box::new(move |bin, suite, _work| {
                *calls_cb.borrow_mut() += 1;
                let after = bin.ends_with("new-thoron.exe");
                let mut left = left_cb.borrow_mut();
                if suite == "jetstream2" && after && *left > 0 {
                    *left -= 1;
                    return Err(Error::Runtime("jetstream2 could not be started".into()));
                }
                Ok(if after { 200.0 } else { 100.0 })
            }),
        };
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run_main(
            &runner,
            &RunOptions {
                before: PathBuf::from("old-thoron.exe"),
                after: PathBuf::from("new-thoron.exe"),
                before_label: "Thoron 0.1.1".into(),
                after_label: "Thoron 0.1.2".into(),
                work: tmp.0.join("work"),
                out: tmp.0.join("docs").join("2026-12-11-0.1.1-to-0.1.2.md"),
                offline_only: false,
                runs: 3,
                startup_runs: 3,
                online_runs: 1,
                series: 1,
                warmup: 0,
                date: Some("2026-12-11".into()),
                notes: None,
            },
            &mut out,
            &mut err,
        );
        let out = String::from_utf8_lossy(&out);
        assert!(
            out.contains("jetstream2 round 1 (Thoron 0.1.2): jetstream2 could not be started; run again"),
            "{out}"
        );
        if fails == 1 {
            assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
            // three suites, two builds, and the one run again
            assert_eq!(*calls.borrow(), 7);
            assert!(out.contains("jetstream2 round 1 (Thoron 0.1.2): 200"), "{out}");
            let report = fs::read_to_string(tmp.0.join("docs").join("2026-12-11-0.1.1-to-0.1.2.md")).unwrap();
            assert!(
                report.contains("Online runs measured again after a failure:\n\n- jetstream2 round 1 (Thoron 0.1.2): jetstream2 could not be started; run again"),
                "{report}"
            );
        } else {
            // the first suite ran, then jetstream2 failed twice in a row
            assert_eq!(*calls.borrow(), 2 + 1 + 2);
            // a second failure in a row ends the measurement
            assert_eq!(code, 1);
            assert!(String::from_utf8_lossy(&err).contains("could not be started"));
        }
    }
}

#[test]
fn clean_dashes_replaces_long_dashes() {
    assert_eq!(update_perf::clean_dashes("a \u{2014} b \u{2013} c"), "a - b - c");
}

#[test]
fn run_rejects_fewer_than_three_offline_runs_before_starting_browsers() {
    let tmp = Temp::new("update-perf-min-runs");
    let called = Rc::new(RefCell::new(false));
    let called_cb = Rc::clone(&called);
    let runner = Runner {
        run_offline: Box::new(move |_, _, _| {
            *called_cb.borrow_mut() = true;
            0
        }),
        run_online_suite: Box::new(|_, _, _| Ok(1.0)),
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = run_main(
        &runner,
        &RunOptions {
            before: PathBuf::from("old.exe"),
            after: PathBuf::from("new.exe"),
            before_label: "Old".into(),
            after_label: "New".into(),
            work: tmp.0.join("work"),
            out: tmp.0.join("out.md"),
            offline_only: true,
            runs: 2,
            startup_runs: 3,
            online_runs: 1,
            series: 1,
            warmup: 0,
            date: Some("2026-12-12".into()),
            notes: None,
        },
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(!*called.borrow());
    assert!(String::from_utf8_lossy(&err).contains("at least 3"));
}
