// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa fuzz-run`: the weekly fuzzing run of Thoron's own parsers (ROADMAP S.22); see [`DOC`].

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The command's help.
pub const DOC: &str = r#"The weekly fuzzing run of Thoron's own parsers (ROADMAP S.22).

Each fuzzer of a fuzzing build (args.gn: is_asan = true, use_libfuzzer = true; docs/security/FUZZING.md) runs
for --seconds (default 3600, an hour) on a corpus of its own in --work, which grows from one week to the next.
AddressSanitizer stops a fuzzer at the first memory error and libFuzzer writes the input that caused it
(crash-*, leak-*, timeout-* or oom-*) into --work\findings\<fuzzer>; each such file becomes a test once the bug
is fixed. The report (--md, and --json) gives per fuzzer the inputs run, the code reached (cov) and the corpus
size, and lists every finding. A fuzzer's dictionary (<build>\<fuzzer>.dict) is passed to it, and its seed
corpus (<build>\<fuzzer>_seed_corpus.zip) is unpacked to --work\seeds\<fuzzer> and given as a second corpus that is
only read, as the build declares them. A
fuzzer still running 5 minutes after its time is stopped and reported as hung. Leaks are found only where
LeakSanitizer exists (Linux); on Windows the report says they were not checked.

    thoron-qa fuzz-run --build <out dir of the fuzzing build> --work C:\thoron-build\fuzz
        [--fuzzer thoron_update_manifest_fuzzer ...] [--seconds 3600] --md <report.md> [--json <report.json>]

Exit status 0 when every fuzzer ran for the requested duration and reported at least one input without a
finding, 1 for any finding, 2 for an incomplete run or a report that could not be written."#;

/// Thoron's own fuzzers, as the build names them (`fuzzer_test` in the components' BUILD.gn).
pub const FUZZERS: [&str; 9] = [
    "thoron_update_manifest_fuzzer",
    "thoron_update_key_statement_fuzzer",
    "thoron_update_delta_list_fuzzer",
    "thoron_adblock_engine_fuzzer",
    "thoron_portable_key_file_fuzzer",
    "thoron_portable_key_keyring_blob_fuzzer",
    "thoron_portable_key_prelock_fuzzer",
    "thoron_open_tabs_fuzzer",
    "thoron_update_release_record_fuzzer",
];

/// AddressSanitizer's options for a run, unless ASAN_OPTIONS is set already: a finding stops the fuzzer at once,
/// and an abort counts as one, so its report is written to the log.
pub const ASAN_OPTIONS: &str = "halt_on_error=1:handle_abort=1";

/// How long after its time a fuzzer may still take to end (its last report, the symbolizer) before it is stopped.
pub const GRACE: Duration = Duration::from_secs(300);

/// The most a seed corpus may unpack to: entries, and bytes of one entry.
const SEED_ENTRIES: usize = 10_000;
const SEED_BYTES: usize = 1 << 20;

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
            // A status line ("#1234\tNEW    cov: 50 ..."), never a frame of a sanitizer's stack ("#3 0x7ff... in f").
            if !rest.contains("cov:") && !is_event(rest) {
                continue;
            }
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

fn is_event(rest: &str) -> bool {
    const EVENTS: [&str; 6] = ["INITED", "NEW", "REDUCE", "pulse", "DONE", "RELOAD"];
    rest.split_whitespace().nth(1).is_some_and(|w| EVENTS.contains(&w))
}

/// The inputs libFuzzer says it wrote ("Test unit written to <path>"), by file name, sorted and once each; a
/// finding counts even when an earlier week left a file of the same name (the same input failing again).
pub fn written_units(log: &str) -> Vec<String> {
    let mut out: Vec<String> = log
        .lines()
        .filter_map(|l| l.split_once("Test unit written to ").map(|(_, p)| p.trim()))
        .filter_map(|p| p.rsplit(['/', '\\']).next())
        .filter(|n| FINDING_PREFIXES.iter().any(|f| n.starts_with(f)))
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out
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

/// libFuzzer's arguments for one run; `dict` is the fuzzer's dictionary, when the build has one.
pub fn arguments(
    corpus: &Path,
    seeds: Option<&Path>,
    findings: &Path,
    seconds: u64,
    dict: Option<&Path>,
) -> Vec<String> {
    let mut prefix = findings.to_string_lossy().into_owned();
    prefix.push(std::path::MAIN_SEPARATOR);
    // libFuzzer writes new inputs only into the first corpus folder; the seeds stay as unpacked.
    let mut args = vec![corpus.to_string_lossy().into_owned()];
    if let Some(seeds) = seeds {
        args.push(seeds.to_string_lossy().into_owned());
    }
    args.extend([
        format!("-max_total_time={seconds}"),
        format!("-artifact_prefix={prefix}"),
        "-print_final_stats=1".into(),
        "-timeout=25".into(),
        "-rss_limit_mb=2560".into(),
    ]);
    if let Some(dict) = dict {
        args.push(format!("-dict={}", dict.to_string_lossy()));
    }
    args
}

/// Unpacks the seed corpus `zip` into the folder `corpus`: each entry under its own file name only (no
/// folders, so nothing lands outside `corpus`), at most SEED_ENTRIES, each of at most SEED_BYTES (a larger one is skipped), each name once. The number written.
pub fn unpack_seeds(zip: &Path, corpus: &Path) -> Result<usize, String> {
    use thoron_common::zip::Reader;
    let file = fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let mut reader = Reader::new(file).map_err(|e| format!("{}: {e:?}", zip.display()))?;
    let infos: Vec<_> = reader.infos.iter().filter(|i| !i.is_dir()).cloned().collect();
    let mut written = 0;
    let mut seen = std::collections::HashSet::new();
    for info in infos.iter().take(SEED_ENTRIES) {
        let Some(name) = info.filename.rsplit(['/', '\\']).next().filter(|n| is_plain_name(n)) else {
            continue;
        };
        // A seed too large is skipped whole, never cut (a cut one is another input); a name met again is kept once.
        if info.file_size > SEED_BYTES as u64 || !seen.insert(name.to_string()) {
            continue;
        }
        let data = reader
            .read(info, None)
            .map_err(|e| format!("{}: {}: {e:?}", zip.display(), info.filename))?;
        fs::write(corpus.join(name), data).map_err(|e| format!("{}: {e}", corpus.display()))?;
        written += 1;
    }
    Ok(written)
}

/// A name that stays inside the folder it is joined to: one plain part, no drive ("C:x") and no "." or "..".
fn is_plain_name(name: &str) -> bool {
    let mut parts = Path::new(name).components();
    matches!(parts.next(), Some(std::path::Component::Normal(_))) && parts.next().is_none() && !name.contains(':')
}

/// Runs `command` with its output in `log`, for at most `limit`; false when it had to be stopped.
fn run_bounded(command: &mut Command, log: &Path, limit: Duration) -> std::io::Result<(bool, Option<i32>)> {
    let out = fs::File::create(log)?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .spawn()?;
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok((true, status.code()));
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let status = child.wait()?;
            return Ok((false, status.code()));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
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
    let seed_zip = o.build.join(format!("{name}_seed_corpus.zip"));
    let seeds = o.work.join("seeds").join(name);
    if seed_zip.is_file() {
        // Unpacked afresh each run, so the seeds are always those of the build being run.
        let _ = fs::remove_dir_all(&seeds);
        if let Err(e) = fs::create_dir_all(&seeds)
            .map_err(|e| format!("{}: {e}", seeds.display()))
            .and_then(|()| unpack_seeds(&seed_zip, &seeds))
        {
            outcome.problem = Some(format!("its seed corpus: {e}"));
            return outcome;
        }
    }
    let dict = o.build.join(format!("{name}.dict"));
    let log_path = logs.join(format!("{name}.log"));
    let started = Instant::now();
    let mut command = Command::new(&exe);
    if std::env::var_os("ASAN_OPTIONS").is_none() {
        command.env("ASAN_OPTIONS", ASAN_OPTIONS);
    }
    command.args(arguments(
        &corpus,
        seed_zip.is_file().then_some(seeds.as_path()),
        &findings,
        o.seconds,
        dict.is_file().then_some(dict.as_path()),
    ));
    let limit = Duration::from_secs(o.seconds) + GRACE;
    let result = run_bounded(&mut command, &log_path, limit);
    outcome.seconds = started.elapsed().as_secs_f64();
    let (ended, exit) = match result {
        Ok(r) => r,
        Err(e) => {
            outcome.problem = Some(format!("{} could not run: {e}", exe.display()));
            return outcome;
        }
    };
    let log = fs::read(&log_path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    outcome.ran = true;
    outcome.exit = exit;
    (outcome.execs, outcome.coverage) = parse_stats(&log);
    outcome.corpus = file_names(&corpus).len();
    let mut found = written_units(&log);
    for f in findings_in(file_names(&findings)) {
        if !before.contains(&f) && !found.contains(&f) {
            found.push(f);
        }
    }
    found.sort();
    outcome.findings = found;
    if !ended {
        outcome.problem = Some(format!(
            "it hung: still running {} s after its time, stopped (see logs\\{name}.log)",
            GRACE.as_secs()
        ));
    } else if outcome.findings.is_empty() && outcome.exit != Some(0) {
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

/// A finding can stop a run before the final counts. Otherwise a successful exit alone proves too little.
fn incomplete_reason(o: &Outcome, seconds: u64) -> Option<&str> {
    if o.problem.is_some() || !o.findings.is_empty() {
        return o.problem.as_deref();
    }
    if !o.ran {
        Some("the fuzzer did not run")
    } else if o.exit != Some(0) {
        Some("the fuzzer did not exit successfully")
    } else if !o.seconds.is_finite() || o.seconds <= 0.0 {
        Some("missing or invalid elapsed time")
    } else if o.seconds < seconds as f64 {
        Some("stopped before the requested duration")
    } else if o.execs.unwrap_or(0) == 0 {
        Some("no executed inputs reported")
    } else {
        None
    }
}

/// The Markdown report.
pub fn report(outcomes: &[Outcome], seconds: u64, date: &str) -> String {
    let mut s = format!(
        "# Fuzzing run {date}\n\nThoron's own parsers under libFuzzer with AddressSanitizer, {seconds} s each \
         (ROADMAP S.22, `docs/security/FUZZING.md`).\n\n| Fuzzer | Ran (s) | Inputs run | Code reached (cov) | \
         Corpus | Findings |\n|---|---|---|---|---|---|\n"
    );
    for o in outcomes {
        let found = match incomplete_reason(o, seconds) {
            Some(p) if o.findings.is_empty() => format!("did not finish: {p}"),
            Some(p) => format!("{} (did not finish: {p})", o.findings.len()),
            None => o.findings.len().to_string(),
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
    if outcomes.is_empty() {
        s.push_str("\nIncomplete: no fuzzer results.\n");
    } else if status(outcomes, seconds) == 0 {
        s.push_str(if cfg!(windows) {
            "\nNo finding: every fuzzer ran its time without a memory error, a hang or running out of memory. \
             Leaks are not checked on Windows (it has no LeakSanitizer).\n"
        } else {
            "\nNo finding: every fuzzer ran its time without a memory error, a leak, a hang or running out of memory.\n"
        });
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
            let elapsed = (o.seconds * 10.0).round() / 10.0;
            json!({
                "fuzzer": o.name.as_str(),
                "ran": o.ran,
                "seconds": if elapsed.is_finite() { json!(elapsed) } else { Value::Null },
                "inputs_run": o.execs.map_or(Value::Null, |n| json!(n)),
                "coverage": o.coverage.map_or(Value::Null, |n| json!(n)),
                "corpus": o.corpus,
                "findings": o.findings.iter().map(|f| json!(f.as_str())).collect::<Vec<Value>>(),
                "problem": incomplete_reason(o, seconds).map_or(Value::Null, |p| json!(p)),
            })
        })
        .collect();
    let mut summary = json!({"date": date, "seconds_each": seconds, "fuzzers": list});
    if outcomes.is_empty() {
        summary["problem"] = json!("no fuzzer results");
    }
    dumps(&summary, Style::default().indent(2)) + "\n"
}

/// The exit status of a run: 0 complete without findings, 1 a finding, 2 incomplete.
pub fn status(outcomes: &[Outcome], seconds: u64) -> u8 {
    if outcomes.iter().any(|o| !o.findings.is_empty()) {
        1
    } else if outcomes.is_empty() || outcomes.iter().any(|o| incomplete_reason(o, seconds).is_some()) {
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
            incomplete_reason(&outcome, o.seconds)
                .map(|p| format!("; {p}"))
                .unwrap_or_default()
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
    let code = status(&outcomes, o.seconds);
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
