# Python against Rust: Thoron's tools before and after the port (2026-12-11)

ROADMAP **Q.10**. The programs around the browser (checks, release and update tools, session readers, the
renaming of the Chromium tree) were Python until December 2026 and are Rust now. The browser itself is
Chromium's C++ and was not part of the port. This report measures twelve everyday tasks, each run by the last
Python version of its tool and by its Rust program, on the same inputs, on the same PC, in the same hour.

![Time to finish](2026-12-11-python-and-rust/python-rust-time.png)

## Results

| Task | Python | Rust | Faster | Python memory | Rust memory |
|---|---:|---:|---:|---:|---:|
| Compare two versions (`version check`) | 57 ms | 7.4 ms | 7.7x | 10.0 MB | 1.0 MB |
| README roadmap check | 58 ms | 13 ms | 4.4x | 12.4 MB | 3.1 MB |
| Check every document | 222 ms | 181 ms | 1.2x | 14.6 MB | 5.3 MB |
| Patch licence check (186 patches) | 69 ms | 11 ms | 6.1x | 9.7 MB | 0.9 MB |
| Patch series diff between two commits | 442 ms | 321 ms | 1.4x | 35.1 MB | 27.8 MB |
| Sign an update manifest (Ed25519) | 158 ms | 9.7 ms | 16.3x | 17.4 MB | 0.7 MB |
| Read a Chrome session, 500 tabs | 167 ms | 19 ms | 9.0x | 79.0 MB | 6.0 MB |
| Read a Firefox session, 500 tabs | 144 ms | 33 ms | 4.4x | 75.9 MB | 17.9 MB |
| Renaming of the Chromium tree, dry run | 7,482 ms | 5,400 ms | 1.4x | 67.8 MB | 13.3 MB |
| Audit a package's files (0.1.1's installer, 476 MB) | 63 ms | 13 ms | 5.0x | 9.5 MB | 1.5 MB |
| PE check of every `.exe` and `.dll` of 0.1.1 | 169 ms | 119 ms | 1.4x | 324 MB | 313 MB |
| Audit the 0.1.1 portable `.zip` (200 MB) | 2,553 ms | 1,035 ms | 2.5x | 16.6 MB | 3.6 MB |

Times are medians of the wall time from start to exit. Memory is the peak private memory of the process.
Every task gave the same output in both languages: the same exit code, the same text on stdout and stderr, and
for the signing, the same signature file byte for byte. The raw numbers, with minimum and maximum and the CPU
time of each process, are in [2026-12-11-python-and-rust.json](2026-12-11-python-and-rust.json).

![Peak memory](2026-12-11-python-and-rust/python-rust-memory.png)

## Why each one is faster, or only a little faster

- Short tasks finish 4x to 16x sooner. Most of a short Python run is Python itself: the interpreter starts and imports its
  modules before the tool's first line runs, about 45 ms of CPU on this PC. A Rust program is one file that is
  ready to run when it is loaded; comparing two versions takes 7 ms in all.
- Signing a manifest is 16x faster and takes 24x less memory. Python loads the `cryptography` package and OpenSSL to sign.
  The Rust program carries only the Ed25519 code it needs.
- Session files are read 4x to 9x faster with 4x to 13x less memory. Python builds an object for every record of the file,
  each with its own header in memory. Rust reads the records into plain structures. The Firefox session holds
  2.4 MB of JSON after LZ4, and parsing that JSON is most of both runs, which is why its gain is smaller.
- The renaming of the Chromium tree gains only 1.4x. Most of both runs is spent in `git grep` over the Chromium
  tree, a program both languages start and wait for. Rust's own work took 3.1 s of CPU against Python's
  7.2 s, but the wait for `git` is the same in both.
- The patch series diff gains 1.4x for the same reason. Most of it is also `git`: reading the patch series at two commits.
- Checking every document gains 1.2x. Most of it is reading 824 files from disk. This task was slower in Rust
  (298 ms against 231 ms) when it was first measured. The Rust check worked out each file's shown path, which
  costs two lookups of real paths in Windows, for every file it scanned, even one with no problem to show. It
  now does that only for a file that has a problem, with the same output, and is faster than Python.
- Auditing the portable `.zip` was slower in Rust too (3,173 ms against 1,649 ms) when first measured. The audit
  unpacks every file of the package to check its CRC-32, and the Rust zip reader unpacked with an inflater of
  its own that copies zlib's checks one step at a time, so that damaged data fails where and as Python's zlib
  fails. Python's zlib is optimised C. Now each file is first unpacked with zlib-rs (a Rust port of zlib,
  through flate2) and is accepted when it ends exactly at its size with its CRC-32; only a file that does not is
  read again the exact way, so damaged packages still get Python's words. The audit is now 2.5 times as fast
  as Python (measured last, while the PC was busier than for the other rows: both sides took longer). zlib-rs and not miniz_oxide: miniz_oxide reads a distance that points before the start of the
  data as zeros, where zlib refuses it ("invalid distance too far back"); a test keeps that case.
- The PE check takes as much memory in both languages: both read each program file whole, and the largest,
  `chrome.dll`, sets the peak. Its import tables can sit anywhere in the file, so reading only parts of it
  would save memory but not time; the check runs once per release.

## How it was measured

- Python: each tool as it was in the commit before its removal from the repository, so the last version, the
  one the Rust port copies. Python 3.12.8, run as `python.exe -I` (no launcher in between).
- Rust: the workspace built with its release profile (thin LTO, one code generation unit), as releases ship it.
- Inputs: this repository's documents, roadmap and patch series. A Firefox session of 500 made-up tabs, and
  the Chrome session Thoron's import writes from it into a test profile. An update manifest made by the tool's
  own `example` command, signed with a key made for the test. The Chromium 159 tree of the current build. The
  files of the 0.1.1 release (its installer's files and its portable `.zip`). No real profile was read.
- Runs: two warm-up runs of each side, then 20 runs (the short tasks), 10 (the others) or 5 (the tree),
  Python and Rust taking turns, starting side alternating, so a busy moment of the PC falls on both.
- Measures: Windows' own counters of each process: wall time with the high-resolution clock, CPU time
  (`GetProcessTimes`, which counts in steps of 15.6 ms), and peak working set and peak private memory
  (`GetProcessMemoryInfo`).
- The PC: Windows 11 x64 with 32 hardware threads, in use. A Chromium build ran on two of its threads the
  whole time. The tasks run on one thread each, so they had free threads, but runs of the same task still
  spread (from 5 % to 75 % between the fastest and the slowest of a short one), so read the gains as rounded.

## Side by side

Replays of the measured median times. The short tasks are slowed down 10 times so that the Rust side can be
seen at all.

![Reading a Chrome session of 500 tabs](2026-12-11-python-and-rust/replay-chrome-session.gif)

![Signing an update manifest](2026-12-11-python-and-rust/replay-manifest-sign.gif)

![The renaming of the Chromium tree, real time](2026-12-11-python-and-rust/replay-identity.gif)

## What this does not measure

The QA checks. Each one starts the browser, a Windows Sandbox or a Linux test machine and waits for it: a run
takes from half a minute to many minutes, of which the check's own code is a few milliseconds. Python against
Rust there measures the browser and the test machine, not the port. The release script's steps are the tools
measured above, run one after another.

The browser. Thoron's speed in use (start-up, pages, memory of tabs) is Chromium's C++ and its build settings,
measured by the Q.1 suite ([2026-11-20](2026-11-20-thoron-and-chrome-158.md),
[2026-11-27](2026-11-27-first-release.md)). The port changes how fast the tools around it run, and that they
need no Python.
