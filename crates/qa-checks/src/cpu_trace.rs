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
//! Windows only (it reads the processes through CIM).
//!
//! ```text
//! thoron-cpu-trace --browser-dir <folder of thoron.exe> --minutes 60 [--interval 5]
//!     [--limit 50] [--sustain 120] [--csv <file>]
//! ```
//!
//! This is the Rust program that replaced `tools/qa/cpu_trace.py`.

use crate::py::{self, float_repr, format_g, Crash};
use crate::values::num;
use crate::{crashed, stop};
use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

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

/// Every process whose program lies in THORON_DIR: its id, kind (from --type=), processor time in 100 ns and
/// working set, one JSON line per sample.
pub const SAMPLE: &str = r"
$dir = $env:THORON_DIR.TrimEnd('\') + '\'
while ($true) {
  $now = [DateTime]::UtcNow.Ticks
  $rows = @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -and $_.ExecutablePath.StartsWith($dir, [StringComparison]::OrdinalIgnoreCase) } |
    ForEach-Object {
      $kind = 'browser'
      if ($_.CommandLine -match '--type=([a-z-]+)') { $kind = $Matches[1] }
      @{ pid = [int]$_.ProcessId; kind = $kind; cpu = [int64]$_.KernelModeTime + [int64]$_.UserModeTime;
         ws = [int64]$_.WorkingSetSize } })
  [Console]::Out.WriteLine((ConvertTo-Json -Compress -Depth 3 -InputObject @{ t = $now; rows = $rows }))
  [Console]::Out.Flush()
  Start-Sleep -Seconds ([int]$env:THORON_INTERVAL)
}
";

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
    let mut by_kind = Value::Map(Vec::new());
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
        _ => Value::Map(Vec::new()),
    };
    crate::dict! {
        "minutes" => minutes,
        "samples" => samples.len(),
        "processes" => processes,
        "kinds" => by_kind,
    }
}

fn type_error(what: &str, value: &Value) -> Crash {
    Crash(format!("TypeError: {what}: not {}", value.type_name()))
}

fn int_of(row: &Value, key: &str) -> Result<i64, Crash> {
    match row.get(key) {
        Some(n @ Value::Int(_)) => n.as_int().ok_or_else(|| type_error(key, n)),
        Some(other) => Err(type_error(key, other)),
        None => Err(Crash(format!("KeyError: {}", py::repr(key)))),
    }
}

/// A sample as the PowerShell script prints it: `rows` one object when there is one process, none when none.
pub fn sample_of(value: &Value) -> Result<Sample, Crash> {
    let d = value;
    if !d.is_map() {
        return Err(Crash(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            value.type_name()
        )));
    }
    let t = int_of(d, "t")?;
    let rows = match d.get("rows") {
        Some(v) if !v.truthy() => Vec::new(),
        None => Vec::new(),
        Some(Value::List(items)) => items.clone(),
        Some(other) => vec![other.clone()],
    };
    let rows = rows
        .iter()
        .map(|row| {
            if !row.is_map() {
                return Err(type_error("row", row));
            }
            let kind = match row.get("kind") {
                Some(Value::Str(kind)) => kind.to_string_lossy(),
                Some(other) => return Err(type_error("kind", other)),
                None => return Err(Crash("KeyError: 'kind'".into())),
            };
            Ok(Row {
                pid: int_of(row, "pid")?,
                kind,
                cpu: int_of(row, "cpu")?,
                ws: row.get("ws").and_then(num).map_or(0, |n| n.f64() as i64),
            })
        })
        .collect::<Result<Vec<_>, Crash>>()?;
    Ok(Sample { t, rows })
}

/// Samples the processes of `browser_dir` every `interval` seconds for `minutes`.
pub fn trace(browser_dir: &Path, minutes: f64, interval: i64) -> Result<Vec<Sample>, Crash> {
    let program = "powershell.exe";
    let mut child = Command::new(program)
        .args(["-NoProfile", "-Command", SAMPLE])
        .env("THORON_DIR", browser_dir)
        .env("THORON_INTERVAL", interval.to_string())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|err| crate::process::not_started(program.as_ref(), &err))?;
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
    let found = (|| -> Result<(), Crash> {
        let Some(stdout) = child.stdout.take() else {
            return Ok(());
        };
        let mut lines = BufReader::new(stdout);
        let mut raw = Vec::new();
        loop {
            raw.clear();
            match lines.read_until(b'\n', &mut raw) {
                Ok(0) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
            let text = crate::process::text(&raw);
            let line = py::strip(&text);
            if !line.starts_with('{') {
                continue;
            }
            let value = pyjson::loads(line).map_err(|e| Crash(format!("{}: {e}", e.qualified_name())))?;
            samples.push(sample_of(&value)?);
            if end.is_some_and(|end| Instant::now() >= end) {
                return Ok(());
            }
        }
    })();
    let _ = child.kill();
    let _ = child.wait();
    found.map(|()| samples)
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
