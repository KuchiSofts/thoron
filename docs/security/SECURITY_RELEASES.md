# Security releases (ROADMAP S.9)

The runbook for getting a security fix to Thoron's users quickly, written so that one maintainer can
follow it from the first notice to the draft release. The targets are those of the
[release policy](../../ROADMAP.md#release-policy) (G2):

- 7 days from a Chrome release that fixes a bug exploited in the wild to the Thoron release;
- 14 days from a new Chrome major version.

Status: written 2026-11-16; first drill 2026-11-17 (section 8). There is no public release yet. The
release keys exist since 2026-11-22 (ROADMAP **P2.11**, `docs/release/KEYS.md`) and are unlocked only to sign. What a
fix must not break is in the [threat model](THREAT_MODEL.md).

## 1. What to watch

| Source | What it tells | How often |
|---|---|---|
| Chrome Releases, the "Stable Channel Update for Desktop" posts (https://chromereleases.googleblog.com/) | The new version, the security fixes with CVE and severity, and whether an exploit exists in the wild | Daily |
| Chromium's release tags (`git ls-remote --tags https://chromium.googlesource.com/chromium/src "refs/tags/<major>.*"`) | The exact version to build | When a post appears |
| Upstream Thorium (https://github.com/Alex313031/thorium, https://github.com/gz83/thorium) | A refreshed patch series for a new Chromium | Weekly, and at every Chrome major version |
| Thoron's private vulnerability reports (the repository's Security tab) | Problems in Thoron's own code; [`SECURITY.md`](../../SECURITY.md) promises an answer within 72 hours | Daily |
| A catalogue of vulnerabilities known to be exploited, such as the one CISA keeps | A second signal that a CVE is exploited in the wild | During triage |
| Advisories for what Thoron adds: the Rust crates of Thoron adblock (pinned in `Cargo.lock`, vendored by `thoron-build rust-crates`) and the pinned uBlock Origin package its scriptlets come from (https://github.com/gorhill/uBlock) | A fix Thoron has to pick up itself | Weekly |

Automated watch: `.github/workflows/chrome-watch.yml` runs daily (and on manual dispatch) with no
secrets. It fetches Chrome's public Stable Desktop version feed
(`https://versionhistory.googleapis.com/v1/chrome/platforms/win64/channels/stable/versions`) and the
Chrome Releases feed over HTTPS only
(`https://chromereleases.googleblog.com/feeds/posts/default?alt=rss&redirect=false`; without
`redirect=false` the feed answers with a redirect to plain HTTP, which `curl --proto =https` refuses), runs
`thoron-audit chrome-watch` against `source/UPSTREAM.json` to classify updates (Class A when an exploit
in the wild is noted, Class B for a new major version, Class C/D for a same-major point release) and
extract listed CVEs, and opens a single deduplicated `"Security release: Chromium <new version>"` issue
when Chrome Stable moves ahead of the pinned version. The post of the new version is found also when it
names the version only in Chrome's short form (`160.0.8195.44/.45`); when that post lists no CVE (an Early
Stable post never does), the issue says to look for them. The run fails when the feed could not be fetched
or holds no post with a date the watch can read. It also reads the feed for a "Stable Channel Update for Desktop"
post of an older major than the pinned one that lists CVEs and was posted after the pinned build's date
(ROADMAP **P2.39**): while the pin is an early stable build of a new major, such an update can fix bugs the
pinned build does not have yet, though Chrome Stable's newest version is not ahead of the pin (issue #217).
The feed does not give the date a build was cut, so the pinned build's date is taken as 14 days before the
oldest post that names the pinned version: 159.0.8154.107 was posted on 2026-12-15, the day before
160.0.8195.45's first post. For each such update it opens one
`"Security check: Chrome <older version> fixes against Chromium <pinned version>"` issue that lists the
post's fixes (severity, CVE, bug number and component, without the reporters' credits; at most 100 rows) and
asks for the check of section 2; one run opens at most 5, the newest posts first, and the rest come with the
next run. Both kinds of issue are deduplicated by title among the issues with the `updates` label, which
only the repository's own writers can set, so an issue someone else opens with the same title does not
hold one back. When no post in the feed names the
pinned version (a tag Chrome never posted, or a post older than the feed's 25 entries), or its date cannot
be read, every such update in the feed is listed, since the feed cannot tell whether it came before the
pinned build. You can also run `thoron-audit chrome-watch` locally offline on saved feed files.

## 2. Triage

Decide on the day the notice arrives, and write the decision down.

| Class | What it is | Target | Path |
|---|---|---|---|
| A | A Chrome stable update that fixes a bug exploited in the wild, in code Thoron ships | Released within 7 days of the Chrome post (G2) | Fast track, section 3 |
| B | A new Chrome major version | Released within 14 days (G2) | The method of [`M158_REBASE.md`](../build/M158_REBASE.md), then section 3 from step 6 |
| C | A Chrome stable update with Critical or High fixes, none known to be exploited | Proposed: the next release, 14 days at most | Section 3, with nothing deferred |
| D | A Chrome stable update with Medium or Low fixes only | The next regular release | The normal release |
| E | A vulnerability in Thoron's own code: updater, import, Thoron adblock, Thoron M-Notifier, packaging, Thoron's patches | An answer within 72 hours, a fix within 90 days at the latest (`SECURITY.md`). Proposed: the speed of class A when a web page or the network can trigger it | A private advisory until the release is out; section 3 |
| F | A vulnerability in something Thoron takes from others: an inherited patch, a vendored crate, the pinned uBlock Origin package | By severity, as A, C or D | Coordinate with its authors (`SECURITY.md`, "What goes where"), then section 3 |

Questions that decide the class:

1. Is the fixed code in Thoron's build? A fix only for Android, iOS, ChromeOS or macOS, or for a
   part the release configuration leaves out ([`RELEASE_ARGS.md`](../build/RELEASE_ARGS.md)), does not
   apply. In doubt, it applies.
2. Does the post say an exploit exists in the wild? Then it is class A, whatever the severity.
3. Will the patch series still apply? Step 4 answers this in minutes, before any time is planned.

Record: one issue per security release ("Security release: Chromium `<new version>`") with the class,
the CVEs, the date of the Chrome post (day 0) and the decision. Class E and F stay inside the private
advisory until the release is published.

The check of a Stable update of an older major (issue #217): the pinned build can be of a newer major
than Chrome Stable's update and still lack some of its fixes, when they reached the newer major's branch
after the pinned build. The watch opens a "Security check" issue for such an update (section 1). For each
fix of the post, search the pinned version's history for the bug number the post gives:
`git log --oneline --grep=<bug> <pinned version>`, in a Chromium checkout that has the pinned tag with
enough of its history (a shallow checkout sees only its last commits; Chromium's commits name their bugs on
a `Bug:` line). A fix found there is in the pinned build. A fix not found is searched on the branch after
it: fetch the branch (`git fetch origin refs/branch-heads/<branch>`, the branch being the third number of
the version) and search `<pinned version>..FETCH_HEAD` the same way; the first release tag that contains
the commit (`git tag --contains <commit>`, with the branch's tags fetched) is the version that holds the
fix. A fix only for a platform or a part Thoron does not ship does not apply (question 1). Write the result
in the issue: all in the pinned build closes it; a fix it lacks makes a security release of the class
above, with the date of the older major's post as day 0. Issue #217 is the example: four High fixes reached
Chromium's 160 branch only after 160.0.8195.45, and 160.0.8195.80 holds them; in its history,
`git log --oneline --grep=576203568 160.0.8195.80` finds `e79c9ed7995e`, the fix of CVE-2026-155244.

## 3. Fast track

Day 0 is the date of the Chrome post. Proposed budget: source and build done by day 3, checks by day
4, the draft with the owner by day 5, two days left for review and trouble. On the reference machine a
build takes about 2.5 hours per variant ([`BUILD_BUDGET.md`](../build/BUILD_BUDGET.md)), so the time
goes to patches that no longer apply, not to compiling.

A fast-track release carries the Chromium update and nothing that has not been verified. When `main`
holds unreleased work that has not passed every check of section 4, build from the last release plus
the update (proposed).

Commands are run from the repository root in the build window of
[`docs/build/WINDOWS.md`](../build/WINDOWS.md); `<...>` are placeholders.

**Start**

1. Note day 0, the new Chromium version and the list of fixes. Write `security.json` and, when a fix
   is exploited in the wild, `highlights.md` (section 5). Chrome lists the CVEs in the post of a full
   stable release; a beta or early-stable post lists none. An update taken before the full stable post
   (as the drill of 2026-11-17 did) goes without `security.json`, and the notes say that Chrome names
   the fixes when the version reaches stable.
2. Open the tracking issue. Check the machine:
   `thoron-build pipeline preflight --root <build root> --need-gb 250`.

**Source**

3. Fetch Chromium at the new tag into a fresh checkout folder (`WINDOWS.md`, section 5, with the new
   tag in `.gclient`; about 10 minutes and 27 GB on the reference machine). `chrome\VERSION` must read
   the new version.
4. See how Thoron's series fits, without changing the checkout:

   ```powershell
   thoron-build rebase-report --tree <build tree> --src <chromium src> `
       --chromium <new version> --out <scratch>\fit.md
   ```

   The build tree is the work tree `source/` was exported from, or the output of
   `thoron-build source-tree materialize`. Exit status 1 means a patch is rejected or missing.
5. Refresh what does not apply, in the work tree. A refreshed patch keeps its `Origin:`, `Author:`
   and `License:` lines:

   ```powershell
   cargo run -q -p thoron-legal -- patch-headers lint --tree <build tree> --research tools\legal\patch_origins.tsv
   ```

   Proposed: a patch that cannot be refreshed in time, and that neither security nor people's data
   depends on, is left out of this release and named under "Known issues".
6. Take nothing else from upstream in a fast track. If an upstream change must come in, audit it first
   and have a person review every finding (ROADMAP **S.1**):

   ```powershell
   thoron-audit audit-diff <upstream clone> <old commit> <new commit> --section all --strict
   ```
7. Apply to the new checkout, as in `WINDOWS.md`, sections 6 and 7:

   ```powershell
   thoron-build pipeline apply --tree <build tree> --src <chromium src> --profile avx2 --log <log file>
   thoron-identity --src <chromium src>
   thoron-build rust-crates --src <chromium src>
   ```

   `apply` must end with `0 rejects`. It applies with Git's `core.autocrlf` off whatever the PC says
   (Git for Windows turns it on, and then `git apply` writes CRLF ends and can damage a binary file a
   patch adds). Anything applied by hand gets `git -c core.autocrlf=false apply`. The checkout itself must
   have LF ends too: set `core.autocrlf false` in `src` and its nested repositories before the first sync, or
   the patches of `third_party/ffmpeg` do not apply (as on 160, `docs/build/M160_REBASE.md`). To start over, reset
   the main checkout **and** the nested repositories the series patches (`third_party/ffmpeg`, `v8`,
   `third_party/search_engines_data/resources`, `third_party/zstd/src`); a reset of `src` alone leaves
   their half-applied state behind. When a patch no longer fits, `thoron-build rebase-merge` moves the
   series: each patch on temporary indexes, three-way merged against the older Chromium where it does not
   apply; a conflict is resolved by hand and the run goes on (as in `docs/build/M159_REBASE.md`). The setup
   (`thoron-build setup`, upstream's `setup.py` written again in Rust) stops at the first patch that does not
   apply, before its last two steps: upstream's string step (the product's name and upstream's translations in
   the string files) and the copies of the processor profile. After patches fixed by hand, run them with
   `thoron-build setup-resume --chromium-src <src> --thorium-root <tree> --avx2`, then Thoron's identity step (`thoron-identity`), which refuses a tree
   where upstream's string step has not run. A change made later in the built tree goes into its patch with
   `thoron-build patch-edit`: `snapshot` before the change, `push --patch <its series path>` after.
8. Set the versions. A new Chromium starts at rebuild 0; a Thoron-only fix on the same Chromium is the
   next rebuild. The build number and Thoron's own version rise once for each release, right after the
   release before is published, and everything finished until the next release ships under that version
   (the owner's rule of 2026-12-17). So the tree is usually raised already; the version must be higher than
   the newest release tag, and `next` prints the lowest one allowed (fetch the tags first). `thoron` raises
   both numbers in one step. `--to` is the version right after the newest release tag of `--repo` (the next
   PATCH, or the next MINOR with PATCH 0) and no other; `--rebuild` is the build's rebuild number, the next
   one on the same Chromium, or the one the tree has after `set` on a new Chromium. It refuses a tree whose
   Thoron version is no release tag yet (it was raised already and is not released), a version that does not
   follow the newest release, and a rebuild number that does not rise on the same Chromium. A tree without a
   Thoron version (a new Chromium, after `set`) takes the same version and keeps its rebuild number.
   `rebuild` raises nothing on its own any more, and says so.

   ```powershell
   thoron-release version next --repo .
   thoron-release version set --src <chromium src> --rebuild 0
   thoron-release version thoron --src <chromium src> --to <next 0.MINOR.PATCH> --rebuild <n> --repo .   # once, after a release
   ```

   The tools never lower a version. A raise that was withdrawn has one way back: `chrome/VERSION` is edited
   by hand (`PATCH`, `THORON_REBUILD` and `THORON_VERSION` together), and the tree is then released as it is.
   After the version changes, and before any evidence is taken, delete `thoron_launcher.exe` and
   `thoron_update.exe` from the out dir and build `thoron_launcher` and `thoron_update_cli`: nothing builds
   them with the browser, they hold no version (a build that finds nothing changed leaves the old file), and
   `prepare` refuses a launcher or an updater that is older than `chrome/VERSION`, and every report that is
   older than either. In an out
   dir that was used for the release before, delete the `<build version>.manifest` files of other versions
   and `chrome.7z` before the build ([`WINDOWS.md`](../build/WINDOWS.md), section 8).

9. Put the source the release is built from into `main` (ROADMAP **P2.25**), with the `Security` line
   in `CHANGELOG.md` (section 5) in the same change:

   ```powershell
   thoron-build source-tree export --tree <work tree> --base <upstream commit> --out source `
       --chromium <new version> --repository <upstream repository>
   thoron-build source-tree verify --upstream <upstream clone> --source source
   ```

   `<upstream commit>` is the `commit` that `source/UPSTREAM.json` names, unless the release moves to a newer
   one. `export` writes whatever it is given into that file, so the work tree and the upstream clone have to
   hold that commit first: fetch it into each by its id, as the build guide does.

   The checks of `.github/workflows/checks.yml` must pass on that change.

   When the new upstream commit changes `setup.py`, `export`, `verify` and `materialize` stop and name its
   blob. Thoron runs `thoron-build setup`, written from one `setup.py` (its blob is `UPSTREAM_SETUP_BLOB` in
   `crates/build-tools/src/setup.rs`). Port the change: `git diff <old blob> <new blob>` in the upstream
   clone shows it. Make the same change in `setup.rs` with its tests, record the new blob, and have it
   reviewed like any change of the build tools. When a fix cannot wait for that, keep upstream's new
   `setup.py` in the work tree (take theirs in the rebase, so `source/REMOVED.txt` no longer lists it) and
   add Thoron's step to it (the merge of `config/thoron_xtb_additions.tsv`, as `apply_grd_rebase` in
   `setup.rs` does it). `thoron-build pipeline apply` then runs that script itself, as it ran every
   `setup.py` before. Remove it again once `setup.rs` has caught up.

**Build**

10. Compose and check the release configuration, then build Windows x64 AVX2 first (`WINDOWS.md`,
    section 8). The other variants follow in the order of `BUILD_BUDGET.md`.

    ```powershell
    thoron-build release-args compose --platform win --upstream <upstream args file> `
        --source "<upstream> <commit> <args file>" --out <out dir>\args.gn
    thoron-build release-args check --platform win --args <out dir>\args.gn
    gn gen <out dir>
    autoninja -j 12 -C <out dir> chrome mini_installer thoron_launcher thoron_update_cli
    ```

11. Write each variant's build record with `thoron-build pipeline buildinfo` ([Windows guide, section 9](../build/WINDOWS.md#9-check-the-build)).
    Use that variant's `args.gn` and the trusted tree that built it. The command runs the tree's compilers
    with `--version`. On Windows, compare `visual_studio`, `msvc` and `windows_sdk` in the record with
    the include and library paths in the out folder's `environment.x64` or `environment.arm64`.
    It names the source of the build: the source tag (`v<Thoron version>`), the commit under it and the
    Chromium tag. Build from a tree with nothing uncommitted, or step 13 refuses the record.

**Check**

12. Run every check of section 4.1.

**Release**

13. Package, write the notes and sign, in one command. `prepare` stops on a release configuration, a
    version or installer contents that fail, and never overwrites a release folder. It also stops when
    Thoron's version is not higher than the newest release tag, when the build record does not
    name its source (step 11) or the build tree has no whole text of the GPL, when the build's browser
    folder cannot become the portable package, when `CREDITS.md` or `NOTICE` are not current, when
    `CHANGELOG.md` is not in its short form or lists no change for the release, and when the wiki pages
    fail the linter or do not name the version. It asks for a soak of this build of at least 1 hour
    (`--soak`; no option leaves it out; run it as `thoron-qa-browser soak --duration 1h --interval 2m --baseline <previous release's Chrome-bin\thoron.exe, same variant>`, since
    a run is judged on 20 settled samples and the default of one each 5 minutes gives an hour too few, and
    running beside the previous release's package of the same variant (its `Chrome-bin\thoron.exe`) judges the
    new build on the difference beyond the noise of both while never passing a solo leak unless the baseline
    fails solo too, ROADMAP Q.17; `prepare --soak` checks `Baseline build` and `baseline_binary_sha256` against
    the newest earlier follow-up record's `build` and `binaries[<variant>]`, still accepts a solo report when no
    previous release exists or the newest one was not made for the variant (a new variant, or one that comes
    back after a release without it: give a solo report then, as a paired one cannot be held against that
    record), and keeps the 8 hour follow-up soak as a solo run without `--baseline`), and it stops while the release before, or any release below this
    one that has a record in `docs/perf/follow-up/`, still owes one of its long measurements (section 4.3).
    It also refuses evidence that did not run the build's own browser binary, a launcher or an updater that
    is older than the version, a `ThoronSetup.exe` of another version, and an installer or a browser folder
    with files of another version (the notes below).
    `--security` and `--highlights` put the fixes and the
    hand-written opening into `NOTES.md` (section 5), and `--perf-report` links the before-and-after
    speed report from `docs/perf/` (ROADMAP Q.9).
    `--manifest-key` makes the signed update manifest ([`MANIFEST.md`](../update/MANIFEST.md), section
    10); `--critical` goes with class A and E.

    ```powershell
    thoron-release release prepare --src <chromium src> --out <out dir> --platform win `
        --variant win-x64-avx2 --previous <last build version> --buildinfo <out dir>\BUILDINFO.json `
        --dist <release folder> --repo . --since <last release tag> --chromium-old <old version> `
        --security security.json --highlights highlights.md --minisign-key <key file> `
        --perf-report docs/perf/<before-to-after>.md `
        --soak <thoron-qa-browser soak's report, 1 h or more> `
        --sandbox-evidence <thoron-qa-browser sandbox-check's evidence file> `
        --tools <the source's target\release, built with cargo build --release --locked> `
        --manifest-key <key file> --manifest-public-key <public key> --gh-repo KuchiSofts/thoron `
        --previous-manifest <the last update.json> --critical
    ```

    - Several variants (AVX2 and SSE4, later ARM64): `prepare` each into a folder of its own, from
      the same commit and with the same options, with `ThoronSetup` and `--tools` carried once per
      processor (`win-x64-sse4` carries `ThoronSetup.exe`, `win-x64-avx2` uses `--without-setup`, and
      `win-arm64-armv8` carries `ThoronSetup-arm64.exe`, ROADMAP P2.29; `--tools` goes to one variant
      of each processor), then make the release from them:
      `thoron-release release combine --from <avx2 folder> --from <sse4 folder> --dist <release folder>
      --manifest-key <key file> --manifest-public-key <public key> --minisign-key <key file>
      [--repo <repository>]`. It refuses folders whose `SHA256SUMS.minisig` does not hold with
      `docs/release/keys/minisign.pub` of `--repo` (the current folder unless given), folders of
      different builds or commits, of the same variant, with notes or manifests that differ
      beyond their files, with an update manifest that names another variant than the folder's own,
      or with a file that is not what their `SHA256SUMS` lists; it makes one
      `SHA256SUMS`, one set of notes listing every file, and one update manifest naming every variant,
      signed, and `publish` then takes that folder. A folder made with `--delta-from` ends its notes
      with the sizes of its own packages and deltas ("Update sizes"). They are the folder's own, as its
      list of files is: `combine` holds them against the folder's files, compares the rest of the notes
      between the folders, and gives each variant's sizes under its name in the release's notes. A Linux
      variant is one more folder (`--from <linux folder>`), and the one manifest then names the Windows
      and the Linux variants (the next notes).
    - A Linux release is prepared on the Linux build, with `--platform linux --variant linux-x64-avx2`
      (or `linux-x64-sse4`, `linux-arm64-armv8`), and takes `--manifest-key` as a Windows release does
      (ROADMAP P3.23). Give it the same `--previous-manifest`: a manifest that names only Windows variants
      is a good one, and its `min_updater_version`, one value for every platform, is kept. The folder
      holds the `.deb`, the portable `.tar.xz` and `thoron-<build version>-<variant>-update.zip`. The
      manifest names the update `.zip` as the variant's `portable` package, which a portable copy and a
      per-user install take, and the `.deb` as `installed`, which APT updates. A copy installs the package
      of its own variant, so before anything is packaged `prepare` refuses a variant the Linux portable
      tool makes no package for, a variant other than the one the build record names, and a build record
      that names no variant. It asks a Linux build for the soak, the AppArmor check's evidence and the
      network report, and before anything is packaged it reads the `.deb` for what it asks of a Windows
      build's folder: its list of files (`package-audit`), English strings that name Thoron, no file of
      the package and no updater that holds the updater's test key, every program and library built for
      the variant's processor (`elf-check`), and an updater built after the version was raised. A package
      that holds a path twice is refused: dpkg installs the last one, and the checks read the first.
      Nothing of the build PC may be in the package: its files, the files of its control archive, and the
      names and link targets of its members are read for the PC's paths, a file installed packed (`*.gz`)
      also unpacked, and one that cannot be unpacked is refused. A member that is not owned by root, by
      name and by number (user 0, group 0), is refused, because a package made outside `fakeroot` is
      owned by the user who built it; so is a member with a pax record of its owner, which hides what
      its header holds. A date of the package's changelog in another time zone than UTC is
      refused as well: it tells where the package was built (build with `TZ=UTC`). So is a changelog in
      which no date with its offset can be read, or an entry of it whose closing line gives none. The
      portable `.tar.xz` and the update `.zip` are made
      from that `.deb`, the updater and texts the tool writes, so they are not searched a second time. An
      out folder with no `.deb`, or with several, is refused. No deltas are made for Linux.
    - The soak of a Linux build: when no previous release exists or the newest one was not made for
      the variant, the report is a solo one (above), and the solo run given to `prepare` is at least
      6 hours long (8 hours also settles the full soak, section 4.3). It runs on the program itself,
      `ThoronPortable/Application/<version>/thoron` of the unpacked portable package, not on the
      launcher beside `Application`, which is not the build's program, so `prepare` refuses its
      report:
      `thoron-qa-browser soak --browser <that program> --work <scratch folder> --duration 6h --interval 5m`.
      The settled memory of the Linux build's renderers climbs by about 14 MB and falls back, about
      every 1.75 hours, and the soak judges the trend over the second half of a run, so a short run is
      judged on where in such a round it ends. On the packages of 0.1.14 the two runs of 1 hour read
      +9.87 MB per hour (AVX2) and +10.74 (SSE4), one under the limit of 10 and one over it; a run of
      AVX2 that ended early after 3.67 hours read +8.95, and the run of 6 hours (SSE4) +0.74 (AVX2's
      run of that length is still to be made). The length is set before the run, and the report
      given to `prepare` is the one of that length, also when a shorter run of the build passed. A
      run that stopped early for a reason outside the browser is made again at the full length, and
      the reason is noted. A run that failed in any other way, at its full length or before it, is
      looked into first: it is not repeated, at this or another length, until the cause is known.
      Every run of a build is kept and named, with its result, where the release's work is
      recorded. The paired run of a later Linux release has not been made yet, and its length is
      open (ROADMAP P3.23).
    - A Linux copy that updates itself: before a Linux release is published,
      `thoron-qa-linux linux-browser-update-check` is run on the release's own packages of each variant
      with `--manifest-key`, once plain and once with `--per-user`, and each run must end with
      `LINUX BROWSER UPDATE CHECK: PASSED`. A release build trusts only the release key, so its copy
      refuses a manifest the check signs with the test key. What the key signs for a run, a manifest of
      the check's own and its signature, is removed from the run's folder when the run is over: for a
      build's own update it says that the version after this build's is this build's package, and a
      copy of the release would take that from the channel's address for the 30 days it is good. A run
      that is stopped from outside leaves them in `<work>/<machine>` (in `www`, and in `www-after` for
      `--crashed-starts`): run the check again, which starts by removing that folder, or delete the
      folder. The check's manifest names the package
      under the variant the package tells itself (its file `variant`), so the AVX2 and the SSE4
      package are each checked as themselves. Both runs are given `--deb <this release's .deb>` and
      `--evidence <file>`, a file of its own for each run (a run first removes the evidence of an
      earlier run of that name, and refuses any other file): the copy in the machine is this release's
      package, the offer is the same package under the version after it, and the program that runs
      after the relaunch must be the package's own, by its SHA-256. This is the one run in which this
      build is the copy that looks for a release and downloads it (in the update from the release
      before, that release's copy does), and no later update can repair a release that cannot. So
      `prepare` asks every Linux release for both files, with `--own-update-check` (the plain run) and
      `--own-per-user-update-check` (the run with `--per-user`): a variant's first release too, with or
      without a manifest key, whatever the records say. It holds each as it holds the evidence of the
      update from the release before (next point), but the build the copy came from, its program and
      its portable package must be this build's own, so the evidence of one kind never passes for the
      other.
      The check has not been run on an ARM64 package: it starts the browser with its sandbox, which the
      emulation of the ARM64 smoke test cannot give. `prepare` asks every variant, so a Linux ARM64
      release waits until the check runs on an ARM64 machine (ROADMAP P3.23, P2b.5).
      The evidence names the `thoron_update` of the package too (`updater_sha256`): it is a build
      target of its own, and the `.deb` does not hold it. The package of the check has the updater
      `portable-linux build --updater` was given, and the one `prepare` makes has the updater of its
      `--updater`, by default the out folder's. The two differ when `thoron_update` is built again in
      between or when the two commands are given different files, while the `.deb` and the browser's
      program stay the same. `prepare` then refuses every evidence file of that package: make the
      package again and run the checks again after any build of `thoron_update`. With `--previous` or
      `--evidence` the check refuses a package made without `--updater`. Two things are still not
      held. The launcher and the per-user installer of a package are texts of the `thoron-release`
      that made it, so make the check's package with the tool `prepare` is run with. And the
      `thoron_update` of the release before is in no record (its browser's program is).
      The programs given as `--linux-tools` are the check's other half, inside the machine: build
      them from the commit of the `thoron-qa-linux` that runs the check. The check copies them in and
      does not compare them with itself.
      From the second release of a variant on, both runs are made once more with `--previous <the last
      release's portable .tar.xz>`, `--deb <the last release's .deb>` and an `--evidence` file of
      their own: the copy in the machine is the last release's, the offer is the update `.zip` of this
      release's package itself, and the program that runs after the relaunch must be this package's
      own. `prepare` asks for those two files as well (next point). All the runs come before
      `prepare`, on the portable `.tar.xz` made from the release's `.deb` with `thoron-release
      portable-linux build`.
    - The update from the release before, on Linux: a variant's first Linux release has nothing to
      update from. For a release after it `prepare` takes the evidence of the plain run with
      `--update-check` and that of the run with `--per-user` with `--per-user-update-check`, and refuses
      the release when one is missing. Which release was before is read from the repository, not from an
      option: it is the newest record of an earlier version in `--repo`
      (`docs/perf/follow-up/<version>.json`) that names the variant, so a release in between that had no
      Linux is passed over. The record of the version that is prepared does not count, so the other
      platform's `prepare` and a `prepare` that is repeated go by the same record. Each file must be
      what the check writes for a run that passed and nothing else, every line once and in its order:
      the copy its option is for, the variant and this build, the record's build, its program
      (`binaries`) and that build's portable package, this build's program (ROADMAP **Q.16**), the
      updater `prepare` packages, and last `LINUX BROWSER UPDATE CHECK: PASSED`. Evidence that is
      given with these two options for a variant no record names is refused too: they are of an update
      from a release before, so a record is missing. A
      record that names no programs (made before Q.16) shows nothing, so the release is refused. A record
      of an earlier version that cannot be read is refused whatever the files say, and so is a records
      folder that cannot be listed. The records are those of the checkout `prepare` runs in: run it on
      current `main`, with the tags fetched. The manifest of a Windows folder, an older manifest or
      `--first-manifest` does not get a release past the record. A `--previous-manifest` of a later
      release than the newest record of an earlier version is refused, whatever variants it names: the
      records of the checkout are behind, so update it and fetch the tags. One of an earlier release is
      refused too: it is the halt of the newest release, which `--halted` shows, or it is not the
      channel's current manifest. So is one of another build than its release's record, and one that
      names the variant when no record up to its release names it, or the newest that does is of an
      earlier one: put the missing record back. `--installed-update-check` is refused on Linux, and
      `--per-user-update-check`, `--own-update-check` and `--own-per-user-update-check` on Windows.
      After a halt two releases have copies out and the gate asks
      for the update from each; it may still ask for what cannot be had: see "Halting a bad release"
      below. A release that leaves out a variant an earlier release had is `publish`'s to refuse (step 14).
    - The record of what the release owes (`docs/perf/follow-up/<Thoron version>.json`, section 4.3) is
      one file for every variant, and only `prepare` writes it. Each `prepare` adds its variant to the
      record its `--repo` holds and keeps what is there, whichever platform comes first. With one
      checkout for Windows and one for Linux, copy the record the first `prepare` wrote into the other
      checkout before `prepare` runs there, and commit the record that names every variant. Nothing
      joins two records, and `publish` refuses a folder whose variant its `--repo`'s record does not
      name, and a folder that lacks a variant the record names: a release goes out with every variant it
      was prepared for, or it would owe the measurements of a build nobody has. For a release without one
      of them, delete the record by hand in every checkout while the release is not published, prepare
      the other variants again, and give `publish` `--without <variant>` when an earlier release was made
      for it (step 14).
    - Leave `--highlights` out when there is nothing to say by hand, `--perf-report` out when the report
      is not made yet (the release then owes it, section 4.3), and `--critical` out for class C
      and D. A `security.json` that is not a list of fixes stops `prepare` before anything is packaged.
    - The `--perf-report` of a release is made in `docs/perf/` with
      `thoron-qa-browser update-perf run` (or `update-perf report` from saved Q.1 JSON files), and the
      report and its SVG charts are committed. Given to `prepare`, it is linked at the release's tag in
      `NOTES.md` with its summary bullets (ROADMAP Q.9); made after the release, it is given to
      `thoron-release follow-up record --perf-report`. Both refuse a file outside `docs/perf/`, and a
      report whose title does not name the release: `update-perf` begins a report with
      `# <after label> against <before label>`, so run it with `--after-label "Thoron <version>"`.
    - `--bench` (the result of `thoron-qa bench --series 3` for this build) may be left out: the release
      then owes the benchmark. One that is given must be of this build: `thoron-qa bench` reads the build
      number from the browser it measured and writes it into the result (`version`), and a result of
      another build is refused. A result that names no build (a benchmark made on Linux, whose browser holds
      no file version) is this build's only by its binary (the next note). It is compared with `docs/perf/baseline.json` as
      before, and a regression that `docs/perf/EXPLAINED.md` does not explain stops `prepare`. A Linux
      build's is compared with `docs/perf/baseline-linux.json`, a result measured on Linux: the two systems
      start a process and count its memory in different ways, so a result of one says nothing of the other.
      Its regression is explained under the measure's Linux name (`- 0.1.14 linux_startup_ms: ...`), so a
      line written for Windows does not cover it. Until the first Linux build's benchmark is kept under that
      name, a Linux benchmark is refused with the words that say how the baseline is made. A baseline of
      either system that lacks a measure of the gate, or holds one in single runs, is refused: a measure it
      does not hold is never compared, and the spread of single runs hides a regression as noise. A `--soak`
      report of 8 hours or more settles the full soak at once.
    - Evidence is held against the binary it ran (ROADMAP **Q.16**). One build number serves a release, so a
      build that is made again after a fix keeps its number, and a report of the build before names it too.
      Each evidence tool writes `binary_sha256`, the SHA-256 of the browser binary it measured: a field of a
      JSON report (`thoron-qa bench`, `thoron-qa-linux netlog-hosts --json`) or a line
      `binary_sha256: <hex>` of a text one (`thoron-qa-browser soak` and `sandbox-check`,
      `thoron-qa-linux linux-apparmor-vm-check` and `linux-browser-update-check`,
      `thoron-qa-portable portable-update-check`,
      `thoron-qa-sandbox sandbox-browser-update-check`). The binary is `chrome.dll` of the version folder
      beside the started `thoron.exe` on Windows (an update check hashes the version it updated to, the one
      being released; the installed one reads it inside the Sandbox), and the started program itself on
      Linux (for the AppArmor check, the program the `.deb` installs). `prepare` computes the build's own:
      `chrome.dll` of the browser folder it packages (`Chrome-bin/<version>/chrome.dll`, the copy that is
      signed; never the out dir's, and a build without it ties no evidence) on Windows, and on Linux the program the built `.deb` installs (`opt/kuchisofts/thoron/thoron`: the
      installer ships a stripped copy, so the out dir's `chrome` is only the fall-back when no `.deb` is
      built). Every evidence file (`--sandbox-evidence`, `--network-report`, `--update-check`,
      `--installed-update-check`, `--per-user-update-check`, `--own-update-check`,
      `--own-per-user-update-check`, `--halted-update-check`,
      `--halted-per-user-update-check`, `--soak`, `--bench`) must name it;
      a report of another binary ("taken on another build") or of none (a tool older than Q.16) is refused
      by name. So the evidence is taken on the build as it ships, signed when it is signed: on Windows the tools start `<out>\Chrome-bin\thoron.exe`
      (or the installed `Application\thoron.exe`), never `<out>\thoron.exe`, whose `chrome.dll` is the
      unsigned copy; a report that ran it is refused with "ran the out dir's unsigned copy". A text report with
      more than one `binary_sha256:` line (the captured text of the browser or the machine above the tool's
      own) is refused too, since which binary it ran cannot be told. A copied or saved-again report of the
      build before does not pass. The variants of a release are different binaries, so a report of one variant
      does not pass the other's `prepare` either. The speed report (`--perf-report`) runs no binary and is
      not held against one. File times are no longer used for evidence.
    - `ThoronSetup.exe`, built beside the browser, holds the version: `prepare` reads the file version of
      its version resource, or (it has none as it is built) the version `//base/version_info` builds into it
      as text, and refuses it when that is not the build of `chrome/VERSION` (unless `--without-setup`). A build that finds nothing to do after the version is raised leaves the old one.
    - Files of another version stop `prepare`: a browser folder or an installer archive (`chrome.7z`) with
      a second version folder, with a version folder that is not the build's, or with a
      `<four numbers>.manifest` of another version. An out dir that is used for one release after the
      other keeps each build's `<build version>.manifest`, and the installer's file list takes every one
      of them. The message names the file; delete the `*.manifest` of other versions from the out dir,
      delete `chrome.7z` there, and build `mini_installer` again.
    - `prepare` writes `docs/perf/follow-up/<Thoron version>.json` into `--repo`: what the release owes once
      it is published (section 4.3). Prepare each variant with the same repository, so that the one file
      names them all, and commit it with the release's docs before step 14.
    - `--previous-manifest` is the `update.json` of the newest release. The very first manifest is made
      with `--first-manifest --min-updater-version <build version>` instead.
    - The release folder also gets the portable `.zip` (made from `<out dir>\Chrome-bin`, or the folder
      `--chrome-bin` names) and the licence bundle `thoron-<build version>-licenses.zip` with the GPL
      text; both are in `SHA256SUMS`, and the manifest names the portable package beside the installer.
    - `--tools` adds the tools a person runs beside Thoron (the import guide's programs, and on Windows
      the portable takeover and the program rename) as `thoron-<build version>-win-x64-tools.zip`
      (`.tar.xz` on Linux), in `SHA256SUMS`; `prepare` refuses a missing program, one for another
      processor and one that fails `--help`. With several variants, give it to one of each processor
      ([`docs/release/TOOLS.md`](../release/TOOLS.md)).
    - The notes' "Thoron changes" are the lines of `CHANGELOG.md`: the section of the version when there
      is one, else what waits under `[Unreleased]`.
    - `prepare` asks GitHub (read only, with `gh`) for upstream's contributors and compares them with
      the list in `CREDITS.md`; `--contributors <saved list>` gives it a saved list instead. When the
      list is out of date, run `cargo run -q -p thoron-credits`, commit, and run `prepare` again. It
      never rewrites `CREDITS.md` or `NOTICE` itself.
    - Key files stay outside the repository, the build tree and the release folder; `prepare` refuses
      one that is inside. Without `--manifest-key` it makes no manifest and says so, and step 14 then
      refuses the release.
    - Read `<release folder>\NOTES.md` before going on.

14. Create the draft. It refuses a release without a signed `SHA256SUMS`, with a file that
    `SHA256SUMS` does not list, with a build record whose source tag is not the draft's tag, without
    the licence bundle and its GPL text, or with an update manifest that is missing, unsigned, does not
    verify with the public key, names other files than the folder's, or does not offer each variant the
    folder holds a build record of its own packages. From Thoron 0.1.10 on it also
    refuses a release whose `docs/perf/follow-up/<Thoron version>.json` in `--repo` is missing or is not
    the record of the folder's build and variants. The draft's tag is put on the
    commit the build record names, so that commit must be on GitHub.

    It also refuses a folder without a variant an earlier release was made for (ROADMAP P3.23): copies
    of that variant would be offered nothing by this release, and nobody would have decided it. What the
    earlier releases were made for is read from the records `--repo` holds, of every version below this
    one and of a halted release too, since copies of it are out; a record that cannot be read, or a file
    of that folder that is named for no version, stops the release. When a variant is left out on
    purpose, say so with `--without <variant>`, once for each, and say it in the draft's notes: those
    copies read "Thoron `<version>` is available, but not yet for this type of computer". `--without`
    with a name no earlier release was made for, or one the folder holds, is refused, so a name written
    wrongly does not pass. Nothing remembers it: the release after is asked for the variant again, so a
    variant that is left out once is not dropped for good by an oversight. A variant Thoron is no longer
    made for at all is named on every release.

    Copies are offered what the signed manifest names, and these gates read the folder's build records,
    so `publish` holds the two against each other. Each variant the folder holds a build record of must
    have its packages in the manifest: every kind the folder holds a package of (installed, portable),
    at the address of that variant's own file. A manifest that leaves a variant or one of its packages
    out, gives a variant the package of another, or names a variant the folder holds no build record of
    is refused. `prepare` writes the manifest and the build record for one variant, and `combine` joins
    the manifests of its parts once each part's manifest names that part's variant and no other. A
    refusal here means the manifest in the folder is not the one those commands wrote for it: it was
    copied from one part, or changed by hand and signed again.

    These gates read the records of `--repo`, so `publish` also asks whether that checkout is behind the
    releases. Once everything it can read on the PC has passed, and before the draft is made, it asks
    GitHub which releases are published (`gh release list`, read only, drafts left out). A published
    release from Thoron 0.1.10 on, below the version that is published, with no record in `--repo` stops
    the draft. Bring `main` up to date first. Then prepare the folder again if it was prepared with that
    checkout: the gates of `prepare` read the same records (what the releases before still owe, and the
    release a paired soak is held against), and `publish` does not run them again. Then run `publish`
    again. The tags of the checkout are not used for this, since a checkout that is behind has the tags
    it had then. A list that cannot be read stops the draft too, with what `gh` said, and a folder that
    is refused for another reason is never taken to GitHub.

    One thing `publish` does not check yet (ROADMAP P3.23): that each delta the manifest names is listed
    under the variant and kind it was made for. The check of the manifest reads the full packages.
    `prepare` and `combine` list a variant's deltas under that variant, and a copy that is given a delta
    which does not fit its files takes the full package.

    ```powershell
    thoron-release release publish --dist <release folder> --version <Thoron version> `
        --gh-repo KuchiSofts/thoron --manifest-public-key <public key> [--repo <repository>] `
        [--without <variant>]
    ```

    `<Thoron version>` is the `0.MINOR.PATCH` of step 8, as `prepare` printed it: the draft's tag is
    `v<Thoron version>`, the tag in the manifest's download addresses.
15. The owner reads the draft and publishes it, with the command step 14 prints. Nothing else publishes a
    release. The command also opens the release's announcement in Discussions, in Announcements, with its notes;
    a draft published with the button on GitHub needs that box ticked by hand.
16. Afterwards: publish the wiki (`cargo run -q -p thoron-docs -- publish-wiki --repo KuchiSofts/thoron`; step 14
    prints the command and never runs it, and `--dry-run` shows what would change),
    publish the advisory (class E and F), close the issue, and fill in a row of section 8.
17. Run the long measurements the release owes and record each one (section 4.3). The next release is
    refused until they are recorded.

### Halting a bad release (ROADMAP P3.29)

A release goes out before its long measurements, so one may turn out bad after people have it. It is
stopped without a new build:

1. Download the channel's current `update.json` and `update.json.sig` (the bad release's) as
   `update-bad.json` and `update-bad.json.sig`, and the two files the last good release was published
   with as `update-good.json` and `update-good.json.sig`. Check both before anything is signed from them:
   `thoron-update-manifest verify update-bad.json --public-key <public key>`, and the same for
   `update-good.json`; a file that does not verify is not used.
2. Write the halt and sign it:

   ```powershell
   thoron-update-manifest halt update-bad.json --to update-good.json --out update-halt.json
   thoron-update-manifest sign update-halt.json --halt --previous update-bad.json --to update-good.json --key <private key file> --public-key <public key>
   ```

   `halt` refuses a release that is not earlier than the current one, another channel, and a date
   before the current manifest's. `sign --halt --to` refuses a halt that is not the good release as it
   was published. A plain `sign --previous` refuses the halt, so it cannot go out by mistake as a
   release.
3. Check it as copies will read it: `verify update-halt.json --public-key <public key> --installed <good
   version> --variant <variant> --kind installed` says `up_to_date`; with the bad version it says
   `downgrade` and hands out no package.
4. Replace `update.json` and `update.json.sig` in the newest release (the bad one) with
   `update-halt.json` and `update-halt.json.sig`, uploaded under the names `update.json` and
   `update.json.sig`. Mark that release's notes as halted, with the reason in plain words.
5. Copies that look from now on install nothing. Copies already on the bad release stay on it until the
   fix: they are never sent back, because nothing older is ever installed, and from Thoron 0.1.11 their
   About page says their version is newer than the release Thoron offers now and the fix or the next
   release comes through updates. Copies take a new
   release in turns over up to 48 hours (ROADMAP P3.29), so a halt within that time still reaches the
   copies that wait their turn, the daily task of an installed copy included. The fix is the next release,
   and it must be above the bad one (below). Keep `update-bad.json`: the fix is prepared with it.
6. Record the halt in section 8. Until the fix is out, renew the halt itself (`renew update-halt.json`,
   then `sign --previous update-halt.json`), never `update-bad.json`.

The fix is prepared with the halt as the manifest before it, and with the manifest the halt replaced, on
every platform (the halt as it is on the channel then, so a renewed one when it was renewed):

```powershell
thoron-release release prepare <the release's options> --manifest-key <private key file> --manifest-public-key <public key> --gh-repo KuchiSofts/thoron --previous-manifest update-halt.json --halted update-bad.json
```

A halt has the content of the good release, so by itself it reads as that release's own manifest, given by
mistake. `--halted` shows it to be a halt: `prepare` refuses a `--previous-manifest` that is not a halt of
`update-bad.json` (the same channel, a higher serial, a date not before it, an earlier release), and a fix
that is not above the halted release, whose copies read anything lower as a downgrade and never take it.
On Windows this is checked when `--halted` is given. On Linux the records show that a release was published
after the one the halt names, so `prepare` refuses the halt without `--halted`, and a `--halted` that is not
of the newest record of an earlier version and of that record's build.

A manifest signed by hand takes the same two options:
`thoron-update-manifest sign --previous update-halt.json --halted update-bad.json`. `sign` holds the two
manifests as `prepare` does: the fix above the halted release, and the manifest before it to be a halt of that
release. It reads no records and compares only the files it is given, so give it the halt the channel offers
now (the renewed one, if it was renewed) and the manifest of the newest release that was halted: an older
pair passes as well, and a fix signed against it can sit below a release that copies already took. A fix
prepared without `--manifest-key` is asked for the halted release's update only, as any release is for the
one before it: run the check from the last good release by hand as well.

The fix on Linux: two releases have copies out, and `prepare` asks for the update from each, for a portable
copy and for a per-user install (step 13 of section 3). The fix is also asked for its own two runs, as every
Linux release is (`--own-update-check`, `--own-per-user-update-check`).

- The copies that never took the halted release are on the last good one, which the channel offers again.
  Run `thoron-qa-linux linux-browser-update-check` with `--previous` and `--deb` naming the last good
  release's packages, plain and with `--per-user`, and give the two files with `--update-check` and
  `--per-user-update-check`. Which release that is comes from the records: the newest one, up to the release
  the halt names, that was made for the variant.
- The copies that took the halted release stay on it until the fix. Run the same check with `--previous` and
  `--deb` naming the halted release's packages, plain and with `--per-user`, and give the two files with
  `--halted-update-check` and `--halted-per-user-update-check`. A file is of the release whose build its
  line `From:` names. When a fix was halted too, each halted release that was made for the variant needs
  its two files, so both options are given once for each of them.
- A halted release that was not made for the variant asks for nothing. When the release the halt went back to
  had no copy of the variant, only the halted releases' files are asked for, and the other two are refused.
- When the halted release's own updater is what broke, the update from it cannot pass, so `prepare` refuses the
  Linux folder of the fix, and no option gets it past. How such a fix is released is open (ROADMAP P3.23).
- A fix that went out without the variant (`--without`) is no halt, so the release after it follows that fix's
  manifest and is asked for the update from the newest release that had the variant, the halted one. The
  copies still on the last good release are then checked by hand, with the same check, before it is published.

The fix holds every variant an earlier release was made for, the halted release among them: `publish` reads
them from the records (step 14 of section 3). A variant whose package cannot be made for the fix is named
with `--without`, and the release after is asked for it again.

Record all measurements of the halted release before shipping the fix (section 4.3, ROADMAP P3.55).
A signed halt leaves that requirement in place. If a measurement fails, record it as `failed` with a
note describing the fix and the release that will carry it. `prepare` refuses the fix while any item
is still `owed` or a failure lacks a note.

## 4. Checks

### 4.1 Never skipped

| Check | Tool | Passes when |
|---|---|---|
| Unit tests, docs and privacy linter, binary policy | `cargo test --workspace`, `cargo run -q -p thoron-docs -- check --private`, `thoron-audit binary-policy` | All three report no problem, locally and in the checks workflow |
| The release is built from what `main` holds | `thoron-build source-tree verify` | The tree hash matches the one on record |
| Every patch names its origin, author and licence | `thoron-legal patch-headers lint` | Nothing is reported |
| Anything taken from upstream is audited | `thoron-audit audit-diff --strict` | A person has reviewed every finding |
| Release configuration | `thoron-build release-args check` (also run by `thoron-release release prepare`) | No difference from Thoron's choices, no Google API keys in `args.gn` |
| Version | `thoron-release version check` (also run by `thoron-release release prepare`) | Higher than the last release |
| Sandbox (ROADMAP S.5) | `thoron-qa-browser sandbox-check --evidence <file>`, given to `thoron-release release prepare --sandbox-evidence` | Every renderer, the GPU process and each utility process that declares a sandbox run sandboxed as Windows itself reports it, `chrome://sandbox` and `chrome://gpu` agree, and the control run with `--no-sandbox` is caught; the evidence is of this build. It also shows full site isolation (with its control run with `--disable-site-isolation-trials` caught) and the V8 sandbox in every renderer (ROADMAP S.20), as the lines `SITE ISOLATION: PASSED` and `V8 SANDBOX: PASSED`; evidence without them is refused. It stays with the build's records and is not published |
| Network contacts (ROADMAP S.10) | `thoron-qa-linux netlog-hosts --seconds 240 --json <file>` on the build, given to `thoron-release release prepare --network-report` | Every host a fresh profile of this build contacts is named in `docs/security/NETWORK.md` (there `*.gvt1.com` stands for one label before that name, for Linux builds only); the report is of this build and measured as a person starts it. A new host means the page is brought up to date (what asks, why, how to switch it off) before the release |
| Sandbox on Linux (ROADMAP S.5) | `thoron-qa-linux linux-apparmor-vm-check --evidence <file>`, given to `thoron-release release prepare --sandbox-evidence` for a Linux release | On Ubuntu's own kernel with AppArmor (its cloud image in a VM): the `.deb`'s `chrome://sandbox` reads "You are adequately sandboxed", the portable copy without a profile refuses to run without its sandbox, and with the README's profile it is sandboxed; the evidence is of this build. It stays with the build's records |
| The product's name, no build for tests | `thoron-release release prepare`: for a Windows release on the browser folder, for a Linux release on every file the `.deb` installs and on the updater of the portable package | The English strings name Thoron and none of the About page's lines name Chromium; the browser does not trust the updater's test key |
| Thoron version | `thoron-release release prepare` (the lowest allowed: `thoron-release version next`) | Higher than the newest release tag, may skip numbers; at least `0.1.1` when there is none |
| Source and licences (ROADMAP **L.2**) | `thoron-release release prepare` and `publish` | The build record names the source tag, its commit and the Chromium tag; the licence bundle holds the GPL text |
| Credits (ROADMAP **L.3**) | `thoron-release release prepare` | The contributor list in `CREDITS.md` is the one made now; every origin and licence of the patch inventory is in `CREDITS.md` and `NOTICE` |
| Changelog and wiki (ROADMAP **D.10**, **D.9**) | `thoron-release release prepare` | `CHANGELOG.md` is in its short form and lists the release's changes; the wiki pages pass the linter and name the version |
| The build starts, the sandbox is in force, nothing crashes | `thoron-browser-checks smoke` | `SMOKE: PASSED` |
| Memory, the short soak (ROADMAP **Q.4**, **Q.17**) | `thoron-qa-browser soak --duration 1h --interval 2m --baseline <previous release's Chrome-bin\thoron.exe, same variant>` on the build for at least 1 hour, given to `thoron-release release prepare --soak` | `SOAK: PASSED`, of this build, at least 1 hour, without a setting under test (`--setting`), with `Baseline build` and `baseline_binary_sha256` matching the newest earlier follow-up record's `build` and `binaries[<variant>]` (a solo report is still accepted when no previous release exists); no option of `prepare` leaves it out. The full 8 hour soak follows the release as a solo run (section 4.3). A solo run of a Linux build is at least 6 hours long (step 13) |
| The release before owes nothing (section 4.3) | `thoron-release follow-up check --repo .` (also run by `thoron-release release prepare` for the newest release tag and for every record of a version below the one it prepares) | Its record in `docs/perf/follow-up/` has no owed item and no failed item without a note |
| The evidence is of this build, by its binary (ROADMAP **Q.16**) | `thoron-release release prepare` | Every evidence file names the SHA-256 of the build's own browser binary (`binary_sha256`); `ThoronSetup.exe` holds the version of `chrome/VERSION`; the launcher and the updater are newer than `chrome/VERSION` |
| No file of another version | `thoron-release release prepare`, for the browser folder and the installer's `chrome.7z` | One version folder, the build's, and no `<four numbers>.manifest` of another version |
| The last release's updater installs this one (THREAT_MODEL U14) | `thoron-qa-portable portable-update-check --previous <the last release's portable .zip> --report <file>`, given to `thoron-release release prepare --update-check` | `PORTABLE UPDATE CHECK: PASSED`, from the last release to this build; `prepare` refuses a Windows release after the first without it. |
| Linux: this release's portable copy and its per-user install update themselves (THREAT_MODEL U14, ROADMAP **P3.23**) | `thoron-qa-linux linux-browser-update-check --archive <this build's portable .tar.xz> --deb <this build's .deb> --manifest-key <key file> --evidence <file>`, plain and with `--per-user`, given to `thoron-release release prepare --platform linux` with `--own-update-check` and `--own-per-user-update-check` | `LINUX BROWSER UPDATE CHECK: PASSED` in both, from this build to the same package under the version after it, with this build's program before and after; `prepare` refuses every Linux release without them, a variant's first one too (step 13). It is the one run in which the new build is the copy that looks for a release and downloads it |
| Linux: the last release's portable copy and its per-user install update themselves to this one (THREAT_MODEL U14, ROADMAP **P3.23**) | `thoron-qa-linux linux-browser-update-check --previous <the last release's portable .tar.xz> --deb <the last release's .deb> --manifest-key <key file> --evidence <file>`, plain and with `--per-user`, given to `thoron-release release prepare --platform linux` with `--update-check` and `--per-user-update-check` | `LINUX BROWSER UPDATE CHECK: PASSED` in both, from the build and the program the newest record of an earlier version (`docs/perf/follow-up/`) names for the variant, to this build; `prepare` refuses a variant's second Linux release and every later one without them (step 13). A variant's first release has no release to update from and is asked for its own two runs only (the row above). The fix after a halt needs both runs from the release the halt went back to, and both from each halted release that had the variant (`--halted-update-check`, `--halted-per-user-update-check`; "Halting a bad release") |
| The last release, installed, updates itself to this one (THREAT_MODEL U14) | `thoron-qa-sandbox sandbox-browser-update-check --installer <the last release's installer> --newer <this build's installer> --manifest-key <key file> --report <file>`, in Windows Sandbox, given to `thoron-release release prepare --installed-update-check` | `SANDBOX BROWSER UPDATE CHECK: PASSED`: the About page installs this build, one relaunch runs it, the profile is 1:1; a last release with the staged take-up (from Thoron 0.1.11, ROADMAP P3.29) first waits its turn (the check gives it a share of 1: the About page says it installs by itself within 48 hours and nothing is downloaded), then Check again installs it; one without the take-up installs at once and the check says so in a NOTE (ROADMAP P3.38); `prepare` refuses a Windows release after the first without it. What the key signed for the run, the check's manifest and its signature, is removed from `--work` when the Sandbox is closed; a file that is still there fails the run and its report, and so does a Sandbox that is still open half a minute after the run (close it). A run that is stopped from outside leaves them (`in\www`; with `--halt` also `in\halt` and `out\www`): run the check again, which starts by removing that folder, or delete it |
| The first release on a new Chromium major version, for Windows: the snapshot and the way back of the profile (ROADMAP **P3.40**, **P3.52**) | In Windows Sandbox, from the last release's installer to this build's: `thoron-qa-sandbox sandbox-thoron-setup-check` with `--older runs`, `--older shutdown` and `--older starts`. Then with a build of the same tree made for tests, which crashes with `--thoron-test-crash` (no release has that switch): the same check with `--way-back --crashed-starts --answer put-back` and `--answer keep`, and `thoron-qa-sandbox sandbox-profile-question-check` for a portable copy | Every run ends with its `PASSED`: an older version that runs through the daily task's install, is ended by a shutdown or starts with the marker there does not cost the snapshot, and after three crashed starts the person's answer is carried out. A new major version changes profiles in ways the older one cannot read, so a lost snapshot is a profile without a way back. The reports stay with the build's records; `prepare` does not ask for them |
| Package contents | `thoron-release package-audit` (also run by `thoron-release release prepare`, for the Windows installer and portable package and for the list of files of a Linux `.deb`) | The Thoron program is there; no Widevine, no upstream-named file; no profile data in the portable package. `prepare` alone also refuses a Linux `.deb` that holds a path twice |
| Processor of every program (ROADMAP **P2b.1**) | `thoron-release pe-check` and `thoron-release elf-check` (also run by `thoron-release release prepare`: on the Windows browser folder, the launcher and the updater; on the Linux `.deb` and the updater) | Every program and library is built for the variant's processor; on Linux each names its loader |
| Nothing of the build PC in a shipped file (ROADMAP **P2.31**) | `thoron-release release prepare` | No path of the PC (the repository, the source and out folders, the home folder, the package cache, the user or computer name in a path) in the programs, the Windows browser folder, the tools, or the files of a Linux `.deb` and of its control archive, those installed packed (`*.gz`) read unpacked too; no such path in the names and link targets of the `.deb`'s members, every member owned by root by name and by number, with no pax record of its owner, and every date of its changelog in UTC |
| A real profile survives the update (ROADMAP **Q.7**) | `thoron-qa-portable profile-rehearsal` on a copy of a real profile | The last line says the new build kept everything |
| Signature | `thoron-release release prepare --minisign-key` (signs with the repository's own minisign code, no minisign program needed, and writes the signature only when it verifies with `docs/release/keys/minisign.pub`), then, as an independent check, `minisign -Vm SHA256SUMS -P <public key>` | The signature verifies; `publish` refuses a release without one |
| Update manifest | `thoron-release release prepare --manifest-key`, for a Windows and for a Linux release, then `thoron-update-manifest verify update.json --public-key <public key>` | The signature holds and the manifest names every variant of the release; `publish` refuses a release whose manifest is missing, unsigned, does not verify, names other files, or does not offer each variant the folder holds a build record of its own packages |
| A person publishes | The draft on GitHub | The owner has read the notes and the file list |

A check that fails stops the release. A fix exploited in the wild does not change that: an update that
damages a profile or ships without its sandbox is worse than a late one.

### 4.2 May wait until after a class A release

- The online benchmark suites (ROADMAP **Q.1**). The full soak, the benchmark and the speed report follow
  every release, whatever its class, and the tools keep count of them (section 4.3).
- The long verification of features the update did not touch. What it finds becomes a known issue or
  the next release.
- The SSE4, Linux and ARM64 variants: they follow the first variant as they pass the same checks.
  `publish` is told of each one an earlier release was made for with `--without <variant>` (step 14 of
  section 3), and asks for it again at the release after. A variant that was never released needs no word.
- Wiki pages other than the version.

Each thing left out is named in the tracking issue and done within 14 days.

### 4.3 Follows every release, and gates the next one

Since 2026-12-17 (the owner's decision) a release goes out before its long measurements, and what they find
is fixed in the next update. Before that the 8-hour soak and the benchmark of each variant came first and
held every release back. Nothing is left out, it is only moved, and the release tools keep the books.

| Item | Tool | Passes when |
|---|---|---|
| `soak`: the full soak, for each variant (ROADMAP **Q.4**) | `thoron-qa-browser soak` on the release's build, 8 hours | `SOAK: PASSED`, of the release's build, at least 8 hours, without a setting under test (`--setting`) |
| `bench`: the benchmark, for each variant (ROADMAP **Q.3**) | `thoron-qa bench --series 3` on the release's build | The result names the release's build (`version`) and was made without a setting under test (`--setting`, `--browser-arg`); no measure regressed against `docs/perf/baseline.json` (a Linux variant: against `docs/perf/baseline-linux.json`), or `docs/perf/EXPLAINED.md` explains it for the version (a Linux variant's measure by its Linux name, `linux_startup_ms`) |
| `perf-report`: the before-and-after speed report, once for the release (ROADMAP **Q.9**) | `thoron-qa-browser update-perf run --after-label "Thoron <version>"` (it takes no setting or extra switch, refuses a result file measured with a setting, and refuses to start while either browser would read a `thoron-flags.conf`) | A `.md` report in `docs/perf/` whose title names the release, committed with its charts |
| `page-load`: the page loads, once for the release, from 0.1.11 on (ROADMAP **Q.11**) | `thoron-qa-browser page-load run --archive <recording> --json` on the release's build, the release's own browser first | The run names the release's build, its first browser ran without a setting under test (`--setting`), it is replayed from the recording with every other host name unreachable (`"network": "blocked"`), requested at least as many loads per page as the kept run (`docs/perf/page-load-baseline.json`) and measured every page of it with enough usable cold LCP samples (see below); the kept run is of the newest release before whose page loads stand and was measured with the same network setting (a run without the `network` field counts as not blocked; if it differs, run the previous release again with the same tools); the median largest contentful paint of cold loads is not more than 5 % slower, or `docs/perf/EXPLAINED.md` explains `page_load_cold_lcp` for the version |

- `prepare` writes the release's record, `docs/perf/follow-up/<Thoron version>.json`, with one entry for each
  item: `owed`, `passed` (with a short summary of the evidence and the SHA-256 of the evidence file) or
  `failed` (with a note). Evidence that was already given to `prepare` (a soak of 8 hours, a benchmark, the
  report) is `passed` at once. `publish` refuses a release without the record. Nobody writes the record by
  hand. What the tools check of a record is its form: the keys they write and no other, each item of the
  release once, a `passed` item with one line of summary and a SHA-256 that no other item of the record
  has, a `failed` item with its note. A record that fails this is a problem, never a pass. The hash names
  the file that was checked; the file is not kept and the hash is not checked again, so the tools cannot
  tell a record that was typed by hand in the right form. The review of the commit that changes the record
  is what stands against that.
- A record is of one build. `prepare` starts the record of another build again only while it holds no
  result; one that has a passed or a failed item is refused, and when that build was never published the
  file is deleted by hand and `prepare` is run again. Results of the same build are kept, and `prepare`
  says so: when the build was made again under its number since they were taken, delete the file too.
- After the release each item is measured and given to `thoron-release follow-up record`. It checks the
  evidence as `prepare` did when it asked for it before a release (a soak of 7 hours, of another build or
  one that failed is refused), and it never makes a record or sets an item passed without evidence:

  ```powershell
  thoron-release follow-up check --repo .
  thoron-release follow-up record --repo . --version <Thoron version> --variant win-x64-avx2 --soak <report>
  thoron-release follow-up record --repo . --version <Thoron version> --variant win-x64-avx2 --bench <result>
  thoron-release follow-up record --repo . --version <Thoron version> --perf-report docs/perf/<report>.md
  thoron-release follow-up record --repo . --version <Thoron version> --page-load <result>
  ```

- Check the number of cold LCP samples on each page. A page can load without reporting a paint.
  If either run includes sample counts, each page measured in the kept run must have at least as many
  usable cold LCP samples in the new run. When only the new run has counts, the minimum is the number
  of loads requested in the kept run. Increase `--runs` if needed. Two older runs still compare by
  requested loads and measured pages. A failed repeat visit does not invalidate a cold paint.
- A page-load run that passes is put in the place of `docs/perf/page-load-baseline.json` by
  `follow-up record` itself: commit it with the record, the release after is compared with it. Nobody copies
  it by hand, and the tool refuses a kept run that is of this release itself, of a build that is no release
  before it, or of no build. A run that is refused, or an item set failed, leaves the kept run as it was, so
  the release after a failed one is still held to the last run that passed. The first kept run is the one of
  0.1.10, which did not owe the item: it is measured with the same tool and committed by hand.
- The kept run and the release's run must be measured with the same network setting: a replay blocks every
  other host name (`"network": "blocked"`), and a run made with older tools or with `--online` has no such
  block (a run without the field counts as not blocked). The follow-up runs the previous release again in the
  same session with the same tools, so both runs match; when they do not, the gate refuses the run and says to
  run the previous release again with the same tools.

- A measurement that fails is recorded as failed, with one line that says what is done about it, and the
  fix goes into the next update:
  `thoron-release follow-up record --repo . --version <Thoron version> --variant <variant> --failed soak --note "<the fix, and the release it ships in>"`.
- Commit the record after each change. `prepare` refuses the next release while the newest release tag, or
  any record of a version below the one it prepares, still owes an item, has a failed item without a note,
  cannot be read, or (for the tag) is missing, or while the folder of the records is there and cannot be
  listed. The records count whatever the tags say: a release that was
  published from its draft has its tag on GitHub, and in a clone only after the tags are fetched. Releases
  before 0.1.10 passed every gate before they were published and owe nothing.
- `prepare` writes the SHA-256 of the build's binary of each variant into the record (`binaries`), and
  `follow-up record` refuses a soak or a benchmark of that variant that names another binary or none
  (ROADMAP **Q.16**): a report of one variant does not pass for the other, and the tools refuse one file as
  the evidence of two items. The next Linux release's update check is held against the record too: it must
  have started from the build and the binary the record names (step 13), so a record is never left out or
  changed by hand once its release is published. A record names the binary of every variant it holds or of
  none, and one that
  leaves a variant out does not read. A record of this build whose variant already has results of another
  binary (the build was made again under its number), or results and no binary (a record made before Q.16),
  is refused by `prepare`. A record made before Q.16 holds no binaries: `follow-up record` then holds nothing
  against the binary and says so in a note, and `prepare` writes no binary into one that holds other variants.

## 5. How the release notes name the fixes

- `security.json` is given to `thoron-release release prepare --security` (and read the same way by
  `thoron-release changelog`): a list of
  `{"cve": "CVE-YYYY-NNNNN", "severity": "High", "title": "..."}`, one entry per fix, copied from the
  Chrome Releases post. The severity is Chrome's own word: `Critical`, `High`, `Medium` or `Low`. The
  tool sorts by severity, then by CVE, and refuses a file that is not such a list: no fix at all, a
  missing `cve`, `severity` or `title`, another severity, or a value of more than one line.
- The notes then read "Chromium `<old>` to `<new>`", a link to Chrome Releases, and under
  "Security fixes" one line per fix: `CVE-YYYY-NNNNN (High): <title as in the post>`.
- "Exploited in the wild" has no field in `security.json`. It is said in the first sentence of
  `highlights.md`, the hand-written opening given to `prepare --highlights`, with the CVE: "Security
  release. Chromium `<new>` fixes CVE-YYYY-NNNNN, which is being exploited in the wild." Proposed: an
  optional `"exploited": true` that the tool turns into a mark on the line.
- `CHANGELOG.md` gets one line under `### Security`: the Chromium version, the number of fixes
  and the CVE that made it urgent.
- Titles and numbers are never reworded, and nothing in the notes explains how a bug is
  exploited. Fixes the post lists without a CVE are counted, not described.
- Names of the people who found a bug are in the Chrome Releases post; the notes link to it and
  do not copy them.
- A vulnerability in Thoron's own code is named by its advisory ID, and by its CVE when it has
  one, with the severity of the advisory. The reporter is credited unless they prefer not to be
  (`SECURITY.md`). The advisory is published with the release; technical detail follows when people
  have had time to update.
- The versions: the Thoron version is the next `0.MINOR.PATCH`; the build version follows Chromium
  (`thoron-release version`).

## 6. When the target cannot be met

Say so in the tracking issue as soon as it is clear: which fix is outstanding, why, and the new date.
Proposed: when day 7 of a class A fix passes without a release, the notice is also pinned in the
repository's issues until the release is out. A missed target is recorded in section 8 with its cause,
and the cause becomes a roadmap task.

## 7. Checklist

```text
[ ] Day 0 noted; class decided and written in the tracking issue (or the private advisory)
[ ] security.json written from the Chrome Releases post
[ ] Chromium fetched at the new tag; chrome/VERSION reads the new version
[ ] rebase-report: no patch rejected or missing (or each one refreshed, headers kept)
[ ] Nothing else merged from upstream (or audit-diff --strict, every finding reviewed)
[ ] pipeline apply: 0 rejects; thoron-identity and rust-crates run
[ ] thoron-release version set: build version and Thoron version set
[ ] A reused out dir: no <build version>.manifest of another version, chrome.7z deleted before the build;
    thoron_launcher.exe and thoron_update.exe deleted, then built, after the version was raised
[ ] source/ exported and verified; CHANGELOG has its Security line; the checks workflow passed
[ ] release-args check passed; build finished; BUILDINFO written
[ ] smoke: SMOKE: PASSED
[ ] thoron-qa-portable profile-rehearsal on a copy of a real profile: everything kept
[ ] thoron-release follow-up check --repo .: the release before owes nothing
[ ] Every report given to prepare was taken after the build was last made (a build made again: run them again)
[ ] thoron-qa-browser soak on this build, 1 h or more (--duration 1h --interval 2m --baseline <previous release's Chrome-bin\thoron.exe, same variant>; solo still accepted when no previous release exists or the newest one was not made for the variant; a solo run of a Linux build: at least 6 h, --duration 6h --interval 5m, step 13): SOAK: PASSED, given to prepare --soak
[ ] thoron-qa bench (offline) compared with the last release, given to prepare --bench, or owed afterwards
[ ] thoron-qa-portable portable-update-check --previous <last release's portable .zip> --report: PASSED
[ ] Windows, the first release on a new Chromium major version: sandbox-thoron-setup-check --older runs, shutdown
    and starts from the last release to this build, and with a build made for tests --way-back --crashed-starts
    --answer put-back / keep and sandbox-profile-question-check: PASSED (section 4.1)
[ ] thoron-release release prepare with --security and --highlights: no problem; NOTES.md names the fixes, in-the-wild ones first
[ ] The release folder holds the installer, the portable .zip, BUILDINFO, the licence bundle and the tools archive
[ ] docs/perf/follow-up/<Thoron version>.json, written by prepare, names every variant and is committed
[ ] The keys unlocked from the backup for this release (thoron-key-ceremony unlock), locked after (lock)
[ ] SHA256SUMS signed and the signature verified
[ ] update.json signed (critical for class A and E) and verified with thoron-update-manifest verify
[ ] thoron-qa-linux netlog-hosts --json of this build given to prepare --network-report: every host in NETWORK.md
[ ] Windows, once Thoron has a certificate: the installer built with thoron_authenticode_command_file and
    prepare given --authenticode-command: every program signed and timestamped (docs/release/SIGNING.md)
[ ] Linux: thoron-qa linux-package-check PASSED; thoron-qa-linux linux-apparmor-vm-check --evidence PASSED, given to prepare --sandbox-evidence
[ ] Linux: thoron-release apt-repo build from the release's .deb files; its files ready for the release `apt` (docs/release/APT.md)
[ ] Linux: prepare --platform linux with --manifest-key and the same --previous-manifest; the folder holds the .deb,
    the portable .tar.xz and the update .zip; release combine with the Windows folders: update.json names every variant
[ ] Linux: thoron-qa-linux linux-browser-update-check PASSED on each variant's release packages with --manifest-key,
    this release's .deb and --evidence, plain and --per-user, given to prepare --own-update-check (plain) and
    --own-per-user-update-check (--per-user); from a variant's second release on both runs once more with
    --previous, the last release's .deb and --evidence, given to prepare --update-check (plain) and
    --per-user-update-check (--per-user)
[ ] The fix after a halt: prepare --previous-manifest <the halt> --halted <the manifest it replaced>; on Linux the two
    runs above from the last good release, and two more from each halted release, given to prepare
    --halted-update-check (plain) and --halted-per-user-update-check (--per-user)
[ ] Linux and Windows prepared in two checkouts: the follow-up record the first prepare wrote is copied into the
    other checkout before its prepare; the record that is committed names every variant
[ ] thoron-release release publish --version <Thoron version>: draft created
[ ] The owner has read and published the draft
[ ] Windows, once it is published (not a critical release, for which no copy waits its turn):
    thoron-qa-sandbox sandbox-browser-update-check --published --installer <the last release's installer>
    --newer <this release's installer> --work <scratch dir>, each beside its SHA256SUMS and update.json: PASSED
    (the daily task's update, then the way back from the About page; ROADMAP P3.26, P3.27)
[ ] Wiki published; advisory published (class E, F); issue closed
[ ] Deferred checks listed, with a date; section 8 filled in
[ ] The long measurements run and recorded (thoron-release follow-up record): the 8 h soak and the benchmark
    of each variant, the speed report; the record committed; thoron-release follow-up check owes nothing
```

## 8. Drills and real runs

S.9 is done when a drill meets the 7-day target. A drill takes a past Chrome stable update as if it
had just appeared, follows sections 2 to 4 to a draft that is deleted and never published, and records
the days.

| Date | Drill or real | Chromium from, to | Class | Day the draft was ready | Day published | What slowed it |
|---|---|---|---|---|---|---|
| 2026-12-17 to 25 | Real: Thoron 0.1.12 (#217) | 160.0.8195.45 to 160.0.8195.80 | C (no post named an exploit in the wild) | Day 8 (2026-12-25) | Day 8 (2026-12-25) | The builds were ready on day 4. The rest was measuring: the 1 hour soak of AVX2 failed, so the 8 hour soak had to decide (passed), and the long measurements 0.1.11 still owed gate this release. The soaks were started three times, after their browsers were closed and after the PC went down |
| 2026-12-15 to 20 | Real: Thoron 0.1.11 (#160) | 160.0.8195.19 to 160.0.8195.45 | C (no post named an exploit in the wild) | Day 5 (2026-12-20) | Day 5 (2026-12-20) | The SSE4 build was stopped once by low memory (the WSL file cache beside another job) and made again; the package audit refused the first AVX2 package, which held three test-only files (P2.33) |
| 2026-11-25 to 26 | Drill to the release folder: Thoron 0.1.1 from the update of 2026-11-25, with L.1 switched in a local clone | 159.0.8154.13 to 159.0.8154.34 | Taken as A for the clock | Day 1 (2026-11-26, 18:40): the whole signed release folder; the draft on GitHub itself (step 14) needs the source commit pushed, the owner's | Never (a drill) | The two 8-hour soak tests (the first one's report named no build); the variant's own build (3 h 16 min) |
| 2026-11-25 | Real (no release published yet, so the owner's browser) | 159.0.8154.13 to 159.0.8154.34 | Taken as A for the clock; the early-stable posts named no fixes | Not made: L.1 (the owner's) and the push of the source commit (the owner's); every step before it done on day 0, the build in the owner's browser after 5 h 27 min | Not yet (no release has been published) | The build (3 h 58 min); one identity rule for the 159 packaging patch's launcher comment |
| 2026-11-17 | Drill | 158.0.8127.30 to 158.0.8127.65 | A (taken as A for the clock; the early-stable post named no fixes) | Not made: it needs the release keys (P2.11) and the licence of one patch (L.1), both the owner's; every step before it was done on day 0 | Never (a drill) | Refreshing the patch series (two patches no longer applied, Git for Windows' line ends, a newer `gnrt`) and the build itself (4 h 17 min in a new checkout) |

### The drill of 2026-11-17

Chromium 158.0.8127.65 was taken as a Chrome update that had just appeared (day 0), with Thoron on
158.0.8127.30. What each step took, from the start of day 0:

| Step | Took | What happened |
|---|---|---|
| Patch series refreshed, applied, source exported (steps 5 to 7) | 49 min | 151 patches, `0 rejects` after two were refreshed: the HEVC patch had picked up links to nested repositories, and Chromium had changed `rpm/build.py` under the Linux packaging patch. Thoron's own patches were made again from the new tree. `source/` exported and verified |
| Release build, AVX2 (step 9) | 4 h 17 min | A clean build in a new checkout, beside other work on the PC |
| Checks (section 4) | about 1 h | The updater's 113 unit tests passed; the smoke test passed (JavaScript, WebGL, H.264, HEVC, AV1, JPEG XL, the sandbox on); the profile rehearsal on a copy of a real profile kept everything; in a clean Windows (`tools/qa/sandbox_install_check.py`) the build installed, started and uninstalled, and installed over a running 158.0.8127.3010 (status 30, the restart ran 158.0.8127.6500, the profile kept) |
| `release.py prepare` (step 10) | minutes | Refused, for three reasons the drill expected: one patch without a licence (L.1), no 8-hour soak report of this build, and no benchmark of it (15 minutes; not run, because a timing run beside the 48-hour soak of the previous build would be wrong) |

What the drill showed:

- The work before the draft fits in one day. The 7-day target is held by the owner's keys and by the
  soak: the draft can follow the 8-hour soak, on day 1.
- Line ends and nested repositories are now handled by the tools and described in step 7.
- Chrome's early-stable post names no fixes (step 1).
- `prepare` asks for the soak before the draft, where section 4.2 lets a class A release go first
  (open item 7).
- The drill's build called itself Chromium in most of its menus and pages. `setup.py` had stopped at the
  two patches fixed by hand, so its string step never ran, and Thoron's identity step, which renames
  Thorium, found almost nothing to rename. None of the checks of that day looked at the product's name;
  the About page's update states, checked the same day (ROADMAP P3.9), showed "Chromium is up to
  date". Fixed the same day: the two steps run on the tree, the identity step run again, the browser
  built again (13 minutes); the identity step now refuses such a tree, and `thoron-release release prepare` refuses a
  browser whose English strings do not name Thoron, or that trusts the updater's test key.
- An install for every user of the PC (`--system-level`), updated while it ran, seemed to hang in the
  clean Windows. The hang was the check's own registry read; the update itself took 16 s and works as
  the inherited installer patch intends: it ends the running Thoron and updates in place
  ([INSTALLER.md](../release/INSTALLER.md), section 1).

### The update of 2026-11-25

A real fast track: Chromium 159.0.8154.34 was Chrome's newest stable build on 2026-11-25, with Thoron on
159.0.8154.13. Day 0 was that morning; the early-stable posts named no fixes, so it went without
`security.json` (step 1). What each step took, from the start (09:58):

| Step | Took | What happened |
|---|---|---|
| A new checkout at the tag (step 3) | 10 min | `gclient sync --no-history` and the hooks; `chrome/VERSION` read 159.0.8154.34 |
| How the series fits (step 4) | 1 min | `rebase_report.py`: all 154 patches apply as they are; nothing to refresh (step 5) |
| Apply, identity, crates, versions (steps 7, 8) | 10 min | `0 rejects`. The identity step stopped once: the series' Linux packaging patch (since 159) brings a launcher comment naming Thorium, which its rules did not know; one rule added and tested, the step run again. `rust_crates.py` was missed at first, which `gn gen` caught. Versions: 159.0.8154.3400, Thoron 0.1.1 |
| Release build, AVX2 (step 10) | 3 h 58 min | A clean build in the new checkout at `-j 9`, beside other work on the PC |
| Checks (section 4.1) | about 1 h | The smoke test; the full verification (55 of 55); the updater's 120 unit tests; `sandbox_check.py` (now `thoron-qa-browser sandbox-check`) and `netlog_hosts.py` (every host named in NETWORK.md), both as `prepare` reads them; in a clean Windows the installed 159.0.8154.1301 updated itself to this build from its About page with manifests signed with the release key (`sandbox_browser_update_check.py`, one relaunch, profile 1:1); the import checks of extensions and start settings; the passphrase memory check (3 of 3) |
| Into the owner's daily browser | 15 min | Frozen, pinned, the pre-flight on a copy of the newest backup kept everything; installed with a verified backup and a rehearsal, reopened with every tab. The check of the earlier install first stopped on a tab group that had gained a tab; `profile_check.py` now counts only losses there |

From day 0 to the owner's browser: 5 h 27 min.

The owner then saw two things on the About page, and a second build followed the same day (159.0.8154.3401,
about 3 hours, the build 110 minutes): the line under the version read "Based on Thoron 159.0.8154.34"
(upstream's string step and Thoron's renaming had both reached that string, on every 159 build; the identity step
now puts "Based on Chromium" back, and `prepare` refuses a build without it), and before any release exists the
update line said the manifest "could not be fetched (ERR_HTTP_RESPONSE_CODE_FAILURE)" (GitHub answers 404 until a
release is published; the line now says that no release has been published at the update address yet, still as
an error). No check of the day looked at the words of the About page's second line; the release gate does now. The draft was not made, for the same two reasons as on
2026-11-17 less one: the release keys exist now, but `prepare` refuses the build configuration patch
without a licence (L.1, the owner's question or the variant without those 36 lines), and step 14 needs the
source commit on GitHub, which only the owner's "push" puts there.

### The drill of 2026-11-26: the release folder

The update of 2026-11-25 was carried on as a drill, to everything `publish` takes. L.1 is the owner's decision, so
the drill took the documented way without the author's answer in a local clone of the repository only (no remote,
never pushed): the build configuration patch without the 36 lines in the series, its research row Thorium and
BSD-3-Clause, the licence inventory made again (157 patches, none without a licence), and NOTICE without the
component of authors who publish no licence; `unlicensed_patches.py check --release` then found nothing.

| Step | Took | What happened |
|---|---|---|
| The variant built | 3 h 16 min | In an out folder of its own on the 159.0.8154.34 tree; the smoke test passed; measured against the build with the original patch ([docs/perf/2026-11-26-l1-variant.md](../perf/2026-11-26-l1-variant.md)) |
| Evidence | 15 min | `sandbox_check.py` (now `thoron-qa-browser sandbox-check`) and `netlog_hosts.py` of the variant, both as `prepare` reads them; the offline benchmark |
| A first `prepare` without the soak | minutes | Refused for three things: upstream's contributor list in `CREDITS.md` had grown (two counts), the newest upstream audit had no lines for the notes, and no soak. The first two were fixed in the repository itself |
| The soak, 8 hours | 16 h | The first run passed (+2.5 MB an hour), but its report said "Build: unknown": it had run the program in the out folder, which has no version folder beside it. `soak.py` (now `thoron-qa-browser soak`) reads the program's own file version too, and the second run, on the unpacked package, passed and named the build |
| `prepare` with the release keys | minutes | The keys unlocked for the run and locked again. 10 files: the installer, the small installer, the portable `.zip`, the licence bundle, the build record, the notes, `SHA256SUMS` and its minisign signature (now made by the repository's own minisign code, checked with the published key before it is written; this PC has no minisign program), and the first update manifest with its signature; Thoron adblock's signed resources beside them. Both signatures were checked afterwards. Not signed with Authenticode: Thoron's certificate is the owner's (S.8) |

What it showed: from the Chrome update to a complete, signed release folder took a day and a half, most of it the
soak (twice). The draft on GitHub is one command from there (`publish`), once the owner has chosen for L.1 and
pushed the source commit the build record names.

S.9 stays open until a drill makes the draft on GitHub, which needs the owner's push.

### The halt drill of 2026-12-27

Section 3's halt of a bad release, tried with the two newest releases' own manifests: Thoron 0.1.13 as the bad
release and 0.1.12 as the good one. It was signed with the update test key that the repository publishes, which no
released Thoron trusts. A halt signed with the release key is a real one, whatever it was made for: copies that see
it stop updating until the next release. So a drill never uses that key.

| Step | Result |
|---|---|
| `halt` | A manifest of 0.1.12 with a higher serial and new dates; its packages are the ones 0.1.12 was published with |
| `sign --previous` without `--halt` | Refused: the version is lower than the previous manifest's |
| `sign --halt --previous --to` | Signed |
| `verify` as a copy on 0.1.12 | `up_to_date` |
| `verify` as a copy on 0.1.13 | `downgrade`, and no package |
| `verify` as a copy on an older build | `update` to 0.1.12, with its installer |

What a browser does with such a manifest is a check of its own,
`thoron-qa-sandbox sandbox-browser-update-check --halt`, which passed on 2026-12-23. Not tried: replacing the files
of a release on GitHub (step 4).

## 9. Open items for the owner

1. Class C target. 14 days for Critical and High fixes that are not known to be exploited is a
   proposal; the release policy names only classes A and B.
2. Fast track from the last release, not from `main`, when `main` holds unverified work (section
   3). It needs a branch or tag policy for releases.
3. Leaving a patch out of a class A release when it cannot be refreshed in time (step 5).
4. A public notice when a target is missed (section 6).
5. The watch: by hand every day, or the scheduled check proposed in section 1.
6. Where the signing key is while it signs is question 2 of the
   [threat model](THREAT_MODEL.md#9-open-questions-for-the-owner).
7. The soak test of a class A release: decided on 2026-12-17. Section 4.2 let it follow the release, but
   `thoron-release release prepare` refused a release without an 8-hour soak report of the same build (found by
   the drill of 2026-11-17). Now every release, of any class, goes out with a soak of 1 hour and owes the
   8-hour one afterwards; `prepare` writes the record and the next release waits for it (section 4.3).
