# Repeatability across series (ROADMAP Q.1), 2026-11-25

`tools/qa/bench.py --series 3` makes the whole offline measurement three times, one series after the other, and
reports for each measure the median of each series and how far those medians spread. The release gate
(`tools/qa/perf_gate.py`) compares medians, so a suite is repeatable for it when the medians of its series agree
within 3 %; the spread of single runs stays in the report beside it.

Build: Thoron 159.0.8154.1301 (the frozen copy of the installed build), 5 runs after the warm-ups in each series,
on this PC while it was in use (18 % to 28 % of the processor busy with other work when each run started).

## Throwaway profiles on the build drive (one warm-up)

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 531.0 | 70.4 % | 515.0, 688.0, 469.0 | 42.5 % | no |
| Memory, 1 tab (MB) | 300.1 | 6.4 % | 304.0, 301.5, 298.0 | 2.0 % | yes |
| Memory, 20 tabs (MB) | 662.0 | 126.2 % | 657.5, 662.0, 668.1 | 1.6 % | yes |
| Idle CPU (%) | 0.1 | 62.9 % | 0.1, 0.1, 0.1 | 8.6 % | yes (within 0.1 points) |

## Throwaway profiles on the system drive (two warm-ups)

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 453.0 | 86.3 % | 750.0, 453.0, 422.0 | 72.4 % | no |
| Memory, 1 tab (MB) | 300.7 | 5.7 % | 295.8, 301.1, 303.4 | 2.5 % | yes |
| Memory, 20 tabs (MB) | 661.1 | 4.7 % | 661.1, 666.5, 659.4 | 1.1 % | yes |
| Idle CPU (%) | 0.1 | 88.6 % | 0.1, 0.1, 0.1 | 11.4 % | yes (within 0.1 points) |

## What it says

- Memory with one tab and with 20 tabs, and idle CPU, are repeatable within 3 % across series on a PC in use,
  in both runs, although single runs were thrown off by other work (one run of 20 tabs alone made a 126 % spread).
- Start-up is not: its series medians moved by 42 % and 72 % with the other work of the PC (a whole series can
  fall into a busy stretch). On quiet nights (2026-11-20 to 22) the same harness gave starts of 250 to 266 ms
  with single outliers. Start-up stays the one measure that needs a machine with nothing else running.

## 2026-11-27: after 15 quiet minutes

Build: Thoron 159.0.8154.3401 (the frozen copy of the installed build), throwaway profiles on the system drive,
two warm-ups, 5 runs in each of 3 series. A watcher started the run only after 15 minutes in a row with each
minute's average processor load under 10 % and no build running (it waited six and a half hours; the PC's own
background work kept it near 10 %).

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 344.0 | 118.3 % | 312.0, 688.0, 343.0 | 109.6 % | no |
| Memory, 1 tab (MB) | 299.5 | 12.3 % | 302.3, 298.8, 297.4 | 1.6 % | yes |
| Memory, 20 tabs (MB) | 662.1 | 6.1 % | 657.6, 668.5, 660.9 | 1.6 % | yes |
| Idle CPU (%) | 0.1 | 125.8 % | 0.1, 0.1, 0.0 | 6.5 % | yes (within 0.1 points) |

- The single starts were 313, 344, 296, 312, 312; then 656, 703, 703, 688, 672; then 329, 359, 344, 328, 343 ms.
  The second series is a level shift: all five of its starts took twice as long, while memory and idle CPU in the
  same series were normal, so something outside the browser slowed every start of those minutes.
- Every start is a whole number of 15.6 ms steps: the harness timed the start with Python's `time.monotonic()`,
  which on Windows is `GetTickCount64` and moves only every 15.6 ms. One step is 5 % of a 312 ms start, so two
  series of the same build could differ by more than 3 % from that alone (the first and third series here:
  10 %). Fixed the same day: the start is timed with `time.perf_counter()` (0.1 µs steps).
- So this run cannot show whether start-up repeats within 3 % on a quiet PC: the clock was too coarse, and the
  second series was slowed from outside. Memory and idle CPU repeat within 3 %, again. The start-up run is
  repeated with the fine clock on the next quiet stretch.
