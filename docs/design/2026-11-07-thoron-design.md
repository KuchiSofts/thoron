# Thoron (a Thorium-based browser by KuchiSofts) - Design

> **Scope as of 2027-01-01.** Thoron targets only Windows 11 on x64 and ARM64. Linux work is frozen.
> The original design included Ubuntu. Its Linux sections remain here for reference.

Status: **approved by owner 2026-11-07** · Date: 2026-11-07 · Owner: KuchiSofts

**Name [owner]: Thoron.** Thoron is the radioactive gas (radon-220) that thorium naturally decays
into: "born from Thorium". Every surface (README, installer, About page) credits Thorium by
Alex313031 as the origin, and states that Thoron is independent and not endorsed by the Thorium
project. The source repository is `KuchiSofts/thoron` (renamed on 2026-11-07; GitHub Support detached it from the Thorium fork network on 2026-12-28, ROADMAP D.6; credit to Thorium stays in the docs and in the full git history).

This document describes what we are building in the `KuchiSofts/thoron` fork and why,
so that a builder can plan the work without further back-and-forth. Items marked
**[owner]** were decided by the owner. Items marked **[call]** are the author's
defaults; the owner may override them.

---

## 1. Intent and why

Thorium is a performance-focused Chromium fork created by Alex313031 and maintained today by a
small group of volunteers. Thoron builds on their work. A review of upstream in November 2026
(source, releases and issues) shaped the goals below.

**Observations** (all verifiable from public data on 2026-11-07):

- Version gap. Chrome stable was 158.0.8127.18, and the newest Thorium release was
  156.0.8078.28. Older Thorium releases lack later Chromium security fixes.
- Release traceability. The `M150.0.7871.47` and `M150.0.7871.101` release tags (in
  Alex313031/thorium and gz83/thorium) point to commit `91b29e1`, which is the M138 `main`
  branch. The M150 source branch linked from those release pages is no longer available. The M156
  release commit is reachable only through its tag. This makes it hard for outsiders to match a
  binary to its exact source.
- Release process. Upstream's maintainer has described building, packaging and publishing
  releases as a manual process. Automating it is a stated hope
  ([upstream issue #1313](https://github.com/Alex313031/thorium/issues/1313)). Releases are not
  code-signed.
- Windows updates. Upstream does not currently ship a Windows updater. Users update by
  downloading new installers (about 190-310 MB), or use the community Thorium-WinUpdater.
- Code review result. No telemetry, crypto-mining, remote-execution, persistence or unknown
  network endpoints were found in the M156 changes. A sample installed M150 build was byte-identical
  to its official release.

The goal is **traceable builds, faster security updates and a built-in updater**. Upstream's code
and its maintainers are not in question.

**[owner]** The goal is the fastest, smartest and most secure Thoron: no memory leaks, no CPU
hogging. Releases are built from public, audited source, ship with a full changelog, always
credit upstream authors, never infringe copyright, and update themselves in small downloads
without ever touching user data.

## 2. Who it is for **[owner]**

Public users on GitHub, specifically:
1. Existing Thorium users, who switch in place and keep everything (bookmarks, passwords,
   history, extensions, settings).
2. New users.
3. The owner, as a daily driver.

Platforms **[owner, updated 2026-11-07]**:

| OS | CPUs |
|---|---|
| Windows 11 | x64 (AMD, Intel), ARM64 (for example Snapdragon X) |
| Ubuntu Linux | x64 (AMD, Intel), ARM64 |

**[call]** Supported Ubuntu releases are the current LTS releases (24.04 and 26.04). Other
Debian/Ubuntu derivatives are best-effort.

## 3. Goals, non-goals, anti-goals

### Goals
- G1 Trustworthy builds. Every release is built from a tagged commit in this repo; the tag
  points to exactly what was built. Every artifact has a SHA-256 checksum and an Ed25519
  signature. Binaries are Authenticode-signed once a certificate exists (see §11).
- G2 Security currency. Track Chrome stable. Targets **[call]**: ship within 7 days of a
  Chrome release that fixes an in-the-wild exploit, and within 14 days of a new Chrome major
  version.
- G3 Smart updater for installed and portable builds: small delta downloads with a full
  package fallback, background staging, swap on relaunch, automatic CPU-variant selection,
  pre-update profile snapshots, one-step rollback, signed manifests. **[owner]**: it must never
  remove user data, and full installers and portable packs stay downloadable.
- G4 Full changelog every release [owner]: Chromium version and security fixes, upstream
  patch changes, our changes, fixed issues, known issues, checksums, and credits.
- G5 Credits and copyright [owner]: always credit; keep every copyright and license notice;
  never infringe.
- G6 Built-in ad blocking based on uBlock Origin, kept up to date.
- G7 Measured performance: no CPU or memory regressions release over release, tracked with
  repeatable benchmarks.

### Non-goals (for now)
- macOS, Android, ChromiumOS, 32-bit (x86 or ARM), non-Ubuntu Linux packaging (Fedora RPM,
  Flatpak, Arch), and Windows 10 builds. Windows 10 may work but is untested.
- Running our own update servers or databases. Everything is served from GitHub as static files.
- Supporting every SIMD variant upstream ships. We ship the minimum set in §6.3.

### Anti-goals (failure even if it "works")
- Any loss of user data, ever, including on update, rollback, uninstall or migration.
- Any telemetry or phoning home beyond fetching the update manifest and packages.
- Shipping a binary that cannot be traced to a public commit.
- Taking over an existing Thorium install without the user's explicit consent.
- Implying that Alex313031 or upstream maintainers endorse this fork.
- Updates that need admin rights or a UAC prompt.
- Personal or profile data ever entering the repository.

## 4. Constraints and known facts

- Build host. Chromium cannot build on free GitHub-hosted runners (6-hour limit, about 14 GB
  of disk). Builds run on a maintainer-owned high-end Windows 11 workstation (16+ cores, AVX2 and
  AVX-512, 64 GB-class RAM, well over 1 TB free), which is enough for Chromium builds. That
  machine may later become a self-hosted runner.
- Build hosts per platform [call]:
  - Windows x64 and Windows ARM64: built on the Windows PC. Chromium supports cross-compiling
    ARM64 from x64.
  - Linux x64 and Linux ARM64: built in **WSL2 Ubuntu 24.04** on the same PC, with ARM64
    cross-compiled using the Chromium sysroot. Chromium cannot build Linux targets from Windows.
  - Disk: budget about 150 GB per checkout and output directory.
- ARM testing: ARM builds are cross-compiled. Until the owner has ARM hardware, they get smoke
  tests under emulation (QEMU) plus community testers. A real Windows-on-ARM device and an ARM64
  Linux device are recommended before ARM leaves "beta".
- Linux sandbox: Ubuntu 23.10+ restricts unprivileged user namespaces. The `.deb` must install
  an AppArmor profile so Chromium's sandbox works. Builds must never fall back to `--no-sandbox`.
- Toolchain. Visual Studio 2022, Windows 11 SDK 10.0.22621.x, depot_tools, and 100+ GB per
  checkout (see `docs/build/WINDOWS.md`).
- Starting source. Upstream's newest release source is gz83 tag `M156.0.8078.28`
  (commit `de9a1bc6`). Upstream `main` is still M138.
- Upstream patch series. M156 applies an ordered patch series (`patch_scripts/series/series`)
  plus overlay files under `src/`.
- Manifest V2. Chromium is removing Manifest V2 extension support, which uBlock Origin
  needs. Thorium currently keeps it working with patches, and the cost grows with each Chromium
  version.
- Delta tooling. Chromium ships Zucchini (`//components/zucchini`), Google's binary-diff tool
  for Windows executables.
- GitHub API limits. Unauthenticated GitHub API calls are capped at 60 per hour per IP, so
  update checks must use static release-asset URLs, not the API.

## 5. Repository and source strategy [call]

- Keep upstream as read-only remotes (`Alex313031/thorium`, `gz83/thorium`). Never rewrite upstream
  history.
- Default branch `main` holds the README, ROADMAP, CREDITS, SECURITY, CHANGELOG, docs, tools and
  branding, and no upstream source: the builds use the pinned, audited upstream checkout.
  Build branches are named `ks/M<major>`, for example `ks/M156` from gz83 `de9a1bc6`, then
  `ks/M158`.
- Our own changes live as separate, clearly named patches (`other/ks-*.patch`) with our header,
  so the upstream patch series stays recognisable and attributable.
- Every upstream merge is reviewed with the audit scripts (§9) before it lands.
- Tags are signed and match the exact commit built. Commits are made under a GitHub noreply
  identity (see §11).

## 6. Build, variants and packaging

### 6.1 Build
- A single scripted entry point (Python at first, Rust since the owner's decision of 2026-12-02, ROADMAP R)
  runs: sync to the pinned Chromium tag, apply the series,
  build, package, sign, and produce release metadata.
- It writes `BUILDINFO.json` into every release: Chromium tag, our commit, depot_tools
  revision, GN args hash and build timestamp. `thoron-build buildinfo` reads the Chromium revision
  and compiler versions from the build tree. On Windows the out folder's environment file identifies
  Visual Studio, MSVC and the SDK. The record omits installation paths and the rest of the environment.
- Deterministic-build options are enabled where Chromium supports them, so a second builder can
  compare hashes later. That comparison is a stretch goal.

### 6.2 What ships in each release
- A full installer (mini_installer based), per variant.
- A portable ZIP, per variant.
- Delta packages from each of the previous 3 releases, per variant.
- `update-manifest.json` with its signature.
- `SHA256SUMS` with its signature.
- `BUILDINFO.json`, release notes (changelog excerpt), and a license bundle.

### 6.3 Variants [call]

| Platform | Variants | Packages |
|---|---|---|
| Windows x64 | **AVX2** (primary), **SSE4** (fallback) | installer `.exe`, portable `.zip` |
| Windows ARM64 | **ARM64** (armv8-a baseline) | installer `.exe`, portable `.zip` |
| Linux x64 | **AVX2** (primary), **SSE4** (fallback) | `.deb` (signed APT repo), portable `.tar.xz` |
| Linux ARM64 | **ARM64** | `.deb` (signed APT repo), portable `.tar.xz` |

- SSE4 fallback covers PCs without AVX2. Windows 11 still supports some Celeron, Pentium Silver
  and Pentium Gold models that lack it.
- AVX-512 is not shipped at first, because of upstream crash report #1278. It can be added once
  stable.
- Automatic choice: the installer and updater pick the variant from the CPU's features (§7.5).
  Users never have to choose.
- One `.deb` per architecture: Linux packaging cannot choose a variant at install time, so the
  x64 `.deb` installs both AVX2 and SSE4 binaries, and a tiny launcher picks one at start.
  - [call] The size cost of this (about double the binaries) is accepted for correctness.
  - Alternative for the builder to evaluate: separate packages `-avx2` and `-sse4`, with a meta
    package.

## 7. Smart update system (installed and portable)

### 7.1 Architecture [call]
- The updater is our own: a small `thoron_update.exe` built inside the Chromium tree. It reuses
  Chromium's Zucchini, BoringSSL (signature checks) and base libraries.
- One engine for both modes. The same updater serves installed and portable builds.
- No server. It reads a signed static manifest from GitHub Releases.
- Why not Chrome's own Omaha updater: the Chromium updater (`//chrome/updater`) needs a dynamic
  Omaha server and does not support portable mode.
- Reuse Chromium's existing update experience. The "relaunch to update" badge and the
  in-use executable swap (`new_thoron.exe` plus rename on next start) are used wherever
  possible, rather than reinventing them.

### 7.2 Manifest and trust
- A stable URL serves `update-manifest.json` plus a detached Ed25519 signature:
  `https://github.com/KuchiSofts/thoron/releases/latest/download/update-manifest.json`.
- Contents: channel, version, Chromium version, release date, a `critical` flag (security release),
  `min_updater_version`, an `expires` timestamp, and, per variant, the full package and the deltas
  (`from_version`, URL, size, SHA-256).
- Verification: the public key is compiled into the updater. The signature is checked before
  anything is parsed. HTTPS only.
- Freeze-attack protection (inspired by The Update Framework): if the only manifest the updater
  can obtain has expired, it warns that it "cannot verify updates" instead of silently reporting
  "up to date". A copy that has not verified a manifest for 14 days says so on its About page and with an
  app menu badge of its own; a copy installed for every user keeps that date in `Local State`. The parts
  of one copy (its browsers, the daily task) keep the highest serial any of them accepted in the update
  folder, and from 0.1.13 each of them refuses a manifest below it as replayed (ROADMAP P3.32, P3.44,
  P3.49).
- Downgrade protection: a manifest older than the installed version is rejected, except through
  the explicit rollback command.
- Key management: the root signing key is kept offline. A key rotation is valid only if the old
  key signed it.

### 7.3 Delta packages
- Per-file operations against the installed version directory: `keep`, `patch` (Zucchini),
  `add`, `delete`.
- Each operation lists the old SHA-256 and the new SHA-256.
- Staging: applied into `Application\<new>.staging\`. Every file's hash is checked, then the
  folder is atomically renamed to `Application\<new>\`. Chromium's side-by-side version folders make
  this safe while the browser is running.
- Fallback: if any base file doesn't match (modified or damaged install), the updater
  automatically downloads the full package instead. It never patches a file it can't verify.
- Cheapest route: the updater compares the size of chaining deltas with the full package and
  downloads whichever is smaller.

### 7.4 Applying the update
- Browser running: stage the new version, show the relaunch badge, and swap on the next start
  using Chromium's existing mechanism.
- Browser closed: swap immediately.
- The previous version folder (N-1) is kept for rollback; older ones are removed.
- Portable: the same steps, inside the portable folder.
  - The portable launcher performs the swap on its next start.
  - It leaves **no trace** outside its folder: no registry entries, no scheduled task.
- Updater self-update: the updater updates itself through the same manifest
  (`min_updater_version`).

### 7.5 Smart behaviour
- Picks the right build: it chooses the fastest variant the CPU supports.
  - If a portable copy is moved to a PC that can't run its variant, the launcher warns instead of
    crashing, and offers the compatible build.
- Downloads politely: downloads resume after interruptions (HTTP range requests or Windows BITS),
  run at low priority, pause on metered connections, and respect proxy settings.
- Checks on a schedule:
  - Installed builds check 60 seconds after browser start, and daily via a per-user scheduled task
    (no admin rights).
  - Portable builds check only while the browser is running.
- Shows its status on the About page (`chrome://settings/help`): checking, downloading %, ready to
  relaunch, or up to date, plus a "What's new" link to the changelog.
- Urgent updates stand out: critical security updates get a more prominent prompt.
- User controls: automatic, notify-only, or off. The command line supports `--check`, `--apply`,
  `--status` and `--rollback`.
- Local log only: it keeps a local log with no personal data. No telemetry.

### 7.5a Linux update model [call]

Linux has three install types, each with one updater (never both):

**1. System install (`.deb`)**
- Updated **only through our signed APT repository**. It is static, hosted on GitHub Pages, and has a
  signed `InRelease` file.
  - As built (ROADMAP P2.10, 2026-11-21): the packages are too large for Pages (over 100 MB each), so it is a
    flat repository in a release of its own (tag `apt`), its signed index beside the packages, with a
    `Valid-Until`; the SSE4.2 build is the package `thoron-browser-sse4` (`docs/release/APT.md`).
  - Upstream's APT repository is unsigned (issues #1164, #1049). Ours never is.
- `apt` owns these files. Our updater never modifies dpkg-managed files.
- Downloads are full packages. Delta support via `debdelta` is a later optional improvement.
- Before a major version: the snapshot (§7.6) is taken **per user, by the browser itself**,
  before the profile is first opened by the new major version. The root-run package scripts never
  read or copy anyone's profile (least privilege).

**2. Per-user self-updating install** (`~/.local/share/thoron`)
- The same delta updater as Windows: Zucchini supports ELF on x64 and ARM64.
- No root is needed.
- Built 2026-11-21 (P3.10): the portable folder's `install-for-this-user` copies the program there, adds a menu
  entry and a systemd user timer whose daily run starts Thoron headless on a profile folder of its own, looks
  once, installs what it finds and exits. Ubuntu 23.10 and later let only programs named in an AppArmor
  profile use the user namespaces of the sandbox, so there an administrator allows it once, as for the
  portable copy; Thoron never asks for root itself, and never runs without its sandbox.
- It is the recommended choice for users who want small, fast updates.

**3. Portable (`.tar.xz`)**
- The same delta updater, inside its folder, leaving no trace outside it.

**Common to all three**
- Profile location: `~/.config/thoron` (Chromium's default), or inside the portable folder.

### 7.6 Data-safety model **[owner: never remove user data]**
- Never touches the profile: the updater never writes, moves or deletes anything inside
  `User Data`. Its only write targets are the application folder and the snapshot folder.
- Snapshot before every major-version jump (Chromium profiles cannot be opened by older
  versions):
  - When: at the swap moment, while the browser is closed.
  - What: a snapshot of every profile's critical files: `Local State`, `Preferences`,
    `Secure Preferences`, `Bookmarks`, `Login Data*`, `Web Data`, `History`, `Cookies`,
    extension settings, and sessions.
  - Where: stored next to `User Data`, never inside it, one folder per update (`<from>-<to>`).
  - Verified: SHA-256 hashes plus an SQLite integrity check.
  - Kept: the last 2 snapshots.
  - Optionally, a full snapshot.
- Rollback restores the previous app folder and, if the profile was migrated, the snapshot.
  - It warns clearly that changes made since the update (new bookmarks, new passwords) will be
    lost.
  - It needs explicit confirmation.
- Uninstall: keeps user data by default. "Also delete browsing data" stays unchecked.

### 7.6a The way back for an installed copy [call]
Written 2026-12-19 for ROADMAP P3.27 and P3.30, before any code, and revised after its first review the
same day: decided on 2026-12-20 (section 15, call 12). Calls 1 to 6 are built in Thoron 0.1.12 (5 and 6
with the changes noted under them); call 7 is built in Thoron 0.1.13 (2026-12-22, with the changes noted under it), and so is the About page's way back of a copy that keeps its version folders (call 8). What it starts from, read in the code of Chromium 160 and Thoron 0.1.11:

- An installed copy keeps one version folder, and its `Installer` folder holds only `setup.exe`.
  Nothing on the PC can put the version before back.
- Chromium's installer installs an older version only with `allow_downgrade` (the initial preference,
  or the `--allow-downgrade` switch). It then writes `DowngradeVersion` under the copy's `ClientState`
  key. When the older version is of a lower Chromium major than that value, its first start moves
  `User Data` aside as `*.CHROME_DELETE` and deletes it (`DowngradeManager`, `kAdministrativeWipe`); a
  way back within one Chromium major deletes nothing.
- On a PC joined to a domain or to Azure AD, or one with a management token, Chromium also takes a
  snapshot of its own at every major update, and at the first start of an older major it moves
  `User Data` aside and puts that snapshot back, whatever `DowngradeVersion` says. Its snapshot has no
  extensions, Local Storage or IndexedDB, so those are lost.
- Only the browser's own install leaves the `pending-snapshot` marker (`update_client.cc`). A major
  update that the daily task installs (`ThoronSetup.exe --scheduled`, which runs whether Thoron is open
  or not) gets no snapshot. That is a defect of its own, fixed before the next major update (P3.39).
  Fixed in Thoron 0.1.11: ThoronSetup leaves the marker before it runs the installer of a higher major
  version (none for a minor one, and a marker already there is kept), and Windows Sandbox showed the
  snapshot taken at the new version's first start after the daily task's install. In 0.1.11 the older
  version, started while the installer runs, dropped the marker (it was not older than itself), and
  Setup left it again after the install only while the new version waited for a relaunch
  (`new_thoron.exe`), so two starts still lost it: one that had started but not yet read the marker when
  Setup looked, and one that started during the install and closed before the installer checked whether
  `thoron.exe` was in use. Fixed in Thoron 0.1.12 (P3.40): only the first start of a higher major
  version touches the marker; the older version, a minor update and a start after a way back leave it as
  it is. A `.try` (an attempt a kill or a crash stopped) is cleaned up by whichever start comes next
  (P3.41, also 0.1.12): once the folder under its label is the attempt's own, the `.try` names the version
  that takes the snapshot, and the cleanup works under that version's label, so the half copy goes and a
  whole snapshot it set aside gets its name back; a `.try` stopped before that, or left by 0.1.11, names
  no such version and no folder is touched. No whole snapshot is removed for a stopped attempt: the
  `.try` goes once the new snapshot is kept, before the oldest are removed, and before a snapshot set
  aside takes its name back (after a stopped attempt or a copy that failed its check) the `.try` is
  rewritten to its one line, so a kill or a `.try` that cannot be removed leaves a later start nothing
  to remove; when it cannot be rewritten it is removed instead, and when it can be neither, the snapshot set aside keeps its `-older` name, not lost. Nothing is put back while the folder under the label is still there (a file of it held open: a move onto a folder puts the one set aside inside it), and nothing is set aside onto a `-older` folder that could not be removed; the `.try` then keeps naming the label and a later start tries again. Setup does not write the marker once `thoron.exe` may be the new version: that
  one may have started without it, and a marker written then would take a snapshot of profiles it
  opened; it leaves it again only while `new_thoron.exe` waits, for an older version of 0.1.11 or
  before, and replaces a marker the release would not take. The fix acts once the version replaced is
  0.1.12 or later, so 0.1.12 is published before any 161 release. A marker that cannot be read at a
  start stays, and the start is noted (`pending-snapshot.seen`); when the noted start was the new
  version's, the start that would take the marker drops it and takes nothing (`opened`): no snapshot is
  a safe failure, a snapshot of profiles the new version opened is not. One narrow case stays: two major
  versions installed one after the other before either started, and the one between started and closed
  during the next one's install, before the in-use check. A marker Setup left after an older version's first start was stopped during its own
  snapshot (`pending-snapshot.try`) is taken at the next start, before the profiles are opened, never at
  a later one that would copy profiles the new version opened. The order of releases matters: the daily
  task runs the installed version's own ThoronSetup (`<version>\ThoronSetup.exe`, the task its installer
  registers), so a copy on 0.1.10 or older that goes straight to a Chromium 161 release gets no marker.
  Thoron 0.1.11 is what P3.39 needs (a Setup that leaves the marker); 0.1.12 is what must be published
  before any 161 release (P3.40).
- Up to Thoron 0.1.11 the daily task installs every release newer than the installed one: it reads
  neither `passed-over` nor the update lock (P3.36). From 0.1.12 it does both (call 4).

The calls:

1. **Chromium's downgrade handling is off.** The build sets `enable_downgrade_processing = false`, so
   no start of Thoron moves, deletes or replaces a profile because of a version, on a managed PC or
   not. As a second layer, Thoron's installer never writes `DowngradeVersion` and deletes one it
   finds (`AddUpdateDowngradeVersionItem`), and `--way-back` deletes it again after the older
   installer ran, since that installer is the older release's own. A check plants what Chromium's
   code would act on (a `DowngradeVersion`, a newer `Last Version` and a `User Data\Snapshots\<older>`
   folder), starts the older version and finds `User Data` unchanged; a build check finds the flag
   off in the release arguments (`thoron-build release-args check` refuses an args file without it).
   Chromium's snapshot folders and `*.CHROME_DELETE` folders already on a PC are the person's data and
   are left as they are; Clear browsing data keeps removing Chromium's snapshots, through a small patch
   that takes that part out of the flag (`snapshot_file_collector` and the remover's step build on every
   desktop platform), and the snapshot policy's pref stays registered, since the policy still maps to
   it. What was compiled with the flag off is in ROADMAP P3.27.
2. **The older program is downloaded again, not kept.** When an install ends, the copy records the
   installer of the release it now runs in `installed-release` in its update folder: version, Thoron
   version, URL, size, SHA-256 and whether the release was `critical`, taken only from a manifest that
   verified (the browser's look, the daily task's look, or ThoronSetup's first install). An install
   moves that record to `previous-release` only when its version is the version being replaced;
   anything else (a full installer run by hand in between) clears `previous-release`, and a record
   that cannot be written clears both. An install of the same version again over the copy
   rewrites `installed-release` and keeps `previous-release` when it replaced that same version (a
   repair, the other build of one release) or the version `previous-release` names (another
   browser of the copy recorded it first); over any other version it clears it, and a first install
   clears it too. ThoronSetup counts the version installed (from 0.1.12 the one the program names when its folder
   is there, `new_thoron.exe` only when `installed-release` names it too, else the newest whole version
   folder, one with `chrome.dll` in it, so a folder that a way back or an uninstall could not remove, for
   a file held open in it, is no version, and neither is a release whose install stopped before its end,
   P3.43) as the
   version replaced only when the
   start guard's record (P3.30) names it as a version that started well here (good, or closed by
   hand before its first idle moment with no crash counted): a version that waits for a relaunch
   (`new_thoron.exe`), that the daily task installed while Thoron was closed, or that crashed at
   start never ran well here, so it is no version to go back to. A record is
   written only when the install happened: the browser's own install of an installed copy (from
   0.1.12 not when the copy starts that release already, which another browser of the copy or Setup
   installed and recorded, `installed-release` naming it, so an install stopped before its end does not
   count: the browser then runs no installer, whose repair in place the exit code
   would not tell from an update, and writes neither record nor `pending-snapshot` marker, P3.42), and ThoronSetup's when the installer's exit code says so (0, the code Chromium's
   `setup.exe` ends every install that worked with; from 0.1.12 any other code, the mini installer's
   GENERIC_ERROR 1 included, installed nothing, for the browser too, P3.45; 3 (a copy for every user is there, which the installer started), 4 (a newer version is installed) and 125 (Cancel) are no failure: ThoronSetup ends them with 16, 17 and 18 and words of its own, and a release refused with 3 or 4 is kept in the copy's update folder (`refused-release`, written by whichever of the browser, the daily task and a run by hand got the code, removed by an install that worked and by a way back, read by an installed copy only), so neither the browser's looks that would install nor the daily task download it again until a newer one comes, while the person's Check again in Automatic and a run of ThoronSetup by hand try it once more, P3.47); ThoronSetup clears both instead when the release is older than its own build, so a
   release named after a halted one never becomes a target (written, `installed-release` would become
   `previous-release` at the next update over it); after such an install while Thoron runs, the next
   daily look, by that release's own ThoronSetup, installs it once more and records it. Keeping the file was weighed and set aside:
   a delta update never has the full installer of the version it makes, and 143 MB kept on every PC
   for a rare case is too much. The cost: the way back needs the network, and the release must still
   be on GitHub. A copy installed by hand from a full installer has no record, so the way back is
   offered only from its second update on.
3. **The records are untrusted input.** They are parsed as strictly as the start guard's record (one
   fixed form, a length limit, anything else is no record), and the manifest's rules are applied
   again to what they name: https, an allowed host, the size limit, a hash of 64 hex digits. The
   parser gets a fuzzer (S.22). A program that can write the update folder already runs as the same
   user and could change the program folder itself, so the records give it nothing new.
4. **Only the version this copy ran before.** The target is `previous-release` and nothing else:
   never a version a manifest names, never an older one. The serial is not lowered. The release left
   is written to `passed-over`. The daily task honours `passed-over` (it ends as up to date when the
   release on offer is the one passed over) and takes the update lock, like the browser, before it
   reads the installed version and to the end of the install (when another holds it, or it cannot
   be made, Setup ends with 12 and installs nothing); both have unit tests. A person's run of ThoronSetup does not honour `passed-over`: it is the person's choice. From 0.1.12 it
   takes the update lock, from before its download to the end of the install, and ends with 15 when
   another update of the copy holds it (P3.46); one that cannot be made does not stop it, as none of the
   others installs then. Run from a version folder of a copy installed for every user, it takes the lock of this
   user's copy, the one its installer changes as this user (P3.48); the path is compared without regard to
   case, a short (8.3) one made long first. It does not wait for what the
   installer's `setup.exe` may leave running: the `--delete-old-versions` retry leaves any job, deletes only
   version folders that `thoron.exe` and `new_thoron.exe` do not name, and writes nothing in `Update`. It
   never runs beside an installer (`SetupSingleton`): between its attempts it stops when one starts, and an
   installer that starts during an attempt waits up to 5 seconds for it, else ends with 60 and installs
   nothing. So the lock guards none of it (P3.48). After a way back, `previous-release` is cleared and `installed-release` is the release
   gone back to. The invariant: only releases that carry call 1 write records, so every target of a
   way back carries it too; call 1 and the records ship in one release.
5. **The person goes back from the About page.** "Go back to Thoron `<version>`" is shown when
   `previous-release` exists and no update waits for a relaunch. The warning says that everything
   changed in the profile since a major update is lost, and that the older version lacks the newer
   one's fixes (named as security fixes when the newer release was `critical`); nothing happens
   without the confirmation. The snapshot is verified then, on the click, not each time the page
   opens (it can be 2 GB). When the update crossed a major version and no snapshot verifies (none was
   taken, as after a daily task's install before P3.39, or it failed or was too big), the way back
   goes only on the person's explicit OK to a second warning: the older version erases what the
   newer one moved ahead in some databases (autofill data, favicons, top sites) and keeps the rest.
   The way back is something the person asked for, so it downloads in every update mode and on a
   metered connection, as Check again does.
   Built 2026-12-20: the line and its button are on the About page of a copy installed for this user
   (`WayBackForPage`, `OfferWayBack` in `way_back.h`), only when `installed-release` names the version
   that runs, `previous-release` an older one, the program names the version that runs (read as Chromium's installer reads it), and neither a newer whole version folder nor `new_thoron.exe`
   nor the browser's own update waits (it checks, downloads, installs or waits for its relaunch; the
   page asks again when a look ends); the
   browser must run on the copy's own `User Data`, since another `--user-data-dir` has no snapshot of
   its own. The click asks the warning, which names what the snapshot puts back (bookmarks,
   settings, saved passwords, history, cookies, autofill data, address bar suggestions, most visited
   sites and open tabs) and that site icons may be lost; its OK checks the snapshot
   (`VerifySnapshot`) when the update crossed a major version, and a snapshot that does not verify
   brings the second warning; only then does the browser start ThoronSetup and close.
6. **ThoronSetup does the work, in this order.** The browser starts ThoronSetup in a new mode,
   `--way-back`, from a copy of itself in a new temporary folder (so the installer can replace the
   version folder), with the program folder named on its command line; ThoronSetup checks that it is
   this user's install and not one for every user. Its window shows what it is doing. At the
   hand-off it takes the update lock and writes a `way-back` marker; a start of Thoron that finds
   the marker waits and shows that window, and the marker counts only while a way back holds the
   lock: a start that can take the lock itself removes the marker and goes on, so a way back cut off
   by a power cut never stops Thoron from starting. ThoronSetup downloads and checks the installer
   while Thoron may still run, waits until no process of the program folder runs, writes
   `passed-over`, runs the installer with `--allow-downgrade` and
   `--do-not-launch-chrome`, deletes `DowngradeVersion`, restores the snapshot with P3.8's code when
   the update crossed a major version, removes the marker and starts Thoron. When a step before the
   install fails, nothing has changed; when the install fails, the copy is still the newer version
   and the `passed-over` record is removed; when the restore fails, the first start asks as in call
   7. `update.log` names the step.
   Built 2026-12-20 (`RunWayBack` in `way_back.h`, with the steps ThoronSetup gives it), with these
   changes. A start that finds the marker does not wait: waiting would keep the program folder in
   use, and ThoronSetup waits for exactly that, so the start shows ThoronSetup's window and ends.
   That check runs before the start takes the process singleton or reads `Local State`
   (`ChromeMainDelegate::PostEarlyInitialization`), since `Local State` is in the snapshot put back
   before the install. ThoronSetup starts Thoron at its end (with `--restore-last-session`) once no
   process of the program folder runs, after every end but a wait the person stopped (`kStopped`):
   there Thoron still runs. A version's `Installer\setup.exe` does not count, there and in the wait
   before the install: Chromium's installer leaves it running with `--delete-old-versions` after a
   rename or a folder it could not delete, for minutes, and between its attempts it gives way to the next install itself.
   It waits 60 seconds at most for the browser to end; a Thoron still running then is left as it is.
   The marker counts only while the way back holds both the lock and the marker open (a file held
   open cannot be deleted on Windows): a stale marker found while another update holds the lock is
   removed too. The snapshot is verified again under the lock, before the download. Closing
   ThoronSetup's window during the download stops the way back, as during the wait. The installer
   also gets `--silent` (without it the installer shows its own dialog) and may take 15 minutes at
   most, as in the browser; it runs in a job object, so then it is ended with the `setup.exe` it
   started (the browser's own installs run the same way, and a process setup starts to leave the
   job, its `--delete-old-versions` retry, leaves it). Chromium's installer ends a downgrade with 0,
   as any install (`GetInstallReturnCode`), so the way back is done only when the installer ended
   with 0 and the program is the older version, read as Chromium's installer reads it: the version
   resource of `new_thoron.exe` when a Thoron started meanwhile, else of `thoron.exe`, with that
   version's folder there. A newer folder the installer could not delete (a file held open) does not
   count against it: `thoron.exe` loads only its own version's folder. When `new_thoron.exe` waits,
   ThoronSetup runs the rename command the installer registered (as `SwapNewChromeExeIfPresent` does
   at a start; only a version's `setup.exe` with `--rename-chrome-exe`) once Thoron has ended, so
   the newer `thoron.exe` never starts on the `Local State` put back; if that command fails, the
   next start swaps it in itself after reading `Local State`, the one file that then meets the newer
   version. Setup's window says "Going back to Thoron `<version>`" while the snapshot goes back. The
   snapshot is put back after `passed-over` and before the install, not after it: the older version
   never opens a profile the newer one changed, and when the restore fails nothing is installed and
   the newer version stays, which reads the older files it finds (Chromium moves a profile forward,
   never back). So no record is left for call 7 here; call 7 writes its own. The installer a record
   names must be a file of Thoron's own releases (`/KuchiSofts/thoron/releases/download/` on the
   host). The copies of ThoronSetup left in the temporary folder (the one `CreateNewTempDirectory`
   uses, the system's for an administrator without UAC) are removed at the next way back and at a
   start that finds no way back running; only plain folders named `ThoronWayBack*` holding plain
   files go, and no link is followed.
7. **After three crashed starts, the person decides about the profile.** An installed copy falls back
   by itself as a portable copy does (P3.30): the fourth start hands off to `--way-back` without the
   restore and ends. Across a major version the version that crashed asks first (P3.52), at that same
   start and before any profile opens (right after `TakePendingSnapshot`): put back the snapshot from
   before the update, recommended, since the newer version never finished a start and so changed
   little; keep the profile as it is, with the warning that the older version erases a database
   a newer one moved ahead (`sql::MetaTable` does so for Web Data, the favicons and the top sites);
   start this version once more; or close, so the person can copy the profile folder first. With no
   snapshot that verifies the first answer is not offered, and the text says so. The crash path
   downloads in every update mode and on a metered connection: without it the copy cannot start.
   When the download fails, Setup says so, the newer version opens at its next start and a crash of it
   tries again (see the note below), and Setup says how to go back by hand: uninstall Thoron keeping its data, then run the older release's installer
   (an older installer over a newer install stops with "a higher version is installed"), with the
   same warning about the databases when the versions differ in their Chromium major. When the
   release left was `critical`, the message says that the older version lacks its security fixes.
   Built 2026-12-22, the hand-off: `ThoronSetup --way-back --crashed-starts`, with
   `--without-snapshot` unless the person has the profile put back. The first design had the older
   version ask at its first start; the version that crashed asks instead (decided 2026-12-22, P3.52).
   Asked by the older one, the question came after the switch: only a marker between two versions kept
   the profile from being opened, an older version from before the question would not have asked at all,
   and an install would have had to wait for the answer. Asked before, nothing changes until the answer,
   and the snapshot goes back before the older version is installed or made current, as in call 6. What
   crashed may be the browser's own windows, so the question uses the system's dialogs only: a task
   dialog on Windows; zenity, kdialog or xmessage on Linux, as Chromium does for a profile in use. The
   default button is "Try this version again" and a closed dialog ends the start, so neither changes
   anything, and the next start asks again. A start without a person (the daily task,
   `--no-startup-window`, `--headless`, a test driver) asks nobody and goes on, watched. A portable copy
   and a Linux copy do the same with the older version they have: `passed-over`, the snapshot, then
   `current`; a step that fails is told and asked about again. The browser that put the snapshot back
   writes its own `Local State` at its end, so it puts that one file back once more after its last
   write; on Linux the profile's lock is free by then, so a start by hand in that moment can still read
   the newer file.
   After two reviews (2026-12-22) every file is copied into `thoron-put-back` in the profile folder and
   checked there before the first one is replaced, so what can fail fails before anything changed. The
   replacing itself is many steps, and a third review (2026-12-23) found that a power cut between two of
   them left a profile of both versions. So `thoron-put-back-from` names the snapshot from the first file
   replaced to the last, and the next start, once it holds the profile and before it reads any of it, puts
   the snapshot back once more. It does not when `Local State` is newer than that file: then a browser
   that does not know the file (0.1.12 and before) has used the profile since. A database's journal and
   write-ahead log are moved away before the database is replaced, never after: SQLite would write them
   into the older file. Chromium 160 keeps an encrypted copy of the bookmarks and of the session files and reads it
   first, so the snapshot holds those too, and a restore removes the ones that are newer than the
   snapshot; else the older version would show the newer version's bookmarks. `Local State` is merged: a
   profile added since stays known, or "Add profile" would take its folder and empty it. The start that
   asks or puts back holds a locked mark (in `thoron-put-back`): a second start sees it and
   ends, where Chromium would take the first one for a hung browser and end it in the middle. The mark
   counts for one hour. A mark that nobody holds is a restore that was cut off, and the next start clears
   the copies. And a start of the newer version that waited while the copy went back gives way to the older one
   (`start_given_to_older`), so it never opens the profile the older one now has.
   A way back that did not end in the older version is not tried again at once: the next start opens
   the newer version, watched with the count kept, and only a start right after another crashed one hands off again. So a
   person who closed Setup to keep the newer version, or a release whose installer can no longer be
   downloaded, never shuts the copy out, and Setup runs once for each new crash. Setup tells the end
   of every crash way back, one that worked too, starts Thoron only in the older version and without
   `--restore-last-session` (what the session restores may be what crashed), and its way by hand adds
   setting Updates to Tell me until a newer release is out, since Automatic would install the newer
   release again.
8. **Scope.** A copy installed for one user on Windows. A copy installed for every user has no update
   folder and is the administrator's: the docs say how to reinstall the older release and keep the
   profile. A `.deb` copy: the APT repository keeps one version, so its way back is the older
   release's `.deb` from GitHub, installed with `apt install ./<file> --allow-downgrades`, by hand. A
   Linux per-user install keeps its version folders like a portable copy, and falls back like one
   (P3.30).
   Built 2026-12-22 for Thoron 0.1.13: on a copy that keeps its version folders the About page has the
   line, the warnings and the second warning of call 5 (`OfferKeptWayBack`). The version before is in
   the folder, so nothing is downloaded and no other program does the work: the OK restarts the
   browser, and that start goes back before any profile is opened, by the steps of calls 6 and 7 (the
   update lock, `passed-over`, the snapshot when the update crossed a major version, then `current`).
   Both versions are named by their build numbers, since no record of such a copy holds their release
   numbers. The first design left a marker file for the next start. It was set aside: a restart that a
   page's "Leave this site?" stopped, or a crash on the way, would have left the marker, and some later
   start would have gone back without anyone asking. The request is two switches on that one restart's
   command line instead (`--thoron-go-back=<version>`, `--thoron-put-profile-back`), and every start
   takes them off before it hands its command line on. The start goes back only to the version before
   that `current` names at that moment, whatever the switch says. It counts no crash and leaves the
   start guard's record as it is, so the older version does not say that the newer one crashed. A way
   back that did not work starts the version as it is, and the page says why. A restart that is called
   off takes the request with it, so closing Thoron later does not go back either. The warning says that
   the older version lacks the newer one's fixes, but not that they are security fixes: no record of
   such a copy says whether the release it leaves was `critical`.

Security (THREAT_MODEL U3, U11): the way back adds one path to an older version. No manifest can
start it, the file is the one a verified manifest named for this copy's own earlier release, and only
the person's confirmation or three crashed starts, each with a crash report, set it off.

### 7.7 Own identity + import from existing Thorium **[owner: own identity + import]**

The product has its **own identity** and never installs over an installed Thorium. That identity covers:
- Windows: the product name, the install folder `%LOCALAPPDATA%\Thoron\`, the registry key
  `HKCU\Software\Thoron`, the app GUID in `chromium_install_modes.h`, ProgIDs, and the
  AppUserModelID.
- Linux: the program `thoron`, the package `thoron-browser` in `/opt/kuchisofts/thoron`, the
  `.desktop` file, the app ID `org.kuchisofts.Thoron` and the profile directory `~/.config/thoron`.
  The keyring entry is **not** renamed: Chromium 158 and Thorium both store the Linux
  password key as `Chromium Safe Storage` (app `chromium`), so a copied Thorium profile keeps every
  saved password readable without any key migration. Upstream's developer test shell and its
  prebuilt `pak` tool are not packaged.

Upstream and ours can coexist on the same machine. Version numbers are independent of upstream's.

**Importing on first run (or later from Settings)**
- Detection: if a Thorium profile exists, the browser offers to import it. Locations:
  Windows `%LOCALAPPDATA%\Thorium\User Data`; Linux `~/.config/thorium`; or an upstream portable folder
  chosen by the user.
- What happens:
  1. Thorium must be closed.
  2. The whole profile is **copied, never moved**.
  3. The copy is verified: SHA-256 of every file plus SQLite integrity.
  4. Only then does our browser start on the copy.
- The original stays untouched, and so works as a natural backup.
- Passwords and cookies must survive the import:
  - Windows: the DPAPI-wrapped key travels inside the copied `Local State`, which works because it
    is the same Windows user.
  - Linux: upstream's key lives in the system keyring under `Chromium Safe Storage`, which Thoron
    reads too, so the copied passwords stay readable as they are. This has its own test on GNOME and
    KDE, because a wrong keyring name silently makes every saved password unreadable
    (`thoron-qa-linux linux-keyring-check`, GNOME's keyring and, with `--desktop kde`, KWallet 5 and 6).
- Extensions: they come along in the copy. The frozen Chrome Web Store copy of uBlock Origin
  triggers the optional migration in §10.
- Afterwards: the import never disables, modifies or uninstalls an installed Thorium or its updater.
  The user can remove upstream themselves once satisfied, and is told how.

### 7.7a Import from the browser the user selects - including tabs and tab groups **[owner]**

**The installer step**

The installer, and later Settings, shows **"Import from…"** with:
- Every browser profile it detects, with each profile's name. Supported sources (P2):
  - Chromium family: Thorium, Chrome, Edge, Brave, Chromium, Vivaldi, Opera.
  - Firefox: later (P4).
- A checkbox for each data type:
  - open windows, **tabs and tab groups** (group name, colour, collapsed state, pinned tabs, and each
    tab's back/forward history where available);
  - bookmarks;
  - history;
  - saved passwords;
  - cookies and logged-in sessions;
  - extensions;
  - settings and search engines;
  - autofill.

**Safety**
- The source browser must be closed, because open tabs are only consistent then. The installer
  asks the user to close it and **never** force-closes it. Settings' import then waits once, until
  15 s have passed since the profile's last write, and stops with a message when the profile is still
  written, changes while it is read, or contains a link, a junction or a special file (THREAT_MODEL
  I2, I4).
- Read-only: the source is never modified. Everything is copied, and verified (hash plus SQLite
  integrity) before use.

**Tabs and tab groups**
- They are read from the source's session files (`Sessions/` SNSS files for the Chromium family,
  `sessionstore.jsonlz4` for Firefox).
- They are rebuilt by **our own parser**, not by copying the session files blindly. Other vendors add
  their own session data (Edge workspaces and vertical tabs, Vivaldi stacks), which could crash or
  corrupt a copied session.
- On first start, the windows open exactly as they were: tab order, groups, pinned tabs, and the
  active tab.
- Parser requirements: fuzzing, plus golden test files from each supported browser.
- Status 2026-11-16 (P3.15, command-line version `tools/migrate/sessions.py`): the parser replays the
  SNSS commands as Chromium does and trusts no byte (sizes, counts and work capped; an unknown or
  damaged command is skipped and counted). The import writes the source's session file with two
  changes, and the copy must read exactly as the source: commands Thoron cannot use are left out,
  because Chromium stops reading a session at the first one and loses the rest; and each group's
  link to the source profile's saved groups is taken out, because Thoron closes a restored group
  linked to a saved group it does not know (`TabGroupSyncService::ConnectLocalTabGroup`: "deleted
  remotely"), with its tabs. Unlinked, the group is restored and saved as Thoron's own. Found on the
  way: a minimized window opens as a normal one when Chromium restores a session on Windows, its own
  included.

**What can and cannot be copied (stated honestly in the UI)**

| Source | Tabs + groups | Bookmarks, history, settings | Passwords | Cookies / logins |
|---|---|---|---|---|
| Thorium, Chromium, Brave, Vivaldi, Opera | ✅ | ✅ | ✅ (same OS user) | ✅ (same OS user) |
| Edge | ✅ | ✅ | ✅ if not app-bound, else via guided export | ⚠ best-effort |
| Chrome 127+ | ✅ | ✅ | ⚠ guided: Chrome's own "Export passwords" CSV, imported, then the CSV is securely deleted | ❌ Chrome's app-bound encryption blocks this by design, so sites need a fresh login |
| Firefox (P4) | ✅ | ✅ (Chromium's existing Firefox importer) | ✅ (existing importer) | ❌ |

**Rules**
- Never bypass another browser's protection (for example Chrome's app-bound encryption).
  Techniques for that are what password-stealing malware uses, and contradict "most secure".
- Every import writes a short local report: what was imported, counts per type, what was skipped
  and why; Settings' import also says whether it was stopped. The report contains no secrets.

### 7.8 Portable encryption **[owner: passphrase-encrypted]**
- How it works: portable profiles encrypt saved passwords and cookies with a random profile key.
  That key is wrapped by a key derived from a **user passphrase** (Argon2id, with strong parameters
  recorded in the profile).
- On any PC: the profile opens anywhere once the passphrase is entered.
- Remember this PC (optional): stores a second copy of the profile key, wrapped by the OS
  (DPAPI on Windows, libsecret on Linux), so trusted PCs don't prompt.
- Changing the passphrase rewraps only the profile key; the data is never re-encrypted.
- Forgotten passphrase: passwords and cookies cannot be recovered. That is the point of the
  feature. The setup screen says so plainly and offers a printable recovery key, which is a second
  wrap of the profile key.
- Importing an upstream portable folder (upstream keeps it unencrypted, using
  `--disable-encryption`):
  1. Copy the folder.
  2. Verify the copy.
  3. Encrypt the copy.
  4. Verify that it decrypts.
  5. Only then use it. The original is left as it was.
- Risk control: this changes Chromium's `os_crypt`, a component that can lose data if it is wrong.
  It needs:
  - its own security review;
  - fuzzing of the key-file parser;
  - round-trip tests (encrypt, move to a "new PC" with a fresh OS key store, decrypt).

  It ships behind a version check, and reading old formats stays supported for good.

#### 7.8.1 As built (ROADMAP P4.9, 2026-11-20, Windows)

- The key does not change. Locking takes the key the copy already has (Local State's
  `os_crypt.encrypted_key`, protected by Windows) and keeps it locked in the file `Thoron Portable Key` in the
  User Data folder instead; Local State's copy is then removed. Values stay in Chromium's `v10` format, so
  nothing is encrypted again, and removing the lock puts the key back into Local State.
  **Changed 2026-12-16 (threat model, residual 10; Thoron 0.1.10):** the lock gives the copy a new random
  key, as on Linux (7.8.2), because an old Local State and the Windows account still opened the moved key.
  **Changed again 2026-12-17 (an independent review of that change):** the key Local State held is kept
  only sealed with the new key (AES-256-GCM bound to its purpose) in the pre-lock file `Thoron Portable
  Key.prelock` beside the key file, which the lock writes whole, flushed and read back on the key file's
  own sequence before it writes the key file (a Local State write gives no such guarantee: its reply comes
  also when the write failed). The first start after the lock, before os_crypt, moves every value the old
  key opens to the new key under the tag `t10` with the engine of 7.8.2 (a checked copy of each database,
  one transaction with each value read back, the copy put back on a failure, the next start tries again):
  the password, cookie and Web Data databases, `Extension Cookies`, and the encrypted values of
  Preferences (Thoron Mail's passwords and backup passphrase, Chromium's password hashes), Preferences
  written whole as a new file renamed over it. The pre-lock file then says "moved" and is not looked at
  again. The old key is not dropped: Chromium keeps other values under it that Thoron does not rewrite
  (table below), so at every start of the locked copy the DPAPI key provider gives it for `v10` only to
  read, and the lock's key provider (`t10`) encrypts; where Chromium writes such a value again it is
  under the lock's key. Removing the lock puts the old key back into Local State as Chromium's key and
  keeps the lock's key there (`thoron_portable.former_lock_key`, DPAPI) only to read `t10`, so every
  value opens after a removal whatever was moved; Local State is checked on the drive before the key file
  goes. The lock can be removed at any time; a database a start could not do is named on the page
  (`thoron_portable.new_key_problem`). Locking again seals both keys a removed lock left.

  **Second review, 2026-12-17:** a lock removed before its first start moved the values keeps the pre-lock
  file (Local State gets only the first key back, and the values may be under any of them); the next start
  of the unlocked copy moves what each sealed key opens to the removed lock's key, which reads `t10`, and
  removes the file. A lock set again before that start seals the kept file's keys as well. The state line
  ("pending", "moved") is bound to the seal as associated data; a "moved" line over a "pending" seal is
  pending. A locked copy without a pre-lock file its key opens (missing, another lock's, damaged) whose
  databases hold a value the key does not open (the first value of each column under `v10` or `t10`) asks
  before anything else: quit, or start with those databases set aside, never deleted (Linux: the launcher's
  message, and `--thoron-portable-start-without-key`). Carrying on would lose them: Chromium 160 deletes the
  whole site group of a cookie it cannot decrypt from the database. Only one key per tag fits the Encryptor,
  so after a later lock's first start a removed lock's key no longer reads what Chromium keeps outside the
  moved stores.

  **Third review, 2026-12-17:** the check for a lost pre-lock file runs only for a lock whose key file says it
  wrote one: key file format 2 has a flags byte (`kPreLockFlag`) under the file's MAC, written by Thoron 0.1.10
  on when the lock seals keys; a file without flags is still format 1, byte for byte. A lock made by 0.1.9 has
  no pre-lock file and may hold rows of a key long gone (a copy used unlocked on another PC, where Chromium made
  a new key, before the lock), so it is never checked that way. Starting without a lost file keeps a whole
  checked copy of each database aside and takes out only the rows no key opens. A lock writes its pre-lock
  file as `Thoron Portable Key.prelock.new` and renames it over `Thoron Portable Key.prelock` only once its
  key file is written and checked, so a lock that fails or ends never replaces the one a lock removed before
  its first start kept; the lock's start renames one it left, an unlocked start removes one a failed lock
  left. Setting databases aside never writes over an earlier copy and leaves a database that does not open
  where it is.

  **Fourth review, 2026-12-17:** key file format 2 has a second flag, `kNewKeyInUseFlag`: a Windows start of
  this Thoron sets it (written again with the key file's own crash-safe write and read back) before anything
  is saved under `t10`, and every lock of this Thoron sets it; 0.1.9 then refuses the copy as a newer Thoron's
  instead of dropping `t10` cookies it cannot read. It does not turn the lost-file check on (only
  `kPreLockFlag` does); the parser takes exactly the known bits. A copy whose lock 0.1.10 removed has no key
  file to carry it: the user guide says not to go back to 0.1.9. Taking out rows no key opens runs with
  `PRAGMA foreign_keys = ON`, as LoginDatabase does, so a login's notes and insecure-credential rows go with
  it; a failed delete wipes the copy it made.

  **Changed 2026-12-25 (an internal review of the lock; Thoron 0.1.13; threat model E13, E14, E16):** what
  holds for someone who can write to the drive without the passphrase, on Windows and on Linux (7.8.2).
  Links are never followed in a locked copy's profile: the engine changes, wipes and moves nothing through a
  link. A profile folder, its `Network` folder or a database that is a symbolic link (on Windows a junction
  too, asked of the entry itself; what cannot be asked is not trusted) is refused and counts as failed; a
  link under the name of a database's side file is removed as a link; of a link only the link is deleted.
  Putting a database back gives a result, and a copy is wiped only once its database is whole (it opens, has
  tables and passes SQLite's `quick_check`). Every start first puts a damaged or missing database back from
  its whole copy and sets the damaged one aside. A copy that can be neither put back, moved nor copied aside
  is marked (`<database>.thoron-keep`) and nothing is wiped while the mark is there; when the mark cannot be
  written either, the browser quits before a profile opens and says why. Whether a key opens a copy's values
  is decided from every value of a column, not from the first one as the second review above has it. Local
  State's key says that a lock was removed only when this Windows account opens it (DPAPI): a copy with a
  lock's values, no key file and a key the account cannot open is asked, and after Yes that key is cleared
  so that Chromium makes a new one. The files set aside are named on `chrome://thoron-portable`. When the
  lock is removed the key file goes last, after the files beside it (`.damaged`, `.old`, `.new`). What the
  page sends is wiped from its message once the handler has read it (E15).

  Where Chromium (M160) keeps values with os_crypt in a portable copy, and what a lock does with them:

  | Values | Where | At the first start after a lock |
  |---|---|---|
  | Passwords, password notes | `Login Data`, `Login Data For Account` | moved |
  | Cookies | `Network/Cookies` (`Cookies`), `Extension Cookies` | moved |
  | Cards, IBANs, CVCs, sign-in tokens, Autofill AI values | `Web Data`, `Account Web Data` | moved |
  | Thoron Mail passwords, backup passphrase and mark | Preferences `thoron_mail.*` | moved |
  | Password hashes (reuse warnings) | Preferences `profile.password_hash_data_list` | moved |
  | Search engine URL hashes, sign-in token copies | `Web Data` `keywords`, token service | kept readable; Chromium writes them again (`should_reencrypt`) |
  | Sync's keys (Nigori, bootstrap tokens), trusted vault, passkey enclave state | `Sync Data`, Preferences `sync.*`, `trusted_vault*.pb`, `passkey_enclave_state` | kept readable with the old key; under it until Chromium writes them again |
  | Tracked preferences' encrypted hashes, device and enterprise tokens, GCM, and where their features are on: encrypted sessions, bookmarks, page content, the keys of encrypted databases | Preferences `protection.*`, Local State, `GCM Store`, others | kept readable with the old key; under it until Chromium writes them again |

  App-Bound encryption (`v20`) never applies to a portable copy: it needs a system install and the default
  User Data folder (`app_bound_encryption_win.cc`), and a portable copy has neither.
- The key file (format 1, `components/thoron_portable_key/key_file.h`) holds one passphrase lock
  (Argon2id, RFC 9106, with its own cost and salt; at least 64 MiB, 3 passes, 4 lanes, at most 1 GiB, 32
  passes, 16 lanes; setup measures this PC and asks for up to 256 MiB), at most one recovery-key lock
  (HKDF-SHA256 of 128 random bits) and up to six remembered-PC locks (DPAPI for one Windows account on one
  PC, kept in the file, so the drive alone opens nothing). Each lock is AES-256-GCM with its kind, cost and
  salt bound in; the whole file carries an HMAC-SHA256 under a key derived from the profile key, checked
  once any lock opens. Nothing else is read; the reader is fuzzed.
- Passphrase: at least 12 characters, taken as Unicode NFC in UTF-8 so the same characters typed
  elsewhere open the copy; the memory that held it is wiped once the key is derived.
- Recovery key: 128 random bits and a 32-bit check, written as eight groups of four characters of
  Crockford's base 32 (O read as 0, I and L as 1); setup asks for its last group before it locks.
- Writing the file never leaves a copy that cannot be opened: the new file is written whole and
  flushed beside the old one, the old one moved aside, the new one put in place, the old one removed; a
  start finishes or undoes whatever a pulled drive left. Every write is read back and opened again before
  it counts; a failed check puts the previous file back.
- At start (`chrome/browser/thoron_portable`): before os_crypt starts, a copy with a key file is opened
  with a lock this PC remembers, else Thoron's own Windows dialog asks for the passphrase or the recovery
  key, before any profile or tab exists; Quit stops the browser. A damaged, changed or too weak key file is
  said so and the browser quits; it never carries on with another key. A copy marked as locked in Local
  State whose key file is missing starts only when the person chooses to start without its passwords and
  sign-ins. While locked, the DPAPI key provider gives the unlocked key and App-Bound encryption is not
  used.
- Settings: `chrome://thoron-portable` locks, changes the passphrase, makes a new recovery key,
  remembers or forgets this PC, and removes the lock.
- Decided here, as the threat model proposed (questions 5 to 7, the owner may change them): Windows
  first, with no keyring entry on Linux yet; only passwords and cookies are locked, and the page says so; the
  "new key" action (E6) comes later. The review by someone other than the author stays open; Linux came
  after (7.8.2).

#### 7.8.2 As built on Linux (ROADMAP P4.9, 2026-11-21; the owner's decision of 2026-11-21)

- A new key, and the values encrypted again. Chromium on Linux keeps no key per copy (its values are
  `v10`, under a fixed key anyone can use, or `v11`, under a key from the desktop's keyring), so the lock gives
  the copy a new random 32-byte key, kept in the same key file (7.8.1). The first start after the lock
  encrypts every saved password, password note and cookie again with it (`components/thoron_portable_key/
  reencrypt_linux.h`): for each database a copy beside it, checked by SHA-256; one transaction in which each
  value is decrypted with the old key, sealed with AES-256-GCM in the Encryptor's own format (tag `t10`, a
  12-byte nonce), opened again, and read back from its row before the transaction is kept; on any problem the
  database is put back from its copy in one step. The copies and SQLite's journal are overwritten with zeros
  before they are deleted, and SQLite in Chromium overwrites what it frees. A value the old keys cannot read
  (a locked keyring) is left, and the next start tries again.
- In the browser a key provider of Thoron's own gives os_crypt the key under the tag `t10` with the
  highest precedence and is used for every new value; Chromium's own providers stay for reading.
- At start the copy's launcher (`thoron`, `thoron-release portable-linux`) first starts the browser
  without a question: a PC remembered in the desktop's keyring opens the copy. When the browser says it needs
  the passphrase (exit 83), the launcher asks (zenity, kdialog or the terminal) and hands what was typed to
  the browser on its input, never on its command line; 81 means asked again, 82 a key file that cannot be
  used (the reason shown). The browser checks it in `chrome/browser/thoron_portable/unlock_linux.cc` before
  os_crypt and any profile.
- Remember this PC keeps a random key as an item of its own in the desktop's keyring (Secret Service:
  GNOME's keyring, KWallet, KeePassXC), with the profile key sealed with it in the key file; no prompt is ever
  shown, and with no keyring nothing is kept.
- Removing the lock takes the same path back at the next start, after the passphrase once more: every
  value under Chromium's fixed key (`v10`, which every Linux build reads; not a keyring's, whose secret found
  first need not be the one the browser reads on that PC), each read back, and only then the key file goes.
- After a separate read of the code (2026-11-22):
  - the removal is asked for in Local State together with a proof only the opened key makes for that very key
    file (an HMAC over the key file's own MAC, `key_file.h`, RemovalProof), so an edited Local State cannot
    remove a lock;
  - Web Data's own values (cards, IBANs, stored CVCs, sign-in tokens, Autofill AI values) are turned too, both
    ways;
  - a value read with an old key must be what its column holds (a cookie starts with its host's SHA-256, the
    rest is text), or it stays as it is: `v11` has no tag, and another PC's keyring key decrypts about one value
    in 256 to garbage;
  - the work is looked for at every start of a locked copy, and a database with nothing to turn is not touched;
  - after a removal the copy's key stays in Local State only to read what other stores still hold under it
    (Chromium encrypts sync, bookmarks, sessions and more with the same key), through Thoron's provider with
    `UseForEncryption` false; since 2026-12-17 a later lock makes a new key, seals that one with it in the
    pre-lock file and moves its values at the first start (threat model E6, residual 9);
  - a lock's values with no key file, while Local State says unlocked, stop the start like a missing key file,
    and a start without the key file sets those databases aside (`<name>.thoron-without-key`), never deletes
    them;
  - a locked copy's crash reports go to the user's runtime folder, not the drive (on Windows a locked copy
    writes none: its browser starts no crash handler while the key file is there); "Forget this PC" deletes the
    keyring's item; a damaged key file beside a good one a write left does not cost the good one.
- **Changed 2026-12-25 (an internal review of the lock, then a review of these fixes; Thoron 0.1.13; threat
  model E15 to E17).** The engine's changes of 7.8.1 hold here too. Beside them:
  - the launcher's question runs in a process of its own, which writes what was typed to the browser's input
    and ends; the launcher's shell, which lives as long as the browser, never holds it. The browser starts
    only once the question was answered;
  - a removal no longer deletes the key file first. The removing start writes Local State itself (the
    copy's key for reading, no longer marked as locked), flushes the folder and reads the file back, and
    only then the key file goes; the request and its proof stay in Local State until it is gone, so the next
    start finishes a removal that was cut short. When Local State cannot be written or the key file cannot
    go, Local State is put back without the key and marked as locked, and the start says so. A key left
    readable beside a lock is cleared at the next start that removes nothing;
  - the key a removed lock leaves in Local State says that the lock was removed only when it opens every
    value the copy holds under `t10`; text in its place does not skip the launcher's question about a
    missing key file;
  - exit 84: the passphrase is right, but its key opens none of the saved values (a lost pre-lock file).
    The launcher asks: quit, with every file as it was, or start without them
    (`--thoron-portable-start-without-key`, the passphrase asked once more, a whole copy of each database
    kept aside). When the key opens some values and not others, those are taken out without a question, a
    whole copy of the database set aside first, and stderr says so;
  - a start that fails for a link, or because a database cannot be set aside, ends with 82 and its reason
    reaches the launcher's window;
  - a locked copy started while its browser is still closing: the launcher runs the program, and when the
    closing browser still holds the profile (exit 21) it waits up to 20 seconds for it to let go, and asks
    for the passphrase once it has. A browser that has not let go by then still ends the start with 21 and
    no question;
  - the launcher keeps crash reports off the drive also while only a `.new` or `.old` key file is there (a
    change of the passphrase cut short), and leaves such a copy to the browser, which finishes or undoes the
    change.

## 8. Release process and full changelog **[owner]**

- Draft first: releases are always created as GitHub **drafts**. A human reviews and publishes
  them; publishing is never automatic.
- Release notes are generated by `thoron-release changelog`, and a human then edits the
  "Highlights". They include:
  1. Highlights (human-written).
  2. Chromium version change, with a link to the Chrome Releases post and the list of security fixes
     (CVE, severity).
  3. Our changes, grouped by category: security, performance, fixes, UI, build.
  4. Upstream commits merged, **credited by author**.
  5. Patches added, removed and refreshed.
  6. Fixed issues and known issues.
  7. Artifacts with sizes and SHA-256 checksums, plus how to verify signatures.
  8. Credits.
- `CHANGELOG.md` follows the "Keep a Changelog" format and accumulates every release.
- Commit prefixes (`sec:`, `perf:`, `fix:`, `ui:`, `build:`, `docs:`) let the generator group
  changes reliably.

## 9. Credits, licensing and copyright **[owner: always credit, never infringe]**

- Keep every existing notice: every existing copyright header and license file stays.
  - `LICENSE.md` (BSD-3-Clause, Alex313031) stays as-is.
  - New files we create carry our own header.
  - Patches taken from other projects keep their original headers, with attribution in the patch
    description.
- `CREDITS.md` credits:
  - The Chromium Authors.
  - Alex313031 (Thorium creator).
  - gz83 / Ho Cheung (current upstream maintainer).
  - midzer.
  - All upstream contributors, generated from git history.
  - Projects whose patches Thorium uses: Bromite, ungoogled-chromium, Debian, Iridium,
    Vanadium/GrapheneOS, and saiarcot895's chromium-ubuntu-build.
  - myfreeer (pak tool).
  - Raymond Hill and the uBlock Origin contributors.
- `NOTICE` lists each bundled component with its license. `chrome://credits` must remain complete.
- GPL-licensed patches [call]: comply, don't strip. Some inherited desktop patches come from GPLv3
  sources (for example Bromite, as listed in `docs/PATCHES.md`). We keep those features and meet the
  GPLv3 obligations for the Windows binaries:
  - Every release links the exact source: our tag, the Chromium tag, and the patch series.
  - The GPLv3 text ships in the license bundle.
  - `NOTICE`, `LICENSE` notes and the README state which components are GPLv3.
  - Not bundling proprietary Widevine (below) keeps this clean.
  - The builder produces a license inventory of every patch source, and flags any patch whose license
    is unknown or incompatible. Such a patch is rewritten or dropped **before release**.
  - Code whose author publishes no licence counts as not licensed: it needs the author's written
    permission or a clean rewrite before release. GPL-2.0-only code is incompatible with the GPLv3
    patches and is never taken. The 2026-11-08 research is in `docs/legal/PATCH_ORIGINS.md`.
- Disclaimer in the README, installer and About page: "Thoron is an independent browser by
  KuchiSofts, based on Thorium by Alex313031 and Chromium by The Chromium Authors. It is not affiliated
  with or endorsed by the Thorium project or Google."
- Branding:
  - Thoron gets its **own logo and icons**. Thorium's logo artwork is not reused as Thoron's brand.
  - Icon redesign [owner, approved 2026-11-07]: a new icon that fits the name Thoron.
    - Theme: radiant gas or energy "born from" an element.
    - Original artwork authored as vector SVG source, so copyright is clearly ours.
    - Every size and format Chromium needs:
      - Windows: a multi-size `.ico` (16-256 px), plus taskbar, Start tiles and installer images.
      - Linux: `.desktop` PNG icons at 16-512 px, plus scalable SVG.
      - In the browser: product logo resources, the About page, and the new-tab logo.
    - Readability: works at 16 px; light and dark variants; meets contrast requirements.
    - Licensed in `NOTICE` under our terms.
  - Thorium's name appears only as credit and origin.
  - Thorium logo files that remain in the source tree for history keep their attribution.
- Widevine [call, follows the owner's copyright rule]: Widevine is Google's proprietary DRM
  module, which Netflix and similar services need.
  - We **do not redistribute** it inside our packages.
  - It is fetched from Google at runtime by Chromium's component updater, as Chromium normally
    does.
  - The builder must verify that DRM streaming sites still work, and document any limits.
- uBlock Origin (GPLv3, see §10):
  - It is shipped as a separate bundled extension, never compiled into the browser's own code.
    This keeps the browser's license intact.
  - Its license and a source link ship with it.
  - If we ever modify it, we give it a different name, credit uBlock Origin, publish our changes
    under GPLv3, and offer good fixes back to its author.
- Media codecs: proprietary codecs (H.264/HEVC/AAC) carry patent, not copyright, questions. We
  follow common Chromium-fork practice and state it in the NOTICE.

## 10. Built-in ad blocking

- Phase 1 [call]: for new profiles, bundle the **genuine** uBlock Origin CRX, as upstream M156
  already does.
  - The file comes from gorhill's GitHub release, pinned by SHA-256. Its extension ID is
    `fkgkibajhfbepljeaefdnfnegdcjomkh`, derived from gorhill's own signing key.
  - The builder confirms how that CRX keeps itself updated.
- Migration for existing profiles: existing profiles have the Chrome Web Store copy
  (`cjpalhdlnbpafiamejdnhcphjbkeiagm`), which Google no longer updates.
  - We offer a guided switch to the updatable copy that **keeps their uBlock settings and custom
    filters**, using uBlock's own backup and restore.
  - It is never forced.
- Phase 2 (decided 2026-11-09, changed 2026-11-11): first a native engine for network blocking plus
  uBlock Origin for cosmetic filtering; since 2026-11-11 the native blocker is to do all of it and replace
  uBlock Origin; see `docs/design/2026-11-09-native-adblock-design.md`. The original question was: keep Manifest V2 alive, or a native
  ad-blocking engine in the browser that reads the same filter lists (as Brave does with
  `adblock-rust`, MPL-2.0).
  - That choice is made once Manifest V2 viability in Chromium 158+ is measured.
- Priority rule [owner: "always think on security first"]: security releases (G2) always beat
  ad blocking (G6). Porting Manifest V2 is never on the critical path of a security release.
- If the bundled Manifest V2 uBlock Origin stops working on a new Chromium:
  - The release ships anyway.
  - New profiles get uBlock Origin Lite (MV3) as a stopgap.
  - Existing profiles keep their current blocker for as long as it runs, and the release notes
    say so.
- Measure early: Manifest V2 viability is measured in **P1** on Chromium 158, not in P5.

### 10.1 Verdict on Chromium 158 (P1.8, 2026-11-08)

**Needs work, but Manifest V2 itself is viable.** Measured with `tools/build/mv2_check.py` (now
`thoron-browser-checks mv2-check`; offline,
fresh profiles, sandbox on, a control run without the extension) on Chromium 158.0.8127.30 with
only upstream's `allow_manifest_v2_extensions.patch` applied (it applies cleanly), against the
reproduced Thorium M156 build:

| Test | Thorium M156 | Chromium 158 + MV2 patch |
|---|---|---|
| Minimal MV2 extension: persistent background page, blocking `webRequest` | blocks every request | blocks every request |
| uBlock Origin 1.75.4 (gorhill CRX, signature verified), network filtering | works (blocks, swaps in its stand-in script) | **does nothing** |
| `chrome.storage.managed.get` from an extension with a managed schema | answers | **never answers** |

- Root cause found: at start-up uBlock Origin first reads its admin settings from managed
  storage. On the 158 test build that call never answers, so uBlock waits forever without an error:
  its filter engine is never built (no storage written) and nothing is blocked. Every other start-up
  call it makes (`storage.local`, IndexedDB, `tabs.query`) answers normally.
- Open question: the 158 test build is a development configuration (component build, not
  official), while the M156 build is a release build. Whether the managed-storage hang also happens
  in a 158 release build, or only for extensions loaded from the command line, is checked first in
  **P2.1**, where the release configuration is built anyway. The fix is either that answer or a
  small patch in the managed-storage path; tracked as ROADMAP **P2.18**.
- Cosmetic filtering could not be observed in headless runs on either version (no element
  hiding, even with highly generic EasyList rules); it needs a test with a normally installed
  extension in a visible window (**P2.18**).
- The inherited default apps install the Web Store copy of uBlock Origin into every new profile;
  Thoron replaces that with the bundled copy (**P2.16**).

## 11. Security program

- Before every upstream merge: run the audit tools, committed under `tools/audit/`:
  - added binaries;
  - new network endpoints;
  - suspicious patterns;
  - changes to security features.
- `SECURITY.md` explains how to report vulnerabilities privately (GitHub private advisories).
- Hardening backlog from the audit: remove `'unsafe-inline'` from the authors WebUI page (`chrome://authors`),
  and review every flag that weakens security so that it stays opt-in.
- Privacy guard: the local pre-push privacy guard remains in place. The repository never contains
  profile data, keys or personal paths.
- Identity: commits and tags use a GitHub **noreply** email, never a personal email.
- Code signing [owner: start unsigned, sign later]:
  - Integrity until then: Ed25519 signatures on the update manifest and on `SHA256SUMS`.
    The updater refuses anything unsigned.
  - What users see: Windows SmartScreen shows a warning on first install, as it does for upstream
    today. The README explains this and how to verify a download.
  - Later: Authenticode signing slots into the release script once a certificate exists. It is
    used on every `.exe` and `.dll` we build, but not on Google's Widevine.

## 12. Performance and resource health

- Benchmarks for every release, compared against the previous release and against Chrome of the
  same major version:
  - Speedometer 3, JetStream 2 and MotionMark;
  - startup time with 1 and with 4 profiles;
  - idle and 20-tab memory;
  - CPU at idle.
- A regression blocks the release until it is explained.
- Windows issues to investigate first:
  - #1313 (M156 CPU spike and "Unknown Hard Error");
  - #1230 (crash in SQLite);
  - #1278 (AVX-512 crash with suspended tabs);
  - #1288 (STATUS_ACCESS_VIOLATION);
  - #1271 (HEVC/AV1 regression);
  - #137, #684, #1199 (passwords not saved);
  - #1005 (random logouts);
  - #803 (slow start with multiple profiles).

## 13. Roadmap phases

| Phase | Outcome |
|---|---|
| P0 Foundation | README, ROADMAP, CREDITS, NOTICE, SECURITY, CHANGELOG, audit tools, this design |
| P1 Build environment | Reproduce upstream M156 AVX2 from source on the owner's PC (Windows) and in WSL2 Ubuntu (Linux); BUILDINFO; smoke tests; measure Manifest V2 / uBlock viability on Chromium 158; license inventory of patches |
| P2 First release | Rebase to Chromium 158; our patches; signed manifest and checksums; Windows x64 installer and portable, Linux x64 `.deb` (signed APT repo) and portable; full changelog |
| P2b ARM64 | Windows ARM64 and Linux ARM64 builds (cross-compiled), emulated smoke tests, published as "beta" until tested on real devices |
| P3 Updater v1 + Import | Full-package updates, signed manifest, staging and swap, snapshots, rollback, About page; installed and portable. Import from Thorium and other Chromium-family browsers, including tabs and tab groups |
| P4 Updater v2 | Zucchini deltas, resumable downloads, automatic variant selection, freeze protection, updater self-update, Firefox import (tabs and groups included), portable passphrase encryption |
| P5 Quality | uBlock migration, performance work, Windows bug fixes, ad-blocking Phase 2 decision |
| Ongoing | Security releases on the G2 schedule |

## 14. Left to the builder

**Decided: version numbers (ROADMAP P2.14).** A Thoron version is Chromium's four numbers with the
last one widened: `PATCH = Chromium patch x 100 + rebuild` (rebuild 0-99). Thoron `158.0.8127.3000`
is the first build of Chromium `158.0.8127.30`, `158.0.8127.3001` its first rebuild, and a newer
Chromium (`158.0.8127.4500`) always sorts above every rebuild of an older one. Every part stays within
the Windows version resource limit of 65535, so the installer and the updater compare versions the
usual way, and Chromium's own uses of the version (user agent, extension minimum versions) are
unaffected. Using Chromium's always-zero MINOR field for rebuilds was rejected: `158.1.8127.30`
would sort above the newer `158.0.8127.45`. The About page shows the Chromium version as well,
computed back from the Thoron version (P2.5). `thoron-release version` writes the version into
`chrome/VERSION` before a release build (`set` converts Chromium's own file, `thoron --rebuild` moves a
converted one on to a later rebuild with the next Thoron version, and never back) and refuses a release
that is not higher than the previous one; the release script (P2.12) runs both.

- Exact file formats (manifest schema, delta container) and their versioning.
- UI wording, and the About page and installer screens.
- Test strategy (unit tests for the updater, an end-to-end update test between two real builds, a
  rollback test, a portable-move test).
- Tooling language for the release scripts (Python was the default, to match upstream; decided 2026-12-02:
  Rust, ROADMAP R).
- Whether the in-use swap reuses the installed `setup.exe` logic or is implemented in the updater.

## 15. Author's calls (for owner review)

1. A custom static-manifest updater built in the Chromium tree, rather than Chrome's Omaha updater.
2. Variants: AVX2 plus an SSE4 fallback, with AVX-512 deferred.
3. Widevine is not bundled; Google's component updater fetches it at runtime.
4. Branch layout `main` + `ks/M<major>`; our patches named `other/ks-*.patch`.
5. Security-release targets of 7 and 14 days.
6. Keep 3 deltas per release; keep the N-1 app folder and the last 2 profile snapshots.
7. Releases are always drafts until a human publishes them.
8. Ubuntu LTS 24.04 and 26.04 only. Linux builds run in WSL2 on the same PC. ARM64 is cross-compiled
   and stays "beta" until tested on real hardware.
9. Linux: system `.deb` installs are updated only by our signed APT repo. Per-user and portable
   installs use the delta updater.
10. Licensing: comply with the GPL for GPL-sourced patches rather than strip the features.
11. Security releases beat ad blocking. Fallback: uBlock Origin Lite for new profiles.
12. Decided on 2026-12-20. An installed copy goes back to the version it ran before by downloading that release's installer
    again, checked against the hash a verified manifest gave when it was installed; Chromium's own
    downgrade handling is turned off, so no start moves, deletes or replaces a profile because of a
    version; the profile is restored only with the person's choice (section 7.6a, written 2026-12-19,
    decided on 2026-12-20).

## 16. Owner decisions log (2026-11-07)

| Question | Decision |
|---|---|
| Audience | Public users: existing Thorium users, new users, and the owner |
| Platforms | Windows 11 + Ubuntu; x64 (AMD, Intel) + ARM64 |
| Identity | Own identity; import from existing browsers; never install over upstream |
| Name | **Thoron** |
| Import | From the browser the user selects, **including open tabs and tab groups** |
| Code signing | Start unsigned (Ed25519-signed updates and checksums); add Authenticode later |
| Portable secrets | Passphrase-encrypted, with optional "remember this PC" and a recovery key |
| Priorities | Security first; never lose user data; always credit and never infringe copyright |
| Docs | Every change updates README, ROADMAP, CHANGELOG and every affected `.md` |
| Roadmap | `ROADMAP.md` must be highly detailed |
| Work order (2026-11-08) | Windows first, then Linux: the owner deferred the Linux build tasks and resumed them the same day; both M156 builds are reproduced. Ubuntu stays a target platform |
| Patch licences (2026-11-08) | All 152 M156 patches researched: 6 GPL-3.0 (Cromite, Bromite), the rest BSD, MIT or public domain; 8 use code from authors with no published licence and need permission or a rewrite before the first release (L.1) |
| Rename order (2026-11-08) | The Thoron identity is done first on M156, before the Chromium 158 rebase, by a re-appliable tool; the owner's Thorium profile moves to Thoron by verified copy (§7.7) and Thorium stays as an untouched backup |
| Linux identity (2026-11-09) | Own program, package, desktop file and profile folder (`~/.config/thoron`); the keyring entry stays `Chromium Safe Storage` so imported passwords stay readable; upstream's developer test shell and prebuilt `pak` tool are left out of the Linux package (owner's choice) |
| Native ad blocking (2026-11-09) | Hybrid: `adblock-rust` (MPL-2.0) in the browser for network blocking, uBlock Origin kept for cosmetic filtering and its own rules; on by default once measured better (`docs/design/2026-11-09-native-adblock-design.md`) |
| Native ad blocking (2026-11-11) | Changed after the first measurements: the blocker built into the browser replaces uBlock Origin instead of working next to it, and must keep updating both its lists and its scripts; installed copies of uBlock Origin and their settings are never touched (`docs/design/2026-11-09-native-adblock-design.md`, section 12) |
| Native ad blocking, three open calls (2026-11-11) | Left by the owner to the engineering judgment (whatever is faster, better and smarter). Decided: new profiles get no built-in uBlock Origin once native blocking is the default, existing profiles untouched; the bar for the default is "not worse than uBlock Origin on any measured axis" (met) plus correctness checks, not a fixed 10 %; scriptlets update with each build until signed updates exist (`docs/design/2026-11-09-native-adblock-design.md`, section 11) |
| Google API keys (2026-11-09, decided 2026-12-12) | Upstream's patch compiled Google API keys and OAuth credentials into the browser; the owner decided that Thoron ships without them, so the patch is left out from Thoron 0.1.4 on: Google sign-in, sync, translation and Google's Safe Browsing are off, Thoron adblock's phishing list protects (ROADMAP **L.8**, S.14) |
| Build options without a licence (2026-12-12) | The 36 lines of `thorium-build-config-and-simd.patch` from an author who publishes no licence are taken out instead of waiting for permission (owner's decision; at most a few per cent of Speedometer, `docs/perf/2026-11-26-l1-variant.md`; ROADMAP **L.1**) |
| Repository layout (2026-11-09) | The old upstream M138 tree that `main` still carried (about 1,500 files the builds never used) is removed; `main` keeps only Thoron's own work, plus upstream's M138 `PATCHES.md` and README under `docs/upstream/`. The upstream Sponsor button (`FUNDING.yml`) is removed; Alex313031 stays credited in README and CREDITS |
| Repository binaries (2026-11-07) | No prebuilt or proprietary binaries in the repository (ROADMAP **L.6**); they stay in the inherited history: a purge would change every commit and release tag while upstream's public repository still has the files (owner's decision 2026-12-28, **L.7**) |
| Safe Browsing (2026-11-16) | Both layers, never a dead switch: Thoron adblock gets a phishing list by default and is the protection every build has; Google's Safe Browsing stays as standard protection only, in a build with a key Thoron owns (ROADMAP **L.8**); a build without such a key starts with Safe Browsing off, because on without a key blocks nothing and saves programs without a question (measured); client-side phishing detection is dropped with the optimization guide's models (`docs/security/SAFE_BROWSING.md`, ROADMAP **S.14**) |
| Google contacts of a fresh profile (2026-11-16) | A profile nobody signed in to Google with asks Google nothing on its own account: no optimization guide, no sign-in check, no time request, no connection ahead of a search, no AI model list; what belongs to a Google sign-in (the New Tab page's bar and doodle, suggestions fetched ahead, "AI Mode", Thoron M-Notifier's look at Gmail) works only while somebody is signed in to Google in the profile, so a signed-in person loses nothing (`docs/security/NETWORK_REDUCTION.md`, ROADMAP **S.15**) |
| Chromium's Gemini plumbing (2026-11-16) | Off behind its own main switch (`Glic`): the component extension is not loaded and Settings shows no Google AI page; the switch brings all of it back for whoever wants it (ROADMAP **S.16**) |
| Extensions other programs register (2026-11-16) | Kept as Chromium has it: an extension another program registers for Google Chrome is fetched and stays disabled until the person approves it. Reading a registration of Thoron's own instead would remove such extensions from everybody who approved one (ROADMAP **P2.16**) |

No open questions remain. Anything further found during planning is either a builder decision (§14)
or comes back to the owner as a single batch.
