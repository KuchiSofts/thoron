// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Processor use of a running browser, process by process (ROADMAP P5.3: upstream #1313, background processes
//! that climb in CPU until the browser fails).
//!
//! Watches the processes started from one browser folder (--browser-dir; nothing else is looked at) for a while,
//! without starting or touching any of them, and reads each one's processor time every --interval. It reports,
//! for each kind of process (browser, GPU, renderer, utility, crash handler), the share of one processor core it
//! used (median, 95th percentile, most), how many processes there were, and every process that stayed above
//! --limit percent of a core for longer than --sustain: that is a runaway, and the trace fails. A browser at work
//! uses the processor in bursts; a process that does not come down again is what the report describes.
//!
//! Windows only (it reads the processes through CIM: WMI's Win32_Process, through its COM interfaces).
//!
//! ```text
//! thoron-cpu-trace --browser-dir <folder of thoron.exe> --minutes 60 [--interval 5]
//!     [--limit 50] [--sustain 120] [--csv <file>]
//! ```
//!
//! This is `thoron-cpu-trace`, the Rust program that replaced the Python CPU trace.

use crate::py::{self, float_repr, format_g, Crash};
use crate::{crashed, stop};
use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};
use thoron_qa::win32_process::{self, starts_with_ignore_case};

pub const PROG: &str = "thoron-cpu-trace";
pub const DOC: &str = r"Processor use of a running browser, process by process (ROADMAP P5.3: upstream #1313, background processes
that climb in CPU until the browser fails).

Watches the processes started from one browser folder (--browser-dir; nothing else is looked at) for a while,
without starting or touching any of them, and reads each one's processor time every --interval. It reports,
for each kind of process (browser, GPU, renderer, utility, crash handler), the share of one processor core it
used (median, 95th percentile, most), how many processes there were, and every process that stayed above
--limit percent of a core for longer than --sustain: that is a runaway, and the trace fails. A browser at work
uses the processor in bursts; a process that does not come down again is what the report describes.

Windows only (it reads the processes through CIM).
    thoron-cpu-trace --browser-dir <folder of thoron.exe> --minutes 60 [--interval 5]
        [--limit 50] [--sustain 120] [--csv <file>]
";

/// .NET's ticks (100 ns) from 0001-01-01 to 1970-01-01.
const UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
/// The longest wait between samples, in seconds (Start-Sleep's limit, which the sampler had).
pub const MOST_INTERVAL: i64 = 2_147_483;

/// One process in a sample.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub pid: i64,
    pub kind: String,
    /// processor time in 100 ns
    pub cpu: i64,
    pub ws: i64,
}

/// What one sample saw: when (in 100 ns) and every process.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    pub t: i64,
    pub rows: Vec<Row>,
}

/// A process's share of one core in one interval.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// seconds since the first sample
    pub at: f64,
    pub pid: i64,
    pub kind: &'static str,
    pub pct: f64,
    pub seconds: f64,
}

/// A process that stayed busy for too long.
#[derive(Debug, Clone, PartialEq)]
pub struct Runaway {
    pub pid: i64,
    pub kind: &'static str,
    pub seconds: i64,
    pub median_pct: f64,
}

pub fn kind_of(raw: &str) -> &'static str {
    match raw {
        "gpu-process" => "gpu",
        "renderer" => "renderer",
        "utility" => "utility",
        "crashpad-handler" => "crashpad",
        "browser" => "browser",
        _ => "other",
    }
}

/// Per process and interval: the share of one core it used (100 = one core busy all the time). A process seen
/// first in a sample counts from the next one on.
pub fn usage(samples: &[Sample]) -> Vec<Point> {
    let mut out = Vec::new();
    let Some(first) = samples.first() else {
        return out;
    };
    for pair in samples.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        let seconds = (after.t - before.t) as f64 / 1e7;
        if seconds <= 0.0 {
            continue;
        }
        let earlier: HashMap<i64, &Row> = before.rows.iter().map(|r| (r.pid, r)).collect();
        for row in &after.rows {
            let Some(old) = earlier.get(&row.pid) else { continue };
            if row.cpu < old.cpu {
                continue;
            }
            out.push(Point {
                at: (after.t - first.t) as f64 / 1e7,
                pid: row.pid,
                kind: kind_of(&row.kind),
                pct: (row.cpu - old.cpu) as f64 / 1e7 / seconds * 100.0,
                seconds,
            });
        }
    }
    out
}

/// Every process that stayed above `limit` percent of a core for longer than `sustain` seconds without a break:
/// its id, kind, how long and its median share meanwhile.
pub fn runaways(points: &[Point], limit: f64, sustain: f64) -> Vec<Runaway> {
    struct Streak {
        kind: &'static str,
        seconds: f64,
        pcts: Vec<f64>,
    }
    let fresh = |kind| Streak {
        kind,
        seconds: 0.0,
        pcts: Vec::new(),
    };
    let mut sorted: Vec<&Point> = points.iter().collect();
    // sorted(points, key=lambda p: (p["pid"], p["at"])): Python's sort and its tuple comparison
    thoron_common::pysort::sort(&mut sorted, |a, b| {
        if a.pid != b.pid {
            a.pid < b.pid
        } else {
            a.at != b.at && a.at < b.at
        }
    });
    let mut longest: Vec<(i64, Streak)> = Vec::new();
    let mut streak: HashMap<i64, Streak> = HashMap::new();
    for p in sorted {
        if p.pct > limit {
            let now = streak.entry(p.pid).or_insert_with(|| fresh(p.kind));
            now.seconds += p.seconds;
            now.pcts.push(p.pct);
            let best = longest
                .iter()
                .find(|(pid, _)| *pid == p.pid)
                .map_or(0.0, |(_, s)| s.seconds);
            if now.seconds > sustain && now.seconds > best {
                let copy = Streak {
                    kind: now.kind,
                    seconds: now.seconds,
                    pcts: now.pcts.clone(),
                };
                match longest.iter_mut().find(|(pid, _)| *pid == p.pid) {
                    Some(slot) => slot.1 = copy,
                    None => longest.push((p.pid, copy)),
                }
            }
        } else {
            streak.insert(p.pid, fresh(p.kind));
        }
    }
    longest
        .into_iter()
        .map(|(pid, s)| Runaway {
            pid,
            kind: s.kind,
            seconds: py::round_whole(s.seconds),
            median_pct: py::round_to(py::median(&s.pcts).unwrap_or(0.0), 1),
        })
        .collect()
}

/// How long, how many processes, and each kind's share of a core (median, 95th percentile, most).
pub fn summary(samples: &[Sample], points: &[Point]) -> Value {
    let mut by_kind = Value::Map(Default::default());
    let kinds: BTreeSet<&str> = points.iter().map(|p| p.kind).collect();
    for kind in kinds {
        // the kind's share in each interval: its processes together
        let mut per_interval: Vec<(u64, f64)> = Vec::new();
        for p in points.iter().filter(|p| p.kind == kind) {
            match per_interval.iter_mut().find(|(at, _)| *at == p.at.to_bits()) {
                Some(slot) => slot.1 += p.pct,
                None => per_interval.push((p.at.to_bits(), 0.0 + p.pct)),
            }
        }
        let values: Vec<f64> = per_interval.into_iter().map(|(_, v)| v).collect();
        let values = thoron_common::python::sorted(&values);
        let n = values.len();
        let p95 = values[(n - 1).min((n as f64 * 0.95) as usize)];
        by_kind.set(
            kind,
            crate::dict! {
                "median_pct" => py::round_to(py::median(&values).unwrap_or(0.0), 1),
                "p95_pct" => py::round_to(p95, 1),
                "most_pct" => py::round_to(values[n - 1], 1),
            },
        );
    }
    let counts: Vec<usize> = samples.iter().map(|s| s.rows.len()).collect();
    let minutes = match (samples.first(), samples.last()) {
        (Some(first), Some(last)) if samples.len() > 1 => {
            Value::Float(py::round_to((last.t - first.t) as f64 / 6e8, 1))
        }
        _ => Value::int(0),
    };
    let processes = match (counts.iter().min(), counts.iter().max()) {
        (Some(fewest), Some(most)) => crate::dict! {"fewest" => *fewest, "most" => *most},
        _ => Value::Map(Default::default()),
    };
    crate::dict! {
        "minutes" => minutes,
        "samples" => samples.len(),
        "processes" => processes,
        "kinds" => by_kind,
    }
}

/// The folder as the sampler compares programs' paths with it: its path with exactly one `\` at the end (a folder
/// given with `\` at its end counts once).
pub fn folder_prefix(browser_dir: &str) -> String {
    format!("{}\\", browser_dir.trim_end_matches('\\'))
}

/// A letter as a match without regard to case sees it: its lower case where that is one letter.
fn lower(c: char) -> char {
    let mut low = c.to_lowercase();
    match (low.next(), low.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// The kind a command line names, as `-match '--type=([a-z-]+)'` (without regard to case) found it: the letters
/// and `-` after the first `--type=` that has any; "browser" for a command line without one (or none at all).
pub fn raw_kind(command_line: Option<&str>) -> String {
    let Some(text) = command_line else {
        return "browser".into();
    };
    let chars: Vec<char> = text.chars().collect();
    let wanted: Vec<char> = "--type=".chars().collect();
    let in_class = |c: char| matches!(lower(c), 'a'..='z' | '-');
    for start in 0..chars.len() {
        let rest = &chars[start..];
        if rest.len() > wanted.len()
            && rest.iter().zip(&wanted).all(|(c, w)| lower(*c) == *w)
            && in_class(rest[wanted.len()])
        {
            return rest[wanted.len()..].iter().take_while(|c| in_class(**c)).collect();
        }
    }
    "browser".into()
}

/// The processes of a sample: every one whose program lies in the folder (`prefix`, from [`folder_prefix`],
/// compared without regard to case), with its id, kind, processor time (kernel and user, in 100 ns) and working
/// set, in WMI's order.
pub fn rows_of(processes: &[win32_process::Process], prefix: &str) -> Vec<Row> {
    processes
        .iter()
        .filter(|p| {
            p.executable_path
                .as_deref()
                .is_some_and(|path| !path.is_empty() && starts_with_ignore_case(path, prefix))
        })
        .map(|p| Row {
            pid: i64::from(p.process_id),
            kind: raw_kind(p.command_line.as_deref()),
            cpu: (p.kernel_mode_time as i64).wrapping_add(p.user_mode_time as i64),
            ws: p.working_set_size as i64,
        })
        .collect()
}

/// .NET's `[DateTime]::UtcNow.Ticks`: 100 ns since 0001-01-01, from the system's precise clock.
pub fn now_ticks() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(after) => UNIX_EPOCH_TICKS + (after.as_nanos() / 100) as i64,
        Err(before) => UNIX_EPOCH_TICKS - (before.duration().as_nanos() / 100) as i64,
    }
}

/// The wait between two samples: `interval` seconds, none for one outside 0 to [`MOST_INTERVAL`] (which the
/// sampler could not wait for, and said so each time).
pub fn wait_between(interval: i64) -> Option<Duration> {
    (0..=MOST_INTERVAL)
        .contains(&interval)
        .then(|| Duration::from_secs(interval as u64))
}

/// One sample of the folder's processes: when, and the processes WMI lists. When WMI cannot list them the sample
/// has none, and why is said on stderr.
fn sample(prefix: &str) -> Result<Sample, win32_process::Error> {
    let t = now_ticks();
    let rows = match win32_process::list(None) {
        Ok(found) => rows_of(&found, prefix),
        Err(win32_process::Error::NotWindows) => return Err(win32_process::Error::NotWindows),
        Err(e) => {
            eprintln!("{PROG}: {e}");
            Vec::new()
        }
    };
    Ok(Sample { t, rows })
}

/// Samples the processes of `browser_dir` every `interval` seconds for `minutes`.
pub fn trace(browser_dir: &Path, minutes: f64, interval: i64) -> Result<Vec<Sample>, Crash> {
    let prefix = folder_prefix(&browser_dir.to_string_lossy());
    // when to stop: never for NaN or a time too far off, at the first sample for none
    let span = minutes * 60.0;
    let end = if span.is_nan() {
        None
    } else if span <= 0.0 {
        Some(Instant::now())
    } else {
        Duration::try_from_secs_f64(span)
            .ok()
            .and_then(|d| Instant::now().checked_add(d))
    };
    let mut samples = Vec::new();
    loop {
        match sample(&prefix) {
            Ok(one) => samples.push(one),
            // elsewhere the trace ends as it did when no PowerShell could be started for it
            Err(_) => {
                let missing = std::io::Error::from_raw_os_error(2);
                return Err(crate::process::not_started("powershell.exe".as_ref(), &missing));
            }
        }
        if end.is_some_and(|end| Instant::now() >= end) {
            return Ok(samples);
        }
        match wait_between(interval) {
            Some(wait) => std::thread::sleep(wait),
            None => eprintln!("{PROG}: --interval {interval} is not 0 to {MOST_INTERVAL} seconds: no wait"),
        }
    }
}

/// The points as CSV: at, pid, kind, pct, seconds, lines ended by CRLF.
pub fn csv(points: &[Point]) -> String {
    let field = |text: String| -> String {
        if text.contains([',', '"', '\r', '\n']) {
            format!("\"{}\"", text.replace('"', "\"\""))
        } else {
            text
        }
    };
    let mut out = String::from("at,pid,kind,pct,seconds\r\n");
    for p in points {
        let fields = [
            float_repr(py::round_to(p.at, 1)),
            p.pid.to_string(),
            p.kind.to_string(),
            float_repr(py::round_to(p.pct, 2)),
            float_repr(p.seconds),
        ];
        out.push_str(&fields.map(field).join(","));
        out.push_str("\r\n");
    }
    out
}

/// The runaways as the report lists them.
pub fn runaways_value(found: &[Runaway]) -> Value {
    Value::List(
        found
            .iter()
            .map(|r| {
                crate::dict! {
                    "pid" => r.pid,
                    "kind" => r.kind,
                    "seconds" => r.seconds,
                    "median_pct" => r.median_pct,
                }
            })
            .collect(),
    )
}

/// The program: its command line, the trace, the report and the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--browser-dir")
                .required()
                .help("the folder the browser's programs are in"),
            Opt::value("--minutes").float(),
            Opt::value("--interval").help("seconds between samples").int(),
            Opt::value("--limit")
                .help("percent of one core a process may use for long")
                .float(),
            Opt::value("--sustain")
                .help("seconds above --limit that make a runaway")
                .float(),
            Opt::value("--csv"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let browser_dir = thoron_common::paths::resolve(&py::path(a.get("browser_dir").unwrap_or_default()));
    let minutes = a.float("minutes").unwrap_or(60.0);
    let interval = a.int("interval").unwrap_or(5);
    let limit = a.float("limit").unwrap_or(50.0);
    let sustain = a.float("sustain").unwrap_or(120.0);
    let samples = match trace(&browser_dir, minutes, interval) {
        Ok(samples) => samples,
        Err(crash) => return crashed(crash, err),
    };
    if samples.len() < 2 {
        let _ = writeln!(out, "CPU TRACE: FAILED (no process of that folder ran)");
        return 1;
    }
    let points = usage(&samples);
    if let Some(file) = a.get("csv") {
        let file = py::path(file);
        if let Err(e) = std::fs::write(&file, csv(&points)) {
            return crashed(py::ReadError::Os(py::os_error(&e, &file)).crash(), err);
        }
    }
    let mut result = summary(&samples, &points);
    let found = runaways(&points, limit, sustain);
    result.set("runaways", runaways_value(&found));
    let _ = writeln!(out, "{}", pyjson::dumps(&result, Style::default().indent(1)));
    let _ = writeln!(
        out,
        "CPU TRACE: {} ({} runaway(s) above {} % of a core for over {} s)",
        if found.is_empty() { "PASSED" } else { "FAILED" },
        found.len(),
        format_g(limit),
        format_g(sustain)
    );
    u8::from(!found.is_empty())
}
