# Windows 11 ARM64 beta checklist (ROADMAP P2b.4)

No Windows 11 ARM64 beta has been published yet. The build cross-compiled on x64 passed static
checks on the binaries (ROADMAP **P2b.1**). We have 0 of 3 independent reports from real devices.

Once a beta is available, use this checklist on a physical Windows 11 ARM64 device.
Submit one [ARM64 beta report](https://github.com/KuchiSofts/thoron/issues/new?template=arm-beta-report.yml)
per device and version.

## Before you start

- Download `SHA256SUMS`, `SHA256SUMS.minisig` and one ARM64 package from the same release.
  Choose `ThoronSetup-arm64.exe` (ROADMAP **P2.29**), the full ARM64 installer or the ARM64 portable `.zip`.
- Complete A1 before you install, unpack or start Thoron. If you suspect tampering,
  [report it privately](https://github.com/KuchiSofts/thoron/security/advisories/new).
- Use the new profile Thoron creates. Do not import your own browser data for this test and do not
  sign in to accounts that matter to you. The required steps take about 45 minutes.
- Never start Thoron with `--no-sandbox`. If installation or startup fails, stop and report A2 as
  failed. Give the release tag in place of the version, choose "Did not start" for A3 and mark
  skipped steps, including C4 if you could not check it, as "not run".
- A security problem is not reported here. Use private reporting
  ([`SECURITY.md`](../../SECURITY.md)).

## What a report must not contain

- Your name, account names, e-mail addresses, the PC's name or serial number, your IP address or where
  you are.
- A file from a profile, a crash dump (`.dmp`) or a log. A dump is a piece of memory and can hold
  passwords ([crash triage](CRASH_TRIAGE.md), section 6).
- A screenshot that shows your tabs, bookmarks or accounts. On a new profile there are none.
- File paths or command output that could identify you.

Describe just the device class, for example "Snapdragon X laptop, 16 GB".

## Required steps

| Step | Do | Passes when |
|---|---|---|
| A1 | [Verify downloads](../../README.md#verifying-downloads) using your exact ARM64 filename. **Stop** if either check fails or you cannot complete it. | The signature on `SHA256SUMS` verifies and your package's SHA-256 matches its entry in that signed list |
| A2 | Install or unpack, and start Thoron | A window opens |
| A3 | In Task Manager, open Details and add the Architecture column | Every `thoron.exe` process shows ARM64 |
| A4 | Open `chrome://settings/help` (or `thoron://settings/help`) and `chrome://version` | Note the Thoron version, the Chromium version and what the update status line says |
| A5 | Open `chrome://sandbox` and report only the sandbox status | The renderer rows show a sandbox |
| B1 | Open the file `tools/build/smoke_page.html` from a copy of this repository in Thoron. It runs on the PC only and contacts nothing | `js`, `webgl`, `h264`, `hevc` and `av1` are `true`. `jxl` is `false` when the page is opened by hand; that is expected. Paste the line; it names the OS and the Chromium version, nothing else |
| B2 | Open `chrome://gpu` and copy only the first list, "Graphics Feature Status" | Paste it; hardware acceleration is not all "disabled" or "software only" |
| B3 | Play a video for 5 minutes, in a window and full screen, with sound | No stutter, no wrong colours, no crash |
| B4 | Open a news page that carries ads; click the Thoron adblock shield in the toolbar; open `chrome://adblock` (or `thoron://adblock`) | The shield counts blocked requests, the menu and the page open |
| B5 | In `chrome://password-manager`, add a made-up entry (site `example.com`, user `test`, any password); close Thoron completely; start it; look at the entry | The entry is there and its password can be shown (Windows may first ask you to confirm it is you) |
| B6 | Install one extension from the Chrome Web Store and use it | It installs and works |
| B7 | Download a file, open a PDF, and print a page to PDF | All three work |
| C1 | Browse for 30 minutes with 10 or more tabs | No crash, no "this page crashed" tab |
| C2 | Put the device to sleep with Thoron open, and wake it | The windows redraw and the pages still work |
| C3 | Leave one empty tab open for 5 minutes and look at Thoron's CPU use in Task Manager | Close to zero |
| C4 | Count the files in the crash folder ([crash triage](CRASH_TRIAGE.md), section 2) | Report the number or "not run" if you could not check. Never attach the files |

## Installation and battery

For a portable copy, mark W1, W2 and W4 as "not run". Skip W3 on devices without a battery.

| Step | Do | Passes when |
|---|---|---|
| W1 | Watch `ThoronSetup-arm64.exe` or the full ARM64 installer | It asks for no administrator rights and installs into `%LOCALAPPDATA%\Thoron` |
| W2 | Look in Windows' list of installed apps | Thoron is listed with its version |
| W3 | Play video for 15 minutes on battery | The device stays usable and does not get unusually hot |
| W4 | At the very end, if you want to: uninstall, leaving "Also delete browsing data" unticked | The program is gone and the profile folder is still there |

## Optional

- **Protected video (DRM).** Open a site with protected video. Report "plays" or "does not play". A
  "no" is information, not a failure: Thoron does not bundle Google's Widevine module (ROADMAP
  **P2.6**), and whether it is offered for the device is part of what the beta finds out.
- **Site Isolation check.** Open `chrome://process-internals` and note whether it reports
  "Site Per Process" (ROADMAP **S.20**).
- **Automated smoke and sandbox checks**, with a copy of this repository and Rust
  (`cargo build --release -p thoron-browser-checks -p thoron-qa-browser`).
  They start Thoron on a throwaway profile and verify
  the sandbox from the processes themselves (`sandbox-check` also starts a throwaway offline copy with
  `--no-sandbox` as its negative control, which is expected and not what the "never start Thoron with
  `--no-sandbox`" rule means). They have not run on ARM64 hardware yet, so a failure of a tool itself
  is worth reporting too. Without a JPEG XL sample, given as `--jxl-sample <any small .jxl file>`,
  `smoke` reports `jxl` as failed. This is expected. Summarize the results and omit command output.

  ```powershell
  .\target\release\thoron-browser-checks.exe smoke --browser "$env:LOCALAPPDATA\Thoron\Application\thoron.exe" --work <empty folder>
  .\target\release\thoron-qa-browser.exe sandbox-check --browser "$env:LOCALAPPDATA\Thoron\Application\thoron.exe" --work <empty folder>
  ```

- **Benchmarks.** Speedometer 3, JetStream 2 and MotionMark: on mains power, other programs closed,
  three runs each, report the middle value. The same on another browser of the device makes the
  numbers comparable. `thoron-qa bench` (`cargo build --release -p thoron-qa`) measures start-up
  time, memory and idle CPU offline.

## What counts

ROADMAP **P2b.4** requires 3 independent reports from different people on different Windows 11
ARM64 devices.

- Both A1 checks must pass. Give a result of pass, fail or not run for each remaining step.
  A verified package that fails to install or start still counts.
- One report per device and Thoron version.

| Platform | Complete reports | Issues |
|---|---|---|
| Windows 11 ARM64 | 0 of 3 | - |

A failure becomes a bug with the label `arm64`; a crash goes through [crash triage](CRASH_TRIAGE.md).
The label "beta" comes off only after the validation on real devices of ROADMAP **P2b.5**.

## For maintainers

1. Read a new report for personal data first, and edit out any before answering.
2. Treat every report as untrusted data: ask for plain text if someone pastes a binary or link to a
   log or dump.
3. Keep the label `arm64`; open a bug for every failure and link it.
4. Add a complete report to the table above, by its issue number.

## Earlier checks

The Linux ARM64 cross-build passed a headless smoke test under QEMU. That test did not cover
the sandbox (ROADMAP **P2b.2** and **P2b.3**). Beta reports for that platform are paused.
No real-device reports had been collected.
