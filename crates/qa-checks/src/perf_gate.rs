// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The performance gate of a release (ROADMAP Q.3): a regression blocks the release until it is explained.
//!
//! A release's benchmark (`thoron-qa bench --out`) is compared with the baseline in `docs/perf/baseline.json`,
//! a result of the same tool. Every measure is lower-is-better (start-up time, memory, idle CPU). A measure has
//! regressed when its median rose by more than its limit, both as a share and as an amount, and by more than
//! twice the larger spread of the two (of their series' medians when measured in series, else of their runs), so
//! that noise is not called a regression. A baseline measured in series needs a release measured in series too
//! (`thoron-qa bench --series 3`); a measure whose baseline median is 0 (idle CPU) regresses by its amount alone:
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
//! A Linux build is compared with a baseline measured on Linux (`docs/perf/baseline-linux.json`), and with
//! `--linux` its regression is explained under a name of its own, `linux_memory_20_tabs_mb`: Windows and Linux
//! start a process and count its memory in different ways, so a line written for one does not cover the other.
//! `--linux` names the measures only; the baseline is the file `--baseline` gives.
//!
//! ```text
//! thoron-perf-gate --baseline docs/perf/baseline.json --results <bench.json> --version 0.1.2
//!     [--explained docs/perf/EXPLAINED.md]
//! thoron-perf-gate --baseline docs/perf/baseline-linux.json --results <bench.json> --version 0.1.2 --linux
//!     [--explained docs/perf/EXPLAINED.md]
//! ```
//!
//! Exit status 0 when nothing regressed or every regression is explained. This is `thoron-perf-gate`, the Rust program
//! of the Python performance gate; the comparison itself is thoron-release's `perf_gate`, which the release program
//! asks before a release.

use crate::py::{self, Crash};
use crate::{crashed, stop};
use std::io::Write;
use std::path::Path;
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

A Linux build is compared with a baseline measured on Linux (`docs/perf/baseline-linux.json`), and with --linux
its regression is explained under a name of its own, `linux_memory_20_tabs_mb`: Windows and Linux start a process
and count its memory in different ways, so a line written for one does not cover the other. --linux names the
measures only; the baseline is the file --baseline gives.

    thoron-perf-gate --baseline docs/perf/baseline.json --results <bench.json> --version 0.1.2
        [--explained docs/perf/EXPLAINED.md]
    thoron-perf-gate --baseline docs/perf/baseline-linux.json --results <bench.json> --version 0.1.2 --linux
        [--explained docs/perf/EXPLAINED.md]
Exit status 0 when nothing regressed or every regression is explained.
";

pub use thoron_release::perf_gate::{
    explanations, float, problems, regressions, unlike, Regression, System, EXPLAINED, LIMITS,
};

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
            Opt::flag("--linux").help(
                "the benchmark and the baseline are of a Linux build: a regression is explained as linux_<measure>",
            ),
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
    let system = if a.flag("linux") {
        System::Linux
    } else {
        System::Windows
    };
    let verdict = problems(&baseline, &results, version, &explained, system)
        .and_then(|found| Ok((found, regressions(&baseline, &results)?.len())))
        .map_err(Crash);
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
