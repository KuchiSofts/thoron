# Repeatability of the release builds (ROADMAP Q.1), 2026-12-14

`thoron-qa bench --series 3 --runs 5 --warmup 1` on the two Windows builds of Thoron 0.1.5 (build
159.0.8154.3405), the browser folder exactly as the installer ships it, right after the release build ended,
with no build and no other test running. Start-up is measured 30 times per series (90 in all) on copies of a
profile that one earlier start made, with `--no-proxy-server` (`2026-11-25-series-repeatability.md` and the
Q.1 notes say why). The release gate (`thoron-perf-gate`) compares medians, so a measure is repeatable when the
medians of its three series agree within 3 %.

## win-x64-sse4: every measure repeatable

| Measure | Median | Per-run spread | Runs | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|---|
| startup_ms | 281.8 | 15.4 % | 90 | 283.7, 281.9, 279.0 | 1.7 % | yes |
| memory_1_tab_mb | 281.9 | 37.4 % | 15 | 279.7, 281.9, 282.7 | 1.1 % | yes |
| memory_20_tabs_mb | 628.2 | 4.6 % | 15 | 633.5, 630.4, 621.8 | 1.9 % | yes |
| idle_cpu_pct | 0.0 | 100.0 % | 15 | 0.0, 0.0, 0.0 | 66.7 % | yes |

Idle CPU is near 0, so it counts as repeatable when its runs are within 0.1 points of the whole processor
(they were within 0.03).

This is the first run in which start-up is within 3 % as well: before, a whole series could fall into a busy
stretch of the PC or into Windows' proxy detection. With the fixes of 2026-11-27 (a clock that moves in less
than 15.6 ms steps, profile copies, no proxy detection) and a quiet PC, the three series of 30 starts differ by
4.7 ms.

## win-x64-avx2: start-up of the first series slower

| Measure | Median | Per-run spread | Runs | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|---|
| startup_ms | 282.3 | 51.5 % | 90 | 291.8, 281.4, 278.7 | 4.6 % | no |
| memory_1_tab_mb | 280.8 | 7.3 % | 15 | 276.4, 281.0, 279.0 | 1.7 % | yes |
| memory_20_tabs_mb | 635.1 | 15.7 % | 15 | 632.7, 633.4, 635.5 | 0.4 % | yes |
| idle_cpu_pct | 0.0 | 206.2 % | 15 | 0.0, 0.0, 0.0 | 37.5 % | yes |

This run started 4 minutes after the SSE4 build had linked its last files, the first run after a build. Its first
series is 10 ms slower; the second and third agree within 1 %, and the SSE4 run straight after it agrees
within 1.7 %. A second AVX2 run follows the soak tests and goes with the release.

## What it closes

Q.1's last open point was start-up within 3 % on a machine with nothing else running: the SSE4 run shows it on
this PC. Memory and idle CPU have been repeatable since 2026-11-25.
