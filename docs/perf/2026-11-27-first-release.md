# The first release's build against Thorium M156 and Chrome 158 (ROADMAP P2.15), 2026-11-27

- **Thoron**: 159.0.8154.3401 (Thoron 0.1.1, Chromium 159.0.8154.34), the frozen copy of the build the owner has
  installed, with Thoron adblock on (its default).
- **Thorium**: 156.0.8078.28 AVX2, the installed program, run on throwaway profiles only.
- **Chrome**: Chrome for Testing 158.0.8127.36, Google's build of Chrome for automated tests (unpacked, not installed).

All on this PC while it was in use, one browser after the other, nothing else of the measurement beside them.

## Online suites (`tools/qa/online_bench.py`, a real window)

Blocks of 2 runs in the order Thoron, Thorium, Chrome, Chrome, Thorium, Thoron. Higher is better.

| Suite | Thoron, every run | Thorium, every run | Chrome, every run | Medians: Thoron / Thorium / Chrome |
|---|---|---|---|---|
| Speedometer 3.0 | 29.5, 26.5, 28.9, 28.2 | 25.7, 25.4, 27.8, 28.7 | 24.6, 24.6, 27.1, 26.9 | 28.5 / 26.8 / 25.8 |
| JetStream 2.1 | 328.2, 330.7, 364.2, 362.9 | 332.3, 342.1, 358.8, 356.2 | 323.7, 310.2, 431.3, 342.9 | 346.8 / 349.1 / 333.3 |
| MotionMark 1.3.1 | 3107.7, 1719.4, 3446.5, 3072.4 | 2941.0, 3238.3, 3281.9, 3425.0 | 3006.9, 3357.0, 3284.6, 3014.5 | 3090.0 / 3260.1 / 3149.5 |

## Offline harness (`tools/qa/bench.py --series 3`, headless, a local page)

Medians of 15 runs (3 series of 5 after a warm-up); lower is better.

| Measure | Thoron | Thorium | Chrome |
|---|---|---|---|
| Start-up (ms) | 500.0 | 453.0 | 657.0 |
| Memory, 1 tab (MB) | 298.7 | 384.1 | 342.6 |
| Memory, 20 tabs (MB) | 660.1 | 789.3 | 728.5 |
| Idle CPU (% of the processor) | 0.0 | 0.6 | 0.0 |

The medians of the series agreed within 3 % for memory and idle CPU (Thorium's idle CPU within 18 %, at 0.5 to
0.6); start-up did not, for any of the three, on this PC in use (see
[2026-11-25-series-repeatability.md](2026-11-25-series-repeatability.md)).

## What it says

- Speedometer: Thoron first, ahead of Thorium and Chrome. JetStream: Thoron and Thorium even, Chrome a little
  behind. MotionMark: all three within the spread of their own runs (one Thoron run fell to 1719).
- Memory: Thoron uses the least, about 85 MB less than Thorium and 45 MB less than Chrome with one tab, 130 MB and
  70 MB less with 20. Idle: Thoron and Chrome at 0, Thorium at 0.6 % of the processor.
- Start-up: no conclusion on this PC; it moves with the PC's other work more than between the browsers.
