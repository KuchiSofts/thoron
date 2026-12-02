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

## 2026-11-27, again: the fine clock

The same build and settings, after another 15 quiet minutes, with starts timed by `time.perf_counter()`:

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 375.1 | 89.7 % | 380.4, 386.2, 310.9 | 19.8 % | no |
| Memory, 1 tab (MB) | 297.6 | 10.2 % | 298.0, 297.1, 297.6 | 0.3 % | yes |
| Memory, 20 tabs (MB) | 669.0 | 4.4 % | 669.0, 671.5, 661.2 | 1.5 % | yes |
| Idle CPU (%) | 0.1 | 106.2 % | 0.1, 0.1, 0.0 | 16.1 % | yes (within 0.1 points) |

- The single starts fell into two groups, about 300 to 315 ms and about 360 to 390 ms (and one of 638 ms): the
  first two series agree within 1.5 %, the third had its starts in the lower group.
- Every start began with a new empty profile, so every start also wrote the whole profile to the disk. An A/B on
  this PC the same day, while it was in use, with starts taken in turns: new empty profiles took 444 to 1034 ms
  (median 627 ms); copies of a profile that one earlier start had made took 305 to 355 ms in 8 starts of 12
  (median 345 ms), with 4 thrown off by other work.
- So start-up is now measured on such copies, which is also the start a returning person has
  (`tools/qa/bench.py`, `startup_template`). The series are measured again with it on the next quiet stretch.

## 2026-11-27, the third quiet run and the cause of the slow series

With copies of a prepared profile, after 15 quiet minutes: start-up series medians 295.6, 647.3 and 301.2 ms
(single starts 282 to 319 ms, except all five of the second series, 636 to 673 ms); memory within 0.6 % and 2.0 %,
idle CPU within 0.04 points. The first and third series agree within 1.9 %; the second was slow again, as in the
first quiet run.

Starts one after the other for 45 minutes on the same PC showed why: in 2 minutes of every 7 every start took
about 650 ms instead of about 300 ms, while the PC was no busier and Windows Defender used no more time than
otherwise. The browser's own start-up trace (`--trace-startup`) of a slow start and a fast one is the same up to the
first page's request, which then waited 405 ms in the slow start (5 ms in the fast one) for the proxy settings:
Windows' "Automatically detect settings" is on (its default), so the browser looks for a proxy first (WPAD), and
in those minutes Windows asked DHCP for one again instead of answering from what it had kept.

The harness's pages are all on 127.0.0.1 and need no proxy, so its browsers now start with `--no-proxy-server`.
With it, 96 starts across two such windows took 275 to 352 ms (median 292 ms, the middle half 284 to 301 ms).
A person's Thoron follows the system setting as Chrome does, so on a network like this one its first page can
wait for the same proxy detection; that is the setting's cost, not the browser's, and Thoron does not change it.

## 2026-11-27, the fourth quiet run: no slow series, but 5 starts are too few

With no proxy detection, after 15 quiet minutes (5 runs a series):

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 312.3 | 21.3 % | 289.5, 330.5, 316.2 | 12.9 % | no |
| Memory, 1 tab (MB) | 296.4 | 9.0 % | 297.6, 301.9, 293.3 | 2.9 % | yes |
| Memory, 20 tabs (MB) | 667.8 | 362.9 % | 668.6, 680.4, 664.4 | 2.4 % | yes |
| Idle CPU (%) | 0.1 | 77.8 % | 0.1, 0.1, 0.1 | 10.8 % | yes (within 0.1 points) |

- No series was slowed any more; the starts were 284 to 351 ms. What is left is the spread of single starts
  (standard deviation 14.5 ms in the 96 starts above, 5 % of a start), and the median of 5 starts moves with it.
- Drawn from those 96 starts, three series of 5 starts had medians within 3 % in 43 % of 2000 trials; of 10 in
  68 %, of 20 in 90 %, of 30 in 98 %. Cut into runs of 30 in their order, the 96 gave medians 292.3, 290.6 and
  295.0 ms (1.5 %). So start-up now takes 30 runs (`--startup-runs`); memory and idle CPU keep 5.
- One run of 20 tabs went to 3070 MB and the next to 1326 MB (a page kept more memory once): the median of the
  series (680 MB) held, so the gate, which compares medians, was not misled.

## 2026-11-27, the fifth quiet run: 30 starts a series

| Measure | Median | Per-run spread | Medians of the series | Their spread | Series agree |
|---|---|---|---|---|---|
| Start-up (ms) | 317.9 | 210.0 % | 272.3, 329.5, 323.0 | 17.7 % | no |
| Memory, 1 tab (MB) | 299.8 | 10.3 % | 299.8, 297.3, 299.9 | 0.9 % | yes |
| Memory, 20 tabs (MB) | 661.0 | 5.5 % | 661.0, 660.6, 665.2 | 0.7 % | yes |
| Idle CPU (%) | 0.0 | 136.7 % | 0.1, 0.0, 0.0 | 35.7 % | yes (within 0.07 points) |

- Each series of starts is steady in itself: the first took 260 to 291 ms from its first start to its last, the
  second and third 292 to 362 ms (with four single outliers of 568 to 926 ms). The level moved between the series.
- Blocks of 20 starts one after the other, with one of the other measures between them, moved the same way
  whatever came between: 291.5, then 311.0 after memory with 1 tab, 322.5 after 20 tabs, 303.0 after idle CPU,
  313.6 after a pause of 3 minutes, 340.5 with nothing between. No test browser was left running.
- So the harness holds within a stretch of minutes, and this PC does not across 40 minutes: it is a PC in use,
  whose other programs run all the time, and start-up moves with them by up to 17 %, while memory and idle CPU
  stay within 1 %.
- Q.1's 3 % for start-up needs a machine that runs nothing else. Until there is one, the release gate keeps it
  honest the other way: it takes the spread of the series' medians as the noise, so a rise larger than this PC's
  own drift is still called a regression, and the gate's baseline is this run.

## 2026-11-27, two more ideas that did not help

- Start-up in pairs with a reference build, in the order reference, build, build, reference, so that a slow stretch
  of the PC slows both alike. The same build against itself: series ratios 1.002, 1.020 and 0.997 (2.3 %) in one
  session, but 0.911, 1.043 and 1.004 (13 %) inside a full run of the harness. Pairs do not hold within 3 % here
  either, so the harness does not measure that way.
- The prepared profile. Six made the same way had the same 291 files (they differed in their session files and a
  graphics cache file by 95 KB); 10 starts on copies of each had medians of 307 to 328 ms, in no order with those
  differences. The profile is not the cause.

What moves start-up by 7 % to 17 % between series is this PC's state over minutes, which nothing in the harness
reaches. Start-up within 3 % stays for a machine that runs nothing else.
