// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The performance gate of a release (ROADMAP Q.3): a regression blocks the release until it is explained. The
//! release program asks it before a release; `thoron-perf-gate` (thoron-qa-checks) is its command line.
//!
//! A release's benchmark (`thoron-qa bench --out`) is compared with the baseline in `docs/perf/baseline.json`, a
//! result of the same tool. Every measure is lower-is-better (start-up time, memory, idle CPU). A measure has
//! regressed when its median rose by more than its limit, both as a share and as an amount, and by more than
//! twice the larger spread of the two (of their series' medians when measured in series, else of their runs), so
//! that noise is not called a regression. A baseline measured in series needs a release measured in series too
//! (`thoron-qa bench --series 3`); a measure whose baseline median is 0 (idle CPU) regresses by its amount alone.
//! A regression is explained by a line of `docs/perf/EXPLAINED.md` that names the Thoron version and the measure:
//!
//! ```text
//! - 0.1.2 memory_20_tabs_mb: the new tab strip keeps its previews; 30 MB more, accepted.
//! ```
//!
//! Windows and Linux start a process and count its memory in different ways, so a result of one says nothing of
//! the other. A Linux build's benchmark is compared with a baseline measured on Linux
//! (`docs/perf/baseline-linux.json`), and its regression is explained under a name of its own
//! (`linux_memory_20_tabs_mb`), so that a line written for Windows does not cover it ([`System`]).
//!
//! A baseline must be able to judge every measure: one it does not hold is never compared, and one it holds in
//! single runs hides a regression in the spread of its runs. The release program refuses such a baseline
//! ([`baseline_problems`]).
//!
//! An error is the last line of the traceback Python's tool ended with (`TypeError: ...`).

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::pyjson::Value;
use thoron_common::python;

/// measure, share in percent, smallest amount
pub const LIMITS: [(&str, f64, f64); 4] = [
    ("startup_ms", 10.0, 30.0),
    ("memory_1_tab_mb", 10.0, 20.0),
    ("memory_20_tabs_mb", 10.0, 50.0),
    ("idle_cpu_pct", 50.0, 0.5),
];
pub const EXPLAINED: &str = "docs/perf/EXPLAINED.md";
/// The baseline of a Windows build, and the one of a Linux build.
pub const BASELINE: &str = "docs/perf/baseline.json";
pub const BASELINE_LINUX: &str = "docs/perf/baseline-linux.json";

/// The system a build runs on, which is the system its benchmark was measured on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Windows,
    Linux,
}

impl System {
    /// The system of a release variant (`linux-x64-avx2`). What names no Linux variant is Windows.
    pub fn of_variant(variant: &str) -> Self {
        if variant.starts_with("linux-") {
            Self::Linux
        } else {
            Self::Windows
        }
    }

    /// The baseline a benchmark of this system is compared with.
    pub fn baseline(self) -> &'static str {
        match self {
            Self::Windows => BASELINE,
            Self::Linux => BASELINE_LINUX,
        }
    }

    /// A measure as its regression and the line of `docs/perf/EXPLAINED.md` that explains it name it:
    /// `startup_ms` on Windows, `linux_startup_ms` on Linux.
    pub fn measure(self, name: &str) -> String {
        match self {
            Self::Windows => name.to_string(),
            Self::Linux => format!("linux_{name}"),
        }
    }
}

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
pub fn float(value: &Value) -> Result<f64, String> {
    match value {
        Value::Str(text) => python::float(&text.to_string_lossy())
            .ok_or_else(|| format!("ValueError: could not convert string to float: {}", text.repr())),
        other => number(other).ok_or_else(|| {
            format!(
                "TypeError: float() argument must be a string or a real number, not '{}'",
                other.type_name()
            )
        }),
    }
}

/// `d.get(key)` of the top of a result, which must be an object.
fn get<'a>(result: &'a Value, key: &str) -> Result<Option<&'a Value>, String> {
    match result {
        d if d.is_map() => Ok(d.get(key)),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            other.type_name()
        )),
    }
}

/// How far the median of a measure moves: the spread of its series' medians when it was measured in series
/// (`thoron-qa bench --series`), else the spread of its runs. The spread of single runs grows with every outlier:
/// 90 starts with two of 900 ms spread by 210 %, while the medians of their three series spread by 18 %.
fn spread(result: &Value) -> Result<f64, String> {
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
pub fn regressions(baseline: &Value, results: &Value) -> Result<Vec<Regression>, String> {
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
                rise_pct: (before > 0.0).then(|| python::round(rise / before * 100.0, 1)),
            });
        }
    }
    Ok(out)
}

/// `len(value)`.
fn len_of(value: &Value) -> Result<usize, String> {
    match value {
        Value::List(items) => Ok(items.len()),
        Value::Str(text) => Ok(text.len()),
        Value::Map(pairs) => Ok(pairs.len()),
        other => Err(format!(
            "TypeError: object of type '{}' has no len()",
            other.type_name()
        )),
    }
}

/// Measures the release took another way than the baseline: the baseline in series (`thoron-qa bench --series`)
/// and the release in single runs. Their spreads cannot be compared: the range of 30 single starts is many times the
/// spread of series' medians, and would hide a real regression as noise. And a result measured with a setting
/// under test (`thoron-qa bench --setting` or `--browser-arg`): it is not the build as it ships.
pub fn unlike(baseline: &Value, results: &Value) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (what, run) in [("the baseline", baseline), ("the release's benchmark", results)] {
        if let Some(setting) = get(run, "setting")? {
            out.push(format!(
                "{what} was measured with the setting under test {}: measure the build as it ships, without \
                 --setting or --browser-arg",
                setting.get("name").map(|n| n.py_str()).unwrap_or_default()
            ));
        }
    }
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

/// What the baseline `kept` (its path, for the words) cannot judge: a measure it does not hold is never compared,
/// so every build would pass for it, and one it holds in single runs sets the noise by the spread of its runs,
/// which hides a regression (see [`unlike`]). A baseline is a whole result of `thoron-qa bench --series`.
pub fn baseline_problems(baseline: &Value, kept: &str) -> Result<Vec<String>, String> {
    let (mut absent, mut single) = (Vec::new(), Vec::new());
    for (name, _, _) in LIMITS {
        match measured(get(baseline, name)?) {
            None => absent.push(name),
            Some(measure) if measure.get("series_spread_pct").is_none() => single.push(name),
            Some(_) => {}
        }
    }
    let mut out = Vec::new();
    if !absent.is_empty() {
        out.push(format!(
            "{kept} does not hold {}: a measure the baseline does not hold is never compared. Keep a whole result \
             of thoron-qa bench --series 3 as the baseline",
            absent.join(", ")
        ));
    }
    if !single.is_empty() {
        out.push(format!(
            "{kept} holds {} in single runs: the spread of single runs hides a regression as noise. Keep a result \
             of thoron-qa bench --series 3 as the baseline",
            single.join(", ")
        ));
    }
    Ok(out)
}

/// (version, measure) of every explanation line.
pub fn explanations(markdown: &str) -> BTreeSet<(String, String)> {
    let mut found = BTreeSet::new();
    for line in python::splitlines(markdown) {
        if let Some(m) = LINE.captures(python::strip(line)) {
            if python::strip(&m[3]).chars().count() >= 10 {
                found.insert((m[1].to_string(), m[2].to_string()));
            }
        }
    }
    found
}

/// Every regression that is not explained for `version`, every measure the release did not take, and every
/// measure taken another way than the baseline ([`unlike`]); only a regression can be explained. `baseline` and
/// `results` are both of `system`, which names a regression's measure.
pub fn problems(
    baseline: &Value,
    results: &Value,
    version: &str,
    explained_md: &str,
    system: System,
) -> Result<Vec<String>, String> {
    let known = explanations(explained_md);
    let mut out = unlike(baseline, results)?;
    for r in regressions(baseline, results)? {
        let measure = system.measure(r.measure);
        if r.missing {
            out.push(format!("{} was not measured for this release", r.measure));
        } else if !known.contains(&(version.to_string(), measure.clone())) {
            let rose = match r.rise_pct {
                Some(pct) => format!("{} %", python::float_repr(pct)),
                None => "from 0".to_string(),
            };
            out.push(format!(
                "{measure} rose {rose} ({} to {}) and is not explained in {EXPLAINED} for {version}",
                python::float_repr(r.before),
                python::float_repr(r.after)
            ));
        }
    }
    Ok(out)
}

/// `float(x)` of a JSON number (a bool counts as 0 or 1, as in Python).
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(digits) => Some(
            digits
                .parse::<i128>()
                .map(|n| n as f64)
                .unwrap_or_else(|_| digits.parse::<f64>().unwrap_or(f64::NAN)),
        ),
        Value::Float(x) => Some(*x),
        _ => None,
    }
}
