# Thoron's installer for Windows (ROADMAP P2.8)

Thoron's installer is Chromium's `mini_installer` with Thoron's name, icons and a small dialog. It installs
for the person who runs it, in `%LOCALAPPDATA%\Thoron\Application`, with no administrator rights. This page
says how it is checked on a clean Windows, what the check found, and what is still open. The portable
package has its own page, [PORTABLE.md](PORTABLE.md).

## 1. What the installer does

- Run by a person, it asks first (Install or Cancel; Cancel is the default button), installs, and shows the
  result with an OK button. Run with `--silent`, it asks nothing and shows nothing.
- It unpacks into a new folder next to itself and removes that folder at the end. The folder it is run from
  must be one it may write to: from a read-only folder (a read-only share or drive) it stops with code 109
  and a message to download Thoron again. Downloading it again does not help there; running it from
  Downloads does.
- The program goes to `Application\thoron.exe` and `Application\<version>\`, and the uninstaller to
  `Application\<version>\Installer\setup.exe`. Thoron is listed among the installed programs as "Thoron"
  with Thoron's own version.
- `--thoron-chrome-bin=<folder>` (Thoron's, for its updater): setup installs from a folder with the
  layout of the archive's `Chrome-bin` instead of an archive. Chromium 158's setup has no differential
  installer left, so an installed copy's delta is made into such a folder by the updater, and the newer
  version's own `setup.exe`, which the delta also makes, installs it (ROADMAP P4.1).
- Uninstalling removes the program and its entry and **keeps the profile** (`User Data`) unless the person
  ticks the box that deletes it (`--delete-profile`). The profile snapshots taken before major updates
  (`Snapshots` next to `User Data`) go and stay with it.
- For one user (ROADMAP P3.10), every install and update registers the daily update task in Task
  Scheduler, through Task Scheduler's own interface (`chrome/installer/setup/thoron_update_task.cc`):
  `ThoronUpdateTaskUser<the user's SID>` runs `Application\<version>\ThoronSetup.exe --scheduled
  --variant=<this build>` with the user's own rights (an interactive token, so no password is stored;
  the least privilege), once a day at 12:00 plus up to an hour at random, as soon as the PC is on again
  when it was off then, only with a network, for at most an hour. A task the person switched off stays
  off when it is registered again. The uninstall removes it. An install for every user registers none.
  A task that an installer with administrator rights registers belongs to the administrators. From Thoron
  0.1.14 that installer also lets the person change and remove it (ROADMAP P3.54); one of Thoron 0.1.13 or
  older did not, so an update without those rights may not change its task. The update then registers the
  person's own task, `ThoronUpdateTaskUser<the user's SID>-own`, with the same rights, switched off when
  the task in use before it was, and `update.log` says so. The first task starts nothing once the version
  folder it names is gone. The uninstall removes both, as far as Windows lets it: one without
  administrator rights leaves a first task of 0.1.13 or older. An install with administrator rights takes
  the first task again and removes the other.
  `ThoronSetup.exe` is in each version folder for this (`chrome.release`).
- Installed over a running Thoron, it does one of two things. For one user (the default) it leaves Thoron
  running: the new program waits as `new_thoron.exe` beside `thoron.exe` and replaces it when Thoron is
  closed or next started (Chromium's in-use update). For every user of the PC it closes the running Thoron
  and updates in place: such an install has no Google Update to finish the swap later (the inherited installer
  patch). Thoron first asks the running browser to end its session, the way Windows asks it when the
  person signs out, so it saves the tabs of every window and its data and exits by itself; only what still
  runs 15 seconds later is ended. Thoron then starts on the new version with its tabs and profile.

## 2. The check: `thoron-qa sandbox-install-check`

The check never installs anything on the PC it runs on. It starts Windows Sandbox, a clean Windows that is
new at every start and gone when it closes, with networking off, the clipboard and printers not shared, the
installer in a folder the Sandbox may only read, and an empty folder it writes its findings to. A script
inside it:

| Step | What it does | It passes when |
|---|---|---|
| install | copies the installer to the Sandbox's own disk, runs it with `--silent --do-not-launch-chrome` | exit 0 (or another success code), `thoron.exe` there, one version folder, the entry among the installed programs |
| start | starts Thoron with its window, waits 25 s, closes the window the way a person does | Thoron runs, has a window, ends by itself within 30 s of the close, and has made `User Data\Local State` |
| task | reads the update task (`schtasks /Query /XML`), starts it (`/Run`), runs its program directly, then switches it off with another program in it (Task Scheduler's PowerShell commands) and installs again | for one user: the task runs the installed version's `ThoronSetup.exe --scheduled --variant=win-...` with an interactive token and the least privilege, `StartWhenAvailable` on; started without a network (the Sandbox has none) its run waits in the queue; ThoronSetup run directly ends with 4 (it got as far as the network); after installing again it is Thoron's task again and still off. For every user: no task |
| uninstall | puts a file into the profile and a snapshot record into `Snapshots`, runs `setup.exe --uninstall --force-uninstall` | exit 19 (uninstalled), `thoron.exe` and the entry gone, the profile, the file in it and the snapshot record kept; for one user the task is gone |

Then the Sandbox shuts itself down; the check closes it if it is still there a minute after the results.
The check is a command of `thoron-qa.exe` (`crates/qa`, `cargo build --release -p thoron-qa`), with the
same arguments and output:

```
.\thoron-qa.exe sandbox-install-check --installer <out>\thoron_AVX2_mini_installer.exe --work <scratch folder>
    [--update <newer build>\thoron_AVX2_mini_installer.exe [--update-without-admin]] [--system-level]
```

`--update` adds a step before the uninstall: Thoron is started again, and while it runs the newer build is
installed over it (Chromium's in-use update, exit 30, `new_thoron.exe` left beside `thoron.exe`); after the
window is closed and Thoron started again, it must run from the newer version folder, with
`new_thoron.exe` gone and the profile kept. `--system-level` runs every step for all users of the PC.

What the Sandbox starts has administrator rights. `--update-without-admin` (ROADMAP P3.54, with `--installer`
of Thoron 0.1.13 or older) installs the newer build without them, as a person's Thoron does, and looks at both
tasks: the first is refused, the update's own names the newer version, is still switched off, has the same
rights and runs once it is on; switched off, it stays off at the next update; an install with administrator
rights takes the first task again and removes the other; the install after it and the uninstall, both without
those rights, change and remove the first.

Windows Sandbox must be turned on (Windows 11 Pro or Enterprise, "Windows Sandbox" in Windows features). It
opens a window for a few minutes; nothing in it needs a click.

## 3. Measured

On 2026-11-17, with the Windows x64 AVX2 build 158.0.8127.3010 (the installer is 144 MB):

| Step | Result |
|---|---|
| install | exit 0; version folder `158.0.8127.3010`; listed as "Thoron", version 0.1.1 |
| start | window shown; closed by itself after the window was closed; `Local State` made |
| uninstall | exit 19; program and entry gone; `User Data` and the file put into it kept |

The same build installed for every user of the PC (`--system-level`: the program in Program Files, the
entry in the PC's list of programs) passed the same three steps; the profile stays each user's own.

The update from 158.0.8127.3010 to 158.0.8127.6500 (the drill build of the
[security runbook](../security/SECURITY_RELEASES.md#8-drills-and-real-runs)) while 3010 ran:

| Install | What happened | Result |
|---|---|---|
| For one user | exit 0, status 30 (updated while in use); `new_thoron.exe` waited while 3010 ran; on close it was swapped in; the next start ran 6500; the 3010 folder was removed; the profile kept | pass |
| For every user | exit 0, status 2; the installer closed the running 3010 and updated in place; the next start ran 6500; the profile kept. With the inherited installer patch alone the browser was ended from outside (it recorded its exit as "Crashed"); with Thoron's change it was asked to end its session first (3 windows of 9 processes; it saved and exited within a tenth of a second, recording "SessionEnded") | pass |

An installed copy updated from a delta (`--installed-delta`, P4.1): the installed 158.0.8127.3010 and the
delta to .6500 (31.2 MB) made by `tools/release/delta.py` (now `thoron-release delta`); `thoron_update.exe --apply-installed-delta` made
the new files and the new setup installed them in 18 s (exit 0); Thoron then started on .6500 with the
profile kept, nothing was left in `Update`, and the new setup uninstalled it (exit 19). Pass.

The daily update task (P3.10), on 2026-11-18 with the build 158.0.8127.6500 that has it: for one user the
install registered `ThoronUpdateTaskUser<SID>` running the installed version's `ThoronSetup.exe --scheduled
--variant=win-x64-avx2` with an interactive token and the least privilege (Task Scheduler leaves the
default `RunLevel` out of its export) and `StartWhenAvailable` on. Started, its run stayed in the queue: the
task runs only with a network and the Sandbox has none. ThoronSetup run directly the same way ended with 4
(it found no network). Switched off by hand with another program in it and installed again, it was
Thoron's task again and still off. The uninstall removed it. Installed for every user: no task. Pass.

Found on the way:

- A task's on-demand run with "only with a network" waits in the queue without one, and Task Scheduler
  then shows its last result as 0; the check reads the state (`Queued`) and runs ThoronSetup directly
  for its exit code.
- The installer run straight from the read-only shared folder stopped with code 109 (section 1). The check
  copies it to the Sandbox's disk first.
- Chromium writes the entry of a system-wide install in the 32-bit view of the registry
  (`HKLM\SOFTWARE\WOW6432Node\...\Uninstall`); the check looks in both views.
- Setup exits with 0 for every successful install, an update while Thoron runs included
  (`InstallUtil::GetInstallReturnCode`); the status itself (30 for an in-use update) is kept in the
  registry as `InstallerError`, where the check reads it.
- After the update of an install for every user, PowerShell's own registry reader hung on
  `HKLM\Software\Thoron` inside the Sandbox; the check reads the registry with `reg.exe` and a time
  limit instead, and saves its findings before each step so a hang says where it is.

**Updated by its own updater, with Thoron's release key** (`thoron-qa-sandbox sandbox-browser-update-check`,
P3.20, P3.6; 2026-11-24). In the Sandbox, without a network, the installed 159.0.8154.1300 (Thoron 0.1.1, the
build of the first release) found the next build, 159.0.8154.1301, in a manifest signed with Thoron's real
key on a stand-in for github.com on the Sandbox's own loopback, which served the installer at about 30 MB a
second. The About page said "Checking for updates", "Updating Thoron" from 11 % to 100 %, then "Nearly up to
date! Relaunch Thoron to finish updating"; meanwhile the installer had run while Thoron ran
(`new_thoron.exe` beside `thoron.exe`). Closed and started again, Thoron was 159.0.8154.1301,
`new_thoron.exe` was gone and the About page said "Thoron is up to date"; a file put into the profile was
still there and the profile check (`thoron-profile-check`) found the profile 1:1.

**A build with the staged take-up waits its turn first** (P3.38, P3.29; 2026-12-19, a test-key build of Thoron
0.1.11, 160.0.8195.4500 updated to 160.0.8195.4501). The check gives the installed copy a share of 1 in its
take-up record (`Update\take-up` beside `Application`) before the start that opens the About page. The page
said "Thoron 0.1.2 (160.0.8195.4501) is available: it installs by itself within 48 hours, as copies take a new
version in turns; press Check again to install it now."; the installer was not asked for, nothing was
installed, and `update.log` had the look with `reason=take_up`. Check again was pressed: "Updating Thoron"
with its percentage, the relaunch line, `new_thoron.exe` beside `thoron.exe`, then after the relaunch
160.0.8195.4501, "Thoron is up to date" and the profile 1:1. An older build without the take-up installs at
once, and the check says so in a NOTE.

**The same behind a proxy that asks for a Windows sign-in** (`--through-ntlm-proxy`, P4.3; 2026-11-24): the
browser had no route but a proxy on the Sandbox's loopback, which answered every request with "407, sign in
with NTLM", sent an NTLM challenge for a made-up domain and opened the tunnel to the stand-in for github.com
only after the third NTLM message. Thoron signed in with the Windows account by itself, with no question
asked, for the update and again after the relaunch; the update to 159.0.8154.1301 passed as above. The proxy
notes only which message came, never what was in it (an NTLM answer holds the account's name). A Kerberos
sign-in needs a Windows domain and is not part of it.

Found on the way: the Sandbox takes this PC's display language, so the check starts Thoron with
`--lang=en-US` to read the line; and PowerShell's own sockets hung on a DevTools answer that did not
come, so the browser was driven by a small Python script inside the Sandbox with real time limits (now
`thoron-qa-sandbox-inside`, a program of its own: the Sandbox runs no Python).

**A real update on the browser's own schedule** (P3.20; 2026-12-17; two runs of a one-off script, not yet a
tracked check). In the Sandbox with the network on, Thoron 0.1.5 was installed by its own installer, started once
to make its profile and closed; a file was put into the profile and the profile's snapshot taken. Then it was
started again and left alone: nothing was clicked and the About page was not opened. In both runs the installer
of 0.1.9 was running 10 minutes and 11 seconds after that start, and 10 to 20 seconds later the folder
160.0.8195.1900 and `new_thoron.exe` lay beside the running 0.1.5, which went on as it was.

The first run did not say who had started the installer, and the installer of 0.1.5 also registers the daily
task, which can update too ([Updates](../user/UPDATES.md), section 4). So the second run switched that task off
first (it had never run, and Task Scheduler had set its next run for noon of that day) and logged every new
process with the one that started it: `thoron.exe` started
`thoron-160.0.8195.1900-win-x64-avx2-installer.exe --silent --do-not-launch-chrome` from the `Update` folder next
to `Application`, and the task never ran. Closed by its window and started once, the browser was 0.1.9: its
`chrome.dll` was loaded from 160.0.8195.1900, `new_thoron.exe` was gone, only the new version's folder was left,
the file in the profile was still there and `thoron-profile-check` found 1:1 on what it compared. Pass.

What these runs do not show: the profile was one start old (in the second run two pages had been opened in it: 6
cookies, no bookmarks or passwords), and its tabs are not compared, because such a profile does not continue where
it left off. What a new version keeps of a used profile is checked on copies of real profiles before a release
(ROADMAP Q.7), and for sign-ins it is ROADMAP P3.25. Found on the way: the installer starts its crash handler
with `User Data\Crashpad` as its folder, as Chromium's installer does for an install of one user
(`installer_crash_reporting.cc`); no profile is opened.

**Installed by ThoronSetup, one release after the other** (`thoron-qa-sandbox sandbox-thoron-setup-check`, P3.19;
2026-11-27). In the Sandbox, without a network, the same `thoron_setup_for_tests.exe` (built from the
159.0.8154.34 tree; it reads a release from a folder and trusts only the published test key) was given the
real installers in releases signed here. With nothing installed it checked 0.1.1's installer
(159.0.8154.3400) against the signed manifest and ran it: the installer asked, Install was pressed by its
ID, and 159.0.8154.3400 was installed (exit 0, 24 s). Then 159.0.8154.3401 over it: exit 0 in 21 s, and
only the 3401 folder was left. A newer release whose installer differed by one byte from the one its
manifest names: deleted and never run (exit 5). A manifest changed after it was signed: nothing installed
(exit 2). Pass. Since 2026-12-21 the check also runs `thoron_setup_for_tests.exe` by hand (no `--scheduled`,
no `--way-back`, naming the copy with `--program-folder`, against the signed manifest of `next` without its
installer) while `next` is paused before launching its installer and holds the update lock: it must stop with
exit 15 ("Another update of this Thoron is running") and write `setup_ended scheduled=no exit=15 reason=busy`
into `update.log`; once `next` returns, the same hand run runs once more and must end with exit 4
(`download_failed`) and no `busy` line, proving the lock let go (ROADMAP P3.46; passed on the installer of the
0.1.12 build).

**A new major version while the older one is in use** (the same check with `--older`, P3.40; 2026-12-28): from the
published 0.1.13 installer (160.0.8195.8001) to a build made for this test only, the 160 code calling itself
161.0.8195.4505. Three runs, each passed. With 0.1.13 running through the daily task's install, `thoron.exe` stayed
0.1.13's and the new one waited as `new_thoron.exe`; closing the browser put it in place. With the browser ended as
Windows ends it at a shutdown, both files stayed as they were, and the next start put the new one in place. With
0.1.13 started and closed after the marker was written, the marker still named 0.1.13. Each time the first start of
the new version found the marker, took the snapshot (`before-161.0.8195.4505`, one profile, 18 files) and opened its
window. A build of Chromium 161 itself runs through the same check before its release
([release checks](../security/SECURITY_RELEASES.md)).

The shipped `ThoronSetup.exe` holds Thoron's key, not the test key, and has none of the switches only the build for tests takes, so it
only ever asks github.com. In the Sandbox it could not be pointed at a stand-in: Windows resolved no name
at all without a network adapter, the hosts file was not used with one, and Windows' HTTP client read no
per-user proxy even five minutes after it was set (Windows' own traffic did go through it). Its own run,
with Thoron's key, comes with the first published release.

**The installer's window, an update and upstream's keys** (`thoron-qa-sandbox sandbox-mini-installer-check`, P3.28;
written 2026-12-18, not yet run). The mini installer reads `InstallLocation` of `HKCU\...\Uninstall\Thoron`: with it
the run is an update, without it a first install, and only a first install gives setup.exe `--do-not-launch-chrome`
and starts the browser itself after OK. In the Sandbox the check runs the new installer with its window (Install
and OK pressed by their IDs) on a clean Windows, again over itself, then runs upstream's installer, then the new
installer once more. Each of Thoron's runs must end with 0 and leave `HKCU\Software\Thoron` and the Uninstall key;
the first must be a first install and the two others updates, and upstream's two keys (`reg export`) must be byte
for byte the same before and after Thoron's last run.

**The shipped Setup and the next release** (P3.19; 2026-12-17; one run each of a one-off script, not yet a
tracked check). In the Sandbox with the network on, the `ThoronSetup.exe` that 0.1.5 shipped, the file of the
published release and matching its `SHA256SUMS`, was started as a person starts it (without `--scheduled`).

Over an installed 0.1.5 (159.0.8154.3405, put there by its own installer and not started yet): Setup found 0.1.9
on GitHub, downloaded its installer in 4 seconds, checked it against the signed manifest and ran it. The installer
asked; Install and then OK were pressed by their IDs. About 25 seconds after Setup's first window Setup ended with
0; then only the folder 160.0.8195.1900 was there, `thoron.exe` was 0.1.9 and Setup's download folder was empty.
Pass.

On a Windows with nothing installed: the same, and for the first 120 seconds of the installer's question nothing
was pressed. Nothing was installed in that time; once Install was pressed 0.1.9 was installed in 14 seconds, and
after OK Setup ended with 0. Pass.

So Setup waits for the installer, and the installer waits for its answer, on a first install as on an update: its
code starts the install only on Install, and Cancel is the default. In two more runs over the installed 0.1.5
where nothing pressed Install, Setup stood at "Installing Thoron 0.1.9..." until it was stopped after 15 minutes,
and 0.1.5 was left as it was. The run of 2026-12-15 (ROADMAP P3.19) did not record how Install was pressed.

Started one second after the Sandbox's network first answered, this Setup said it could not reach Thoron's
releases and waited with that message: the Setup of 0.1.5 looks once (P3.24 made later Setups try again). Started
40 seconds after the logon in a new Sandbox, it found the release.

**Which `ThoronSetup` a multi-variant release carries (ROADMAP P2.29, decided 2026-12-13).** Each build
compiles `ThoronSetup.exe` with its own compiler profile (`AVX2`, `SSE4.2`, or `ARM64`), and Authenticode
timestamps make two signatures of the same bytes differ. A release of several Windows variants therefore
ships two online installers, one per processor family:

- `ThoronSetup.exe`, taken from the `win-x64-sse4` build (`win-x64-avx2` is prepared with `--without-setup`):
  it runs on every x64 Windows PC, detects AVX2 at runtime, and installs `win-x64-avx2` on AVX2 PCs or
  `win-x64-sse4` on SSE4.2-only PCs.
- `ThoronSetup-arm64.exe`, taken from the `win-arm64-armv8` build: a native ARM64 program (verified by
  `pe-check` as `0xAA64`) that installs `win-arm64-armv8` natively on Windows-on-ARM PCs without relying on
  x64 emulation. `thoron-release release prepare` writes it under this name for `win-arm64-armv8`, so
  `combine` carries both signed installers cleanly ([TOOLS.md](TOOLS.md), section 2).

## 4. Open

- The message for code 109 could say what to do (run it from Downloads). It is Chromium's message.
