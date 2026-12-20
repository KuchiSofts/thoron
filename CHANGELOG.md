# Changelog

All notable changes to Thoron are listed here, one line per change.
Thoron versions are `0.MINOR.PATCH`; the version rises once for each release. Until 0.1.9 every finished stage raised it, so the first releases skip numbers, and the first release is 0.1.5. Each release names the Chromium version it is built on.
Explanations live in the design docs under `docs/design/`.

## [Unreleased]

### Added
- **Release:** Thoron 0.1.11 is published on GitHub (Windows x64, AVX2 and SSE4), on Chromium 160.0.8195.45, signed with the release keys, on day 5 of the 14 its security release allows (P2.32, #160). [`docs/perf/follow-up/0.1.11.json`](docs/perf/follow-up/0.1.11.json) lists what it owes: the 8 hour soak and the benchmark of each variant, the speed report against 0.1.10, and the page loads.
- **Docs:** `thoron-docs check` fails when the README's Chromium badge is not the Chromium of `source/UPSTREAM.json`, or when the README names another release as out than the newest in the changelog; the badge said 159.0.8154.34 since 0.1.9, and the wiki's build page and examples named 159 too.

### Fixed
- **Release tools:** no test-only file in the Windows package (P2.33). The installer's file list no longer names the content shell's resources (`content_shell.pak`, `shell_resources.pak`, `ui_resources_100_percent.pak`, and `content_resources.pak`, a leftover entry that no build makes any more), of which only test builds make the first three, so a test build that leaves them in the out folder no longer gets them packed, and the package audit refuses them in a Windows package. The AVX2 package of 0.1.11 held three of them until it was made again, before the release.

## [0.1.11] - 2026-12-20

### Added
- **Benchmarks:** the speed report of Thoron 0.1.10 against 0.1.9 (`docs/perf/2026-12-19-0.1.9-to-0.1.10.md`, ROADMAP Q.9): Speedometer 3, JetStream 2, MotionMark, start-up with one profile, memory and idle CPU are within noise; start-up with 4 profiles was 42 % slower on series that disagree and is measured again. JetStream 2 gave no score in 4 of 5 starts on 0.1.9 and finished every time on 0.1.10.

- **Thoron's own address for internal pages (Thoron 0.1.11):** `thoron://settings` opens the settings like `chrome://settings`, and with the flag "Use thoron:// for internal URLs" on, the address bar, the tab search and copied addresses show `thoron://`. An address with the older alias, typed or saved, still opens its page. Extensions and incognito treat `thoron://` as they treat `chrome://` (ROADMAP P5.89).
- **Thoron adblock's shield in pop-up and app windows (Thoron 0.1.11):** a pop-up window such as a sign-in pop-up, and the window of an installed web app, have no toolbar: they now show the shield with the count, in the address bar or the app's title bar, whatever "Where the shield is" says, and a click on it opens the blocker's menu. Normal windows are unchanged. A window started with `--app` has its own shield, in its title bar (next entry; ROADMAP P5.88).
- **Thoron adblock's shield in a window started with `--app` (Thoron 0.1.11):** a window opened with `--app=<address>`, as a shortcut to a site makes it, for a site that is not installed as an app, has neither a toolbar nor an address bar. Its title bar now shows the shield with the count, at the end of the title next to the window buttons, and a click on it opens the blocker's menu; the window is not dragged from it. It hides with the title in full screen. `adblock-icon-check` opens such a window and checks the shield, its count, its menu, that a press on it reaches it, and that the window closes with the browser running on (ROADMAP P5.90; Linux: written, not yet built).
- **Updates (Thoron 0.1.11):** a portable copy whose new version crashes at start three times in a row goes back to the version before by itself, and skips that release until a newer one comes. Only a start that left a crash report counts; a start you close, or one ended by a kill or a power cut, does not (P3.30).
- **Updates (Thoron 0.1.11):** after an update to a new major version, the new version takes a snapshot of the profiles at its first start, before it opens them, so the profile the version before left can be put back (P3.27).
- **Updates (Thoron 0.1.11):** a new major version that the daily task installs takes that snapshot too. Before, only the browser's own install asked for it, so a major update installed by `ThoronSetup.exe --scheduled` started without one. ThoronSetup now leaves the marker for the snapshot before it runs the installer of a higher major version, for the daily task and for a person's run over a copy installed for one user; a minor update leaves none, and a marker already there is kept. When the older version is started while the installer runs, it drops the marker, so Setup leaves it again after the install while the new version waits for a relaunch. If the older version's first start was stopped during its own snapshot and it never started again, the new version takes Setup's marker at its first start, before it opens the profiles, and not at a later start that would copy profiles it had already opened. A marker Setup cannot write is noted in `update.log` (`snapshot_mark_failed`) (P3.39).
- **Updates (Thoron 0.1.11):** a look that fails is no longer silent. Each look and each install writes one line into `update.log` in the update folder, with a time, a short reason and version numbers but no address or path, and the time of the last verified look is kept, so updates count as overdue after 14 days without one (P3.32).
- **Updates (Thoron 0.1.11):** the About page says when Thoron last verified its update information ("Update information last verified on December 19, 2026"), in every update mode, and after 14 days without a verified look it says so instead, with what to check (P3.32). The daily task of a Thoron installed for one user writes the result of each run into `update.log` too, with an exit code and a short reason only, and a release it verified counts as a verified look.
- **Updates (Thoron 0.1.11):** new releases are taken up in turns (P3.29). A copy that installs by itself waits its own share of at most 48 hours, counted from the first time it saw the release, so a release found to be bad can be halted before most copies have it; the About page says how long, and Check again installs at once. The share is a random number drawn on your PC for each release and never sent. A release marked critical never waits. The browsers of a copy and the daily task of a Thoron installed for one user keep one record in the update folder, so they wait one wait.
- **Updates (Thoron 0.1.11):** a copy newer than the release on offer, as a copy on a halted release is, says so on the About page: nothing was installed, and the fix or the next release comes through updates. Such a look counts as a verified one (P3.29).
- **Updates (Thoron 0.1.11):** one download and one install at a time. The file `update.lock` in the update folder is held from the start of a download to the end of the install, so two runs of one copy, `thoron_update.exe` and the browser never work on the same files at once; the second one leaves them alone (P3.36).
- **Release tools:** a bad release can be halted (P3.29): `thoron-update-manifest halt` names the last good release in a new manifest after the current one, and `sign --halt` signs it. Copies on the good release install nothing; copies on the halted one are never sent back.
- **Release tools:** `thoron-update-manifest vectors` makes the browser updater's test vectors from the Rust signer, and CI fails when they differ from the ones the browser's unit tests read, so the updater and the release signer cannot drift apart (ROADMAP P3.37).
- **Release tools:** release evidence is tied to the binary it ran, not to file times (Thoron 0.1.11). The soak, the benchmark (on Linux too), the network report, the sandbox evidence of Windows and Linux, and the portable and installed update checks each write `binary_sha256`, the SHA-256 of the browser binary they measured (`chrome.dll` on Windows, the program on Linux). `thoron-release release prepare` refuses a report whose hash is missing or is not the build's own (the packaged `chrome.dll`, or the program the `.deb` installs), and a `ThoronSetup.exe` that holds another version than `chrome/VERSION`; it writes each variant's hash into the follow-up record, and `follow-up record` refuses a soak or a benchmark of another binary. On Windows the evidence is taken on the signed copy that ships (`<out>\Chrome-bin\thoron.exe`), and a report that ran the out dir's unsigned copy is refused with that reason. A build made again under the same number, or a report of the other variant, no longer passes ([`docs/security/SECURITY_RELEASES.md`](docs/security/SECURITY_RELEASES.md); ROADMAP Q.16).
- **Release tools:** no folder of the build PC in a shipped file (Thoron 0.1.11). The tools are built with their folders remapped, and `thoron-release release prepare` refuses a release whose programs, browser files, Linux package or tools hold a folder of the PC it was built on (ROADMAP P2.31).
- **Updates (Thoron 0.1.11):** no update download waits for ever. Each of the three small files of a look has 30 seconds, and a package download that receives less than 256 KiB in a minute is stopped; the look ends with a message and the next look runs (ROADMAP P3.31). ThoronSetup has the same limits, writes the installer to disk in pieces in a new folder with a random name, holds the checked file open until it has run, refuses a manifest older than the last one it accepted, and says when this version or a newer one is already installed (ROADMAP P3.35, `docs/user/UPDATES.md`).
- **Updates (Thoron 0.1.11):** the update mode has a switch on the About page (`chrome://settings/help`, under Updates): Automatic, Tell me or Off, for a Thoron installed for one user and a portable copy. It writes the `update-mode` file that the browser and the daily task read; a copy installed for every user keeps its administrator's mode, and a `.deb` copy has none (Linux: written, not yet built). The update line follows a new mode at once; choosing Tell me or Off stops a download at once (what an earlier, broken download left is kept; the download running at the change starts again later, in Automatic), an install that already began finishes, and Off takes the menu's badge away, also after a restart (P3.26).
- **Updates (Thoron 0.1.11):** a newer release that is not installed by itself is announced: in the mode Tell me, on a metered connection, in a copy installed for every user and in a `.deb` copy (Linux: written, not yet built), the browser's own looks find it and the app menu gets a badge and the item "Thoron `<version>` is available", which opens the About page. A release marked critical gets the red badge and "Important security update" on the menu and the About page. The mode Tell me now looks on the browser's schedule (10 minutes after the start, then every 5 hours: the three small files of the manifest, never a package) and only tells. A profile opened later gets the badge too. The badge's short label next to the menu button reads "Update", and its tooltip and accessible name say an update is available (P3.33).

- **QA:** page loads follow a release. From 0.1.11 on, a release owes a run of its page loads like its other long measurements (`thoron-release follow-up record --page-load`). The run is replayed from the recording, must name the release's build and must have measured every page of the run of the release before (`docs/perf/page-load-baseline.json`); pages that load more than 5 % slower need a line in `docs/perf/EXPLAINED.md`, and the release after waits for the item. The tool keeps the run that passed as the next release's measure, and refuses a kept run that is not of the release before. `thoron-qa-browser page-load` now measures the pages a person gets: a page first answered by a bot check is refused when recording (seven of the 25 pages gave their place to pages of the same kind), a replay checks the page's title, a cold load clears what the site kept, and a page that was hidden while it loaded is a failed load (ROADMAP Q.11).
- **Release:** Thoron 0.1.10 is published on GitHub (Windows x64, AVX2 and SSE4), on Chromium 160.0.8195.19, signed with the release keys; the wiki names it. It is the first release published before its long measurements: [`docs/perf/follow-up/0.1.10.json`](docs/perf/follow-up/0.1.10.json) lists what it owes (the 8 hour soak and the benchmark of each variant, and the speed report against 0.1.9), and the next release waits for them.
- **Updates:** real updates from the published 0.1.9 to the published 0.1.10, checked on a clean Windows in the hour after publishing: an installed 0.1.9 and a portable copy of 0.1.9 (the AVX2 packages), each started and left alone, found 0.1.10 on their own schedule (the first look, 10 minutes after the start), checked and installed it while they ran, and ran 0.1.10 after one relaunch, with the profile the same on every item the check compares.
- **Portable passphrase:** the end-to-end check of the lock passed on the released 0.1.10 build (AVX2), with its step for a copy locked by the published 0.1.9: the copy opens as before, and 0.1.9 then refuses it as a newer Thoron's.
- **Checks:** a new command, `thoron-docs hidden --files-from <list>`, reads any list of files, of any type, for the characters nobody sees, in what the files hold and in their names. It is the reading part of ROADMAP S.24 (a pull request cannot hide text from its reader). It is made for files a stranger sent: it follows no link, not even one in the middle of a path, reads nothing outside the repository, shows a control character of a file name as `<U+000A>` so a name cannot forge a line of the report, and goes on after a file it cannot read, which it counts as a problem. On Windows it refuses a name that opens another file than the one named: a drive-relative name, an alternate stream, a device name, a name that ends with a dot or a space. Control characters in what a file holds are reported as well (an escape sequence hides text in a terminal), and the picture selector U+FE0F is let through only after a sign that can be drawn as a picture. Each problem line starts with `problem:`; at most 20 characters of one file are listed and the rest counted, and a file name gives one line, cut at 200 characters, however many such characters it holds. Nothing listed passes without a word: a path that is not there is a problem (with `--allow-missing` it is named and counted), and a folder is named and counted. A file is binary by git's own rule, a NUL byte in its first 8000 bytes: that is a problem, or with `--allow-binary` it is named and counted; any other file that is not UTF-8 is always a problem, and what can be read of it is still searched. The workflow that runs it on every pull request with the main branch's own copy is the part of S.24 still open
- **Updates:** a daily workflow, `signed-files-watch.yml`, reads the signed files copies of Thoron depend on and opens an issue before one runs out (ROADMAP P3.34): the live `update.json` must be there, verify with the release key's public half and be good for 10 more days, and the same goes for the APT index once a release holds one. The job holds no key. Until now a manifest was good for 30 days and renewing it was a date a person had to remember.
- **Checks:** three Windows Sandbox checks for the updater's parts in the browser, written and unit-tested, not yet run: `thoron-qa-sandbox sandbox-mini-installer-check` (the installer's window tells an update from a first install, and upstream's keys stay as they were, P3.28), `sandbox-start-snapshot-check` (the snapshot a major update asks for is taken at the next start of the copy's own profile only, P3.27) and `sandbox-start-guard-check` (a new version that crashes at start three times gives way to the version before; starts ended from outside or closed by hand do not count, P3.30). The last one needs a build made to crash at start, which does not exist yet.
- **Checks:** a new command, `thoron-qa-browser internal-scheme-check`, loads a small test extension and tries every way an extension, a content script or a web page has to open an internal page with `chrome://`, `thoron://` and the inherited alias (ROADMAP P5.89). Each way is first tried on a local page, where it must work, so a way that does not work in the build cannot pass. On the 0.1.11 build the extension's tabs API opens the aliases exactly as `chrome://`, and no content script or web page reaches an internal page with any of them.
- **Checks:** `sandbox-browser-update-check` and `linux-browser-update-check` know the staged take-up (ROADMAP P3.38). Each gives the copy a share of 1 in its take-up record before the About page is opened, checks that the page says it installs by itself within 48 hours and that nothing is downloaded or installed, then presses Check again; the Linux timer's run first ends by itself without installing, then runs again with a share of 0. The Windows check passed in Windows Sandbox on a test-key build of 0.1.11 (160.0.8195.4500 to 160.0.8195.4501); an older build without the take-up still passes it and is named in a NOTE. The Linux check requires the wait; it is written and unit-tested, not yet run on Linux. The take-up helpers are shared with `about-updater-states-check` and `thoron-setup-check`.
- **Checks:** `sandbox-browser-update-check --portable <older .zip> --newer <newer .zip>` starts two browsers of one portable copy and opens both About pages at once (ROADMAP P3.36): one installs, the other finds the update busy, looks again and must ask for a relaunch too, and the copy then starts the newer version with no staging folder left. It passed in Windows Sandbox with test-key packages of 160.0.8195.4500 and 160.0.8195.4501: `busy` once, one install by each browser, the second answered "already current" (exit 11) and counted as done.
- **Checks:** `sandbox-thoron-setup-check` installs release B with Setup run with the daily task's switches (`--scheduled`, the installer silent, the copy's take-up share 0), starts A once before it so there is a profile (and no marker of A's own), and starts B once after it (ROADMAP P3.39). Across a major version the daily task must leave the marker for the snapshot and B's first start must take it; across a minor one there must be neither. It also finds Setup's download again: since Setup downloads into a folder with a random name (P3.35) the check had not answered the installer's dialog and waited until its time limit. It passed in Windows Sandbox twice: the published 0.1.5 (Chromium 159) to 160.0.8195.4500 took `Snapshots\before-160.0.8195.4500` at B's first start, and the published 0.1.10 to 160.0.8195.4500 took none.
- **Docs:** the design names how an installed copy will go back to the version before it (design doc 7.6a, for P3.27 and P3.30, for the owner's review before any code). It downloads that release's installer again, checked against the hash a verified manifest gave, and turns Chromium's own downgrade handling off, because after an installer downgrade to a lower Chromium major Chromium deletes the profile, or on a managed PC replaces it with a partial snapshot. The threat model's U3 and U11 name it.

### Fixed
- **Checks:** `thoron-qa-portable passphrase-memory-check` no longer skips a whole memory region when one of its pages is freed or guarded while the region is read: it reads that region a page at a time, so the rest of it is still searched for the passphrase. A skipped region could have let a passphrase left in memory pass unseen; this is the likely reason the check's own test failed now and then on CI.
- **Checks:** a speed report of a release no longer ends at one online run that the network or browserbench.org stops: `thoron-qa-browser update-perf` runs it again once, and the report lists every run measured again and why. When JetStream 2 gives no score, the message also says what its page shows: the status line and the test that was running or failed; a test that fails ends the wait at once instead of after 20 minutes.
- **Checks:** the build of ThoronSetup for tests writes nothing outside the folder a check gives it; before, a run of `thoron-setup-check` could leave its test serial in a Thoron installed on the PC. The check's release is above the 160 build again, so its case "too old" tests what it should (P3.32).
- **Policy templates (Thoron 0.1.11):** the templates for administrators (Windows ADMX and ADML, the policy list) name the browser Thoron, not Google Chrome, and name the registry key the browser reads (`Software\Policies\Chromium`); a build flag set to false was read as set, in two places (ROADMAP P5.89).

- **Updates (Thoron 0.1.11):** the About page follows the update mode. Opening it installed what it found in every mode, `off` and a metered connection included; now in Tell me it only says what is out, in Off it asks nothing until Check again is pressed, and in Automatic on a metered connection it waits unless Check again is pressed (P3.26). An update already installed still offers its relaunch with updates off. The Linux systemd timer of a per-user install follows the mode too: it installs in Automatic and does nothing in Tell me or Off (Linux: written, not yet built).
- **Installer (Thoron 0.1.11):** the installer's window finds an installed Thoron again (it read upstream's registry keys), so it tells an update from a first install and starts the browser when the result page is closed (P3.28).
- **Updates (Thoron 0.1.11):** a second browser of a portable copy no longer says the update couldn't be installed when another browser of the copy has just put it in place. Its next look runs the install, which answers that the version is already current; that now counts as done when the copy starts the version it wanted, so its About page asks for a relaunch like the first one's, and no second profile snapshot is asked for. The same holds for the self-update of a Linux copy (Linux: written, not yet built) (P3.36).

### Security

- **Chromium 160:** Thoron 0.1.11 is built on Chromium 160.0.8195.45 (build 160.0.8195.4500), the newest stable version that gets security fixes, from 160.0.8195.19 in 0.1.10 (issue #160). Every patch of the series applies to it unchanged; Chrome has not yet published the list of fixes of 160.
- **Internal pages (Thoron 0.1.11):** a web page or an extension's content script that goes to `thoron://` or the inherited alias is now refused by the page's own process, exactly as for `chrome://`: the tab stays where it is and no tab opens. Before, only the browser process refused it, and the tab, the new tab or the frame ended on a blocked page. A redirect to either alias is refused as an unsafe redirect and shows the same error page as a redirect to `chrome://`; before, it was handed on as the address of an outside program. Nothing reached an internal page before either: this is a second guard. Typed in the address bar, saved as a bookmark or opened through an extension's tabs API, the aliases still open their pages. `thoron-qa-browser internal-scheme-check` now requires every way a page has to end with an alias exactly as with `chrome://` (ROADMAP P5.91).
- **Pull requests:** a workflow, `pr-text.yml`, reads every file a pull request changes, of any type, for invisible and control characters, with `thoron-docs hidden` (ROADMAP S.24). The check is built from the base branch's commit, so a pull request cannot change the tool that judges it; its token can only read, it uses no secret, and nothing of the pull request is built or run. It starts on `pull_request` (GitHub did not start `pull_request_target` here), and a first-time contributor's workflows wait for a maintainer's approval, so a change to the workflow itself is read before it runs. A pull request's own `.gitattributes` does not decide which bytes are checked: a change that asks git to write its files in another encoding passed the check on Linux without the workflow's attributes line and is caught with it. A file with a NUL byte passes as binary only when it is a picture, font, archive or media file by its extension, text saved as UTF-16 with a byte order mark is decoded and read, and a submodule is refused, so a pull request cannot hide a text file behind one byte or another encoding. The command's help says the same for anyone who runs it by hand.
- **Rust readers (Thoron 0.1.11):** Chromium's memory-safe Rust reader of Brotli-compressed responses is on by default (`ks-rust-readers-on.patch`). Chromium 160 ships it and lists a field trial of it on every platform; Thoron takes part in no field trials, so it turns it on itself. The switch also moves the decompression of TLS certificates. Having it on costs nothing in memory (within 1.2 % with 1 and 20 tabs, measured on 0.1.9). `--disable-features=RustBrotliInNet` turns it off again. The Rust JPEG and ICO readers stay off: `thoron-qa-browser rust-readers-check`, which draws the same pictures with the Rust and the C++ readers, found a CMYK JPEG the Rust reader refuses, another drawn in other colours, and two damaged icons drawn differently. The HTTP chunked decoder and the ORB sniffers stay off until they are measured again, and the process security policy until Chromium turns it on ([`docs/security/RUST_PARTS.md`](docs/security/RUST_PARTS.md), ROADMAP S.23).
- **Release:** every file 0.1.10 ships was searched for the build PC's user name, computer name and personal folders: none is in any of them. The seven tools of the tools file do carry the folder of the Rust package cache they were built from (a drive letter and two folder names, nothing personal), as the tools of 0.1.9 do; ROADMAP P2.31 takes it out and makes the release tool refuse a shipped file that holds a local path.

## [0.1.10] - 2026-12-17

### Added

- **Docs:** the roadmap has nine new tasks for the update system, from an audit of it done now that a release goes out before its long measurements: a bad release can be stopped (the manifest signed again for the last good release, and new releases taken up in steps), a version that crashes at start is not kept, no fetch without a time limit, a failed look that shows, a release announced where it is not installed by itself, signed files that never run out unnoticed, `ThoronSetup.exe` as strict as the browser's updater, one update at a time, and test vectors that keep the browser's reader and the release tool's signer together (P3.29 to P3.37). The audit found no reason to hold a release. The manifest's page now says how the downloaded file is named, as the code does it.
- **Community:** Discussions are open. Ideas and questions each have their place and a short form, the issue chooser points to them, and [`CONTRIBUTING.md`](CONTRIBUTING.md) says how ideas and changes from outside are handled: read in full before anything is built, often written again by the maintainers, credited by GitHub name unless the author asks otherwise ([`SUPPORT.md`](SUPPORT.md)). Both forms and the chooser were opened on the site once they were on the main branch.
- **Updates:** real updates from the published 0.1.5 to the published 0.1.9, checked on a clean Windows: the `ThoronSetup.exe` that 0.1.5 shipped installed 0.1.9 over an installed copy and on a PC with nothing installed, and an installed 0.1.5 and a portable copy of 0.1.5, each left alone, updated themselves on their own schedule with one relaunch (P3.19 and P3.20 are done; [`docs/release/INSTALLER.md`](docs/release/INSTALLER.md), [`docs/release/PORTABLE.md`](docs/release/PORTABLE.md)). What the browser's own updater still lacks has items of its own now: the update mode in Settings (P3.26), a profile snapshot taken by the browser before a major update and a way back (P3.27), and the installer reading Thoron's own registry keys (P3.28); `SECURITY.md`, the threat model and the update guide point to them, and they now say that the update never opens a profile (the installer's crash handler is given a folder beside the profiles, as Chromium's is).
- **Adblock:** the first signed update of Thoron adblock's resources (scriptlets and stand-in files) is published at the release tagged `adblock-resources`; a copy takes it in only when its signature holds and its serial is higher than the one it has.
- **Release:** Thoron 0.1.9 is published on GitHub (Windows x64, AVX2 and SSE4), on Chromium 160.0.8195.19, signed with the release keys; the wiki names it.
- **Security:** Thoron's own parsers are fuzzed every week: `thoron-qa fuzz-run` runs the eight fuzzers of a fuzzing build (libFuzzer and AddressSanitizer) for an hour each and writes the report; the first report is [`docs/security/fuzzing/LATEST.md`](docs/security/fuzzing/LATEST.md), and how it runs is in [`docs/security/FUZZING.md`](docs/security/FUZZING.md). The keyring blob of a Linux copy and the pre-lock file have fuzzers of their own, and an ASan build on Windows links without folding globals, which stopped every program it built (ROADMAP S.22).
- **Security:** [`docs/security/RUST_PARTS.md`](docs/security/RUST_PARTS.md) lists the parts of Chromium 160 that read untrusted data and have a Rust replacement, whether each is on, and what Thoron does with it; `thoron-qa bench --browser-arg` measures one build with a switch on and off (ROADMAP S.23).

### Changed

- **Docs:** the wiki and the user guides no longer say that there is no release, or that the passphrase lock of a portable copy and HTTPS by default are not in one. Releases are published since 0.1.5; the passphrase lock is in the Windows releases since then, with its independent security review still to come; HTTPS by default came with 0.1.9; a portable copy updates itself, with no "once releases are published". The wiki, the README and the user guides name Thoron 0.1.10.
- **Adblock (Thoron 0.1.10):** Thoron adblock's shield is in the toolbar by default, after the extensions, and no longer in the address bar as well; blocking is on by default, as before. `chrome://adblock` (Settings, Appearance, "Where the shield is") still puts it in the address bar, or in both. An install where nobody chose a place follows the new default after the update; a chosen place is kept, and so is "both" where a reset or a restored backup of an older build stored it. A pop-up window and an app window have no toolbar, so with this default they show no shield, while blocking works there (ROADMAP P5.88). The icon, backup and catalog checks of Thoron adblock expect the new default; their runs against the new build are still to do. It ships in Thoron 0.1.10 (ROADMAP P5.87).
- **Release tools:** a release now goes out before its long measurements, and what they find is fixed in the next update. `thoron-release release prepare` asks for a soak of 1 hour of the build instead of 8 and no longer needs the benchmark; the 8-hour soak and the benchmark of each variant and the before-and-after speed report follow the release. Nothing is left out: `prepare` writes what the release owes into `docs/perf/follow-up/<version>.json`, `thoron-release follow-up record` takes each measurement afterwards with the same check as before, a failed one is recorded with what is done about it, and the next release is refused until the newest one owes nothing. Thoron's version and build number now rise once for each release: `thoron-release version thoron --to <version> --rebuild <n>` raises both in one step, only to the version right after the newest release, and refuses a tree that was raised and is not released yet; `version rebuild` raises nothing on its own. Ships in Thoron 0.1.10 ([`docs/security/SECURITY_RELEASES.md`](docs/security/SECURITY_RELEASES.md), section 4.3).
- **Release tools:** `thoron-release release prepare` holds more against the build it releases (Thoron 0.1.10). A record in `docs/perf/follow-up/` of an older version that still owes anything stops the next release whatever the tags say, and a record that holds results is not started again. A benchmark must name the build it measured (`thoron-qa bench` now writes it into its result) and a speed report must name the release in its title. Every evidence file must be newer than the programs of the build, and the launcher and the updater newer than `chrome/VERSION`: a build that is made again keeps its number, so its reports are taken again. An installer or a browser folder that holds the manifest or the folder of another version is refused by name. A `passed` item of a record needs the SHA-256 of its evidence file, and no file is the evidence of two items.

### Fixed

- **`adblock-icon-check` leaves nothing on the desktop:** its app window step installs the test page as a web app, and Windows gave every run a desktop shortcut, a Start menu entry and an entry among the installed apps, which stayed. The check now uninstalls the app through DevTools when the step ends (also after an error or a panic), and a step fails if a shortcut of it (on the desktop or in any Start menu folder) or its entry among the installed apps is left, and removes it. Four runs: 0 left.
- **QA:** `thoron-qa-browser soak` refuses, before it starts, a run that is too short for the 20 settled samples it is judged on. An hour with the default of one sample each 5 minutes ran to its end, took 13 and failed there; such a run now ends at once as a usage error; the 1 hour soak of a release is run with `--interval 2m`, and the release guide says so.
- **Names (Thoron 0.1.10):** texts of a Windows or Linux build that still showed upstream's name where Thoron or Chromium's ChromeOS is meant: the flags read "Enable Experimental Thoron 2024 (Th24) UI" and "Disable Thoron Custom Icons", with their descriptions (their internal names are unchanged, so saved choices are kept); nine texts about ChromeOS (a helper process's name in the task manager, seven permission texts of extensions made for ChromeOS, a line of the page info) say "ChromeOS" again and use Chromium's translations; the Persian sign-in prompt before payment settings change starts with Thoron; the policy templates name the product, its frame and its group Thoron. The identity step makes these 18 lines and stops when one of the texts is no longer found; the build's identity check no longer keeps the flag texts and reports any of these texts under upstream's name. It ships in Thoron 0.1.10 (ROADMAP B.8).
- **Licences:** the patch of the `chrome://version` design names its origin and licence, so the patch licence list has no unknown patch again.
- **QA:** the Sandbox check of an installed copy's update names the variant of the installer it is given in its test manifest; an SSE4 copy rightly found no update for its kind of computer in a manifest that named only AVX2.
- **QA:** the portable launcher and update checks accept a scratch folder written with forward slashes; they compared it with the backslashes the browser shows and failed a good update.

### Security

- **Checks:** a character nobody sees (a text direction control, a zero-width character, an invisible filler, a variation selector, a tag character) in a file we author or in a patch of the browser source now fails `thoron-docs check`, on every pull request too: such a character lets a file show one thing to a person and say another to a program. A file that is not UTF-8 fails too, because it cannot be read for them. The check also reads `SUPPORT.md` and the files under `.github`, which it skipped until now.
- **Release tools:** the sandbox check of a running Thoron also proves full site isolation and the V8 sandbox, and a Windows release whose evidence does not show both passing is refused (older evidence too). Site isolation: a test page and its frame of another site must use two different processes, as Windows' memory counts show, and `chrome://process-internals` must say "Site Per Process"; a browser started with `--disable-site-isolation-trials` must be caught. The V8 sandbox: every renderer must hold V8's 1376 GiB address space reservation. Thoron 0.1.9's build passes. What each protects against: `docs/security/MITIGATIONS.md` (ROADMAP S.20).
- **Portable passphrase:** locking a portable copy on Windows now gives it a new key. The first start after the lock encrypts its saved passwords, cookies (also extensions' cookies), cards, sign-in tokens, Thoron Mail's passwords and Chromium's password hashes again with that key (a checked copy of each database first, each value read back, put back, named on `chrome://thoron-portable` and tried again at the next start if anything fails), so a backup of `Local State` from before the lock no longer opens what the copy keeps (threat model, residual 10). The former key stays inside the copy, sealed with the new one, only to read what Chromium keeps elsewhere (sync's keys, the passkey service's state) until Chromium saves it again; removing the lock makes it the copy's key again, so the values the first start moved and those still under the former key both open. The sealed key is written to its own file before the key file, so a failed write of `Local State` can no longer leave a lock without it. On Linux, a removed lock's key now only reads, and locking again makes a new key instead of taking the removed one back. A lock removed before the copy was started again keeps its sealed keys until the next start has moved the values still under them, so locking, removing, locking again and removing again keeps every saved password and cookie readable (what a removed lock's key holds in sync's and the passkey service's stores stops opening after a later lock); the sealed file's "moved" mark can no longer be forged, and a missing or damaged sealed file that saved values still need stops the start with a question (quit, or start with those databases set aside, never deleted) instead of losing them; only a lock made by this version is checked so, so a copy locked by 0.1.9 starts as before, and starting without the file keeps a whole copy of each database aside and takes out only the values that cannot be opened. A lock that fails no longer replaces the sealed file an earlier removed lock kept. A locked copy opened by this version has its key file marked so that Thoron 0.1.9 refuses it instead of dropping what this version saved; do not open a copy with 0.1.9 again once 0.1.10 has opened it, also when its lock was removed (that copy has no key file to carry the mark). Close Thoron and start it again after locking. Thoron 0.1.10, build 160.0.8195.1901.

## [0.1.9] - 2026-12-16

### Added

- **Version page:** `chrome://version` has Thoron's own design in 0.1.9: the version large at the top with what it is based on below it and a "Copy version string" button, then the facts in four groups (browser, system, files, start-up), light and dark from the system. It uses the system font and adds no image or script; the copied text is the same as before.
- **QA:** `thoron-qa-browser page-load` measures how fast real pages load (first contentful paint, largest contentful paint, load event) in several browsers. The pages are recorded once and replayed from this PC, so the network does not decide the result; `page-load compare` refuses a build whose pages paint more than 5 % slower than the previous one. The DevTools connection of the QA tools now answers as soon as a reply arrives, instead of after a fixed 0.2 s.
- **Roadmap:** new work for speed and security: page loads measured on real sites and made faster by default (Q.11, Q.12), less memory with many tabs (Q.13), video and graphics at the least processor (Q.14), less JavaScript and CSS work (Q.15), exploit mitigations checked on every release (S.20), HTTPS by default (S.21), Thoron's parsers fuzzed every week (S.22), and a Setup that tries the network again (P3.24).
- **Release:** Thoron 0.1.5 is published on GitHub (Windows x64, AVX2 and SSE4: installers, portable packages, `ThoronSetup.exe` and the tools), signed with the release keys; its `ThoronSetup.exe` installed it on a clean Windows.

### Changed

- **Docs:** the docs, the roadmap and the Code of Conduct no longer give Thoron, its code or its inherited patches upstream's name; that name stays only where it is a fact: the browser Thoron is based on and credits, an installed copy a person imports from, and upstream file, patch, flag and registry names.
- **Docs:** the roadmap's index of open work now starts from the published 0.1.5 release: "What is left after 0.1.5", with the owner's items, the work that needs the next release and the work that needs a device.
- **Docs:** the update guides no longer say that no release is published; they say that an installed Thoron updated itself to the published 0.1.5.
- **Docs:** the README is ready for the published release: a download button for `ThoronSetup.exe`, the release and download badges, and a chart of Thoron's speed and memory against Thorium and Chrome (light and dark), from the first release's report.

### Fixed

- **Setup:** `ThoronSetup.exe` gives each look a time limit (10 s to find and reach the server, 15 s to send, 30 s for each answer), so a network that is only half up can no longer hold it for minutes. Thoron 0.1.7, build 159.0.8154.3407.
- **Setup:** `ThoronSetup.exe` no longer gives up when the network is not ready yet, for example right after you sign in to Windows. It looks for the release two more times, 5 and 10 seconds later, and its window says "Waiting for the network..." meanwhile. Thoron 0.1.6, build 159.0.8154.3406.
- **Release tools:** the banner at the top of a draft's notes showed no picture: it was linked at the release's tag, which a draft does not have yet. The banner and the performance report are now linked at the commit the release was built from.
- **Release tools:** `thoron-release release combine` refused every real release of two variants: each `prepare` signs its update manifest at its own time, and combine refused manifests whose `published`, `expires` or `serial` differed. It now compares the manifests without their signing times and keeps the newest; a test prepares the second variant two minutes later.

### Security

- **Chromium 160:** Thoron 0.1.9 is built on Chromium 160.0.8195.19 (build 160.0.8195.1900), the stable version that gets security fixes (issue #133). Thoron's flags file is read before Chromium 160's new check of `--disable-web-security`, so the file cannot get around it (`docs/build/M160_REBASE.md`).
- **Fuzzing:** the key statements a copy reads beside an update manifest have a fuzzer of their own, beside those of the manifest, the delta list and the adblock engine.
- **Secure connections:** Thoron uses HTTPS-First mode by default, in its stricter form: an `http://` address is tried over `https://` first, and Thoron shows a warning before it loads a page that has no secure version, private sites such as a router's page included; **Continue to site** opens that one site. Chromium 159 already warned for public sites; Thoron warns for all, as hardened browsers do. A choice you made in Settings is kept. With `--disable-features=HttpsUpgrades` (as Thoron's test tools run for their plain http test sites) the default stays off. Guide: `docs/user/SECURE_CONNECTIONS.md`. Thoron 0.1.7, build 159.0.8154.3407.
- **Portable passphrase lock, after a second separate review (issue #128):** a junk `Thoron Portable Key.new` file no longer skips the question a locked copy asks when its key file is missing; on Windows an edited Local State does not skip it either (the lock's values in the cookie and password databases give the copy away); "Forget this PC" on Windows now really revokes: each remembered PC has its own seal in the local application data folder, deleted on forget; a key file may ask for no more Argon2id memory and time than setup ever writes (256 MiB, 3 passes, 4 lanes); the profile key's copy in the Windows key provider is wiped, and the removal proof has a key of its own. A third read found and fixed: a PC remembered by Thoron 0.1.5 is now dropped by "Forget this PC" (an older Thoron could still open the copy with it), and the lock is only found from the values in a portable copy, with its own wording ("looks locked") for a copy that never had a lock but lost its Local State. The end-to-end check has two new steps for the first two. Open: a Windows lock keeps the copy's old key (threat model, residual 10). Thoron 0.1.8, build 159.0.8154.3408.
- **Release tools:** every Windows program of a release is checked for its exploit mitigations (ASLR, high-entropy ASLR, DEP, Control Flow Guard and hardware shadow stacks), and a release without them is refused. The check found that the 7 tools of 0.1.5's tools archive had neither Control Flow Guard nor CET; they are now built with both. What each protects against: `docs/security/MITIGATIONS.md`.

## [0.1.5] - 2026-12-15

### Added
- **Security:** the owner settled two questions of the threat model: the update key gets an offline backup key, introduced with the release after 0.1.5 by a key statement the release key signs (ROADMAP S.19), and update manifests stay valid for 30 days (`docs/security/THREAT_MODEL.md`, ROADMAP S.2).
- **Benchmarks:** the offline suite is repeatable within 3 % for every measure, start-up included: on the shipped Thoron 0.1.5 SSE4.2 build, three series of 30 starts agree within 1.7 % (`docs/perf/2026-12-14-release-repeatability.md`, ROADMAP Q.1).
- **Security:** `thoron-audit chrome-watch` and the daily `.github/workflows/chrome-watch.yml` workflow compare Chrome Stable Desktop releases and Chrome Releases posts against `source/UPSTREAM.json`, classify updates (Class A/B/C/D with CVE extraction), and open a deduplicated triage issue when Chrome moves ahead (`docs/security/SECURITY_RELEASES.md`, ROADMAP S.9).
- **QA tools:** `thoron-qa-linux crash-no-upload` verifies that `chrome://crash` writes a local Crashpad minidump on a throwaway profile with zero crash-upload or non-loopback `POST` requests in the network log, `.gitignore` ignores `*.dmp` and `*.mdmp`, and all crash triage labels are live in the repository (`docs/qa/CRASH_TRIAGE.md`).
- **Release:** `thoron-release symbols-check` scans kept release symbol files (ASCII and UTF-16LE) for build-machine paths, user names, and forbidden strings before publication, and the crash-symbol publication decision is recorded in `docs/qa/CRASH_TRIAGE.md` (ROADMAP Q.5).
- **Release:** multi-variant Windows releases carry `ThoronSetup.exe` from `win-x64-sse4` (for all x64 PCs; `win-x64-avx2` uses `--without-setup`) and native `ThoronSetup-arm64.exe` from `win-arm64-armv8`, with PE architecture verification in `prepare` and signed 3-variant `combine` coverage (ROADMAP P2.29).
- **File icons (Thoron 0.1.3):** on Windows the files Thoron opens show icons of their own: a page with Thoron's mark and a band in the type's colour with its name (HTML, SHTML, XHTML, MHTML, SVG, WEBP, PDF), told apart by colour even at 16 px. Each of these types gets its own program ID (such as ThoronSVG), and uninstalling removes them. A type set to Thoron before keeps working, with the HTML icon until Thoron is picked for it again. Linux packages do not replace the desktop theme's file icons, which every program shares.
- **Loading tabs (Thoron 0.1.3):** while a page loads, its tab shows Thoron's mark turning instead of Chromium's spinner, with the page's own icon in the middle once it has one. It is drawn, not a picture, so it is sharp at every size, in the logo's indigo, lighter in a dark theme. With the system's reduce-motion setting it stands still and fades in and out.
- **Release:** `thoron-release`'s tools suite includes an opt-in real-binaries dry run (`THORON_REAL_TOOLS_DIR`) verifying all seven release-profile Windows user tools end to end (PE check, `--help`, reproducible `.zip`, `SHA256SUMS`, `NOTES.md`, and `publish` checks; ROADMAP R.2).
- **Docs:** `thoron-docs check` verifies that `ROADMAP.md`'s Phase summary and Upstream issue map tables match their tasks' current status, and both tables are brought up to date (ROADMAP D.1).
- **QA tools:** `thoron-qa-browser update-perf` measures a new release against the one before it on the same PC with the Q.1 suite, writes a `docs/perf/` report with SVG charts and Q.3 gate checks, and `thoron-release release prepare --perf-report` links it from the release notes (ROADMAP Q.9).
- **Branding:** three concepts for a new Thoron icon in a deeper indigo that uses its whole square (`branding/thoron/concepts/2026-12-11/`, with every size on light and dark).
- **Docs:** a report of Thoron's tools before and after the port to Rust, measured on twelve everyday tasks with the same outputs (among them the release audits of 0.1.1's installer files, programs and portable `.zip`): 1.2 to 16 times faster and up to 24 times less memory, with charts and side-by-side replays (`docs/perf/2026-12-11-python-and-rust.md`).
- **Release:** a release carries the tools a person runs beside Thoron next to the installer, in `thoron-<version>-win-x64-tools.zip` (`.tar.xz` for Linux, an archive of its own for ARM64): the import guide's five programs, and on Windows the portable takeover and the program rename; listed in `SHA256SUMS`, signed with Authenticode when the release is, and refused when a program is missing, built for another processor or fails `--help` (`docs/release/TOOLS.md`).
- **Release:** a release of several variants can be combined when it is signed: ThoronSetup.exe, which each build makes on its own, and the tools come from one variant (`prepare --without-setup` for the others), and `combine` says so when they differ.
- **Native messaging:** Thoron finds the helpers programs register for it, for Thorium and for Chromium, as well as Chrome's, so a password manager or a download manager reaches it; its own key comes first.
- **QA tools:** a check that plays every common video and audio format to its end, at 1080p and 4K, and counts dropped frames; and a Windows Sandbox check of native messaging.
- **Docs:** the README shows Thoron at work: recordings of Thoron adblock and Thoron M-Notifier and pictures of the ad blocker's dashboard, made from a build on a new profile and a made-up local site by `thoron-demo`.
- **Windows ARM64:** an installer and a portable package for Windows on ARM, cross-compiled; every program and library in them checked to be ARM64.
- **QA tools:** a portable copy on a write-protected drive, and a drive pulled out while Thoron runs, checked in Windows Sandbox.
- **QA tools:** a Windows Sandbox check that runs the portable package and its update from drives formatted exFAT and FAT32, as USB drives are.
- **QA tools:** a Windows Sandbox check that follows the import guide's Chrome passwords section from Chrome's export to Thoron's import, Windows' password question included.
- **QA tools:** a Windows Sandbox check that ThoronSetup installs a real release and then the next one over it, and refuses a changed installer and a forged manifest.
- **Release:** the release notes keep every line of the changelog but fold the ones for those who build and check Thoron, and a topic with many lines, into closed blocks, so the first screen shows what changed for people using it.
- **Import:** each extension Settings' import brings from the Chrome Web Store now arrives off, and Thoron's menu names it ("... was added remotely"): Enable shows the access it asks for, Remove takes it away. Before, one that asked for no special access was on at once.
- **QA tools:** `sandbox_import_extensions_check.py` imports a store extension on a clean Windows and checks that it arrives off and named.
- **Import:** when Settings' import changed the home page or what Thoron opens at its start, its window names them with their addresses, so a page you did not expect shows at once.
- **Updates on Linux:** a portable copy and a copy installed for one user update themselves from inside Thoron (and the per-user copy also through its daily timer): the next release is downloaded, one relaunch runs it, the profile stays as it was and nothing asks for `sudo`. Checked on a clean Ubuntu 26.04 with Thoron's own release key.
- **QA tools:** `linux_browser_update_check.py` checks that update on a clean Ubuntu machine, as a user without `sudo`; the Linux package check now also works without a display.
- **QA tools:** `sandbox_browser_update_check.py` checks, in a clean Windows, that an installed Thoron updates itself from its About page to the next build, relaunches into it and keeps its profile 1:1; with `--through-ntlm-proxy` behind a proxy that asks for a Windows sign-in.
- **Release:** the APT repository is checked with Thoron's own signing key: apt on Ubuntu 26.04 accepts it and refuses a changed, expired or foreign index.
- **QA:** the Windows SSE4 build is checked under Intel SDE emulating a processor without AVX: no process of it uses an instruction such a processor lacks.
- **From Thorium:** the context menu searches a selected text with another of your search engines, and bookmark menus can show several columns (a flag, off by default).
- **Docs:** the install guides show how to check a download with Thoron's minisign key and `SHA256SUMS`, on Windows and on Linux.
- **Release:** Thoron's release keys are made. The public keys are in the README and `docs/release/keys`; release builds hold the update and ad blocker keys, and a release is refused when a key it signs with is not the one the build holds.
- **Release:** the key ceremony is ready: the four release keys made with no network (in a Windows Sandbox, or on an offline computer), kept in one encrypted backup, checked by a restore test that signs with each key, and unlocked only while a release is signed (`docs/release/KEYS.md`).
- **Release:** code signing is ready for Thoron's certificate: every program and library of a Windows release (inside the installer too) signed with Authenticode, SHA-256 and a timestamp, and checked (`docs/release/SIGNING.md`).
- **Legal:** a version of the build configuration patch without the 36 lines whose author publishes no licence is ready and published (`source/alternatives/`), for a release made without his answer.
- **Import on Linux:** Settings' import also reads the key a browser keeps in KDE's KWallet (Thorium, Chromium and Chrome), from a wallet that is open already; a closed wallet is left alone.
- **QA tools:** `linux_keyring_check.py --desktop kde` checks saved passwords with KDE's KWallet (5 and 6) on the Ubuntu test machines, the wallet opened as at sign-in, without a person: a Thorium profile copied into Thoron keeps its passwords readable, and both share one key in the wallet.
- **Release:** every release is measured for the hosts a fresh profile contacts, and refused when one is not on the published list (`docs/security/NETWORK.md`).
- **Updates:** `tools/update/manifest.py renew` makes the same release's manifest again with later dates, to sign before the current one expires when no new release came.
- **Release:** a Linux release needs passing sandbox evidence of its own build, as a Windows one does: `chrome://sandbox` under AppArmor on Ubuntu's own kernel, from `linux_apparmor_vm_check.py --evidence`.
- **QA tools:** `linux_apparmor_vm_check.py` checks the Linux sandbox under AppArmor on Ubuntu's own kernel, in a VM; `linux_apt_repo_check.py` checks the APT repository with apt; `linux_portable_lock_check.py` checks the Linux portable lock.
- **Linux:** Thoron's own signed APT repository for the `.deb` installs, made by `tools/release/apt_repo.py`: apt checks its index against Thoron's key alone (`Signed-By`), refuses a changed or expired index, and the SSE4.2 build is the package `thoron-browser-sse4`, so an update never swaps it for the AVX2 build. It goes live with the first release, once the signing key exists.
- **Linux:** the portable folder can install Thoron for the current user only (`install-for-this-user`), with a menu entry and a daily look for updates while Thoron is closed, without administrator rights; `--remove` takes it away and keeps the profile.
- **Linux SSE4:** Thoron for x64 processors without AVX on Linux too, as a `.deb` and a portable `.tar.xz`, checked on an emulated processor without AVX.
- **Linux ARM64:** Thoron for 64-bit ARM Linux as a `.deb` and a portable `.tar.xz`, built on an x64 machine and checked under emulation (not yet on an ARM64 PC).
- **Import on Linux:** Settings' import of Chromium-family browsers works on Linux too: Thorium, Chrome, Edge, Brave, Vivaldi, Opera and Chromium in `~/.config`, with bookmarks, history, saved passwords and cookies (encrypted with Chromium's fixed key or the key the browser keeps in the desktop's keyring, which is only read), search engines, form entries, the home page and startup pages, extensions and open tabs.
- **Portable:** a portable copy can lock its saved passwords and sign-ins with a passphrase on `chrome://thoron-portable`: they open on any PC once it is typed into Thoron's own window at start, with a recovery key to write down and an optional "Remember this PC". Nothing is encrypted again, and the lock can be removed.
- **Portable on Linux:** the Linux portable copy can be locked with a passphrase too. Its `thoron` file asks for it at start (a desktop dialog or the terminal) and hands it to Thoron without putting it on a command line. The first start after the lock encrypts the saved passwords and cookies again with the copy's own key, after a checked copy of each database that is wiped once every value reads back. "Remember this PC" uses the desktop's keyring. Removing the lock puts every value back under the desktop's keyring (or Chromium's fixed key where there is none) at the next start, checked the same way, before the key file goes.
- **Portable:** `tools/migrate/adopt_portable.py` takes over an upstream Thorium portable folder, which keeps its passwords and cookies unprotected, into a Thoron portable copy: it copies and checks every file, leaves the original as it was, protects the key at once and checks that every saved password and cookie still opens; then lock the copy with a passphrase.
- **Mail:** Thoron M-Notifier reads Proton Mail through Proton Mail Bridge on your computer. A Proton address fills in Bridge's server and port; Bridge's own certificate is trusted by its fingerprint, taken when you add the mailbox, and a different one later is shown instead of trusted.
- **Mail:** Thoron M-Notifier can save its backup by itself into a folder you choose (your Google Drive folder, for one) whenever something in it changes, keeping only its newest files there. With a passphrase the backups are sealed and hold the passwords; without one they hold everything else.
- **Import:** Settings' "Import bookmarks and settings" now lists Thorium, Chrome, Edge, Brave, Vivaldi, Opera and Chromium when they are in your Windows account, and brings over bookmarks, history, saved passwords, search engines, form entries, cookies (so you stay signed in to your sites), and the home page and startup pages. It asks you to close the other browser first and never closes it, works on copies of its files, and leaves out passwords and cookies that Chrome locks to itself. Each import leaves a short report in your profile folder with counts only.
- **Linux:** Thoron for Linux x64 as a `.deb` (`thoron-browser`) that installs beside upstream Thorium, keeps its own profile in `~/.config/thoron` through upgrades and removal, follows the desktop's light and dark style while it runs and fetches Widevine when a site needs it; and as a portable `.tar.xz` that keeps its profile and crash reports in its own folder and updates itself (the new version is put in beside the old one, which stays for a rollback).
- **Import:** Settings' import can open the windows, tabs and tab groups you had open in Chrome, Edge, Brave, Vivaldi, Opera or another Chromium-family browser: tick **Open tabs and tab groups** and they open in new Thoron windows, the groups with their names and colours, each tab with its back and forward history. Only web pages come over, loaded fresh from their addresses.
- **Import:** Settings' import can bring your extensions from Chrome, Edge, Brave, Vivaldi, Opera and the other Chromium-family browsers: tick **Extensions** and Thoron installs each one you got from the Chrome Web Store again from the store. One that wants access to your sites or tabs stays off until you accept that access. Nothing of the other browser's extension files is copied; unpacked extensions are left out and counted in the import's report.
- **First start:** a welcome page offers to import from another browser and to make Thoron your default browser. Windows asks you to confirm the default on its own page; closing the tab skips both.
- **Guides:** the Windows steps of the install and update guides (the installer with its two questions, the portable package, removing both) are followed on a clean Windows for every build, clicks included, and every step does what the guide says.
- **Updates:** a Thoron installed for one user also looks for a newer release once a day, even while it is closed, through a task in Task Scheduler that runs with your own rights. It follows your update setting, keeps your build, downloads nothing on a metered connection, and stays off if you switch it off. Uninstalling Thoron removes it.
- **Releases:** every program and library of a release is checked for the processor it is built for and for the libraries it loads, so a package never carries a file that would not start on a clean Windows.
- **Updates:** an installed Thoron downloads only what changed in a release: from 158.0.8127.3010 to .6500 that was 31 MB instead of the 143 MB installer. A Thoron installed for every user of the PC is not updated by the browser, which never asks for administrator rights; the About page says that a newer release is out.
- **Quality:** every state of the About page's update line is checked in a running Thoron, from "Checking for updates" and the download's percentage to "Relaunch Thoron to finish updating", with a build that trusts only a test key.
- **Import:** open windows, tabs and tab groups from Firefox, with each tab's history and pinned tabs; Firefox's own pages stay behind (`tools/migrate/firefox_sessions.py`).
- **Quality:** Thoron's installer is checked on a clean Windows in Windows Sandbox: install, first start, an update while Thoron runs, uninstall, for one user and for every user of the PC, with the profile kept. Run from a read-only folder, the installer stops with code 109; run it from Downloads.
- **Releases:** one release can carry several builds of a version (AVX2 and SSE4), with one update manifest that names them all.
- **Releases:** a Linux release holds the `.deb` and the portable `.tar.xz` made from it, with the updater beside the program.
- **Releases:** a banner at the top of every release's notes, and a picture for links to the repository.
- **Quality:** a video check for H.264, HEVC, AV1 and VP9 up to 4K60 on each graphics adapter; on NVIDIA graphics Thoron decodes all of them in hardware and drops about as few frames as Chrome.
- **Ad blocking:** Thoron adblock's "Restore from file" takes uBlock Origin's own backup: your filters, lists, trusted sites, rules and changed settings come over.
- **Quality:** a tool that watches each of the browser's processes for one that keeps the processor busy; none did in an hour of heavy pages (upstream had a report of processes that climbed).
- **Updates:** before a release is published, the last release's own updater must have installed it.
- **Quality:** a check that passwords are offered, saved, encrypted, kept after a restart and filled in again, also one added by hand; it passes on Windows (upstream had reports of lost passwords).
- **Quality:** each release's debugging symbols are kept beside it, so a crash in a release can be read by function names.
- **Quality:** Speedometer 3, JetStream 2.1 and MotionMark measured against Thorium 156 and Chrome 157; an AVX-512 build is not measurably faster than the AVX2 one, so none ships for now.
- **Quality:** a check that a site does not crash its page; Discord's pages load without a crash on both builds (a crash was reported upstream).
- **Quality:** every release must pass an 8-hour memory test first; the first run of 158 used 2 MB per hour more at most, under what can be measured.
- **Install:** Thoron's elevation and tracing services have their own COM interface IDs, so a system-wide Thoron and Thorium never share a registration.
- **Install:** `ThoronSetup.exe`, one small installer for every release: it downloads the newest signed Thoron for your processor, checks it and installs it.
- **Updates:** a portable copy can update with a small delta instead of the whole package (about 2 % of it between two builds), checked file by file.
- **Updates:** a download that breaks goes on where it stopped, also after a restart; on a metered connection updates wait unless you ask for them; the menu offers the relaunch once an update is installed.
- **Updates:** going back to the version before asks for confirmation first, and can put the profile back as it was before the update, checked file by file.
- **Docs:** user guides in `docs/user/`: install, import, updates and rollback, portable passphrase; the wiki links them.
- **Portable:** a portable copy can update itself from the release's package: the new version is unpacked beside the old one and the next start runs it, settings kept (from the browser once releases are signed).
- **Updates:** the browser has its own updater: it checks the signed release on GitHub, downloads and checks the update, installs it and asks for a relaunch, with each step on the About page. It is switched on once releases are signed; until then it asks nothing.
- **Import:** tabs and tab groups from Chrome, Thorium and Thoron come over with their order, pinned tabs, group names, colours and collapsed state, and each tab's history (command line for now).
- **Portable:** the launcher refuses a package made for another kind of processor and says why, instead of starting a browser that cannot run.
- **Updates:** an old updater never applies a release it may not: it fetches the release's full package and hands the update to the updater inside it, after checking that updater's hash.

- **Ad blocking:** built-in `adblock-rust` engine ends ad and tracker requests before they leave the browser.
- **Ad blocking:** off by default; "Built-in ad blocking" on `chrome://flags/#thoron-native-adblock` turns it on or off.
- **Ad blocking:** ships a pre-compiled engine of the bundled filter lists and falls back to the lists if it is broken.
- **Ad blocking:** updates its filter lists at most every 4 days over HTTPS without cookies and refuses a bad update.
- **Ad blocking:** follows the per-site "Ads" setting, shown as "Ads and trackers" while the blocker is on.
- **Ad blocking:** address bar icon and bubble count the ads and trackers blocked on a page; nothing is stored or sent.
- **Ad blocking:** runs uBlock Origin's scriptlets before any page script and answers blocked requests with stand-ins.
- **Ad blocking:** hides page elements by specific, generic and procedural rules and supports `$removeparam` and `$csp`.
- **Ad blocking:** rechecks every redirect, stops blocked targets and strips the tracking parameters the lists name.
- **Ad blocking:** a link to a tracking redirector goes straight to its destination (`$urlskip`, 240 list rules).
- **Ad blocking:** switches off the browser features the lists name for ad targeting and fingerprinting (`$permissions`).
- **Ad blocking:** stops a request when the server's answer gives an ad server away (`$header`, 50 list rules).
- **Ad blocking:** rewrites tracking addresses that uBlock Origin's lists name (`$uritransform`).
- **Ad blocking:** hides ads inside page widgets' shadow trees, open or closed (`:shadow()`).
- **Ad blocking:** blocks files a server asks the browser to preload with "103 Early Hints".
- **Ad blocking:** the shield's bubble lists the sites blocked on the page.
- **Ad blocking:** a shield in the toolbar shows what was blocked on the page and opens a uBlock-style menu.
- **Ad blocking:** per-site switches in the menu: pop-ups, large media, no hiding, remote fonts, JavaScript.
- **Ad blocking:** element picker and zapper: pick an element, make a rule for it, or remove it for now.
- **Ad blocking:** `chrome://adblock` lists allowed sites and switches, and has a live logger of blocked requests.
- **Ad blocking:** `chrome://adblock` offers uBlock Origin's 62 optional lists: cookie notices, annoyances, regions.
- **Ad blocking:** blocked images and frames leave no empty boxes on the page.
- **Ad blocking:** pop-up and pop-under ads are blocked: the lists' 3,112 pop-up rules now work.
- **Ad blocking:** the menu's "no pop-ups" switch stops every window a site opens, as in uBlock Origin.
- **Ad blocking:** `chrome://adblock` has uBlock Origin's settings: the badge, privacy options (pre-fetching,
  hyperlink auditing, WebRTC, CSP reports), default behavior for every site, ignoring generic hide rules.
- **Ad blocking:** the menu shows the share of the page's requests blocked and the domains connected, as
  uBlock Origin's.
- **Ad blocking:** back up the ad blocking setup to a file, restore it from the file, or reset it to the
  defaults, on `chrome://adblock`.
- **Ad blocking:** "Block element..." in the page's right-click menu opens the picker on what was clicked.
- **Ad blocking:** the logger also shows requests let through, and makes Block and Allow rules from them.
- **Ad blocking:** switches for third-party scripts and frames, per site or for every site ("medium mode").
- **Ad blocking:** "My rules": uBlock Origin's dynamic filtering rules (block, allow, noop by site and host).
- **Ad blocking:** the menu's grid of rules for the page, as uBlock Origin's, with Save and Revert.
- **Ad blocking:** settings for list auto-update, the right-click item, the grid and the media size limit.
- **Ad blocking:** the logger's "Why?" names the rule and list that blocked a request or let it through.
- **Ad blocking:** My filters can be allowed what needs trust, as in uBlock Origin; import and export.
- **Ad blocking:** a page strict blocking stopped opens from the shield's menu, now or always.
- **Ad blocking:** uBlock Origin's keyboard shortcuts, set on the settings page.
- **Ad blocking:** its pages follow the browser's language: Spanish, French, German, Portuguese, Russian.
- **Ad blocking:** the address bar icon opens the menu; the picker offers every address an element loads.
- **Ad blocking:** the zapper lets a page scroll again after taking out what had locked it.
- **Ad blocking:** subscribe links of filter list sites add the list after asking, as in uBlock Origin.
- **Ad blocking:** context menu: "Subscribe to filter list..." and "Block element in frame...".
- **Ad blocking:** the logger can pause, clear, export and filter by type.
- **Ad blocking:** saving My filters names the lines that are not filters it can use.
- **Ad blocking:** import and export for My rules and for the allowed sites.
- **Ad blocking:** "Copy troubleshooting info" and a color-blind friendly menu, as in uBlock Origin.
- **Ad blocking:** "View" shows the rules of any list in use, with a find box.
- **Ad blocking:** each list updates as often as it says (its "Expires" line), as in uBlock Origin.
- **Ad blocking:** the logger's filter takes uBlock Origin's expressions and marks third-party requests.
- **Ad blocking:** My rules take uBlock Origin's switch lines, and their export writes them.
- **Ad blocking:** the menu's JavaScript switch covers the site's subdomains too, as in uBlock Origin.
- **Ad blocking:** a theme choice for the settings page and the menu: as the system, light or dark.
- **Ad blocking:** My rules take uBlock Origin's address rules (dynamic URL filtering).
- **Ad blocking:** the logger lists the hide rules that hid something on a page.
- **Ad blocking:** a large video or sound that was stopped gets a bar: click to load it.
- **Ad blocking:** My rules show what the menu changed for now, with Save and Revert.
- **Ad blocking:** context menu: "Temporarily allow large media elements".
- **Ad blocking:** the logger lists the scriptlets a page got and the procedural rules that acted.
- **Ad blocking:** HTML filtering, `##^responseheader()` and `$replace` for every page (in uBlock Origin only in Firefox).
- **Ad blocking:** cloud storage, as in uBlock Origin: the settings kept with the browser's own sync.
- **Ad blocking:** every HTML filter of the lists works, also those that depend on the page's structure.
- **Ad blocking:** an accent color, "Disable tooltips", "Storage used" and the logger's "Reload", as in uBlock Origin.
- **Ad blocking:** switch it off and on for every site at any time, with no relaunch: from its menu, its settings page or a shortcut, for good or for a while (5 minutes, an hour, until the browser closes).
- **Ad blocking:** the filter lists are looked for again as soon as the network is back, and after the computer wakes up.
- **Ad blocking:** the built-in blocker is on by default; a new profile no longer gets uBlock Origin, a profile that has it keeps it, and the menu says when both run.
- **Ad blocking:** fixed: a filter rule whose site was written as `.*` alone made the browser close on the pages it was checked for (found by fuzzing).
- **Ad blocking:** fixed: a filter rule nested about a thousand levels deep made the browser close when the list was read; such a line is now left out (found by fuzzing).
- **Ad blocking:** the blocker's own shield in the address bar, on every page, with the count of what it blocked; its menu opens from it, and holds the filter lists (switch, update now, add, remove).
- **Ad blocking:** fixed: the menu did not open again for 30 seconds after it had been closed.
- **Ad blocking:** the built-in blocker is now called Thoron adblock, in the browser and in the docs.
- **Ad blocking:** `chrome://adblock` sets where the shield is: the address bar, the toolbar next to it, or both.
- **Ad blocking:** the menu opens at once: its page is loaded ahead, and brought up to date before it shows.
- **Ad blocking:** pages that start while Thoron adblock loads (tabs opened again at start) wait for it, 4 s at most.
- **Ad blocking:** fixed: Google Docs kept disconnecting and reconnecting, and said "You have been signed out"; a blocked request the page's own scriptlet answers now gets that answer from the network too.
- **QA tools:** `adblock_fakes_check.py` checks that answer offline; the icon check checks where the shield is and how fast the menu opens.
- **Ad blocking:** fixed: the shield was drawn 2 px off the line of the icons next to it.
- **Ad blocking:** `chrome://adblock` sets the shield's position in the toolbar and in the address bar, with a preview.
- **Ad blocking:** the regional lists show their countries' flags and names, and those for your languages are suggested.
- **Ad blocking:** `chrome://adblock` finds a list, a country or a setting as you type.
- **QA tools:** `adblock_catalog_check.py`; the icon check measures the shield and checks each position.
- **Ad blocking:** Thoron adblock has its own shield: Thoron's T, filled teal while it blocks, with a slash or a pause where it does not.
- **Windows:** a Windows Security prompt (Windows Hello, the PIN) that opens behind the browser is brought to the front.
- **QA tools:** `windows_security_check.py` checks that with a stand-in window, off the screen.
- **Mail:** Thoron's own mail notifier: unread Gmail of every signed-in Google account in the toolbar, with notices of new mail and no password.
- **QA tools:** `mail_check.py` checks the notifier against a local stand-in for Gmail.
- **Ad blocking:** trackers hidden under a site's own name (CNAME cloaking) are found and blocked, as uBlock Origin does only in Firefox; "Uncloak canonical names" in `chrome://adblock` turns it off.
- **QA tools:** `adblock_cname_check.py` checks CNAME uncloaking offline.
- **Ad blocking:** Settings has "Thoron adblock" in its side menu, below "Extensions": it opens `chrome://adblock`.
- **QA tools:** `adblock_settings_link_check.py` checks that entry.
- **Ad blocking:** "Ads and trackers" in page info and Settings, the shield's bubble and "Block element..." speak Spanish, French, German, Portuguese and Russian.
- **QA tools:** `adblock_strings_check.py` checks those translations in each language.
- **Ad blocking:** the scriptlets and stand-ins can be updated between releases, only with a copy signed with Thoron's key (off until that key exists); `tools/release/adblock_resources.py` signs one.
- **QA tools:** `adblock_resources_check.py` checks signed scriptlet updates offline.
- **About:** `chrome://credits` lists Thorium, uBlock Origin's scriptlets, the filter lists Thoron ships and the patch sources, each with its licence.
- **QA tools:** `credits_check.py` checks those entries on the credits page.
- **Icons:** the shield and the envelope take the browser theme's colours; a count is in the icon's corner as an extension's badge (toolbar) or next to the icon (address bar), so the icon stays in view.
- **Icons:** the shield and the envelope are moved with the mouse: to another place of the toolbar, and before or after each other.
- **Mail:** Thoron M-Notifier only counts unless asked for more: a sound of its own for new mail (on), a notice (off) and the messages listed in the menu (off) are separate settings.
- **Mail, Ad blocking:** the M-Notifier's menu and Thoron adblock's pages take the browser theme's colours.
- **Ad blocking:** `chrome://adblock` is a dashboard with tabs (Overview, Settings, Filter lists, My filters, My rules, Sites, Logger, Backup), one search over everything, cards and switches in the browser's design.
- **Mail:** Thoron M-Notifier takes mailboxes by address and password (IMAP: Yahoo, iCloud, GMX, Gmail with an app password and others), so it is not limited to the Google accounts the browser is signed in to; the password is kept encrypted by the system.
- **Mail:** what of Gmail is counted is a setting: the whole inbox, only its Primary tab, or the inbox and spam.
- **Mail:** Thoron M-Notifier has its own page (accounts, settings) and a backup of mailboxes and settings: as JSON, or sealed with a passphrase.
- **QA tools:** `mail_imap_check.py` checks mailboxes by password and the backup against a local stand-in mail server.
- **Release tools:** `release.py prepare --manifest-key` builds and signs the update manifest from the packages it wrote; without the key it makes none.
- **Release tools:** `release.py publish` makes no draft of a release whose update manifest is missing, unsigned, changed or names other files.
- **Release tools:** `release.py prepare --security --highlights` writes the security fixes and a hand-written opening into the release notes.
- **Release tools:** `release.py prepare --adblock-key` signs Thoron adblock's scriptlets and stand-ins with a release.
- **Install:** a Windows portable package: unpack `ThoronPortable`, start `Thoron.exe`; the profile stays in the folder, nothing is installed. No console window, and it starts from any folder, even one with `%TEMP%` in its name.
- **Release tools:** `portable.py` makes the portable folder and a reproducible `.zip`; it refuses a build that fails the package audit or holds profile data.
- **QA tools:** `portable_check.py` starts the portable package for real from folders with spaces, non-Latin names and `& % !`, moved, and from a drive root.
- **Docs:** `docs/release/PORTABLE.md`: the portable package, its launcher, what it leaves on a PC and what is not there yet.
- **Privacy:** `docs/security/NETWORK.md` lists what a fresh Thoron 158 profile contacts request by request: who asks, when, and how to switch it off.
- **Privacy:** `docs/security/NETWORK_REDUCTION.md`: the work order for removing the Google contacts a fresh profile does not need, each with its cause and a tested stop.
- **QA tools:** `netlog_hosts.py` names the caller, time and answer of every request and fails when a host that must stay away is contacted.
- **QA tools:** `mail_signin_check.py` checks that Thoron M-Notifier asks Gmail with a Google sign-in in the profile and not without.
- **Mail:** Thoron M-Notifier reads X-notifier's file of accounts (`chrome.xn`, with its passphrase) and keeps the Google accounts in a list, their passwords encrypted by the system.
- **Mail:** the list shows which Google accounts are counted; "Sign in" opens Google's page with the address filled in, "Copy password" puts the kept password on the clipboard.
- **Mail:** the M-Notifier's backup holds the list of Google accounts.
- **Mail:** put Thoron M-Notifier's accounts in your own order: drag them, or use their arrows (Alt and an arrow key). The menu follows it, and the backup keeps it.
- **Mail:** edit a mailbox (address, password, server) and an account of your list (address, name, password); an empty password keeps the one there is, and a new one is signed in to before it is kept.
- **QA tools:** `mail_manage_check.py` checks the M-Notifier's order, its editing and the backup saved into a file, offline.
- **Mail:** Thoron M-Notifier's own page has tabs (Accounts, Alerts and sounds, Counting, Display, Backup) and one list of every account, each shown once with its counts; the menu's Settings button opens it, and the menu shows an account by the name your list gives it.
- **Mail:** ten new sounds for new mail, made by Thoron itself (no recordings, nothing to license), beside Windows' own: hear each before choosing, set the volume, and give an account its own sound or none.
- **Mail:** smart quiet: no sound while a full-screen program, a game or a presentation runs, none while that inbox is the tab in front of you, and quiet hours that hold notices too.
- **QA tools:** `mail_settings_check.py` checks the M-Notifier's tabs, its Settings button, the one list of accounts, the sounds and the quiet rules, offline.
- **QA tools:** `mail_xn_check.py` and `xn_file.py` check the reading of X-notifier's file with made-up accounts.
- **Updates:** the core of Thoron's own updater: it checks a signed update manifest before reading it and refuses a forged, older, expired or malformed one (`components/thoron_update`, tested against the reference tool).
- **Updates:** a downloaded package is used only when its size and SHA-256 are the manifest's; a smaller delta is tried first and the full package is the fallback.
- **Updates:** the updater chooses the build for the processor (AVX2, SSE4, ARM64) by itself.
- **Updates:** a new version is put in place beside the old one and switched to in one step, so a copy that is stopped halfway still starts; the version before is kept for a rollback.
- **Updates:** a snapshot of what matters in every profile (bookmarks, passwords, history, cookies, open tabs), verified and checked by SQLite, for a rollback; the last two are kept.
- **Updates:** `thoron_update.exe` shows, applies and rolls back versions and checks a release; the update modes auto, notify and off.
- **Updates:** signing-key rotation: the old key signs a statement that introduces the new one.
- **Portable:** `Thoron.exe`, the portable launcher; it runs on every x64 processor and says when the build is not made for this one.
- **Release:** `release.py prepare` refuses a release whose benchmark regressed against the baseline and is not explained.
- **QA tools:** `portable_launcher_check.py` checks the launcher and an update and rollback of a portable copy from awkward folders and a drive root.
- **Performance:** baselines of Thoron 158, Thorium 156 and Chrome 157 in `docs/perf/`.
- **Release:** the notes of every release carry the summary of the upstream audit.
- **Import:** `chrome_passwords.py` guides Chrome's password export into Thoron and overwrites and deletes the file afterwards.
- **Import:** every import writes a report of what came over, by count, without any value.
- **Import:** `detect.py` finds the Chromium-family browsers of the current user and their profiles.
- **QA tools:** `cookie_persistence_check.py` checks that cookies and site storage survive a restart and an update.
- **QA tools:** `identity_check.py` reads a build and its installer for every "Thorium" a person can still see.
- **Legal:** each of the 6 patches without a licence has a written decision; 5 are carried out.
- **Legal:** `unlicensed_patches.py check` fails when a patch without a licence is not withheld from `source/` or has no decision.
- **QA tools:** `adblock_hosts_check.py` checks that a list line that only names a host stops that host; `glic_check.py` that no Gemini component is loaded and Settings has no AI page.
- **QA tools:** `language_detect_check.py` checks that a page's language is found with no downloaded model.
- **Security:** `docs/security/UPSTREAM_AUDIT_M158.md` reviews every finding in upstream's 18 commits behind the 158 series.
- **Security:** `audit_diff` also reports extension-install, sandbox, encryption and installer changes, new flags and CI workflows.
- **Security:** `patch_delta.py` tells a refreshed upstream patch from one that changes what it does.
- **Security:** `docs/security/SAFE_BROWSING.md`: what stops phishing and malware pages today, what is left without Google's API keys, the choice and its work order.
- **QA tools:** `safe_browsing_check.py` (online) opens Google's phishing and malware test pages and says what stopped each.
- **Release:** `release.py prepare` refuses a Thoron version that is not the next one after the newest release tag; `version.py next` prints it.
- **Release:** `prepare` refuses a build record without the source tag, its commit and the Chromium tag, and a build tree without the GPL text.
- **Release:** every release holds the portable `.zip` and a licence bundle with the GPL text, both in `SHA256SUMS`; the manifest names the portable package.
- **Release:** `prepare` refuses a contributor list, `CREDITS.md` or `NOTICE` that is out of date, and never rewrites them.
- **Release:** `prepare` lints the wiki pages; `publish` prints the command that publishes them and never runs it.
- **Docs:** `check_docs` checks the short form of `CHANGELOG.md` and the links between wiki pages.
- **Release tools:** `tools/update/manifest.py` builds and checks the update manifest, schema 1; the format is in `docs/update/MANIFEST.md`.
- **Release tools:** `manifest.py sign` signs the update manifest with Thoron's Ed25519 key; `verify` refuses a change of any bit.
- **Security:** `docs/security/THREAT_MODEL.md` lists the threats to the updater, the import and portable encryption, each with its mitigation and test.
- **Security:** `docs/security/SECURITY_RELEASES.md` is the runbook for a security release: what to watch, triage, fast track, checks, checklist.
- **Docs:** `docs/qa/CRASH_TRIAGE.md` says where crash dumps are, how to read one, and that a dump never leaves the PC; publishing symbols is recommended.
- **Docs:** `docs/qa/ARM_BETA_CHECKLIST.md` and the "ARM64 beta report" issue form tell ARM testers what to run and report, with nothing personal.
- **QA tools:** `soak.py` opens and closes tabs for hours and fails when the browser's settled memory keeps growing.
- **QA tools:** `sandbox_check.py` proves from Windows itself that the sandbox is on, with a `--no-sandbox` control.
- **QA tools:** `widevine_check.py` (online) checks that Widevine is not shipped and is fetched and works when a page needs it.
- **Mail:** the mail notifier is now Thoron M-Notifier: next to the address bar or in it, where you choose.
- **Mail:** Thoron M-Notifier counts new mail since you last opened the account's inbox, and never spam; it has its own settings (what it counts, how often, notices and their sound, where mail opens, which accounts).
- **QA tools:** `mail_place_check.py` checks where the M-Notifier's envelope is and what it says.
- **QA tools:** `thoron_adblock_engine_fuzzer`, coverage-guided fuzzing of the ad blocking engine with libFuzzer; `adblock_breakage.py` measures pages beyond the home page and load times on the real network; `adblock_handover_check.py` checks the built-in blocker on by default and the hand-over from uBlock Origin.
- **Version:** Thoron has its own version, 0.1.1, on the About page, `chrome://version` and in Windows.
- **Ad blocking:** checks worker and service worker scripts and imports, and blocks WebSockets to hosts the lists block.
- **Ad blocking:** settings page `chrome://adblock`: lists on and off, add a list by address, your own rules.
- **Ad blocking:** every change on that page is in use at once and survives a restart and a browser update.
- **UI:** About page names the Chromium version the build is based on, shows the disclaimer and links to release notes.
- **Brand:** the UI, all translations and `chrome://version` carry the Thoron name, logo and wordmark.
- **Brand:** icon pipeline builds every PNG size, the `.ico` and the tile icons from the logo SVG (CC BY 4.0).
- **Privacy:** release build settings turn off Google's RLZ tracking and the DRM storage ID and set no API keys of their own (the keys an upstream patch compiles in are a separate, open question).
- **Privacy:** `docs/security/NETWORK.md` lists the hosts a fresh profile contacts and what Thoron does about each.
- **Security:** `tools/audit` checks upstream merges and releases with `audit_diff`, `crx_id` and `compare_release`.
- **Install:** Thoron installs next to Thorium on Windows with its own folder, profile, registry key and app ID.
- **Install:** Linux identity is in code (program `thoron`, package `thoron-browser`, own profile); not yet built.
- **Install:** `import_profile.py` brings a Thorium profile into Thoron by a verified copy, never a move.
- **Build:** patch series is rebased to Chromium 158.0.8127.30; Global Privacy Control uses Chromium's own code.
- **Build:** reproduces upstream's Chromium 156.0.8078.28 build on Windows and Linux, without bundled Widevine.
- **Build:** Manifest V2 extensions still work on Chromium 158.
- **Build:** the browser's patch series is in `source/` as an overlay on a pinned upstream commit, with a tree hash.
- **Build:** `source_tree.py` exports, verifies and rebuilds that tree; files that may not be published are withheld.
- **Build:** `pipeline.py` preflights a build and stops on a rejected patch; `BUILDINFO.json` keeps no personal paths.
- **Build:** `smoke.py` tests a build on a throwaway profile and proves that the renderer sandbox is in force.
- **Build:** `wslconfig.py` raises WSL memory and swap for a Linux build and restores the original file byte for byte.
- **Build:** `rebase_report.py` reports how a patch series applies to a newer Chromium without touching the checkout.
- **Legal:** every patch names its origin, author and licence; `patch_headers.py lint` rejects one that does not.
- **Legal:** patch licence inventory covers every patch: none unknown, 6 need the author's permission or a rewrite.
- **Legal:** `CREDITS.md` and `NOTICE` carry upstream credits and per-component licences; a tool lists contributors.
- **Release tools:** `release.py` checks, names, checksums and signs a build and publishes only as a signed draft.
- **Release tools:** `changelog.py` writes release notes from git and local files and credits upstream authors.
- **Release tools:** `package_audit.py` rejects a package with Widevine, Thorium-named files or upstream-only extras.
- **Release tools:** `version.py` sets build numbers: Chromium's version with the last part as `patch x 100 + rebuild`.
- **Release tools:** `version.py rebuild` moves a build tree to the next rebuild of the same Chromium, never back.
- **Release tools:** `version.py thoron` sets Thoron's own version; `check --new-thoron` refuses one not higher.
- **QA tools:** `profile_check.py` and `profile_rehearsal.py` verify on a copy that an update keeps a profile 1:1.
- **QA tools:** `bench.py` measures start-up time, memory and idle CPU offline on throwaway profiles.
- **QA tools:** `adblock_proof.py`, `adblock_breakage.py` and `mv2_check.py` compare blocking with uBlock Origin.
- **QA tools:** offline checks cover filter syntax, redirects, workers, hide rules, the site switch and list updates.
- **QA tools:** `adblock_settings_check.py` works the settings page like a person, offline, in 14 steps.
- **QA tools:** `adblock_urlskip_check.py` checks `$urlskip` offline with real rules of the lists.
- **QA tools:** `adblock_header_check.py` checks `$header` offline with real rules of the lists.
- **QA tools:** `adblock_uritransform_check.py` and `adblock_earlyhints_check.py` check those offline.
- **QA tools:** `profile_rehearsal.py --minimized` keeps the rehearsal copy out of the way.
- **QA tools:** `profile_rehearsal.py --browser-log` keeps the new build's own log of a rehearsal that failed, to find out why.
- **QA tools:** `adblock_power_check.py` switches the blocker off and on every way it can be, offline.
- **QA tools:** `adblock_live_update_check.py` updates every filter list from its real server, online, and switches,
  adds and removes lists in the menu with the real servers.
- **QA tools:** `adblock_menu_check.py` drives the menu, its switches, the picker and the zapper offline.
- **QA tools:** `fuzz_lists` feeds changed filter list lines to the engine to check that list reading survives any text.
- **Docs:** README, `ROADMAP.md`, `SECURITY.md` and `CONTRIBUTING.md` describe Thoron; designs live in `docs/design/`.
- **Docs:** build guides cover Windows 11 and Linux with measured build times; `thoron-build win-env` prepares a build window.
- **Docs:** `check_docs.py` checks the docs for broken links, house style and private data.
- **Docs:** release program: Thoron versions from 0.1.1, GitHub releases, self-update, one installer, first run.
- **Docs:** the project wiki is written in `docs/wiki/` and published by `publish_wiki.py`.

### Changed
- **Release:** `thoron-release release prepare` takes any Thoron version higher than the newest release tag (at least 0.1.1 when there is none) and refuses a lower, equal or zero-padded one. Every finished stage raises the version, so a release may skip numbers; the first release is 0.1.5.
- **QA tools:** `thoron-qa sandbox-install-check` has a file types step: after the install each of SHTML, XHTML, MHTML, SVG and WebP must have its own ProgID with its icon in thoron.exe and be offered for its type, and after the uninstall none of it may be left. The 0.1.3 installer passes it per user and for every user.
- **New icon (Thoron 0.1.3):** in build 159.0.8154.3403 Thoron's icon is the "Indigo Vortex": the same three turning blades and core in a deeper indigo, grown to the edge of the icon's square, so it is larger and clearer on the taskbar, the Start menu, the desktop and in tabs. Every place that showed the violet logo shows it: the program, installer and document icons, the Windows tiles, the Linux icons, the About and new tab pages, the page headers, and the social preview and release banner, now in indigo too.
- **QA:** the Chrome passwords Sandbox check records what UI Automation sees of each Thoron window's page, while the window the guide opened is covered by Chrome's and once it is uncovered, and fails when that window, uncovered and brought to the front, shows no page, or when it opens none. A window that opens covered shows its page only once uncovered, as in Chrome (P5.84).
- **Release tools:** the portable package audit is about three times as fast (0.1.1's `.zip`: 2.5 times as fast as the Python tool, where it was 2 times slower): each file of a `.zip` is checked with zlib-rs first, and only a file that fails is read again the exact way, so damaged packages are still reported in Python's words.
- **Tools:** `thoron-docs check` also fails when ROADMAP.md's "Last updated" date is older than its newest dated task note, so the README's "roadmap updated" date cannot fall behind.
- **Tools:** `thoron-docs check` works out a file's shown path only when the file has a problem to show, so checking every document takes 181 ms instead of 298 ms; the output is the same.
- **About page (Thoron 0.1.2):** in build 159.0.8154.3402, while no release with update information is published, the page says Thoron is up to date instead of "could not update ... (the server answered 404)". A copy that has received update information before still reports a missing one as an error. Every update line is rewritten in plain words with what to do next (check the connection, try again later, check the date and time), a failed look shows a **Check again** button, and its "Learn more" link opens Thoron's own help on the wiki instead of Google's.
- **QA tools:** they read and write JSON as the Python checks did (whole numbers of any length, lone surrogates, NaN and Infinity, nesting as deep as Python reads) and no longer use serde_json; inside Windows Sandbox they read what the scripts gave ConvertFrom-Json as Windows PowerShell 5.1 read it. The test servers open their sockets as Python's servers did, and the Linux update check's stand-in for github.com runs on the shared test server.
- **QA tools:** each Windows Sandbox check writes its Sandbox configuration with its own command for the program inside; no tool writes PowerShell command text any more. Every configuration is the same as before, byte for byte (all 19 pinned by a test).
- **Tools:** the help texts, headers and comments of the Rust tools, and the threat model and the build and portable notes, name the Rust programs (`thoron-qa bench`, `thoron-release release prepare`) where they named the Python files they came from. Every command's own help prints as before, and the old script name still works as a command. Upstream's and Chromium's Python, test data and dated notes keep their names.
- **Tools:** the last known differences from the Python tools are closed: one exact `int()` for every tool at any size, Windows file errors worded as the C runtime words them, folder walks that enter junctions as Python 3.12 does, the test servers report a failed request as Python's did, and the browser checks keep command-line arguments that are not valid Unicode.
- **Tools:** no tool starts PowerShell on the PC any more: the program rename reads and writes shortcuts through Windows' shortcut interface (names in any language now kept, where PowerShell lost them), and the checks that list running programs ask WMI directly.
- **Tools:** what the Rust tools copy of Python's own behaviour is in one place each: urlsplit and parse_qs, Python's sort for floats and exact number comparisons, max and min, dates, exit codes and OS error texts, folder making, rglob and path order; the QA checks share thoron-qa's helpers.
- **QA tools:** ten Windows Sandbox checks no longer run PowerShell inside the Sandbox (native messaging, SSE4 under SDE, policy netlog, portable drive, portable traces, ThoronSetup, the import guide, the portable passphrase, SmartScreen, the first run, the Chrome and Firefox import, the extensions import, the open tabs import, Vivaldi and Opera, Settings' import, the installed-update check, the user guides check and the installer check): the Sandbox starts `thoron-qa-sandbox-inside` (`thoron-sandbox-sse4-sde-inside` for SSE4), copied in from `--tools`, which takes the same steps, so no Sandbox check runs PowerShell any more; the browser update check reads an installer's version from its version resource instead of asking PowerShell. Each was run in a real Sandbox. The first run, extensions, open tabs and Settings' import checks wait for their page or dialog to load before using it.
- **Tools:** every tool of the repository is a Rust program now, with the same commands, output and files as the Python one it replaced, and none needs Python: the import guide (`thoron-detect`, `thoron-import-profile`, `thoron-sessions`, `thoron-firefox-sessions`, `thoron-chrome-passwords`), the portable takeover, the release and update tools (`thoron-release`, `thoron-update-manifest`, `thoron-key-ceremony`), the build, audit, docs and licence tools (upstream's `setup.py` too, as `thoron-build setup`), and the QA checks, which reach UI Automation and Windows' signature check through Windows' own interfaces instead of PowerShell. The profile import is about twice as fast. The checks workflow runs on Rust alone; Chromium's own build still uses Python.
- **Docs:** the guides agree with each other and with what is built: profile snapshots and rollback (a portable copy's command line today), each filter list's own update schedule, Safe Browsing without a key, and the scope of the first release (Windows x64).
- **Repository:** bug reports and ideas are GitHub forms that ask for the version, the system and the steps, and remind not to attach anything from a profile.
- **Brand:** the 16, 24 and 32 px icons have a wider white ring and a clearer core, so the logo stays sharp in tabs, the taskbar and the address bar.
- **Docs:** a new README, with the features, the download files, how to verify them and the platforms, and a roadmap list without symbols.
- **Docs:** the wiki's ad blocking, mail notifier and home pages and the user guides say things in plain sentences instead of lists of bold headings; the design, security, update and QA documents no longer open list items with bold labels.
- **Release:** the performance gate's baseline is the installed build measured the new way, and the gate takes how far a measure's series medians spread as its noise, which outliers of single runs no longer inflate.
- **QA tools:** the benchmark measures start-up 30 times a series (`--startup-runs`), because single starts vary by about 5 % and the median of 5 did not hold within 3 %.
- **QA tools:** start-up is measured on a copy of a profile that one earlier start made, as a returning person's is; a new empty profile added about 280 ms of disk work and most of the spread.
- **WebGL without a GPU:** on a computer without a usable graphics driver (a virtual machine, for one) WebGL is off, as in Chromium 159, which no longer falls back to software rendering by itself. Start Thoron with `--enable-unsafe-swiftshader` to have it.
- **Chromium 159:** the patch series moved to Chromium 159.0.8154.13 (stable since 2026-11-18), with every decision in `docs/build/M159_REBASE.md`.
- **Updates:** updating a Thoron installed for every user of the PC while it runs no longer just ends it: Thoron is first asked to save the tabs of every window and its data and to close, as when you sign out of Windows.

- **QA tools:** `bench.py` measures one warm-up run first and drops it.
- **QA tools:** `bench.py` counts idle CPU as repeatable when its runs are within 0.1 points of each other; at about 0.1 % of the processor, 3 % of it was too small to measure.
- **Brand:** translations name Thoron in every form of the name, not only the bare word.
- **Brand:** the installer asks "Do you want to install Thoron?"; flags, version and URLs pages name Thoron.
- **Brand:** the flags page shows Thoron's logo, the settings pages' dark header a white Thoron mark.
- **UI:** internal pages read chrome:// in the address bar again; a typed thorium:// still opens.
- **About:** chrome://credits begins "Thoron is based on Thorium and Chromium", each with its source link.
- **Install:** the log files are thoron_debug.log and thoron_installer.log.
- **Media:** AC-3 and E-AC-3 sound is decoded by Thoron's own lines; the old patch, whose author publishes no licence, is gone.
- **Release:** `release.py prepare` refuses a release while a patch without a licence is in the series.
- **Privacy:** Chromium's Gemini plumbing is off: its "Gemini in Chrome" component is not loaded and Settings has no Google AI page; the switch `Glic` brings it back.
- **Mail:** up to 30 Google accounts are counted; Thoron M-Notifier stopped after 10.
- **Mail:** a Gmail address written another way (dots, capitals, `googlemail.com`) is the same account.
- **Privacy:** a profile nobody signed in to Google with no longer contacts Google's optimization guide, sign-in check, time service or search engine at start.
- **Privacy:** the New Tab page's Google bar and doodle, suggestions fetched ahead and the "AI Mode" question are asked for only while somebody is signed in to Google.
- **Mail:** Thoron M-Notifier looks at Gmail only while somebody is signed in to Google in the profile; other mailboxes are looked at as before.
- **Privacy:** a page's language is found by the built-in detector; no model is downloaded for it.
- **Privacy:** the list of Google's on-device AI models is fetched only once on-device AI is switched on.
- **Security:** client-side phishing detection, which needs a model from Google's optimization guide, is off; Safe Browsing's lists and Thoron adblock's lists work as before.
- **Release:** release notes take Thoron's changes from `CHANGELOG.md` and name the source tag, its commit and the Chromium tag.
- **Release:** the draft's tag is put on the commit the build was made from.
- **Build:** `BUILDINFO.json` names the source tag and the Chromium tag.
- **Ad blocking:** the built-in blocker is to replace uBlock Origin; an installed uBlock Origin is never touched.
- **Brand:** new icon "Vortex", three turning violet blades around a core, replaces "Radiant Core" everywhere.
- **Install:** the Windows program file is now `thoron.exe` and the installer `thoron_<variant>_mini_installer.exe`.
- **Install:** Thoron no longer shares Thorium's `App Paths` entry; `exe_rename.py` moves an older install over.
- **Build:** work order is Windows first; the Linux build tasks are deferred and Ubuntu stays a target platform.
- **Legal:** more patch sources and tools are credited, and `NOTICE` states that no patent licence is granted.
- **Repository:** renamed to `KuchiSofts/thoron` (old links redirect); the Thorium README moves to `docs/upstream/`.
- **Docs:** the new README has the logo, badges and a roadmap section generated from `ROADMAP.md`.
- **Docs:** house style allows only the plain hyphen; `check_docs` enforces it and validates heading anchors in links.
- **Docs:** README and `SECURITY.md` separate what is in place from what is planned; the design background is neutral.
- **Docs:** this changelog is now one line per change; the roadmap opens with the road to Thoron 0.1.1.
- **Repository:** merged branches are gone and delete themselves; `main` cannot be force-pushed or deleted.
- **Repository:** every push runs the tests and linters and verifies the browser source against upstream.

### Fixed
- **QA tools:** the SmartScreen Windows Sandbox check also presses Run anyway when Windows shows its warning already open (no More info link; Run anyway is the first of its two buttons: the left one, or the right one on a Windows in a right-to-left language), and the user guides check no longer waits 300 s for an uninstall that never started: Enter is pressed again while Thoron's uninstall question stays open, then its Uninstall button; the results say which one closed it, and a question that stays open is reported at once (ROADMAP P5.85, P5.86).
- **About page (Thoron 0.1.2):** the disclaimer read "based on Thorium by Alex313031 and Thorium by The Thorium Authors": the renaming of the string files had changed its "Chromium". The identity step now puts the text back, as it does for "Based on Chromium".
- **QA tools:** the Linux apt repository and portable lock checks report a broken probe result as their Python versions did: a result of the wrong shape ends the check with Python's error and exit 1, where the Rust checks could report PASSED.
- **QA tools:** the site crash check no longer reports a page as fine when the page gives back an answer of an unexpected type; it ends as the Python check did.
- **QA tools:** on Windows a browser or other program that a Rust check leaves running no longer keeps the check's output open. A program the check starts gets only the standard handles named for it, as with Python's `subprocess`. Before, a script that read a check's output waited until that browser ended (5 minutes in the side-by-side runs, for ever with a real Thoron).
- **QA tools:** every check reads what a page, the ad blocker's menu, a probe or the browser answers as its Python version did, with Python's errors: an answer of the wrong type ends the check with the Python check's verdict or error, where the Rust check could pass it or name another problem. The proceed and trust checks accept only a real true or false, as Python's `is` did, and step lines show values as Python printed them. A DevTools error is shown as Python's `str()` showed it, a check that finds no tab says `StopIteration` as Python did, and the profile check takes extension settings given as a list of pairs, as Python's `dict.update` does, where the Rust check refused them.
- **QA tools:** the Linux settings import and dark mode checks, and the ad blocker's strict page and list viewer checks, test what a page or probe gave the way Python did: an address is found in a list only as a whole item, not as part of a longer one, and a text is shown without quotes.
- **QA tools:** the Windows Sandbox checks read every value the way Windows PowerShell 5.1 read it (a number like 1.50 keeps its digits; keys that differ only in case and numbers past a double are refused with PowerShell's words) and send DevTools messages exactly as the scripts sent them.
- **QA tools:** a benchmark series with no runs is refused with Python's exact words.
- **Release:** an update manifest holding NaN is refused with Python's exact words.
- **Import:** `thoron-sessions` and `thoron-firefox-sessions` end exactly as the Python tools did when Local State holds text Python could not write: the last line of its error, exit 1, Local State unchanged.
- **QA tools:** the test servers report a failed write as Python's servers did, and the update checks name a folder that is not Unicode as Python did, not with U+FFFD.
- **QA tools:** the browser update check's stand-in update server, its sign-in proxy and the drive of the installed copy stop where the Python check raised (a file that cannot be read or written, a broken sign-in message, a lost connection), with Python's words, where they went on.
- **Program rename:** `thoron-exe-rename` retargets taskbar pins too, as its guide said; the shortcuts in the hidden `User Pinned` folder were never reached before.
- **QA tools:** the native messaging Sandbox check waits until its test page can send a native message before asking the hosts, and reports a question that failed instead of reading it as no answers (it could fail on a fast PC).
- **Import:** a portable copy that takes over an upstream Thorium portable folder never writes the unprotected key to its drive, and a failed import of open tabs puts Thoron's own session back.
- **Checks:** the ad blocking backup check stopped as its Python did where it could pass by mistake.
- **Release:** a minisign key inside the repository, the build tree or the release folder is refused before anything is packaged, as the other keys already were.
- **Import:** the import report said no database of the copy could be read when the destination's path held a `#` (such as `Backup #1`); it counts them now.
- **Import:** the Chrome passwords guide wipes the exported file however it ends (an error, Ctrl+C, a program that does not start), and only touches copies of that file, never other files with a similar name.
- **Release tools:** the speed check of a release no longer lets idle CPU rise from zero unnoticed, and refuses a benchmark measured another way than its baseline.
- **Release tools:** security lines of the release notes are never folded away.
- **Portable:** the launcher now builds for ARM64; it used processor checks that exist only on x64.
- **Docs:** `CREDITS.md` and `SECURITY.md` no longer say a release bundles uBlock Origin (Thoron adblock replaced it) or that Thoron adblock and the portable passphrase are in development.
- **Docs:** the update guide said no build had the release key and portable copies did not update themselves; it now says what is true (the key is in every build since 159.0.8154.1300, and both kinds of copies update themselves once releases are out).
- **Portable:** on a write-protected USB drive that already holds its profile, the launcher now says so and starts nothing; before, Thoron ended at once without a word. Launchers started together, as with Open with on several files, no longer take each other's check for a write-protected drive.
- **QA tools:** the benchmark's browsers no longer wait for Windows' automatic proxy detection, which added about 400 ms to every start in 2 minutes of every 7.
- **QA tools:** the start-up benchmark timed starts with a clock that moves only every 15.6 ms on Windows (5 % of a start); it now uses the fine one.
- **Import:** the Chrome passwords guide opened Chrome and Thoron on their New Tab page, because a browser opens no `chrome://` page for another program; it now opens them and says which address to type.
- **About page:** it read "Based on Thoron 159.0.8154.34"; it says "Based on Chromium" again (upstream's string step and the renaming to Thoron had both reached that line), and a release is refused when it does not.
- **Updates:** before the first release, the About page said the manifest "could not be fetched (ERR_HTTP_RESPONSE_CODE_FAILURE)"; it now says that no release has been published at the update address yet. Still an error, never "up to date".
- **Portable passphrase (Windows):** a recovery key typed into the unlock window was left in memory as an unwiped copy; it is now read from memory that is wiped, and the field is overwritten and kept from input methods and text services. A new check searches the whole browser process for the passphrase and the recovery key after unlocking: nowhere.
- **Updates on Linux:** a release lists, for Linux copies that update themselves, a `.zip` of the new version (`-update.zip`). It listed the `.tar.xz`, which the browser's updater cannot open, so every Linux update would have stopped with "the installer of the release failed".
- **Thoron adblock:** the Settings note on restoring uBlock Origin's own backup is translated (Spanish, French, German, Portuguese, Russian).
- **From Thorium:** the extensions menu's scrollbar, and HEVC video whose color space Chromium cannot manage is refused instead of played wrongly.
- **Sessions:** a damaged session file could keep Thoron busy for minutes while it read the tabs to restore (Chromium's reader went on after its reads had failed); it now stops at the first one.
- **Linux:** an update of a portable copy did not start the new version's updater: files the updater writes (its own copy, files made from a delta, files unpacked from a package) were made without the right to run them. Programs among them now keep it.
- **Linux:** the updater's command line built on Windows only (it set a Windows-only launch option everywhere); the `.deb` lacked the copyright file Debian asks for and named its changelog wrongly; copying a Thorium profile into Thoron on Linux stopped at the browser's own lock links.
- **Portable:** a portable copy leaves nothing in the PC's registry any more (no usage statistics choice, metrics id backup, beacons, clean-exit mark or settings checksums), and one moved to another PC keeps its home page, startup pages and search engine instead of having them reset.
- **QA tools:** the benchmark waits until the browser has written its DevTools port file; reading it while it was being written stopped a run on Windows.
- **Checks:** the repository's checks install the one Python package the signing tests use, and three import tests no longer fail when the temporary folder has a short (8.3) name, as on GitHub's machines.
- **QA tools:** the profile check no longer calls the cookies that had already expired a loss: a rehearsal on a copy of an older backup saw them go at the start and stopped the update.
- **Mail:** "Save a backup..." of Thoron M-Notifier could leave an empty file; the browser now writes the backup itself and reads it back, and says so when a folder does not take it.
- **Name:** the build on Chromium 158.0.8127.65 called itself Chromium in most menus and pages, including "Chromium is up to date" on the About page; it is named Thoron again, and a release is refused when its strings do not name Thoron.

- **Tools:** the release script finds 7-Zip in the Chromium tree by itself and names a program it cannot find.
- **Import:** a damaged or crafted bookmarks file or browser list from another browser no longer stops the import report or the search for browsers; it is counted as unreadable.
- **Tools:** the release script finds the installer under the name the build gives it; it looked for a name the 158 build no longer writes.
- **Tools:** the Widevine check plays a protected test stream again; the public demo page it used had changed.
- **Tools:** the benchmark tool starts again as a script; a test now starts every tool that way.
- **Ad blocking:** a list line that only names a host, or a hosts file's line, stops that host, as in uBlock Origin; lists written that way stopped no page.
- **Tools:** the profile rehearsal also sees a profile written a moment ago when the drive's clock runs ahead.
- **Ad blocking:** ads in frames are blocked; a frame's own document was loaded without being checked.
- **Ad blocking:** on a new profile, switches and settings changed before the first list update are kept.
- **Ad blocking:** the menu shows the count blocked on the page in full size again.
- **Ad blocking:** rules for one request method (`method=post`) now apply; every request was checked as a GET.
- **Build:** two small patches fix the Chromium 158 build (FFmpeg duplicate sources, a Rust compiler flag).
- **Build:** `rebase_report.py` no longer reports a patch that changes an upstream overlay file as rejected.
- **QA tools:** `profile_check.py` no longer reports lost tabs for a profile that does not continue where it left off.
- **Docs:** links broken by the house style cleanup work again.

### Removed
- **Google API keys (Thoron 0.1.4):** in build 159.0.8154.3404 Thoron no longer carries the Google API keys and sign-in credentials upstream compiled in, which belong to Google and other projects. Google sign-in and sync, Google's translation and Google's Safe Browsing are off; Thoron adblock's phishing list protects against harmful pages, and everything else works as before.
- **Build:** in Thoron 0.1.4 the 36 build option lines from an author who publishes no licence are out of the build configuration, so every patch of the series has a licence and the whole browser source is published in `source/` (nothing is withheld).
- **QA tools:** code nothing called after the Sandbox checks moved to Rust (the Sandbox script writer, two benchmark wrappers, a window text reader).

- **Privacy:** the first start no longer opens Thorium's website.
- **Build:** three patches whose author publishes no licence and that Thoron does not need; a part of a fourth.
- **UI:** Thorium's hidden `chrome://eggs` and `chrome://robot` pages are gone; `chrome://authors` stays.
- **Install:** the installer no longer ships Thorium-named files or content shell entries.
- **Build:** Android-only patches are not carried over to the Chromium 158 series.
- **Repository:** the unused copy of the upstream Thorium M138 tree and the Sponsor button are gone; credits stay.

### Security
- **Thoron adblock (Thoron 0.1.5):** in build 159.0.8154.3405 Thoron adblock blocks Google's Safe Browsing test pages for phishing and malware (`testsafebrowsing.appspot.com/s/phishing.html` and `/s/malware.html`) with two rules of its own, whatever lists are switched on. Thoron has no Google keys since 0.1.4, so these pages show that a build stops a harmful page without Google. The rest of that site still opens.
- **Tools:** every Rust tool makes its temporary and private folders usable only by their owner, SYSTEM and the Administrators on Windows, as Python 3.12.4 and later do (CVE-2024-4030), and reads deflate, zip and gzip data with zlib's own checks, so damaged data is refused where zlib refuses it.
- **Release:** combining and publishing a release verify its signed `SHA256SUMS` first, and a Linux package refuses member names that lead out of its folder.
- **Chromium 159.0.8154.34** (from 159.0.8154.13): Chrome's stable update of 2026-11-25, taken the same day. Chrome's early-stable posts name no fixes; Chrome names them when 159 reaches its full stable post.
- **Upstream:** Thorium's 37 commits after Thoron's base audited (`docs/security/UPSTREAM_AUDIT_M158_2.md`): nothing hidden; its GDI font rendering is left out because it weakens the renderer sandbox.
- **Portable passphrase:** fixes from a separate read of the lock's code. On Linux only someone who opened the copy can have its lock removed, cards and sign-in tokens are locked too, nothing saved while locked is lost when the lock goes, a value read with another PC's keyring key is never re-encrypted as garbage, a taken key file is noticed and "Forget this PC" deletes the keyring entry; on both systems a locked copy's crash reports stay off its drive (on Windows it writes none) and a damaged key file no longer costs the good copy beside it.

- **Portable:** a portable copy no longer creates an empty `HKCU\Software\Google\Chrome\Extensions` key on the PC. Thoron still reads extensions that other programs register there when the key exists, and sees a key made later at its next start.
- **Chromium:** updated to 158.0.8127.65 (from 158.0.8127.30), with the fixes Chrome's 158 branch has received since; Chrome names them when 158 reaches its full stable release.
- **Import:** passwords and cookies that Chrome locks to itself are named in the import report as not brought over, never counted as imported.
- **Import:** a profile closed only a moment ago is not imported yet, Chrome's password file is refused outside your own folders, and the import report's copies of the databases stay inside the new profile.
- **Updates:** a package or delta with a file name that climbs out of its folder is refused instead of being unpacked under a made-safe name.
- **Updates:** an update request no longer names the browser's version (its own User-Agent), and a checked package is held so that nothing can change it before it is installed.
- **Security:** the flag "Allow Third-Party Extension Downloads" starts with a warning.
- **Ad blocking:** a phishing list (Phishing URL Blocklist) is among Thoron adblock's default lists, so pages that steal passwords are stopped in every build.
- **Safe Browsing:** without a Google API key it counts as off instead of being a switch that protects nothing, and the browser asks again before a program is saved.
- **Ad blocking:** pages the lists name as harmful (malware, phishing) or as ad sites are not opened, as in uBlock Origin; the page shown instead has no scripts and escapes every address.
- **Ad blocking:** a list update is recorded before it is read, so a bad list cannot close the browser at every start.
- **Ad blocking:** only uBlock Origin's own lists may use trusted scriptlets; report-sending `$csp` rules are refused.
- **Ad blocking:** added lists and own rules get no trust, are HTTPS only, and a bad one cannot crash every start.
- **Ad blocking:** the saved engine keeps the rules of trusted lists apart, so no other rule can pass as one.
- **Privacy:** docs name no machine details and use `C:\thoron-build` in examples; `check_docs --private` enforces it.
- **Privacy:** `.gitignore` excludes browser-profile file types (passwords, cookies, sessions, history, keys).
- **Security:** flags that weaken security start with a warning on `chrome://flags`; the unsupported-flag bar is back.
- **Security:** `chrome://authors` uses Chromium's default WebUI security policy and makes no network requests.
- **Security:** extra command-line flags are read only from Thoron's own `thoron-flags.conf`, never from Thorium's file.
- **Security:** every upstream change is audited before merging; `audit_diff` is hardened against crafted diffs.
- **Security:** `crx_id` verifies CRX3 RSA signatures; `compare_release` catches an install with injected executables.
- **Security:** `binary_policy.py` fails on any prebuilt binary without an allowlisted SHA-256, licence and source.
- **Repository:** proprietary and unverifiable binaries are removed (Widevine CDM, Flash Player, prebuilt tools).
- **Repository:** an upstream private signing key for the hangout_services package is removed.
- **Repository:** inappropriate upstream images are purged from git history; an `adult_content` check guards additions.
- **Docs:** `check_docs` detects more user path forms, scans `.py`, `.svg` and `.html` files and checks more link forms.
