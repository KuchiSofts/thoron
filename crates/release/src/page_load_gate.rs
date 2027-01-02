// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The page-load gate of a release (ROADMAP Q.11): a release whose pages load more than 5 % slower than those of
//! the release before it owes an explanation, and the release after it waits for that. The page loads follow a
//! release, as its other long measurements do: `thoron-release follow-up record --page-load` asks this gate, and
//! `thoron-qa-browser page-load compare` is its command line for two runs of one's own.
//!
//! A release's run (`thoron-qa-browser page-load run --json`, every page answered from the recording) is compared
//! with the run of the release before it, kept in `docs/perf/page-load-baseline.json`: the median largest
//! contentful paint of cold loads, of the first browser of each run (Thoron goes first), over the pages the
//! baseline measured: the same pages on both sides. A page that reported no such paint is not measured, and never
//! counts as a page that took 0 ms. The two runs must be alike, or their numbers say nothing about the browser:
//! both replayed from a recording (a live network decides part of an online run), both made with the same network
//! setting (a replay blocks every other host name, `--online` does not, and a run without the `network` field
//! counts as not blocked), and the release's run must have measured every page the baseline measured. A slower
//! release is explained by a line of
//! `docs/perf/EXPLAINED.md` that names the Thoron version and `page_load_cold_lcp`:
//!
//! ```text
//! - 0.1.12 page_load_cold_lcp: the new blocking lists are read before the first request; 9 % slower, accepted.
//! ```

use std::collections::BTreeMap;

use thoron_common::pyjson::Value;
use thoron_common::python;

use crate::perf_gate;

/// The run of the release before, in the repository.
pub const BASELINE: &str = "docs/perf/page-load-baseline.json";
/// The name of the measure in `docs/perf/EXPLAINED.md`.
pub const MEASURE: &str = "page_load_cold_lcp";
/// How much slower, in percent, the median largest contentful paint of cold loads may be.
pub const LIMIT_PCT: f64 = 5.0;

/// A number of a JSON value.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(text) => text.parse().ok(),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// A browser of a run: the named one, else the first.
fn browser<'v>(results: &'v Value, label: Option<&str>) -> Option<&'v Value> {
    let browsers = results.get("browsers")?.as_map()?;
    let (_, b) = match label {
        Some(label) => browsers.iter().find(|(l, _)| l.to_string_lossy() == label)?,
        None => browsers.first()?,
    };
    Some(b)
}

/// The cold largest contentful paint of every page of a browser of a run (the named one, else the first), in
/// milliseconds. A page that reported none is not in it: no paint is no measurement, not a page that took 0 ms.
pub fn cold_lcps(results: &Value, label: Option<&str>) -> BTreeMap<String, f64> {
    browser(results, label)
        .and_then(|b| b.get("sites"))
        .and_then(Value::as_map)
        .map(|sites| {
            sites
                .iter()
                .filter_map(|(url, site)| {
                    let lcp = site.get("cold")?.get("lcp").and_then(number)?;
                    (lcp > 0.0).then(|| (url.to_string_lossy(), lcp))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The median cold largest contentful paint of a browser of a run (the named one, else the first), over the pages
/// that reported one.
pub fn cold_lcp(results: &Value, label: Option<&str>) -> Option<f64> {
    let lcps: Vec<f64> = cold_lcps(results, label).into_values().collect();
    python::median(&lcps)
}

/// How a run stands against the one before it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// A run has no median largest contentful paint of cold loads.
    Unmeasured,
    Within,
    /// Slower by more than the limit: the medians in milliseconds, and the rise in percent.
    Slower {
        now: f64,
        before: f64,
        pct: f64,
    },
}

/// The medians of `new` and of `previous` in milliseconds, and the number of pages they are taken over: the pages
/// the previous run measured and the new run measured too, so they are medians of the same pages (a page only one
/// run measured would make them medians of different pages). `None` when no page is in both.
fn medians(new: &Value, previous: &Value, label: Option<&str>) -> Option<(f64, f64, usize)> {
    let (before, now) = (cold_lcps(previous, label), cold_lcps(new, label));
    let both: Vec<(f64, f64)> = before
        .iter()
        .filter_map(|(page, lcp)| Some((*lcp, *now.get(page)?)))
        .collect();
    let before: Vec<f64> = both.iter().map(|(before, _)| *before).collect();
    let now: Vec<f64> = both.iter().map(|(_, now)| *now).collect();
    Some((python::median(&now)?, python::median(&before)?, both.len()))
}

/// How `new` stands against `previous`, by their [`medians`].
pub fn verdict(new: &Value, previous: &Value, label: Option<&str>, limit_pct: f64) -> Verdict {
    let Some((now, before, _)) = medians(new, previous, label) else {
        return Verdict::Unmeasured;
    };
    if before > 0.0 && now > before * (1.0 + limit_pct / 100.0) {
        Verdict::Slower {
            now,
            before,
            pct: 100.0 * (now - before) / before,
        }
    } else {
        Verdict::Within
    }
}

fn said(verdict: Verdict, limit_pct: f64) -> Option<String> {
    match verdict {
        Verdict::Within => None,
        Verdict::Unmeasured => Some("a run has no median largest contentful paint of cold loads to compare".into()),
        Verdict::Slower { now, before, pct } => Some(format!(
            "the median largest contentful paint of cold loads is {now:.0} ms, {pct:.1} % slower than the previous \
             {before:.0} ms (the limit is {limit_pct} %)"
        )),
    }
}

/// The pages the previous run measured and the new run did not (the named browser of each, else the first).
pub fn lost_pages(new: &Value, previous: &Value, label: Option<&str>) -> Vec<String> {
    let now = cold_lcps(new, label);
    cold_lcps(previous, label)
        .into_keys()
        .filter(|page| !now.contains_key(page))
        .collect()
}

/// Older reports have medians but no counts. Once counts are present, each measured page must
/// have one. A failed repeat visit does not reduce the number of usable cold paints.
fn cold_samples(run: &Value, label: Option<&str>, which: &str) -> Result<Option<BTreeMap<String, u64>>, String> {
    let Some(sites) = browser(run, label).and_then(|b| b.get("sites")).and_then(Value::as_map) else {
        return Ok(None);
    };
    let counted = sites.iter().any(|(_, site)| {
        ["cold", "warm"].iter().any(|kind| {
            site.get(*kind).is_some_and(|metrics| {
                ["lcp_samples", "fcp_samples", "load_samples"]
                    .iter()
                    .any(|key| metrics.get(*key).is_some())
            })
        })
    });
    if !counted {
        return Ok(None);
    }
    let runs = run
        .get("runs")
        .and_then(Value::as_u64)
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{which} has no valid run count for its cold LCP samples"))?;
    let mut counts = BTreeMap::new();
    for (url, site) in sites.iter() {
        let Some(cold) = site.get("cold") else { continue };
        let measured = cold
            .get("lcp")
            .and_then(number)
            .is_some_and(|v| v.is_finite() && v > 0.0);
        let count = cold.get("lcp_samples").and_then(Value::as_u64);
        match count {
            Some(n) if measured && n > 0 && n <= runs => {
                counts.insert(url.to_string_lossy(), n);
            }
            Some(0) if cold.get("lcp").is_none() => {}
            _ => {
                return Err(format!(
                    "{which} has a missing or invalid cold LCP sample count for {}",
                    url.to_string_lossy()
                ))
            }
        }
    }
    Ok(Some(counts))
}

/// Do not let a median based on fewer paints replace a better sampled baseline. For a legacy
/// baseline, its requested runs are the only sample target available.
fn check_samples(previous: &Value, new: &Value, label: Option<&str>) -> Result<(), String> {
    let before = cold_samples(previous, label, "the previous run")?;
    let Some(now) = cold_samples(new, label, "the new run")? else {
        return if before.is_some() {
            Err("the new run lacks the cold LCP sample counts recorded in the previous run".into())
        } else {
            Ok(())
        };
    };
    for page in cold_lcps(previous, label).into_keys() {
        let required = match &before {
            Some(counts) => counts.get(&page).copied(),
            None => previous.get("runs").and_then(Value::as_u64).filter(|n| *n > 0),
        }
        .ok_or_else(|| "the previous run has no valid cold LCP sample target".to_string())?;
        let actual = now.get(&page).copied().unwrap_or(0);
        if actual < required {
            return Err(format!(
                "{page} has {actual} usable cold LCP samples in the new run, needs at least {required}"
            ));
        }
    }
    Ok(())
}

fn lost_said(lost: &[String], previous: &str, new: &str) -> String {
    let shown: Vec<&str> = lost.iter().take(3).map(String::as_str).collect();
    format!(
        "{} page(s) {previous} measured have no cold largest contentful paint in {new} ({}{}): run it on the same \
         pages and recording",
        lost.len(),
        shown.join(", "),
        if lost.len() > shown.len() { ", ..." } else { "" }
    )
}

/// The setting under test a browser of a run was measured with (`page-load run --setting`), by name; `None` for
/// the build as it ships.
pub fn setting(results: &Value, label: Option<&str>) -> Option<String> {
    let record = browser(results, label)?.get("setting")?;
    Some(record.get("name").map(Value::py_str).unwrap_or_default())
}

/// Whether a run made every other host name unreachable (a replay's `"network": "blocked"`). A run without the
/// field (as the tools wrote before it), `--online`'s `"network": "online"`, or any other value is not blocked.
pub fn network_blocked(results: &Value) -> bool {
    results.get("network").and_then(Value::as_str) == Some("blocked")
}

/// How a refusal names a run's network setting.
fn network_name(results: &Value) -> &'static str {
    match results.get("network").and_then(Value::as_str) {
        Some("blocked") => "blocked",
        Some("online") => "online",
        _ => "not blocked (no \"network\" field)",
    }
}

/// Why the new run may not ship against the previous one (empty: it may): the two browsers compared were not
/// measured with the same setting under test or network setting, the new run did not measure a page the previous
/// run measured, or it is slower by more than the limit.
pub fn compare(new: &Value, previous: &Value, label: Option<&str>, limit_pct: f64) -> Vec<String> {
    if new.get("navigation").is_some() || previous.get("navigation").is_some() {
        return vec![
            "page-load compare does not judge follow-link runs yet: it compares the first page's cold LCP \
             only; compare plain page-load runs"
                .to_string(),
        ];
    }
    if network_blocked(new) != network_blocked(previous) {
        return vec![format!(
            "the new run was measured with the network {} and the previous one with the network {}: compare runs \
             made with the same network setting (a replay blocks every other host name, --online does not); run the \
             previous release again with the same tools",
            network_name(new),
            network_name(previous)
        )];
    }
    // the whole record: two sets of --switch are both named "switches"
    let record = |run: &Value| browser(run, label).and_then(|b| b.get("setting")).cloned();
    if record(new) != record(previous) {
        let said = |run: &Value| match setting(run, label) {
            Some(name) => format!("with the setting under test {name}"),
            None => "as the build ships".to_string(),
        };
        let (now, mut before) = (said(new), said(previous));
        if now == before {
            before.push_str(", another one of that name");
        }
        return vec![format!(
            "the new run was measured {now} and the previous one {before}: compare a setting only with itself"
        )];
    }
    let lost = lost_pages(new, previous, label);
    if !lost.is_empty() && !cold_lcps(new, label).is_empty() {
        return vec![lost_said(&lost, "the previous run", "the new run")];
    }
    if let Err(problem) = check_samples(previous, new, label) {
        return vec![problem];
    }
    said(verdict(new, previous, label, limit_pct), limit_pct)
        .into_iter()
        .collect()
}

/// Why the two runs cannot be compared: one was not replayed from a recording or its first browser was measured
/// with a setting under test, the two were measured with different network settings, the release's run loaded
/// each page fewer times than the baseline did (a median of fewer loads is a rougher number), or it did not
/// measure a page the baseline measured (the median of fewer pages is the median of other pages).
pub fn unlike(baseline: &Value, results: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for (what, run) in [("the baseline", baseline), ("the release's run", results)] {
        if run.get("mode").and_then(Value::as_str) != Some("replay") {
            out.push(format!(
                "{what} was not replayed from a recording: run thoron-qa-browser page-load run with --archive"
            ));
        }
        if let Some(name) = setting(run, None) {
            out.push(format!(
                "{what}'s first browser was measured with the setting under test {name}: measure the build as it \
                 ships, without --setting"
            ));
        }
        if run.get("navigation").is_some() {
            out.push(format!(
                "{what} followed a link to the next page and went back (--follow-link): measure the plain page loads"
            ));
        }
    }
    if network_blocked(baseline) != network_blocked(results) {
        out.push(format!(
            "the baseline was measured with the network {} and the release's run with the network {}: run the \
             previous release again with the same tools so both runs have the same network setting (a replay blocks \
             every other host name, --online does not)",
            network_name(baseline),
            network_name(results)
        ));
    }
    let loads = |run: &Value| run.get("runs").and_then(number).unwrap_or(0.0);
    if loads(results) < loads(baseline) {
        out.push(format!(
            "the release's run loaded each page {} time(s) and the baseline {}: run it with --runs {} or more",
            loads(results),
            loads(baseline),
            loads(baseline)
        ));
    }
    let lost = lost_pages(results, baseline, None);
    if !lost.is_empty() {
        out.push(lost_said(&lost, "the baseline", "the release's run"));
    } else if let Err(problem) = check_samples(baseline, results, None) {
        out.push(problem);
    }
    out
}

/// The build the run's first browser was (`thoron-qa-browser page-load run` reads it from the browser itself);
/// `None` for a run that names none, as the runs made before the tool wrote it.
pub fn build(results: &Value) -> Option<&str> {
    let (_, first) = results.get("browsers").and_then(Value::as_map)?.iter().next()?;
    first
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

/// The one line a record keeps of a run that passed: the two medians, over the pages both runs measured, and the
/// build the kept run is of.
pub fn summary(baseline: &Value, results: &Value) -> String {
    let kept = match build(baseline) {
        Some(build) => format!("build {build} ({BASELINE})"),
        None => BASELINE.to_string(),
    };
    match medians(results, baseline, None) {
        Some((now, before, pages)) => {
            format!("median cold largest contentful paint {now:.0} ms over {pages} page(s), {before:.0} ms for {kept}")
        }
        None => format!("compared with {kept}"),
    }
}

/// Why the release's run forbids the release: the runs are not alike, or the release is slower by more than the
/// limit and `explained_md` does not explain it for `version`.
pub fn problems(baseline: &Value, results: &Value, version: &str, explained_md: &str) -> Vec<String> {
    let unlike = unlike(baseline, results);
    if !unlike.is_empty() {
        return unlike;
    }
    let verdict = verdict(results, baseline, None, LIMIT_PCT);
    let explained = perf_gate::explanations(explained_md).contains(&(version.to_string(), MEASURE.to_string()));
    match (verdict, said(verdict, LIMIT_PCT)) {
        (Verdict::Slower { .. }, Some(_)) if explained => Vec::new(),
        (Verdict::Slower { .. }, Some(text)) => vec![format!(
            "{text} and {MEASURE} is not explained in {} for {version}",
            perf_gate::EXPLAINED
        )],
        (_, text) => text.into_iter().collect(),
    }
}
