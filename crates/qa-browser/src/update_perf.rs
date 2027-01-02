// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser update-perf`: before-and-after release speed comparison (ROADMAP Q.9).
//!
//! Compares a new Thoron release against the one before it on the same PC using the Q.1 suite:
//! - Online suites (`thoron-qa-browser online-bench`): Speedometer 3.0, JetStream 2.1, MotionMark 1.3.1.
//! - Offline harness (`thoron-qa bench --profiles`): 1-profile and 4-profile start-up, 1-tab and 20-tab memory,
//!   and idle CPU.
//!
//! Two subcommands:
//! - `report`: builds a Markdown report, crisp SVG comparison charts, and a normalized JSON summary from saved
//!   Q.1 JSON files.
//! - `run`: runs the offline and (unless `--offline-only`) interleaved online suites on both browsers, then writes
//!   the report and charts in one step.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::bench;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::online_bench;

pub const DOC: &str = "\
Before-and-after release speed comparison (ROADMAP Q.9).

Two subcommands:
    report   Build the Markdown report, SVG charts and comparison JSON from saved Q.1 JSON files.
    run      Measure two browser binaries on this PC (offline + interleaved online suites) and write the report.

Run `thoron-qa-browser update-perf report -h` or `thoron-qa-browser update-perf run -h` for options.";

pub const REPORT_DOC: &str = "\
Build a before-and-after performance report and SVG charts (ROADMAP Q.9) from Q.1 JSON results.

    thoron-qa-browser update-perf report
        --before-offline before.json --after-offline after.json
        [--before-online before-online.json --after-online after-online.json]
        [--before-label \"Thoron 0.1.1\"] [--after-label \"Thoron 0.1.2\"]
        [--date YYYY-MM-DD] [--notes why.md] --out docs/perf/2026-12-11-0.1.1-to-0.1.2.md";

pub const RUN_DOC: &str = "\
Measure two browser binaries on the same PC with the Q.1 suite and write the Q.9 report and SVG charts.

Online suites run in interleaved pairs (before, after, after, before) so background load hits both sides alike.
Pass --offline-only to skip browserbench.org and measure only start-up, memory and idle CPU.

    thoron-qa-browser update-perf run
        --before <old thoron.exe> --after <new thoron.exe>
        --before-label \"Thoron 0.1.1\" --after-label \"Thoron 0.1.2\"
        --work <scratch dir> --out docs/perf/2026-12-11-0.1.1-to-0.1.2.md
        [--offline-only] [--runs 5] [--startup-runs 30] [--online-runs 4]
        [--series 3] [--warmup 1] [--date YYYY-MM-DD] [--notes why.md]";

/// Specification for one Q.1 metric.
#[derive(Clone, Copy, Debug)]
pub struct MetricSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub decimals: usize,
    pub higher_is_better: bool,
    /// Q.3 release-gate thresholds (share_pct, min_amount) for lower-is-better measures.
    pub gate: Option<(f64, f64)>,
    /// Absolute floor below which a difference is treated as noise (e.g. 0.1 percentage points for idle CPU).
    pub noise_floor: f64,
}

pub const ONLINE_METRICS: [MetricSpec; 3] = [
    MetricSpec {
        key: "speedometer3",
        label: "Speedometer 3.0",
        unit: "runs/min",
        decimals: 1,
        higher_is_better: true,
        gate: None,
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "jetstream2",
        label: "JetStream 2.1",
        unit: "score",
        decimals: 1,
        higher_is_better: true,
        gate: None,
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "motionmark",
        label: "MotionMark 1.3.1",
        unit: "score",
        decimals: 1,
        higher_is_better: true,
        gate: None,
        noise_floor: 0.0,
    },
];

pub const OFFLINE_METRICS: [MetricSpec; 6] = [
    MetricSpec {
        key: "startup_ms",
        label: "Start-up (1 profile)",
        unit: "ms",
        decimals: 1,
        higher_is_better: false,
        gate: Some((10.0, 30.0)),
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "startup_4_profiles_ms",
        label: "Start-up (4 profiles)",
        unit: "ms",
        decimals: 1,
        higher_is_better: false,
        gate: None,
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "startup_4_profile_windows_ms",
        label: "Start-up (4 profile windows)",
        unit: "ms",
        decimals: 1,
        higher_is_better: false,
        gate: None,
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "memory_1_tab_mb",
        label: "Memory (1 tab)",
        unit: "MB",
        decimals: 1,
        higher_is_better: false,
        gate: Some((10.0, 20.0)),
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "memory_20_tabs_mb",
        label: "Memory (20 tabs)",
        unit: "MB",
        decimals: 1,
        higher_is_better: false,
        gate: Some((10.0, 50.0)),
        noise_floor: 0.0,
    },
    MetricSpec {
        key: "idle_cpu_pct",
        label: "Idle CPU",
        unit: "%",
        decimals: 2,
        higher_is_better: false,
        gate: Some((50.0, 0.5)),
        noise_floor: 0.1,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Faster,
    Slower,
    WithinNoise,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Verdict::Faster => "faster",
            Verdict::Slower => "slower",
            Verdict::WithinNoise => "within noise",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    pub key: &'static str,
    pub label: &'static str,
    pub unit: &'static str,
    pub decimals: usize,
    pub higher_is_better: bool,
    pub before: f64,
    pub after: f64,
    pub before_spread_pct: Option<f64>,
    pub after_spread_pct: Option<f64>,
    pub delta: f64,
    pub change_pct: Option<f64>,
    pub verdict: Verdict,
    pub gate_regression: bool,
}

#[derive(Clone, Debug)]
pub struct ReportData {
    pub before_label: String,
    pub after_label: String,
    pub date: String,
    pub online: Vec<Comparison>,
    pub offline: Vec<Comparison>,
    pub notes: Option<String>,
}

pub struct ReportOptions {
    pub before_offline: Option<PathBuf>,
    pub after_offline: Option<PathBuf>,
    pub before_online: Option<PathBuf>,
    pub after_online: Option<PathBuf>,
    pub before_label: Option<String>,
    pub after_label: Option<String>,
    pub date: Option<String>,
    pub notes: Option<PathBuf>,
    pub out: PathBuf,
}

pub struct RunOptions {
    pub before: PathBuf,
    pub after: PathBuf,
    pub before_label: String,
    pub after_label: String,
    pub work: PathBuf,
    pub out: PathBuf,
    pub offline_only: bool,
    pub runs: i64,
    pub startup_runs: i64,
    pub online_runs: i64,
    pub series: i64,
    pub warmup: i64,
    pub date: Option<String>,
    pub notes: Option<PathBuf>,
}

/// Injectable execution seam so `run` can be unit-tested without launching a real browser.
#[allow(clippy::type_complexity)]
pub struct Runner {
    pub run_offline: Box<dyn Fn(&bench::Options, &mut dyn Write, &mut dyn Write) -> u8>,
    pub run_online_suite: Box<dyn Fn(&Path, &str, &Path) -> Result<f64>>,
}

impl Default for Runner {
    fn default() -> Runner {
        Runner {
            run_offline: Box::new(|opts, out, err| bench::main(&bench::Env::default(), opts, out, err)),
            run_online_suite: Box::new(online_bench::run_suite),
        }
    }
}

/// Today's date in UTC as `YYYY-MM-DD`, using civil-date arithmetic (no external time crate).
pub fn utc_today() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_utc_date(secs)
}

/// Converts a Unix timestamp (seconds) to `YYYY-MM-DD` in UTC.
pub fn format_utc_date(secs: i64) -> String {
    // Howard Hinnant's civil_from_days algorithm.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!("{year:04}-{m:02}-{d:02}")
}

fn valid_date(date: &str) -> bool {
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

/// Strips long dashes (em/en) per house style so generated reports and charts never emit them.
pub fn clean_dashes(text: &str) -> String {
    text.replace(['\u{2013}', '\u{2014}'], "-")
}

fn as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Float(f) if f.is_finite() => Some(*f),
        Value::Int(i) => i.parse::<f64>().ok().filter(|f| f.is_finite()),
        Value::Str(s) => s.to_string_lossy().trim().parse::<f64>().ok().filter(|f| f.is_finite()),
        _ => None,
    }
}

fn spread_of(entry: &Value) -> Option<f64> {
    let (value, defined) = match entry.get("series_spread_pct") {
        Some(series) => (Some(series), entry.get("series_spread_defined")),
        None => (entry.get("spread_pct"), entry.get("spread_defined")),
    };
    let pct = value.and_then(as_f64).unwrap_or(0.0).max(0.0);
    (pct != 0.0 || defined.and_then(Value::as_bool) != Some(false)).then_some(pct)
}

fn read_json(path: &Path) -> Result<Value> {
    let text = files::read_text(path)?;
    let value = py::loads(&text)?;
    if !value.is_map() {
        return Err(Error::Value(format!("{} must hold a JSON object", path.display())));
    }
    // a result of `bench --setting` or `online-bench --setting` (the key at all, null too, as the perf gate reads it)
    if let Some(setting) = value.get("setting") {
        let name = setting
            .get("name")
            .map(|n| format!(" {}", n.py_str()))
            .unwrap_or_default();
        return Err(Error::Value(format!(
            "{} was measured with a setting under test{name}: the release's speed report compares the builds as \
             they ship, measure them without --setting",
            path.display()
        )));
    }
    Ok(value)
}

fn label_from(value: Option<&Value>, fallback: &str) -> String {
    let raw = value
        .and_then(|v| v.get("browser"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    clean_dashes(raw)
}

/// Compares one metric between `before` and `after` JSON summaries.
pub fn compare_metric(spec: MetricSpec, before_doc: &Value, after_doc: &Value) -> Option<Comparison> {
    let b_entry = before_doc.get(spec.key)?;
    let a_entry = after_doc.get(spec.key)?;
    let before = b_entry.get("median").and_then(as_f64)?;
    let after = a_entry.get("median").and_then(as_f64)?;
    let before_spread_pct = spread_of(b_entry);
    let after_spread_pct = spread_of(a_entry);
    let larger_spread = before_spread_pct.unwrap_or(0.0).max(after_spread_pct.unwrap_or(0.0));

    let delta = after - before;
    let change_pct = if before > 0.0 {
        Some(py::round(delta / before * 100.0, 1))
    } else {
        None
    };

    // Noise band: the larger measured spread (at least 3% of the baseline so tiny jitters are not overclaimed),
    // or the metric's absolute floor (0.1 points for idle CPU near zero).
    let rel_band = (larger_spread.max(3.0) / 100.0) * before.abs();
    let band = rel_band.max(spec.noise_floor);

    let verdict = if delta.abs() <= band {
        Verdict::WithinNoise
    } else if spec.higher_is_better {
        if delta > 0.0 {
            Verdict::Faster
        } else {
            Verdict::Slower
        }
    } else if delta < 0.0 {
        Verdict::Faster
    } else {
        Verdict::Slower
    };

    // Exact Q.3 perf-gate rule (crates/release/src/perf_gate.rs).
    let gate_regression = if let Some((share, amount)) = spec.gate {
        let rise = after - before;
        let gate_noise = 2.0 * larger_spread / 100.0 * before;
        let over_share = before <= 0.0 || rise / before * 100.0 > share;
        rise > amount && over_share && rise > gate_noise
    } else {
        false
    };

    Some(Comparison {
        key: spec.key,
        label: spec.label,
        unit: spec.unit,
        decimals: spec.decimals,
        higher_is_better: spec.higher_is_better,
        before,
        after,
        before_spread_pct,
        after_spread_pct,
        delta,
        change_pct,
        verdict,
        gate_regression,
    })
}

/// Inputs for [`build_report_data`].
pub struct ReportInputs<'a> {
    pub before_offline: Option<&'a Value>,
    pub after_offline: Option<&'a Value>,
    pub before_online: Option<&'a Value>,
    pub after_online: Option<&'a Value>,
    pub before_label: Option<&'a str>,
    pub after_label: Option<&'a str>,
    pub date: String,
    pub notes: Option<String>,
}

/// Builds comparison data from optional offline and online JSON documents.
pub fn build_report_data(input: ReportInputs<'_>) -> Result<ReportData> {
    let online = match (input.before_online, input.after_online) {
        (Some(b), Some(a)) => ONLINE_METRICS
            .iter()
            .filter_map(|&spec| compare_metric(spec, b, a))
            .collect(),
        _ => Vec::new(),
    };
    let offline = match (input.before_offline, input.after_offline) {
        (Some(b), Some(a)) => OFFLINE_METRICS
            .iter()
            .filter_map(|&spec| compare_metric(spec, b, a))
            .collect(),
        _ => Vec::new(),
    };
    if online.is_empty() && offline.is_empty() {
        return Err(Error::Bench(
            "no matching Q.1 measures found in the given JSON files".into(),
        ));
    }
    let before_name = match input.before_label.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => clean_dashes(s),
        None => label_from(input.before_offline.or(input.before_online), "Before"),
    };
    let after_name = match input.after_label.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => clean_dashes(s),
        None => label_from(input.after_offline.or(input.after_online), "After"),
    };
    Ok(ReportData {
        before_label: before_name,
        after_label: after_name,
        date: input.date,
        online,
        offline,
        notes: input.notes.map(|n| clean_dashes(n.trim())).filter(|n| !n.is_empty()),
    })
}

fn fmt_val(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}

fn fmt_change(c: &Comparison) -> String {
    let sign = if c.delta > 0.0 { "+" } else { "" };
    let abs_delta = format!("{sign}{} {}", fmt_val(c.delta, c.decimals), c.unit);
    match c.change_pct {
        Some(pct) => {
            let psign = if pct > 0.0 { "+" } else { "" };
            format!("{psign}{pct:.1}% ({abs_delta})")
        }
        None => abs_delta,
    }
}

fn fmt_pill(c: &Comparison) -> String {
    if c.verdict == Verdict::WithinNoise {
        return "within noise".to_string();
    }
    match c.change_pct {
        Some(pct) => {
            let psign = if pct > 0.0 { "+" } else { "" };
            format!("{psign}{pct:.1}% {}", c.verdict.as_str())
        }
        None => {
            let sign = if c.delta > 0.0 { "+" } else { "" };
            format!(
                "{sign}{} {} {}",
                fmt_val(c.delta, c.decimals),
                c.unit,
                c.verdict.as_str()
            )
        }
    }
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders a crisp, self-contained grouped horizontal bar chart SVG for one section (online or offline).
pub fn render_chart_svg(
    title: &str,
    subtitle: &str,
    before_label: &str,
    after_label: &str,
    rows: &[Comparison],
) -> String {
    let width = 760usize;
    let header_h = 84usize;
    let row_h = 62usize;
    let footer_h = 20usize;
    let height = header_h + rows.len() * row_h + footer_h;

    let label_x = 24usize;
    let bar_x = 216usize;
    let bar_max_w = 270.0_f64;
    let pill_x = 610usize;
    let pill_w = 126usize;

    let mut svg = String::new();
    svg.push_str(&format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" \
         viewBox=\"0 0 {width} {height}\" role=\"img\" aria-label=\"{}\">\n",
        xml_escape(title)
    ));
    svg.push_str(
        "  <style>\n\
         \x20   .bg { fill: #ffffff; stroke: #d0d7de; stroke-width: 1; }\n\
         \x20   .title { font: 700 16px -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; fill: #0f172a; }\n\
         \x20   .sub { font: 400 12px -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; fill: #475569; }\n\
         \x20   .label { font: 600 13px -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; fill: #1e293b; }\n\
         \x20   .val { font: 500 11.5px ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; fill: #334155; }\n\
         \x20   .legend { font: 500 12px -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; fill: #334155; }\n\
         \x20   .pill-text { font: 600 11px -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif; }\n\
         \x20   .divider { stroke: #e2e8f0; stroke-width: 1; }\n\
         \x20   .track { fill: #f1f5f9; }\n\
         \x20   .bar-before { fill: #94a3b8; }\n\
         \x20   .bar-after { fill: #4338ca; }\n\
         \x20 </style>\n",
    );
    svg.push_str(&format!(
        "  <rect class=\"bg\" x=\"0.5\" y=\"0.5\" width=\"{}\" height=\"{}\" rx=\"10\"/>\n",
        width - 1,
        height - 1
    ));
    svg.push_str(&format!(
        "  <text class=\"title\" x=\"{label_x}\" y=\"30\">{}</text>\n",
        xml_escape(title)
    ));
    svg.push_str(&format!(
        "  <text class=\"sub\" x=\"{label_x}\" y=\"50\">{}</text>\n",
        xml_escape(subtitle)
    ));
    // Legend
    svg.push_str(&format!(
        "  <rect class=\"bar-before\" x=\"{label_x}\" y=\"62\" width=\"12\" height=\"10\" rx=\"2\"/>\n\
         \x20 <text class=\"legend\" x=\"{}\" y=\"71\">{}</text>\n",
        label_x + 18,
        xml_escape(before_label)
    ));
    let second_legend_x = 240usize;
    svg.push_str(&format!(
        "  <rect class=\"bar-after\" x=\"{second_legend_x}\" y=\"62\" width=\"12\" height=\"10\" rx=\"2\"/>\n\
         \x20 <text class=\"legend\" x=\"{}\" y=\"71\">{}</text>\n",
        second_legend_x + 18,
        xml_escape(after_label)
    ));

    for (idx, row) in rows.iter().enumerate() {
        let y = header_h + idx * row_h;
        svg.push_str(&format!(
            "  <line class=\"divider\" x1=\"{label_x}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>\n",
            width - label_x
        ));
        let scale_max = row.before.abs().max(row.after.abs());
        let bar_w = |v: f64| -> f64 {
            if scale_max <= 0.0 {
                4.0
            } else {
                ((v.abs() / scale_max) * bar_max_w).max(4.0)
            }
        };
        let bw = bar_w(row.before);
        let aw = bar_w(row.after);

        svg.push_str(&format!(
            "  <text class=\"label\" x=\"{label_x}\" y=\"{}\">{}</text>\n",
            y + 36,
            xml_escape(row.label)
        ));

        // Before bar
        let by = y + 12;
        svg.push_str(&format!(
            "  <rect class=\"track\" x=\"{bar_x}\" y=\"{by}\" width=\"{bar_max_w:.0}\" height=\"14\" rx=\"3\"/>\n\
             \x20 <rect class=\"bar-before\" x=\"{bar_x}\" y=\"{by}\" width=\"{bw:.1}\" height=\"14\" rx=\"3\"/>\n\
             \x20 <text class=\"val\" x=\"{}\" y=\"{}\">{} {}</text>\n",
            bar_x + bar_max_w as usize + 10,
            by + 11,
            fmt_val(row.before, row.decimals),
            xml_escape(row.unit)
        ));

        // After bar
        let ay = y + 32;
        svg.push_str(&format!(
            "  <rect class=\"track\" x=\"{bar_x}\" y=\"{ay}\" width=\"{bar_max_w:.0}\" height=\"14\" rx=\"3\"/>\n\
             \x20 <rect class=\"bar-after\" x=\"{bar_x}\" y=\"{ay}\" width=\"{aw:.1}\" height=\"14\" rx=\"3\"/>\n\
             \x20 <text class=\"val\" x=\"{}\" y=\"{}\">{} {}</text>\n",
            bar_x + bar_max_w as usize + 10,
            ay + 11,
            fmt_val(row.after, row.decimals),
            xml_escape(row.unit)
        ));

        // Status pill
        let (pill_bg, pill_fg) = match (row.verdict, row.gate_regression) {
            (_, true) => ("#fee2e2", "#991b1b"),
            (Verdict::Faster, false) => ("#dcfce7", "#166534"),
            (Verdict::Slower, false) => ("#fef3c7", "#92400e"),
            (Verdict::WithinNoise, false) => ("#f1f5f9", "#475569"),
        };
        let pill_text = if row.gate_regression {
            format!("{} (gate)", fmt_pill(row))
        } else {
            fmt_pill(row)
        };
        let py_top = y + 20;
        svg.push_str(&format!(
            "  <rect x=\"{pill_x}\" y=\"{py_top}\" width=\"{pill_w}\" height=\"22\" rx=\"11\" fill=\"{pill_bg}\"/>\n\
             \x20 <text class=\"pill-text\" x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{pill_fg}\">{}</text>\n",
            pill_x + pill_w / 2,
            py_top + 15,
            xml_escape(&pill_text)
        ));
    }

    svg.push_str("</svg>\n");
    svg
}

/// Summary bullets suitable for both the report's `## Summary` section and the release notes.
pub fn summary_lines(data: &ReportData) -> Vec<String> {
    let all: Vec<&Comparison> = data.online.iter().chain(&data.offline).collect();
    let faster: Vec<String> = all
        .iter()
        .filter(|c| c.verdict == Verdict::Faster)
        .map(|c| format!("{} ({})", c.label, fmt_change(c)))
        .collect();
    let slower: Vec<String> = all
        .iter()
        .filter(|c| c.verdict == Verdict::Slower)
        .map(|c| format!("{} ({})", c.label, fmt_change(c)))
        .collect();
    let steady: Vec<&str> = all
        .iter()
        .filter(|c| c.verdict == Verdict::WithinNoise)
        .map(|c| c.label)
        .collect();
    let regressions: Vec<&str> = all.iter().filter(|c| c.gate_regression).map(|c| c.label).collect();

    let mut lines = Vec::new();
    if !faster.is_empty() {
        lines.push(format!("Faster or lower: {}.", faster.join("; ")));
    }
    if !slower.is_empty() {
        lines.push(format!("Slower or higher: {}.", slower.join("; ")));
    }
    if !steady.is_empty() {
        lines.push(format!("Within measurement noise: {}.", steady.join(", ")));
    }
    if regressions.is_empty() {
        lines.push("Release performance gate (Q.3): no regression.".to_string());
    } else {
        lines.push(format!(
            "Release performance gate (Q.3): regression flagged in {} (needs investigation or an entry in docs/perf/EXPLAINED.md).",
            regressions.join(", ")
        ));
    }
    lines
}

/// Serializes the normalized comparison data to JSON for archiving alongside the charts.
pub fn comparison_json(data: &ReportData) -> Value {
    let to_entry = |c: &Comparison| -> Value {
        let mut m = Map::new();
        m.insert("key".into(), json!(c.key));
        m.insert("label".into(), json!(c.label));
        m.insert("unit".into(), json!(c.unit));
        m.insert("higher_is_better".into(), json!(c.higher_is_better));
        m.insert("before".into(), json!(py::round(c.before, c.decimals)));
        m.insert("after".into(), json!(py::round(c.after, c.decimals)));
        for (side, spread) in [("before", c.before_spread_pct), ("after", c.after_spread_pct)] {
            m.insert(
                format!("{side}_spread_pct").into(),
                json!(py::round(spread.unwrap_or(0.0), 1)),
            );
            if spread.is_none() {
                m.insert(format!("{side}_spread_defined").into(), json!(false));
            }
        }
        m.insert("delta".into(), json!(py::round(c.delta, c.decimals)));
        match c.change_pct {
            Some(pct) => {
                m.insert("change_pct".into(), json!(pct));
            }
            None => {
                m.insert("change_pct".into(), Value::Null);
            }
        }
        m.insert("verdict".into(), json!(c.verdict.as_str()));
        m.insert("gate_regression".into(), json!(c.gate_regression));
        Value::Map(m)
    };
    let mut root = Map::new();
    root.insert("before".into(), json!(data.before_label));
    root.insert("after".into(), json!(data.after_label));
    root.insert("date".into(), json!(data.date));
    root.insert("online".into(), Value::List(data.online.iter().map(to_entry).collect()));
    root.insert(
        "offline".into(),
        Value::List(data.offline.iter().map(to_entry).collect()),
    );
    Value::Map(root)
}

fn push_table(out: &mut String, heading: &str, before_label: &str, after_label: &str, rows: &[Comparison]) {
    let spread = |pct: Option<f64>| pct.map_or_else(|| "n/a".to_string(), |v| format!("{v:.1}%"));
    out.push_str(&format!(
        "| {heading} | {before_label} | {after_label} | Change | Spread (before / after) | Result |\n"
    ));
    out.push_str("|---|---:|---:|---:|---:|---|\n");
    for c in rows {
        let status = if c.gate_regression {
            format!("{} (Q.3 gate)", c.verdict.as_str())
        } else {
            c.verdict.as_str().to_string()
        };
        out.push_str(&format!(
            "| {} | {} {} | {} {} | {} | {} / {} | {} |\n",
            c.label,
            fmt_val(c.before, c.decimals),
            c.unit,
            fmt_val(c.after, c.decimals),
            c.unit,
            fmt_change(c),
            spread(c.before_spread_pct),
            spread(c.after_spread_pct),
            status
        ));
    }
}

/// Renders the Markdown report referencing charts and JSON inside `asset_dir_name/`.
pub fn render_markdown(data: &ReportData, asset_dir_name: &str) -> String {
    let mut md = String::new();
    md.push_str(&format!(
        "# {} against {} (ROADMAP Q.9), {}\n\n",
        data.after_label, data.before_label, data.date
    ));
    md.push_str(&format!(
        "Before-and-after speed test comparing **{}** against **{}** on the same PC with the Q.1 suite.\n\n",
        data.after_label, data.before_label
    ));

    md.push_str("## Summary\n\n");
    for line in summary_lines(data) {
        md.push_str(&format!("- {line}\n"));
    }
    md.push('\n');

    if !data.online.is_empty() {
        md.push_str("## Online suites\n\n");
        md.push_str("Measured in a visible window against browserbench.org. Higher is better.\n\n");
        md.push_str(&format!(
            "![Online suites: {} against {}]({asset_dir_name}/online-suites.svg)\n\n",
            data.after_label, data.before_label
        ));
        push_table(&mut md, "Suite", &data.before_label, &data.after_label, &data.online);
        md.push('\n');
    }

    if !data.offline.is_empty() {
        md.push_str("## Offline measures\n\n");
        md.push_str("Measured locally with `thoron-qa bench`. Lower is better.\n\n");
        md.push_str(&format!(
            "![Offline measures: {} against {}]({asset_dir_name}/offline-measures.svg)\n\n",
            data.after_label, data.before_label
        ));
        push_table(&mut md, "Measure", &data.before_label, &data.after_label, &data.offline);
        md.push('\n');
    }

    md.push_str("## Why\n\n");
    match &data.notes {
        Some(notes) => {
            md.push_str(notes);
            md.push_str("\n\n");
        }
        None => {
            md.push_str("No explanation note attached yet (pass `--notes <file>` to record what changed and why).\n\n");
        }
    }

    md.push_str("## Raw data\n\n");
    md.push_str(&format!(
        "The medians, spreads and verdicts are recorded in [comparison.json]({asset_dir_name}/comparison.json).\n"
    ));

    clean_dashes(&md)
}

/// Writes the Markdown report, SVG charts, and `comparison.json` to disk.
pub fn write_report_bundle(out_path: &Path, data: &ReportData) -> Result<Vec<PathBuf>> {
    let parent = out_path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }
    let stem = out_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::Value(format!("report file name is not valid UTF-8: {}", out_path.display())))?;
    let asset_dir = parent.join(stem);
    fs::create_dir_all(&asset_dir)?;

    let mut written = Vec::new();
    if !data.online.is_empty() {
        let svg = render_chart_svg(
            &format!("Online suites: {} against {}", data.after_label, data.before_label),
            "browserbench.org medians on the same PC (higher is better)",
            &data.before_label,
            &data.after_label,
            &data.online,
        );
        let path = asset_dir.join("online-suites.svg");
        files::write_text_newline(&path, &svg, "\n")?;
        written.push(path);
    }
    if !data.offline.is_empty() {
        let svg = render_chart_svg(
            &format!("Offline measures: {} against {}", data.after_label, data.before_label),
            "thoron-qa bench medians on the same PC (lower is better)",
            &data.before_label,
            &data.after_label,
            &data.offline,
        );
        let path = asset_dir.join("offline-measures.svg");
        files::write_text_newline(&path, &svg, "\n")?;
        written.push(path);
    }
    let json_path = asset_dir.join("comparison.json");
    let json_text = format!("{}\n", py::dumps_indent(&comparison_json(data), 2));
    files::write_text_newline(&json_path, &json_text, "\n")?;
    written.push(json_path);

    let markdown = render_markdown(data, stem);
    files::write_text_newline(out_path, &markdown, "\n")?;
    written.push(out_path.to_path_buf());
    Ok(written)
}

fn read_notes(path: &Path) -> Result<String> {
    let text = files::read_text(path)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(Error::Bench(format!(
            "{} is empty: leave --notes out when there is nothing to say",
            path.display()
        )));
    }
    Ok(trimmed.to_string())
}

/// Entry point for `thoron-qa-browser update-perf report`.
pub fn report_main(a: &ReportOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let result = (|| -> Result<Vec<PathBuf>> {
        if a.before_offline.is_some() != a.after_offline.is_some() {
            return Err(Error::Bench(
                "--before-offline and --after-offline must be given together".into(),
            ));
        }
        if a.before_online.is_some() != a.after_online.is_some() {
            return Err(Error::Bench(
                "--before-online and --after-online must be given together".into(),
            ));
        }
        if a.before_offline.is_none() && a.before_online.is_none() {
            return Err(Error::Bench(
                "give --before-offline/--after-offline, --before-online/--after-online, or both".into(),
            ));
        }
        let date = match &a.date {
            Some(d) => {
                if !valid_date(d) {
                    return Err(Error::Bench(format!("--date must be YYYY-MM-DD, got {d}")));
                }
                d.clone()
            }
            None => utc_today(),
        };
        let before_offline = a.before_offline.as_deref().map(read_json).transpose()?;
        let after_offline = a.after_offline.as_deref().map(read_json).transpose()?;
        let before_online = a.before_online.as_deref().map(read_json).transpose()?;
        let after_online = a.after_online.as_deref().map(read_json).transpose()?;
        let notes = a.notes.as_deref().map(read_notes).transpose()?;
        let data = build_report_data(ReportInputs {
            before_offline: before_offline.as_ref(),
            after_offline: after_offline.as_ref(),
            before_online: before_online.as_ref(),
            after_online: after_online.as_ref(),
            before_label: a.before_label.as_deref(),
            after_label: a.after_label.as_deref(),
            date,
            notes,
        })?;
        write_report_bundle(&a.out, &data)
    })();

    match result {
        Ok(paths) => {
            for p in &paths {
                let _ = writeln!(out, "wrote {}", p.display());
            }
            0
        }
        Err(e) => {
            let _ = writeln!(err, "update-perf: {e}");
            1
        }
    }
}

/// Runs online suites in interleaved order (before, after, after, before, ...) to cancel PC load drift.
fn run_interleaved_online(
    runner: &Runner,
    a: &RunOptions,
    work_before: &Path,
    work_after: &Path,
    out: &mut dyn Write,
) -> Result<(Value, Value, Vec<String>)> {
    let mut retried = Vec::new();
    let mut before_doc = Map::new();
    before_doc.insert("browser".into(), json!(a.before_label));
    let mut after_doc = Map::new();
    after_doc.insert("browser".into(), json!(a.after_label));

    for (suite_name, _) in &online_bench::SUITES {
        let mut before_vals = Vec::new();
        let mut after_vals = Vec::new();
        for round in 0..a.online_runs.max(1) {
            let before_first = round % 2 == 0;
            let order: [(&str, &Path, &Path, bool); 2] = if before_first {
                [
                    (&a.before_label, &a.before, work_before, true),
                    (&a.after_label, &a.after, work_after, false),
                ]
            } else {
                [
                    (&a.after_label, &a.after, work_after, false),
                    (&a.before_label, &a.before, work_before, true),
                ]
            };
            for (label, bin, work, is_before) in order {
                let score = match (runner.run_online_suite)(bin, suite_name, work) {
                    Ok(score) => score,
                    // the suites come from browserbench.org: a run that the network or the site stops is run
                    // again once, so one bad minute does not throw the whole report away
                    Err(e) => {
                        let line = format!("{suite_name} round {} ({label}): {e}; run again", round + 1);
                        let _ = writeln!(out, "{line}");
                        let _ = out.flush();
                        retried.push(line);
                        (runner.run_online_suite)(bin, suite_name, work)?
                    }
                };
                let _ = writeln!(
                    out,
                    "{suite_name} round {} ({label}): {}",
                    round + 1,
                    py::format_g(score)
                );
                let _ = out.flush();
                if is_before {
                    before_vals.push(score);
                } else {
                    after_vals.push(score);
                }
            }
        }
        before_doc.insert((*suite_name).into(), Value::Map(online_bench::summarise(&before_vals)));
        after_doc.insert((*suite_name).into(), Value::Map(online_bench::summarise(&after_vals)));
    }
    Ok((Value::Map(before_doc), Value::Map(after_doc), retried))
}

/// Entry point for `thoron-qa-browser update-perf run`.
pub fn run_main(runner: &Runner, a: &RunOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let result = (|| -> Result<Vec<PathBuf>> {
        let date = match &a.date {
            Some(d) => {
                if !valid_date(d) {
                    return Err(Error::Bench(format!("--date must be YYYY-MM-DD, got {d}")));
                }
                d.clone()
            }
            None => utc_today(),
        };
        if a.runs < 3 || a.startup_runs < 3 {
            return Err(Error::Bench(
                "--runs and --startup-runs must be at least 3 (thoron-qa bench requires at least 3 runs)".into(),
            ));
        }
        if a.series < 1 || a.warmup < 0 || (!a.offline_only && a.online_runs < 1) {
            return Err(Error::Bench(
                "--online-runs and --series must be positive; --warmup must be >= 0".into(),
            ));
        }
        // a flags file beside either browser would add switches to both halves of the report, unseen
        thoron_qa::setting::refuse_flags_files(&a.before)?;
        thoron_qa::setting::refuse_flags_files(&a.after)?;
        let mut notes = a.notes.as_deref().map(read_notes).transpose()?;
        fs::create_dir_all(&a.work)?;

        let before_work = a.work.join("before");
        let after_work = a.work.join("after");
        fs::create_dir_all(&before_work)?;
        fs::create_dir_all(&after_work)?;

        let before_offline_path = a.work.join("before-offline.json");
        let after_offline_path = a.work.join("after-offline.json");

        let make_offline_opts = |browser: &Path, label: &str, work: &Path, json_out: &Path| bench::Options {
            browser: browser.to_path_buf(),
            work: work.to_path_buf(),
            runs: a.runs,
            startup_runs: a.startup_runs,
            warmup: a.warmup,
            profiles: true,
            profile_windows: false,
            series: a.series,
            tabs: None,
            busy_tabs: None,
            different_sites: false,
            label: label.to_string(),
            out: json_out.to_path_buf(),
            md: None,
        };

        let _ = writeln!(out, "measuring offline suite: {}", a.before_label);
        let code = (runner.run_offline)(
            &make_offline_opts(&a.before, &a.before_label, &before_work, &before_offline_path),
            out,
            err,
        );
        if code != 0 {
            return Err(Error::Bench(format!(
                "offline benchmark failed for {} (exit {code})",
                a.before_label
            )));
        }

        let _ = writeln!(out, "measuring offline suite: {}", a.after_label);
        let code = (runner.run_offline)(
            &make_offline_opts(&a.after, &a.after_label, &after_work, &after_offline_path),
            out,
            err,
        );
        if code != 0 {
            return Err(Error::Bench(format!(
                "offline benchmark failed for {} (exit {code})",
                a.after_label
            )));
        }

        let before_offline = read_json(&before_offline_path)?;
        let after_offline = read_json(&after_offline_path)?;

        let (before_online, after_online) = if a.offline_only {
            (None, None)
        } else {
            let (b, af, retried) = run_interleaved_online(runner, a, &before_work, &after_work, out)?;
            // a run measured again is part of the result: the report says which and why
            if !retried.is_empty() {
                let list: String = retried.iter().map(|line| format!("- {line}\n")).collect();
                let said = notes
                    .take()
                    .map(|n| format!("{}\n\n", n.trim_end()))
                    .unwrap_or_default();
                notes = Some(format!("{said}Online runs measured again after a failure:\n\n{list}"));
            }
            files::write_text_newline(
                &a.work.join("before-online.json"),
                &format!("{}\n", py::dumps_indent(&b, 1)),
                "\n",
            )?;
            files::write_text_newline(
                &a.work.join("after-online.json"),
                &format!("{}\n", py::dumps_indent(&af, 1)),
                "\n",
            )?;
            (Some(b), Some(af))
        };

        let data = build_report_data(ReportInputs {
            before_offline: Some(&before_offline),
            after_offline: Some(&after_offline),
            before_online: before_online.as_ref(),
            after_online: after_online.as_ref(),
            before_label: Some(&a.before_label),
            after_label: Some(&a.after_label),
            date,
            notes,
        })?;
        write_report_bundle(&a.out, &data)
    })();

    match result {
        Ok(paths) => {
            for p in &paths {
                let _ = writeln!(out, "wrote {}", p.display());
            }
            0
        }
        Err(e) => {
            let _ = writeln!(err, "update-perf: {e}");
            1
        }
    }
}
