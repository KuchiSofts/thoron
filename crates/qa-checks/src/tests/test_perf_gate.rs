// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The performance gate of a release (ROADMAP Q.3): the Python tests of `thoron-perf-gate`.

use super::{run_cli, Temp};
use crate::perf_gate as pg;
use std::fs;
use thoron_common::pyjson::{self, Style, Value};

fn run(median: f64, spread: f64) -> Value {
    crate::dict! {"median" => median, "spread_pct" => spread, "runs" => 5i64, "repeatable" => spread <= 3.0}
}

fn base() -> Value {
    crate::dict! {
        "browser" => "Thoron 0.1.1",
        "startup_ms" => run(400.0, 1.0),
        "memory_1_tab_mb" => run(180.0, 1.0),
        "memory_20_tabs_mb" => run(900.0, 1.0),
        "idle_cpu_pct" => run(0.4, 20.0),
    }
}

/// `dict(of, key=value)`.
fn with(of: &Value, key: &str, value: Value) -> Value {
    let mut out = of.clone();
    out.set(key, value);
    out
}

/// `dict(run(...), series_spread_pct=..., series_medians=[...])`.
fn in_series(run: Value, spread: f64, medians: &[f64]) -> Value {
    let run = with(&run, "series_spread_pct", Value::Float(spread));
    with(
        &run,
        "series_medians",
        Value::List(medians.iter().map(|m| Value::Float(*m)).collect()),
    )
}

fn measures(found: &[pg::Regression]) -> Vec<&str> {
    found.iter().map(|r| r.measure).collect()
}

#[test]
fn test_the_same_or_better_is_no_regression() {
    assert_eq!(pg::regressions(&base(), &base()).unwrap(), []);
    let better = with(
        &with(&base(), "startup_ms", run(300.0, 1.0)),
        "memory_20_tabs_mb",
        run(800.0, 1.0),
    );
    assert_eq!(pg::regressions(&base(), &better).unwrap(), []);
}

#[test]
fn test_an_injected_regression_is_found() {
    let slower = with(&base(), "startup_ms", run(480.0, 1.0)); // 20 % and 80 ms
    let found = pg::regressions(&base(), &slower).unwrap();
    assert_eq!(measures(&found), ["startup_ms"]);
    assert_eq!(found[0].rise_pct, Some(20.0));
}

#[test]
fn test_a_small_rise_is_not_one() {
    // 9 % is under the share; 25 ms is under the amount
    assert_eq!(
        pg::regressions(&base(), &with(&base(), "startup_ms", run(436.0, 1.0))).unwrap(),
        []
    );
    let small = with(&base(), "startup_ms", run(100.0, 1.0));
    assert_eq!(
        pg::regressions(&small, &with(&small, "startup_ms", run(125.0, 1.0))).unwrap(),
        []
    );
    // idle CPU from 0.4 to 0.8: 100 % but not half a point
    assert_eq!(
        pg::regressions(&base(), &with(&base(), "idle_cpu_pct", run(0.8, 20.0))).unwrap(),
        []
    );
}

#[test]
fn test_noise_is_not_a_regression() {
    let noisy = with(&base(), "memory_20_tabs_mb", run(1020.0, 8.0)); // 13 % rise, but runs spread 8 %
    assert_eq!(pg::regressions(&base(), &noisy).unwrap(), []);
    let steady = with(&base(), "memory_20_tabs_mb", run(1020.0, 1.0));
    assert_eq!(
        measures(&pg::regressions(&base(), &steady).unwrap()),
        ["memory_20_tabs_mb"]
    );
}

#[test]
fn test_measured_in_series_the_spread_of_the_series_medians_counts() {
    // 90 starts with a few outliers: runs spread 210 %, the medians of the 3 series 2 %
    let series = |median: f64| in_series(run(median, 210.0), 2.0, &[median; 3]);
    let base = with(&base(), "startup_ms", series(300.0));
    let found = pg::regressions(&base, &with(&base, "startup_ms", series(360.0))).unwrap();
    assert_eq!(measures(&found), ["startup_ms"]); // 20 %: found, the outliers do not hide it
    assert_eq!(
        pg::regressions(&base, &with(&base, "startup_ms", series(320.0))).unwrap(),
        []
    ); // 6.7 %
}

#[test]
fn test_a_release_measured_in_single_runs_against_a_baseline_in_series_is_refused() {
    let series = in_series(run(300.0, 20.0), 2.0, &[300.0; 3]);
    let base_series = with(&base(), "startup_ms", series);
    // 30 single starts spread 190 %: as noise that would hide a 57 % slower start-up
    let single = with(&base_series, "startup_ms", run(470.0, 190.0));
    assert_eq!(pg::regressions(&base_series, &single).unwrap(), []);
    let found = pg::problems(&base_series, &single, "0.1.2", "", pg::System::Windows).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("startup_ms was measured in single runs and the baseline in series"));
    assert!(found[0].contains("thoron-qa bench --series 3"));
    // both in series, or both in single runs: compared as before
    assert_eq!(
        pg::problems(&base_series, &base_series, "0.1.2", "", pg::System::Windows).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        pg::problems(&base(), &base(), "0.1.2", "", pg::System::Windows).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_a_benchmark_with_a_setting_under_test_is_refused() {
    // thoron-qa bench --setting or --browser-arg: not the build as it ships, whatever its numbers
    let setting = crate::dict! {"name" => "memory-saver", "switches" => Value::List(Vec::new())};
    let measured = with(&base(), "setting", setting);
    let found = pg::problems(&base(), &measured, "0.1.12", "", pg::System::Windows).unwrap();
    assert_eq!(
        found,
        vec![
            "the release's benchmark was measured with the setting under test memory-saver: measure the build as it \
              ships, without --setting or --browser-arg"
                .to_string()
        ]
    );
    let found = pg::problems(&measured, &base(), "0.1.12", "", pg::System::Windows).unwrap();
    assert!(
        found[0].starts_with("the baseline was measured with the setting under test memory-saver"),
        "{found:?}"
    );
}

#[test]
fn test_a_baseline_of_zero_still_has_a_limit() {
    // idle CPU rounds to 0.0 on a quiet machine; a busy timer that takes 5 % must not pass
    let base = with(
        &base(),
        "idle_cpu_pct",
        in_series(run(0.0, 35.7), 35.7, &[0.1, 0.0, 0.0]),
    );
    let busy = with(&base, "idle_cpu_pct", in_series(run(5.0, 2.0), 2.0, &[5.0; 3]));
    let found = pg::regressions(&base, &busy).unwrap();
    let pairs: Vec<(&str, Option<f64>)> = found.iter().map(|r| (r.measure, r.rise_pct)).collect();
    assert_eq!(pairs, [("idle_cpu_pct", None)]);
    assert!(pg::problems(&base, &busy, "0.1.2", "", pg::System::Windows).unwrap()[0]
        .contains("idle_cpu_pct rose from 0 (0.0 to 5.0)"));
    // a rise under the amount (0.5 points) is not one
    let calm = with(&base, "idle_cpu_pct", in_series(run(0.3, 2.0), 2.0, &[0.3; 3]));
    assert_eq!(pg::regressions(&base, &calm).unwrap(), []);
}

#[test]
fn test_a_measure_not_measured_is_a_problem() {
    let mut without = base();
    without.remove("idle_cpu_pct");
    let found = pg::problems(&base(), &without, "0.1.2", "", pg::System::Windows).unwrap();
    assert_eq!(found, ["idle_cpu_pct was not measured for this release"]);
    // a measure the baseline lacks is not asked for
    let only = crate::dict! {"startup_ms" => run(400.0, 1.0)};
    assert_eq!(pg::regressions(&only, &only).unwrap(), []);
}

fn slower() -> Value {
    with(&base(), "startup_ms", run(480.0, 1.0))
}

#[test]
fn test_unexplained_blocks() {
    let found = pg::problems(&base(), &slower(), "0.1.2", "", pg::System::Windows).unwrap();
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("startup_ms rose 20.0 %"));
    assert_eq!(
        found[0],
        "startup_ms rose 20.0 % (400.0 to 480.0) and is not explained in docs/perf/EXPLAINED.md for 0.1.2"
    );
}

#[test]
fn test_an_explanation_for_the_version_and_the_measure_lets_it_pass() {
    let md = "# Explained\n\n- 0.1.2 startup_ms: the ad blocker loads its lists at start; 80 ms, accepted.\n";
    assert_eq!(
        pg::problems(&base(), &slower(), "0.1.2", md, pg::System::Windows).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_an_explanation_of_another_version_or_measure_or_without_a_reason_does_not() {
    for md in [
        "- 0.1.1 startup_ms: an older release had the same rise, explained then.\n",
        "- 0.1.2 memory_1_tab_mb: something else entirely rose in this one.\n",
        "- 0.1.2 startup_ms: ok\n",
        "0.1.2 startup_ms: not written as a list item, so not read.\n",
    ] {
        assert_eq!(
            pg::problems(&base(), &slower(), "0.1.2", md, pg::System::Windows)
                .unwrap()
                .len(),
            1,
            "{md}"
        );
    }
}

#[test]
fn test_a_linux_regression_is_named_and_explained_as_linux() {
    let found = pg::problems(&base(), &slower(), "0.1.2", "", pg::System::Linux).unwrap();
    assert_eq!(
        found,
        ["linux_startup_ms rose 20.0 % (400.0 to 480.0) and is not explained in docs/perf/EXPLAINED.md for 0.1.2"]
    );
    // a line written for Windows does not cover Linux, and a line written for Linux does not cover Windows
    let windows = "- 0.1.2 startup_ms: the ad blocker loads its lists at start; 80 ms, accepted.\n";
    let linux = "- 0.1.2 linux_startup_ms: the ad blocker loads its lists at start; 80 ms, accepted.\n";
    let left = |md: &str, system: pg::System| pg::problems(&base(), &slower(), "0.1.2", md, system).unwrap().len();
    assert_eq!(left(windows, pg::System::Linux), 1);
    assert_eq!(left(linux, pg::System::Windows), 1);
    assert_eq!(left(linux, pg::System::Linux), 0);
    assert_eq!(left(windows, pg::System::Windows), 0);
    // what was not measured is named as the result names it
    let mut without = base();
    without.remove("startup_ms");
    assert_eq!(
        pg::problems(&base(), &without, "0.1.2", "", pg::System::Linux).unwrap(),
        ["startup_ms was not measured for this release"]
    );
}

#[test]
fn test_a_variant_names_its_system_and_the_system_its_baseline() {
    for (variant, system, baseline) in [
        ("win-x64-avx2", pg::System::Windows, "docs/perf/baseline.json"),
        ("win-x64-sse4", pg::System::Windows, "docs/perf/baseline.json"),
        ("win-arm64", pg::System::Windows, "docs/perf/baseline.json"),
        ("linux-x64-avx2", pg::System::Linux, "docs/perf/baseline-linux.json"),
        ("linux-x64-sse4", pg::System::Linux, "docs/perf/baseline-linux.json"),
    ] {
        assert_eq!(pg::System::of_variant(variant), system, "{variant}");
        assert_eq!(system.baseline(), baseline, "{variant}");
    }
}

#[test]
fn the_program_reads_its_files_and_says_what_it_found() {
    let tmp = Temp::new("perf-gate");
    let (baseline, results) = (tmp.path().join("baseline.json"), tmp.path().join("results.json"));
    fs::write(&baseline, pyjson::dumps(&base(), Style::default().indent(2))).unwrap();
    fs::write(&results, pyjson::dumps(&slower(), Style::default())).unwrap();
    let explained = tmp.path().join("EXPLAINED.md");
    let args = |explained: &str| {
        vec![
            "--baseline".to_string(),
            baseline.display().to_string(),
            "--results".into(),
            results.display().to_string(),
            "--version".into(),
            "0.1.2".into(),
            format!("--explained={explained}"),
        ]
    };
    let call = |argv: Vec<String>| {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        run_cli(pg::cli, &argv)
    };
    let (code, out, err) = call(args(&explained.display().to_string()));
    assert_eq!(code, 1, "{err}");
    assert_eq!(
        out,
        "perf_gate: startup_ms rose 20.0 % (400.0 to 480.0) and is not explained in docs/perf/EXPLAINED.md for \
         0.1.2\nperf gate: 1 regression(s), 1 unexplained\n"
    );
    fs::write(
        &explained,
        "- 0.1.2 startup_ms: the lists load at start, 80 ms; accepted.\r\n",
    )
    .unwrap();
    let (code, out, _) = call(args(&explained.display().to_string()));
    assert_eq!((code, out.as_str()), (0, "perf gate: 1 regression(s), 0 unexplained\n"));
    // --linux: the same rise is a Linux build's, which the line written for Windows does not explain
    let mut linux = args(&explained.display().to_string());
    linux.push("--linux".into());
    let (code, out, err) = call(linux);
    assert_eq!(code, 1, "{err}");
    assert_eq!(
        out,
        "perf_gate: linux_startup_ms rose 20.0 % (400.0 to 480.0) and is not explained in \
         docs/perf/EXPLAINED.md for 0.1.2\nperf gate: 1 regression(s), 1 unexplained\n"
    );
    // a broken file: Python's words, exit status 1
    fs::write(&results, "{\"startup_ms\": }").unwrap();
    let (code, out, err) = call(args(&explained.display().to_string()));
    assert_eq!((code, out.as_str()), (1, ""));
    assert_eq!(err, "perf_gate: Expecting value: line 1 column 16 (char 15)\n");
    fs::remove_file(&results).unwrap();
    let (code, _, err) = call(args(&explained.display().to_string()));
    assert_eq!(code, 1);
    assert!(
        err.starts_with("perf_gate: [Errno 2] No such file or directory: '"),
        "{err}"
    );
}

#[test]
fn a_command_line_without_the_version_is_refused_as_argparse_refuses_it() {
    let (code, out, err) = run_cli(pg::cli, &["--baseline", "b.json", "--results", "r.json"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert!(
        err.starts_with("usage: thoron-perf-gate [-h] --baseline BASELINE --results RESULTS"),
        "{err}"
    );
    assert!(
        err.ends_with("thoron-perf-gate: error: the following arguments are required: --version\n"),
        "{err}"
    );
    let (code, out, _) = run_cli(pg::cli, &["--help"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("\n\nThe performance gate of a release (ROADMAP Q.3)"),
        "{out}"
    );
    assert!(
        out.contains("  --version VERSION     the Thoron version of the release, such as 0.1.2\n"),
        "{out}"
    );
}
