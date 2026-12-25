// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser soak`: the memory-leak soak test (ROADMAP Q.4), hours of opening and closing tabs, and a
//! pass/fail limit on memory growth. What it measures and how a run is judged is in [`DOC`].

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use regex::Regex;
use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Server};
use thoron_qa::process::Process;
use thoron_qa::setting::Setting;
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser soak`.
pub const DOC: &str = r#"Memory-leak soak test (ROADMAP Q.4): hours of opening and closing tabs, and a pass/fail limit on memory growth.

The browser runs headless on a throwaway profile in --work, the sandbox stays on, and every page comes from a
local server on 127.0.0.1 (the resolver is told to find no other host), so nothing leaves the machine and no real
profile is touched. This tool makes three kinds of page: one heavy in DOM nodes, one in images and one in script.
In a loop, --tabs of them are opened, left to finish their work, and closed again.

What is measured: the private memory (commit; on Linux anonymous memory plus swap) of the browser's own process
tree, read from the system for the browser process, the GPU process, the renderers and the utility processes.
Two kinds of sample go to the CSV:

    churn    taken in every round while the tabs are open: the picture of the load, not judged
    settled  taken every --interval with every test tab closed, after a forced garbage collection and a
             memory-pressure notification, once the number of the browser's processes has stood still for
             --settle: the browser is in the same state every time, so these samples can be compared

How a run is judged: only the settled samples of the second half count (the first half is warm-up: caches
fill, code is compiled). A trend line is fitted to them as the median of the slopes between every two samples
(Theil-Sen), which a few outliers do not move. The run fails when all three hold:

    1. the trend is steeper than --threshold, in MB per hour,
    2. the growth along the trend over that half is more than the noise: three times the scatter of the
       settled samples (measured around the line and from the jumps between one sample and the next; the
       larger counts), and never less than 5 MB, and
    3. the final quarter of the run still climbs at more than half the threshold: memory that rose and then
       stays flat (a step up, or growth that stopped) is a cache that filled, not a leak.

It also fails when the browser exits or writes a crash dump, when pages did not finish loading (no churn, no
test), and when there are fewer than 20 settled samples; a run too short to take them is refused before it
starts (an hour takes them with --interval 2m, not with the default). The shorter the run, the less it can see: over minutes
only a gross leak rises above the noise, and the limit in MB per hour is what decides over hours.

    thoron-qa-browser soak --browser <out>\Chrome-bin\thoron.exe --work <scratch dir> [--duration 8h] [--interval 5m]
        [--threshold 10] [--tabs 6] [--settle 10s] [--csv <file>] [--report <file>]
        [--baseline <previous release browser>] [--setting tools/qa/settings/<name>.json]
Exit status 0 only when the run passes. Run nothing heavy beside it. The run is headless, like the other checks:
a leak that needs a visible window is outside it. The report names the build and, on the line "binary_sha256:",
the SHA-256 of the browser binary that ran (chrome.dll of the version folder on Windows, the program itself on
Linux): thoron-release takes it only for the build's own binary (ROADMAP Q.16). On Windows start the copy that
ships, <out>\Chrome-bin\thoron.exe (or the installed Application\thoron.exe): the out dir's thoron.exe runs the
unsigned chrome.dll, which is not the release's.

--baseline <browser> runs the previous release's browser beside --browser at the same time on the same PC, each
on its own throwaway profile and local server (ROADMAP Q.17, for the 1 h gate soak). Both binaries' hashes, both
trends, both solo verdicts and the difference (new minus baseline) go into one report; the baseline's CSV is
written beside --csv with "-baseline" before its extension. The paired run fails when either browser crashes,
exits early, misses its pages or takes fewer than 20 settled samples, or when either holds: (a) the new build
grows faster than the baseline by more than --threshold, beyond three times the combined scatter of both (and at
least 5 MB), and still climbs faster by more than half the threshold in the final quarter; or (b) the new build's
own solo verdict is a leak while the baseline's own solo verdict in the same run is not.

--setting <file> soaks the build with a setting under test of tools/qa/settings (ROADMAP Q.13): its switches and
its preferences, written into the new profile first. The report names it on the line "Setting under test:", and
thoron-release refuses such a report as a release's soak.
"#;

pub const KINDS: [&str; 3] = ["dom", "images", "script"];
pub const TYPES: [&str; 5] = ["browser", "gpu", "renderer", "utility", "other"];
pub const THRESHOLD_MB_PER_HOUR: f64 = 10.0;
/// Growth must be more than this many times the scatter around the trend line.
pub const NOISE_TIMES: f64 = 3.0;
/// And never less than this.
pub const NOISE_FLOOR_MB: f64 = 5.0;
/// Fewer settled samples than this cannot be judged.
pub const MIN_SETTLED: usize = 20;

/// The most settled samples a run of this length can take, in seconds: one before the first round, and one for
/// each `interval` that starts before the run's end (the last of them is taken by the round that crosses the
/// end, or as the closing sample, never both). An hour with one each 5 minutes takes 13, the 8 hours take 97.
pub fn settled_at_most(duration: f64, interval: f64) -> usize {
    ((duration / interval).ceil() as usize).saturating_add(1)
}

/// Why a run of this length cannot be judged whatever happens in it, so that it is refused before it starts
/// and not after it has run: it is too short for [`MIN_SETTLED`] settled samples.
pub fn too_short(duration: f64, interval: f64) -> Option<String> {
    let most = settled_at_most(duration, interval);
    (most < MIN_SETTLED).then(|| {
        format!(
            "--duration and --interval allow {most} settled sample(s) at most, {MIN_SETTLED} are needed: run longer, \
             or with a shorter --interval (a run of 1 h takes them with --interval 2m)"
        )
    })
}
/// At least this share of the opened pages must have finished their work.
pub const LOADED_SHARE: f64 = 0.95;
pub const IMAGE_SIDE: u32 = 400;
pub const LOAD_TIMEOUT_S: f64 = 45.0;

/// The columns of the CSV.
pub fn csv_header() -> Vec<String> {
    let mut out: Vec<String> = ["elapsed_s", "phase", "tabs", "total_mb"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    out.extend(TYPES.iter().map(|t| format!("{t}_mb")));
    out.extend(["processes".to_string(), "renderers".to_string()]);
    out
}

/// `SoakError`: caught wherever the checks catch a RuntimeError, so it is one here.
pub fn soak_error(text: String) -> Error {
    Error::Runtime(text)
}

fn regex(cell: &'static std::sync::OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("the pattern is valid"))
}

// --- the decision: pure functions -------------------------------------------------------------------------------

/// A length of time: '8h', '5m', '90s', or a plain number of seconds. The error is the ValueError's text.
pub fn seconds(text: &str) -> std::result::Result<f64, String> {
    static LENGTH: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let refused = || format!("not a length of time: {}", thoron_common::python::repr(text));
    let lower = text.to_lowercase();
    let m = regex(&LENGTH, r"^\s*(\d+(?:\.\d+)?)\s*([hms]?)\s*$")
        .captures(&lower)
        .ok_or_else(refused)?;
    let number: f64 = m[1].parse().map_err(|_| refused())?;
    if number <= 0.0 {
        return Err(refused());
    }
    let unit = match &m[2] {
        "h" => 3600.0,
        "m" => 60.0,
        _ => 1.0,
    };
    Ok(number * unit)
}

/// Slope of the trend line through (x, y) points: the median of the slopes between every two of them.
pub fn theil_sen(points: &[(f64, f64)]) -> f64 {
    let mut slopes = Vec::new();
    for (i, (x1, y1)) in points.iter().enumerate() {
        for (x2, y2) in &points[i + 1..] {
            if x2 != x1 {
                slopes.push((y2 - y1) / (x2 - x1));
            }
        }
    }
    if slopes.is_empty() {
        0.0
    } else {
        py::median(&slopes)
    }
}

/// How far the points lie from a line of that slope, as a robust standard deviation (1.4826 x MAD).
pub fn scatter(points: &[(f64, f64)], slope: f64) -> f64 {
    let off: Vec<f64> = points.iter().map(|(x, y)| y - slope * x).collect();
    let middle = py::median(&off);
    let deviations: Vec<f64> = off.iter().map(|o| (o - middle).abs()).collect();
    1.4826 * py::median(&deviations)
}

/// The noise of one sample, from the jumps between each sample and the next, which a slow trend does not show
/// in: 1.4826 x MAD of the jumps, over the square root of two.
pub fn jump_scatter(points: &[(f64, f64)]) -> f64 {
    let jumps: Vec<f64> = points.windows(2).map(|w| w[1].1 - w[0].1).collect();
    if jumps.is_empty() {
        return 0.0;
    }
    let middle = py::median(&jumps);
    let deviations: Vec<f64> = jumps.iter().map(|j| (j - middle).abs()).collect();
    1.4826 * py::median(&deviations) / 2f64.powf(0.5)
}

/// What `analyse` found: `leak` is the verdict; `judged` is false when there were too few samples for one (the
/// numbers are then 0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Verdict {
    pub judged: bool,
    pub leak: bool,
    pub samples: usize,
    pub judged_samples: usize,
    pub hours: f64,
    pub slope: f64,
    pub growth: f64,
    pub noise: f64,
    pub floor: f64,
    pub tail_slope: f64,
    pub threshold: f64,
    pub first: f64,
    pub level: f64,
}

/// `max(a, b)`: the first unless the second is larger.
fn max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// Judge settled samples (seconds since the start, MB), in time order.
pub fn analyse(samples: &[(f64, f64)], threshold: f64) -> Verdict {
    if samples.len() < MIN_SETTLED {
        return Verdict {
            samples: samples.len(),
            ..Verdict::default()
        };
    }
    let half = &samples[samples.len() / 2..];
    let quarter = &half[half.len() / 2..];
    let per_second = theil_sen(half);
    let slope = per_second * 3600.0;
    let hours = (half[half.len() - 1].0 - half[0].0) / 3600.0;
    let growth = slope * hours;
    // two estimates of the noise, the larger counts: around the trend line of the judged half (few samples in a
    // short run, so it can come out too small by chance), and from the jumps over the whole run
    let noise = max(scatter(half, per_second), jump_scatter(samples));
    let floor = max(NOISE_TIMES * noise, NOISE_FLOOR_MB);
    let tail = theil_sen(quarter) * 3600.0;
    let levels: Vec<f64> = half.iter().map(|(_, y)| *y).collect();
    Verdict {
        judged: true,
        leak: slope > threshold && growth > floor && tail > threshold / 2.0,
        samples: samples.len(),
        judged_samples: half.len(),
        hours,
        slope,
        growth,
        noise,
        floor,
        tail_slope: tail,
        threshold,
        first: samples[0].1,
        level: py::median(&levels),
    }
}

/// What `analyse_paired` found when the new build ran beside the previous release (ROADMAP Q.17).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairedVerdict {
    pub judged: bool,
    pub leak: bool,
    /// New build grew faster than baseline by more than `threshold`, beyond the combined noise floor, and still
    /// climbed faster in the final quarter.
    pub diff_leak: bool,
    /// New build's own solo verdict is a leak while the baseline's own solo verdict in the same run is not.
    pub solo_only_leak: bool,
    /// Shared judged duration in hours (the shorter of the two halves).
    pub hours: f64,
    /// New build slope minus baseline slope, in MB per hour.
    pub slope_diff: f64,
    /// Extra growth of the new build over the baseline across `hours`, in MB.
    pub growth_diff: f64,
    /// Combined scatter of both builds in quadrature: sqrt(new^2 + baseline^2), in MB.
    pub noise: f64,
    /// Noise floor: max(NOISE_TIMES * noise, NOISE_FLOOR_MB), in MB.
    pub floor: f64,
    /// Smallest slope difference the run can detect above the combined noise floor (`floor / hours`), in MB per hour.
    pub detectable_diff: f64,
    /// New build final-quarter slope minus baseline final-quarter slope, in MB per hour.
    pub tail_diff: f64,
    pub threshold: f64,
}

/// Judge a paired soak run (ROADMAP Q.17): fails when either holds: (a) the new build grows faster than the
/// baseline by more than `candidate.threshold`, beyond the combined noise of both, and still climbs faster in the
/// final quarter; or (b) the new build's own solo verdict is a leak while the baseline's own solo verdict in the
/// same run is not.
pub fn analyse_paired(candidate: &Verdict, baseline: &Verdict) -> PairedVerdict {
    if !candidate.judged || !baseline.judged {
        return PairedVerdict {
            threshold: candidate.threshold,
            ..PairedVerdict::default()
        };
    }
    let slope_diff = candidate.slope - baseline.slope;
    let hours = candidate.hours.min(baseline.hours);
    let growth_diff = slope_diff * hours;
    let noise = candidate.noise.hypot(baseline.noise);
    let floor = max(NOISE_TIMES * noise, NOISE_FLOOR_MB);
    let detectable_diff = if hours > 0.0 { floor / hours } else { 0.0 };
    let tail_diff = candidate.tail_slope - baseline.tail_slope;
    let threshold = candidate.threshold;
    let diff_leak = slope_diff > threshold && growth_diff > floor && tail_diff > threshold / 2.0;
    let solo_only_leak = candidate.leak && !baseline.leak;
    PairedVerdict {
        judged: true,
        leak: diff_leak || solo_only_leak,
        diff_leak,
        solo_only_leak,
        hours,
        slope_diff,
        growth_diff,
        noise,
        floor,
        detectable_diff,
        tail_diff,
        threshold,
    }
}

/// Wait until count() has stood still for `quiet` seconds. False when `limit` seconds pass first.
pub fn wait_quiet(
    count: &mut dyn FnMut() -> Result<usize>,
    quiet: f64,
    limit: f64,
    sleep: &dyn Fn(f64),
    clock: &dyn Fn() -> f64,
) -> Result<bool> {
    let start = clock();
    let mut since = start;
    let mut last = count()?;
    while clock() - since < quiet {
        if clock() - start >= limit {
            return Ok(false);
        }
        sleep(quiet.min(1.0));
        let now = count()?;
        if now != last {
            last = now;
            since = clock();
        }
    }
    Ok(true)
}

/// The type of a child process of the browser, from its command line.
pub fn process_type(cmd: &str) -> &'static str {
    static TYPE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let found = regex(&TYPE, r"--type=([\w-]+)").captures(cmd);
    match found.as_ref().map(|m| m.get(1).map_or("", |g| g.as_str())) {
        Some("renderer") => "renderer",
        Some("gpu-process") => "gpu",
        Some("utility") => "utility",
        _ => "other",
    }
}

/// One process as the system shows it: pid, parent, start time, command line and private memory in bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Proc {
    pub pid: u64,
    pub ppid: u64,
    pub born: u64,
    pub cmd: String,
    pub private: u64,
}

/// The process `root` and its descendants, from pid, ppid and born (start time). A process counts as a child only
/// when it started no earlier than its parent: process numbers are used again, so a process whose parent has gone
/// can carry the number of a newer process that has nothing to do with it.
pub fn family(procs: &[Proc], root: u64) -> Result<Vec<Proc>> {
    let mut by_pid = std::collections::HashMap::new();
    for p in procs {
        by_pid.insert(p.pid, p);
    }
    if !by_pid.contains_key(&root) {
        return Err(soak_error(format!("process {root} is not running")));
    }
    let mut out = Vec::new();
    let mut todo = vec![root];
    let mut seen = std::collections::HashSet::from([root]);
    while let Some(pid) = todo.pop() {
        let parent = by_pid[&pid];
        out.push(parent.clone());
        for p in procs {
            if p.ppid == parent.pid && !seen.contains(&p.pid) && p.born >= parent.born {
                seen.insert(p.pid);
                todo.push(p.pid);
            }
        }
    }
    Ok(out)
}

/// Private memory of a process tree in MB: in all and for each process type, and the process counts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// By process type, in the order of [`TYPES`].
    pub by: [f64; 5],
    pub total: f64,
    pub processes: usize,
    pub renderers: usize,
}

impl Memory {
    /// The memory of one type (`memory[kind]`).
    pub fn get(&self, kind: &str) -> f64 {
        TYPES.iter().position(|t| *t == kind).map_or(0.0, |i| self.by[i])
    }
}

/// Private memory of a process tree in MB, by type.
pub fn by_type(tree: &[Proc], root: u64) -> Memory {
    let mut out = Memory::default();
    let kinds: Vec<&str> = tree
        .iter()
        .map(|p| if p.pid == root { "browser" } else { process_type(&p.cmd) })
        .collect();
    for (p, kind) in tree.iter().zip(&kinds) {
        let i = TYPES.iter().position(|t| t == kind).unwrap_or(4);
        out.by[i] += p.private as f64 / 1_048_576.0;
    }
    out.total = py::sum(out.by);
    out.processes = tree.len();
    out.renderers = kinds.iter().filter(|k| **k == "renderer").count();
    out
}

/// Private memory in bytes from the text of /proc/<pid>/status: anonymous memory in RAM plus swap.
pub fn linux_private(status: &str) -> u64 {
    static FIELD: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let (mut anon, mut swap) = (0u64, 0u64);
    for m in regex(&FIELD, r"(?m)^(RssAnon|VmSwap):\s*(\d+) kB").captures_iter(status) {
        let value = m[2].parse().unwrap_or(0);
        if &m[1] == "RssAnon" {
            anon = value;
        } else {
            swap = value;
        }
    }
    (anon + swap) * 1024
}

/// One row of the CSV, each value as Python's csv module writes it.
pub fn csv_row(elapsed: f64, phase: &str, tabs: i64, memory: &Memory) -> Vec<String> {
    let mut row = vec![
        py::float_repr(py::round(elapsed, 1)),
        phase.to_string(),
        tabs.to_string(),
        py::float_repr(py::round(memory.total, 1)),
    ];
    row.extend(memory.by.iter().map(|m| py::float_repr(py::round(*m, 1))));
    row.extend([memory.processes.to_string(), memory.renderers.to_string()]);
    row
}

/// A row as `csv.writer` writes it: commas between the values (quoted when they need it) and \r\n.
pub fn csv_line(row: &[String]) -> String {
    let cells: Vec<String> = row
        .iter()
        .map(|cell| {
            if cell.contains([',', '"', '\r', '\n']) {
                format!("\"{}\"", cell.replace('"', "\"\""))
            } else {
                cell.clone()
            }
        })
        .collect();
    format!("{}\r\n", cells.join(","))
}

/// What a run found: what `report` and `problems` take.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SoakResult {
    pub seconds: f64,
    pub rounds: i64,
    pub tabs: i64,
    pub opened: i64,
    pub loaded: i64,
    pub peak: f64,
    pub errors: Vec<String>,
    /// A note for each settled sample taken before the browser was at rest ([`unsettled`]).
    pub unforced: Vec<String>,
    pub crash_dumps: Vec<String>,
    pub build: String,
    /// The SHA-256 of the browser binary that ran (ROADMAP Q.16); empty when it could not be read.
    pub binary: String,
    pub verdict: Verdict,
    /// The trend of each process type over the second half, MB per hour, in the order of [`TYPES`].
    pub slopes: [f64; 5],
    /// The setting under test, as `Setting::said` gives it; empty for the build as it ships.
    pub setting: String,
}

/// Operational problems of a run (everything except the leak verdict itself).
fn operational_problems(result: &SoakResult) -> Vec<String> {
    let mut out = result.errors.clone();
    let (opened, loaded) = (result.opened, result.loaded);
    if opened == 0 || (loaded as f64) < LOADED_SHARE * opened as f64 {
        out.push(format!(
            "only {loaded} of {opened} pages finished their work: the tabs were not really churned"
        ));
    }
    if !result.crash_dumps.is_empty() {
        out.push(format!("crash dump(s) written: {}", result.crash_dumps.join(", ")));
    }
    let v = &result.verdict;
    // a miss now and then is a note in the report
    if let Some(last) = result.unforced.last() {
        if result.unforced.len() >= v.samples {
            out.push(format!("no settled sample is comparable: every time, {last}"));
        }
    }
    if !v.judged {
        out.push(format!(
            "only {} settled sample(s), {MIN_SETTLED} are needed: run longer, or with a shorter --interval",
            v.samples
        ));
    }
    out
}

/// Why a run fails (empty: it passes).
pub fn problems(result: &SoakResult) -> Vec<String> {
    let mut out = operational_problems(result);
    let v = &result.verdict;
    if v.judged && v.leak {
        out.push(format!(
            "memory keeps growing: {:+.1} MB per hour over the second half of the run ({:+.1} MB in {:.2} h, noise \
             floor {:.1} MB), and still {:+.1} MB per hour in the final quarter; the limit is {} MB per hour",
            v.slope,
            v.growth,
            v.hours,
            v.floor,
            v.tail_slope,
            py::format_g(v.threshold)
        ));
    }
    out
}

/// What a paired run found (ROADMAP Q.17): the new build and the baseline build run side by side.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PairedSoakResult {
    pub candidate: SoakResult,
    pub baseline: SoakResult,
    pub verdict: PairedVerdict,
}

/// Why a paired soak run fails (empty: it passes). Either browser failing operationally fails the run; memory
/// growth fails when either (a) the new build grows faster than the baseline by more than the limit beyond the
/// combined noise of both, or (b) the new build fails the solo leak rule while the baseline passes in the same run.
pub fn paired_problems(result: &PairedSoakResult) -> Vec<String> {
    let mut out = Vec::new();
    for problem in operational_problems(&result.candidate) {
        out.push(format!("new: {problem}"));
    }
    for problem in operational_problems(&result.baseline) {
        out.push(format!("baseline: {problem}"));
    }
    let v = &result.verdict;
    if v.judged {
        if v.diff_leak {
            out.push(format!(
                "new build grows faster than baseline: {:+.1} MB per hour over the second half ({:+.1} MB in {:.2} h, \
                 combined noise floor {:.1} MB; new {:+.1}, baseline {:+.1}), and still {:+.1} MB per hour faster in the \
                 final quarter; the limit is {} MB per hour",
                v.slope_diff,
                v.growth_diff,
                v.hours,
                v.floor,
                result.candidate.verdict.slope,
                result.baseline.verdict.slope,
                v.tail_diff,
                py::format_g(v.threshold)
            ));
        }
        if v.solo_only_leak {
            let cv = &result.candidate.verdict;
            let bv = &result.baseline.verdict;
            out.push(format!(
                "new build fails the solo leak rule while baseline passes in the same run (new {:+.1} MB per hour, \
                 {:+.1} MB in {:.2} h, floor {:.1} MB; baseline {:+.1} MB per hour, {:+.1} MB, floor {:.1} MB)",
                cv.slope, cv.growth, cv.hours, cv.floor, bv.slope, bv.growth, bv.floor
            ));
        }
    }
    out
}

/// The memory summary lines of one side of a soak report (without the heading or verdict).
fn memory_lines(result: &SoakResult) -> Vec<String> {
    let v = &result.verdict;
    let mut lines = vec![format!("  with the tabs open: at most {:.1}", result.peak)];
    if v.judged {
        let slopes: Vec<String> = TYPES
            .iter()
            .zip(result.slopes)
            .map(|(t, s)| format!("{t} {s:+.2}"))
            .collect();
        lines.extend([
            format!(
                "  settled: first sample {:.1}, median of the second half {:.1}",
                v.first, v.level
            ),
            format!(
                "  trend over the second half ({:.2} h, {} samples): {:+.2} MB per hour, {:+.1} MB in all",
                v.hours, v.judged_samples, v.slope, v.growth
            ),
            format!(
                "  scatter of the settled samples {:.2}, noise floor {:.1}",
                v.noise, v.floor
            ),
            format!("  trend over the final quarter: {:+.2} MB per hour", v.tail_slope),
            format!("  trend by process type, MB per hour: {}", slopes.join(", ")),
        ]);
    }
    lines
}

/// The short report of a paired soak run (ROADMAP Q.17): both binaries' hashes, both trends and the difference.
pub fn paired_report(result: &PairedSoakResult) -> String {
    fn non_empty(s: &str) -> &str {
        if s.is_empty() {
            "unknown"
        } else {
            s
        }
    }
    let c = &result.candidate;
    let b = &result.baseline;
    let v = &result.verdict;
    let mut lines = vec![
        format!(
            "Soak: {:.2} h, {} rounds of {} tabs, {} pages opened, {} finished their work, {} settled samples \
             (paired)",
            c.seconds / 3600.0,
            c.rounds,
            c.tabs,
            c.opened,
            c.loaded,
            c.verdict.samples
        ),
        format!("Build: {}", non_empty(&c.build)),
        thoron_qa::binary::line(&c.binary),
        format!(
            "Baseline soak: {:.2} h, {} rounds of {} tabs, {} pages opened, {} finished their work, {} settled samples",
            b.seconds / 3600.0,
            b.rounds,
            b.tabs,
            b.opened,
            b.loaded,
            b.verdict.samples
        ),
        format!("Baseline build: {}", non_empty(&b.build)),
        format!("baseline_binary_sha256: {}", non_empty(&b.binary)),
    ];
    if !c.setting.is_empty() {
        lines.push(format!("Setting under test: {}", c.setting));
    }
    if let Some(last) = c.unforced.last() {
        lines.push(format!(
            "Note (new): before {} settled sample(s), {last}",
            c.unforced.len()
        ));
    }
    if let Some(last) = b.unforced.last() {
        lines.push(format!(
            "Note (baseline): before {} settled sample(s), {last}",
            b.unforced.len()
        ));
    }
    fn solo_verdict_word(v: &Verdict) -> &'static str {
        if !v.judged {
            "not judged"
        } else if v.leak {
            "leak"
        } else {
            "pass"
        }
    }
    lines.push("Private memory of the new build's process tree, in MB:".to_string());
    lines.extend(memory_lines(c));
    lines.push(format!("  solo verdict: {}", solo_verdict_word(&c.verdict)));
    lines.push("Private memory of the baseline build's process tree, in MB:".to_string());
    lines.extend(memory_lines(b));
    lines.push(format!("  solo verdict: {}", solo_verdict_word(&b.verdict)));
    if v.judged {
        let diff_slopes: Vec<String> = TYPES
            .iter()
            .enumerate()
            .map(|(i, t)| format!("{t} {:+.2}", c.slopes[i] - b.slopes[i]))
            .collect();
        lines.extend([
            "Difference (new minus baseline):".to_string(),
            format!(
                "  trend over the second half ({:.2} h): {:+.2} MB per hour, {:+.1} MB in all",
                v.hours, v.slope_diff, v.growth_diff
            ),
            format!(
                "  combined scatter {:.2}, noise floor {:.1} (smallest detectable difference: {:.1} MB per hour)",
                v.noise, v.floor, v.detectable_diff
            ),
            format!("  trend over the final quarter: {:+.2} MB per hour", v.tail_diff),
            format!("  trend by process type, MB per hour: {}", diff_slopes.join(", ")),
            format!(
                "Limit: +{} MB per hour above baseline (above the combined noise floor and still climbing faster in \
                 the final quarter), or new build failing solo while baseline passes",
                py::format_g(v.threshold)
            ),
        ]);
    }
    let found = paired_problems(result);
    let verdict = if found.is_empty() {
        "SOAK: PASSED".to_string()
    } else {
        format!("SOAK: FAILED ({} problem(s))", found.len())
    };
    lines.extend(found);
    lines.push(verdict);
    lines.join("\n")
}

/// The CSV path for the baseline side of a paired soak: `<stem>-baseline.<ext>` beside `csv`.
pub fn baseline_csv_path(csv: &Path) -> PathBuf {
    let stem = csv.file_stem().and_then(|s| s.to_str()).unwrap_or("soak");
    let file_name = match csv.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => format!("{stem}-baseline.{ext}"),
        _ => format!("{stem}-baseline.csv"),
    };
    csv.with_file_name(file_name)
}

// The build of a browser folder or program: the benchmark names it too, so it is the harness's.
pub use thoron_qa::bench::{build_of, file_version};

/// The short report of a run.
pub fn report(result: &SoakResult) -> String {
    let v = &result.verdict;
    let mut lines = vec![
        format!(
            "Soak: {:.2} h, {} rounds of {} tabs, {} pages opened, {} finished their work, {} settled samples",
            result.seconds / 3600.0,
            result.rounds,
            result.tabs,
            result.opened,
            result.loaded,
            v.samples
        ),
        format!(
            "Build: {}",
            if result.build.is_empty() {
                "unknown"
            } else {
                &result.build
            }
        ),
        thoron_qa::binary::line(&result.binary),
    ];
    if !result.setting.is_empty() {
        lines.push(format!("Setting under test: {}", result.setting));
    }
    lines.extend([
        "Private memory of the browser's process tree, in MB:".to_string(),
        format!("  with the tabs open: at most {:.1}", result.peak),
    ]);
    if let Some(last) = result.unforced.last() {
        lines.insert(
            1,
            format!("Note: before {} settled sample(s), {last}", result.unforced.len()),
        );
    }
    if v.judged {
        let slopes: Vec<String> = TYPES
            .iter()
            .zip(result.slopes)
            .map(|(t, s)| format!("{t} {s:+.2}"))
            .collect();
        lines.extend([
            format!(
                "  settled: first sample {:.1}, median of the second half {:.1}",
                v.first, v.level
            ),
            format!(
                "  trend over the second half ({:.2} h, {} samples): {:+.2} MB per hour, {:+.1} MB in all",
                v.hours, v.judged_samples, v.slope, v.growth
            ),
            format!(
                "  scatter of the settled samples {:.2}, noise floor {:.1}",
                v.noise, v.floor
            ),
            format!("  trend over the final quarter: {:+.2} MB per hour", v.tail_slope),
            format!("  trend by process type, MB per hour: {}", slopes.join(", ")),
            format!(
                "Limit: {} MB per hour, above the noise floor, still climbing in the final quarter",
                py::format_g(v.threshold)
            ),
        ]);
    }
    let found = problems(result);
    let verdict = if found.is_empty() {
        "SOAK: PASSED".to_string()
    } else {
        format!("SOAK: FAILED ({} problem(s))", found.len())
    };
    lines.extend(found);
    lines.push(verdict);
    lines.join("\n")
}

// --- the test pages, made here and served on 127.0.0.1 -------------------------------------------------------

/// A PNG of noise (it does not compress, so the browser has real work decoding it).
pub fn png(width: u32, height: u32, seed: i64) -> Vec<u8> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    let mut rnd = thoron_common::pyrandom::Random::new(seed);
    let mut raw = Vec::with_capacity(height as usize * (1 + width as usize * 3));
    for _ in 0..height {
        raw.push(0);
        raw.extend(rnd.randbytes(width as usize * 3));
    }
    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(data);
        out.extend(hasher.finalize().to_be_bytes());
        out
    }
    let mut header = width.to_be_bytes().to_vec();
    header.extend(height.to_be_bytes());
    header.extend([8, 2, 0, 0, 0]);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::new(1));
    encoder.write_all(&raw).expect("writing to memory");
    let compressed = encoder.finish().expect("writing to memory");
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend(chunk(b"IHDR", &header));
    out.extend(chunk(b"IDAT", &compressed));
    out.extend(chunk(b"IEND", b""));
    out
}

fn page(kind: &str, body: &str, script: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset='utf-8'><title>soak {kind}</title><style>\
         td{{border:1px solid #999;padding:2px}}.on{{background:#def}}img{{width:150px;height:150px}}\
         </style></head><body>{body}<script>const done = () => fetch('/done/{kind}').catch(() => {{}});\n\
         {script}</script></body></html>"
    )
}

/// Some twenty thousand elements, and a timer that keeps adding, removing and restyling nodes.
pub fn dom_page(rows: usize) -> String {
    let cells: String = (0..6)
        .map(|c| format!("<td><span class='c{c}'>cell {c}</span></td>"))
        .collect();
    let table: String = (0..rows).map(|r| format!("<tr id='r{r}'>{cells}</tr>")).collect();
    page(
        "dom",
        &format!("<table>{table}</table><ul id='list'></ul>"),
        "
let round = 0;
const list = document.getElementById('list');
const rows = document.querySelectorAll('tr');
setInterval(() => {
  for (let i = 0; i < 300; i++) {
    const li = document.createElement('li');
    li.textContent = 'item ' + round + '.' + i;
    list.appendChild(li);
  }
  while (list.children.length > 900) list.removeChild(list.firstChild);
  for (let i = round % 7; i < rows.length; i += 7) rows[i].classList.toggle('on');
  if (++round === 3) done();
}, 250);",
    )
}

/// A dozen separately loaded pictures, drawn to a canvas as well. Reading a pixel back makes the browser decode
/// and draw them at once, in a background tab too (img.decode() waits there for a frame that never comes).
pub fn images_page(count: usize) -> String {
    let pictures: String = (0..count)
        .map(|i| format!("<img src='/image/{i}.png' alt=''>"))
        .collect();
    page(
        "images",
        &pictures,
        "
addEventListener('load', () => {
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = 800;
  const paint = canvas.getContext('2d');
  [...document.images].forEach((picture, n) => {
    try { paint.drawImage(picture, (n % 4) * 200, Math.floor(n / 4) * 200, 200, 200); } catch (e) {}
  });
  paint.getImageData(0, 0, 1, 1);
  document.body.appendChild(canvas);
  done();
});",
    )
}

/// Maps, arrays, strings and typed arrays made, sorted, turned to JSON and back, and partly let go.
pub fn script_page() -> String {
    page(
        "script",
        "<p>script</p>",
        "
const keep = [];
let round = 0;
function work() {
  const map = new Map();
  for (let i = 0; i < 40000; i++) map.set('k' + i + '_' + round, {i, text: 'v'.repeat(16) + i, list: [i, i + 1]});
  const numbers = Array.from({length: 150000}, (_, i) => (i * 2654435761) % 1000003);
  numbers.sort((a, b) => a - b);
  const text = JSON.stringify([...map.values()].slice(0, 15000));
  keep.push(map, JSON.parse(text), new Float64Array(200000), numbers);
  if (keep.length > 12) keep.splice(0, 4);
  if (++round === 3) done();
}
setInterval(work, 300);",
    )
}

type Done = Arc<(Mutex<usize>, Condvar)>;

/// The test pages on 127.0.0.1: /dom, /images, /script, the pictures of /images, and /done/<kind>, which every
/// page asks for once its work is done. Serving from when it is made until it is dropped.
pub struct Pages {
    _server: Server,
    pub base: String,
    done: Done,
}

impl Pages {
    pub fn new() -> Result<Pages> {
        let pages = [
            ("/dom", dom_page(1500).into_bytes()),
            ("/images", images_page(12).into_bytes()),
            ("/script", script_page().into_bytes()),
        ];
        let pictures: Vec<Vec<u8>> = (0..4).map(|seed| png(IMAGE_SIDE, IMAGE_SIDE, seed)).collect();
        let done: Done = Arc::new((Mutex::new(0), Condvar::new()));
        let counted = done.clone();
        // a BaseHTTPRequestHandler with protocol_version "HTTP/1.1" and do_GET alone, which reads no body; the
        // server's handle_error() does nothing (a tab closed while its page was still loading)
        let handling = http::Handling {
            protocol: http::Protocol::Http11,
            methods: Some(&["GET"]),
            read_body: false,
            quiet_errors: true,
            ..http::Handling::default()
        };
        let server = Server::start_handling(0, handling, move |request, reply| {
            let path = request.path.split('?').next().unwrap_or("");
            let mut kind = "text/html; charset=utf-8";
            let mut body: Option<&[u8]> = pages.iter().find(|(p, _)| *p == path).map(|(_, b)| b.as_slice());
            if let Some(number) = path.strip_prefix("/image/") {
                let number = number.split('.').next().unwrap_or("");
                kind = "image/png";
                body = if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                    // int(number) % 4, for a number of any length
                    let rest = number.bytes().fold(0usize, |r, b| (r * 10 + (b - b'0') as usize) % 4);
                    Some(pictures[rest].as_slice())
                } else {
                    None
                };
            } else if path.starts_with("/done/") {
                let (lock, signal) = &*counted;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) += 1;
                signal.notify_all();
                kind = "text/plain";
                body = Some(b"ok");
            }
            reply.send_response(if body.is_some() { 200 } else { 404 });
            let body = body.unwrap_or(b"no");
            reply.send_header("Content-Type", kind);
            reply.send_header("Content-Length", &body.len().to_string());
            reply.send_header("Cache-Control", "no-store");
            if reply.end_headers().is_ok() {
                let _ = reply.write(body);
            }
        })?;
        let base = server.base();
        Ok(Pages {
            _server: server,
            base,
            done,
        })
    }

    pub fn url(&self, kind: &str) -> String {
        format!("{}/{kind}", self.base)
    }

    /// How many pages in all have said that their work is done.
    pub fn loaded(&self) -> usize {
        *self.done.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait until `count` pages in all have said that their work is done.
    pub fn wait(&self, count: usize, timeout: f64) -> bool {
        let (lock, signal) = &*self.done;
        let loaded = lock.lock().unwrap_or_else(|e| e.into_inner());
        let limit = std::time::Duration::from_secs_f64(timeout.max(0.0));
        let (loaded, _) = signal
            .wait_timeout_while(loaded, limit, |loaded| *loaded < count)
            .unwrap_or_else(|e| e.into_inner());
        *loaded >= count
    }
}

// --- the browser's process tree, read from the system ----------------------------------------------------------

#[cfg(windows)]
mod system {
    use std::ffi::c_void;

    use thoron_qa::error::Result;

    use super::{soak_error, Proc};

    type Handle = *mut c_void;

    /// PROCESSENTRY32W.
    #[repr(C)]
    struct Entry {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        ppid: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    #[repr(C)]
    #[derive(Default)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    /// PROCESS_MEMORY_COUNTERS_EX.
    #[repr(C)]
    #[derive(Default)]
    struct Memory {
        size: u32,
        faults: u32,
        peak_working_set: usize,
        working_set: usize,
        peak_paged_pool: usize,
        paged_pool: usize,
        peak_nonpaged_pool: usize,
        nonpaged_pool: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
        fn Process32FirstW(snapshot: Handle, entry: *mut Entry) -> i32;
        fn Process32NextW(snapshot: Handle, entry: *mut Entry) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn GetProcessTimes(
            process: Handle,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn K32GetProcessMemoryInfo(process: Handle, counters: *mut Memory, size: u32) -> i32;
    }

    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(
            process: Handle,
            class: i32,
            info: *mut c_void,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }

    const TH32CS_SNAPPROCESS: u32 = 0x2;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_COMMAND_LINE_INFORMATION: i32 = 60;
    /// UNICODE_STRING: length, room, then the address of the text.
    const TEXT_SIZE: usize = 2 * std::mem::size_of::<usize>();

    /// Every process: (pid, ppid).
    pub fn snapshot() -> Result<Vec<(u64, u64)>> {
        // SAFETY: plain numbers in; the handle is checked before use.
        let handle = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if handle.is_null() || handle as isize == -1 {
            return Err(soak_error("the list of processes could not be read".into()));
        }
        let mut out = Vec::new();
        // SAFETY: a zeroed PROCESSENTRY32W is a valid value of it (numbers and an array of u16).
        let mut entry: Entry = unsafe { std::mem::zeroed() };
        entry.size = std::mem::size_of::<Entry>() as u32;
        // SAFETY: `handle` is the snapshot opened above; `entry` lives through each call with its size set.
        let mut more = unsafe { Process32FirstW(handle, &mut entry) };
        while more != 0 {
            out.push((u64::from(entry.pid), u64::from(entry.ppid)));
            // SAFETY: as above.
            more = unsafe { Process32NextW(handle, &mut entry) };
        }
        // SAFETY: the snapshot opened above, closed once.
        unsafe { CloseHandle(handle) };
        Ok(out)
    }

    /// Start time, command line and private memory of one process, or None.
    pub fn details(pid: u64) -> Option<Proc> {
        let pid32 = u32::try_from(pid).ok()?;
        // SAFETY: plain numbers in; a null handle is checked before use.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid32) };
        if handle.is_null() {
            return None;
        }
        let found = read(handle, pid);
        // SAFETY: the handle opened above, closed once.
        unsafe { CloseHandle(handle) };
        found
    }

    fn read(handle: Handle, pid: u64) -> Option<Proc> {
        let mut times: [FileTime; 4] = Default::default();
        let mut memory = Memory {
            size: std::mem::size_of::<Memory>() as u32,
            ..Default::default()
        };
        let [creation, exit, kernel, user] = &mut times;
        // SAFETY: `handle` is an open process handle; the four FILETIMEs live through the call.
        let timed = unsafe { GetProcessTimes(handle, creation, exit, kernel, user) };
        // SAFETY: `memory` lives through the call, with its size given.
        if timed == 0 || unsafe { K32GetProcessMemoryInfo(handle, &mut memory, memory.size) } == 0 {
            return None;
        }
        let mut cmd = String::new();
        let mut need: u32 = 0;
        // SAFETY: with no buffer and a length of 0 the call only writes the size it needs into `need`.
        unsafe {
            NtQueryInformationProcess(
                handle,
                PROCESS_COMMAND_LINE_INFORMATION,
                std::ptr::null_mut(),
                0,
                &mut need,
            )
        };
        if need as usize >= TEXT_SIZE {
            // u64s: the UNICODE_STRING at the start holds a pointer, which needs their alignment
            let mut room = vec![0u64; (need as usize).div_ceil(8)];
            // SAFETY: `room` holds at least `need` bytes and lives through the call.
            let status = unsafe {
                NtQueryInformationProcess(
                    handle,
                    PROCESS_COMMAND_LINE_INFORMATION,
                    room.as_mut_ptr().cast(),
                    need,
                    &mut need,
                )
            };
            if status == 0 {
                // SAFETY: the call wrote a UNICODE_STRING at the start of `room`, whose text lies inside `room`
                // (checked against its end before it is read).
                unsafe {
                    let base = room.as_ptr().cast::<u8>();
                    let length = base.cast::<u16>().read() as usize;
                    let at = base.add(std::mem::size_of::<usize>()).cast::<*const u16>().read();
                    let end = base as usize + room.len() * 8;
                    if !at.is_null() && (at as usize) >= base as usize && at as usize + length <= end {
                        let units = std::slice::from_raw_parts(at, length / 2);
                        cmd = String::from_utf16_lossy(units);
                    }
                }
            }
        }
        Some(Proc {
            pid,
            ppid: 0,
            born: (u64::from(times[0].high) << 32) | u64::from(times[0].low),
            cmd,
            private: memory.private as u64,
        })
    }
}

/// The browser process `root` and its descendants: pid, ppid, born, cmd and private memory in bytes.
#[cfg(windows)]
pub fn process_tree(root: u64) -> Result<Vec<Proc>> {
    let listed: Vec<Proc> = system::snapshot()?
        .into_iter()
        .map(|(pid, ppid)| Proc {
            pid,
            ppid,
            ..Proc::default()
        })
        .collect();
    // everything below the root by parent number alone; the start times then weed out reused numbers
    let below = family(&listed, root)?;
    let known: Vec<Proc> = below
        .iter()
        .filter_map(|p| system::details(p.pid).map(|d| Proc { ppid: p.ppid, ..d }))
        .collect();
    family(&known, root)
}

/// The browser process `root` and its descendants: pid, ppid, born, cmd and private memory in bytes.
#[cfg(not(windows))]
pub fn process_tree(root: u64) -> Result<Vec<Proc>> {
    let mut procs = Vec::new();
    for entry in std::fs::read_dir("/proc")? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let read = || -> Option<Proc> {
            let stat = std::fs::read_to_string(entry.path().join("stat")).ok()?;
            let fields = py::split(stat.rsplit_once(')')?.1);
            Some(Proc {
                pid: name.parse().ok()?,
                ppid: py::int(fields.get(1)?)?.try_into().ok()?,
                born: py::int(fields.get(19)?)?.try_into().ok()?,
                ..Proc::default()
            })
        };
        if let Some(p) = read() {
            procs.push(p);
        }
    }
    let mut out = Vec::new();
    for p in family(&procs, root)? {
        let Ok(cmdline) = std::fs::read(format!("/proc/{}/cmdline", p.pid)) else {
            continue;
        };
        let cmdline: Vec<u8> = cmdline.into_iter().map(|b| if b == 0 { b' ' } else { b }).collect();
        let Ok(status) = std::fs::read(format!("/proc/{}/status", p.pid)) else {
            continue;
        };
        let status = String::from_utf8(status).map_err(|e| Error::Value(e.to_string()))?;
        out.push(Proc {
            cmd: String::from_utf8_lossy(&cmdline).into_owned(),
            private: linux_private(&status),
            ..p
        });
    }
    Ok(out)
}

// --- the browser ---------------------------------------------------------------------------------------------

/// The command line [`launch`] starts: headless on a throwaway profile, offline but for 127.0.0.1, DevTools on
/// 127.0.0.1 only.
pub fn launch_args(browser: &Path, profile: &Path, extra: &[String]) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    args.extend(extra.iter().cloned());
    args.push("about:blank".into());
    args
}

/// The browser headless on a throwaway profile (on Linux in a session of its own).
pub fn launch(browser: &Path, profile: &Path, extra: &[String]) -> Result<Process> {
    bench::spawn(&launch_args(browser, profile, extra), !cfg!(windows))
}

/// The browser's process as [`stop`] needs it.
pub trait Browser {
    fn poll(&mut self) -> Option<i64>;
    fn kill(&mut self);
    fn wait_timeout(&mut self, seconds: f64) -> Result<i64>;
}

impl Browser for Process {
    fn poll(&mut self) -> Option<i64> {
        Process::poll(self)
    }

    fn kill(&mut self) {
        Process::kill(self)
    }

    fn wait_timeout(&mut self, seconds: f64) -> Result<i64> {
        Process::wait_timeout(self, seconds)
    }
}

/// A DevTools connection as [`stop`] needs it.
pub trait Socket {
    fn call(&mut self, method: &str, params: Value) -> Result<Value>;
    fn close(self: Box<Self>);
}

impl Socket for WebSocket {
    fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        WebSocket::call(self, method, params)
    }

    fn close(self: Box<Self>) {
        WebSocket::close(*self)
    }
}

/// What [`stop`] reaches out to, which tests replace: DevTools' HTTP answers, a connection, the pauses.
pub struct Hooks<'a> {
    pub get: &'a dyn Fn(u16, &str) -> Result<Value>,
    pub connect: &'a dyn Fn(&str) -> Result<Box<dyn Socket>>,
    pub sleep: &'a dyn Fn(f64),
}

fn connect(url: &str) -> Result<Box<dyn Socket>> {
    Ok(Box::new(WebSocket::new(url)?))
}

/// The real ones.
pub const HOOKS: Hooks<'static> = Hooks {
    get: &get,
    connect: &connect,
    sleep: &py::sleep,
};

/// Close the browser this run started, and remove its profile. The browser is asked to exit; if it does not, that
/// one process is ended through the handle this run holds, never by name and never by walking process numbers
/// (they are used again). Its child processes leave when the browser does.
pub fn stop(proc: &mut dyn Browser, port: Option<u16>, profile: &Path, hooks: &Hooks) -> Result<()> {
    if let Some(port) = port.filter(|_| proc.poll().is_none()) {
        let asked = (|| -> Result<()> {
            let version = (hooks.get)(port, "version")?;
            let url = thoron_qa::cdp::address(&py::subscript(&version, &json!("webSocketDebuggerUrl"))?)?;
            let mut ws = (hooks.connect)(&url)?;
            let called = ws.call("Browser.close", Value::Null);
            ws.close();
            match called {
                Err(e) if !(e.is_os() || e.is_runtime()) => return Err(e),
                _ => {}
            }
            proc.wait_timeout(30.0)?;
            Ok(())
        })();
        match asked {
            Err(e) if !(e.is_os() || matches!(e, Error::Value(_) | Error::Key(_) | Error::Expired(_))) => {
                return Err(e)
            }
            _ => {}
        }
    }
    if proc.poll().is_none() {
        proc.kill();
        let _ = proc.wait_timeout(20.0);
    }
    // the child processes let go of the profile's files a moment later
    for _ in 0..10 {
        (hooks.sleep)(1.0);
        files::rmtree(profile);
        if !profile.exists() {
            break;
        }
    }
    Ok(())
}

/// `_get(port, what)`: DevTools' JSON at /json/<what>.
pub fn get(port: u16, what: &str) -> Result<Value> {
    http::get_json(&format!("http://127.0.0.1:{port}/json/{what}"), 20.0)
}

fn id_of(target: &Value) -> Result<String> {
    Ok(py::str(&py::subscript(target, &json!("id"))?))
}

/// `next(t for t in targets if t.get(field) == value)`: the first such target, with Python's errors (StopIteration
/// when there is none).
pub(crate) fn first_where(targets: &[Value], field: &str, value: &Value) -> Result<Value> {
    for t in targets {
        if py::eq_of(py::get_of(t, field)?, value) {
            return Ok(t.clone());
        }
    }
    Err(util::stop_iteration())
}

/// A new tab; its target id. A busy browser may miss one request; it must not end a run of hours.
fn open_tab(port: u16, url: &str) -> Result<String> {
    for _ in 0..2 {
        match open(port, url) {
            Ok(target) => return id_of(&target),
            Err(e) if e.is_os() => py::sleep(2.0),
            Err(e) => return Err(e),
        }
    }
    id_of(&open(port, url)?)
}

fn close_tab(port: u16, target: &str) -> Result<()> {
    match http::get(&format!("http://127.0.0.1:{port}/json/close/{target}"), 20.0) {
        // it is closed again before the next settled sample
        Err(e) if e.is_os() => Ok(()),
        Err(e) => Err(e),
        Ok(_) => Ok(()),
    }
}

fn targets(port: u16) -> Result<Vec<Value>> {
    // iterated as Python iterates what it is given (a dict by its keys, a text by its letters)
    py::iter_of(&get(port, "list")?)
}

/// Bring the browser to its resting state: every tab but the first closed, garbage collected in that tab, a
/// memory-pressure notification. Returns what could not be forced, if anything.
fn settle(port: u16, base: &Value) -> Result<String> {
    for target in targets(port)? {
        if py::eq_of(py::get_of(&target, "type")?, &json!("page")) && !py::eq_of(py::get_of(&target, "id")?, base) {
            close_tab(port, &id_of(&target)?)?;
        }
    }
    let forced = (|| -> Result<()> {
        let listed = targets(port)?;
        let tab = first_where(&listed, "id", base)?;
        let mut ws = WebSocket::of_target(&tab, 30.0)?;
        let called = ws
            .call("HeapProfiler.collectGarbage", Value::Null)
            .and_then(|_| ws.call("Memory.simulatePressureNotification", json!({"level": "critical"})));
        ws.close();
        called.map(|_| ())
    })();
    match forced {
        Ok(()) => Ok(String::new()),
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Iteration | Error::Key(_) | Error::Value(_)) => {
            Ok(format!("garbage collection could not be forced: {e}"))
        }
        Err(e) => Err(e),
    }
}

/// Why a settled sample is not like the others (None: it is): one note for each sample, as `unforced` counts them.
pub fn unsettled(missed: String, quiet: bool, limit: f64) -> Option<String> {
    let restless = format!(
        "the browser's processes did not stand still within {} s",
        py::format_g(limit)
    );
    match (missed.is_empty(), quiet) {
        (true, true) => None,
        (false, true) => Some(missed),
        (true, false) => Some(restless),
        (false, false) => Some(format!("{missed}; {restless}")),
    }
}

/// The run's state that its samples write to.
struct Sampler<'a> {
    pid: u64,
    start: f64,
    rows: &'a mut File,
    settled: &'a mut Vec<(f64, Memory)>,
    say: &'a mut dyn FnMut(&str),
}

impl Sampler<'_> {
    fn sample(&mut self, phase: &str, open_tabs: i64, rounds: i64) -> Result<Memory> {
        let memory = by_type(&process_tree(self.pid)?, self.pid);
        let elapsed = py::monotonic() - self.start;
        self.rows
            .write_all(csv_line(&csv_row(elapsed, phase, open_tabs, &memory)).as_bytes())?;
        self.rows.flush()?;
        if phase == "settled" {
            self.settled.push((elapsed, memory.clone()));
            let types: Vec<String> = TYPES
                .iter()
                .zip(memory.by)
                .map(|(t, m)| format!("{t} {m:.1}"))
                .collect();
            (self.say)(&format!(
                "settled {:6.2} h  {:8.1} MB  ({}; {} processes)  rounds {rounds}",
                elapsed / 3600.0,
                memory.total,
                types.join(", "),
                memory.processes
            ));
        }
        Ok(memory)
    }

    fn rest(&mut self, port: u16, base: &Value, settle_s: f64, rounds: i64, unforced: &mut Vec<String>) -> Result<()> {
        let missed = settle(port, base)?;
        // the processes of the closed tabs take a moment to leave, longer on a busy machine
        let pid = self.pid;
        let quiet = wait_quiet(
            &mut || Ok(process_tree(pid)?.len()),
            settle_s,
            6.0 * settle_s,
            &py::sleep,
            &py::monotonic,
        )?;
        unforced.extend(unsettled(missed, quiet, 6.0 * settle_s));
        self.sample("settled", 0, rounds)?;
        Ok(())
    }
}

/// How a run is set up.
pub struct Setup<'a> {
    pub browser: &'a Path,
    pub work: &'a Path,
    pub duration: f64,
    pub interval: f64,
    pub threshold: f64,
    pub tabs: i64,
    pub csv: &'a Path,
    pub dwell: f64,
    pub settle: f64,
    pub setting: &'a Setting,
}

/// One soak run. Returns what `report` and `problems` take.
pub fn run(s: &Setup, say: &mut dyn FnMut(&str)) -> Result<SoakResult> {
    let profile = files::mkdtemp("soak-", s.work)?;
    let mut settled: Vec<(f64, Memory)> = Vec::new();
    let mut result = SoakResult {
        tabs: s.tabs,
        build: build_of(s.browser),
        setting: s
            .setting
            .record()
            .map(|r| Setting::of_record(&r).said())
            .unwrap_or_default(),
        ..SoakResult::default()
    };
    result.binary = thoron_qa::binary::binary_sha256(s.browser, Some(&result.build));
    let pages = Pages::new()?;
    let mut rows = File::create(s.csv)?;
    rows.write_all(csv_line(&csv_header()).as_bytes())?;
    let args = s
        .setting
        .write_prefs(&profile, "Default")
        .and_then(|()| s.setting.args(&launch_args(s.browser, &profile, &[])));
    let args = match args {
        Ok(args) => args,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&profile);
            return Err(e);
        }
    };
    let mut proc = bench::spawn(&args, !cfg!(windows))?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let listed = targets(found)?;
        // `next(t["id"] for t in _get(port, "list") if t.get("type") == "page")`: the id as the browser gave it
        let base = py::subscript(&first_where(&listed, "type", &json!("page"))?, &json!("id"))?;
        let mut sampler = Sampler {
            pid: u64::from(proc.pid()),
            start: py::monotonic(),
            rows: &mut rows,
            settled: &mut settled,
            say,
        };
        let start = sampler.start;
        sampler.rest(found, &base, s.settle, result.rounds, &mut result.unforced)?;
        let mut due = s.interval;
        let mut rested = true;
        while py::monotonic() - start < s.duration {
            if proc.poll().is_some() {
                return Err(soak_error(format!(
                    "the browser exited after {:.2} h",
                    (py::monotonic() - start) / 3600.0
                )));
            }
            let before = pages.loaded();
            // the last tab opened is the one in front: the kinds take turns at it
            let mut opened = Vec::new();
            for i in 0..s.tabs {
                let kind = KINDS[((result.rounds + i) % KINDS.len() as i64) as usize];
                opened.push(open_tab(found, &pages.url(kind))?);
            }
            result.opened += s.tabs;
            pages.wait(before + s.tabs.max(0) as usize, LOAD_TIMEOUT_S);
            py::sleep(s.dwell);
            let churn = sampler.sample("churn", s.tabs, result.rounds)?;
            result.peak = max(result.peak, churn.total);
            for target in &opened {
                close_tab(found, target)?;
            }
            result.rounds += 1;
            rested = false;
            py::sleep(0.5);
            if py::monotonic() - start >= due {
                sampler.rest(found, &base, s.settle, result.rounds, &mut result.unforced)?;
                rested = true;
                // on a slow machine, missed turns are skipped
                while due <= py::monotonic() - start {
                    due += s.interval;
                }
            }
        }
        if !rested {
            sampler.rest(found, &base, s.settle, result.rounds, &mut result.unforced)?;
        }
        Ok(())
    })();
    let uncaught = match ran {
        Err(Error::Expired(text)) => Some(Error::Expired(text)),
        Err(e) => {
            result.errors.push(format!("the run stopped early: {e}"));
            None
        }
        Ok(()) => None,
    };
    result.seconds = settled.last().map_or(0.0, |(t, _)| *t);
    result.loaded = pages.loaded() as i64;
    result.crash_dumps = thoron_browser_checks::smoke::crash_dumps(&profile)
        .iter()
        .map(|name| name.to_string_lossy())
        .collect();
    stop(&mut proc, port, &profile, &HOOKS)?;
    if let Some(e) = uncaught {
        return Err(e);
    }
    drop(pages);
    drop(rows);
    let totals: Vec<(f64, f64)> = settled.iter().map(|(t, m)| (*t, m.total)).collect();
    result.verdict = analyse(&totals, s.threshold);
    let half = &settled[settled.len() / 2..];
    for (i, kind) in TYPES.iter().enumerate() {
        let points: Vec<(f64, f64)> = half.iter().map(|(t, m)| (*t, m.get(kind))).collect();
        result.slopes[i] = theil_sen(&points) * 3600.0;
    }
    Ok(result)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    /// Optional previous release browser soaked alongside `browser` (ROADMAP Q.17).
    pub baseline: Option<PathBuf>,
    pub work: PathBuf,
    pub duration: f64,
    pub interval: f64,
    pub threshold: f64,
    pub tabs: i64,
    pub settle: f64,
    pub csv: Option<PathBuf>,
    pub report: Option<PathBuf>,
    pub setting: Setting,
}

/// `main()` once the command line is read: the run, its report printed and written; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let browser = thoron_common::paths::resolve(&a.browser);
    let baseline = a.baseline.as_deref().map(thoron_common::paths::resolve);
    // in paired mode, fail fast if either browser path is missing so the other half does not run for an hour alone
    if let Some(ref base) = baseline {
        if !browser.is_file() {
            return util::complain(err, &Error::Os(format!("browser not found: {}", browser.display())));
        }
        if !base.is_file() {
            return util::complain(
                err,
                &Error::Os(format!("baseline browser not found: {}", base.display())),
            );
        }
    }
    // a flags file either browser would read, or a setting that would give it a switch twice, stops the run first
    let checked = thoron_qa::setting::refuse_flags_files(&browser)
        .and_then(|()| match &baseline {
            Some(base) => thoron_qa::setting::refuse_flags_files(base),
            None => Ok(()),
        })
        .and_then(|()| a.setting.args(&launch_args(&browser, Path::new("profile"), &[])))
        .and_then(|_| Ok(std::fs::create_dir_all(&a.work)?));
    if let Err(e) = checked {
        return util::complain(err, &e);
    }
    let csv = a.csv.clone().unwrap_or_else(|| a.work.join("soak.csv"));
    let path = a.report.clone().unwrap_or_else(|| a.work.join("soak.txt"));
    if let Some(base) = baseline {
        let base_csv = baseline_csv_path(&csv);
        let clean = Setting::default();
        let cand_setup = Setup {
            browser: &browser,
            work: &a.work,
            duration: a.duration,
            interval: a.interval,
            threshold: a.threshold,
            tabs: a.tabs,
            csv: &csv,
            dwell: 2.0,
            settle: a.settle,
            setting: &a.setting,
        };
        let base_setup = Setup {
            browser: &base,
            work: &a.work,
            duration: a.duration,
            interval: a.interval,
            threshold: a.threshold,
            tabs: a.tabs,
            csv: &base_csv,
            dwell: 2.0,
            settle: a.settle,
            setting: &clean,
        };
        let (cand_res, base_res) = std::thread::scope(|scope| {
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            let tx_cand = tx.clone();
            let tx_base = tx;
            let cand_thread = scope.spawn(move || {
                let mut say = |line: &str| {
                    let _ = tx_cand.send(format!("[new] {line}"));
                };
                run(&cand_setup, &mut say)
            });
            let base_thread = scope.spawn(move || {
                let mut say = |line: &str| {
                    let _ = tx_base.send(format!("[baseline] {line}"));
                };
                run(&base_setup, &mut say)
            });
            for line in rx {
                let _ = writeln!(out, "{line}");
                let _ = out.flush();
            }
            let c = cand_thread
                .join()
                .unwrap_or_else(|_| Err(soak_error("new build soak thread panicked".into())));
            let b = base_thread
                .join()
                .unwrap_or_else(|_| Err(soak_error("baseline soak thread panicked".into())));
            (c, b)
        });
        let candidate = match cand_res {
            Ok(result) => result,
            Err(e) => return util::complain(err, &e),
        };
        let baseline = match base_res {
            Ok(result) => result,
            Err(e) => return util::complain(err, &e),
        };
        let verdict = analyse_paired(&candidate.verdict, &baseline.verdict);
        let paired = PairedSoakResult {
            candidate,
            baseline,
            verdict,
        };
        let text = paired_report(&paired);
        if let Err(e) = files::write_text_newline(&path, &format!("{text}\n"), "\n") {
            return util::complain(err, &e.into());
        }
        let _ = writeln!(out, "{text}");
        let _ = out.flush();
        return if paired_problems(&paired).is_empty() { 0 } else { 1 };
    }
    let setup = Setup {
        browser: &browser,
        work: &a.work,
        duration: a.duration,
        interval: a.interval,
        threshold: a.threshold,
        tabs: a.tabs,
        csv: &csv,
        dwell: 2.0,
        settle: a.settle,
        setting: &a.setting,
    };
    // progress shows in a log file too
    let mut say = |line: &str| {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    };
    let result = match run(&setup, &mut say) {
        Ok(result) => result,
        Err(e) => return util::complain(err, &e),
    };
    let text = report(&result);
    if let Err(e) = files::write_text_newline(&path, &format!("{text}\n"), "\n") {
        return util::complain(err, &e.into());
    }
    let _ = writeln!(out, "{text}");
    let _ = out.flush();
    if problems(&result).is_empty() {
        0
    } else {
        1
    }
}
