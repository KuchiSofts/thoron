#!/usr/bin/env python3
# Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the LICENSE file.
"""The performance gate of a release (ROADMAP Q.3): a regression blocks the release until it is explained.

A release's benchmark (`tools/qa/bench.py --out`) is compared with the baseline in `docs/perf/baseline.json`, a
result of the same tool. Every measure is lower-is-better (start-up time, memory, idle CPU). A measure has
regressed when its median rose by more than its limit, both as a share and as an amount, and by more than twice
the larger spread of the two (of their series' medians when measured in series, else of their runs), so that noise
is not called a regression. A baseline measured in series needs a release measured in series too
(`bench.py --series 3`); a measure whose baseline median is 0 (idle CPU) regresses by its amount alone:

    startup_ms          10 % and 30 ms
    memory_1_tab_mb     10 % and 20 MB
    memory_20_tabs_mb   10 % and 50 MB
    idle_cpu_pct        50 % and 0.5 points

A regression is explained by a line of `docs/perf/EXPLAINED.md` that names the Thoron version and the measure:

    - 0.1.2 memory_20_tabs_mb: the new tab strip keeps its previews; 30 MB more, accepted.

People run the Rust program that does the same, thoron-perf-gate (crates/qa-checks, ROADMAP R track); this
module stays as the library of the release script (tools/release/release.py) until it moves to Rust.
    py -3 -I tools/qa/perf_gate.py --baseline docs/perf/baseline.json --results <bench.json> --version 0.1.2
        [--explained docs/perf/EXPLAINED.md]
Exit status 0 when nothing regressed or every regression is explained.
"""
import argparse
import json
import re
import sys
from pathlib import Path

# measure -> (share in percent, smallest amount)
LIMITS = {"startup_ms": (10.0, 30.0), "memory_1_tab_mb": (10.0, 20.0), "memory_20_tabs_mb": (10.0, 50.0),
          "idle_cpu_pct": (50.0, 0.5)}
EXPLAINED = "docs/perf/EXPLAINED.md"
LINE = re.compile(r"^- (\d+\.\d+\.\d+) ([a-z0-9_]+): (\S.*)$")


def _spread(result: dict) -> float:
    """How far the median of a measure moves: the spread of its series' medians when it was measured in series
    (`bench.py --series`), else the spread of its runs. The spread of single runs grows with every outlier: 90
    starts with two of 900 ms spread by 210 %, while the medians of their three series spread by 18 %."""
    return float(result.get("series_spread_pct", result.get("spread_pct", 0)))


def regressions(baseline: dict, results: dict) -> list[dict]:
    """The measures that regressed: name, the two medians and the rise. A measure missing from the results of a
    release is a problem too: what is not measured cannot be shown not to have regressed."""
    out = []
    for name, (share, amount) in LIMITS.items():
        base, now = baseline.get(name), results.get(name)
        if not isinstance(base, dict) or "median" not in base:
            continue
        if not isinstance(now, dict) or "median" not in now:
            out.append({"measure": name, "missing": True})
            continue
        before, after = float(base["median"]), float(now["median"])
        rise = after - before
        noise = 2 * max(_spread(base), _spread(now)) / 100 * before
        # a baseline of 0 (idle CPU rounds to 0.0) has no share to rise by: the amount alone decides
        over_share = before <= 0 or rise / before * 100 > share
        if rise > amount and over_share and rise > noise:
            out.append({"measure": name, "before": before, "after": after,
                        "rise_pct": round(rise / before * 100, 1) if before > 0 else None})
    return out


def unlike(baseline: dict, results: dict) -> list[str]:
    """Measures the release took another way than the baseline: the baseline in series (`bench.py --series`) and
    the release in single runs. Their spreads cannot be compared: the range of 30 single starts is many times the
    spread of series' medians, and would hide a real regression as noise."""
    out = []
    for name in LIMITS:
        base, now = baseline.get(name), results.get(name)
        if isinstance(base, dict) and isinstance(now, dict) and "series_spread_pct" in base                 and "series_spread_pct" not in now:
            out.append(f"{name} was measured in single runs and the baseline in series: measure the release "
                       f"with bench.py --series {len(base.get('series_medians', [])) or 3}, like the baseline")
    return out


def explanations(markdown: str) -> set[tuple[str, str]]:
    """(version, measure) of every explanation line."""
    found = set()
    for line in markdown.splitlines():
        m = LINE.match(line.strip())
        if m and len(m.group(3).strip()) >= 10:
            found.add((m.group(1), m.group(2)))
    return found


def problems(baseline: dict, results: dict, version: str, explained_md: str) -> list[str]:
    known = explanations(explained_md)
    out = unlike(baseline, results)
    for r in regressions(baseline, results):
        if r.get("missing"):
            out.append(f"{r['measure']} was not measured for this release")
        elif (version, r["measure"]) not in known:
            rose = f"{r['rise_pct']} %" if r["rise_pct"] is not None else "from 0"
            out.append(f"{r['measure']} rose {rose} ({r['before']} to {r['after']}) and is not explained "
                       f"in {EXPLAINED} for {version}")
    return out


def main(argv: list[str]) -> int:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--baseline", type=Path, required=True)
    p.add_argument("--results", type=Path, required=True)
    p.add_argument("--version", required=True, help="the Thoron version of the release, such as 0.1.2")
    p.add_argument("--explained", type=Path, default=Path(EXPLAINED))
    a = p.parse_args(argv)
    try:
        baseline = json.loads(a.baseline.read_text(encoding="utf-8"))
        results = json.loads(a.results.read_text(encoding="utf-8"))
    except (OSError, ValueError) as exc:
        print(f"perf_gate: {exc}", file=sys.stderr)
        return 1
    explained = a.explained.read_text(encoding="utf-8") if a.explained.is_file() else ""
    found = problems(baseline, results, a.version, explained)
    for problem in found:
        print(f"perf_gate: {problem}")
    print(f"perf gate: {len(regressions(baseline, results))} regression(s), {len(found)} unexplained")
    return 0 if not found else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
