# Performance baselines (2026-11-16)

ROADMAP **Q.2**. Measured with `tools/qa/bench.py` (now `thoron-qa bench`) on one Windows 11 x64 PC, one browser
after the other, 5 runs each after 1 warm-up run that is dropped, every run on a throwaway profile, headless,
against a local page (127.0.0.1); nothing was loaded from the network. Lower is better for every measure.

| Measure | Thoron 158.0.8127.3010 | Thorium 156.0.8078.28 | Chrome 157.0.8103.78 |
|---|---|---|---|
| Start-up (ms) | 484.0 (spread 16.1 %) | 719.0 (spread 15.3 %) | 516.0 (spread 9.1 %) |
| Memory, 1 tab (MB) | 313.2 (spread 2.6 %) | 389.9 (spread 18.9 %) | 366.8 (spread 2.5 %) |
| Memory, 20 tabs (MB) | 678.3 (spread 1.8 %) | 794.1 (spread 3.1 %) | 724.2 (spread 1.7 %) |
| Idle CPU (%) | 0.1 (spread 43.9 %) | 0.6 (spread 24.1 %) | 0.0 (spread 283.3 %) |

The median of the runs, and in brackets their spread ((max - min) / median). Within 3 % counts as repeatable;
repeatable here: Thoron 158.0.8127.3010: memory_1_tab_mb, memory_20_tabs_mb; Thorium 156.0.8078.28: none; Chrome 157.0.8103.78: memory_1_tab_mb, memory_20_tabs_mb.

How these numbers were made:

- The PC was in use while it ran (other programs and browsers open), so the spreads are wider than ROADMAP
  Q.1 asks for. The release gate (`thoron-perf-gate`, ROADMAP Q.3) does not call a rise a regression
  unless it is larger than twice the spread of the two runs it compares.
- Q.2 asks for Chrome of the same major version; the Chrome on this PC was 157, so the comparison with Chrome
  is one version apart.
- The browsers ran headless. The start-up time is the time until the local page answers, without a window;
  memory is the private memory of the browser's own processes; idle CPU is measured with one page open after
  it settled.
- At start Thoron loads its ad blocker's lists and Thorium 156 its bundled uBlock Origin; Chrome loads neither.

The results are in `2026-11-16-baseline-thoron.json`, `2026-11-16-baseline-thorium.json` and `2026-11-16-baseline-chrome.json`.
`baseline.json` is Thoron's, the one the release gate compares a release with; it is replaced only on purpose,
with this page updated.

**2026-11-27: start-up is measured differently.** Each start now opens a copy of a profile that one earlier start
made, as a returning person's is; before, each start began with a new empty profile, which made the browser
build the whole profile on the disk first (about 280 ms more, and most of the spread: `2026-11-25-series-repeatability.md`).
The start-up values above were measured the old way.

**2026-11-27: `baseline.json` replaced** by the installed build, Thoron 159.0.8154.3401 (0.1.1), measured the new way
after 15 quiet minutes: three series, 30 starts and 5 runs of each other measure in each, after 2 warm-ups
(`2026-11-27-baseline-thoron.json`, the same file). Start-up 317.9 ms (series 272.3, 329.5, 323.0), memory with 1 tab
299.8 MB and with 20 tabs 661.0 MB (series within 0.9 % and 0.7 %), idle CPU 0.0 %. The gate now takes the spread of
the series' medians as the noise of a measure measured in series (`thoron-perf-gate`).

**2026-12-31: a Linux build has a baseline of its own, `baseline-linux.json`.** Windows and Linux start a process
and count its memory in different ways (private bytes there, `Private_Clean` and `Private_Dirty` of `smaps_rollup`
here), so a Linux build compared with `baseline.json` would pass or fail for no reason of its own. The release gate
now compares a Linux variant with `baseline-linux.json`, and a regression there is explained in `EXPLAINED.md`
under the measure's Linux name (`linux_startup_ms`), so a line written for Windows does not cover it
(`thoron-perf-gate --linux`). The file is not there yet: it is the benchmark of the first Linux release's AVX2
package, `thoron-qa bench --series 3` on Linux, kept under that name in the change that records it. That change
says where and how it was measured: the result itself does not name its system. Both x64 Linux variants are
compared with it, as both Windows variants are with `baseline.json`, and it is replaced only on purpose, with this
page updated.

A baseline holds all four measures of the gate, each measured in series. The release gate refuses one that does
not, for either system: a measure the baseline does not hold is never compared, so every build would pass for it,
and the spread of single runs hides a regression as noise.

Not done: a Linux ARM64 build, when one is released, needs a baseline measured on its own processor. Until then
it would be compared with this x64 one, as a Windows ARM64 build is with `baseline.json`.
