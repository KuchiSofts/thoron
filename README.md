<div align="center">

<img src="branding/thoron/thoron-logo.svg" alt="Thoron logo" width="112" height="112">

# Thoron

**A fast, secure and private browser for Windows, based on Thorium and Chromium.**<br>
Ad blocking and a mail notifier are part of the browser, and every update is signed.

[![Checks](https://github.com/KuchiSofts/thoron/actions/workflows/checks.yml/badge.svg?branch=main)](https://github.com/KuchiSofts/thoron/actions/workflows/checks.yml) [![Release](https://img.shields.io/github/v/release/KuchiSofts/thoron?style=flat-square&color=F72F8E&label=release)](https://github.com/KuchiSofts/thoron/releases/latest) [![Downloads](https://img.shields.io/github/downloads/KuchiSofts/thoron/total?style=flat-square&color=7B2FF7)](https://github.com/KuchiSofts/thoron/releases) <!-- progress-badge:start -->[![Roadmap progress](https://img.shields.io/badge/roadmap-92%25-7B2FF7?style=flat-square)](#roadmap)<!-- progress-badge:end --> [![Chromium](https://img.shields.io/badge/Chromium-160.0.8195.80-24292f?style=flat-square)](CHANGELOG.md) [![Platforms](https://img.shields.io/badge/platform-Windows%2011%20x64%20%7C%20ARM64-24292f?style=flat-square)](#platforms) [![License](https://img.shields.io/badge/license-BSD--3--Clause-24292f?style=flat-square)](LICENSE.md)

[Features](#features) · [Speed](#speed-and-memory) · [Screenshots](#screenshots) · [Download](#download) · [Verify](#verifying-downloads) · [Roadmap](#roadmap) · [Build](#building-from-source) · [Wiki](https://github.com/KuchiSofts/thoron/wiki)

<br>

<img src="docs/media/thoron-adblock.gif" alt="Thoron adblock on a demo news page: the shield shows 7 blocked; its menu turns blocking off for the site, the ads come back, and one more click blocks them again">

<sub>Thoron adblock on a demo page: blocking turned off for the site, the ads come back, and it is turned on again.</sub>

<br><br>

<a href="https://github.com/KuchiSofts/thoron/releases/latest/download/ThoronSetup.exe"><img src="https://img.shields.io/badge/Download%20for%20Windows-ThoronSetup.exe-7B2FF7?style=for-the-badge&logo=windows11&logoColor=white" alt="Download Thoron for Windows (ThoronSetup.exe)"></a>
<a href="https://github.com/KuchiSofts/thoron/releases/latest"><img src="https://img.shields.io/badge/All%20downloads-portable%20and%20full%20installers-24292f?style=for-the-badge" alt="All downloads: portable packages and full installers"></a>

<sub>Windows 11 x64 · installs for your account, no administrator rights · picks the fastest build for your processor</sub>

</div>

> [!TIP]
> **Thoron 0.1.13 is out** for Windows 11 x64. `ThoronSetup.exe` installs it and
> every release after it; an installed Thoron updates itself. What is in it:
> [release notes](https://github.com/KuchiSofts/thoron/releases/latest).

## What Thoron is

Thoron is an independent browser based on [Thorium](https://github.com/Alex313031/thorium) by Alex313031,
which is built on Chromium. It keeps the speed work it inherits and adds what a browser you use every day needs: an
ad blocker inside the browser, a mail notifier, updates that are checked before they are installed, and an
import that brings everything over from your old browser without changing it.

*Thoron* is the gas that thorium turns into as it decays: a browser that comes from Thorium.

Thoron is not affiliated with or endorsed by the Thorium project or Google.

## Features

<table>
<tr>
<td width="50%" valign="top">
<img src="docs/media/icons/adblock.svg" width="28" height="28" alt=""><br>
<b>Thoron adblock</b><br>
Built into the browser and on by default. It reads uBlock Origin's filter lists, starts before a page's
scripts run, and measured about 5% faster per page than uBlock Origin on real sites, with the same blocking.
The shield in the toolbar shows what it blocked, and turns it off for a site in one click.
</td>
<td width="50%" valign="top">
<img src="docs/media/icons/mail.svg" width="28" height="28" alt=""><br>
<b>Thoron M-Notifier</b><br>
New mail of every Google account you are signed in to, and of any mailbox you add by address and password
(Proton Mail through Proton Mail Bridge too), next to the address bar. It never asks for your Google password.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/media/icons/updates.svg" width="28" height="28" alt=""><br>
<b>Updates you can trust</b><br>
Thoron checks the signature of the update manifest and the SHA-256 of every download before it installs a
new version, refuses anything older than what you have, and asks for one relaunch. An update never touches
your profile.
</td>
<td valign="top">
<img src="docs/media/icons/import.svg" width="28" height="28" alt=""><br>
<b>Moves you in</b><br>
Brings over bookmarks, history, passwords, settings, extensions, and your open tabs and tab groups from
Chrome, Edge, Brave, Vivaldi, Opera, Thorium and Firefox. Your old browser is only read, never changed.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/media/icons/portable.svg" width="28" height="28" alt=""><br>
<b>Portable</b><br>
A package that runs from any folder or USB drive (exFAT, FAT32 or NTFS) and keeps its profile beside it. It
updates itself like an installed Thoron. On a write-protected drive it starts nothing, so nothing is written
to the PC instead.
</td>
<td valign="top">
<img src="docs/media/icons/processor.svg" width="28" height="28" alt=""><br>
<b>The right build for your processor</b><br>
Builds for processors with AVX2, for older ones with SSE4.2, and for ARM64. The installer takes the fastest
one your PC can run, and the portable launcher says so when a package cannot run there.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/media/icons/privacy.svg" width="28" height="28" alt=""><br>
<b>Private by default</b><br>
No telemetry. The Google contacts a new Chromium profile makes without need are turned off, Chromium's
Gemini parts are off, and every address Thoron connects to is listed with the reason in
<a href="docs/security/NETWORK.md">NETWORK.md</a>.
</td>
<td valign="top">
<img src="docs/media/icons/signed.svg" width="28" height="28" alt=""><br>
<b>Releases you can check</b><br>
Every release is built from a tagged commit. Its checksums are signed with Thoron's minisign key, the Linux
packages with its APT key, and every upstream change is audited before it is merged.
</td>
</tr>
<tr>
<td valign="top">
<img src="docs/media/icons/video.svg" width="28" height="28" alt=""><br>
<b>Every common video format, smoothly</b><br>
H.264, H.265 (also 10-bit), AV1, VP9 and VP8 with AAC, Opus, Vorbis, MP3 and FLAC audio, also as streams.
A check plays each one at 1080p and 4K at 60 frames a second: at most 1 frame in 240 dropped, decoded by the
graphics card where the PC can (<a href="docs/qa/VIDEO.md">results</a>).
</td>
<td valign="top">
<img src="docs/media/icons/connect.svg" width="28" height="28" alt=""><br>
<b>Works with your tools</b><br>
Extensions install from the Chrome Web Store, and programs that talk to them through native messaging, such
as a password manager or a download manager, find Thoron whether they registered for Thoron, Thorium,
Chromium or Chrome.
</td>
</tr>
</table>

## Speed and memory

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/speed-0.1.5-dark.svg">
  <img src="docs/media/speed-0.1.5-light.svg" alt="Thoron against Thorium M156 and Chrome 158. Speedometer 3.0: Thoron 28.5, Thorium 26.8, Chrome 25.8. JetStream 2.1: Thoron 347, Thorium 349, Chrome 333. Memory with 1 tab: Thoron 299 MB, Thorium 384 MB, Chrome 343 MB. With 20 tabs: 660, 789 and 729 MB." width="100%">
</picture>

Thoron scored highest on Speedometer 3.0, which measures how quickly web apps respond: 28.5, against
Thorium's 26.8 and Chrome's 25.8. It also used the least memory, about 85 MB less than Thorium and 45 MB less
than Chrome with one tab and 130 MB and 70 MB less with twenty, and no processor time at idle. On JetStream and
MotionMark the three came out even, within the spread of their own runs.

Measured on one PC, one browser after the other, with Thoron's ad blocker on. Every run, the method and what it
does not show are in the [report](docs/perf/2026-11-27-first-release.md); each release is measured against the
one before it ([Q.9](ROADMAP.md#quality--performance-q)).

## Screenshots

<div align="center">

<img src="docs/media/thoron-m-notifier.gif" alt="Thoron M-Notifier: a new message arrives, the envelope shows 1, and its menu lists the newest messages of a made-up mailbox">

<sub>Thoron M-Notifier: a new message arrives and its menu lists the newest mail (a test mailbox with made-up messages).</sub>

<br><br>

<img src="docs/media/thoron-adblock-dashboard.png" alt="chrome://adblock, the Overview tab" width="49%">
<img src="docs/media/thoron-adblock-lists.png" alt="chrome://adblock, the Filter lists tab" width="49%">

<sub>The ad blocker's dashboard at <code>chrome://adblock</code>: the overview and the filter lists.</sub>

</div>

## Download

**[Download ThoronSetup.exe](https://github.com/KuchiSofts/thoron/releases/latest/download/ThoronSetup.exe)**,
or pick a file from the [latest release](https://github.com/KuchiSofts/thoron/releases/latest). Every
release has:

| File | What it is |
|---|---|
| `ThoronSetup.exe` | A small installer that always installs the newest release. The one link that stays valid. |
| `thoron-<version>-<variant>-installer.exe` | The full installer of that release, for a PC with no network or for a version kept on file. |
| `thoron-<version>-<variant>-portable.zip` | The portable package: unpack it anywhere and start `Thoron.exe`. |
| `thoron-<version>-win-x64-tools.zip` | Small tools to run beside Thoron: they bring a whole Thorium profile, open tabs and Chrome's saved passwords over ([how](docs/user/IMPORT.md)), take a Thorium portable folder over, and move an install from before the program rename over. |
| `SHA256SUMS`, `SHA256SUMS.minisig` | The checksums of every file, and their signature. |

Thoron installs for your Windows account, without administrator rights, and offers to import from your other
browser. After that it updates itself; you can also look for an update on its About page or turn automatic
updates off, and from 0.1.12 go back there to the release it ran before (a portable copy from 0.1.13). The [wiki](https://github.com/KuchiSofts/thoron/wiki) walks through installing, importing,
updating and the portable package.

Thoron has its own version numbers (the first public release is **0.1.5**); the About page shows it with the Chromium
version it is built on. What changed in each version is in the [changelog](CHANGELOG.md).

## Verifying downloads

Each release has `SHA256SUMS` and its signature `SHA256SUMS.minisig`, made with Thoron's minisign key:

```
RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf
```

Check both: the signature proves that `SHA256SUMS` comes from Thoron, and the checksum proves that your file
is the one it lists. [minisign](https://jedisct1.github.io/minisign/) runs on Windows and Ubuntu.

```powershell
# Windows (PowerShell)
minisign -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf   # 1. the list is genuine
Get-FileHash .\thoron-<version>-win-x64-avx2-installer.exe -Algorithm SHA256  # 2. compare with its line
```

```shell
# Ubuntu
minisign -Vm SHA256SUMS -P RWRDocGSocH5oNG44mARtklr1fwkUNQ5SaVcmWu0TCRkf196n/H6Wruf   # 1. the list is genuine
sha256sum --check --ignore-missing SHA256SUMS                                          # 2. your file matches it
```

The APT repository is signed with the OpenPGP key `82F8C3647375F9842EECD9F74CA0C6EA3B45335B`. Both keys are
also in [docs/release/keys](docs/release/keys) and built into Thoron, and every release's notes repeat them.
How they were made and how they are kept: [docs/release/KEYS.md](docs/release/KEYS.md).

Windows programs are not Authenticode-signed yet, so SmartScreen warns the first time you run the installer.
Verify the download as shown above, then choose **More info** and **Run anyway**.

## Platforms

| Platform | When | Packages |
|---|---|---|
| Windows 11 x64 (AMD and Intel) | **Available**: 0.1.13 | `ThoronSetup.exe`, the full installer, the portable `.zip` |
| Windows 11 ARM64 | Beta (not published yet) | `ThoronSetup-arm64.exe`, the full installer and the portable `.zip` |
| Ubuntu 24.04 and 26.04 LTS, x64 and ARM64 | After Windows | A `.deb` from a signed APT repository, and a portable `.tar.xz` |

ARM64 builds stay marked beta until they have been tested on real devices.

## Roadmap

Generated from [`ROADMAP.md`](ROADMAP.md) on every change.

<!-- roadmap:start -->
### 92% complete

`██████████████████░░` **286 of 311** tasks done · 20 in progress · updated 2027-01-01

#### Phases

| | Area | Progress | Done |
|:-:|---|---|--:|
| ✅ | **P0** [Foundation](ROADMAP.md#p0---foundation) | `████████████████████` 100% | 11 / 11 |
| ✅ | **P1** [Build environment](ROADMAP.md#p1---build-environment) | `████████████████████` 100% | 10 / 10 |
| 🔄 | **P2** [First release](ROADMAP.md#p2---first-release) | `███████████████████░` 96% | 45 / 47 |
| 🔄 | **P2b** [ARM64](ROADMAP.md#p2b---arm64) | `████████████░░░░░░░░` 60% | 3 / 5 |
| 🔄 | **P3** [Updater v1 + Import](ROADMAP.md#p3---updater-v1--import) | `███████████████████░` 95% | 52 / 55 |
| 🔄 | **P4** [Updater v2](ROADMAP.md#p4---updater-v2) | `██████████████████░░` 91% | 10 / 11 |
| 🔄 | **P5** [Quality](ROADMAP.md#p5---quality) | `███████████████████░` 95% | 86 / 91 |

#### Tracks

| | Area | Progress | Done |
|:-:|---|---|--:|
| 🔄 | **S** [Security](ROADMAP.md#security-s) | `████████████████░░░░` 79% | 22 / 28 |
| 🔄 | **Q** [Quality & performance](ROADMAP.md#quality--performance-q) | `█████████████░░░░░░░` 67% | 12 / 18 |
| ✅ | **D** [Docs](ROADMAP.md#docs-d) | `████████████████████` 100% | 12 / 12 |
| ✅ | **L** [Legal & licensing](ROADMAP.md#legal--licensing-l) | `████████████████████` 100% | 8 / 8 |
| ✅ | **B** [Branding](ROADMAP.md#branding-b) | `████████████████████` 100% | 8 / 8 |
| ✅ | **R** [Rust tools](ROADMAP.md#rust-tools-r) | `████████████████████` 100% | 7 / 7 |

#### Now

- 🔄 **P2.29** Which `ThoronSetup.exe` a release of several variants carries
- 🔄 **P2b.4** Beta programme: ARM issue template and community tester checklist
- 🔄 **P3.23** Updates from inside the browser, Linux
- 🔄 **P3.52** After three crashed starts of a new Chromium major version the person decides about the profile before the copy goes back
- 🔄 **P4.9** Portable passphrase encryption
- 🔄 **P5.3** Investigate the M156 Windows CPU spike and "Unknown Hard Error" (#1313) on Thoron builds

#### Up next

- ⬜ **P2.42** Release builds with Visual Studio 2026, the toolchain Chromium 160 packages for its own builds and the build guide names
- ⬜ **P2b.5** Real-device validation (Windows-on-ARM laptop, ARM64 Linux device); beta label removed
- ⬜ **P3.55** What a halted release still owes

#### Every task

Generated from [ROADMAP.md](ROADMAP.md), where each task has its owner, its condition of done and its record.

<details>
<summary>✅ <b>P0 · Foundation</b> · 11 / 11</summary>

- ✅ **P0.1** Feature branch, private noreply commit identity, approved design committed
- ✅ **P0.2** Audit toolkit (`tools/audit`: `audit_diff`, `crx_id`, `compare_release`)
- ✅ **P0.3** Docs and privacy linter (`thoron-docs check`, `crates/docs`)
- ✅ **P0.4** Contributor credits generator (`thoron-credits`, `crates/credits`)
- ✅ **P0.5** `CREDITS.md` and `NOTICE`
- ✅ **P0.6** Thoron README; upstream's original README preserved at `docs/upstream/`
- ✅ **P0.7** This roadmap
- ✅ **P0.8** `SECURITY.md`, `CONTRIBUTING.md`, `CHANGELOG.md`
- ✅ **P0.9** Thoron icon concepts and the owner's choice (see B.1)
- ✅ **P0.10** Icon asset pipeline and generated icons (see B.2)
- ✅ **P0.11** Final verification and owner-approved push

</details>
<details>
<summary>✅ <b>P1 · Build environment</b> · 10 / 10</summary>

- ✅ **P1.1** Windows toolchain: Visual Studio 2026 (Desktop C++, ATL/MFC), Windows SDK 10.0.28000 plus Debugging Tools, pinned depot_tools, NTFS checkout on a fast local drive that is not cloud-synced
- ✅ **P1.2** Linux toolchain in WSL2 Ubuntu 24.04: ext4 disk of at least 150 GB, `install-build-deps`, x64 and arm64 sysroots
- ✅ **P1.3** Local-only worktree of gz83 tag `M156.0.8078.28` (`de9a1bc6`, never pushed); fetch Chromium 156.0.8078.28; apply the upstream patch series
- ✅ **P1.4** Reproduce the Windows x64 AVX2 build of M156
- ✅ **P1.5** Reproduce the Linux x64 build of M156 in WSL2
- ✅ **P1.6** `BUILDINFO.json` generator: Chromium tag, Thoron commit, depot_tools revision, VS/SDK versions, GN args hash, build time
- ✅ **P1.7** Smoke-test harness (`thoron-browser-checks smoke`): fresh profile; local pages for JS, WebGL, H.264/HEVC/AV1 video, JPEG XL; no crash dumps
- ✅ **P1.8** Manifest V2 / uBlock Origin viability on Chromium 158: apply the MV2 patches to 158 and load uBO 1.75
- ✅ **P1.9** Thoron build docs written from scratch and followed end-to-end
- ✅ **P1.10** Release build-matrix time budget (Windows/Linux × AVX2/SSE4, plus ARM64) against the G2 targets

</details>
<details>
<summary>🔄 <b>P2 · First release</b> · 45 / 47</summary>

- ✅ **P2.1** Branch `ks/M158`; rebase the upstream patch series from 156 to Chromium 158.0.8127.x
- ✅ **P2.2** Audit all upstream changes since `de9a1bc6` with `tools/audit` (S.1)
- ✅ **P2.3** Identity patch, Windows: product name Thoron, `%LOCALAPPDATA%\Thoron`, `HKCU\Software\Thoron`, new app GUID in `chromium_install_modes.h`, ProgIDs, AppUserModelID
- ✅ **P2.4** Identity patch, Linux: package `thoron-browser`, `.desktop` file, `~/.config/thoron`; the keyring entry stays `Chromium Safe Storage` (shared with Thorium, so imported passwords stay readable)
- ✅ **P2.5** About page: Thoron version, Chromium version, verbatim disclaimer, links to credits and changelog
- ✅ **P2.6** Widevine not bundled; fetched by Chromium's component updater at runtime
- ✅ **P2.7** Variants AVX2 and SSE4 for Windows x64 and Linux x64
- ✅ **P2.8** Windows packaging: Thoron mini_installer, portable `.zip` with launcher
- ✅ **P2.9** Linux packaging: `.deb` with an AppArmor profile for user namespaces, plus portable `.tar.xz`
- ✅ **P2.10** Signed APT repository on GitHub Pages (fixes the unsigned-repo problem of upstream #1164 and #1049)
- ✅ **P2.11** Key ceremony: Ed25519 release key (minisign) and APT signing key, offline root, encrypted backups
- ✅ **P2.12** Release script (`thoron-release release`): build matrix → package → `SHA256SUMS` → sign → `BUILDINFO` → **draft** GitHub release; sets the version and refuses a non-increasing one with `thoron-release version` (P2.14)
- ✅ **P2.13** `thoron-release changelog`: release notes generated from commit prefixes, upstream merges (author-credited), the Chromium version diff and security fixes (CVE and severity), patch changes, and issues
- ✅ **P2.14** Version scheme for Thoron rebuilds of the same Chromium version (4-part numeric, Windows-installer compatible)
- ✅ **P2.15** First draft release, Thoron 0.1.5 (Windows x64; first planned as 0.1.1 on 158.x for Windows and Linux x64)
- ✅ **P2.16** No silent Web Store installs: the inherited default apps install uBlock Origin from the Chrome Web Store into every new profile, contacting Google when the profile is created; Thoron ships its bundled, SHA-256-pinned uBlock Origin instead and installs nothing from the network without the user's consent
- ✅ **P2.17** Privacy review of the inherited build configuration, for example `enable_rlz = true` (Google's promotional RLZ library) and any other upstream GN arg that adds network contact or tracking
- ✅ **P2.18** uBlock Origin runs on 158: check whether `chrome.storage.managed.get` also hangs in the release configuration and for normally installed extensions; fix it (patch or configuration); verify cosmetic filtering with a normally installed extension in a visible window
- ✅ **P2.19** Thoron's own COM interface IDs (IElevator, tracing service): regenerate the checked-in MIDL output; needed before system-level installs, which register those interfaces
- ✅ **P2.20** Program and installer file names: `thoron.exe` instead of `thorium.exe`, the installer name, and no upstream updater remnants (`thor_ver`)
- ✅ **P2.21** Linux program and package names: `thoron` instead of `thorium` for the binary, the `.deb`/`.rpm` packages, the `.desktop` file and the icons; the developer test shell and the prebuilt `pak` tool are not packaged
- ✅ **P2.22** Linux dark mode on 158: check whether Chromium 158 follows a GTK theme switch on its own; if not, write Thoron's own fix (the inherited patch was not carried over, see `docs/build/M158_REBASE.md`)
- ✅ **P2.23** Check the hand-ported UI patches in a running 158 build: tab search button on the right (default) and on the left (flag), the 2024 UI, classic omnibox, rectangular tabs, custom tab width, open link in this tab
- ✅ **P2.24** Thoron's own version: `0.MINOR.PATCH`, starting at 0.1.1, shown on the About page, in `chrome://version`, in the installer and as the release tag (`v0.1.1`); the release script refuses a version that is not higher than the last release (it may skip numbers, since 2026-12-13); the four-part build version stays Chromium-based (`158.0.8127.<n>`), because websites, extensions, Chromium's component updates and the installer's upgrade order rely on it
- ✅ **P2.25** The browser's source in `main`: the patch series for Chromium 158 was only on the build machine; publish it as an overlay on a pinned upstream commit, so that `main` holds everything a release is built from and nothing else
- ✅ **P2.26** Repository hygiene and protection
- ✅ **P2.27** Upstream's M158 work after Thoron's base: gz83 `efc0fff` to `b288286` (37 commits, 2026-11-06 to 2026-11-20) audited and its fixes and features taken into the series on Chromium 158.0.8127.65
- ✅ **P2.28** Chromium 159 for the first release: Chrome 159 went stable on 2026-11-18 (159.0.8154.13), and Chrome 158 has no more security fixes once a newer major is out, so the first release is built on 159 (G2: 14 days from a new major)
- 🔄 **P2.29** Which `ThoronSetup.exe` a release of several variants carries
- ✅ **P2.30** Chromium 160 for the security release 0.1.9 (issue #133, Class B, 14 days from 2026-12-09)
- ✅ **P2.31** No local path in a shipped file: the seven Rust tools of the tools file carry the folder of the package cache they were built from, in the messages of the libraries they use (found 2026-12-17 by searching every file of 0.1.10; no user name, computer name or personal folder is in any shipped file, and the browser's own programs carry no such path)
- ✅ **P2.32** Chromium 160.0.8195.45 for the security release 0.1.11 (issue #160, Class C, 14 days from 2026-12-15)
- ✅ **P2.33** No test-only file in the Windows package: the installer's file list (`chrome.release`, changed by `mini_installer.patch`) names `content_shell.pak`, `shell_resources.pak` and `ui_resources_100_percent.pak`, which only test builds make, so a test build that leaves them in the out folder gets them packed (found 2026-12-20: the AVX2 package of 0.1.11 held all three; the package audit of the portable update check refused the first two, the files were moved out and the package made again before any release)
- ✅ **P2.34** The Linux package on Chromium 160: when the series moved to 160 the inherited Linux installer patch was left out (160 rewrote the installer code it replaces), so a 160 tree made no `.deb` and no portable package, and `thoron-identity` stopped on the Linux installer
- ✅ **P2.35** Chromium 160's two fixes to the Linux launcher wrapper, in upstream's per-variant wrappers (`other/thor_ver_linux/wrapper-*` at the pinned commit, which replace Chromium's): 160 turns off a POSIX mode the shell may inherit, and starts the browser without `exec -a "$0"`, which ran the wrapper again on every restart from inside the browser and chained two more `cat` processes each time (crbug.com/40555961)
- ✅ **P2.37** Two of Chromium 160's Linux packaging changes the ported installer patch does not take yet: the second desktop file (named by the app ID) is a full, visible copy of the package's own (160 drops its `MimeType` and `StartupWMClass`; the patch's template has no `@@EXTRA_DESKTOP_ENTRIES@@`, so `NoDisplay=true` never reaches it, as in 159), and `enable_snap_package` follows the Snap runtime's checkout where 159 had it false, though the patch's packaging builds no snap
- ✅ **P2.36** The Linux checks wait for dpkg's lock: a fresh test machine with networking on can run Ubuntu's unattended upgrades while a check installs, and `apt-get` then stops at once ("Could not get lock /var/lib/dpkg/lock-frontend")
- ✅ **P2.38** Chromium 160.0.8195.80 for the security release 0.1.12 (issue #217, class C, 14 days from 2026-12-17): Chrome's stable update of 2026-12-17 (159.0.8154.112) fixed 16 bugs, and four High ones that apply to Windows and Linux (CVE-2026-155244 Downloads, CVE-2026-155246 WebUI, CVE-2026-155250 Storage, CVE-2026-155251 Interstitials) reached Chromium's 160 branch only after 160.0.8195.45, the build of 0.1.11; tag 160.0.8195.80 holds all four. A newer 160 build is taken instead if Chrome Stable ships one before the 0.1.12 build starts
- ✅ **P2.39** The Chrome watch sees fixes the pinned build lacks when it is ahead of Chrome Stable: `thoron-audit chrome-watch` compares the pinned version with the newest Stable version only, so while the pin is an early stable build of a newer major (160.0.8195.45) it stayed quiet on 2026-12-17 to 2026-12-20, when Stable's update of the older major (159.0.8154.112) fixed bugs the pinned build did not have yet (issue #217)
- ✅ **P2.40** The Chrome watch reads the post of a version Chrome writes in short form, and fetches the feed over HTTPS only: `parse_blog_match` looks for the newest Stable version as written, but Chrome's posts name two builds as `160.0.8195.44/.45`, so a post that names the newest Windows build only that way is not found, and the "Security release" issue lists no CVEs and cannot see an exploit in the wild (class A): the post of 2026-12-16 names 160.0.8195.45 only as `.44/.45` (its log link ends at `.44`), and issue #160, opened for 160.0.8195.45, names no post and no CVE. The feed address the workflow fetches answers with a redirect to `http://feeds.feedburner.com/GoogleChromeReleases`, so the feed comes over plain HTTP; with `&redirect=false` the same 25 posts come over HTTPS with no redirect
- ✅ **P2.41** `thoron-build buildinfo` reads the toolchain and Chromium revision from the build
- ⬜ **P2.42** Release builds with Visual Studio 2026, the toolchain Chromium 160 packages for its own builds and the build guide names: the release scripts set `vs2026_install` (or use the environment `thoron-build win-env` sets up)
- ✅ **P2.46** The browser's own pages no longer show Chrome's logo: "About Thoron" in the settings menu still has it as its icon, which the changes of the other places (0.1.13 and P2.45) left out
- ✅ **P2.45** The icon in the tab of a new tab page is Thoron's own: it still shows Chrome's logo in grey (`IDR_NTP_FAVICON`, `chrome/app/theme/default_*_percent/common/favicon_ntp.png`), which the change of the other places in 0.1.13 left out; the What's New page and the contextual tasks page use the same picture
- ✅ **P2.44** (bug, Windows) An extension, a browser component or a cached package that updated while Thoron ran with full administrator rights opens again when Thoron later runs as an ordinary user. With User Account Control off, or in the built-in administrator account, Chromium unpacks each update in a Windows folder only administrators may open, and a move inside one disk keeps that folder's permissions, so every extension that updated that way then fails with `ERR_FILE_NOT_FOUND` although its files are whole
- ✅ **P2.43** The short messages ("Link copied", "Translated to English", "Thoron was updated") open in the middle of the window, half over the toolbar and half over the page, where many pages have their heading or their search box
- ✅ **P2.47** The upstream commit that `source/` builds on can always be fetched: `source/UPSTREAM.json` names commit `efc0fffc` of upstream's repository, and upstream has rewritten its branches since, so that commit is on none of them. GitHub still gives it to a fetch by its id (the checks and both build guides fetch it that way), but a commit no branch holds can be removed there at any time, and then nobody but us could build Thoron from `source/`

</details>
<details>
<summary>🔄 <b>P2b · ARM64</b> · 3 / 5</summary>

- ✅ **P2b.1** Windows ARM64 build, cross-compiled on the x64 host; installer and portable
- ✅ **P2b.2** Linux ARM64 build, cross-compiled with the arm64 sysroot; `.deb` and portable
- ✅ **P2b.3** Emulated smoke tests (qemu-user plus headless for Linux ARM64; static checks for Windows ARM64)
- 🔄 **P2b.4** Beta programme: ARM issue template and community tester checklist
- ⬜ **P2b.5** Real-device validation (Windows-on-ARM laptop, ARM64 Linux device); beta label removed

</details>
<details>
<summary>🔄 <b>P3 · Updater v1 + Import</b> · 52 / 55</summary>

- ✅ **P3.1** Update manifest schema v1 and spec `docs/update/MANIFEST.md` (channel, version, Chromium version, `critical`, `min_updater_version`, `expires`, per-variant full and delta entries)
- ✅ **P3.2** Manifest signing in the release script (Ed25519, detached signature)
- ✅ **P3.3** Updater core (C++, in-tree, BoringSSL): fetch over HTTPS, **verify the signature before parsing**, anti-downgrade, expiry handling
- ✅ **P3.4** Download and verify (size plus SHA-256) for full packages
- ✅ **P3.5** Staging and atomic swap: `<new>.staging` → verify every file → rename; keep N-1
- ✅ **P3.6** In-use update: Chromium's `new_thoron.exe` rename on Windows, and the launcher swap on Linux per-user and portable installs; relaunch badge
- ✅ **P3.7** Profile snapshot before major-version updates (critical files of all profiles, verified, last 2 kept, stored next to `User Data`)
- ✅ **P3.8** Rollback: restore N-1 plus the snapshot, with an explicit warning and confirmation
- ✅ **P3.9** About page updater states: checking, downloading %, ready to relaunch, up to date, cannot verify, error
- ✅ **P3.10** Scheduling without admin rights: Windows per-user task (Limited), Linux systemd user timer, portable only while running
- ✅ **P3.11** Update settings (auto / notify-only / off) and CLI `--check --apply --status --rollback`
- ✅ **P3.12** Portable launcher (a Windows `.exe` replacing the `.bat`; Linux shell launcher) with swap-on-start
- ✅ **P3.13** Import UI in the installer and in Settings → Import: detected browsers and profiles, per-type checkboxes, a "please close <browser>" prompt (never force-closes)
- ✅ **P3.14** Chromium-family import engine: copy, never move; verify (hash plus SQLite integrity); bookmarks, history, passwords, cookies, extensions, settings, autofill
- ✅ **P3.15** Tabs and tab-groups import: our own SNSS session parser (windows, tab order, groups with name, colour and collapsed state, pinned and active tab, per-tab history)
- ✅ **P3.16** Linux keyring check: Thoron keeps the `Chromium Safe Storage` entry that Thorium uses, so no key migration is needed; prove it on import
- ✅ **P3.17** Guided Chrome password import (Chrome's own CSV export → import → secure delete); never bypasses app-bound encryption
- ✅ **P3.18** Import report (counts per type, what was skipped and why; no secrets)
- ✅ **P3.19** One installer for good, `ThoronSetup.exe`: a small program that never changes with a release; it reads the signed update manifest, downloads the newest full installer, checks the signature and the SHA-256, and runs it
- ✅ **P3.20** Updates from inside the browser, Windows: a check on a schedule and from the About page, the signed manifest (P3.3), a verified download (P3.4), then Chromium's own installer applies the new version while the browser runs and the About page offers to relaunch; no profile is opened by the update
- ✅ **P3.21** First run on Windows: offers to import from the browsers it finds (P3.13, P3.14) and to make Thoron the default browser for web links and for the file types a browser opens; where Windows wants the person to confirm, it opens Windows' own page for it and takes nothing over silently
- ✅ **P3.22** Open tabs and tab groups in Settings' own import: the importer of Chromium-family browsers (P3.14) brings the source's last session too (its newest `Session_` and `Tabs_` files, copied and checked as `thoron-sessions import` does, restored once at the next start), with its own checkbox
- 🔄 **P3.23** Updates from inside the browser, Linux: a portable copy and a per-user install (`~/.local/share/thoron`, design 7.5a) look for releases while they run as on Windows (P3.20) and put a verified one in place with their own updater (`thoron_update --apply-package` or `--apply-delta`, the swap of P3.12); the per-user install has the systemd user timer of P3.10 for when Thoron is closed; a `.deb` copy is updated by apt only (P2.10) and its About page says so
- ✅ **P3.24** `ThoronSetup.exe` tries the network again before it gives up: started within seconds of a Windows logon it failed once with exit 4 (2026-12-15, P3.19), because it looks only once
- ✅ **P3.25** An update keeps every Google sign-in: after the update to 0.1.5 the owner had to sign in to Google again in several profiles (2026-12-15). One cause is known and does not come back: 0.1.4 and 0.1.5 dropped Google's API keys (L.8), so a browser sign-in made with them stops working once. Suspected for later updates: Google's device-bound session cookies (DBSC, on by default in Chromium 159), whose key must still open after an update
- ✅ **P3.26** The update mode in Settings: a switch for automatic, tell me, and off on Thoron's own page, for an installed and a portable copy; it writes the `update-mode` file that the browser and the daily task already read. Today the mode is changed with the portable package's `thoron_update.exe --mode`, or by writing the file by hand (`docs/user/UPDATES.md`)
- ✅ **P3.27** In the browser itself, a profile snapshot before a major update, and a way back: before it installs a release with a higher major version the browser takes the snapshot of P3.7 by itself (verified, the last 2 kept, next to `User Data`), and offers the way back of P3.8 with its warning and confirmation. Today a portable copy's command line has both; the browser takes no snapshot (the updates from 0.1.5 to 0.1.9, Chromium 159 to 160, ran without one), and an installed Thoron has no way back: Chromium's installer keeps no version before, so that part needs a design first
- ✅ **P3.28** The installer reads Thoron's own registry keys: the mini installer still looks for an installed copy under upstream's key names (`docs/build/IDENTITY_LEFT.md`, section 1), finds none, and so takes every run that shows its window for a first install (a silent update is not affected)
- ✅ **P3.29** A bad release can be stopped: releases now go out before their long measurements, so there is a way to halt one. The halt needs nothing new in the copies people have: `update.json` (schema 1, which refuses a key it does not know) is signed again with a higher serial and names the last good release, so a copy still on that release finds itself current and installs nothing, and a copy that already took the bad one is never sent back (threat model U11): it says in plain words that its version was halted and that the fix comes with the next release, and such a look counts as a good one for P3.32. The signer refuses a lower version today, so the release tools get a `halt` command of their own, with its procedure. A new release is also taken up in steps: each copy waits its own share of a short window before it installs by itself, counted from the moment that copy first saw the version (kept beside the serial; the manifest's `published` moves at every renewal, so it cannot be the start), never longer than a limit fixed in the code, and with the share worked out on the PC and never sent. No wait for a `critical` release or for a person who asks on the About page. The limit is short for one more reason: a copy that skipped a critical release cannot know it, and it waits no longer than that. Today the browser looks 10 minutes after it starts and every 5 hours, an automatic per-user or portable copy off a metered connection installs at once, and nothing stops a release short of publishing a newer one
- ✅ **P3.30** A new version that crashes at start is not kept: after an update, the starts that end in a crash before the first window is shown are counted (a start a person closes or one ended from outside does not count, and one good start clears the count), and after three in a row the previous version is started again and the person is told. The copy alone decides this, on its own PC; no manifest field can cause it (threat model U11). The failed version is passed over until the next release, which is taken as usual. A portable copy has the previous version as its way back (P3.12). An installed copy has none today, because the installer removes the old version's folder, so keeping it until the new version has started well is part of this task
- ✅ **P3.31** No fetch without a time limit: the three small files of a look get a fixed limit and the package a watchdog for no progress, so a server that accepts the connection and never answers cannot hold the updater. Today the update client sets no limit, and a look that hangs keeps every later look waiting behind it
- ✅ **P3.32** A look that fails is not silent: the browser keeps the time of the last look that verified a manifest, shows it on the About page, gives a notice after 14 days without one, and writes what each look and each install did into an `update.log` beside the update files (the Setup program too), with no address, path or personal data in it. Today the scheduled look drops its result, the update code writes no log line, and Chromium's own outdated-build check is off
- ✅ **P3.33** A release is announced where it is not installed by itself: a copy installed for all users, a copy on a metered connection, a `.deb` copy and the mode "tell me" learn of a new release from a badge on the menu and a line on the About page, and a `critical` release stands out. For that the mode "tell me" looks on the browser's schedule and only tells; today it never looks on its own
- ✅ **P3.34** The signed files never run out unnoticed: a daily workflow that holds no key reads the live `update.json` (its signature and `expires`) and, once it exists, the APT `InRelease` (`Valid-Until`), and opens an issue when one is missing, does not verify, or runs out in under 10 days. Today a manifest is valid for 30 days and renewing it is a step a person has to remember
- ✅ **P3.35** `ThoronSetup.exe` as strict as the browser's updater: the installer it downloads stays open from the check to the launch, in a new folder with a random name instead of the fixed `ThoronSetup` folder of the temporary files; the manifest's serial is compared with the last one seen (Setup keeps none today); the download goes to disk in pieces instead of being held in memory; and when the installer answers that this version or a newer one is already there (it happens only when Setup is run by hand), Setup says so in a plain sentence instead of "is installed"
- ✅ **P3.36** One download and one swap at a time: a lock file in the update folder is held from the start of a download to the end of the swap, so two running browsers of one copy, `thoron_update.exe` and the launcher cannot work on the same files at once. Today nothing stops two browsers of one copy from downloading the same package (only the browser downloads, and the part file is named after the package's hash, so both write one file) or a swap from starting during a download. The installer is not part of this: it already runs one at a time, and the daily task downloads to a folder of its own
- ✅ **P3.37** The browser's reader of the manifest and the release tool's signer cannot drift apart: `thoron-update-manifest vectors` writes the test vectors the browser's unit tests read, and CI fails when the committed vectors differ from the tool's. Today the script that made them needs the Python tools the Rust port replaced, so they cannot be made again
- ✅ **P3.38** The update checks know the staged take-up (P3.29): from Thoron 0.1.11 a copy that installs by itself waits its share of up to 48 hours, and opening the About page is not asking, so a check that updates a build with the take-up has to write a share of 0 into the copy's take-up record (`take-up` in the update folder) before its first start, as `about-updater-states-check` and `thoron-setup-check` do, or press Check again: `sandbox-browser-update-check` (the installed copy's About page) and the Linux `browser-update` check (the About page and the timer's run) do neither yet. On a build with the take-up `sandbox-browser-update-check` waits 900 s for the relaunch line, stops at its 1800 s limit and fails, and the release gate refuses a release without that check passed, so Thoron 0.1.12 (the first release updated from one with the take-up) cannot be released until P3.38 is done
- ✅ **P3.39** A major update that the daily task installs takes the profile snapshot too: only the browser's own install leaves the `pending-snapshot` marker (`WritePendingSnapshot`, called from `update_client.cc` alone), so when `ThoronSetup.exe --scheduled` installs a release of a higher Chromium major, the new version starts without the snapshot of P3.27 and has no way back for the profile
- ✅ **P3.40** The marker for the snapshot survives an older version started during the daily task's install: the older version drops a marker that is not older than itself, and Setup leaves it again after the install only while the new version waits for a relaunch (P3.39). Two starts still lose it, and the new major version then starts without its snapshot: an older version that has started but not yet read the marker when Setup looks; and one that starts during the install, drops the marker and closes before the installer checks whether `thoron.exe` is in use, so `thoron.exe` is replaced, no `new_thoron.exe` is made and Setup does not leave the marker again (the in-use condition of `install_worker.cc`). Setup's own calls are barely tested: the unit tests cover the helpers only, so swapping the folders of the call after the install or removing it passes every test, and a person's run never runs in the build for tests, which always takes `--program-folder`
- ✅ **P3.41** A stopped snapshot attempt is cleaned up under the label of the version that made it: the cleanup of `pending-snapshot.try` works under the running version's label (`before-<running>`), so when another version starts first (a minor update, or the next major version, installed before the stopped one started again), the stopped attempt's partial `before-<version>` (up to 2 GB) is never removed, since only snapshots with a record are counted, and a `-older` it set aside never gets its name back
- ✅ **P3.42** What P3.36 left: a second browser of a copy that another browser already updated downloads the whole package again before its install answers that the version is current (`download_done` twice in the Windows and Linux runs: the client does not know what the copy holds before it downloads); on an installed copy, a second browser whose installer only repairs the version in place counts as installed and may write the `pending-snapshot` marker again (found in review, not checked); and on Linux the updater a browser hands its install to can outlive that browser (on Windows a job object ends it with its caller), so the lock the browser held is gone while the updater still works
- ✅ **P3.43** Setup takes a version folder that holds no program for the installed version: a way back that could not remove the newer version's folder (a file held open in it) leaves that folder, and Setup reads the newest version folder as the version installed, so the daily task ends "The installed Thoron is the newest." (up_to_date) instead of "was passed over", `update.log` names the newer version as installed, and a delta for the next release would start from a version whose files are gone (found in the Sandbox run of `sandbox-thoron-setup-check --way-back --hold-newer`; the way back itself was right)
- ✅ **P3.44** What P3.32 left: the overdue notice is shown on the About page only, and the app menu's update badge says nothing of it (it needs a label of its own); a copy installed for every user never counts as overdue, so a look that fails there stays silent however long it lasts; the daily task's `update-serial` can be below the browser's, so a manifest replayed to the daily task renews `last-verified` and holds the notice back for up to 90 days; and the take-up wait of P3.29 is suspected of never ending in some case
- ✅ **P3.45** The installer's exit code 1 counts as installed: the browser's `kInstalledCodes` (0, 1, 2, 30) and ThoronSetup's `SetupInstallerInstalled` take 1 for Chromium's INSTALL_REPAIRED, but Chromium's `setup.exe` ends a repair with 0 (`GetInstallReturnCode`), and 1 is the mini installer's GENERIC_ERROR, so an install that failed that way counts as done: the browser asks for a relaunch, and both record the release as installed
- ✅ **P3.46** A run of ThoronSetup by hand takes no update lock: the daily task and the browser hold the update folder's lock through their install, but a person's run of a downloaded ThoronSetup installs and records the release without it, so it can run while the browser or the daily task installs
- ✅ **P3.47** ThoronSetup and the browser take the installer's codes 3 and 4 for something else: 3 is Chromium's EXISTING_VERSION_LAUNCHED (a copy installed for every user is there, and the installer started it instead of installing one for this user) and 4 HIGHER_VERSION_EXISTS (a newer version is installed). Setup ends both with 0 and `reason=installed` in `update.log` and keeps the manifest's serial, and its own words for them (for 3 "Thoron <version> is already installed", as if that version were there) are never shown: Setup shows a message only for an exit other than 0, so the person sees only the installer's own window, which shows both as an error with the code, and for 3 starts the copy installed for every user. Cancel in the installer's window ends it with 125 (INSTALL_CANCELLED), which Setup shows as a warning, "The installer of Thoron stopped with code 125.", and ends with 6 (`installer_failed`). The browser counts 3 and 4 as a failed install, says only that the update couldn't be installed, and may download the same release again at its next look
- ✅ **P3.48** What P3.46 left: ThoronSetup waits for the mini installer only (it starts it in no job), so a process the installer's `setup.exe` starts that outlives the mini installer (its `--delete-old-versions` retry, for one) also outlives the update lock; and a run by hand of the ThoronSetup in a version folder of a copy installed for every user takes no lock (`SetupCopyFolder` picks that copy, and `SetupUserCopy` gives none for a copy under Program Files), while its installer, run as this user, can update this user's own copy
- ✅ **P3.49** The copy's serial as the replay floor for installs: each part of a copy refuses a replayed manifest only against its own serial (the browser's in `Local State`, ThoronSetup's in the program folder), so a manifest one part refuses can still be acted on by another: shown, downloaded or installed, or noted in the take-up record. P3.44 made the copy's `update-serial` (the highest serial any part accepted, in the update folder) the floor for renewing `last-verified` only
- ✅ **P3.50** Chromium's `DeleteOldVersions` looks for `old_chrome*.exe`, while Thoron's installer renames `thoron.exe` to `old_thoron.exe` at an in-use update (`kChromeOldExe`): the older version's folder is then deleted as a stray one, without the check that none of its programs or libraries is in use, and `old_thoron.exe` stays until the next install
- ✅ **P3.51** The app menu's button says "Update" or "Updates not verified" and the menu does not say why while Safety Hub has a notice of its own ("Safe Browsing is off"): Chromium's menu shows the first of the two only. And a screen reader hears only the button's text, not the name the button is given ("Thoron (Update is available)")
- 🔄 **P3.52** After three crashed starts of a new Chromium major version the person decides about the profile before the copy goes back: the older version would open profiles the newer one may have changed, erase some of their databases and be unable to read others (design doc 7.6a, call 7; split from P3.30)
- ✅ **P3.53** The snapshot of a database that keeps a write-ahead log: SQLite holds its newest changes in a file beside the database (`-wal`), and the snapshot copies the database alone. No database it holds uses one in Chromium 160 (the features for History and Web Data are off), and a restore removes one it finds (P3.52)
- ✅ **P3.54** The daily update task of a copy that was once installed with administrator rights: Windows gives such a task to the administrators, so a later update without those rights may not change it. The task keeps naming the version folder of before, which the update deletes, and the daily look ends there; the browser's own looks go on while it runs. The install writes the refusal only into the installer's log
- ⬜ **P3.55** What a halted release still owes: the fix after a halt (P3.29) is refused until every long measurement of the halted release is on record (the soak and the benchmark of each variant, the speed report and the page loads), so a fix cannot go out faster than the measurements of a release that is offered to nobody any more

</details>
<details>
<summary>🔄 <b>P4 · Updater v2</b> · 10 / 11</summary>

- ✅ **P4.1** Delta packages: per-file Zucchini patches from each of the previous 3 releases, per variant
- ✅ **P4.2** Delta-chain selection (smallest total download) with automatic fallback to the full package on any base-hash mismatch
- ✅ **P4.3** Resumable downloads (HTTP range; Windows BITS optional), pause on metered connections, proxy support
- ✅ **P4.4** CPU variant auto-selection (AVX2 / SSE4 / ARM64), plus the portable "moved to another PC" check
- ✅ **P4.5** Freeze and expiry protection with clock-skew tolerance
- ✅ **P4.6** Updater self-update via `min_updater_version`
- ✅ **P4.7** Signing-key rotation (the old key signs the new key's statement)
- ✅ **P4.8** Firefox import: bookmarks, history and passwords via Chromium's importer; tabs and groups from `sessionstore.jsonlz4`
- 🔄 **P4.9** Portable passphrase encryption: Argon2id-wrapped profile key, remember-this-PC (DPAPI/libsecret), recovery key, read support for old formats
- ✅ **P4.10** Upstream portable adoption: copy → verify → encrypt the copy → verify decryption → use; original untouched
- ✅ **P4.11** Optional APT delta support (`debdelta`)

</details>
<details>
<summary>🔄 <b>P5 · Quality</b> · 86 / 91</summary>

- ✅ **P5.1** uBlock Origin's settings into Thoron adblock: "Restore from file" takes uBlock Origin's own backup file, keeping its own filters, lists, trusted sites, rules, switches and changed settings; uBlock Origin itself is never changed; never forced
- ✅ **P5.2** Ad-blocking phase 2 decision: keep Manifest V2 alive, or build a native engine (as Brave does with `adblock-rust`, MPL-2.0)
- 🔄 **P5.3** Investigate the M156 Windows CPU spike and "Unknown Hard Error" (#1313) on Thoron builds
- ✅ **P5.4** Intermittent breakpoint crash in `sqlite3_dbdata_init` (#1230)
- ✅ **P5.5** Suspended-tab crash on the AVX-512 build (#1278)
- ✅ **P5.6** `STATUS_ACCESS_VIOLATION` on Discord (#1288)
- 🔄 **P5.7** HEVC/AV1 playback regression (#1271) and NVIDIA frame drops (#1285)
- 🔄 **P5.8** Passwords not saved (#137, #684, #1199)
- ✅ **P5.9** Random logouts and lost sessions (#1005, #458)
- ✅ **P5.10** Slow start-up with multiple profiles (#803)
- ✅ **P5.11** Evaluate an AVX-512 variant (performance gain versus stability)
- ⬜ **P5.12** Linux hardware video acceleration (VA-API) on current Ubuntu (#1231)
- ✅ **P5.13** Native ad blocking, spike: link `adblock-rust` into a 158 build, block with EasyList, measure (throwaway)
- ✅ **P5.14** Native ad blocking, engine: vendored crates (licence-checked, credited), C++ bridge, request throttle, `ERR_BLOCKED_BY_CLIENT`, redirect resources, tests
- ✅ **P5.15** Native ad blocking, lists: compiled lists bundled in each release, safe background updates, validation that never falls back to "allow everything"
- ✅ **P5.16** Native ad blocking, UI: per-site switch in page info and Settings; local blocked-count badge
- ✅ **P5.17** Native ad blocking, proof: the measurements in the design's section 9 (blocking, speed, CPU, memory, breakage) and fuzzing; on by default only when all pass
- ✅ **P5.18** Native ad blocking, later: CNAME uncloaking
- ✅ **P5.19** Native ad blocking, resources and stand-ins: uBlock Origin's scriptlets and redirect resources taken from the pinned package at build time; a blocked request with a `$redirect` or `redirect-rule` filter is answered with the harmless stand-in instead of an error
- ✅ **P5.20** Native ad blocking, scriptlets and site-specific cosmetic filtering: sent to the renderer with the document and applied at document start; trusted scriptlets only from uBlock Origin's own lists
- ✅ **P5.21** Native ad blocking, generic cosmetic filtering: the page reports its classes and ids, the engine answers with the selectors to hide
- ✅ **P5.22** Native ad blocking, the rest of the syntax: procedural cosmetic filters, `$removeparam`, `$csp`
- ✅ **P5.23** Native ad blocking, signed updates of scriptlets and resources between releases
- ✅ **P5.24** Native ad blocking, hand-over from uBlock Origin: new profiles no longer get the built-in uBlock Origin once native blocking is on by default; a one-time notice when both run; existing profiles untouched
- ✅ **P5.25** Native ad blocking, redirect hops: a request that a server redirects is checked again at each hop, so a redirect to a blocked host is blocked and a redirect to an address with a `$removeparam` parameter is cleaned (uBlock Origin does both; found while building P5.22)
- ✅ **P5.26** Native ad blocking, the filter syntax still missing: `$urlskip` (238 rules in the bundled lists), `$replace` (76, trusted lists only), `$header` (39), `$uritransform` (14), `$permissions` (11), `:shadow()` (2), HTML filtering
- ✅ **P5.27** Native ad blocking, the requests that do not pass the request proxy: the main script of a worker and of a service worker, prefetches, preloads announced by early hints, downloads (found while building P5.25)
- ✅ **P5.28** Native ad blocking, preloads announced by early hints: Chromium fetches them without asking the browser layer or extensions, so a server can make the browser ask a tracker for a script before its page arrives (the script does not run; uBlock Origin cannot see these either)
- ✅ **P5.29** Native ad blocking, WebSocket connections: a WebSocket is not a request for a file, so the request proxy never saw it; uBlock Origin blocks such connections
- ✅ **P5.31** Native ad blocking, the shield in the toolbar and its menu, like uBlock Origin's: a badge with what was blocked on the page; a menu with the switch for the site, the counts, the blocked sites, the per-site switches (pop-ups, large media, no hiding, remote fonts, JavaScript) and the tools
- ✅ **P5.32** Native ad blocking, the element picker and zapper, from the menu: pick an element, choose or edit a rule (specific to general, or the address of an image or frame), preview, create; the zapper removes elements until a reload
- ✅ **P5.33** Native ad blocking, the dashboard like uBlock Origin's: the sites where ads are allowed and the per-site switches (each removable), a live logger of blocked requests per tab, the total
- ✅ **P5.34** Native ad blocking, uBlock Origin's optional lists on `chrome://adblock`: cookie notices, annoyances, privacy, phishing, regions and languages, grouped, one checkbox each
- ✅ **P5.35** Native ad blocking, no empty boxes where ads were: a blocked image, frame or embedded object is collapsed, as uBlock Origin hides placeholders
- ✅ **P5.36** Native ad blocking, pop-ups: the lists' `$popup` rules (and `$all`) keep a page from opening ad windows, and the menu's "no pop-ups" stops every window of a site, as in uBlock Origin
- ✅ **P5.37** Native ad blocking, strict blocking as in uBlock Origin: a page a rule for whole pages (`$doc`, `$all`) or a rule for its whole host blocks is not opened, and a page says why
- ✅ **P5.38** Native ad blocking, Settings as uBlock Origin's on `chrome://adblock`: the badge, the privacy options, the default behavior for every site with exceptions from the menu, ignoring generic hide rules
- ✅ **P5.39** Native ad blocking, the menu's counts as uBlock Origin's: the share of the page's requests blocked, and the domains connected out of all
- ✅ **P5.40** Native ad blocking, back up to a file, restore from it and reset to the defaults, as in uBlock Origin
- ✅ **P5.41** Native ad blocking, "Block element..." in the page's context menu, as uBlock Origin's: the picker opens on what was clicked
- ✅ **P5.42** Native ad blocking, the logger as uBlock Origin's: requests let through too while it is open, a filter by kind, and rules made from a row
- ✅ **P5.43** Native ad blocking, uBlock Origin's "medium mode": switches that block third-party scripts and frames on a site, with defaults for every site
- ✅ **P5.44** Native ad blocking, "My rules": uBlock Origin's dynamic filtering rules, with its precedence
- ✅ **P5.45** Native ad blocking, the menu's grid of rules: uBlock Origin's dynamic filtering pane, with its padlock and eraser
- ✅ **P5.46** Native ad blocking, the last of uBlock Origin's settings: auto-update of the lists, the context menu item, the advanced user's grid, the size of large media
- ✅ **P5.47** Native ad blocking, the logger's "Why?": the rule and list that blocked a request or let it through, as uBlock Origin's logger shows them
- ✅ **P5.48** Native ad blocking, My filters as uBlock Origin's: "Allow custom filters requiring trust", import and export
- ✅ **P5.49** Native ad blocking, opening a page strict blocking stopped, as uBlock Origin's "Proceed" and "Don't warn me again"
- ✅ **P5.50** Native ad blocking, uBlock Origin's keyboard shortcuts (picker, zapper, logger, settings, blocking, hiding and JavaScript for the site)
- ✅ **P5.51** Native ad blocking, the pages in the browser's language (Spanish, French, German, Portuguese, Russian), as uBlock Origin's
- ✅ **P5.52** Native ad blocking, the address bar icon opens the blocker's menu; the picker's address rules and "Pick again"; the zapper unlocks scrolling, as in uBlock Origin
- ✅ **P5.53** Native ad blocking, subscribe links (`abp:subscribe`), "Subscribe to filter list..." and "Block element in frame...", as in uBlock Origin
- ✅ **P5.54** Native ad blocking, the tools of uBlock Origin's dashboard: the logger's pause, clear, export and type filter, My filters checked line by line, import and export of My rules and of allowed sites, troubleshooting info, color-blind colors
- ✅ **P5.55** Native ad blocking, the list viewer: "View" shows the rules of a list in use as the engine uses them, read only, with a find box, as uBlock Origin shows a list
- ✅ **P5.56** Native ad blocking, each list on its own schedule: looked for when its "! Expires:" time has passed, from 12 hours to 14 days, as uBlock Origin does
- ✅ **P5.57** Native ad blocking, the logger's filter expressions (words, -word, /regex/) and first or third party, as in uBlock Origin
- ✅ **P5.58** Native ad blocking, uBlock Origin's switch lines in My rules (`no-scripting: <host> true` and the others) applied to the sites' switches and the settings, and written by the export
- ✅ **P5.59** Native ad blocking, uBlock Origin's theme choice (as the system, light, dark) for the settings page and the menu
- ✅ **P5.60** Native ad blocking, uBlock Origin's dynamic URL filtering in My rules (`source address type action`)
- ✅ **P5.61** Native ad blocking, the logger lists the hide rules that hid something on a page, as uBlock Origin's
- ✅ **P5.62** Native ad blocking, uBlock Origin's "Temporarily allow large media": a bar after a stopped video lets large media through on the site until the browser closes
- ✅ **P5.63** Native ad blocking, uBlock Origin's temporary rules on the settings page: what the menu's grid changed for now, with "Save them" and "Revert them"
- ✅ **P5.64** Native ad blocking, uBlock Origin's "Temporarily allow large media elements" in the context menu
- ✅ **P5.65** Native ad blocking, the logger lists a page's scriptlets (`##+js(...)`) and the procedural rules that acted on it, as uBlock Origin's
- ✅ **P5.66** Native ad blocking, HTML filtering (`##^`), `##^responseheader()` and `$replace` for every page, which uBlock Origin can do only in Firefox
- ✅ **P5.67** Native ad blocking, uBlock Origin's cloud storage: the backup kept in a synced preference, which the browser's own sync carries to the person's other computers
- ✅ **P5.68** Native ad blocking, HTML filters on the page's structure (`:has()`, `:upward()`, combinators): the page runner takes the elements out as the parser adds them
- ✅ **P5.69** Native ad blocking, the last of uBlock Origin's settings: accent color, "Disable tooltips", "Storage used", the logger's "Reload", "Update now" as purge and update
- ✅ **P5.70** Native ad blocking, off and on at any time for every site (menu, settings page, shortcut, for good or for a while) with no relaunch; the lists looked for again when the network is back and after sleep
- ✅ **P5.71** Native ad blocking, the blocker's shield in the address bar (count, state, the menu from it, open and closed reliably), the filter lists in the menu (switch, update now, add, remove), the toolbar shield optional
- ✅ **P5.72** Thoron adblock, Google Docs no longer reconnects (a blocked request the page's own scriptlet answers gets that answer from the network), pages at start wait for the engine, the name Thoron adblock, where the shield is (address bar, toolbar, both), the menu loaded ahead
- ✅ **P5.73** Thoron adblock, the shield drawn on the line of the icons next to it, its position in the toolbar and the address bar with a preview, flags and country names for the regional lists, lists suggested for the browser's languages, finding a list or a setting
- ✅ **P5.74** Thoron adblock's own shield (Thoron's T, a look for each state), and Windows Security prompts (Windows Hello, the PIN) brought in front of the browser
- ✅ **P5.75** Thoron's mail notifier, Gmail and Google Workspace: the unread mail of every Google account the profile is signed in to, from Gmail's own feed with the profile's sign-in (no password), parsed in a sandbox; an envelope with the count, a menu per account, notices of new mail
- ✅ **P5.76** Thoron M-Notifier: the name; next to the address bar or in it (or both), with a position, as Thoron adblock's shield; new mail counted since the person last opened the account's inbox (the counter resets there), spam never counted; X-notifier's settings (what the icon counts, how often, notices and their sound, where mail opens, the accounts watched)
- ✅ **P5.78** Thoron's own icons, the browser's way: the shield's and the envelope's colours are the browser theme's; their counts are drawn as an extension's badge in the corner of a larger image (toolbar) or next to the icon (address bar), so the icon stays in view; both are moved with the mouse, among the three places of the toolbar and before or after each other (kept as `thoron.toolbar_order`), in the address bar around each other; the M-Notifier only counts unless asked for more (a sound of its own for new mail, on; a notice, off; the messages listed in the menu, off), and its menu and Thoron adblock's take the theme's colours
- ✅ **P5.79** `chrome://adblock` as a dashboard in the browser's own design: a header that stays (the shield, on / paused / off, one search over settings, lists, countries and sites), eight tabs kept in the address (Overview, Settings, Filter lists, My filters, My rules, Sites, Logger, Backup) with counts, cards and switches as the browser's settings have them, the browser theme's colours with the page's own behind them (a person's theme and accent still win), marks for unsaved changes, empty states that say what to do; the menu of the shield in the same look
- ✅ **P5.80** Thoron M-Notifier reads X-notifier's file of accounts (`chrome.xn`, sealed with a passphrase) and keeps a list of the Google accounts a person wants counted: the address, the name it had and its password, encrypted by the system; each is shown as counted while Thoron is signed in to it at Google, with "Sign in" (Google's page, the address filled in) and "Copy password" when it is not; an account whose password is an app password is read as a mailbox as well; the list is part of the M-Notifier's backup; up to 30 Google accounts are counted (it stopped after 10), and a Gmail address written another way is the same account
- ✅ **P5.81** Thoron M-Notifier's accounts in the person's order (dragged, moved with arrows or Alt and an arrow key; the menu follows it, it stays after a restart and is in the backup), mailboxes and accounts of the list edited (address, password, server; address, name, password; an empty password keeps the one there is, never shown), and the backup saved by the browser itself (the owner's report: "Save a backup..." left an empty file)
- ✅ **P5.82** Thoron M-Notifier's page organised and its sounds (the owner's ask: the page showed the addresses three times; "press settings in it will open the settings page"; "add more sounds and smart sounds, only free sounds or add credits, no copyright"): tabs (Accounts, Alerts and sounds, Counting, Display, Backup) kept in the address, one list where every account shows once with its counts, a switch and an opened part (its own sound, its place, edit, remove), a search with more than six accounts; the menu's Settings button opens the page; ten sounds the browser makes from tones (no recording, nothing to license; `components/thoron_mail/mail_sounds.cc`) beside Windows' own, heard before choosing, with a volume; an account's own sound or none; quiet while a full-screen program, a game or a presentation runs (Windows' own word), while that inbox is the tab in front, and in quiet hours (notices held too)
- ✅ **P5.83** Native messaging: programs that talk to their browser extensions (password managers, download managers) register their host under the registry key of each browser they know by name; Thoron finds hosts registered for it, for Thorium and for Chromium, and Chrome's as before
- ✅ **P5.85** The SmartScreen Sandbox check fails when Windows shows its warning already expanded (App and Publisher listed, Run anyway and Don't run, no More info link): it looks for the button that More info adds. Seen once in 2026-12-07's rerun; the next run showed the usual page
- ✅ **P5.86** The user guides Sandbox check can press Enter before Thoron's uninstall question has the focus, and then waits its 300 s for an uninstall that never started (seen once on 2026-12-07; the rerun passed)
- ✅ **P5.84** A window Thoron opens when it is started again while it runs did not show its page to UI Automation in Windows Sandbox (the page loaded; the first window's did), when the Chrome passwords guide was the Rust program; with the Python one it did. Screen readers rely on the same tree
- ✅ **P5.87** Thoron adblock's shield is in the toolbar by default and no longer in the address bar as well (the owner's ask: the shield outside the address bar by default, blocking on by default)
- ✅ **P5.88** A pop-up window and an app window show no shield of Thoron adblock: they have no toolbar, and since P5.87 the address bar's shield is off unless chosen. Blocking works there; the count and the menu (for example "off for this site" from a sign-in pop-up) are missing
- ✅ **P5.89** The old name is gone from what a person sees: the flag of the internal address alias (its title and description in chrome://flags) and the tab search's address of internal pages still show the inherited upstream scheme name instead of `thoron://`, and the policy templates name the Chromium OS and WebView products with the inherited word. They say `thoron://`, with the inherited alias still opening internal pages so that a saved link keeps working, and the products' own names
- ✅ **P5.90** A window started with `--app=<url>`, for an app that is not installed, shows no shield of Thoron adblock: upstream gives that window no toolbar, no address bar and no icons in its title bar (`AppPopupBrowserSupportsWindowFeature` in `window_feature_controller.cc`), so there is nowhere for the shield. Blocking works there, and chrome://adblock has its settings. A shield there is new window frame UI on Windows and Linux (a small icon area in the title bar, as an installed app has), not a change to the shield. Done when such a window shows the shield with its count and opens the menu, and `adblock-icon-check` checks it · found 2026-12-18 (P5.88) · done 2026-12-19: the window's title bar shows the shield at the end of the title, left of the window buttons, with its count in the corner, as large as the window's own icon, whatever "Where the shield is" says; a click on it opens the blocker's menu from it. It is the toolbar's shield button in a third place (`thoron_adblock_button.cc`), made by the window's frame for a window that upstream gives a title bar but neither a toolbar nor an address bar (`TYPE_APP` or `TYPE_APP_POPUP` without an installed app; not DevTools). The same rule takes in a pop-up window an extension opens with `chrome.windows.create({type: "popup"})` (a password manager's or a sign-in window), which had no shield either: it now shows one too, grey on the extension's own page. The frame shortens the title to make room, hides the shield whenever it hides the title (as in full screen), tells Windows that a press on it is on the window's content, so a real press opens the menu instead of dragging the window (except on the window's top border, where the frame and then Windows answer as they do over the title, so the top edge over the shield still resizes a restored window), and never lets it outlive the browser view (`browser_frame_view.cc`, shared; laid out by `browser_frame_view_win.cc`, and by `opaque_browser_frame_view.cc` for the custom frame of Linux and of Windows with a theme's frame; all in `ks-native-adblock-hook.patch`). Such a window no longer gets the hidden toolbar button of P5.88. The shield redraws on the same events as the toolbar's, with no timer, and loads no menu page ahead when the pointer crosses it, as P5.88's windows do not. `adblock-icon-check` opens the window as a shortcut does (the browser started again with `--app` on the same user data folder), finds one shield in that window's own UI Automation tree, opens the menu with a click, has the window's page ask for the ad image and reads the count, asks Windows what is at the shield (it must answer HTCLIENT) and one shield's width left of it (HTCAPTION, the title bar), and on the shield's top row near its left side, which the window's top resize edge crosses, it must hear the same as beside it on the title (HTTOP), and closes the window with the browser still answering. On the 0.1.11 build (160.0.8195.4500, AVX2) it passed all 20 steps twice, on the build with the review's fix as well: the `--app` window's menu opened in 181 ms, its shield went from "0 blocked" to "1 blocked on this page", the hit test answered 1 at the shield and 2 left of it, and 12 (the top edge) on the shield's top row as beside it; the normal window's steps, the pop-up and the installed app's window are unchanged (menus in 180 to 182 ms). Across the title bar of a restored window on the screen, the window's top 5 pixels answer the top edge over the shield as over the title, in a window started alone and in one handed to a running browser. A picture of the window shows the shield with its count next to the minimize button. Started alone and closed with its close message, the `--app` window's browser exits with code 0 and no crash report. Open: the Linux frames are written, not built; on Linux with "Use system title bar and borders" the window draws no title of its own, so it has no shield; a Windows frame made again while in full screen has no title and so no shield until it is made again; the custom frame on Windows, a maximized window, full screen, the top edge's resize above the shield and an extension's pop-up window were not tried in a check; no soak was run for the new view (design 12.80) · ✅ 2026-12-19
- ✅ **P5.91** The page process does not know `thoron://` and the inherited alias as it knows `chrome://`: a web page or a content script that goes to one is refused only by the browser process (an address the browser handles itself, which a page may not ask for), where `chrome://` is refused in the page's process first; and a redirect to an alias is handed to the external-protocol handler instead of being refused as an unsafe redirect. Add the second guard: register both aliases in `RenderThreadImpl::RegisterSchemes` as `chrome:` is (display-isolated, no `javascript:` addresses, WebUI) and refuse them as redirect targets (`IsSafeRedirectTarget`)
- 🔄 **P5.77** Thoron M-Notifier for Outlook/Hotmail, Yahoo and Proton Mail, with the person's own sign-in where the service allows it
- ✅ **P5.30** Native ad blocking, a page in Settings that a person can work with: one switch for the blocker; the filter lists with a checkbox each; add a list by its address and remove it again; "My filters", the person's own rules in the syntax of the lists; the sites where blocking is off

</details>
<details>
<summary>🔄 <b>S · Security</b> · 22 / 28</summary>

- ✅ **S.1** Audit every upstream merge and release with `tools/audit` (`--strict`, with every finding reviewed by a human)
- 🔄 **S.2** Threat model for the updater, import and portable encryption (`docs/security/THREAT_MODEL.md`)
- ✅ **S.3** Remove `'unsafe-inline'` from the authors WebUI page CSP (`chrome://authors`)
- ✅ **S.4** Review every flag that weakens security (for example `allow-insecure-downloads`, `disable-web-security`, `disable-encryption`); each must stay opt-in and carry a warning
- ✅ **S.5** Sandbox verification every release (Windows sandbox; Linux AppArmor and user namespaces)
- ✅ **S.6** Enable GitHub Issues and private vulnerability reporting for the repository, before the docs that link to them go public (part of P0.11)
- ✅ **S.7** Every patch carries `Origin:`, `Author:` and `License:` headers (with L.1)
- 🔄 **S.8** Authenticode code signing once a certificate exists
- ✅ **S.9** Security-release process: watch Chrome Releases, triage, fast-track build within the G2 targets
- ✅ **S.10** Publish the list of every network endpoint Thoron contacts and why (upstream #126)
- ✅ **S.11** Remove the inherited hidden Easter-egg WebUI pages (`chrome://eggs`, `chrome://robot`) from Thoron: a professional product with a smaller WebUI attack surface (pairs with S.3)
- ✅ **S.12** Content standards: written policy in `CONTRIBUTING.md`, plus an automatic `adult_content` check in `tools/audit` (added text and file names, `--strict`)
- ✅ **S.13** Inherited history cleaned: three inappropriate image files that upstream added in 2023 and later deleted were purged from every commit; the current tree is unchanged; they were verified absent from the M150 browser build
- ✅ **S.14** Safe Browsing decision: without Google API keys the built-in Safe Browsing cannot query Google; choose between a key-free setup, another provider, or Google's service with the user's consent, and measure what it contacts
- ✅ **S.15** Turn off the Google contacts a fresh profile makes without need: optimization guide models (`optimizationguide-pa.googleapis.com`), Google sign-in checks (`accounts.google.com`), the `www.google.com` requests and connections, Google's time service, and the manifest of Google's on-device AI models, measured in `docs/security/NETWORK.md`
- ✅ **S.16** Chromium's Gemini plumbing ("Glic") in a browser that cannot use it: Chromium 158 registers its internal "Gemini in Chrome" component extension in every profile it opens and shows "AI innovations" in Settings, a feature Thoron does not want: Gemini works for a Google account signed in to the browser, which the Google credentials inherited from upstream still allow (L.8); turn the feature and its component off by default, so that nothing of it is loaded or shown
- ✅ **S.17** Memory safety: which of Thoron's own code reads data from the internet, and in which language
- ✅ **S.18** Two rules of Thoron adblock's own for Google's test addresses (`testsafebrowsing.appspot.com/s/phishing.html` and `.../s/malware.html`, as page rules), so that a build without Google's keys can be shown to stop a harmful page (`docs/security/SAFE_BROWSING.md`, 7.1)
- ⬜ **S.19** The offline backup key of the update key (threat model, question 1): made in a key ceremony with no network, kept in another place, and introduced by a key statement the release key signs (P4.7), so a stolen release key can be replaced from a distance
- 🔄 **S.20** Exploit mitigations checked on every shipped program: Control Flow Guard, hardware shadow stacks (CET), ASLR with high entropy and DEP, the V8 sandbox, and strict site isolation; `thoron-release` refuses a build in which one is missing
- ✅ **S.21** HTTPS by default: HTTPS-First mode on, so a page asked for over http is tried over https first and the person is asked before an unencrypted page loads
- 🔄 **S.22** Thoron's own parsers fuzzed on a schedule: the update manifest, the delta package, the key statements and the adblock filter reader run under their fuzzers (libFuzzer, already in the tree) for an hour each week, with any crash turned into a test
- ✅ **S.24** A pull request cannot hide text from its reader: every file a pull request changes, of any type, is checked for invisible characters by the main branch's own copy of the check, so a pull request cannot change the check that judges it
- 🔄 **S.23** Chromium's own Rust parts turned on: where Chromium ships a memory-safe Rust replacement of a C++ part that reads untrusted data (images, fonts, other parsers), Thoron uses it once it is stable
- ✅ **S.25** Settings import refuses links and junctions (threat model I4): refuse symlinks and Windows junctions on the source profile folder, subfolders (`Network`, `Sessions`) and copied files in `components/user_data_importer/chromium_family/chromium_family_reader.cc`
- ✅ **S.26** Settings import refuses recently written profiles and mid-import browser starts (threat model I2): refuse a source profile written less than 15 s ago and void an import if the source browser starts or modifies copied files during `ChromiumFamilyReader::Import` (`components/user_data_importer/chromium_family/chromium_family_reader.cc`)
- ✅ **S.28** Browser detection reads `Local State` only as a plain file (threat model I4, import residual 6): refuse a link or a special file before the read in `components/user_data_importer/chromium_family/browser_detection.cc`, with a test; the parent folders of the user data folder checked or named as a residual
- ✅ **S.27** Snapshot folder permissions test and uninstall cleanup (threat model updater residual 6): pin Linux `0700`/`0600` modes on `Snapshots` (next to `User Data`, or `<name>-snapshots`, `SnapshotsFolder`) with a unit test in `components/thoron_update/snapshot_unittest.cc`, and delete `Snapshots` when uninstalling with "Also delete browsing data" ticked (`chrome/installer/setup/uninstall.cc`)

</details>
<details>
<summary>🔄 <b>Q · Quality & performance</b> · 12 / 18</summary>

- ✅ **Q.1** Benchmark suite `tools/qa/bench`: Speedometer 3, JetStream 2, MotionMark, start-up with 1 and 4 profiles, idle and 20-tab memory, idle CPU
- ✅ **Q.2** Baselines: Thorium M156 and Chrome of the same major version
- ✅ **Q.3** Regression gate in the release script (a release is blocked until any regression is explained)
- ✅ **Q.4** Memory-leak soak test (8 h of tab churn; memory-growth threshold)
- ✅ **Q.5** Crash triage process (local Crashpad dumps; symbol publication decision)
- ✅ **Q.6** Test VMs: Windows 11 x64, Ubuntu 24.04 and 26.04 x64, clean snapshots
- ✅ **Q.7** Profile compatibility gate: a new version is first started offline on a copy of real profiles, and `thoron-profile-check` must report 1:1 (windows, tabs, pinned tabs, tab groups with names and colours, saved passwords, bookmarks, enabled extensions, cookies within normal expiry, cookie encryption unchanged, no new app-bound key); it never decrypts or prints secrets
- ✅ **Q.8** Video and audio played for real, not only asked about: `thoron-qa-browser video-check` makes test clips with ffmpeg (H.264, H.265 8 and 10 bit, AV1, VP9 8 and 10 bit, VP8; AAC, Opus, Vorbis, MP3, FLAC, WAV; MP4, WebM, Ogg; 1080p and 4K at 60 frames a second; H.264 and AV1 also as streams through Media Source Extensions), plays each to its end in a test browser with its GPU, and counts the frames dropped
- 🔄 **Q.9** A speed test of every update: each new release measured against the one before it with the Q.1 suite (Speedometer 3, JetStream 2, MotionMark, start-up with 1 and 4 profiles, idle and 20-tab memory, idle CPU) on the same PC, and a short report of what got faster or slower and why, with charts
- ✅ **Q.10** Python against Rust, before and after the port (the browser itself stays Chromium's C++; the port is the programs around it): every Rust program measured against its Python tool restored from git history, on the same inputs and the same PC (run time, start-up, memory, CPU, files written), and for each one what is faster or slower and why (no interpreter to start, compiled code, work in parallel, and so on); a professional report with clear charts and high-quality animated GIFs that show the same task run side by side, Python and Rust; every GIF looked at by eye before it is pushed (no personal paths or names on screen)
- 🔄 **Q.11** Page loads, measured on real sites: a fixed set of 25 popular pages recorded once and replayed from this PC (so the network never decides the result), loaded cold and warm in Thoron, Thorium and Chrome; first contentful paint, largest contentful paint and the load event, medians of 10 loads each
- 🔄 **Q.12** Faster page loads by default, each change measured with Q.11 before it is kept: DNS prefetch and preconnect on, HTTP/3 (QUIC) on, the speculation rules of a page (prefetch and prerender of the next page) honoured, the back-forward cache on for more pages, and Thoron adblock's blocking of trackers counted as time saved
- 🔄 **Q.13** Less memory with many tabs: Memory Saver on by default after a measured delay, tabs in the background discarded under memory pressure and restored exactly (scroll position and form input kept), and the renderer process limit tuned
- 🔄 **Q.14** Video and graphics at the least processor and power: hardware decoding and zero-copy video on every graphics card that can (NVIDIA, AMD, Intel), overlays (MPO) for full-screen and windowed video, and background tabs' animations and timers throttled
- 🔄 **Q.15** JavaScript and CSS work cut where the browser can: compiled code cached between visits (V8's code cache kept for scripts of sites a person returns to), style and layout of hidden content skipped (`content-visibility`) where Chromium allows it by default, and the build's PGO profile made from Thoron's own runs of Speedometer and JetStream instead of Chromium's
- ✅ **Q.16** Release evidence tied to the binary it ran, not to its time: every report a release is held against (the sandbox evidence, the network report, the two update checks, the soak, the benchmark) carries the SHA-256 of the browser binary it ran, and `thoron-release release prepare` and `follow-up record` refuse a report whose hash is not the build's
- ✅ **Q.17** A release's short soak judged beside the release before it: the 1 h gate soak runs the new build and the published one at the same time on the same PC, and fails only when the new build grows faster than the old one by more than the limit, beyond the noise of both
- ✅ **Q.18** Chromium's own unit tests build with every Thoron patch: `components_unittests` does not link with the series applied, because `keep-expired-flags.patch` (from ungoogled-chromium) makes `components/webui/flags/flags_state.cc` include `chrome/browser/unexpire_flags.h` and call `flags::IsFlagExpired`, which lives in `chrome/browser`, a layer a component may not reach; the import tests of S.25 and S.26 ran in Thoron's own `thoron_chromium_import_unittests` meanwhile

</details>
<details>
<summary>✅ <b>D · Docs</b> · 12 / 12</summary>

- ✅ **D.1** Keep README, ROADMAP, CHANGELOG, CREDITS, NOTICE and docs current on every change (definition of done)
- ✅ **D.2** User guides: install, import, updates and rollback, portable passphrase (`docs/user/`)
- ✅ **D.3** ~~Repair broken links in upstream docs~~: the old upstream docs were removed from `main` with the rest of the unused M138 tree (D.8); the two kept copies in `docs/upstream/` link to the originals
- ✅ **D.4** Release notes for every release (generated by `thoron-release changelog`, highlights written by a person)
- ✅ **D.5** Rebrand the GitHub issue and PR templates for Thoron (bug, feature, ARM beta report, security redirect)
- ✅ **D.6** Repository identity: renamed to `KuchiSofts/thoron` with Thoron description and topics; detached from the Thorium fork network by GitHub Support
- ✅ **D.7** README shows the live roadmap: overall progress, per-phase bars, what's next and the full task list, generated from this file by `thoron-docs roadmap`; `check_docs` fails if it is stale, and validates every heading anchor
- ✅ **D.8** Repository cleanup: remove the unused upstream M138 tree from `main` (sources, logos, infra, old build scripts, submodules, old docs, about 1,500 files) so `main` holds only Thoron's own work; keep upstream's M138 `PATCHES.md` and README as licence evidence; drop the upstream Sponsor button; Thoron issue templates
- ✅ **D.9** Project wiki: what Thoron is, install, update, import, privacy and security, versions, building, questions and answers; updated with every release
- ✅ **D.10** Short changelog: one line per change under Added, Changed, Fixed, Removed and Security, per Thoron version; the long explanations stay in the design docs
- ✅ **D.11** The README and the wiki show Thoron at work: GIFs and pictures recorded from a build by `thoron-demo` (a new profile, a made-up local site and mailbox, the browser's own windows only), small enough for GitHub
- ✅ **D.12** Discussions for ideas and questions: a form for each, the issue chooser pointing to them, `SUPPORT.md`, and the way ideas and changes from outside are handled written in `CONTRIBUTING.md` (read in full before anything is built or run, written again by the maintainers when taken, credited by GitHub name unless the author asks otherwise)

</details>
<details>
<summary>✅ <b>L · Legal & licensing</b> · 8 / 8</summary>

- ✅ **L.1** Licence inventory of every patch (origin, author, licence); resolve pending sources (Debian, chromium-ubuntu-build, Vanadium, Supermium); rewrite or drop anything incompatible
- ✅ **L.2** GPL compliance per release: source tag and Chromium tag in `BUILDINFO`, GPL text in the licence bundle, notes in the release
- ✅ **L.3** Regenerate contributors and update `NOTICE` and `CREDITS` every release
- ✅ **L.4** Courtesy note to Alex313031 and gz83 introducing Thoron and its credits
- ✅ **L.5** Name and logo check: "Thoron" in trademark registries and existing software in target markets; logo similarity to other browser marks (for example Chrome's three-segment logo)
- ✅ **L.6** No prebuilt or proprietary binaries in the repository: removed the Widevine CDM (Google proprietary, no redistribution right), Flash Player (Adobe, end-of-life), `shc`-compiled launchers whose embedded script cannot be verified, and prebuilt tools and packages; `thoron-audit binary-policy` enforces it
- ✅ **L.7** ~~Remove those binaries from the repository's git history as well~~: the history stays as it is (the owner's decision)
- ✅ **L.8** Google API keys and OAuth credentials compiled in by upstream's `thorium-default-api-keys.patch` belong to Google and other projects; decide before the first release whether Thoron ships without them (Google sync, sign-in, translation and Safe Browsing then off, see S.14) or with keys of its own

</details>
<details>
<summary>✅ <b>B · Branding</b> · 8 / 8</summary>

- ✅ **B.1** Icon concepts (3 original concepts, previews at 16-256 px on light and dark backgrounds) and the owner's choice
- ✅ **B.2** Final asset set: colour and mono SVG, PNG 16-512, multi-size `.ico`
- ✅ **B.3** Chromium resource integration: product logos, `.ico`, installer images, Linux icons, About page and new-tab logo
- ✅ **B.4** Release-page and social preview visuals
- ✅ **B.5** File type icons: Thoron's own icons for the files it opens (PDF, HTML and HTM, XHTML, SHTML, SVG, WEBP, MHTML and the other types it registers), one professional set drawn with the Thoron icon, each type recognisable at a glance and sharp at every size Windows and Linux show (16 to 256 px, high-DPI screens, light and dark)
- ✅ **B.6** A new Thoron icon: a deeper indigo, a look of its own, top quality, clear on every device, resolution and screen (16 to 1024 px, 100 to 400 % scaling, light and dark backgrounds, taskbar, Start menu, desktop, tabs); it uses the whole of its square where the system allows it (on the desktop it fills all the space it can, with no wasted margin)
- ✅ **B.7** The Thoron icon as the loading animation: while a page loads, its tab shows the Thoron icon turning, smooth and sharp at every scale, instead of Chromium's spinner; the system's reduce-motion setting is followed
- ✅ **B.8** The texts a person reads on Windows or Linux that still carried upstream's name: two flags and their descriptions, nine texts about ChromeOS, a Persian prompt and the names in the policy templates (the owner's ask: upstream's name is not visible in Thoron)

</details>
<details>
<summary>✅ <b>R · Rust tools</b> · 7 / 7</summary>

- ✅ **R.1** Rust workspace: `Cargo.toml` and `crates/`, one crate per program, a few libraries pinned with their checksums in `Cargo.lock` (built offline here with Chromium's own Rust toolchain; the runners' stable Rust and crates.io in CI), the C runtime inside every Windows program; CI formats, lints with warnings as errors and tests on Windows and Linux
- ✅ **R.2** The tools a person runs beside Thoron, in Rust: the Chrome passwords guide, browser detection, the profile import, the portable takeover, the program rename, the session readers and their fuzzers; releases carry the programs
- ✅ **R.3** The release and update tools in Rust (release script, manifests and their Ed25519 signing, changelog and notes, the portable packager, versions)
- ✅ **R.4** The build tools in Rust (the patch series tools, the source export and its check)
- ✅ **R.5** The docs, audit, legal, branding and credits tools in Rust
- ✅ **R.6** The QA checks in Rust (`tools/qa`, the largest part: the browser driven through DevTools and UI Automation, Windows Sandbox, the benchmarks)
- ✅ **R.7** The updater component's two Python scripts: `make_client_test_data.py` makes `update_client_test_data.h` (the release the browser's update tests serve) from the Python reference tool `tools/update/manifest.py`, which R.3 replaced with `thoron-update-manifest`, so it no longer runs and the header cannot be made again; `make_test_vectors.py` no longer runs either, and `thoron-update-manifest vectors` makes its header

</details>
<!-- roadmap:end -->

## Building from source

The build guides were written for Thoron and followed step by step on real builds, each also on a newly installed
system:
[Windows 11](docs/build/WINDOWS.md) (toolchain, source, Thoron's identity, build and smoke test) and
[Linux / Ubuntu 24.04](docs/build/LINUX.md) (WSL2 or native), with measured build times in
[`BUILD_BUDGET.md`](docs/build/BUILD_BUDGET.md). The browser's source is [`source/`](source/README.md): Thoron's
patches and files on a pinned upstream commit.

The repository's own tools are written in Rust ([roadmap, R](ROADMAP.md#rust-tools-r)): a Cargo workspace in
[`crates/`](crates), with a few libraries pinned in `Cargo.lock`. They need no Python of their own; Chromium's own
build still runs Python (gn, grit and its scripts) and brings one, as the build guides say. Measured against their
last Python versions on the same tasks, they finish 1.2 to 16 times sooner and most use 1.3 to 24 times less memory
([report](docs/perf/2026-12-11-python-and-rust.md)).

```shell
cargo test --workspace                           # the tools and their tests
cargo run -q -p thoron-docs -- check --private   # docs, links, house style and private data
cargo run -q -p thoron-audit -- binary-policy    # no prebuilt or proprietary binaries
```

The pictures in this README are recorded from a build with [`thoron-demo`](crates/demo),
on a new profile and a made-up local site.

## Documentation

- [Wiki](https://github.com/KuchiSofts/thoron/wiki): installing, importing, updates, the portable package,
  ad blocking, the mail notifier, privacy, troubleshooting.
- User guides: [install](docs/user/INSTALL.md), [import](docs/user/IMPORT.md),
  [updates and rollback](docs/user/UPDATES.md), [portable passphrase](docs/user/PORTABLE_PASSPHRASE.md).
- [Changelog](CHANGELOG.md), [roadmap](ROADMAP.md), and the network endpoints Thoron contacts
  ([NETWORK.md](docs/security/NETWORK.md)).

## Security

Please report vulnerabilities privately through
[GitHub's private reporting](https://github.com/KuchiSofts/thoron/security/advisories/new), never in a public
issue. [`SECURITY.md`](SECURITY.md) has the details and what to expect.

## Contributing

Contributions are welcome. [`CONTRIBUTING.md`](CONTRIBUTING.md) covers the commit style, the definition of
done, copyright and attribution, the content standards, and how ideas and changes from outside are handled.
Ideas and questions go to [Discussions](https://github.com/KuchiSofts/thoron/discussions), bugs to
[Issues](https://github.com/KuchiSofts/thoron/issues).

## Credits

Thoron stands on the work of others. Thank you to **Alexander Frick (Alex313031)**, who created Thorium, to
**Ho Cheung (gz83)**, its current maintainer, to **midzer** and every Thorium contributor, and to **The
Chromium Authors**. Thanks also to the projects whose patches Thorium uses (ungoogled-chromium, Bromite and
Cromite, Debian, Iridium, Vanadium and others), and to **Raymond Hill** for uBlock Origin, whose filter lists
and resources Thoron adblock reads. The full list is in [`CREDITS.md`](CREDITS.md).

## License

Code is BSD-3-Clause ([`LICENSE.md`](LICENSE.md), © Alexander Frick, with Thoron's changes © KuchiSofts).
Some patches come from GPL-3.0 projects; binaries that contain them are distributed under GPL-3.0 terms, with
their source in this repository. uBlock Origin is GPL-3.0. The Thoron logo is CC BY 4.0. Details are in
[`NOTICE`](NOTICE).

<sub>The original Thorium README is kept at [`docs/upstream/THORIUM_README.md`](docs/upstream/THORIUM_README.md).</sub>
