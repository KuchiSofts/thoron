// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa fuzz-run`: the weekly fuzzing run of Thoron's own parsers (ROADMAP S.22); see [`DOC`].

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// The command's help.
pub const DOC: &str = r#"The weekly fuzzing run of Thoron's own parsers (ROADMAP S.22).

Each fuzzer of a fuzzing build (args.gn: is_asan = true, use_libfuzzer = true; docs/security/FUZZING.md) runs
for --seconds (default 3600, an hour) on a corpus of its own in --work, which grows from one week to the next.
AddressSanitizer stops a fuzzer at the first memory error and libFuzzer writes the input that caused it
(crash-*, leak-*, timeout-* or oom-*) into --work\findings\<fuzzer>; each such file becomes a test once the bug
is fixed. The report (--md, and --json) gives per fuzzer the inputs run, the code reached (cov) and the corpus
size, and lists every finding.

    thoron-qa fuzz-run --build <out dir of the fuzzing build> --work C:\thoron-build\fuzz
        [--fuzzer thoron_update_manifest_fuzzer ...] [--seconds 3600] --md <report.md> [--json <report.json>]

Exit status 0 when every fuzzer ran its time without a finding, 1 when one found something, 2 when a fuzzer is
missing from the build or could not run."#;

/// Thoron's own fuzzers, as the build names them (`fuzzer_test` in the components' BUILD.gn).
pub const FUZZERS: [&str; 8] = [
    "thoron_update_manifest_fuzzer",
    "thoron_update_key_statement_fuzzer",
    "thoron_update_delta_list_fuzzer",
    "thoron_adblock_engine_fuzzer",
    "thoron_portable_key_file_fuzzer",
    "thoron_portable_key_keyring_blob_fuzzer",
    "thoron_portable_key_prelock_fuzzer",
    "thoron_open_tabs_fuzzer",
];

/// AddressSanitizer's options for a run, unless ASAN_OPTIONS is set already: a finding stops the fuzzer at once,
/// and an abort counts as one, so its report is written to the log.
pub const ASAN_OPTIONS: &str = "halt_on_error=1:handle_abort=1";

/// The kinds of input libFuzzer keeps when a run goes wrong.
pub const FINDING_PREFIXES: [&str; 4] = ["crash-", "leak-", "timeout-", "oom-"];

pub struct Options {
    pub build: PathBuf,
    pub work: PathBuf,
    pub fuzzers: Vec<String>,
    pub seconds: u64,
    pub md: PathBuf,
    pub json: Option<PathBuf>,
}

/// What one fuzzer did.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    pub name: String,
    pub ran: bool,
    pub seconds: f64,
    pub execs: Option<u64>,
    pub coverage: Option<u64>,
    pub corpus: usize,
    pub findings: Vec<String>,
    pub exit: Option<i32>,
    pub problem: Option<String>,
}

/// The inputs run and the code reached, from libFuzzer's output: the `stat::number_of_executed_units` line of
/// -print_final_stats, else the last status line's `#N`; `cov:` of the last status line.
pub fn parse_stats(log: &str) -> (Option<u64>, Option<u64>) {
    let mut execs = None;
    let mut coverage = None;
    let mut final_execs = None;
    for line in log.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("stat::number_of_executed_units:") {
            final_execs = rest.trim().parse().ok();
        } else if let Some(rest) = line.strip_prefix('#') {
            let mut words = rest.split_whitespace();
            if let Some(n) = words.next().and_then(|n| n.parse().ok()) {
                execs = Some(n);
            }
            let words: Vec<&str> = rest.split_whitespace().collect();
            if let Some(i) = words.iter().position(|w| *w == "cov:") {
                if let Some(n) = words.get(i + 1).and_then(|n| n.parse().ok()) {
                    coverage = Some(n);
                }
            }
        }
    }
    (final_execs.or(execs), coverage)
}

/// The names of the files in `dir` that are findings, sorted.
pub fn findings_in(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = names
        .into_iter()
        .filter(|n| FINDING_PREFIXES.iter().any(|p| n.starts_with(p)))
        .collect();
    out.sort();
    out
}

fn file_names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// The program of fuzzer `name` in the build folder.
pub fn program(build: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        build.join(format!("{name}.exe"))
    } else {
        build.join(name)
    }
}

/// libFuzzer's arguments for one run.
pub fn arguments(corpus: &Path, findings: &Path, seconds: u64) -> Vec<String> {
    let mut prefix = findings.to_string_lossy().into_owned();
    prefix.push(std::path::MAIN_SEPARATOR);
    vec![
        corpus.to_string_lossy().into_owned(),
        format!("-max_total_time={seconds}"),
        format!("-artifact_prefix={prefix}"),
        "-print_final_stats=1".into(),
        "-timeout=25".into(),
        "-rss_limit_mb=2560".into(),
    ]
}

fn run_one(o: &Options, name: &str) -> Outcome {
    let mut outcome = Outcome {
        name: name.to_string(),
        ..Outcome::default()
    };
    let exe = program(&o.build, name);
    if !exe.is_file() {
        outcome.problem = Some(format!("{} is not in the build", exe.display()));
        return outcome;
    }
    let corpus = o.work.join("corpus").join(name);
    let findings = o.work.join("findings").join(name);
    let logs = o.work.join("logs");
    for dir in [&corpus, &findings, &logs] {
        if let Err(e) = fs::create_dir_all(dir) {
            outcome.problem = Some(format!("{}: {e}", dir.display()));
            return outcome;
        }
    }
    let before: Vec<String> = findings_in(file_names(&findings));
    let started = Instant::now();
    let mut command = Command::new(&exe);
    if std::env::var_os("ASAN_OPTIONS").is_none() {
        command.env("ASAN_OPTIONS", ASAN_OPTIONS);
    }
    let result = command
        .args(arguments(&corpus, &findings, o.seconds))
        .stdin(Stdio::null())
        .output();
    outcome.seconds = started.elapsed().as_secs_f64();
    let output = match result {
        Ok(output) => output,
        Err(e) => {
            outcome.problem = Some(format!("{} could not run: {e}", exe.display()));
            return outcome;
        }
    };
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = fs::write(logs.join(format!("{name}.log")), &log);
    outcome.ran = true;
    outcome.exit = output.status.code();
    (outcome.execs, outcome.coverage) = parse_stats(&log);
    outcome.corpus = file_names(&corpus).len();
    outcome.findings = findings_in(file_names(&findings))
        .into_iter()
        .filter(|f| !before.contains(f))
        .collect();
    if outcome.findings.is_empty() && outcome.exit != Some(0) {
        outcome.problem = Some(format!(
            "it stopped with exit status {:?} and left no input (see logs\\{name}.log)",
            outcome.exit
        ));
    }
    outcome
}

fn shown(n: Option<u64>) -> String {
    n.map_or_else(|| "-".into(), |n| n.to_string())
}

/// The Markdown report.
pub fn report(outcomes: &[Outcome], seconds: u64, date: &str) -> String {
    let mut s = format!(
        "# Fuzzing run {date}\n\nThoron's own parsers under libFuzzer with AddressSanitizer, {seconds} s each \
         (ROADMAP S.22, `docs/security/FUZZING.md`).\n\n| Fuzzer | Ran (s) | Inputs run | Code reached (cov) | \
         Corpus | Findings |\n|---|---|---|---|---|---|\n"
    );
    for o in outcomes {
        let found = if let Some(p) = &o.problem {
            if o.findings.is_empty() {
                format!("did not finish: {p}")
            } else {
                o.findings.len().to_string()
            }
        } else {
            o.findings.len().to_string()
        };
        s.push_str(&format!(
            "| `{}` | {:.0} | {} | {} | {} | {} |\n",
            o.name,
            o.seconds,
            shown(o.execs),
            shown(o.coverage),
            o.corpus,
            found
        ));
    }
    let all: Vec<String> = outcomes
        .iter()
        .flat_map(|o| o.findings.iter().map(move |f| format!("- `{}`: `{f}`", o.name)))
        .collect();
    if all.is_empty() && outcomes.iter().all(|o| o.problem.is_none()) {
        s.push_str("\nNo finding: every fuzzer ran its time without a memory error, a leak, a hang or running out of memory.\n");
    } else if !all.is_empty() {
        s.push_str("\nFindings (each is fixed and becomes a test):\n\n");
        s.push_str(&all.join("\n"));
        s.push('\n');
    }
    s
}

/// The JSON report.
pub fn report_json(outcomes: &[Outcome], seconds: u64, date: &str) -> String {
    use thoron_common::pyjson::{dumps, json, Style, Value};
    let list: Vec<Value> = outcomes
        .iter()
        .map(|o| {
            json!({
                "fuzzer": o.name.as_str(),
                "ran": o.ran,
                "seconds": (o.seconds * 10.0).round() / 10.0,
                "inputs_run": o.execs.map_or(Value::Null, |n| json!(n)),
                "coverage": o.coverage.map_or(Value::Null, |n| json!(n)),
                "corpus": o.corpus,
                "findings": o.findings.iter().map(|f| json!(f.as_str())).collect::<Vec<Value>>(),
                "problem": o.problem.as_deref().map_or(Value::Null, |p| json!(p)),
            })
        })
        .collect();
    dumps(
        &json!({"date": date, "seconds_each": seconds, "fuzzers": list}),
        Style::default().indent(2),
    ) + "\n"
}

/// The exit status of a run: 0 no finding, 1 a finding, 2 a fuzzer missing or broken.
pub fn status(outcomes: &[Outcome]) -> u8 {
    if outcomes.iter().any(|o| !o.findings.is_empty()) {
        1
    } else if outcomes.iter().any(|o| o.problem.is_some()) {
        2
    } else {
        0
    }
}

fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0) as i64;
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm), UTC
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn main(o: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let names: Vec<String> = if o.fuzzers.is_empty() {
        FUZZERS.iter().map(|s| s.to_string()).collect()
    } else {
        o.fuzzers.clone()
    };
    let mut outcomes = Vec::new();
    for name in &names {
        let _ = writeln!(out, "fuzz-run: {name}, {} s", o.seconds);
        let outcome = run_one(o, name);
        let _ = writeln!(
            out,
            "fuzz-run: {name}: {} inputs, cov {}, corpus {}, {} finding(s){}",
            shown(outcome.execs),
            shown(outcome.coverage),
            outcome.corpus,
            outcome.findings.len(),
            outcome.problem.as_deref().map(|p| format!("; {p}")).unwrap_or_default()
        );
        outcomes.push(outcome);
    }
    let date = today();
    if let Err(e) = fs::write(&o.md, report(&outcomes, o.seconds, &date)) {
        let _ = writeln!(err, "fuzz-run: {}: {e}", o.md.display());
        return 2;
    }
    if let Some(json) = &o.json {
        if let Err(e) = fs::write(json, report_json(&outcomes, o.seconds, &date)) {
            let _ = writeln!(err, "fuzz-run: {}: {e}", json.display());
            return 2;
        }
    }
    let code = status(&outcomes);
    let _ = writeln!(
        out,
        "FUZZ-RUN: {}",
        match code {
            0 => "NO FINDING",
            1 => "FINDINGS",
            _ => "INCOMPLETE",
        }
    );
    code
}
