// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What a release owes after it is published (`thoron-release follow-up`): the short soak before publishing, the
//! record `prepare` writes, the evidence `follow-up record` takes, and the gate of the next release. As in the
//! release tests, nothing here runs git or gh: the repository's tags are answered from the fixture.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use super::release::*;
use super::support::{put, Temp};
use crate::release::follow_up::{self as fu, Record, State};
use crate::release::{self as rel, Hooks};

/// The first release that goes out before its long measurements.
const FIRST: &str = "0.1.10";
/// The release after it, which waits for what the first one owes.
const SECOND: &str = "0.1.11";
const SSE4: &str = "win-x64-sse4";
const RECORD: &str = "docs/perf/follow-up/0.1.10.json";
/// The comparison.json beside a speed report that holds the three online suites.
const ONLINE_SUITES: &str =
    "{\"online\": [{\"key\": \"speedometer3\"}, {\"key\": \"jetstream2\"}, {\"key\": \"motionmark\"}]}\n";
const OWED: &str = concat!(
    "{\n",
    "  \"schema\": 1,\n",
    "  \"thoron_version\": \"0.1.10\",\n",
    "  \"build\": \"158.0.8127.3000\",\n",
    "  \"items\": [\n",
    "    {\n",
    "      \"item\": \"soak\",\n",
    "      \"variant\": \"win-x64-avx2\",\n",
    "      \"state\": \"owed\"\n",
    "    },\n",
    "    {\n",
    "      \"item\": \"bench\",\n",
    "      \"variant\": \"win-x64-avx2\",\n",
    "      \"state\": \"owed\"\n",
    "    },\n",
    "    {\n",
    "      \"item\": \"perf-report\",\n",
    "      \"state\": \"owed\"\n",
    "    }\n",
    "  ]\n",
    "}\n",
);
/// A soak report as the tool writes it, with its trend lines.
const FULL_SOAK: &str = concat!(
    "Soak: 8.00 h, 4168 rounds of 6 tabs, 25008 pages opened, 24967 finished their work, 97 settled samples\n",
    "Build: 158.0.8127.3000\n",
    "Private memory of the browser's process tree, in MB:\n",
    "  settled: first sample 281.7, median of the second half 341.5\n",
    "  trend over the second half (4.00 h, 49 samples): +2.11 MB per hour, +8.4 MB in all\n",
    "  trend over the final quarter: +3.66 MB per hour\n",
    "Limit: 10 MB per hour\n",
    "SOAK: PASSED\n",
);
/// [`OWED`] as `prepare` writes it since ROADMAP Q.16: with the SHA-256 of the build's binary of its variant.
fn owed(f: &ReleaseFixture) -> String {
    OWED.replace(
        "  \"items\": [\n",
        &format!(
            "  \"binaries\": {{\n    \"{VARIANT}\": \"{}\"\n  }},\n  \"items\": [\n",
            f.binary()
        ),
    )
}

const BENCH_SUMMARY: &str =
    "no regression against docs/perf/baseline.json that docs/perf/EXPLAINED.md does not explain";

fn soak(hours: &str) -> String {
    SOAK_REPORT.replace("8.00 h", &format!("{hours} h"))
}

/// A build that is Thoron `thoron`, in a repository whose releases are `tags`.
fn fixture_of(thoron: &str, tags: &[&str]) -> ReleaseFixture {
    let f = ReleaseFixture::new();
    f.set_version(BUILD, Some(thoron));
    *f.tags.borrow_mut() = tags.iter().map(|t| t.to_string()).collect();
    f
}

/// The build of the first release that owes its long measurements: Thoron 0.1.10 after the release 0.1.9.
fn fixture() -> ReleaseFixture {
    fixture_of(FIRST, &["v0.1.5", "v0.1.9"])
}

/// The build of the release after it: Thoron 0.1.11, with 0.1.10 published.
fn next_fixture() -> ReleaseFixture {
    fixture_of(SECOND, &["v0.1.5", "v0.1.9", "v0.1.10"])
}

/// What a release gives before it is published when its long measurements follow it: a soak of one hour, no
/// benchmark.
fn short() -> Prep {
    Prep {
        soak: Some(soak("1.00")),
        without: vec!["--bench"],
        ..Prep::default()
    }
}

fn prepared(f: &ReleaseFixture, p: Prep) -> String {
    let (code, out, err) = f.prepare_with(&[], p, |_| {});
    assert_eq!(code, 0, "{out}{err}");
    out
}

fn refused(f: &ReleaseFixture, p: Prep, says: &str) {
    let (code, out, err) = f.prepare_with(&[], p, |_| {});
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains(&format!("release: {says}")), "{says} in {err}");
    assert!(out.contains("nothing was packaged"), "{out}");
    f.assert_nothing_packaged(None);
}

fn record_file(f: &ReleaseFixture, thoron: &str) -> PathBuf {
    fu::record_path(&f.repo, thoron)
}

fn record_text(f: &ReleaseFixture) -> String {
    read(&record_file(f, FIRST))
}

fn record_of(f: &ReleaseFixture) -> Record {
    fu::read(&f.repo, FIRST).unwrap().expect("a record")
}

/// The state of each item of a record, as short text: `soak win-x64-avx2 owed`.
fn states(record: &Record) -> Vec<String> {
    record
        .items
        .iter()
        .map(|item| {
            let state = match &item.state {
                State::Owed => "owed".to_string(),
                State::Passed { summary, .. } => format!("passed: {summary}"),
                State::Failed(note) => format!("failed: {note}"),
            };
            match &item.variant {
                Some(variant) => format!("{} {variant} {state}", item.kind),
                None => format!("{} {state}", item.kind),
            }
        })
        .collect()
}

/// An item that passed, with the hash of an evidence file of its own (`of` is one hex digit).
fn passed_with(of: char) -> State {
    State::Passed {
        summary: "8.00 h".into(),
        sha256: of.to_string().repeat(64),
    }
}

/// A file with `text` beside the fixture's build, for an option to name: a report of the build's own binary, as
/// each evidence tool writes it (ROADMAP Q.16).
fn evidence(f: &ReleaseFixture, name: &str, text: &str) -> PathBuf {
    let path = f.root().join(name);
    fs::write(&path, stamped(text, &f.binary())).unwrap();
    path
}

/// A file with `text` as it is, which names no binary unless the text does.
fn unstamped(f: &ReleaseFixture, name: &str, text: &str) -> PathBuf {
    let path = f.root().join(name);
    fs::write(&path, text).unwrap();
    path
}

/// The record of 0.1.10 as `prepare` wrote it for one variant with nothing but a short soak: everything owed.
fn owing() -> ReleaseFixture {
    let f = fixture();
    prepared(&f, short());
    fs::remove_dir_all(&f.dist).unwrap();
    f
}

/// `thoron-release follow-up` with the fixture's tags.
fn follow_up(f: &ReleaseFixture, argv: &[String]) -> (i32, String, String) {
    let hooks = Hooks {
        release_tags: Box::new(|_: &Path| Ok(f.tags.borrow().clone())),
        ..Hooks::default()
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = fu::main_with(&hooks, argv, &mut out, &mut err);
    (
        code,
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// `follow-up record` for the release 0.1.10 of the fixture's repository.
fn record(f: &ReleaseFixture, more: &[String]) -> (i32, String, String) {
    let mut args = argv!["record", "--repo", f.repo, "--version", FIRST];
    args.extend(more.iter().cloned());
    follow_up(f, &args)
}

fn recorded(f: &ReleaseFixture, more: &[String]) -> String {
    let (code, out, err) = record(f, more);
    assert_eq!(code, 0, "{out}{err}");
    out
}

/// What `record` refuses for a reason of the evidence: said, counted, and nothing recorded.
fn not_recorded(f: &ReleaseFixture, more: &[String], says: &str) {
    let before = record_text(f);
    let (code, out, err) = record(f, more);
    assert_eq!(code, 1, "{out}{err}");
    assert!(err.contains(&format!("follow-up: {says}")), "{says} in {err}");
    assert!(out.contains("nothing was recorded"), "{out}");
    assert_eq!(record_text(f), before);
}

/// What `record` refuses for how it was asked: one line, the exit status 2, and nothing recorded.
fn not_asked(f: &ReleaseFixture, argv: &[String], says: &str) {
    let before = fs::read(record_file(f, FIRST)).ok();
    let (code, out, err) = follow_up(f, argv);
    assert_eq!((code, out.as_str()), (2, ""), "{err}");
    assert!(err.contains(says), "{says} in {err}");
    assert_eq!(fs::read(record_file(f, FIRST)).ok(), before);
}

/// Before a release is published: everything as before, but the soak is a short one and the benchmark may follow.
mod before_publishing_tests {
    use super::*;

    #[test]
    fn test_a_soak_of_one_hour_is_enough_and_half_an_hour_is_not() {
        let f = ReleaseFixture::new();
        // a run may end 0.01 h short of its length, which the report's two places can hide, and no more
        for hours in ["1.00", "0.99", "2.50", "8.00"] {
            let (code, out, err) = f.prepare_with(
                &[],
                Prep {
                    soak: Some(soak(hours)),
                    ..Prep::default()
                },
                |_| {},
            );
            assert_eq!(code, 0, "{hours}: {out}{err}");
            fs::remove_dir_all(&f.dist).unwrap();
        }
        for (hours, says) in [
            ("0.50", "0.50 h, not 1"),
            ("0.95", "0.95 h, not 1"),
            ("0.98", "0.98 h, not 1"),
            ("0.00", "0.00 h, not 1"),
        ] {
            refused(
                &f,
                Prep {
                    soak: Some(soak(hours)),
                    ..Prep::default()
                },
                &format!("memory: the soak test ran {says}"),
            );
        }
        assert_eq!(rel::SHORT_SOAK_HOURS, 1.0);
        assert_eq!(rel::SOAK_HOURS, 8.0);
    }

    #[test]
    fn test_no_soak_or_one_that_is_not_this_builds_or_did_not_pass_is_refused() {
        let f = ReleaseFixture::new();
        refused(
            &f,
            Prep {
                without: vec!["--soak"],
                ..Prep::default()
            },
            "memory: no soak test of this build: run thoron-qa-browser soak on it for 1 h and give --soak",
        );
        for (report, says) in [
            (
                soak("1.00").replace(BUILD, "158.0.8127.2000"),
                "memory: the soak test is of build 158.0.8127.2000, not 158.0.8127.3000",
            ),
            (
                soak("1.00").replace("SOAK: PASSED", "SOAK: FAILED (1 problem(s))"),
                "memory: the soak test did not pass",
            ),
            (
                SOAK_REPORT.replace("SOAK: PASSED", "SOAK: FAILED (1 problem(s))"),
                "memory: the soak test did not pass",
            ),
            ("nothing".into(), "memory: the soak test ran an unknown time h, not 1"),
        ] {
            refused(
                &f,
                Prep {
                    soak: Some(report),
                    ..Prep::default()
                },
                says,
            );
        }
        // there is no option that leaves the soak out
        let (code, _, err) = f.prepare(&argv!["--without-soak"]);
        assert_eq!(code, 2);
        assert!(err.contains("unrecognized arguments: --without-soak"), "{err}");
    }

    #[test]
    fn test_the_benchmark_may_follow_the_release_and_one_that_is_given_is_still_checked() {
        let f = ReleaseFixture::new();
        prepared(&f, short());
        fs::remove_dir_all(&f.dist).unwrap();
        refused(
            &f,
            Prep {
                bench: Some(slower_bench()),
                ..Prep::default()
            },
            "performance: startup_ms rose 20.0 %",
        );
        refused(
            &f,
            Prep {
                bench: Some("not json".into()),
                ..Prep::default()
            },
            "performance: the benchmark or docs/perf/baseline.json could not be read (JSONDecodeError)",
        );
        // and it must be this build's: the result names the build it measured, a label names none
        refused(
            &f,
            Prep {
                bench: Some(BENCH.replace(BUILD, "158.0.8127.2900")),
                ..Prep::default()
            },
            "performance: the benchmark is of build 158.0.8127.2900, not 158.0.8127.3000",
        );
        let version = format!("\"version\": \"{BUILD}\", ");
        for unnamed in [
            BENCH.replace(&version, ""),
            BENCH.replace(BUILD, ""),
            BENCH
                .replace(&version, "")
                .replace("\"browser\": \"Thoron\"", &format!("\"browser\": \"Thoron {BUILD}\"")),
        ] {
            assert_ne!(unnamed, BENCH);
            // a result that names neither the build nor its binary
            refused(
                &f,
                Prep {
                    bench: Some(unnamed.replacen('{', "{\"binary_sha256\": \"\", ", 1)),
                    ..Prep::default()
                },
                "performance: the benchmark names no build (its \"version\" is empty): measure build 158.0.8127.3000",
            );
            // ROADMAP Q.16: one that names no build (a benchmark made on Linux) is this build's by its binary
            let (code, out, err) = f.prepare_with(
                &[],
                Prep {
                    bench: Some(unnamed),
                    ..Prep::default()
                },
                |_| {},
            );
            assert_eq!(code, 0, "{out}{err}");
            fs::remove_dir_all(&f.dist).unwrap();
        }
    }

    #[test]
    fn test_a_speed_report_given_before_publishing_names_this_release() {
        let f = fixture();
        for (text, says) in [
            (
                "# Thoron 0.1.9 against Thoron 0.1.5 (ROADMAP Q.9), 2026-12-16\n\n- Faster.\n",
                "performance report: report.md measures 'Thoron 0.1.9', not Thoron 0.1.10: its title must name the \
                 release (thoron-qa-browser update-perf --after-label \"Thoron 0.1.10\")",
            ),
            (
                "# Thoron 0.1.100 against Thoron 0.1.10 (ROADMAP Q.9), 2026-12-16\n\n- Faster.\n",
                "performance report: report.md measures 'Thoron 0.1.100', not Thoron 0.1.10",
            ),
            (
                "# Notes on the cache\n\nThoron 0.1.10 against Thoron 0.1.9: nothing measured.\n",
                "performance report: report.md does not begin as thoron-qa-browser update-perf begins a report",
            ),
        ] {
            f.repo_file("docs/perf/report.md", text);
            let (code, out, err) = f.prepare(&argv!["--perf-report", "docs/perf/report.md"]);
            assert_eq!(code, 1, "{out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{says} in {err}");
            f.assert_nothing_packaged(None);
        }
        f.repo_file(
            "docs/perf/report.md",
            "\n# Thoron 0.1.10 (AVX2) against Thoron 0.1.9 (ROADMAP Q.9), 2026-12-17\n\n- Faster.\n",
        );
        f.repo_file("docs/perf/report/comparison.json", ONLINE_SUITES);
        f.passes(&argv!["--perf-report", "docs/perf/report.md"]);
    }
}

/// The record `prepare` writes into the repository.
mod record_written_tests {
    use super::*;

    #[test]
    fn test_what_was_not_given_before_publishing_is_owed() {
        let f = fixture();
        let out = prepared(&f, short());
        assert_eq!(record_text(&f), owed(&f));
        assert_eq!(names(&f.repo.join("docs/perf/follow-up")), ["0.1.10.json"]);
        for line in [
            "release: docs/perf/follow-up/0.1.10.json is written: what Thoron 0.1.10 owes once it is published (3 of 3 \
             item(s) open). Commit it with the release's docs\n",
            "release: owed after publishing: the 8 h soak of win-x64-avx2\n",
            "release: owed after publishing: the benchmark of win-x64-avx2\n",
            "release: owed after publishing: the before-and-after speed report\n",
            "release: the next release waits for each of them (thoron-release follow-up record)\n",
        ] {
            assert!(out.contains(line), "{line} in {out}");
        }
        // the record is no file of the release folder
        assert!(!names(&f.dist)
            .iter()
            .any(|n| n.contains("follow") || n == "0.1.10.json"));
    }

    #[test]
    fn test_evidence_that_is_already_the_full_one_is_passed_at_once() {
        let f = fixture();
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9\n\n## Summary\n\n- No regression.\n",
        );
        f.repo_file("docs/perf/2026-12-17-0.1.9-to-0.1.10/comparison.json", ONLINE_SUITES);
        // the fixture's usual command line: a soak of 8 h and a benchmark
        let (code, out, err) = f.prepare(&argv!["--perf-report", report]);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 passed: 8.00 h".to_string(),
                format!("bench win-x64-avx2 passed: {BENCH_SUMMARY}"),
                format!("perf-report passed: {report}"),
            ]
        );
        assert!(
            out.contains("what Thoron 0.1.10 owes once it is published (0 of 3 item(s) open)"),
            "{out}"
        );
        assert!(!out.contains("owed after publishing"), "{out}");
        assert_eq!(fu::release_problems(&f.repo, FIRST), Vec::<String>::new());
    }

    #[test]
    fn test_a_soak_of_seven_hours_before_publishing_leaves_the_full_one_owed() {
        let f = fixture();
        prepared(
            &f,
            Prep {
                soak: Some(soak("7.00")),
                ..Prep::default()
            },
        );
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 owed".to_string(),
                format!("bench win-x64-avx2 passed: {BENCH_SUMMARY}"),
                "perf-report owed".to_string(),
            ]
        );
    }

    #[test]
    fn test_the_summary_of_a_soak_is_its_hours_and_its_trend_and_nothing_else_of_the_report() {
        assert_eq!(
            fu::soak_summary(FULL_SOAK),
            "8.00 h; trend over the second half +2.11 MB per hour"
        );
        assert_eq!(fu::soak_summary(SOAK_REPORT), "8.00 h");
        let falling = FULL_SOAK.replace("+2.11 MB per hour, +8.4", "-0.40 MB per hour, -1.6");
        assert_eq!(
            fu::soak_summary(&falling),
            "8.00 h; trend over the second half -0.40 MB per hour"
        );
    }

    #[test]
    fn test_the_variants_of_a_release_are_merged_into_one_record() {
        let f = fixture();
        // the first variant with everything, the second with a short soak only
        prepared(&f, Prep::default());
        f.record(vec![("variant", str_value(SSE4)), ("source_tag", str_value("v0.1.10"))]);
        let out = prepared(
            &f,
            Prep {
                dist: Some(f.dist.with_file_name("dist-sse4")),
                variant: Some(SSE4.into()),
                ..short()
            },
        );
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 passed: 8.00 h".to_string(),
                format!("bench win-x64-avx2 passed: {BENCH_SUMMARY}"),
                "soak win-x64-sse4 owed".to_string(),
                "bench win-x64-sse4 owed".to_string(),
                "perf-report owed".to_string(),
            ]
        );
        assert!(out.contains("(3 of 5 item(s) open)"), "{out}");
        assert!(
            out.contains("release: owed after publishing: the 8 h soak of win-x64-sse4\n"),
            "{out}"
        );
        assert!(!out.contains("the 8 h soak of win-x64-avx2"), "{out}");
        assert_eq!(record_of(&f).variants(), [VARIANT, SSE4]);
        // the first variant's soak and benchmark, given again for the second, are not the second's evidence
        let out = prepared(
            &f,
            Prep {
                dist: Some(f.dist.with_file_name("dist-sse4-again")),
                variant: Some(SSE4.into()),
                ..Prep::default()
            },
        );
        for line in [
            "release: the 8 h soak of win-x64-sse4 is not passed by the file that is already the evidence of the 8 h \
             soak of win-x64-avx2\n",
            "release: the benchmark of win-x64-sse4 is not passed by the file that is already the evidence of the \
             benchmark of win-x64-avx2\n",
        ] {
            assert!(out.contains(line), "{line} in {out}");
        }
        assert_eq!(
            states(&record_of(&f))[2..4],
            ["soak win-x64-sse4 owed", "bench win-x64-sse4 owed"]
        );
    }

    #[test]
    fn test_the_order_the_variants_are_prepared_in_does_not_change_the_record() {
        let repo = Temp::new("follow-up-order");
        let nothing = |_: &fu::Kind| None::<PathBuf>;
        let mut one = Record::new(FIRST, BUILD);
        one.take(repo.path(), VARIANT, &nothing).unwrap();
        one.take(repo.path(), SSE4, &nothing).unwrap();
        let mut other = Record::new(FIRST, BUILD);
        other.take(repo.path(), SSE4, &nothing).unwrap();
        other.take(repo.path(), VARIANT, &nothing).unwrap();
        assert_eq!(one, other);
        assert_eq!(one.to_json(), other.to_json());
        assert_eq!(one.items.len(), 5);
    }

    #[test]
    fn test_preparing_again_never_turns_an_item_back_into_owed() {
        let f = fixture();
        prepared(&f, Prep::default());
        let full = record_of(&f);
        // the same build prepared again with less: what it had stays
        fs::remove_dir_all(&f.dist).unwrap();
        prepared(&f, short());
        assert_eq!(record_of(&f), full);
        // and a failed item with its note stays failed
        let mut changed = full.clone();
        changed.set(
            fu::kind("soak").unwrap(),
            Some(VARIANT),
            State::Failed("fixed in 0.1.11".into()),
        );
        fu::write(&f.repo, &changed).unwrap();
        fs::remove_dir_all(&f.dist).unwrap();
        prepared(&f, short());
        assert_eq!(record_of(&f), changed);
        // until the full evidence is given
        fs::remove_dir_all(&f.dist).unwrap();
        prepared(&f, Prep::default());
        assert_eq!(record_of(&f), full);
    }

    #[test]
    fn test_a_record_of_another_build_starts_again_only_while_it_holds_no_result() {
        let f = fixture();
        prepared(&f, short());
        fs::remove_dir_all(&f.dist).unwrap();
        // the version is built again before it is published: a rebuild, of which the old evidence says nothing
        let rebuilt = "158.0.8127.3001";
        f.set_version(rebuilt, Some(FIRST));
        let again = |text: &str| text.replace(BUILD, rebuilt);
        let out = prepared(
            &f,
            Prep {
                soak: Some(again(&soak("1.00"))),
                update: Some(again(UPDATE_REPORT)),
                sandbox: Some(again(SANDBOX_EVIDENCE)),
                network: Some(again(NETWORK_REPORT)),
                without: vec!["--bench"],
                ..Prep::default()
            },
        );
        assert!(
            out.contains(
                "release: docs/perf/follow-up/0.1.10.json was the record of build 158.0.8127.3000 and held no result; \
                 it starts again for build 158.0.8127.3001\n"
            ),
            "{out}"
        );
        assert_eq!(record_text(&f), again(&owed(&f)));
        assert_eq!(
            fu::begin(&f.repo, FIRST, BUILD).unwrap(),
            (Record::new(FIRST, BUILD), Some(rebuilt.to_string()))
        );
        // once it holds a result it is not started again: that release may be published, with its tag not here
        fs::remove_dir_all(&f.dist).unwrap();
        for result in [passed_with('a'), State::Failed("fixed in 0.1.11".into())] {
            let mut record = record_of(&f);
            record.set(fu::kind("soak").unwrap(), Some(VARIANT), result);
            fu::write(&f.repo, &record).unwrap();
            let held = record_text(&f);
            let says = "docs/perf/follow-up/0.1.10.json is the record of build 158.0.8127.3001 and has results (1 \
                        item(s) passed or failed), and this build is 158.0.8127.3000: a record with results is not \
                        started again. If build 158.0.8127.3001 was never published, delete the file by hand and \
                        prepare again";
            assert_eq!(fu::begin(&f.repo, FIRST, BUILD).unwrap_err(), says);
            f.set_version(BUILD, Some(FIRST));
            refused(&f, short(), &format!("follow-up: {says}"));
            assert_eq!(record_text(&f), held);
            f.set_version(rebuilt, Some(FIRST));
        }
        // the same build goes on with what it holds, and says that it does
        let out = prepared(
            &f,
            Prep {
                soak: Some(again(&soak("1.00"))),
                update: Some(again(UPDATE_REPORT)),
                sandbox: Some(again(SANDBOX_EVIDENCE)),
                network: Some(again(NETWORK_REPORT)),
                without: vec!["--bench"],
                dist: Some(f.dist.with_file_name("dist-again")),
                ..Prep::default()
            },
        );
        assert!(
            out.contains(
                "release: docs/perf/follow-up/0.1.10.json already held 1 result(s) of win-x64-avx2 for build \
                 158.0.8127.3001; they are kept. If the build was made again since they were taken, delete the file \
                 by hand and prepare again\n"
            ),
            "{out}"
        );
    }

    #[test]
    fn test_nothing_is_recorded_when_prepare_refuses_and_a_file_that_is_no_record_is_not_written_over() {
        let f = fixture();
        refused(
            &f,
            Prep {
                soak: Some(soak("0.50")),
                ..Prep::default()
            },
            "memory: the soak test ran 0.50 h, not 1",
        );
        assert!(!f.repo.join("docs/perf/follow-up").exists());
        // a file a person changed is said before anything is packaged, and stays as it is
        let damaged = OWED.replace(
            "\"state\": \"owed\"\n    },\n    {\n      \"item\": \"bench\"",
            "\"state\": \"passed\"\n    },\n    {\n      \"item\": \"bench\"",
        );
        assert_ne!(damaged, OWED);
        f.repo_file(RECORD, &damaged);
        refused(
            &f,
            short(),
            "follow-up: docs/perf/follow-up/0.1.10.json is not a follow-up record: the item soak is passed without \
             one short line that sums up its evidence and the SHA-256 of its evidence file: an item is set passed by \
             prepare or follow-up record, from a file they checked; it is not written over: put it right from the \
             repository's history, or remove it when no variant of Thoron 0.1.10 is prepared yet",
        );
        assert_eq!(record_text(&f), damaged);
    }

    #[test]
    fn test_a_release_before_the_first_that_owes_anything_has_no_record() {
        let f = ReleaseFixture::new(); // Thoron 0.1.2
        let out = prepared(&f, short());
        assert!(!f.repo.join("docs/perf/follow-up").exists());
        assert!(!out.contains("follow-up"), "{out}");
        for older in ["0.1.2", "0.1.9", "0.0.99", "next", ""] {
            assert!(fu::kinds_for(older).is_empty(), "{older}");
        }
        // the first release that owes anything has no run of page loads before it to be compared with
        let kinds: Vec<&str> = fu::kinds_for("0.1.10").iter().map(|k| k.name).collect();
        assert_eq!(kinds, ["soak", "bench", "perf-report"]);
        for owing in ["0.1.11", "0.2.0", "1.0.0"] {
            let kinds: Vec<&str> = fu::kinds_for(owing).iter().map(|k| k.name).collect();
            assert_eq!(kinds, ["soak", "bench", "perf-report", "page-load"], "{owing}");
        }
    }
}

/// The page loads of a release follow it, from the release after the first (ROADMAP Q.11).
mod page_load_tests {
    use super::*;

    const BASELINE: &str = "docs/perf/page-load-baseline.json";
    /// A run of two pages as `thoron-qa-browser page-load run --json` writes it: replayed, one browser, its build.
    const RUN: &str = concat!(
        "{\"mode\": \"replay\", \"runs\": 10, \"pages\": 2, \"browsers\": {\"Thoron\": {",
        "\"version\": \"158.0.8127.3000\", \"summary\": {\"cold\": {\"lcp\": 500.0}}, \"missing_responses\": 0, ",
        "\"sites\": {\"https://a.example/\": {\"cold\": {\"lcp\": 400.0}, \"failed\": 0}, ",
        "\"https://b.example/\": {\"cold\": {\"lcp\": 600.0}, \"failed\": 0}}}}}\n",
    );

    fn pages(a: &str, b: &str) -> String {
        RUN.replace("{\"cold\": {\"lcp\": 400.0}", &format!("{{\"cold\": {{\"lcp\": {a}}}"))
            .replace("{\"cold\": {\"lcp\": 600.0}", &format!("{{\"cold\": {{\"lcp\": {b}}}"))
    }

    /// The repository after 0.1.11 was prepared: its record owes the page loads, and the run of 0.1.10 is kept.
    fn owing_page_loads() -> ReleaseFixture {
        let f = next_fixture();
        let mut before = Record::new(FIRST, "158.0.8127.2900");
        before.set(fu::kind("soak").unwrap(), Some(VARIANT), passed_with('a'));
        before.set(fu::kind("bench").unwrap(), Some(VARIANT), passed_with('b'));
        before.set(fu::kind("perf-report").unwrap(), None, passed_with('c'));
        fu::write(&f.repo, &before).unwrap();
        prepared(&f, short());
        fs::remove_dir_all(&f.dist).unwrap();
        f.repo_file(BASELINE, &RUN.replace("158.0.8127.3000", "158.0.8127.2900"));
        f
    }

    fn record_second(f: &ReleaseFixture, run: &str) -> (i32, String, String) {
        let file = unstamped(f, "page-load-run.json", run);
        follow_up(
            f,
            &argv!["record", "--repo", f.repo, "--version", SECOND, "--page-load", file],
        )
    }

    fn page_load_state(f: &ReleaseFixture) -> String {
        let record = fu::read(&f.repo, SECOND).unwrap().expect("a record");
        states(&record)
            .into_iter()
            .find(|s| s.starts_with("page-load "))
            .expect("the item")
    }

    fn refused_with(f: &ReleaseFixture, run: &str, says: &str) {
        let (code, out, err) = record_second(f, run);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains(says), "{says} in {err}");
        assert_eq!(page_load_state(f), "page-load owed");
    }

    #[test]
    fn test_the_release_after_the_first_owes_its_page_loads_and_a_run_as_fast_is_recorded() {
        let f = owing_page_loads();
        assert_eq!(page_load_state(&f), "page-load owed");
        // the first release has no such item, and is not asked for one
        assert!(!read(&record_file(&f, FIRST)).contains("page-load"));
        // 5 % slower is still within the limit: the pages' own numbers decide, not the run's summary line
        let at_limit = pages("425.0", "625.0").replace("\"lcp\": 500.0", "\"lcp\": 900.0");
        let (code, out, err) = record_second(&f, &at_limit);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(
            page_load_state(&f),
            "page-load passed: median cold largest contentful paint 525 ms over 2 page(s), 500 ms for build \
             158.0.8127.2900 (docs/perf/page-load-baseline.json)"
        );
        // the run that passed is what the release after is compared with: the tool keeps it, nobody copies it
        assert!(
            out.contains("docs/perf/page-load-baseline.json is now this run: the release after is compared with it"),
            "{out}"
        );
        assert_eq!(read(&f.repo.join(BASELINE)), at_limit);
        // and it is not taken a second time: it would be compared with itself
        let (code, _, err) = record_second(&f, &pages("100.0", "100.0"));
        assert_eq!(code, 1);
        assert!(
            err.contains(
                "docs/perf/page-load-baseline.json is a run of build 158.0.8127.3000 itself: it has to be the run \
                 of Thoron 0.1.10, build 158.0.8127.2900"
            ),
            "{err}"
        );
        assert_eq!(read(&f.repo.join(BASELINE)), at_limit);
    }

    #[test]
    fn test_a_run_that_is_refused_leaves_the_kept_run_alone() {
        let f = owing_page_loads();
        let kept = read(&f.repo.join(BASELINE));
        refused_with(&f, &pages("450.0", "650.0"), "10.0 % slower");
        assert_eq!(read(&f.repo.join(BASELINE)), kept);
        // a failed item keeps nothing either
        let (code, out, err) = follow_up(
            &f,
            &argv![
                "record",
                "--repo",
                f.repo,
                "--version",
                SECOND,
                "--failed",
                "page-load",
                "--note",
                "the lists are read too early; fixed in 0.1.12"
            ],
        );
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(read(&f.repo.join(BASELINE)), kept);
    }

    fn cold_samples(a: &str, b: &str) -> String {
        RUN.replace("400.0", &format!("400.0, \"lcp_samples\": {a}"))
            .replace("600.0", &format!("600.0, \"lcp_samples\": {b}"))
    }

    fn refused_samples(f: &ReleaseFixture, run: &str) {
        let kept = read(&f.repo.join(BASELINE));
        let (code, out, err) = record_second(f, run);
        assert_eq!(code, 1, "{run}\n{out}{err}");
        assert!(!err.is_empty(), "{run}\n{out}");
        assert_eq!(page_load_state(f), "page-load owed");
        assert_eq!(read(&f.repo.join(BASELINE)), kept);
    }

    #[test]
    fn test_cold_lcp_samples_in_the_standalone_comparison() {
        use crate::page_load_gate::compare;
        use thoron_common::pyjson::loads;

        let before = loads(&cold_samples("10", "10")).unwrap();
        let short = loads(&cold_samples("9", "10")).unwrap();
        let problems = compare(&short, &before, Some("Thoron"), 5.0);
        assert!(problems.iter().any(|s| s.contains("cold LCP")), "{problems:?}");
        assert!(compare(&before, &short, Some("Thoron"), 5.0).is_empty());
    }

    #[test]
    fn test_cold_lcp_samples_against_an_older_run_without_counts() {
        let f = owing_page_loads();
        // The kept run asked for ten loads. One page has a median from only nine paints.
        refused_samples(&f, &cold_samples("9", "10"));
        // An extra attempt can make up the shortfall. The other page reported all eleven paints.
        let extra = cold_samples("10", "11").replace("\"runs\": 10", "\"runs\": 11");
        let (code, out, err) = record_second(&f, &extra);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(read(&f.repo.join(BASELINE)), extra);
    }

    #[test]
    fn test_cold_lcp_samples_must_match_or_exceed_the_previous_count_for_each_page() {
        let f = owing_page_loads();
        let before = cold_samples("8", "10").replace("158.0.8127.3000", "158.0.8127.2900");
        f.repo_file(BASELINE, &before);
        refused_samples(&f, RUN);
        // The same total over both pages still leaves the second page one paint short.
        refused_samples(&f, &cold_samples("9", "9"));
        // The failure counter includes repeat visits. A failed repeat costs no cold paint.
        let warm_failure = cold_samples("8", "10").replace("\"failed\": 0", "\"failed\": 1");
        let (code, out, err) = record_second(&f, &warm_failure);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(read(&f.repo.join(BASELINE)), warm_failure);
    }

    #[test]
    fn test_cold_lcp_samples_require_finite_paints() {
        let f = owing_page_loads();
        let before = cold_samples("10", "10")
            .replace("158.0.8127.3000", "158.0.8127.2900")
            .replace("600.0", "1e999");
        f.repo_file(BASELINE, &before);
        refused_samples(&f, &cold_samples("10", "10"));
    }

    #[test]
    fn test_cold_lcp_samples_must_be_complete_and_possible() {
        let f = owing_page_loads();
        let partial = cold_samples("10", "10").replacen(", \"lcp_samples\": 10", "", 1);
        refused_samples(&f, &partial);
        for invalid in ["0", "-1", "11", "null", "\"10\""] {
            refused_samples(&f, &cold_samples("10", invalid));
        }
        let fraction = cold_samples("10", "10.5").replace("\"runs\": 10", "\"runs\": 11");
        refused_samples(&f, &fraction);
        // Neither an incomplete nor a fractional baseline can establish the previous count.
        for before in [partial, cold_samples("8.5", "10")] {
            f.repo_file(BASELINE, &before.replace("158.0.8127.3000", "158.0.8127.2900"));
            refused_samples(&f, &cold_samples("10", "10"));
        }
    }

    #[test]
    fn test_the_run_a_release_is_compared_with_is_of_the_newest_release_whose_page_loads_stand() {
        let f = owing_page_loads();
        // 0.1.10 did not owe its page loads: its run is the one kept by hand
        assert_eq!(
            fu::page_load_before(&f.repo, SECOND),
            Some((FIRST.to_string(), "158.0.8127.2900".to_string()))
        );
        // nothing before the first record
        assert_eq!(fu::page_load_before(&f.repo, FIRST), None);
        assert_eq!(fu::page_load_before(&f.repo, "not a version"), None);
        // while 0.1.11 owes them, and when they failed, the release after it is still held to 0.1.10's run
        let third = "0.1.12";
        assert_eq!(fu::page_load_before(&f.repo, third).unwrap().0, FIRST);
        let mut second = fu::read(&f.repo, SECOND).unwrap().unwrap();
        second.set(
            fu::kind("page-load").unwrap(),
            None,
            State::Failed("fixed in 0.1.12".into()),
        );
        fu::write(&f.repo, &second).unwrap();
        assert_eq!(fu::page_load_before(&f.repo, third).unwrap().0, FIRST);
        // once they passed, 0.1.11's run is the measure
        second.set(fu::kind("page-load").unwrap(), None, passed_with('d'));
        fu::write(&f.repo, &second).unwrap();
        assert_eq!(
            fu::page_load_before(&f.repo, third),
            Some((SECOND.to_string(), "158.0.8127.3000".to_string()))
        );
    }

    #[test]
    fn test_pages_that_load_slower_are_refused_until_that_is_explained() {
        let f = owing_page_loads();
        let slower = pages("450.0", "650.0");
        refused_with(
            &f,
            &slower,
            "the median largest contentful paint of cold loads is 550 ms, 10.0 % slower than the previous 500 ms",
        );
        refused_with(
            &f,
            &slower,
            &format!("page_load_cold_lcp is not explained in docs/perf/EXPLAINED.md for {SECOND}"),
        );
        // an explanation of another measure or of another version does not count
        f.repo_file(
            "docs/perf/EXPLAINED.md",
            &format!(
                "# Explained\n\n- {SECOND} startup_ms: the profile is read earlier; accepted.\n\
                 - 9.9.9 page_load_cold_lcp: the lists are read before the first request; accepted.\n"
            ),
        );
        refused_with(&f, &slower, "page_load_cold_lcp is not explained");
        f.repo_file(
            "docs/perf/EXPLAINED.md",
            &format!("# Explained\n\n- {SECOND} page_load_cold_lcp: the lists are read before the first request; accepted.\n"),
        );
        let (code, out, err) = record_second(&f, &slower);
        assert_eq!(code, 0, "{out}{err}");
        assert!(page_load_state(&f).starts_with("page-load passed: median cold largest contentful paint 550 ms"));
    }

    #[test]
    fn test_a_run_of_another_build_or_one_that_is_not_like_the_one_before_is_refused() {
        let f = owing_page_loads();
        refused_with(
            &f,
            &RUN.replace("158.0.8127.3000", "158.0.8127.2900"),
            "the page-load run is of build 158.0.8127.2900, not 158.0.8127.3000",
        );
        // a run of several browsers is read by its first one: another browser first is another build
        refused_with(
            &f,
            &RUN.replace(
                "\"browsers\": {",
                "\"browsers\": {\"Chrome\": {\"version\": \"158.0.8127.30\", \"sites\": {}}, ",
            ),
            "the page-load run is of build 158.0.8127.30, not 158.0.8127.3000 (the first browser of the run",
        );
        refused_with(
            &f,
            &RUN.replace("\"version\": \"158.0.8127.3000\", ", ""),
            "the page-load run names no build",
        );
        // fewer loads of each page than the kept run made give a rougher median
        refused_with(
            &f,
            &RUN.replace("\"runs\": 10", "\"runs\": 3"),
            "the release's run loaded each page 3 time(s) and the baseline 10: run it with --runs 10 or more",
        );
        // a faster run of the live network says nothing: it is refused, not passed
        refused_with(
            &f,
            &pages("100.0", "100.0").replace("\"mode\": \"replay\"", "\"mode\": \"online\""),
            "the release's run was not replayed from a recording",
        );
        // a page the run before measured and this one did not: the median would be of other pages
        refused_with(
            &f,
            &pages("400.0", "0"),
            "1 page(s) the baseline measured have no cold largest contentful paint in the release's run \
             (https://b.example/)",
        );
        refused_with(&f, "not json", "the page-load run could not be read (JSONDecodeError)");
        // a page only this run measured does not move the medians: both are of the pages of the run before
        let one_more = RUN.replace(
            "\"sites\": {",
            "\"sites\": {\"https://0.example/\": {\"cold\": {\"lcp\": 9000.0}, \"failed\": 0}, ",
        );
        let (code, out, err) = record_second(&f, &one_more);
        assert_eq!(code, 0, "{out}{err}");
    }

    #[test]
    fn test_a_run_of_older_tools_is_refused_until_the_previous_release_is_run_again_with_the_same_tools() {
        let f = owing_page_loads();
        let blocked = RUN.replace(
            "\"mode\": \"replay\", ",
            "\"mode\": \"replay\", \"network\": \"blocked\", ",
        );
        // the kept run has no network field (it counts as not blocked), so the blocked new run is refused
        let (code, out, err) = record_second(&f, &blocked);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            err.contains("the baseline was measured with the network not blocked")
                && err.contains("the release's run with the network blocked")
                && err.contains("run the previous release again with the same tools"),
            "{err}"
        );
        assert_eq!(page_load_state(&f), "page-load owed");
        // running the previous release again with the same tools gives both runs the blocked network
        let before = RUN.replace("158.0.8127.3000", "158.0.8127.2900").replace(
            "\"mode\": \"replay\", ",
            "\"mode\": \"replay\", \"network\": \"blocked\", ",
        );
        f.repo_file(BASELINE, &before);
        let (code, out, err) = record_second(&f, &blocked);
        assert_eq!(code, 0, "{out}{err}");
        assert!(
            page_load_state(&f).starts_with("page-load passed:"),
            "{}",
            page_load_state(&f)
        );
    }

    #[test]
    fn test_without_the_run_of_the_release_before_nothing_is_compared() {
        let f = owing_page_loads();
        fs::remove_file(f.repo.join(BASELINE)).unwrap();
        refused_with(
            &f,
            RUN,
            "docs/perf/page-load-baseline.json is not there: the run of the release before",
        );
        f.repo_file(BASELINE, "not json");
        refused_with(
            &f,
            RUN,
            "docs/perf/page-load-baseline.json could not be read (JSONDecodeError)",
        );
        // the release's own run kept as the baseline before it was recorded: it would pass against itself
        f.repo_file(BASELINE, RUN);
        refused_with(
            &f,
            RUN,
            "docs/perf/page-load-baseline.json is a run of build 158.0.8127.3000 itself: it has to be the run of \
             Thoron 0.1.10, build 158.0.8127.2900",
        );
        // a run that was left behind, of a build that is not the release before
        f.repo_file(BASELINE, &RUN.replace("158.0.8127.3000", "158.0.8127.2800"));
        refused_with(
            &f,
            RUN,
            "docs/perf/page-load-baseline.json is a run of build 158.0.8127.2800: it has to be the run of Thoron \
             0.1.10, build 158.0.8127.2900, the newest release before this one whose page loads did not fail",
        );
        // and a kept run that names no build is the run of no release
        f.repo_file(BASELINE, &RUN.replace("\"version\": \"158.0.8127.3000\", ", ""));
        refused_with(
            &f,
            RUN,
            "docs/perf/page-load-baseline.json names no build (its first browser has no \"version\"): it has to \
             be the run of Thoron 0.1.10, build 158.0.8127.2900",
        );
        // without a record of a release before, there is nothing a kept run could be of
        fs::remove_file(record_file(&f, FIRST)).unwrap();
        refused_with(
            &f,
            RUN,
            "no release before Thoron 0.1.11 has a follow-up record whose page loads stand",
        );
    }

    #[test]
    fn test_a_release_that_does_not_owe_its_page_loads_is_told_so() {
        let f = owing();
        let run = unstamped(&f, "page-load-run.json", RUN);
        not_asked(
            &f,
            &argv!["record", "--repo", f.repo, "--version", FIRST, "--page-load", run],
            "Thoron 0.1.10 does not owe the page loads: the releases from 0.1.11 on do (--page-load)",
        );
    }

    #[test]
    fn test_a_follow_link_run_is_never_taken_by_the_release_gate() {
        use crate::page_load_gate as gate;
        let plain = thoron_common::pyjson::loads(RUN).unwrap();
        let follow = thoron_common::pyjson::loads(&RUN.replace(
            "\"mode\": \"replay\", ",
            "\"mode\": \"replay\", \"navigation\": \"follow-link\", ",
        ))
        .unwrap();
        assert_eq!(
            gate::unlike(&follow, &plain),
            vec![
                "the baseline followed a link to the next page and went back (--follow-link): measure the plain \
                 page loads"
                    .to_string(),
            ]
        );
        assert_eq!(
            gate::unlike(&plain, &follow),
            vec![
                "the release's run followed a link to the next page and went back (--follow-link): measure the \
                 plain page loads"
                    .to_string(),
            ]
        );
        assert_eq!(gate::unlike(&follow, &follow).len(), 2);
        let refused = "page-load compare does not judge follow-link runs yet: it compares the first page's cold \
                        LCP only; compare plain page-load runs";
        assert_eq!(gate::compare(&follow, &plain, None, 5.0), vec![refused.to_string()]);
        assert_eq!(gate::compare(&plain, &follow, None, 5.0), vec![refused.to_string()]);
        assert_eq!(gate::compare(&follow, &follow, None, 5.0), vec![refused.to_string()]);
    }

    #[test]
    fn test_the_release_after_waits_for_the_page_loads() {
        let f = owing_page_loads();
        let tags: Vec<String> = ["v0.1.5", "v0.1.9", "v0.1.10", "v0.1.11"]
            .iter()
            .map(|t| t.to_string())
            .collect();
        let found = fu::gate_problems(&f.repo, &tags, Some("0.1.12"));
        assert!(
            found
                .iter()
                .any(|p| p.contains("Thoron 0.1.11 still owes the page loads")
                    && p.contains("thoron-release follow-up record --page-load")),
            "{found:?}"
        );
    }
}

/// `follow-up record`: the evidence that follows a release, checked as before a release.
mod record_command_tests {
    use super::*;

    #[test]
    fn test_a_soak_of_seven_hours_is_refused_and_one_of_eight_is_recorded() {
        let f = owing();
        let seven = evidence(&f, "soak-7h.txt", &soak("7.00"));
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", seven],
            "the 8 h soak of win-x64-avx2: the soak test ran 7.00 h, not 8",
        );
        // a run may end 0.01 h short of its length, which the report's two places can hide, and no more
        let short = evidence(&f, "soak-short.txt", &soak("7.98"));
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", short],
            "the 8 h soak of win-x64-avx2: the soak test ran 7.98 h, not 8",
        );
        let nearly = evidence(&f, "soak-nearly.txt", &soak("7.99"));
        recorded(&f, &argv!["--variant", VARIANT, "--soak", nearly]);
        let eight = evidence(&f, "soak-8h.txt", FULL_SOAK);
        let out = recorded(&f, &argv!["--variant", VARIANT, "--soak", eight]);
        let hash = sha(stamped(FULL_SOAK, &f.binary()).as_bytes());
        assert_eq!(
            out,
            format!(
                "follow-up: Thoron 0.1.10: the 8 h soak of win-x64-avx2 passed (8.00 h; trend over the second half \
                 +2.11 MB per hour; sha256 {hash})\nfollow-up: docs/perf/follow-up/0.1.10.json is written; Thoron \
                 0.1.10 still owes 2 item(s). Commit it\n"
            )
        );
        // the record holds the hash of the evidence file beside its summary, and nothing else of it
        assert!(
            record_text(&f).contains(&format!(
                "      \"state\": \"passed\",\n      \"summary\": \"8.00 h; trend over the second half +2.11 MB per \
                 hour\",\n      \"sha256\": \"{hash}\"\n"
            )),
            "{}",
            record_text(&f)
        );
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 passed: 8.00 h; trend over the second half +2.11 MB per hour",
                "bench win-x64-avx2 owed",
                "perf-report owed",
            ]
        );
        // nothing of the report but its figures is in the repository: not its path, not its other lines
        let text = record_text(&f);
        assert!(
            !text.contains("soak-8h") && !text.contains("rounds") && !text.contains("settled"),
            "{text}"
        );
    }

    #[test]
    fn test_a_soak_must_be_this_builds_and_must_have_passed() {
        let f = owing();
        let other = evidence(&f, "other.txt", &SOAK_REPORT.replace(BUILD, "158.0.8127.2000"));
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", other],
            "the 8 h soak of win-x64-avx2: the soak test is of build 158.0.8127.2000, not 158.0.8127.3000",
        );
        let failed = evidence(
            &f,
            "failed.txt",
            &SOAK_REPORT.replace("SOAK: PASSED", "SOAK: FAILED (1 problem(s))"),
        );
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", failed],
            "the 8 h soak of win-x64-avx2: the soak test did not pass",
        );
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", f.root().join("no-such-report.txt")],
            "the 8 h soak of win-x64-avx2: the soak report could not be read (FileNotFoundError)",
        );
    }

    #[test]
    fn test_the_benchmark_and_the_speed_report_are_checked_as_before_a_release() {
        let f = owing();
        let slower = evidence(&f, "slower.json", &slower_bench());
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--bench", slower],
            "the benchmark of win-x64-avx2: startup_ms rose 20.0 %",
        );
        let outside = evidence(&f, "outside.md", "# Outside\n");
        not_recorded(
            &f,
            &argv!["--perf-report", outside],
            "the before-and-after speed report: performance report must live inside docs/perf/",
        );
        // a benchmark of another build, or one that names none, is not this release's
        let other = evidence(&f, "other.json", &BENCH.replace(BUILD, "158.0.8127.2900"));
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--bench", other],
            "the benchmark of win-x64-avx2: the benchmark is of build 158.0.8127.2900, not 158.0.8127.3000",
        );
        let unnamed = unstamped(&f, "unnamed.json", &BENCH.replace(BUILD, ""));
        not_recorded(
            &f,
            &argv!["--variant", VARIANT, "--bench", unnamed],
            "the benchmark of win-x64-avx2: the benchmark names no build",
        );
        // a .md of docs/perf that is no speed report of this release is not one
        for (name, text, says) in [
            (
                "docs/perf/2026-11-16-soak-8h.md",
                "# Memory soak test, 8 hours (2026-11-16)\n\nThoron 0.1.10 passed.\n",
                "2026-11-16-soak-8h.md does not begin as thoron-qa-browser update-perf begins a report",
            ),
            (
                "docs/perf/2026-12-16-0.1.5-to-0.1.9.md",
                "# Thoron 0.1.9 against Thoron 0.1.5 (ROADMAP Q.9), 2026-12-16\n\n- Faster.\n",
                "2026-12-16-0.1.5-to-0.1.9.md measures 'Thoron 0.1.9', not Thoron 0.1.10",
            ),
        ] {
            f.repo_file(name, text);
            not_recorded(
                &f,
                &argv!["--perf-report", name],
                &format!("the before-and-after speed report: {says}"),
            );
        }
        // one refusal among several keeps all of them out of the record
        let bench = evidence(&f, "bench.json", BENCH);
        not_recorded(
            &f,
            &argv![
                "--variant",
                VARIANT,
                "--bench",
                bench,
                "--soak",
                evidence(&f, "soak-7h.txt", &soak("7.00"))
            ],
            "the 8 h soak of win-x64-avx2: the soak test ran 7.00 h, not 8",
        );
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9\n\n## Summary\n\n- No regression.\n",
        );
        f.repo_file("docs/perf/2026-12-17-0.1.9-to-0.1.10/comparison.json", ONLINE_SUITES);
        let out = recorded(
            &f,
            &argv![
                "--variant",
                VARIANT,
                "--bench",
                bench,
                "--soak",
                evidence(&f, "soak-8h.txt", SOAK_REPORT),
                "--perf-report",
                report
            ],
        );
        assert!(
            out.ends_with(
                "follow-up: docs/perf/follow-up/0.1.10.json is written; Thoron 0.1.10 owes nothing more. Commit it\n"
            ),
            "{out}"
        );
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 passed: 8.00 h".to_string(),
                format!("bench win-x64-avx2 passed: {BENCH_SUMMARY}"),
                format!("perf-report passed: {report}"),
            ]
        );
        // each with the hash of its own file; the report's is of the file in the repository
        let hashes: Vec<String> = record_of(&f)
            .items
            .iter()
            .map(|item| match &item.state {
                State::Passed { sha256, .. } => sha256.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            hashes,
            [
                sha(stamped(SOAK_REPORT, &f.binary()).as_bytes()),
                sha(stamped(BENCH, &f.binary()).as_bytes()),
                sha(&fs::read(f.repo.join(report)).unwrap()),
            ]
        );
        // a regression that is explained for the version passes, as before a release
        let g = owing();
        g.repo_file(
            "docs/perf/EXPLAINED.md",
            "# Explained\n\n- 0.1.10 startup_ms: the lists load at start; 80 ms, accepted.\n",
        );
        recorded(
            &g,
            &argv![
                "--variant",
                VARIANT,
                "--bench",
                evidence(&g, "slower.json", &slower_bench())
            ],
        );
    }

    #[test]
    fn test_a_speed_report_whose_comparison_lists_the_three_online_suites_is_recorded() {
        let f = owing();
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9 (ROADMAP Q.9), 2026-12-17\n\n## Summary\n\n- No regression.\n",
        );
        f.repo_file("docs/perf/2026-12-17-0.1.9-to-0.1.10/comparison.json", ONLINE_SUITES);
        recorded(&f, &argv!["--perf-report", report]);
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 owed".to_string(),
                "bench win-x64-avx2 owed".to_string(),
                format!("perf-report passed: {report}"),
            ]
        );
    }

    #[test]
    fn test_a_speed_report_whose_comparison_lists_no_online_suite_is_refused() {
        let f = owing();
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9 (ROADMAP Q.9), 2026-12-17\n\n## Summary\n\n- No regression.\n",
        );
        f.repo_file(
            "docs/perf/2026-12-17-0.1.9-to-0.1.10/comparison.json",
            "{\"online\": [], \"offline\": [{\"key\": \"startup_ms\"}]}\n",
        );
        not_recorded(
            &f,
            &argv!["--perf-report", report],
            "the before-and-after speed report: 2026-12-17-0.1.9-to-0.1.10.md: \
             2026-12-17-0.1.9-to-0.1.10/comparison.json lists no online suites; a release's speed report needs \
             Speedometer 3.0, JetStream 2.1 and MotionMark 1.3.1: run thoron-qa-browser update-perf again, without \
             --offline-only",
        );
    }

    #[test]
    fn test_a_speed_report_whose_comparison_lacks_a_suite_is_refused_and_names_it() {
        // update-perf leaves out a suite that gave no score, as JetStream 2 did in four of five starts on 0.1.9
        let f = owing();
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9 (ROADMAP Q.9), 2026-12-17\n\n## Summary\n\n- No regression.\n\n\
             ## Online suites\n\n- Speedometer 3.0 and MotionMark 1.3.1.\n",
        );
        f.repo_file(
            "docs/perf/2026-12-17-0.1.9-to-0.1.10/comparison.json",
            "{\"online\": [{\"key\": \"speedometer3\"}, {\"key\": \"motionmark\"}], \"offline\": []}\n",
        );
        not_recorded(
            &f,
            &argv!["--perf-report", report],
            "the before-and-after speed report: 2026-12-17-0.1.9-to-0.1.10.md: \
             2026-12-17-0.1.9-to-0.1.10/comparison.json lacks JetStream 2.1; a release's speed report needs \
             Speedometer 3.0, JetStream 2.1 and MotionMark 1.3.1: run thoron-qa-browser update-perf again, without \
             --offline-only",
        );
    }

    #[test]
    fn test_a_speed_report_without_its_comparison_json_is_refused() {
        // its ## Online suites section does not say which suites gave a score, so it is not read
        let f = owing();
        let report = "docs/perf/2026-12-17-0.1.9-to-0.1.10.md";
        f.repo_file(
            report,
            "# Thoron 0.1.10 against Thoron 0.1.9 (ROADMAP Q.9), 2026-12-17\n\n## Summary\n\n- No regression.\n\n\
             ## Online suites\n\n- Speedometer 3.0.\n",
        );
        not_recorded(
            &f,
            &argv!["--perf-report", report],
            "the before-and-after speed report: 2026-12-17-0.1.9-to-0.1.10.md: \
             2026-12-17-0.1.9-to-0.1.10/comparison.json is not beside the report, so its online suites are not \
             known; keep the report's folder with it, as thoron-qa-browser update-perf writes them",
        );
    }

    #[test]
    fn test_no_file_is_the_evidence_of_two_items() {
        // a soak or a benchmark of one variant says nothing of the other: the report names its build only
        let f = fixture();
        prepared(&f, short());
        f.record(vec![("variant", str_value(SSE4)), ("source_tag", str_value("v0.1.10"))]);
        prepared(
            &f,
            Prep {
                dist: Some(f.dist.with_file_name("dist-sse4")),
                variant: Some(SSE4.into()),
                ..short()
            },
        );
        let eight = evidence(&f, "soak-8h.txt", SOAK_REPORT);
        recorded(&f, &argv!["--variant", VARIANT, "--soak", eight]);
        not_recorded(
            &f,
            &argv!["--variant", SSE4, "--soak", eight],
            "the 8 h soak of win-x64-sse4: this file is already the evidence of the 8 h soak of win-x64-avx2: each \
             item has evidence of its own",
        );
        // the same file again for its own item is no second item
        recorded(&f, &argv!["--variant", VARIANT, "--soak", eight]);
        // a run of its own, which is another file, is taken
        let own = evidence(&f, "soak-8h-sse4.txt", &soak("8.02"));
        recorded(&f, &argv!["--variant", SSE4, "--soak", own]);
        assert_eq!(
            states(&record_of(&f))[..3],
            [
                "soak win-x64-avx2 passed: 8.00 h",
                "bench win-x64-avx2 owed",
                "soak win-x64-sse4 passed: 8.02 h"
            ]
        );
    }

    #[test]
    fn test_an_item_that_failed_is_recorded_with_what_is_done_about_it() {
        let f = owing();
        let out = recorded(
            &f,
            &argv![
                "--variant",
                VARIANT,
                "--failed",
                "soak",
                "--note",
                "  memory grows 14 MB an hour with many tabs; fixed in 0.1.11  "
            ],
        );
        assert!(
            out.starts_with(
                "follow-up: Thoron 0.1.10: the 8 h soak of win-x64-avx2 failed: memory grows 14 MB an hour with many \
                 tabs; fixed in 0.1.11\n"
            ),
            "{out}"
        );
        assert_eq!(
            states(&record_of(&f)),
            [
                "soak win-x64-avx2 failed: memory grows 14 MB an hour with many tabs; fixed in 0.1.11",
                "bench win-x64-avx2 owed",
                "perf-report owed",
            ]
        );
        recorded(
            &f,
            &argv![
                "--failed",
                "perf-report",
                "--note",
                "no quiet PC this week; measured with 0.1.11"
            ],
        );
        // a later run that passes is recorded over it
        recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", evidence(&f, "soak-8h.txt", SOAK_REPORT)],
        );
        assert_eq!(states(&record_of(&f))[0], "soak win-x64-avx2 passed: 8.00 h");
    }

    #[test]
    fn test_what_record_is_not_asked_in_a_way_it_takes() {
        let f = owing();
        let base = || argv!["record", "--repo", f.repo, "--version", FIRST];
        let with = |more: &[String]| [base(), more.to_vec()].concat();
        let eight = evidence(&f, "soak-8h.txt", SOAK_REPORT);
        for (more, says) in [
            (
                argv![],
                "nothing to record: give --soak, --bench, --perf-report or --failed",
            ),
            (argv!["--variant", VARIANT], "nothing to record"),
            (
                argv!["--soak", eight],
                "--variant is needed: the 8 h soak is measured for each variant (win-x64-avx2)",
            ),
            (
                argv!["--variant", SSE4, "--soak", eight],
                "docs/perf/follow-up/0.1.10.json names no variant 'win-x64-sse4': its variants are win-x64-avx2",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "soak"],
                "--failed needs --note: one line that says what is done about it",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "soak", "--note", "  "],
                "--note is one line",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "soak", "--note", "one\ntwo"],
                "--note is one line",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "soak", "--note", "x".repeat(401)],
                "--note is one line of at most 400 characters",
            ),
            (
                argv!["--variant", VARIANT, "--note", "why"],
                "--note: only with --failed",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "page-load", "--note", "why"],
                "--failed names no item of Thoron 0.1.10 ('page-load'): its items are soak, bench, perf-report",
            ),
            (
                argv![
                    "--variant",
                    VARIANT,
                    "--failed",
                    "soak",
                    "--note",
                    "why",
                    "--soak",
                    eight
                ],
                "--failed goes alone",
            ),
            (
                argv!["--variant", VARIANT, "--failed", "perf-report", "--note", "why"],
                "--variant win-x64-avx2: the before-and-after speed report is the release's, not a variant's",
            ),
        ] {
            not_asked(&f, &with(&more), says);
        }
        // a release that owes nothing, a version that is none, and a release prepare wrote no record for
        for (version, says) in [
            (
                "0.1.9",
                "Thoron 0.1.9 owes nothing: the releases before 0.1.10 passed every gate",
            ),
            (
                "0.1.010",
                "--version is not a Thoron version of three plain numbers: '0.1.010'",
            ),
            ("../0.1.10", "--version is not a Thoron version of three plain numbers"),
            (
                "0.1.11",
                "no docs/perf/follow-up/0.1.11.json in the repository: thoron-release release prepare writes",
            ),
        ] {
            let argv = argv![
                "record",
                "--repo",
                f.repo,
                "--version",
                version,
                "--variant",
                VARIANT,
                "--soak",
                eight
            ];
            not_asked(&f, &argv, says);
        }
        assert!(!record_file(&f, "0.1.11").exists()); // record never makes a record
                                                      // there is no option that sets an item passed without its evidence
        let (code, _, err) = follow_up(&f, &with(&argv!["--variant", VARIANT, "--passed", "soak"]));
        assert_eq!(code, 2);
        assert!(err.contains("unrecognized arguments: --passed soak"), "{err}");
        assert_eq!(record_text(&f), owed(&f));
    }

    #[test]
    fn test_a_record_a_person_changed_is_not_recorded_into() {
        let f = owing();
        f.repo_file(RECORD, &OWED.replace("\"schema\": 1", "\"schema\": 2"));
        let argv = argv![
            "record",
            "--repo",
            f.repo,
            "--version",
            FIRST,
            "--variant",
            VARIANT,
            "--soak",
            evidence(&f, "soak-8h.txt", SOAK_REPORT)
        ];
        not_asked(
            &f,
            &argv,
            "follow-up: docs/perf/follow-up/0.1.10.json is not a follow-up record: its schema is not 1",
        );
    }

    #[test]
    fn test_the_command_line_names_the_tool_and_its_commands() {
        let f = fixture();
        let (code, out, _) = follow_up(&f, &argv!["--help"]);
        assert_eq!(code, 0);
        assert!(
            out.starts_with("usage: thoron-release follow-up [-h] {record,check} ..."),
            "{out}"
        );
        assert!(out.contains("thoron-release follow-up check --repo ."), "{out}");
        let (code, out, _) = follow_up(&f, &argv!["record", "--help"]);
        assert_eq!(code, 0);
        for option in [
            "--repo REPO",
            "--version VERSION",
            "--soak SOAK",
            "--bench BENCH",
            "--perf-report",
            "--failed ITEM",
        ] {
            assert!(out.contains(option), "{option} in {out}");
        }
        let (code, _, err) = follow_up(&f, &argv!["forgive"]);
        assert_eq!(code, 2);
        assert!(err.contains("invalid choice: 'forgive'"), "{err}");
        // through the program's own list of tools, under either spelling
        for tool in ["follow-up", "follow_up"] {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            assert_eq!(crate::main(&argv![tool, "--help"], &mut out, &mut err), 0);
            assert!(String::from_utf8_lossy(&out).starts_with("usage: thoron-release follow-up"));
        }
    }
}

/// `follow-up check`: what each release owes.
mod check_command_tests {
    use super::*;

    fn check(f: &ReleaseFixture, more: &[String]) -> (i32, String, String) {
        let mut args = argv!["check", "--repo", f.repo];
        args.extend(more.iter().cloned());
        follow_up(f, &args)
    }

    #[test]
    fn test_what_is_owed_is_printed_and_ends_with_1() {
        let f = owing();
        let (code, out, err) = check(&f, &[]);
        assert_eq!(
            (code, out.as_str(), err.as_str()),
            (
                1,
                "Thoron 0.1.10 (build 158.0.8127.3000):\n    owed    the 8 h soak of win-x64-avx2\n    owed    the \
                 benchmark of win-x64-avx2\n    owed    the before-and-after speed report\nfollow-up: 3 item(s) owed, \
                 0 record(s) missing or not in order\n",
                ""
            )
        );
        recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", evidence(&f, "soak-8h.txt", SOAK_REPORT)],
        );
        recorded(
            &f,
            &argv![
                "--variant",
                VARIANT,
                "--failed",
                "bench",
                "--note",
                "start-up 12 % slower; fixed in 0.1.11"
            ],
        );
        let (code, out, _) = check(&f, &[]);
        assert_eq!(
            (code, out),
            (
                1,
                format!(
                    "Thoron 0.1.10 (build 158.0.8127.3000):\n    passed  the 8 h soak of win-x64-avx2: 8.00 h; sha256 \
                     {}\n    failed  the benchmark of win-x64-avx2: start-up 12 % slower; fixed in 0.1.11\n    owed    \
                     the before-and-after speed report\nfollow-up: 1 item(s) owed, 0 record(s) missing or not in \
                     order\n",
                    sha(stamped(SOAK_REPORT, &f.binary()).as_bytes())
                )
            )
        );
        recorded(&f, &argv!["--failed", "perf-report", "--note", "measured with 0.1.11"]);
        let (code, out, err) = check(&f, &[]);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.ends_with("follow-up: nothing is owed\n"), "{out}");
    }

    #[test]
    fn test_check_fails_when_the_records_folder_cannot_be_listed() {
        let f = fixture();
        f.repo_file("docs/perf/follow-up", "a file in place of the folder");
        let (code, out, err) = check(&f, &[]);
        assert_eq!(code, 1, "{out}{err}");
        assert!(err.contains("docs/perf/follow-up cannot be listed"), "{err}");
        assert!(!out.contains("nothing is owed"), "{out}");
        assert_eq!(check(&f, &argv!["--version", "0.1.9"]).0, 0);
    }

    #[test]
    fn test_a_release_tag_without_its_record_and_a_file_that_is_no_record_are_owed() {
        // the releases before 0.1.10 owe nothing
        let f = fixture();
        assert_eq!(
            check(&f, &[]),
            (0, "follow-up: nothing is owed\n".to_string(), String::new())
        );
        // 0.1.10 is published and its record is not there
        f.tags.borrow_mut().push("v0.1.10".into());
        let (code, out, err) = check(&f, &[]);
        assert_eq!(code, 1, "{out}{err}");
        assert_eq!(
            err,
            "follow-up: Thoron 0.1.10 has no follow-up record (docs/perf/follow-up/0.1.10.json): prepare writes it \
             with the release, so put it back from the repository's history\n"
        );
        assert_eq!(out, "follow-up: 0 item(s) owed, 1 record(s) missing or not in order\n");
        // files of the folder that are no records
        f.repo_file(RECORD, "{}");
        f.repo_file("docs/perf/follow-up/notes.json", "{}");
        let (code, _, err) = check(&f, &[]);
        assert_eq!(code, 1);
        assert!(
            err.contains("follow-up: docs/perf/follow-up/notes.json is named for no Thoron version\n"),
            "{err}"
        );
        assert!(
            err.contains(
                "follow-up: Thoron 0.1.10: docs/perf/follow-up/0.1.10.json is not a follow-up record: its schema is \
                 not 1\n"
            ),
            "{err}"
        );
    }

    #[test]
    fn test_one_release_can_be_asked_for() {
        let f = owing();
        let (code, out, _) = check(&f, &argv!["--version", FIRST]);
        assert_eq!(code, 1);
        assert!(out.starts_with("Thoron 0.1.10 (build 158.0.8127.3000):\n"), "{out}");
        assert_eq!(check(&f, &argv!["--version", "0.1.9"]).0, 0);
        // a release that should have a record and has none
        let (code, _, err) = check(&f, &argv!["--version", SECOND]);
        assert_eq!(code, 1);
        assert!(err.contains("Thoron 0.1.11 has no follow-up record"), "{err}");
        let (code, _, err) = check(&f, &argv!["--version", "0.1"]);
        assert_eq!(code, 2);
        assert!(
            err.contains("--version is not a Thoron version of three plain numbers: '0.1'"),
            "{err}"
        );
    }

    #[test]
    fn test_the_tags_are_those_of_the_repository_given() {
        let f = fixture();
        let asked: RefCell<Vec<PathBuf>> = RefCell::new(Vec::new());
        let hooks = Hooks {
            release_tags: Box::new(|repo: &Path| {
                asked.borrow_mut().push(repo.to_path_buf());
                Err("fatal: not a git repository".into())
            }),
            ..Hooks::default()
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = fu::main_with(&hooks, &argv!["check", "--repo", f.repo], &mut out, &mut err);
        assert_eq!(code, 2);
        assert_eq!(
            String::from_utf8_lossy(&err),
            "follow-up: fatal: not a git repository\n"
        );
        assert_eq!(asked.borrow().as_slice(), std::slice::from_ref(&f.repo));
    }
}

/// The gate `follow-up` of the next release: what the newest release still owes stops it.
mod gate_tests {
    use super::*;

    /// The repository of the next release, with the record of 0.1.10 in these states (one variant).
    fn with_record(soak: State, bench: State, report: State) -> ReleaseFixture {
        let f = next_fixture();
        let mut record = Record::new(FIRST, "158.0.8127.2900");
        record.set(fu::kind("soak").unwrap(), Some(VARIANT), soak);
        record.set(fu::kind("bench").unwrap(), Some(VARIANT), bench);
        record.set(fu::kind("perf-report").unwrap(), None, report);
        fu::write(&f.repo, &record).unwrap();
        f
    }

    fn passed() -> State {
        passed_with('a')
    }

    #[test]
    fn test_an_owed_item_blocks_the_next_release() {
        let f = with_record(State::Owed, passed(), State::Owed);
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 1, "{out}{err}");
        assert_eq!(
            err,
            "release: follow-up: Thoron 0.1.10 still owes the 8 h soak of win-x64-avx2: measure it and give it to \
             thoron-release follow-up record --soak\nrelease: follow-up: Thoron 0.1.10 still owes the \
             before-and-after speed report: measure it and give it to thoron-release follow-up record \
             --perf-report\n"
        );
        assert_eq!(out, "release: 2 problem(s); nothing was packaged\n");
        f.assert_nothing_packaged(None);
        assert!(!record_file(&f, SECOND).exists());
    }

    #[test]
    fn test_everything_passed_allows_it() {
        let f = with_record(passed(), passed_with('b'), passed_with('c'));
        assert_eq!(
            fu::gate_problems(&f.repo, &f.tags.borrow(), Some(SECOND)),
            Vec::<String>::new()
        );
        f.passes(&[]);
        // and the next release has its own record now
        assert!(record_file(&f, SECOND).is_file());
    }

    #[test]
    fn test_a_failed_item_blocks_without_a_note_and_allows_with_one() {
        let f = with_record(
            passed(),
            State::Failed("start-up 12 % slower; fixed in 0.1.11".into()),
            passed_with('c'),
        );
        f.passes(&[]);
        // a person set an item failed by hand, with no note
        let text = read(&record_file(&f, FIRST));
        for without in [
            text.replace(",\n      \"note\": \"start-up 12 % slower; fixed in 0.1.11\"", ""),
            text.replace("start-up 12 % slower; fixed in 0.1.11", ""),
            text.replace("start-up 12 % slower; fixed in 0.1.11", "   "),
        ] {
            assert_ne!(without, text);
            f.repo_file(RECORD, &without);
            f.refused(
                "follow-up: Thoron 0.1.10: the benchmark of win-x64-avx2 failed and no note says what is done about \
                 it (thoron-release follow-up record --failed bench --note)",
                &[],
            );
        }
    }

    #[test]
    fn test_a_release_older_than_the_first_that_owes_anything_owes_nothing() {
        // 0.1.10 after the release 0.1.9: no record of 0.1.9, and none is asked for
        let f = fixture();
        assert!(!f.repo.join("docs/perf/follow-up").exists());
        assert_eq!(
            fu::gate_problems(&f.repo, &f.tags.borrow(), Some(FIRST)),
            Vec::<String>::new()
        );
        prepared(&f, Prep::default());
        // a first release (no tag at all, no record) owes nothing either
        let first = ReleaseFixture::new();
        assert_eq!(fu::gate_problems(&first.repo, &[], Some("0.1.1")), Vec::<String>::new());
        // and a file named for a release before the first that owes anything is not read
        let g = with_record(passed(), passed_with('b'), passed_with('c'));
        g.repo_file("docs/perf/follow-up/0.1.9.json", "not a record");
        assert_eq!(
            fu::gate_problems(&g.repo, &g.tags.borrow(), Some(SECOND)),
            Vec::<String>::new()
        );
        assert_eq!(rel::FOLLOW_UP_SINCE, "0.1.10");
    }

    #[test]
    fn test_a_record_that_owes_blocks_whatever_the_tags_say() {
        // 0.1.10 was published from its draft: its tag is on GitHub and was not fetched here
        let f = owing();
        f.set_version(BUILD, Some(SECOND));
        assert_eq!(*f.tags.borrow(), ["v0.1.5", "v0.1.9"]);
        let found = fu::gate_problems(&f.repo, &f.tags.borrow(), Some(SECOND));
        assert_eq!(
            found,
            [
                "Thoron 0.1.10 still owes the 8 h soak of win-x64-avx2: measure it and give it to thoron-release \
                 follow-up record --soak",
                "Thoron 0.1.10 still owes the benchmark of win-x64-avx2: measure it and give it to thoron-release \
                 follow-up record --bench",
                "Thoron 0.1.10 still owes the before-and-after speed report: measure it and give it to \
                 thoron-release follow-up record --perf-report",
                "Thoron 0.1.10 has a record and no release tag in this repository: fetch the tags. If that build was \
                 never published, delete docs/perf/follow-up/0.1.10.json by hand",
            ]
        );
        let (code, out, err) = f.prepare(&[]);
        assert_eq!(code, 1, "{out}{err}");
        for line in &found {
            assert!(
                err.contains(&format!("release: follow-up: {line}\n")),
                "{line} in {err}"
            );
        }
        assert_eq!(out, "release: 4 problem(s); nothing was packaged\n");
        assert!(!record_file(&f, SECOND).exists());
        // the record of the version that is prepared is its own, and a record of a later one is not this gate's
        assert_eq!(
            fu::gate_problems(&f.repo, &f.tags.borrow(), Some(FIRST)),
            Vec::<String>::new()
        );
        // with no version to prepare, every record counts
        assert_eq!(fu::gate_problems(&f.repo, &f.tags.borrow(), None), found);
        assert_eq!(fu::gate_problems(&f.repo, &f.tags.borrow(), Some("next")), found);
        // a record that cannot be read blocks too, and so does a file that is named for no release
        f.repo_file(RECORD, "{}");
        f.repo_file("docs/perf/follow-up/notes.json", "{}");
        assert_eq!(
            fu::gate_problems(&f.repo, &f.tags.borrow(), Some(SECOND)),
            [
                "docs/perf/follow-up/notes.json is named for no Thoron version: the folder holds the records of \
                 releases only",
                "Thoron 0.1.10: docs/perf/follow-up/0.1.10.json is not a follow-up record: its schema is not 1",
                "Thoron 0.1.10 has a record and no release tag in this repository: fetch the tags. If that build was \
                 never published, delete docs/perf/follow-up/0.1.10.json by hand",
            ]
        );
        // once it owes nothing, the next release goes on, tag or no tag
        fs::remove_file(f.repo.join("docs/perf/follow-up/notes.json")).unwrap();
        let mut record = Record::new(FIRST, BUILD);
        record.set(fu::kind("soak").unwrap(), Some(VARIANT), passed());
        record.set(fu::kind("bench").unwrap(), Some(VARIANT), passed_with('b'));
        record.set(
            fu::kind("perf-report").unwrap(),
            None,
            State::Failed("measured with 0.1.11".into()),
        );
        fu::write(&f.repo, &record).unwrap();
        assert_eq!(
            fu::gate_problems(&f.repo, &f.tags.borrow(), Some(SECOND)),
            Vec::<String>::new()
        );
    }

    #[test]
    fn test_a_missing_record_of_the_newest_release_blocks() {
        let f = next_fixture();
        f.refused(
            "follow-up: Thoron 0.1.10 has no follow-up record (docs/perf/follow-up/0.1.10.json): prepare writes it \
             with the release, so put it back from the repository's history",
            &[],
        );
        // the newest release is the highest tag, whatever order git lists them in
        *f.tags.borrow_mut() = vec!["v0.1.10".into(), "v0.1.9".into(), "adblock-resources".into()];
        f.refused("follow-up: Thoron 0.1.10 has no follow-up record", &[]);
    }

    #[test]
    fn test_a_record_a_person_changed_is_a_problem_and_never_a_pass() {
        let f = with_record(passed(), passed_with('b'), passed_with('c'));
        let good = read(&record_file(&f, FIRST));
        assert_eq!(fu::release_problems(&f.repo, FIRST), Vec::<String>::new());
        let (a, b, c) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let soak_item = format!(
            "    {{\n      \"item\": \"soak\",\n      \"variant\": \"win-x64-avx2\",\n      \"state\": \
             \"passed\",\n      \"summary\": \"8.00 h\",\n      \"sha256\": \"{a}\"\n    }},\n"
        );
        let soak_item = soak_item.as_str();
        assert!(good.contains(soak_item), "{good}");
        let report_item = format!(
            ",\n    {{\n      \"item\": \"perf-report\",\n      \"state\": \"passed\",\n      \"summary\": \"8.00 \
             h\",\n      \"sha256\": \"{c}\"\n    }}"
        );
        let report_item = report_item.as_str();
        assert!(good.contains(report_item), "{good}");
        let soak_hash = format!(",\n      \"sha256\": \"{a}\"");
        let bytes: &[u8] = &[0x7b, 0xff, 0x7d];
        for (changed, says) in [
            (String::new(), "is not JSON"),
            ("[]".into(), "is not a follow-up record: it is not a JSON object"),
            ("{}".into(), "is not a follow-up record: its schema is not 1"),
            (good[..good.len() / 2].to_string(), "is not JSON"),
            (good.replace("\"schema\": 1", "\"schema\": 2"), "its schema is not 1"),
            (
                good.replace("\"schema\": 1", "\"schema\": \"1\""),
                "its schema is not 1",
            ),
            (good.replace("\"schema\": 1", "\"schema\": true"), "its schema is not 1"),
            (
                good.replace("\"thoron_version\": \"0.1.10\"", "\"thoron_version\": \"0.1.9\""),
                "it is the record of Thoron 0.1.9, not 0.1.10",
            ),
            (
                good.replace("158.0.8127.2900", "the build"),
                "it names no build number of four numbers",
            ),
            (
                good.replace("\"build\": \"158.0.8127.2900\",\n", ""),
                "it names no build number of four numbers",
            ),
            (
                good.replace("\"schema\": 1,", "\"schema\": 1,\n  \"waived\": true,"),
                "it has a key these tools do not write ('waived')",
            ),
            (
                good.replace("\"items\": [", "\"items\": {")
                    .replace("\n  ]\n", "\n  }\n"),
                "is not JSON",
            ),
            (
                good.replace(soak_item, ""),
                "it does not name the 8 h soak of win-x64-avx2",
            ),
            (
                good.replace(report_item, ""),
                "it does not name the before-and-after speed report",
            ),
            (
                good.replace("\"items\": [", &format!("\"items\": [\n{soak_item}")),
                "it names the 8 h soak of win-x64-avx2 twice",
            ),
            (
                good.replacen(",\n      \"summary\": \"8.00 h\"", "", 1),
                "the item soak is passed without one short line that sums up its evidence",
            ),
            (
                good.replacen("\"summary\": \"8.00 h\"", "\"summary\": \"\"", 1),
                "the item soak is passed without one short line that sums up its evidence",
            ),
            // a pass a person typed: no hash of an evidence file, or what is none
            (
                good.replace(&soak_hash, ""),
                "the item soak is passed without one short line that sums up its evidence and the SHA-256 of its \
                 evidence file: an item is set passed by prepare or follow-up record, from a file they checked",
            ),
            (
                good.replace(&a, &"A".repeat(64)),
                "the item soak is passed without one short line that sums up its evidence and the SHA-256",
            ),
            (
                good.replace(&a, &"a".repeat(63)),
                "the item soak is passed without one short line that sums up its evidence and the SHA-256",
            ),
            (
                good.replace(&a, "see the soak of 2026-12-17"),
                "the item soak is passed without one short line that sums up its evidence and the SHA-256",
            ),
            (
                good.replace(&format!("\"sha256\": \"{a}\""), "\"sha256\": 7"),
                "the item soak has a sha256 that is not text",
            ),
            // one file as the evidence of two items
            (
                good.replace(&b, &a),
                "the benchmark of win-x64-avx2 and the 8 h soak of win-x64-avx2 have the same evidence file: each \
                 item has evidence of its own",
            ),
            (
                good.replace(&c, &b),
                "the before-and-after speed report and the benchmark of win-x64-avx2 have the same evidence file",
            ),
            (
                good.replacen("\"state\": \"passed\"", "\"state\": \"waived\"", 1),
                "the item soak is not in order (state 'waived'): an item is owed, passed with a summary, or failed \
                 with a note",
            ),
            (
                good.replacen("\"state\": \"passed\"", "\"state\": \"owed\"", 1),
                "the item soak is not in order (state 'owed'): an item is owed, passed with a summary, or failed \
                 with a note",
            ),
            (
                good.replacen("\"state\": \"passed\"", "\"state\": \"failed\"", 1),
                "the item soak is not in order (state 'failed')",
            ),
            (
                good.replacen(
                    "\"state\": \"passed\"",
                    "\"state\": \"passed\",\n      \"note\": \"fine\"",
                    1,
                ),
                "the item soak is not in order (state 'passed')",
            ),
            (
                good.replacen(
                    "\"state\": \"passed\"",
                    "\"state\": \"passed\",\n      \"by\": \"hand\"",
                    1,
                ),
                "an item has a key these tools do not write ('by')",
            ),
            (
                good.replacen("\"item\": \"soak\"", "\"item\": \"page-load\"", 1),
                "it names an item this release does not owe ('page-load')",
            ),
            (
                good.replacen("\"variant\": \"win-x64-avx2\",\n", "", 1),
                "the item soak names no variant",
            ),
            (
                good.replace("win-x64-avx2", "Windows"),
                "the item soak names a variant that is none ('Windows')",
            ),
            (
                good.replace(
                    "\"item\": \"perf-report\",",
                    "\"item\": \"perf-report\",\n      \"variant\": \"win-x64-avx2\",",
                ),
                "the item perf-report is the release's and names a variant",
            ),
            (
                good.replace("\"items\": [", "\"items\": [\n    \"soak\","),
                "an item is not a JSON object",
            ),
        ] {
            assert_ne!(changed, good, "{says}");
            f.repo_file(RECORD, &changed);
            let found = fu::release_problems(&f.repo, FIRST);
            assert_eq!(found.len(), 1, "{says}: {found:?}");
            assert!(
                found[0].starts_with("Thoron 0.1.10: docs/perf/follow-up/0.1.10.json is not ")
                    && found[0].contains(says),
                "{says} in {found:?}"
            );
            // the same file stops the next release
            assert_eq!(fu::gate_problems(&f.repo, &f.tags.borrow(), Some(SECOND)), found);
        }
        // a record with no item at all, and one that is not text
        f.repo_file(
            RECORD,
            &format!("{{\"schema\": 1, \"thoron_version\": \"{FIRST}\", \"build\": \"{BUILD}\", \"items\": []}}"),
        );
        assert!(fu::release_problems(&f.repo, FIRST)[0].contains("it names no variant"));
        put(&record_file(&f, FIRST), bytes);
        assert!(fu::release_problems(&f.repo, FIRST)[0].contains("0.1.10.json is not UTF-8 text"));
        // through prepare: the next release stops on it, and goes on once the record is put right
        f.repo_file(RECORD, "{}");
        f.refused(
            "follow-up: Thoron 0.1.10: docs/perf/follow-up/0.1.10.json is not a follow-up record: its schema is not 1",
            &[],
        );
        f.repo_file(RECORD, &good);
        f.passes(&[]);
    }

    #[test]
    fn test_what_is_written_reads_back_and_a_record_that_would_not_is_not_written() {
        let f = fixture();
        let mut record = Record::new(FIRST, BUILD);
        record.take(&f.repo, SSE4, &|_| None).unwrap();
        record.take(&f.repo, VARIANT, &|_| None).unwrap();
        let path = fu::write(&f.repo, &record).unwrap();
        assert_eq!(path, record_file(&f, FIRST));
        assert_eq!(fu::read(&f.repo, FIRST).unwrap(), Some(record.clone()));
        assert!(!read(&path).contains('\r'));
        // no summary of several lines, no item of a kind the release does not owe, no half of a variant
        let before = read(&path);
        let mut bad = record.clone();
        bad.set(
            fu::kind("soak").unwrap(),
            Some(VARIANT),
            State::Passed {
                summary: "8.00 h\nand more".into(),
                sha256: "a".repeat(64),
            },
        );
        // no pass without the hash of its evidence, and no file as the evidence of two items
        let mut unhashed = record.clone();
        unhashed.set(
            fu::kind("soak").unwrap(),
            Some(VARIANT),
            State::Passed {
                summary: "8.00 h".into(),
                sha256: String::new(),
            },
        );
        let mut twice = record.clone();
        twice.set(fu::kind("soak").unwrap(), Some(VARIANT), passed_with('a'));
        twice.set(fu::kind("soak").unwrap(), Some(SSE4), passed_with('a'));
        let mut half = Record::new(FIRST, BUILD);
        half.set(fu::kind("soak").unwrap(), Some(VARIANT), State::Owed);
        // nor a record of a version that is none, which would name a file outside the folder
        let mut elsewhere = record.clone();
        elsewhere.thoron = "../0.1.10".into();
        let mut line_end = record.clone();
        line_end.thoron = "0.1.10\n".into();
        for refused in [
            bad,
            unhashed,
            twice,
            half,
            elsewhere,
            line_end,
            Record::new(FIRST, BUILD),
            Record::new("0.1.9", BUILD),
        ] {
            let error = fu::write(&f.repo, &refused).unwrap_err();
            assert!(
                error.to_string().contains("would not read back as it is written"),
                "{error}"
            );
        }
        assert_eq!(read(&path), before);
        assert!(!record_file(&f, "0.1.9").exists());
        assert_eq!(names(&f.repo.join("docs/perf")), ["baseline.json", "follow-up"]);
        assert_eq!(names(&f.repo.join("docs/perf/follow-up")), ["0.1.10.json"]);
        // a write is whole or not at all: it goes beside the record first, and what a write that was cut short
        // left there is no record to anything that reads the folder, and is gone after the next write
        let beside = f.repo.join("docs/perf/follow-up/0.1.10.json.tmp");
        fs::write(&beside, "{\"schema\": 1, \"thoron_ver").unwrap();
        assert_eq!(fu::read(&f.repo, FIRST).unwrap(), Some(record.clone()));
        assert_eq!(
            fu::gate_problems(&f.repo, &[], Some(SECOND)).len(),
            6,
            "five owed items and the line on the tag, none on the .tmp"
        );
        fu::write(&f.repo, &record).unwrap();
        assert_eq!(names(&f.repo.join("docs/perf/follow-up")), ["0.1.10.json"]);
        assert_eq!(read(&path), before);
        for none in ["../0.1.10", "0.1.10\n", "0.1.010", "v0.1.10", ""] {
            assert!(fu::read(&f.repo, none)
                .unwrap_err()
                .contains("is named for no Thoron version"));
            assert!(!fu::is_plain_version(none), "{none:?}");
        }
    }
}

/// `publish`: a release is not published without the record of what it owes afterwards.
mod publish_tests {
    use super::*;

    fn folder(f: &ReleaseFixture) {
        let mut args = f.with_manifest(&[]);
        args.extend(argv!["--soak", evidence(f, "soak-1h.txt", &soak("1.00"))]);
        let (code, out, err) = f.prepare_with(
            &args,
            Prep {
                without: vec!["--bench", "--soak"],
                ..Prep::default()
            },
            |_| {},
        );
        assert_eq!(code, 0, "{out}{err}");
        f.minisign_stand_in(None);
    }

    fn publish(f: &ReleaseFixture) -> (i32, String, String, usize) {
        let calls = RefCell::new(Vec::new());
        let (code, out, err) = f.publish_with(None, FIRST, None, now(), &calls);
        let asked = calls.borrow().len();
        (code, out, err, asked)
    }

    #[test]
    fn test_a_release_that_owes_its_long_measurements_is_published() {
        let f = fixture();
        folder(&f);
        assert_eq!(record_text(&f), owed(&f));
        let (code, out, err, asked) = publish(&f);
        assert_eq!((code, asked), (0, 1), "{out}{err}");
        assert!(out.contains("draft release v0.1.10 created"), "{out}");
    }

    #[test]
    fn test_a_folder_whose_release_has_no_record_of_it_is_not_published() {
        let f = fixture();
        folder(&f);
        let text = record_text(&f);
        for (changed, says) in [
            (
                None,
                "follow-up: no docs/perf/follow-up/0.1.10.json in the repository: prepare writes it, and a release is \
                 not published without the record of what it owes afterwards",
            ),
            (
                Some(text.replace(BUILD, "158.0.8127.2900")),
                "follow-up: docs/perf/follow-up/0.1.10.json is the record of build 158.0.8127.2900, and the folder \
                 holds build 158.0.8127.3000",
            ),
            (
                Some(text.replace(VARIANT, SSE4)),
                "follow-up: docs/perf/follow-up/0.1.10.json does not name win-x64-avx2, which the folder holds",
            ),
            (
                Some(text.replace("\"schema\": 1", "\"schema\": 0")),
                "follow-up: docs/perf/follow-up/0.1.10.json is not a follow-up record: its schema is not 1",
            ),
        ] {
            match &changed {
                Some(changed) => {
                    f.repo_file(RECORD, changed);
                }
                None => fs::remove_file(record_file(&f, FIRST)).unwrap(),
            }
            let (code, out, err, asked) = publish(&f);
            assert_eq!((code, asked), (1, 0), "{out}{err}");
            assert!(err.contains(&format!("release: {says}")), "{says} in {err}");
            assert!(out.contains("nothing was published"), "{out}");
        }
        assert_eq!(fu::publish_problems(&f.repo, &f.dist, "0.1.9"), Vec::<String>::new());
        // a build record whose name does not say its build and variant is not passed over, and a folder with
        // none has nothing to hold the record against
        f.repo_file(RECORD, &text);
        let stray = f.dist.join("BUILDINFO-notes.json");
        fs::write(&stray, "{}").unwrap();
        assert_eq!(
            fu::publish_problems(&f.repo, &f.dist, FIRST),
            [
                "BUILDINFO-notes.json is not named as a build record is (BUILDINFO-<build>-<variant>.json), so \
                 docs/perf/follow-up/0.1.10.json cannot be held against it"
            ]
        );
        fs::remove_file(&stray).unwrap();
        let empty = Temp::new("follow-up-empty");
        assert_eq!(
            fu::publish_problems(&f.repo, empty.path(), FIRST),
            ["the folder holds no build record (BUILDINFO-*.json) to hold docs/perf/follow-up/0.1.10.json against"]
        );
        // what is no version is never read as a release that owes nothing
        f.repo_file(RECORD, &text);
        assert_eq!(fu::publish_problems(&f.repo, &f.dist, FIRST), Vec::<String>::new());
        for none in ["v0.1.10", BUILD, "0.1.010", "0.1.10\n", "0.1", ""] {
            let found = fu::publish_problems(&f.repo, &f.dist, none);
            assert_eq!(found.len(), 1, "{none:?}: {found:?}");
            assert!(
                found[0].contains("is not a Thoron version of three plain numbers"),
                "{found:?}"
            );
            // nor by the gate of the next release
            assert_eq!(fu::release_problems(&f.repo, none).len(), 1, "{none:?}");
        }
        assert_eq!(fu::release_problems(&f.repo, "0.1.9"), Vec::<String>::new());
    }
}

/// ROADMAP Q.16: the record names the build's binary of each variant, and a soak or a benchmark of that variant is
/// taken only when it names the same.
mod binary_tests {
    use super::*;

    const OTHER: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const LINUX: &str = "linux-x64-avx2";

    #[test]
    fn test_prepare_names_the_binary_of_each_variant() {
        let f = fixture();
        prepared(&f, short());
        f.record(vec![("variant", str_value(SSE4)), ("source_tag", str_value("v0.1.10"))]);
        prepared(
            &f,
            Prep {
                dist: Some(f.dist.with_file_name("dist-sse4")),
                variant: Some(SSE4.into()),
                ..short()
            },
        );
        let record = record_of(&f);
        assert_eq!(
            record
                .binaries
                .iter()
                .map(|(v, h)| (v.as_str(), h.as_str()))
                .collect::<Vec<_>>(),
            [(VARIANT, f.binary().as_str()), (SSE4, f.binary().as_str())]
        );
        // it reads back as it is written
        assert_eq!(fu::parse(&record.to_json(), FIRST), Ok(record));
    }

    #[test]
    fn test_record_refuses_a_soak_or_a_benchmark_of_another_binary_or_of_none() {
        let f = owing();
        for (name, kind, text) in [
            ("soak", "--soak", SOAK_REPORT.to_string()),
            ("bench", "--bench", BENCH.to_string()),
        ] {
            let what = if name == "soak" {
                "the 8 h soak"
            } else {
                "the benchmark"
            };
            let other = unstamped(&f, &format!("{name}-other.txt"), &stamped(&text, OTHER));
            not_recorded(
                &f,
                &argv!["--variant", VARIANT, kind, other],
                &format!(
                    "{what} of win-x64-avx2: {kind} {name}-other.txt was taken on another build (its binary_sha256 is \
                     not this build's): run it again on this build"
                ),
            );
            let none = unstamped(&f, &format!("{name}-none.txt"), &text);
            not_recorded(
                &f,
                &argv!["--variant", VARIANT, kind, none],
                &format!("{what} of win-x64-avx2: {kind} {name}-none.txt names no binary_sha256"),
            );
        }
        // the build's own is recorded
        let out = recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", evidence(&f, "soak.txt", SOAK_REPORT)],
        );
        assert!(!out.contains("note:"), "{out}");
        assert!(out.contains("the 8 h soak of win-x64-avx2 passed"), "{out}");
    }

    #[test]
    fn test_a_benchmark_made_on_linux_is_the_build_s_by_its_binary() {
        let f = owing();
        // the record as `prepare --platform linux` writes it, and the baseline of the Linux builds
        f.repo_file(RECORD, &owed(&f).replace(VARIANT, LINUX));
        f.repo_file("docs/perf/baseline-linux.json", BENCH);
        // it names no build: the browser of a Linux build holds no file version
        let unnamed = BENCH.replace(&format!("\"version\": \"{BUILD}\", "), "");
        assert_ne!(unnamed, BENCH);
        let out = recorded(
            &f,
            &argv![
                "--variant",
                LINUX,
                "--bench",
                evidence(&f, "linux-bench.json", &unnamed)
            ],
        );
        assert!(out.contains("the benchmark of linux-x64-avx2 passed"), "{out}");
    }

    #[test]
    fn test_a_linux_variant_s_benchmark_is_compared_with_the_linux_baseline() {
        let f = owing();
        // the record as `prepare --platform linux` writes it: the same build, for a Linux variant
        f.repo_file(RECORD, &owed(&f).replace(VARIANT, LINUX));
        let bench = evidence(&f, "linux-bench.json", BENCH);
        // no Linux build was measured yet: the baseline of the Windows builds is not what it is compared with
        not_recorded(
            &f,
            &argv!["--variant", LINUX, "--bench", bench.clone()],
            "the benchmark of linux-x64-avx2: docs/perf/baseline-linux.json is not there: no Linux build has a \
             baseline yet.",
        );
        // the first Linux build's benchmark is kept as the baseline, and is compared with it like the ones after
        f.repo_file("docs/perf/baseline-linux.json", BENCH);
        let out = recorded(&f, &argv!["--variant", LINUX, "--bench", bench]);
        assert!(out.contains("the benchmark of linux-x64-avx2 passed"), "{out}");
        assert!(
            record_text(&f).contains(
                "no regression against docs/perf/baseline-linux.json that docs/perf/EXPLAINED.md does not explain"
            ),
            "{}",
            record_text(&f)
        );
        // a slower one is held under the Linux name of the measure
        let g = owing();
        g.repo_file(RECORD, &owed(&g).replace(VARIANT, LINUX));
        g.repo_file("docs/perf/baseline-linux.json", BENCH);
        not_recorded(
            &g,
            &argv![
                "--variant",
                LINUX,
                "--bench",
                evidence(&g, "slower.json", &slower_bench())
            ],
            "the benchmark of linux-x64-avx2: linux_startup_ms rose 20.0 %",
        );
    }

    #[test]
    fn test_a_record_made_before_q16_is_recorded_into_without_the_check_and_says_so() {
        let f = owing();
        // the record as a release before Q.16 wrote it: no binaries
        f.repo_file(RECORD, OWED);
        let out = recorded(
            &f,
            &argv![
                "--variant",
                VARIANT,
                "--soak",
                unstamped(&f, "soak-old.txt", SOAK_REPORT)
            ],
        );
        assert!(
            out.starts_with(
                "follow-up: note: docs/perf/follow-up/0.1.10.json holds no binary_sha256 of win-x64-avx2 (it was made \
                 before ROADMAP Q.16), so the evidence is not held against the build's binary\n"
            ),
            "{out}"
        );
        assert!(out.contains("the 8 h soak of win-x64-avx2 passed"), "{out}");
        // and it is written as it was, with no binaries
        assert!(!record_text(&f).contains("binaries"), "{}", record_text(&f));
    }

    #[test]
    fn test_the_records_in_the_repository_read_as_they_are() {
        // every record the repository holds reads, and is written back the same: the ones made before Q.16 have no
        // binaries, and are written without them
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/perf/follow-up");
        let mut read = 0;
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(thoron) = name.strip_suffix(".json") else {
                continue;
            };
            let text = fs::read_to_string(entry.path()).unwrap().replace("\r\n", "\n");
            let record = fu::parse(&text, thoron).unwrap();
            assert_eq!(record.to_json(), text, "{name}");
            read += 1;
        }
        assert!(read > 0, "no record in docs/perf/follow-up");
    }

    #[test]
    fn test_binaries_that_are_not_in_order_are_said() {
        let with = |binaries: &str| {
            OWED.replace(
                "  \"items\": [\n",
                &format!("  \"binaries\": {binaries},\n  \"items\": [\n"),
            )
        };
        let good = with(&format!("{{\"{VARIANT}\": \"{OTHER}\"}}"));
        assert_eq!(
            fu::parse(&good, FIRST)
                .unwrap()
                .binaries
                .get(VARIANT)
                .map(String::as_str),
            Some(OTHER)
        );
        for (binaries, says) in [
            (
                "{}".to_string(),
                "its binaries are not an object of variants and their SHA-256",
            ),
            (
                "[]".to_string(),
                "its binaries are not an object of variants and their SHA-256",
            ),
            (
                format!("{{\"{VARIANT}\": \"{}\"}}", OTHER.to_uppercase()),
                "its binaries name a variant or a SHA-256 that is none ('win-x64-avx2')",
            ),
            (
                format!("{{\"no variant\": \"{OTHER}\"}}"),
                "its binaries name a variant or a SHA-256 that is none ('no variant')",
            ),
            (
                format!("{{\"{SSE4}\": \"{OTHER}\"}}"),
                "its binaries name a variant it has no item of (win-x64-sse4)",
            ),
        ] {
            assert_eq!(
                fu::parse(&with(&binaries), FIRST),
                Err(format!("is not a follow-up record: {says}")),
                "{binaries}"
            );
        }
    }

    #[test]
    fn test_binaries_name_every_variant_or_none() {
        // a record of two variants whose binaries leave one out: that one's evidence would go in unchecked
        let items: String = ["soak", "bench"]
            .iter()
            .map(|kind| format!("    {{\n      \"item\": \"{kind}\",\n      \"variant\": \"{SSE4}\",\n      \"state\": \"owed\"\n    }},\n"))
            .collect();
        let two = OWED.replace("  \"items\": [\n", &format!("  \"items\": [\n{items}"));
        assert!(fu::parse(&two, FIRST).is_ok());
        let with = |binaries: &str| {
            two.replace(
                "  \"items\": [\n",
                &format!("  \"binaries\": {binaries},\n  \"items\": [\n"),
            )
        };
        assert_eq!(
            fu::parse(&with(&format!("{{\"{VARIANT}\": \"{OTHER}\"}}")), FIRST),
            Err("is not a follow-up record: its binaries name no SHA-256 of win-x64-sse4".into())
        );
        let both = with(&format!("{{\"{VARIANT}\": \"{OTHER}\", \"{SSE4}\": \"{OTHER}\"}}"));
        assert_eq!(fu::parse(&both, FIRST).unwrap().binaries.len(), 2);
    }

    #[test]
    fn test_results_a_record_made_before_q16_holds_are_not_carried_over() {
        let f = owing();
        recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", evidence(&f, "soak-8h.txt", SOAK_REPORT)],
        );
        // the record as a release before Q.16 would hold it: a result, and no binary to say whose it is
        let mut record = record_of(&f);
        record.binaries.clear();
        f.repo_file(RECORD, &record.to_json());
        refused(
            &f,
            short(),
            "follow-up: docs/perf/follow-up/0.1.10.json holds results of win-x64-avx2 of build 158.0.8127.3000 and \
             names no binary_sha256 of it (it was made before ROADMAP Q.16), so they cannot be shown to be of this \
             build's binary",
        );
        // with only owed items it takes the build's binary
        let g = owing();
        let mut record = record_of(&g);
        record.binaries.clear();
        g.repo_file(RECORD, &record.to_json());
        prepared(&g, short());
        assert_eq!(record_of(&g).binaries.get(VARIANT), Some(&g.binary()));
        // one that holds another variant too stays without binaries: a record names every variant's or none
        let h = owing();
        let items: String = ["soak", "bench"]
            .iter()
            .map(|kind| {
                format!(
                    "    {{\n      \"item\": \"{kind}\",\n      \"variant\": \"{SSE4}\",\n      \"state\": \
                     \"owed\"\n    }},\n"
                )
            })
            .collect();
        h.repo_file(
            RECORD,
            &OWED.replace("  \"items\": [\n", &format!("  \"items\": [\n{items}")),
        );
        prepared(&h, short());
        let record = record_of(&h);
        assert_eq!(record.variants(), [VARIANT, SSE4]);
        assert!(record.binaries.is_empty(), "{:?}", record.binaries);
    }

    #[test]
    fn test_results_of_another_binary_of_the_same_build_are_not_carried_over() {
        let f = owing();
        recorded(
            &f,
            &argv!["--variant", VARIANT, "--soak", evidence(&f, "soak-8h.txt", SOAK_REPORT)],
        );
        // the build is made again under its number before it is published: another binary
        let built = f.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll");
        let mut data = fs::read(&built).unwrap();
        data.extend(b"made again");
        fs::write(&built, data).unwrap();
        refused(
            &f,
            short(),
            "follow-up: docs/perf/follow-up/0.1.10.json holds results of win-x64-avx2 for another binary of build \
             158.0.8127.3000 (its binary_sha256 is not this build's)",
        );
        // while it held nothing but owed items, the record takes the new binary
        let g = owing();
        let built = g.out.join(rel::CHROME_BIN).join(BUILD).join("chrome.dll");
        let before = g.binary();
        let mut data = fs::read(&built).unwrap();
        data.extend(b"made again");
        fs::write(&built, data).unwrap();
        prepared(&g, short());
        assert_ne!(g.binary(), before);
        assert_eq!(record_of(&g).binaries.get(VARIANT), Some(&g.binary()));
    }
}
