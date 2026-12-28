# Thoron portable for Windows (ROADMAP P2.8, P3.12)

A portable Thoron is one folder. It is unpacked anywhere, started with its launcher `Thoron.exe`, and keeps its
profile inside itself. Nothing is installed. This page says what the package is, how it is made, what the
launcher does, what the `.cmd` launcher before it could not do, what a portable copy still leaves on the PC it
runs on, and what is not there yet.

Everything under "measured" was measured on 2026-11-16 with the Windows x64 build 158.0.8127.3010 and the
launcher and updater built from the same source, by `tools/qa/portable_check.py` (now `thoron-qa-portable portable-check`),
`tools/qa/portable_launcher_check.py` and the tests of `tools/release/portable.py`. What was not measured is
said so.

## 1. The package

```
ThoronPortable/
    Thoron.exe          the launcher
    README.txt          a short note for the person who unpacks it
    variant             win-x64-avx2, win-x64-sse4 or win-arm64-armv8: the processors the build is made for
    Application/
        current         the version that starts
        <version>/      the browser as the build made it (thoron.exe and its own version folder),
                        and the updater thoron_update.exe beside thoron.exe
    User Data/          the profile; not in the package, made by the launcher at the first start
```

- The release file is `thoron-<version>-<variant>-portable.zip`, named like the installer beside it, for
  example `thoron-158.0.8127.3010-win-x64-avx2-portable.zip`. It holds the one folder `ThoronPortable`.
- This is the layout of Thoron's own updater (`components/thoron_update/swap.h`, P3.5): every version in a
  folder of its own and the small file `current` naming the one that starts. An update is a new version
  folder put beside the old one and `current` replaced in one step; the version before is kept for a
  rollback; nothing is ever written into `User Data`.
- The updater lives in the version folder, so it changes with each version, and a running updater is never
  in a folder that is being removed.
- `Application` and `User Data` are the names an installed Thoron uses under `%LOCALAPPDATA%\Thoron`.
- `variant` and `current` are one line of ASCII each, ended by a line feed, as the launcher reads them.
- The folder can be moved and renamed at any time. Nothing in the package holds a full path.
- To remove a portable Thoron, close it and delete the folder. Its profile snapshots are in `Snapshots`
  inside that folder and go with it; the package has no uninstaller.

## 2. How it is made

```
thoron-release portable build --chrome-bin <out>\Chrome-bin --launcher <out>\thoron_launcher.exe
    --updater <out>\thoron_update.exe --dist <folder> --variant win-x64-avx2
thoron-release portable audit --package <folder>\ThoronPortable
thoron-release portable audit --package <folder>\thoron-<version>-<variant>-portable.zip
```

`build` reads the build's `Chrome-bin` folder (what the installer's `chrome.7z` holds), the launcher and the
updater the build wrote into its out dir, and never changes them. It refuses, and writes nothing, when:

- the browser folder fails `thoron-release package-audit` (a Widevine module, a file named after Thorium,
  an upstream-only tool, a test-only file on Windows, no `thoron.exe`);
- it has `thoron.exe` anywhere but at its top, or not exactly one version folder with `chrome.dll`;
- it holds anything that looks like a profile or the leftovers of a browser that was installed and used
  (`User Data`, `Local State`, `Preferences`, `Login Data`, `Cookies`, a crash dump, a log, a pending update);
- it holds a link, two names that differ only in upper and lower case, or already an updater;
- the launcher or the updater is not a Windows program for x64 (an `MZ` and a `PE` header, machine `0x8664`,
  a program and not a library), or the launcher is not a window program (subsystem 2, so no console opens);
- the variant is not `win-x64-avx2`, `win-x64-sse4` or `win-arm64-armv8`, those the launcher knows, or the
  launcher or the updater is not built for the variant's processor (x64, or ARM64 for `win-arm64-armv8`);
- the output folder already holds the package or its `.zip`: a package is never overwritten.

Every file is copied with a check (the SHA-256 of what was read against what was written). `Thoron.exe` is the
bytes of `thoron_launcher.exe`. The readme, `variant` and `current` are written by the tool.

`thoron-release release prepare` makes the package with the launcher and updater of its out dir
(`--launcher` and `--updater` name others, for example signed copies), and refuses before packaging anything
when they, the browser folder or the variant would be refused here, or when the variant is not the one the
build record names: the package's `variant` file tells the launcher which processors the build runs on.

**The audit hook.** `thoron-release portable audit` (the function `audit` in `crates/release/src/portable.rs`)
is what a release must pass. It takes the folder or its `.zip`. It covers
`thoron-release package-audit --dir <package>\Application\<version> --platform win`,
and the package's own rules:

- only `Thoron.exe`, `README.txt`, `variant` and `Application` at the top, and no profile;
- `Thoron.exe` a window program for x64, `thoron_update.exe` beside `thoron.exe` a program for x64;
- `variant` one of the two, as the launcher reads it;
- `Application` holding `current` and exactly one version folder, and `current` naming exactly that one;
- the version folder holding the browser of that version;
- for the `.zip`: one folder and files only (no folder entries, nothing outside, no name twice), every
  checksum right, and its name saying the same variant and version as the files inside.

`build` audits the folder before it makes the `.zip`, and the `.zip` after; the real check audits both again.

**The `.zip` is reproducible.** The same files give the same bytes:

- names in one fixed order (sorted), inside the one folder;
- one fixed time for every file, 1980-01-01 00:00:00 by default (`--epoch` sets another), written as it is
  and not taken from the clock or the time zone of the PC that builds;
- no detail of the building PC: the same creator mark, the same attributes, no extra fields, no comment.

Measured: two builds from the same inputs gave the same bytes (about 231 MB, 267 files). The bytes depend on
the code that compresses (`thoron-release` writes the bytes zlib wrote for the Python tool before it); with
another compressor the compressed bytes may differ while the files inside
are the same. The tool prints the SHA-256 of the `.zip`. Checksums and signatures of a release are the
release script's work (P2.12): `thoron-release release prepare` keeps only the `.zip` in the release folder, lists it in
`SHA256SUMS` and names it in the update manifest as the `portable` package of its variant.

## 3. The launcher

`Thoron.exe` is built from `components/thoron_update/launcher/thoron_launcher_win.cc` in the Chromium tree. It
uses nothing of the browser's code and is built without the processor flags of the builds, so it runs on
every x64 processor (P4.4). What it does, in this order:

1. It finds the package's folder from its own file, every time it starts. No path is stored anywhere.
2. It reads `variant`. On a processor without what that variant needs (AVX2 for `win-x64-avx2`, SSE4.2 for
   `win-x64-sse4`) it says so and starts nothing. Without the file it takes the AVX2 build.
3. It reads the first line of `Application\current` and starts `Application\<that version>\thoron.exe`. A
   package made before versions side by side had `Application\thoron.exe`, which it starts when the version
   is not there; `thoron-release portable` never makes one.
4. It makes `User Data` before the start and writes a file into it (made hidden and deleted as it is
   closed), and starts nothing when it cannot. Chromium's start-up code uses the PC's own profile folder when
   it cannot make the folder it was given, so on a write-protected drive the browser would quietly work in
   `%LOCALAPPDATA%\Thoron\User Data`. (This is read in Chromium's source. It was not tried with the real
   browser, because trying it would open the real profile of the test PC.) A `User Data` that is already there
   on a write-protected drive is a folder Windows does not let it change: the browser started on it ended
   within seconds, with no word to the person (2026-11-27, Windows Sandbox), so since then the launcher tries
   the file too.
5. It starts the browser with `--user-data-dir="<package>\User Data"` and the rest of its own command line,
   exactly as it got it, and ends at once. It adds no other switch. The `--no-default-browser-check` that
   the `.cmd` added is not needed: Thoron's build removes the default browser prompt and the check behind
   it (`source/overlay/other/disable-default-browser-prompt.patch`, from upstream).
6. It is a window program, so no console window opens, and it hands no handle of its own to the browser.

| Exit status | Meaning |
|---|---|
| 0 | the browser was started |
| 2 | no browser in the package |
| 3 | this processor cannot run the package's variant |
| 4 | the profile folder cannot be made, or the start failed |

Its messages are shown in a small window. The checks set `THORON_LAUNCHER_MESSAGE_FILE` to read them from a
file instead, and `THORON_LAUNCHER_ASSUME_CPU` (`sse4` or `old`) to try other processors.

### 3.1 What the `.cmd` launcher could not do, and the proof

Until this change the launcher was `Thoron.cmd`, a batch file: readable text, no compiler needed. It had to
keep a dozen rules against `cmd.exe` (`LAUNCHER_TEXT` and `launcher_problems` in `portable.py`), and some
things no batch file can do. All of that is gone with it: no command interpreter reads the folder's name or
the arguments any more.

The tests are in `crates/release/src/tests/launcher_run.rs` (before, `LauncherRunTests` of the Python tool's
tests); they start the real `Thoron.exe` (set
`THORON_TEST_LAUNCHER` to a built `thoron_launcher.exe`; the tests are skipped without it and away from
Windows). A small stand-in program takes the browser's place and writes down the command line, the working
directory and the environment it was started with. The real check then does the same with the real browser.

| What the `.cmd` could not do, or had to work around | Now | Proved by |
|---|---|---|
| Start from a folder whose name holds an existing variable between two `%`, such as `%TEMP%`: `cmd.exe` put the value into the path first | Starts; the profile is made under that very name | `test_a_folder_named_after_an_environment_variable`, `test_a_package_portable_py_built` (unpacked into a `%TEMP%` folder); the check's "signs" folder |
| Avoid the console window: it showed for a moment at every start | No console: the launcher is a window program, which the audit checks | `test_the_launcher_and_the_updater_must_be_x64_programs`, the audit hook |
| Pass an unquoted `&`, `\|`, `<`, `>` or `^` | Passed as it is when the launcher is started directly (a shortcut, Run, another program). Typed at a prompt, the prompt's own rules still apply | `test_arguments_pass_as_they_are` |
| A program reading the launcher's output waited until the browser ended: the browser got the same pipe | The browser gets no handle of the launcher's | `test_a_caller_that_reads_the_output_does_not_wait_for_the_browser` |
| Code pages, `!` with delayed expansion, `%` read twice, `^ ( ) ; , =`, a folder alone in quotes, a start by the bare name, `exit` closing the caller | Nothing reads them: the folder comes from Windows as the program's own file name | `test_folder_names` (spaces, accented Latin, Cyrillic, CJK, characters beyond 16 bits, `& % ! ^ ( ) ; , =`), `test_a_start_by_the_bare_name_through_the_search_path` |
| Tell the processor | Says so before the start (exit 3) | `test_the_processor`; `thoron-qa-portable portable-launcher-check` |
| Start the version `current` names | Does | `test_the_version_current_names_starts` |

And what both do, proved again for the program: arguments reach the browser intact
(`--flag "two words" "https://example.com/?a=1&b=2%20c"`, `test_arguments_reach_the_browser_intact`, started
as a command line, as a list and as typed at a prompt); a start from another working directory and by a
relative path (`test_started_from_another_working_directory`); the environment passed on unchanged; the
launcher not waiting for the browser; a moved and renamed folder; no browser in the folder (exit 2, nothing
made); a folder in which `User Data` cannot be made (exit 4, nothing started; the test denies making folders
there, and is skipped when the account running it passes over such a rule).

### 3.2 Known limits

- Fixed 2026-11-16, found by these tests: **a file named `User Data`** in the package's folder was taken for
  the profile folder (Windows answers "already there" for a file as for a folder), and the browser then fell
  back to the PC's own profile. The launcher now asks whether it is a folder and otherwise starts nothing
  and says why (`test_a_file_in_the_place_of_the_profile_folder_starts_nothing`). A junction there is a
  folder and is used, as the person made it.
- Fixed 2026-11-16, found by these tests: **the browser ran in the package's folder** instead of the
  caller's, so a file named by a relative path (`Thoron.exe page.html` at a prompt elsewhere) was looked for
  in the package. The launcher now leaves the working directory as it is
  (`test_started_from_another_working_directory`); a relative path with the real browser was not tried.
- `Application\<version>\thoron.exe` started on its own uses the PC's profile, not the one in the
  folder. Only the launcher sets the profile's place.
- **Microsoft Defender's rule for USB drives** ("Block untrusted and unsigned processes that run from USB",
  `b2b3f03d-6a65-4f7b-a9c7-1c7ef74a9ba4`, off by default) lets no unsigned program start from a removable drive.
  Where it is on, `Thoron.exe` does not start from a USB drive: Windows says "Access is denied" and Defender logs
  event 1121. Found on 2026-12-28 with a real USB drive; the launcher never runs, so it cannot say why. Signed
  programs are what the rule asks for (ROADMAP S.8).
- Full paths longer than about 250 characters are not tried.
- A network share is not tried.

## 4. What stays in the folder, and what a portable copy leaves on the PC

### 4.1 Measured

`tools/qa/portable_check.py` (now `thoron-qa-portable portable-check`) built the package, unpacked its `.zip` into three folders (one with spaces, one
named in accented Latin, Cyrillic and CJK, one with `& % ! ^ ( )` and `%TEMP%`), started the browser through
`Thoron.exe` three times in each (first, again, moved and renamed, the last into a folder named with `%OS%`)
and once as the root of a drive letter. Ten starts, all headless, from a working directory that was not the
package's.

| Place | What was found |
|---|---|
| The package's folder | The profile is in `User Data`: the browser names it as its profile, Windows names the program in the version folder as the running one, and the DevTools port file, `Local State` and `Default\Preferences` are there. A setting changed in one start is read back in the next, and after the move. Nothing else appears in the folder. |
| `Application` | The same files before and after. Neither the launcher nor the browser writes into it. |
| Beside the package, and the working directory | Nothing. |
| `%LOCALAPPDATA%\Thoron` and its `User Data` (an installed Thoron's own place) | No new name. Only the names before and after were compared; nothing was opened. |
| The temporary folder | One or two `scoped_dir` folders of the browser were left after the normal exits (two in the first run, one in the second; the last run with the `.cmd` left none). Why, and what they held, was not looked into. (For this the browser's temporary folder was pointed at a scratch folder.) |
| The registry, `HKCU\Software\Thoron` | **Written.** During the starts these keys were written: the key itself, `BLBeacon`, `PreferenceMACs\Default`, `PreferenceMACs\Default\extensions.settings`, `StabilityMetrics`, `ThirdParty`. No new key appeared. |

About the registry:

- The browser engine keeps these values per product, not per profile folder, so `--user-data-dir` does not
  move them. No launcher can stop it; it needs a change in the browser.
- What they are, from their names (no value was read): `BLBeacon` is a start-up mark of the browser's
  check of loaded libraries; `PreferenceMACs\<profile folder name>` holds a checksum for each protected
  setting, under the setting's name (such as `homepage` or `pinned_tabs`), not the setting itself;
  `StabilityMetrics` is the mark of a clean exit; `ThirdParty` is the state of the check of other
  programs' libraries.
- The keys were there before the run: an installed Thoron makes the same ones, and the check cannot tell
  its writes from those of an installed Thoron in use at the same time.
- On a PC that never had Thoron (Windows Sandbox, 2026-11-17, `tools/qa/sandbox_portable_traces.py` (now `thoron-qa-sandbox sandbox-portable-traces`):
  the registry under `HKEY_CURRENT_USER`, the scheduled tasks and the names in `%LOCALAPPDATA%`, `%APPDATA%`
  and `%TEMP%` compared before and after two starts, the second after the folder was moved) the portable
  copy of 158.0.8127.6500 made `HKCU\Software\Thoron` with six values (`usagestats` 0, as usage
  statistics are off, `UsageStatsInSample`, `FirstNotDefault`, and `metricsid` with its two dates, the
  identifier empty), the keys `BLBeacon`, `PreferenceMACs\Default` (26 checksums and one for
  `extensions.settings`), `StabilityMetrics` and `ThirdParty`. No scheduled task, and no file or folder
  in those three places. Windows' own records of a program that ran (Explorer, the shell) are left aside.
  The first run also found an empty `HKCU\Software\Google\Chrome\Extensions`: Chromium watches that key
  for extensions that other programs register for Chrome, and its watch made the key when it was not
  there. Since 2026-11-18 Thoron watches the key only when it is there
  (`chrome/browser/extensions/external_registry_loader_win.cc`); measured again the same way, the copy
  made no such key. An extension a program registers in a key made later is seen at Thoron's next start.
- A portable copy and an installed Thoron on one PC write the same values (both profiles are called
  `Default`). It is a trace, and it is shared. Whether the two can disturb each other was not looked into.
- Since 2026-11-20 a portable copy writes none of them (ROADMAP P3.10). The browser tells a portable copy
  by its layout (`Thoron.exe` beside `Application`, which holds `current` and the version folder) and then
  keeps no usage statistics choice or sample, no metrics id backup, no default-browser beacon, no clean-exit
  mark (its own `Local State` keeps that), no third-party DLL beacon or status (it does not set up that
  blocking, whose list Thoron does not fetch) and no settings checksums (its own `Secure Preferences` keeps
  them) in the registry. The signatures of its protected settings no longer name the PC either, so a copy
  moved to another PC keeps its home page, startup pages and search engine (P3.12). Measured again the same
  way in Windows Sandbox: nothing under `HKEY_CURRENT_USER`, no scheduled task, no file outside the folder.

Inside the profile, after the move: one setting still held the old place after one start in the new one,
`extensions.settings.<id>.path` of a built-in extension in `Secure Preferences` (the run with the `.cmd`
found two). The browser started and kept the setting. Whether anything reads that path was not checked.

The profile's key for passwords and cookies is kept by the Windows account (DPAPI); see "Not there yet".

### 4.2 Not measured

- **A real USB drive: measured on 2026-12-28.** On a USB drive formatted NTFS, with the 0.1.13 build:
  `portable-check` passed its 14 steps (folders with spaces, several scripts and `& % ! ^ ( )`, each started,
  started again, moved and renamed) and `portable-update-check` its 6 (the published 0.1.12 package updated to
  0.1.13 by its own updater, the setting kept, the rollback with the profile put back). Microsoft Defender's rule
  for USB drives (section 3.2) was on: it stopped the first try, and the check's folder was exempted from it for
  the second. A start through the launcher took 1.6 to 8.9 s from the drive (six starts, median of the last five
  6.3 s) and 1.0 to 5.2 s from the PC's own disk (2.3 s), on a PC in use, so these are rough numbers. Not tried:
  a real exFAT or FAT32 drive, a Linux portable copy on one, and pulling a real drive out.

  Before that, only the parts a program can stand in for: a drive letter put on the package's own folder with
  `subst` was tested (the launcher and the browser both ran from `<letter>:\`), which proves the path
  handling at a drive root. The file systems of USB drives were tested on 2026-11-27
  (`tools/qa/sandbox_portable_drive_check.py` (now `thoron-qa-sandbox sandbox-portable-drive-check`)): in Windows Sandbox, on a virtual disk formatted exFAT and on one
  formatted FAT32, each with a drive letter of its own, `portable_check.py` passed all 14 steps and
  `portable_update_check.py` all 6 (the update by the copy's own updater, the setting kept, the rollback with
  the profile put back byte for byte), with build 159.0.8154.3401. On a FAT32 disk of its own
  (`tools/qa/portable_drive_events.py` (now `thoron-qa-portable portable-drive-events`), in the same run), after a first start: attached write-protected, the
  launcher said "the drive is write-protected or full" and started nothing (exit 4), and nothing new was in the
  PC's own Thoron folders (before the launcher's write test it ended with 0 and the browser it started was gone
  within 10 s, without a word); detached while Thoron ran, and attached again it started on the same profile,
  whole, with the setting from before (a change made seconds before the pull was lost). That run could not see
  whether Thoron ended when its drive went. The check now looks by process number and reports it, without
  failing on it; it also reads the profile before the next start and checks that its key is unchanged. Run
  again with those checks (2026-12-02, the same build): the write-protected drive refused with the launcher's
  new words ("the drive is write-protected, or a file has that name"); the drive really was gone after the
  detach, Thoron's 9 processes were still running 30 s later (the browser does not end when its drive goes),
  Local State and Preferences were whole JSON before the next start, the profile's key was the same, and the
  next start read the setting from before the pull.
- A start with windows. Only headless starts were measured. With windows the browser also keeps a
  list for the taskbar's jump list, which Windows stores in the user's own folder, and a person can leave
  more: downloads in the PC's Downloads folder, a web app's shortcut on the desktop (it holds a full path).
- What Windows itself records about any program that ran (the list of started programs, the virus
  scanner's history and the like). No launcher changes that.
- A PC that never had Thoron, and a second PC or a second Windows account.

## 5. The real checks

The checks are commands of `thoron-qa-portable` (`cargo build --release -p thoron-qa-portable` builds it into
`target\release`); they take the arguments of the Python checks they replaced and print what those printed.

```
thoron-qa-portable portable-check --chrome-bin <out>\Chrome-bin --launcher <out>\thoron_launcher.exe
    --updater <out>\thoron_update.exe --work <scratch dir> [--drive-root]
```

It needs no network and no real profile, closes only processes whose program file is inside the scratch
folder, and removes everything it made. It ran in full twice on 2026-11-16, with the same result apart from
the count of `scoped_dir` folders; a run took about 75 seconds. The first one:

```
PASS  package: 267 files, Thoron 158.0.8127.3010 (win-x64-avx2), a .zip of 231 MB; the portable audit of the folder and of the .zip and the package audit pass
PASS  spaces/first: the launcher ended after 0.0 s; program and profile in the folder; a new profile, setting 16 -> 17; its key is kept by the Windows account (DPAPI)
PASS  spaces/again: the setting read back: 17
PASS  spaces/moved: the same profile in the new place, setting 17; settings that still name the old place: [1 setting]
PASS  spaces/folder: the package holds ['Application', 'README.txt', 'Thoron.exe', 'User Data', 'variant'], nothing beside it or in the working directory
PASS  scripts/first: the launcher ended after 0.0 s; program and profile in the folder; a new profile, setting 16 -> 19; its key is kept by the Windows account (DPAPI)
PASS  scripts/again: the setting read back: 19
PASS  scripts/moved: the same profile in the new place, setting 19; settings that still name the old place: [1 setting]
PASS  scripts/folder: the package holds ['Application', 'README.txt', 'Thoron.exe', 'User Data', 'variant'], nothing beside it or in the working directory
PASS  signs/first: the launcher ended after 0.0 s; program and profile in the folder; a new profile, setting 16 -> 21; its key is kept by the Windows account (DPAPI)
PASS  signs/again: the setting read back: 21
PASS  signs/moved: the same profile in the new place, setting 21; settings that still name the old place: [1 setting]
PASS  signs/folder: the package holds ['Application', 'README.txt', 'Thoron.exe', 'User Data', 'variant'], nothing beside it or in the working directory
PASS  root: started as <letter>:\Thoron.exe, the launcher ended after 0.0 s; profile at <letter>:\User Data, setting 16 -> 23; the letter is removed again
PASS  host: 2 folders of the PC's own Thoron hold <N> names, none new; registry key Software\Thoron: new keys: none; written during the runs: [the six keys of section 4.1]; left in the temporary folder: {'scoped_dir#_#': 2}
PORTABLE CHECK: PASSED
```

(Shortened here: the setting and the six keys, which section 4.1 names, and the count of names.)

`thoron-qa-portable portable-launcher-check` checks the launcher and an update and rollback in the updater's
layout. It takes the parts, not a finished package, and lays out its own folder with the same build in twice, as
an older and a newer version. It was run (as `tools/qa/portable_launcher_check.py` (now `thoron-qa-portable portable-launcher-check`), which took the same
arguments) with the parts taken out of a package `portable.py` built: its `Application\<version>` folder as the
browser, its `Thoron.exe` and its `thoron_update.exe`:

```
thoron-qa-portable portable-launcher-check --chrome-bin <package>\Application\158.0.8127.3010
    --launcher <package>\Thoron.exe --cli <package>\Application\158.0.8127.3010\thoron_update.exe --work <work>
```

```
== spaces
PASS  start: <work>\launcher-check\a folder with spaces & more!\ThoronPortable\Application\158.0.8127.3000\thoron.exe
PASS  update: <work>\launcher-check\a folder with spaces & more!\ThoronPortable\Application\158.0.8127.3010\thoron.exe
PASS  status: current: 158.0.8127.3010 / previous: 158.0.8127.3000 / mode: auto
PASS  rollback: <work>\launcher-check\a folder with spaces & more!\ThoronPortable\Application\158.0.8127.3000\thoron.exe
== letters
PASS  start: <work>\launcher-check\Ünïcødé Пример 例\ThoronPortable\Application\158.0.8127.3000\thoron.exe
PASS  update: <work>\launcher-check\Ünïcødé Пример 例\ThoronPortable\Application\158.0.8127.3010\thoron.exe
PASS  status: current: 158.0.8127.3010 / previous: 158.0.8127.3000 / mode: auto
PASS  rollback: <work>\launcher-check\Ünïcødé Пример 例\ThoronPortable\Application\158.0.8127.3000\thoron.exe
PASS  processor: exit 3
== drive root (<letter>:)
PASS  start: <letter>:\Application\158.0.8127.3000\thoron.exe
PASS  update: <letter>:\Application\158.0.8127.3010\thoron.exe
PASS  status: current: 158.0.8127.3010 / previous: 158.0.8127.3000 / mode: auto
PASS  rollback: <letter>:\Application\158.0.8127.3000\thoron.exe
PORTABLE LAUNCHER CHECK: PASSED
```

(The status lines are joined with `/` here.) The packaged updater also reads the `current` that `thoron-release portable`
writes: `thoron_update.exe --root <package>\Application --status` answered `current: 158.0.8127.3010`,
`previous: none`, `mode: auto`.

**A real update, from one published release to the next** (2026-12-17; one run of a one-off script in Windows
Sandbox with the network on, not yet a tracked check). The portable package of the published 0.1.5 (matching its
`SHA256SUMS`) was unpacked, started once with two pages and closed; a file was put into its profile and the
profile's snapshot taken. Started again through the launcher and left alone, 10 minutes and 16 seconds later
`thoron.exe` started `thoron_update.exe --apply-package` with the portable package of 0.1.9, which it had
downloaded into `Application\Update`; 4 seconds later `current` named 160.0.8195.1900, with 159.0.8154.3405 kept
as the version before, and the running browser went on as 0.1.5. Closed and started once through the launcher, its
`chrome.dll` was loaded from 160.0.8195.1900. The file in the profile was still there, `thoron-profile-check`
found 1:1 on what it compared (6 cookies, no bookmarks or passwords; the tabs of such a new profile are not
compared), and nothing was installed on the PC: no `%LOCALAPPDATA%\Thoron` and no task. Pass.

**Two browsers of one copy update it at once** (P3.36; 2026-12-19, `sandbox-browser-update-check --portable` of
`thoron-qa-sandbox` in Windows Sandbox, test-key packages of 160.0.8195.4500 and 160.0.8195.4501, with a take-up
share of 0). The launcher and the version's `thoron.exe` with a profile of its own were started from one unpacked
copy and both About pages opened at once. Both fetched the manifest; one took the update folder's lock, downloaded
the package once and installed it (`apply_package ... result=done code=0`) and asked for a relaunch; the other's
look ended `busy` with no line. Its page opened again: it downloaded the package, the install answered
`result=already_current code=11`, and its line asked for a relaunch as well, not that the update couldn't be
installed. Both closed, the launcher started 160.0.8195.4501, `current` named it and then 160.0.8195.4500, no
staging folder was left, and its About page said "Thoron is up to date". Pass. Since Thoron 0.1.12 the second
browser asks first what the copy starts already, so it downloads nothing (P3.42; the same check on 2026-12-22 with
test-key packages of 160.0.8195.4501 and 160.0.8195.4502: one `download_done` in `update.log`). Pass.

**The passphrase lock** (P4.9; [portable passphrase](../user/PORTABLE_PASSPHRASE.md)) has checks of its own, each
on a test copy made around the build with a profile of its own:

- `thoron-qa-portable portable-passphrase-check`: the lock from end to end on Windows: locking, the unlock
  window, the recovery key, "Remember this PC", a change of the passphrase, a changed key file, the removal, a
  missing key file, the saved values encrypted again with the lock's own key, and a database that is there only as
  its kept copy, in a folder that takes no new file: the start says so and quits, and the next one puts it back,
  with what was in it. 14 steps of 14 on the published Thoron 0.1.13, 2026-12-28; with
  the kept copy deleted on purpose before that start, the step fails, as it must.
- `thoron-qa-sandbox sandbox-portable-passphrase-check`: a copy locked on this PC opens on another one, Windows
  Sandbox. It also starts there a copy whose lock was removed on this PC, which must ask once whether to start
  without its old sign-ins, and one that never had a lock, which must ask nothing. Run on 2026-12-28 on the 0.1.13
  build: the question, the sign-in and both moved copies pass; `settings` fails, because the first start after a
  lock resets the protected settings, on the same PC too. Earlier runs passed, probably because they set the settings
  and made the lock in one start. On a build of 0.1.14 with the fix, the same day, every step passes, and the
  settings of both moved copies stay too: the locked copy's are signed with the lock's key (`t10`), those of the
  copy whose lock was removed with the new key (`v10`).
- `thoron-qa-portable passphrase-memory-check`: whether a passphrase or a recovery key is left in the browser
  process's memory, after the unlock window and, from 0.1.13, after each step of `chrome://thoron-portable` (the
  lock, a change of the passphrase, a new recovery key, the removal). After the unlock window it finds nothing.
  After the page's steps it still fails, on a build with the fixes of 0.1.13 as on Thoron 0.1.12 (the
  [threat model](../security/THREAT_MODEL.md#6-portable-encryption), residual 19).
- `thoron-qa-mail mail-portable-bind-check` (from 0.1.13): a password Thoron M-Notifier keeps in a portable copy
  goes only to the server it was saved for. A mailbox kept in the old form is asked about and connects nowhere
  until then, an entry changed or put there signs in nowhere, and a passphrase of the automatic backup kept in
  the old form is asked for again. 22 steps of 22 on 2026-12-25; Thoron 0.1.12 fails it.
- On Linux, `thoron-qa-linux linux-portable-lock-check` (the lock's usual life, and a database that is there only as
  its kept copy, as on Windows: 15 steps of 15 on the 0.1.13 release build, Ubuntu 24.04 and 26.04, 2026-12-28) and
  `linux-portable-lock-edges-check` (from 0.1.13: a start cut short, a drive that refuses a write, links, and
  values the key does not open), both in a [test machine](../qa/TEST_MACHINES.md).

## 6. Not there yet

| What | Until then | Stage |
|---|---|---|
| The browser's own profile snapshot before a major update | The command line: `thoron_update.exe --snapshot-profile` with `--apply-package` ([Updates](../user/UPDATES.md), sections 4 and 6). Updates themselves work: a copy of the published 0.1.5 updated itself to 0.1.9 (section 5) | P3.27 |
| A profile that opens on any PC | In the Windows releases since 0.1.5, its independent security review still to come: `chrome://thoron-portable` locks the copy's passwords and sign-ins with a passphrase, and they open on any PC once it is typed ([portable passphrase](../user/PORTABLE_PASSPHRASE.md)). In a copy that is not locked, they are locked to the Windows account they were saved with (DPAPI). The browser's flag that stores them unprotected is deliberately not used | P4.9 |
| Taking over a Thorium portable folder | `thoron-adopt-portable` (`crates/adopt-portable`: copy, check, protect the key, check every password and cookie; the original untouched), then the passphrase on `chrome://thoron-portable` | P4.10 (done) |
| The browser started without the launcher from a portable folder | It uses the PC's profile | no stage yet; it belongs with the launcher |
| The first run's offers (import, P3.21) in a portable copy | Not adapted to a portable copy | P3.21 |
| A signed `.zip` of a real release | `thoron-release release prepare` makes it, lists it in `SHA256SUMS` and signs that list with the release key (made 2026-11-22); every release since 0.1.5 has one | P2.15 (done) |
| Signed program files, the launcher among them | Windows may warn about an unknown publisher | S.8 |
| An ARM64 portable package on a real device | Built since 2026-12-02 (`win-arm64-armv8`: an ARM64 launcher and updater, every program checked to be ARM64), not yet run on an ARM64 computer | P2b.4, P2b.5 |
| Linux portable `.tar.xz` and its shell launcher | Built and checked on Linux ([install on Linux](../user/INSTALL_LINUX.md)); not described in this document | P2.9, P3.23 |
