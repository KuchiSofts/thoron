# Thoron

Thoron is a web browser for Windows, based on [Thorium](https://github.com/Alex313031/thorium) and
Chromium. It adds a built-in ad blocker (Thoron adblock), a mail notifier (Thoron M-Notifier), signed
updates from inside the browser, and import from the browser you use now. It is an independent project by
KuchiSofts.

![Thoron adblock's shield in the address bar: its menu opens, blocking is turned off for a demo news page and then on again](https://github.com/KuchiSofts/thoron/raw/main/docs/media/thoron-adblock.gif)

## Status

- Thoron 0.1.5, the first public release, is out for Windows 11 x64, built on Chromium 159.0.8154.34:
  [download `ThoronSetup.exe`](https://github.com/KuchiSofts/thoron/releases/latest/download/ThoronSetup.exe) or pick a file from the [latest release](https://github.com/KuchiSofts/thoron/releases/latest).
- Linux and ARM64 follow; until then those packages exist only for people who build Thoron themselves
  ([Building from source](Building-from-source)).
- Windows comes first. The Linux packages (x64 and ARM64) are built and tested on clean Ubuntu test
  machines, and follow once Windows releases run smoothly.
- Windows on ARM64 has an installer and a portable package. ARM64 builds stay labelled beta until people
  have tested them on real devices.
- Thoron's Windows programs are not Authenticode-signed yet, so Windows warns about an unknown publisher.
  Check each download with its signed checksum list first ([Verifying downloads](Verifying-downloads)).

## Speed and memory

![Thoron against Thorium M156 and Chrome 158: Speedometer 3.0 28.5, 26.8 and 25.8; JetStream 2.1 347, 349 and 333; memory with 1 tab 299, 384 and 343 MB; with 20 tabs 660, 789 and 729 MB](https://github.com/KuchiSofts/thoron/raw/main/docs/media/speed-0.1.5-light.svg)

On one Windows 11 PC, Thoron scored highest on Speedometer 3.0 and used the least memory of the three; on
JetStream and MotionMark the three came out even. The runs and the method are in the
[report](https://github.com/KuchiSofts/thoron/blob/main/docs/perf/2026-11-27-first-release.md).

## Start here

1. Pick how you want to run it: installed ([Install](Install)) or as a folder you can carry around
   ([Portable](Portable)). On Linux, see [Install on Linux](Install-on-Linux).
2. Check the download before you run it ([Verifying downloads](Verifying-downloads)).
3. At the first start, bring your bookmarks, passwords and open tabs over
   ([Import and default browser](Import-and-default-browser)).
4. Thoron adblock is already on. The shield in the address bar is its menu ([Ad blocking](Ad-blocking)).
5. Leave updates to Thoron ([Updates](Updates)).

If something does not work, start with [Troubleshooting](Troubleshooting).

## Pages

### Using Thoron

- [Install](Install): ThoronSetup, the full installer, which build fits your processor, removing Thoron.
- [Install on Linux](Install-on-Linux): the `.deb`, the APT repository, the portable folder, a per-user install.
- [Portable](Portable): the portable folder, USB drives, moving it to another PC, the passphrase lock.
- [Updates](Updates): how Thoron updates itself, the About page, the update modes, rolling back.
- [Import and default browser](Import-and-default-browser): what comes over from which browser, and the
  first start.
- [Versions](Versions): Thoron's version and the Chromium build number.
- [Troubleshooting](Troubleshooting): the messages you may see and what to do about each.
- [Questions and answers](Questions-and-answers)

### Features

- [Ad blocking](Ad-blocking): Thoron adblock, its shield and menu, the `chrome://adblock` dashboard, lists
  and your own rules.
- [Mail notifier](Mail-notifier): Thoron M-Notifier for Gmail and other mailboxes.

### Trust and safety

- [Privacy and security](Privacy-and-security): what is off by default, every host a fresh profile
  contacts, Safe Browsing, the sandbox, the release keys, reporting a vulnerability.
- [Verifying downloads](Verifying-downloads): `SHA256SUMS` and its minisign signature, step by step.

### For developers

- [Building from source](Building-from-source): the toolchain, the source layout, the build and its checks.
- The full guides in the repository:
  [install](https://github.com/KuchiSofts/thoron/blob/main/docs/user/INSTALL.md),
  [install on Linux](https://github.com/KuchiSofts/thoron/blob/main/docs/user/INSTALL_LINUX.md),
  [import](https://github.com/KuchiSofts/thoron/blob/main/docs/user/IMPORT.md),
  [updates and rollback](https://github.com/KuchiSofts/thoron/blob/main/docs/user/UPDATES.md),
  [portable passphrase](https://github.com/KuchiSofts/thoron/blob/main/docs/user/PORTABLE_PASSPHRASE.md),
  [build on Windows](https://github.com/KuchiSofts/thoron/blob/main/docs/build/WINDOWS.md) and
  [on Linux](https://github.com/KuchiSofts/thoron/blob/main/docs/build/LINUX.md).
- What changed: the [changelog](https://github.com/KuchiSofts/thoron/blob/main/CHANGELOG.md). What is
  next: the [roadmap](https://github.com/KuchiSofts/thoron/blob/main/ROADMAP.md).

## What Thoron promises

These apply from the first release. The roadmap says what is still open.

- Your data stays yours. An update or an import never deletes, moves or changes your profile, and there is
  no telemetry.
- The browser refuses an update that is unsigned, altered or older than what you have.
- A security fix comes within 7 days of a Chrome release that fixes an actively exploited bug, and each new
  Chrome major version within 14 days. Both are targets.
- Every release is built from a tagged commit, and its build details (Chromium version, toolchain, the
  commit) ship in `BUILDINFO.json`. What a release is built from is in the repository, and anyone can check
  it.
- Every change taken from upstream Thorium or Chromium passes an automatic audit and a human review before
  it lands.
- Everyone whose work Thoron builds on is named in
  [CREDITS.md](https://github.com/KuchiSofts/thoron/blob/main/CREDITS.md), with every licence in
  [NOTICE](https://github.com/KuchiSofts/thoron/blob/main/NOTICE).
