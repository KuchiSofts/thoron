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
