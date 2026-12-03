// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The performance gate of a release (ROADMAP Q.3): a regression blocks the release until it is explained.
//!
//! A release's benchmark (`tools/qa/bench.py --out`) is compared with the baseline in `docs/perf/baseline.json`,
//! a result of the same tool. Every measure is lower-is-better (start-up time, memory, idle CPU). A measure has
//! regressed when its median rose by more than its limit, both as a share and as an amount, and by more than
//! twice the larger spread of the two (of their series' medians when measured in series, else of their runs), so
//! that noise is not called a regression. A baseline measured in series needs a release measured in series too
//! (`bench.py --series 3`); a measure whose baseline median is 0 (idle CPU) regresses by its amount alone:
//!
//! ```text
//! startup_ms          10 % and 30 ms
//! memory_1_tab_mb     10 % and 20 MB
//! memory_20_tabs_mb   10 % and 50 MB
//! idle_cpu_pct        50 % and 0.5 points
//! ```
//!
//! A regression is explained by a line of `docs/perf/EXPLAINED.md` that names the Thoron version and the measure:
//!
//! ```text
//! - 0.1.2 memory_20_tabs_mb: the new tab strip keeps its previews; 30 MB more, accepted.
//! ```
//!
//! ```text
//! thoron-perf-gate --baseline docs/perf/baseline.json --results <bench.json> --version 0.1.2
//!     [--explained docs/perf/EXPLAINED.md]
//! ```
//!
//! Exit status 0 when nothing regressed or every regression is explained. The Rust program of
//! `tools/qa/perf_gate.py`; the release program (thoron-release release) calls this one as a library.

use crate::py::{self, float_repr, Crash};
use crate::values::num;
use crate::{crashed, stop};
use regex::Regex;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Value};

pub const PROG: &str = "thoron-perf-gate";
pub const DOC: &str = r"The performance gate of a release (ROADMAP Q.3): a regression blocks the release until it is explained.

A release's benchmark (`thoron-qa bench --out`) is compared with the baseline in `docs/perf/baseline.json`, a
result of the same tool. Every measure is lower-is-better (start-up time, memory, idle CPU). A measure has
regressed when its median rose by more than its limit, both as a share and as an amount, and by more than twice
the larger spread of the two (of their series' medians when measured in series, else of their runs), so that noise
is not called a regression. A baseline measured in series needs a release measured in series too
(`thoron-qa bench --series 3`); a measure whose baseline median is 0 (idle CPU) regresses by its amount alone:

    startup_ms          10 % and 30 ms
    memory_1_tab_mb     10 % and 20 MB
    memory_20_tabs_mb   10 % and 50 MB
    idle_cpu_pct        50 % and 0.5 points

A regression is explained by a line of `docs/perf/EXPLAINED.md` that names the Thoron version and the measure:

    - 0.1.2 memory_20_tabs_mb: the new tab strip keeps its previews; 30 MB more, accepted.

    thoron-perf-gate --baseline docs/perf/baseline.json --results <bench.json> --version 0.1.2
        [--explained docs/perf/EXPLAINED.md]
Exit status 0 when nothing regressed or every regression is explained.
";

/// measure, share in percent, smallest amount
pub const LIMITS: [(&str, f64, f64); 4] = [
    ("startup_ms", 10.0, 30.0),
    ("memory_1_tab_mb", 10.0, 20.0),
    ("memory_20_tabs_mb", 10.0, 50.0),
    ("idle_cpu_pct", 50.0, 0.5),
];
pub const EXPLAINED: &str = "docs/perf/EXPLAINED.md";

static LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^- (\d+\.\d+\.\d+) ([a-z0-9_]+): ([^\s\x1c-\x1f].*)$").expect("the explanation line's pattern")
});

/// A measure that regressed, or was not measured for the release.
#[derive(Debug, Clone, PartialEq)]
pub struct Regression {
    pub measure: &'static str,
    pub missing: bool,
    pub before: f64,
    pub after: f64,
    /// The rise in percent, to one decimal; None when the baseline was 0.
    pub rise_pct: Option<f64>,
}

/// `float(value)`.
pub fn float(value: &Value) -> Result<f64, Crash> {
    match value {
        Value::Str(text) => thoron_common::python::float(&text.to_string_lossy()).ok_or_else(|| {
            Crash(format!(
                "ValueError: could not convert string to float: {}",
                text.repr()
            ))
        }),
        other => num(other).map(|n| n.f64()).ok_or_else(|| {
            Crash(format!(
                "TypeError: float() argument must be a string or a real number, not '{}'",
                other.type_name()
            ))
        }),
    }
}

/// `d.get(key)` of the top of a result, which must be an object.
fn get<'a>(result: &'a Value, key: &str) -> Result<Option<&'a Value>, Crash> {
    match result {
        d if d.is_map() => Ok(d.get(key)),
        other => Err(Crash(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            other.type_name()
        ))),
    }
}

/// How far the median of a measure moves: the spread of its series' medians when it was measured in series
/// (`bench.py --series`), else the spread of its runs. The spread of single runs grows with every outlier: 90
/// starts with two of 900 ms spread by 210 %, while the medians of their three series spread by 18 %.
fn spread(result: &Value) -> Result<f64, Crash> {
    let zero = Value::int(0);
    let value = result
        .get("series_spread_pct")
        .or_else(|| result.get("spread_pct"))
        .unwrap_or(&zero);
    float(value)
}

fn measured(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| v.get("median").is_some())
}

/// The measures that regressed: name, the two medians and the rise. A measure missing from the results of a
/// release is a problem too: what is not measured cannot be shown not to have regressed.
pub fn regressions(baseline: &Value, results: &Value) -> Result<Vec<Regression>, Crash> {
    let mut out = Vec::new();
    for (name, share, amount) in LIMITS {
        let (base, now) = (get(baseline, name)?, get(results, name)?);
        let Some(base) = measured(base) else { continue };
        let Some(now) = measured(now) else {
            out.push(Regression {
                measure: name,
                missing: true,
                before: 0.0,
                after: 0.0,
                rise_pct: None,
            });
            continue;
        };
        let before = float(base.get("median").unwrap_or(&Value::Null))?;
        let after = float(now.get("median").unwrap_or(&Value::Null))?;
        let rise = after - before;
        let (a, b) = (spread(base)?, spread(now)?);
        let larger = if b > a { b } else { a };
        let noise = 2.0 * larger / 100.0 * before;
        // a baseline of 0 (idle CPU rounds to 0.0) has no share to rise by: the amount alone decides
        let over_share = before <= 0.0 || rise / before * 100.0 > share;
        if rise > amount && over_share && rise > noise {
            out.push(Regression {
                measure: name,
                missing: false,
                before,
                after,
                rise_pct: (before > 0.0).then(|| py::round_to(rise / before * 100.0, 1)),
            });
        }
    }
    Ok(out)
}

/// `len(value)`.
fn len_of(value: &Value) -> Result<usize, Crash> {
    match value {
        Value::List(items) => Ok(items.len()),
        Value::Str(text) => Ok(text.len()),
        Value::Map(pairs) => Ok(pairs.len()),
        other => Err(Crash(format!(
            "TypeError: object of type '{}' has no len()",
            other.type_name()
        ))),
    }
}

/// Measures the release took another way than the baseline: the baseline in series (`bench.py --series`) and the
/// release in single runs. Their spreads cannot be compared: the range of 30 single starts is many times the
/// spread of series' medians, and would hide a real regression as noise.
pub fn unlike(baseline: &Value, results: &Value) -> Result<Vec<String>, Crash> {
    let mut out = Vec::new();
    for (name, _, _) in LIMITS {
        let (base, now) = (get(baseline, name)?, get(results, name)?);
        let (Some(base), Some(now)) = (base.filter(|v| v.is_map()), now.filter(|v| v.is_map())) else {
            continue;
        };
        if base.get("series_spread_pct").is_some() && now.get("series_spread_pct").is_none() {
            let series = match base.get("series_medians") {
                Some(value) => len_of(value)?,
                None => 0,
            };
            let series = if series == 0 { 3 } else { series };
            out.push(format!(
                "{name} was measured in single runs and the baseline in series: measure the release with \
                 thoron-qa bench --series {series}, like the baseline"
            ));
        }
    }
    Ok(out)
}

/// (version, measure) of every explanation line.
pub fn explanations(markdown: &str) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for line in py::splitlines(markdown, false) {
        if let Some(m) = LINE.captures(py::strip(line)) {
            if py::strip(&m[3]).chars().count() >= 10 {
                found.insert((m[1].to_string(), m[2].to_string()));
            }
        }
    }
    found
}

/// Every regression or measure taken another way that is not explained for `version`.
pub fn problems(baseline: &Value, results: &Value, version: &str, explained_md: &str) -> Result<Vec<String>, Crash> {
    let known = explanations(explained_md);
    let mut out = unlike(baseline, results)?;
    for r in regressions(baseline, results)? {
        if r.missing {
            out.push(format!("{} was not measured for this release", r.measure));
        } else if !known.contains(&(version.to_string(), r.measure.to_string())) {
            let rose = match r.rise_pct {
                Some(pct) => format!("{} %", float_repr(pct)),
                None => "from 0".to_string(),
            };
            out.push(format!(
                "{} rose {rose} ({} to {}) and is not explained in {EXPLAINED} for {version}",
                r.measure,
                float_repr(r.before),
                float_repr(r.after)
            ));
        }
    }
    Ok(out)
}

fn load(path: &Path) -> Result<Value, String> {
    let text = py::read_text(path).map_err(|e| e.text().to_string())?;
    pyjson::loads(&text).map_err(|e| e.to_string())
}

/// The program: its command line, the comparison, the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--baseline").required(),
            Opt::value("--results").required(),
            Opt::value("--version")
                .required()
                .help("the Thoron version of the release, such as 0.1.2"),
            Opt::value("--explained"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let baseline = load(&py::path(a.get("baseline").unwrap_or_default()));
    let results = baseline.and_then(|b| Ok((b, load(&py::path(a.get("results").unwrap_or_default()))?)));
    let (baseline, results) = match results {
        Ok(both) => both,
        Err(text) => {
            let _ = writeln!(err, "perf_gate: {text}");
            return 1;
        }
    };
    let explained = py::path(a.get("explained").unwrap_or(EXPLAINED));
    let explained = if explained.is_file() {
        match py::read_text(&explained) {
            Ok(text) => text,
            Err(e) => return crashed(e.crash(), err),
        }
    } else {
        String::new()
    };
    let version = a.get("version").unwrap_or_default();
    let verdict = problems(&baseline, &results, version, &explained)
        .and_then(|found| Ok((found, regressions(&baseline, &results)?.len())));
    let (found, regressed) = match verdict {
        Ok(verdict) => verdict,
        Err(crash) => return crashed(crash, err),
    };
    for problem in &found {
        let _ = writeln!(out, "perf_gate: {problem}");
    }
    let _ = writeln!(out, "perf gate: {regressed} regression(s), {} unexplained", found.len());
    u8::from(!found.is_empty())
}
