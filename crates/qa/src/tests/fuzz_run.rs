// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa fuzz-run`: reading libFuzzer's output, finding its kept inputs, the report and the exit status.

use crate::fuzz_run::{
    arguments, findings_in, parse_stats, report, report_json, status, unpack_seeds, written_units, Outcome, FUZZERS,
};
use std::path::Path;

const LOG: &str = "INFO: Seed: 1234\n\
#2\tINITED cov: 210 ft: 230 corp: 1/1b exec/s: 0 rss: 60Mb\n\
#4096\tpulse  cov: 488 ft: 901 corp: 40/1210b lim: 43 exec/s: 2048 rss: 64Mb\n\
#90210\tDONE   cov: 512 ft: 990 corp: 51/1600b lim: 210 exec/s: 1503 rss: 70Mb\n\
Done 90210 runs in 60 second(s)\n\
stat::number_of_executed_units: 90211\n\
stat::peak_rss_mb:              70\n";

#[test]
fn test_parse_stats_prefers_the_final_stats_and_takes_the_last_coverage() {
    assert_eq!(parse_stats(LOG), (Some(90211), Some(512)));
}

#[test]
fn test_parse_stats_falls_back_to_the_last_status_line() {
    let log =
        "#2\tINITED cov: 7 ft: 7\n#16\tNEW    cov: 9 ft: 10\n==1==ERROR: AddressSanitizer: heap-buffer-overflow\n";
    assert_eq!(parse_stats(log), (Some(16), Some(9)));
}

#[test]
fn test_parse_stats_of_nothing() {
    assert_eq!(parse_stats("could not start\n"), (None, None));
}

#[test]
fn test_findings_are_only_the_inputs_libfuzzer_keeps() {
    let names = [
        "crash-ab12",
        "README",
        "leak-01",
        "timeout-9",
        "oom-3",
        "corpus-file",
        "slow-unit-1",
    ];
    assert_eq!(
        findings_in(names.iter().map(|s| s.to_string())),
        vec!["crash-ab12", "leak-01", "oom-3", "timeout-9"]
    );
}

fn outcome(name: &str, findings: &[&str], problem: Option<&str>) -> Outcome {
    Outcome {
        name: name.into(),
        ran: true,
        seconds: 3600.2,
        execs: Some(1_000_000),
        coverage: Some(812),
        corpus: 77,
        findings: findings.iter().map(|s| s.to_string()).collect(),
        exit: Some(if findings.is_empty() && problem.is_none() { 0 } else { 1 }),
        problem: problem.map(str::to_string),
    }
}

#[test]
fn test_status_and_report_without_a_finding() {
    let all = vec![outcome(FUZZERS[0], &[], None), outcome(FUZZERS[1], &[], None)];
    assert_eq!(status(&all, 3600), 0);
    let md = report(&all, 3600, "2026-12-16");
    assert!(md.starts_with("# Fuzzing run 2026-12-16\n"));
    assert!(md.contains("| `thoron_update_manifest_fuzzer` | 3600 | 1000000 | 812 | 77 | 0 |"));
    assert!(md.contains("No finding"));
}

fn assert_incomplete_reports(run: Outcome) {
    let runs = [run];
    assert_eq!(status(&runs, 3600), 2);
    let md = report(&runs, 3600, "2026-12-16");
    assert!(!md.contains("No finding"));
    assert!(md.contains("did not finish"));
    let json = thoron_common::pyjson::loads(&report_json(&runs, 3600, "2026-12-16")).unwrap();
    let problem = json["fuzzers"][0]["problem"].as_str().unwrap();
    assert!(!problem.trim().is_empty());
    if !runs[0].seconds.is_finite() {
        assert!(json["fuzzers"][0]["seconds"].is_null());
    }
}

#[test]
fn test_run_evidence_requires_inputs_even_on_exit_zero() {
    for execs in [None, Some(0)] {
        let mut run = outcome(FUZZERS[0], &[], None);
        run.execs = execs;
        assert_incomplete_reports(run);
    }
}

#[test]
fn test_run_evidence_rejects_an_early_exit_even_with_inputs() {
    let mut run = outcome(FUZZERS[0], &[], None);
    run.seconds = 2.0;
    run.execs = Some(15);
    assert_incomplete_reports(run);
}

#[test]
fn test_run_evidence_checks_elapsed_time_before_rounding() {
    for seconds in [3599.99, 0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut run = outcome(FUZZERS[0], &[], None);
        run.seconds = seconds;
        assert_incomplete_reports(run);
    }
    let mut run = outcome(FUZZERS[0], &[], None);
    run.seconds = 3600.0;
    run.execs = Some(1);
    run.coverage = None;
    let runs = [run];
    assert_eq!(status(&runs, 3600), 0);
    assert!(report(&runs, 3600, "2026-12-16").contains("No finding"));
    let json = thoron_common::pyjson::loads(&report_json(&runs, 3600, "2026-12-16")).unwrap();
    assert!(json["fuzzers"][0]["problem"].is_null());
}

#[test]
fn test_run_evidence_requires_a_successful_process() {
    let mut missing = outcome(FUZZERS[0], &[], None);
    missing.ran = false;
    assert_incomplete_reports(missing);
    for exit in [None, Some(1)] {
        let mut run = outcome(FUZZERS[0], &[], None);
        run.exit = exit;
        assert_incomplete_reports(run);
    }
}

#[test]
fn test_run_evidence_requires_at_least_one_result() {
    assert_eq!(status(&[], 3600), 2);
    let md = report(&[], 3600, "2026-12-16");
    assert!(md.contains("no fuzzer results"));
    assert!(!md.contains("No finding"));
    let json = thoron_common::pyjson::loads(&report_json(&[], 3600, "2026-12-16")).unwrap();
    assert_eq!(json["problem"].as_str(), Some("no fuzzer results"));
}

#[test]
fn test_run_evidence_preserves_a_finding_without_final_counts() {
    let mut run = outcome(FUZZERS[0], &["crash-1"], None);
    run.seconds = 2.0;
    run.execs = None;
    let runs = [run];
    assert_eq!(status(&runs, 3600), 1);
    let md = report(&runs, 3600, "2026-12-16");
    assert!(md.contains("- `thoron_update_manifest_fuzzer`: `crash-1`"));
    assert!(!md.contains("No finding"));
    let json = thoron_common::pyjson::loads(&report_json(&runs, 3600, "2026-12-16")).unwrap();
    assert_eq!(json["fuzzers"][0]["findings"][0].as_str(), Some("crash-1"));
}

#[test]
fn test_a_finding_and_an_interruption_in_the_same_result_are_both_visible() {
    let runs = [outcome(FUZZERS[0], &["crash-1"], Some("interrupted"))];
    let md = report(&runs, 60, "2026-12-16");
    assert!(md.contains("did not finish: interrupted"));
    assert!(md.contains("crash-1"));
    assert!(!md.contains("No finding"));
    assert_eq!(status(&runs, 60), 1);
    let json = thoron_common::pyjson::loads(&report_json(&runs, 60, "2026-12-16")).unwrap();
    assert_eq!(json["fuzzers"][0]["problem"].as_str(), Some("interrupted"));
    assert_eq!(json["fuzzers"][0]["findings"][0].as_str(), Some("crash-1"));
}

#[test]
fn test_a_finding_wins_over_a_missing_fuzzer_and_is_listed() {
    let mut missing = outcome(FUZZERS[2], &[], Some("not in the build"));
    missing.ran = false;
    let all = vec![outcome(FUZZERS[0], &["crash-1"], None), missing];
    assert_eq!(status(&all, 60), 1);
    let md = report(&all, 60, "2026-12-16");
    assert!(md.contains("- `thoron_update_manifest_fuzzer`: `crash-1`"));
    assert!(md.contains("did not finish: not in the build"));
    assert!(!md.contains("No finding"));
    let json = thoron_common::pyjson::loads(&report_json(&all, 60, "2026-12-16")).unwrap();
    assert_eq!(json["fuzzers"][1]["problem"].as_str(), Some("not in the build"));
}

#[test]
fn test_a_missing_fuzzer_alone_is_incomplete() {
    let all = vec![outcome(FUZZERS[0], &[], Some("not in the build"))];
    assert_eq!(status(&all, 60), 2);
    assert!(!report(&all, 60, "2026-12-16").contains("No finding"));
}

#[test]
fn test_json_report_names_every_fuzzer_and_its_findings() {
    let text = report_json(&[outcome(FUZZERS[3], &["leak-2"], None)], 60, "2026-12-16");
    assert!(text.contains("\"fuzzer\": \"thoron_adblock_engine_fuzzer\""));
    assert!(text.contains("\"leak-2\""));
    assert!(text.contains("\"seconds_each\": 60"));
}

#[test]
fn test_parse_stats_never_reads_a_stack_frame_as_a_count() {
    let log = "#2\tINITED cov: 40 ft: 41 corp: 1/1b exec/s: 0\n#900\tNEW    cov: 44 ft: 50\n==1==ERROR: AddressSanitizer\n    #0 0x7ff6 in f\n    #12 0x7ff7 in main\n";
    assert_eq!(parse_stats(log), (Some(900), Some(44)));
}

#[test]
fn test_a_finding_is_read_from_the_log_even_when_its_file_was_there_before() {
    let log = "==7==ERROR: AddressSanitizer: heap-buffer-overflow\nartifact_prefix='C:\\w\\findings\\f\\'; Test unit written to C:\\w\\findings\\f\\crash-0a1b\nBase64: AA==\nTest unit written to /w/f/slow-unit-9\n";
    assert_eq!(written_units(log), vec!["crash-0a1b".to_string()]);
}

#[test]
fn test_the_dictionary_and_the_seeds_are_passed_only_when_there_are_some() {
    let base = arguments(Path::new("c"), None, Path::new("f"), 60, None);
    assert_eq!(base[0], "c");
    assert!(!base.iter().any(|a| a.starts_with("-dict=")));
    let with = arguments(
        Path::new("c"),
        Some(Path::new("s")),
        Path::new("f"),
        60,
        Some(Path::new("b/m.dict")),
    );
    assert_eq!(&with[..2], &["c".to_string(), "s".to_string()]);
    assert_eq!(with.last().map(String::as_str), Some("-dict=b/m.dict"));
    assert_eq!(&with[2..with.len() - 1], &base[1..]);
}

#[test]
fn test_seeds_are_unpacked_by_file_name_only() {
    use thoron_common::zip::{Writer, ZipInfo};
    let dir = std::env::temp_dir().join(format!("thoron-fuzz-seeds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let corpus = dir.join("corpus");
    std::fs::create_dir_all(&corpus).unwrap();
    let zip = dir.join("s_seed_corpus.zip");
    let mut w = Writer::create(&zip, false).unwrap();
    w.writestr(ZipInfo::new("a", [2026, 12, 17, 0, 0, 0]).unwrap(), b"one")
        .unwrap();
    w.writestr(ZipInfo::new("../../escape", [2026, 12, 17, 0, 0, 0]).unwrap(), b"two")
        .unwrap();
    let day = [2026, 12, 17, 0, 0, 0];
    w.writestr(ZipInfo::new("C:drive", day).unwrap(), b"x").unwrap();
    w.writestr(ZipInfo::new("d/C:drive", day).unwrap(), b"x").unwrap();
    w.writestr(ZipInfo::new("other/a", day).unwrap(), b"again").unwrap();
    w.writestr(ZipInfo::new("big", day).unwrap(), &vec![7u8; (1 << 20) + 1])
        .unwrap();
    w.close().unwrap();
    assert_eq!(unpack_seeds(&zip, &corpus), Ok(2));
    assert!(!corpus.join("big").exists());
    assert_eq!(std::fs::read_dir(&corpus).unwrap().count(), 2);
    assert_eq!(std::fs::read(corpus.join("a")).unwrap(), b"one");
    assert_eq!(std::fs::read(corpus.join("escape")).unwrap(), b"two");
    assert!(!dir.join("escape").exists() && !dir.parent().unwrap().join("escape").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
