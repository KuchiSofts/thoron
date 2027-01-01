# Updates and rollback

This guide covers Windows 11. Linux development is paused. References to Linux describe earlier
[test builds](INSTALL_LINUX.md) only. No Linux update has been published.

## 1. In short

- Thoron updates itself. Every build since 159.0.8154.1300 holds Thoron's release key (made on
  2026-11-22) and checks every update against it. Releases are published since 0.1.5 (2026-12-15), and
  the About page finds the newest one.
- To update by hand instead: a portable copy as in [section 5](#5-update-a-portable-copy-by-hand); an
  installed Thoron by closing it, copying `%LOCALAPPDATA%\Thoron\User Data` somewhere as a backup, and
  running the newer release's installer, which replaces the program and keeps your profile.
- Never put an older version over a newer one. A profile that a newer Chromium version has opened cannot
  be opened by an older one. To go back, see [section 6](#6-roll-back).
- An update only replaces the program. It never deletes, moves or changes your bookmarks, passwords,
  history, tabs or extensions.

## 2. How updates work

This is in the browser and covered by its unit tests, and it works with the published releases since 0.1.5. With builds signed by Thoron's real key, an installed Thoron and a portable copy have each updated
themselves from the About page to the next build, with one relaunch and the profile kept (a portable
copy on 2026-11-23, an installed one in Windows Sandbox on 2026-11-24). On 2026-12-15 an installed Thoron
updated itself from build 3401 to the published 0.1.5 the same way. On 2026-12-17 an installed Thoron 0.1.5
and a portable copy of 0.1.5, each started and left alone, updated themselves to the published 0.1.9 ten
minutes after their start, with one relaunch (ROADMAP P3.20).
For an installed Thoron on Windows:

1. **When it looks.** 10 minutes after Thoron starts and then every 5 hours, in the update modes `auto`
   and `notify` (section 4), and every time you open the About page (`chrome://settings/help`), except in
   the mode `off`. A Thoron installed for one user also looks once a day, whether it runs or not, through
   a task in Task Scheduler (section 4).
2. **What it fetches.** Three small public files of the newest release on GitHub, from
   `https://github.com/KuchiSofts/thoron/releases/latest/download/`: `update.json` (the manifest: which
   release is the newest, and the size and SHA-256 of each of its packages), `update.json.sig` (its
   signature) and, only when a release moves to a new signing key, `update.key`.
3. **What it checks.** The signature first, before a single byte of the manifest is read. It refuses a
   manifest that is unsigned or changed, one older than a manifest it has already accepted, one that has
   expired (a manifest is good for 30 days by default and never for more than 90), one dated
   in the future (your clock may be off by up to 24 hours), and one that names a version older than yours.
4. **The download.** When the manifest names a newer release, Thoron downloads its package (a smaller
   delta package first when the release has one, the full package otherwise or when the delta fails).
   A delta holds only what changed: from 158.0.8127.3010 to .6500 an installed copy's was 31 MB, where the
   installer is 143 MB. A download is used only when its length and SHA-256 are exactly the ones in the
   signed manifest.
5. **The install.** Chromium's own installer puts the new version in place while Thoron runs, and the
   About page offers to relaunch. The new version starts with the relaunch. With a delta, Thoron first
   makes the new version's files from your installed ones, checks each of them, and the new version's own
   installer puts them in place.

**One update at a time (from Thoron 0.1.11).** From the start of a download to the end of the install, the
file `update.lock` in the update folder is held. When a copy runs twice at once (with another profile
folder), or `thoron_update.exe` runs while the browser updates, the second one leaves the files alone: its
About page shows no update line and looks again later, and `thoron_update.exe` says that another update
of this copy is running and exits with code 19. From Thoron 0.1.12 the daily task of an installed copy
takes the lock too, before it looks at the installed version: while the browser updates, it leaves the
update to the browser and ends with code 12. A ThoronSetup you start yourself takes the lock too (from
Thoron 0.1.12), before it downloads, and holds it until the installer's window is closed: while another
update of the copy runs, it says "Another update of this Thoron is running. Start Thoron Setup again once
it has finished." and ends with code 15. A first install, and a copy installed for every user, take no
lock. The lock goes with the program that held it,
also when that program is closed or crashes, so it never needs to be deleted by hand. From Thoron 0.1.12
the second browser does not download the update again once the first has put it in place: its About page
offers the relaunch right away. On Linux, the updater the browser starts ends when the browser ends, as
on Windows, so no update goes on after the lock is let go.

**What each look did (from Thoron 0.1.11).** Each look and each install writes one line into `update.log` in
the update folder: the time (UTC), what happened (looked, found a release, downloaded, installed, or why it
failed, as a short code such as `network_error_105`) and version numbers. The looks on the browser's own
schedule write theirs as the About page's do (`look_started asked=no`), and so does the daily task of a
Thoron installed for one user (`setup_ended scheduled=yes` with its exit code). From Thoron 0.1.12 an install
that failed names the installer's own exit code: `installer_failed exit=<code>` from the browser,
`installer=<code>` in ThoronSetup's line. Only 0 means the installer installed. Three codes are no failure
(from Thoron 0.1.12): 3 (Thoron is installed for every user, and the installer started that copy), 4 (a
newer version is installed) and 125 (you pressed Cancel); ThoronSetup writes them as `every_user_copy`,
`newer_installed` and `cancelled`. It holds no address, path,
user or computer name. It keeps its newest 64 KiB. The time of the last look that verified a signed manifest
is kept beside it in `last-verified`. The About page says it under the update line ("Update information last
verified on December 19, 2026"), also in the mode `off`; after 14 days without one it says instead that
Thoron hasn't been able to verify its update information since that day, so it may be missing security
fixes, and what to check. The app menu then says it too, with its own words ("Updates not verified") and a
menu item that opens the About page; when a newer release is out, the menu shows that release instead. A
copy installed for every user, which has no update folder, keeps that day in the browser's own settings
(`Local State`), so it says it as well. The newest serial any part of the copy took (a browser, or the daily
task) is kept in `update-serial` in the update folder, and an update file older than it does not count as
verified, even when the part that read it had not seen the newer one; from Thoron 0.1.13 no part installs from
such a file either. On a drive that keeps no file locks, the update goes on without one.

**New releases come in turns (from Thoron 0.1.11).** A copy that installs by itself (the mode `auto`) waits
its own share of at most 48 hours before it installs a new release, counted from the first time it saw that
release. On Windows the running browser installs it when its turn comes; on Linux it can take up to the next
look on the schedule (5 hours), and the daily task of an installed copy up to its next run (a day). The About
page says so ("it installs by itself within 13 hours") and its Check again button installs at once; a release
marked critical never waits. The share is a random number drawn on your PC for each release, so the time your
copy takes one release says nothing of when it takes the next; it is never sent anywhere and never written to
`update.log`. It is kept with the release it belongs to and the time it was first seen in the file `take-up` in
the update folder, which every browser of the copy and its daily task read, so they wait one wait (two of
them seeing a release at the same moment may each draw a share, and the one written last counts; when the file
cannot be written, the copy does not wait at all). A copy that sees an older release after a newer one (a
halted release, for example) keeps the newer one's turn, so its wait never starts again. While the
copies take a release in turns, a release found to be bad can still be halted before most of them have it.

**A version newer than the one on offer (from Thoron 0.1.11).** When the signed update information names an
older version than yours, nothing is installed and you are never sent back to it; the About page says "This
version of Thoron is newer than the release Thoron offers now, for example because it was halted after its
release, so nothing was installed. The fix or the next release comes through updates." This is what a copy
sees when its release was halted because of a problem found after it was published. It also shows on a newer
build installed by hand, on a build that came before its release was published, and on a fresh copy, from the
full installer or a portable package, that was given an older update file that has not expired yet (from
Thoron 0.1.13 a copy that ThoronSetup installed refuses such a file as `replayed`). Such a look counts as a
good one for `last-verified`.

**Installed for every user of the PC.** Such a copy is in Program Files, and only someone with
administrator rights may change it. Thoron never asks for those rights on its own, so it does not install
the update: the About page says a newer release is out, and someone with administrator rights installs it
with Thoron's installer.

**What the requests carry.** They are plain HTTPS requests for public files through the browser's own
network: no profile, no cookies or other credentials, nothing stored in the cache, no identifier and no
usage data. A redirect away from HTTPS is refused. GitHub answers with a redirect to its file host
(`objects.githubusercontent.com` or `release-assets.githubusercontent.com`). The update never opens a
profile. What the updater keeps (the serial number of the newest manifest it accepted, and the
statements that introduce a new signing key) is in
the browser's `Local State`, outside every profile. Details:
[NETWORK.md, section 7.1](../security/NETWORK.md#71-the-updater-roadmap-p320) and
[MANIFEST.md](../update/MANIFEST.md).

Starting Thoron with `--disable-background-networking` stops the looks it makes on its own; the About page
still looks when you open it (in `auto` and `notify`).

**A newer release that is not installed by itself (from Thoron 0.1.11).** A Thoron installed for every user,
one on a metered connection, a `.deb` copy on Linux and any copy in the mode `notify` still look on their
own, and when a newer release is out the app menu gets a badge and the item "Thoron `<version>` is
available", which opens the About page. A release marked critical gets the red badge and the item
"Important security update: Thoron `<version>`". Nothing is downloaded for it. The badge's short label next
to the menu button reads "Update", and the button's tooltip says an update is available.

## 3. What the About page says

Open it with `chrome://settings/help`. Opening it looks for an update and follows the update mode (section 4,
from Thoron 0.1.11): in `auto` it installs what it finds, except on a metered connection; in `notify` it
only says what is out; in `off` it does not look at all until you press **Check again**. The **Check
again** button is you asking: in `auto` it installs, on a metered connection too. Every line below is
covered by a unit test, and each was also seen in a running browser with a build that holds the key
(ROADMAP P3.9, P3.20, P3.26), except the two rows of a release its installer refused (from Thoron 0.1.12):
those rest on unit tests and on a stand-in installer until the next check in a running browser (ROADMAP
P3.47).

| The page shows | What it means |
|---|---|
| No update line | This build has no release key (a build older than 159.0.8154.1300, or one made for tests). It does not look for updates |
| Checking | It is fetching and checking the release's files |
| Updating, with a percentage | It is downloading; at 100 % the installer puts the new version in place |
| An offer to relaunch | The new version is installed. Relaunch to start it |
| Up to date | The signed manifest names the version you have. Also shown while no release with update information is published yet (the update address answers 404 and this copy has never received update information) |
| "Thoron `<version>` is available. This copy is updated by hand: close Thoron, then replace everything in its folder except User Data with the new package." | A portable copy found a newer release. See [section 5](#5-update-a-portable-copy-by-hand) |
| "Thoron `<version>` is available. Updates are set to tell you only, so it isn't installed: choose Automatic under Updates below to install it." | The mode is `notify`. Choose **Automatic** under **Updates** on the same page, and it installs |
| "Thoron `<version>` is available. Updates are off, so it isn't installed: choose Automatic under Updates below to install it." | The mode is `off` and you pressed **Check again** |
| "Updates are off, so Thoron didn't look for a new version. Press Check again to look now, or choose Automatic under Updates below." | The mode is `off`: opening the page asked nothing |
| "Thoron `<version>` is available: it downloads once this computer is on a network that isn't metered." | The mode is Automatic and the connection is metered, so opening the page did not download. In Automatic, **Check again** downloads it now. In Tell me and Off this line is not shown: their own line says the mode |
| A line that begins "Important security update." | The newer release is marked critical. Install it soon |
| "Thoron `<version>` is available, but not yet for this type of computer." | The newer release has no package for your processor variant yet |
| "Thoron `<version>` is available and needs its own installer. Download it from Thoron's releases page on GitHub." | This copy's updater is too old to apply that release. Install it with the release's installer |
| "Thoron `<version>` is available: its installer starts the copy of Thoron installed for every user of this computer instead of updating this one." | Thoron is installed for every user of this PC too, and the installer started that copy instead of updating this one (its code 3). This copy's own looks and its daily task do not download that release again; a newer release is tried as usual. In `auto`, **Check again** tries it once more, for example after the copy for every user was uninstalled. The menu's update badge stays, so a security release is not missed |
| "Thoron `<version>` is available: a newer version of Thoron is already installed for you, so this copy doesn't install it." | The installer found a newer version already installed (its code 4). This copy's own looks and its daily task do not download that release again; a newer release is installed as usual. In `auto`, **Check again** tries it once more |
| "Thoron couldn't verify the update information, so nothing was installed: `<why>` (`<code>`)." | Something about the release files did not check out. Nothing was installed |
| A red line with a **Check again** button | The look or the download failed. Nothing was installed. The button looks once more |

`<version>` is the Thoron version followed by the build version in brackets.

The `<code>` in "couldn't verify" is one of:

| Code | Why |
|---|---|
| `bad_signature` | its signature doesn't match |
| `malformed` | it is damaged or incomplete |
| `wrong_channel` | it belongs to another release channel |
| `replayed` | it is older than update information this copy already received; if it stays so for days, delete the file `update-serial` in the update folder |
| `not_yet_valid` | it is dated in the future, so check this computer's date and time |
| `expired` | it is out of date, so check this computer's date and time |
| `downgrade` | it names a version older than this one |

A failed look or download says what went wrong in plain words: no internet connection (with the network
error), the update server not available (with its HTTP status), update information that went missing after
this copy had received some (HTTP 404), a redirect to an address that isn't secure, a download folder that
could not be made, a download that didn't pass the security check, or an installer that didn't finish. Each
line and what to do is on the wiki's
[Troubleshooting](https://github.com/KuchiSofts/thoron/wiki/Troubleshooting#update-messages) page, which the
line's "Learn more" link opens.

## 4. The update modes

| Mode (the switch) | What Thoron does on its own | When you open the About page |
|---|---|---|
| `auto` (Automatic, the default) | Looks 10 minutes after the start and every 5 hours, downloads and installs what it finds, and the new version starts with the next start. On a metered connection it only tells | Looks and installs, except on a metered connection |
| `notify` (Tell me) | Looks 10 minutes after the start and every 5 hours and only tells: a badge on the app menu (section 2). The daily task does nothing | Looks and only tells |
| `off` (Off) | Nothing | Asks nothing until you press **Check again**, which looks and only tells |

A look that you ask for always shows its answer, in every mode.

**The daily task (installed for one user).** The installer registers a task in Task Scheduler for your
account, named `ThoronUpdateTaskUser` followed by your account's ID. It runs `ThoronSetup.exe --scheduled`
from Thoron's version folder with your own rights, so there is never an administrator prompt. It runs once
a day at a random time between 12:00 and 13:00, or as soon as the PC is on again when it was off then, and
only with a network. ThoronSetup reads the same update mode: in `notify` and `off` it stops there. In
`auto` it fetches the same three small files and checks them the way the browser does. When a newer release
of your build (AVX2 or SSE4) is out, it downloads that release's installer, checks its size and SHA-256
against the signed manifest, and runs it silently. From Thoron 0.1.11 it first waits its turn (a release
marked critical does not wait; see "New releases come in turns" above), and each run writes one line into
`update.log` in the update folder.

What ThoronSetup checks, whether the task runs it or you do (from Thoron 0.1.11):

- the manifest is signed by a trusted key, is for its channel and has not expired, as in the browser;
- its serial is not lower than the highest one ThoronSetup accepted before, kept in the file `update-serial`
  in the program folder (from 0.1.13 also not lower than the one the browser accepted, in the update folder),
  so an older signed manifest cannot be played back;
- each of the three small files arrives within 30 seconds, and the installer download keeps moving (at
  least 256 KiB a minute), or ThoronSetup stops with a message and tries again the next day;
- the installer is written to disk in pieces, in a new folder with a random name under your temporary
  folder, checked against the size and SHA-256 the signed manifest names, and held open from that check
  until it has run, so that nothing can change it in between; the folder is deleted afterwards;
- when you run it by hand on a PC where Thoron is installed for every user, the installer starts that copy
  instead of installing one for you (the installer's code 3), and when a newer version is installed it
  installs nothing (code 4). Both times the installer's own window shows an error with the code, and then
  Setup says what happened in a message of its own and ends with 16 or 17. If you press Cancel in the
  installer's window, Setup says the install was cancelled and ends with 18. After 3 or 4 the copy keeps
  the release as refused in the file `refused-release` of its update folder: the daily task does not
  download it again, says so and why, and ends with 16 or 17 (`refused_before` in `update.log`), and
  neither do the browser's own looks, until a newer release comes; a run of ThoronSetup by hand, or
  **Check again** in `auto`, tries it once more, and an install that works, or going back to the version
  before, removes the file. If the copy for every user is uninstalled later, the release stays refused
  until one of those, and the app menu's badge shows meanwhile. The same version is installed
  again as a repair and counts as installed. A running Thoron keeps running, and the new version
starts with its next start. On a metered connection it downloads nothing and tries again the next day.
Each update registers the task again for the new version; if you switched the task off in Task
Scheduler, it stays off. Uninstalling Thoron removes the task (one exception is below). A Thoron installed for every user of the PC
has no task: someone with administrator rights updates it.

If you once ran the installer of Thoron 0.1.13 or older as administrator, Windows gave the task to the
administrators, and an update, which has no such rights, may not change it. The task went on naming the
version folder of that day and did nothing once that folder was gone; Thoron still looked for updates while it
was open. From Thoron 0.1.14 the update then makes a second task, with `-own` at the end of its name, which
works as the first did and stays off if you had switched the first off. `update.log` says so
(`daily_task state=second_name`). Uninstalling Thoron without administrator rights leaves the first task in
Task Scheduler, where an administrator can delete it; it starts nothing. The installer of 0.1.14 or later, run
as administrator, makes a task that your updates and the uninstall can change. If you go back from 0.1.14 to
0.1.13, that version does not know the second task: it does nothing until you update again.

When Windows takes neither task, `update.log` says `daily_task state=none`, the file `no-daily-task` in the
update folder marks it, and in the mode `auto` the About page adds, after the day of the last verified look:
"Windows did not accept Thoron's daily check for updates, so Thoron looks for updates only while it is open."

**Setting the mode (from Thoron 0.1.11).** Open `chrome://settings/help` and choose **Automatic**, **Tell
me** or **Off** under **Updates**. The choice is kept in the file `update-mode` in the `Application`
folder, which the browser, its About page and the daily task all read; without that file the mode is
`auto`. The switch is there for a Thoron installed for one user and for a portable copy. A Thoron installed
for every user has no switch: its `Application` folder is in Program Files, so its mode is the
administrator's, set in the same file. A `.deb` copy on Linux has none either: it is updated by apt and
only tells. When the file cannot be written (a write-protected drive), the page says so and keeps the mode
before. The update line follows the new mode at once, as if the page had just been opened: Automatic
installs what is out (on a metered connection it waits, and **Check again** downloads it), Tell me says
what is out, and Off says it did not look. Choosing Tell me or Off while an update downloads stops the
download at once: what an earlier, broken download left is kept, and the download running at the change
starts again later, in Automatic. An install that already began finishes. Off takes the app menu's badge away, also after Thoron is started again. A copy
that already installed an update still offers its relaunch in every mode.

Without the browser, Thoron's updater `thoron_update.exe`, which only the portable package holds in its
version folder, sets the same file. For a portable copy:

```powershell
& "<folder>\ThoronPortable\Application\<version>\thoron_update.exe" --root "<folder>\ThoronPortable\Application" --mode notify
```

Put `auto`, `notify` or `off` at the end. `--mode` with nothing after it prints the mode in use. An
installed Thoron has no `thoron_update.exe`; without the browser, write the word into the file yourself:

```powershell
Set-Content -Path "$env:LOCALAPPDATA\Thoron\Application\update-mode" -Value off
```

## 5. Update a portable copy by hand

A portable copy updates itself from its About page, as in section 2. When you prefer to do it yourself,
there are two ways.

### With Thoron's updater (keeps the version before)

1. Download the new `thoron-<version>-<variant>-portable.zip` for the **same variant** as your copy (the
   file `variant` in your folder names it) and **check it**
   ([Verifying downloads](../../README.md#verifying-downloads)). The updater takes the file as it is given:
   checking it is your part here, as checking the signed manifest is the browser's later.
2. Close Thoron: every window.
3. In a command prompt, run the updater of the version you have (the folder `current` names), with the
   new version's number:

       "<folder>\Application\<your version>\thoron_update.exe" --root "<folder>\Application" --apply-package "<download>\thoron-<version>-<variant>-portable.zip" --version <version>

   It unpacks only the new version beside yours, puts it in place and refreshes `Thoron.exe`. The last
   lines say `done` and `launcher: current`. Exit code 0 means it worked; anything else means nothing was
   switched.
4. Start `Thoron.exe`. The About page shows the new version, and section 6 can go back to the old one.

### By copying the files

1. **Back up first.** Close Thoron and copy the whole `ThoronPortable` folder, with `User Data`, to
   another place. This copy is your way back ([section 6](#6-roll-back)).
2. Download the new `thoron-<version>-<variant>-portable.zip` for the **same variant** as your copy (the
   file `variant` in your folder names it), check it
   ([Verifying downloads](../../README.md#verifying-downloads)), and unpack it somewhere else.
3. Make sure Thoron is closed: every window.
4. In your portable folder, delete `Thoron.exe`, `README.txt`, `variant` and the `Application` folder.
   **Keep `User Data`.**
5. Copy everything inside the new package's `ThoronPortable` folder into your portable folder.
6. Start `Thoron.exe`. The About page shows the new version.

The update mode is kept in `Application`, so after this it is `auto` again; set it once more if you had
changed it (section 4). Your folder now holds one version only, so the updater's rollback has nothing to
go back to: your backup from step 1 is the way back.

## 6. Roll back

### A portable copy: the version before

A portable copy's `Application` folder can hold two versions: the one that starts and the one before it.
The file `Application\current` names both. The version before is kept when Thoron's updater put the
update in place (section 5, with Thoron's updater); an update by copying the files keeps no version
before.

From Thoron 0.1.13 a portable copy can go back to the preceding version from the About page.
The same steps were tested on a per-user Linux installation.

1. Open the About page (`thoron://settings/help`). The line "Go back to Thoron 160.0.8195.8000" (the build
   number, as the version folders are named) is there when the folder holds a version before, Thoron runs on
   the copy's own profile folder (not another `--user-data-dir`) and no update is being checked, downloaded,
   installed or waits for a relaunch. When the update crossed a major version and there is no copy of your
   profile from before it, the line says so. It never offers a version older than Thoron
   0.1.11, which would update to the version you left again.
2. Click **Go back** and read the warning. Within one major version your profile stays as it is. After an
   update across a major version it is put back as it was before that update (the warning names the day), and
   what changed in it since is lost (what goes back is the same as for [an installed
   Thoron](#an-installed-thoron), below). An extension you added or that updated since may have to be
   installed again.
3. Click **Go back** in the warning. If the update crossed a major version and the snapshot from before it
   does not verify, a second warning asks whether to go back anyway, keeping the profile as it is.

Thoron starts again in the older version; nothing is downloaded. When you call the restart off (a page asks
"Leave this site?" and you stay, or a download is still running), nothing goes back, and closing Thoron later
does not go back either. Within one major version, or when the
profile was kept, your tabs open again. The version you left is skipped until a newer one comes out. If it
did not work, Thoron starts as it was and the About page says why. A copy locked with a passphrase asks for
it twice, once for the start that goes back and once for the older version. On Linux without zenity and
kdialog a locked copy cannot ask then: go back from the command line.

The command line goes back too, also when Thoron does not start. Close Thoron, then see what the folder holds,
with the `thoron_update.exe` of any version folder in `Application`:

```powershell
& "<folder>\ThoronPortable\Application\<version>\thoron_update.exe" --root "<folder>\ThoronPortable\Application" --status
```

It prints three lines: `current:` the version that starts, `previous:` the version before it (or `none`),
and `mode:` the update mode. When there is a version before, roll back to it:

```powershell
& "<folder>\ThoronPortable\Application\<version>\thoron_update.exe" --root "<folder>\ThoronPortable\Application" --rollback
```

The first time it only says what it would do (exit code 16). Close Thoron, then run it again with
`--confirm` at the end. It prints `done`, and the next start of `Thoron.exe` runs the version before. It
deletes nothing: roll back again to go forward again. With `previous: none` it prints
`nothing_to_roll_back`.

On Linux the program is `thoron_update`, with the same options, for a portable copy and for one installed for
you alone, whose folder is `~/.local/share/thoron`:

```bash
~/.local/share/thoron/Application/<version>/thoron_update --root ~/.local/share/thoron/Application --rollback
```

To put the profile back as well, as it was before the update, add
`--restore-profile "<folder>\ThoronPortable\User Data" --snapshots "<folder>\ThoronPortable\Snapshots"`.
That works when the update took a snapshot (section 5: add
`--snapshot-profile "<folder>\ThoronPortable\User Data" --snapshots "<folder>\ThoronPortable\Snapshots"`
to the `--apply-package` command). What changed in the profile since the update is then lost, and the
command says so before it asks for `--confirm`. Every file of the snapshot is checked first: if one does
not verify, nothing is changed (exit code 17).

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | The command is not one the updater knows |
| 10 | `--status`: no version starts in that folder (check the `--root` path) |
| 14 | A rename or a write failed; the version that started before still does |
| 15 | `--rollback`: there is no version before the current one |
| 16 | `--rollback`: it said what it would do; run it again with `--confirm` |
| 17 | `--rollback`: there is no snapshot from before the update, or it does not verify; nothing changed |

PowerShell shows the exit code of the last command with `$LASTEXITCODE`.

A rollback from the command line changes the program only, never the profile, unless you add `--restore-profile`.
After an update to a new Chromium major
version, the older version may not open the profile any more: that is what the profile snapshot below is
for, and until it is used, what your own backup is for.

### A portable copy: your backup

1. Close Thoron.
2. Rename your portable folder (for example to `ThoronPortable new`). Do not delete it before the old
   copy works.
3. Put the copy you made before the update in its place.
4. Start `Thoron.exe`.

What you did after the backup (new bookmarks, saved passwords, open tabs) is only in the renamed folder.

### A new version that crashes at start

From Thoron 0.1.11, a portable copy on Windows watches the first starts of a new version. From 0.1.13 so do a
Thoron installed for you on Windows, and on Linux a portable copy and one installed for you. A start that
crashes before the browser is ready (with a crash report left by Thoron's crash handler, which sends nothing)
is counted; a start you close, or one ended by Task Manager, a power cut or signing out, is not. One good start
clears the count. After three crashed starts in a row, Thoron goes back to the version before by itself, starts
it, and skips the failed release until a newer one comes. The About page says so, and an older version from
0.1.13 on also says "Update undone: it crashed at start" in the app menu the first time it runs.

- A portable copy, and a copy on Linux, still have the version before in their folder, so they need no network.
  On Windows a copy locked with a passphrase has no crash handler, so nothing is counted on it. On Linux a
  locked copy goes back too, and asks for the passphrase again.
- A Thoron installed on Windows downloads the older release's installer again, in Setup's window, in every
  update mode and on a metered connection. Setup says at the end what it did, and how to go back by hand when it
  could not. Close its window to keep the newer version: Thoron then opens it at the next start.
- A copy installed for every user, and one of the `.deb` package, are not watched.

Within one major version your profile stays as it is. When the update crossed a major version (from 160 to
161, for example), the older version could not read all of a profile the newer one changed. From 0.1.13 Thoron
then asks you before it opens any profile (ROADMAP P3.52):

- **Go back and put my profile back** (recommended): your bookmarks, settings, saved passwords, history,
  cookies, autofill data and open tabs are as they were before the update, and what changed in them since is
  lost. The question names the day of the snapshot. A profile you added since stays. What extensions and sites
  stored stays as it is, and an extension you added or that updated since may have to be installed again. Site
  icons are not in the snapshot: the older version empties them when the newer one moved them ahead, and they
  come back as you browse. It is offered when the snapshot from before the update (below) verifies.
- **Go back and keep my profile as it is:** the older version empties what the newer one moved ahead (autofill
  data, site icons, top sites), and may not show history, passwords or cookies it cannot read.
- **Try this version again:** nothing changes. If it crashes again, Thoron asks again.
- **Close Thoron:** nothing changes, and the next start asks again. Choose it to copy your profile folder first.

On Linux the question needs `zenity`, `kdialog` or `xmessage`. Without one of them nothing changes: Thoron says
so where it was started from and opens the new version once more.

Every file is copied beside the profile and checked before the first one is replaced, so a damaged snapshot or
a full disk changes nothing. While the question is open or the profile is being put back, a second start of
Thoron ends by itself. If the PC goes off while files are being replaced, the next start puts the whole snapshot
back before it opens anything, and `update.log` says `restore_finished`. If the PC goes off before that, nothing was
changed. The repair is tried three times. If it still can't be done (the disk is full, or the snapshot no longer
verifies), the log says `restore_not_finished` and Thoron opens the profile as it is, part older and part newer:
close it and put the snapshot back with the command line (below). A snapshot that the command line took from another
folder is put back by running that command again.

A file that another program holds open is tried for a moment and then left as it is, with what belongs to it; Thoron
tells you that the profile is not whole and asks again.

`update.log` has one line for each step: `start_crashed` for a counted crash, `start_asked` with the answer
(`put_back`, `keep`, `try_again`, `closed` or `not_asked`), `start_handed_off` or `start_fell_back` for a way
back, `start_fall_back_failed` with the reason for one that did not work, and `start_given_to_older` when the
newer version was started after the way back and made room for the older one.

### The profile snapshot

Before an update to a new major version, Thoron is meant to take a snapshot of what matters most in
every profile: `Local State` and, of each profile, the bookmarks, settings, saved passwords, history,
cookies, autofill, shortcuts, top sites and the open windows and tabs (from 0.1.13 also the encrypted copies
Chromium 160 keeps of the bookmarks and the tabs, which it reads first). Every file is copied and checked,
every database is checked by SQLite, the snapshot is kept next to `User Data` and never inside it, and the
last two are kept. From 0.1.13, locking a portable copy with a passphrase and removing the lock delete its
snapshots: one from before a lock would hold your passwords outside it, and one from a removed lock needs a key
that is gone.

The snapshots are in a folder named `Snapshots` next to `User Data` (for a profile folder of another name,
`<name>-snapshots` next to it). On Linux only you can read them. Uninstalling Thoron with "Also delete
browsing data" ticked deletes them with the profile; unticked, both stay. A portable copy keeps them in
`Snapshots` inside its own folder: they go when you delete that folder, as nothing uninstalls a portable
copy. Snapshots you made with the command line into another folder (`--snapshots`) are yours to delete.

A portable copy's updater takes such a snapshot when you ask for it (`--snapshot-profile` with
`--apply-package`, section 5) and puts it back with `--rollback --restore-profile`, after saying what is lost
and waiting for `--confirm` (above).

From Thoron 0.1.11 the browser also takes one by itself: when it installs a new major version, it notes
that a snapshot is owed, and the new version takes it at its first start, before it opens any profile. The
profiles are closed then, so the copy is whole, and it is the profile the version before left. The snapshot
is named for the new version, which is the name `--rollback --restore-profile` looks for. It is taken only
for the copy's own profile folder (a start with another `--user-data-dir` leaves it for the next normal
start), and only when the profiles hold less than 2 GB, so the first start never waits long. A database
that was already damaged is kept and counted, as the command line does. A snapshot that fails never stops
Thoron from starting and never costs an older one: the failure goes into `update.log`, and a start that
was cut off is not tried again. From 0.1.12 the half copy such a start left is removed at the next start,
whichever version that is (a minor update, the next major version, or the older one), and a whole earlier
snapshot it had set aside gets its name back. From 0.1.12, if the new version cannot read the marker that asks for the
snapshot at its first start (another program holds it), or can read it but not remove it, it takes no
snapshot at a later start either: by then it has opened the profiles, and a snapshot of them would not be
the profile the version before left (`snapshot_dropped reason=opened` in `update.log`). From 0.1.13 the About
page says, under "Go back to Thoron", when there is no copy of your profile from before such an update;
`update.log` says why. A minor update takes none. The About page puts the snapshot back when it goes back
across a major version: an installed Thoron's from 0.1.12 (below), a portable copy's from 0.1.13 (above).

### An installed Thoron

From Thoron 0.1.12, a Thoron installed for you can go back to the release it ran before, from the About
page. The copy notes, in `installed-release` and `previous-release` in its `Update` folder, which release
it runs and which one it ran before. Only 0.1.12 and later write them, so the way back is there once
such a copy has updated from a release it recorded: after its first update when ThoronSetup 0.1.12 or later
installed it, and after its second when it was installed by hand from a full installer or came to 0.1.12
by an update from an older release.

1. Open the About page (`thoron://settings/help`). The line "Go back to Thoron 0.1.x" is there when the
   copy has a version before, Thoron runs on its own profile folder (not another `--user-data-dir`) and
   no update is being checked, downloaded, installed or waits for a relaunch.
2. Click **Go back** and read the warning: the older version lacks the newer one's fixes (its security
   fixes, when the newer release was a security release). After an update across a major version, your
   bookmarks, settings, saved passwords, history, cookies, autofill data, address bar suggestions, most
   visited sites and open tabs are put back as they were before that update, so what changed in them
   since is lost; the rest of the profile stays as it is, and site icons may be lost.
3. Click **Go back** in the warning. If the update crossed a major version and the snapshot from before it
   does not verify, a second warning asks whether to go back anyway, keeping the profile as it is: the
   older version then erases what the newer one moved ahead in some databases (autofill data, site icons
   and top sites) and keeps the rest.
4. Thoron closes and Thoron Setup's window says what it does: it downloads that release's installer again
   (in every update mode and on a metered connection, since you asked for it), checks it against the size
   and SHA-256 the signed manifest gave when that release was installed, waits until Thoron has closed,
   puts the snapshot back when the update crossed a major version, installs the older release, and starts
   Thoron again. Closing Setup's window while it downloads or waits stops it, and nothing has changed.
   Starting Thoron meanwhile only shows Setup's window.

The release you left is skipped until a newer one comes out, by the browser and by the daily task. From
0.1.12 this holds also when a file in the newer version's folder was held open and the folder stays with
it: that folder is no installed version for Setup. If
the download or the check fails, nothing changes. If the snapshot cannot be put back whole, nothing is
installed: the newer version stays and updates any older files that did come back, Setup says so, and the
snapshot stays in `Snapshots` beside `User Data`. If the installer fails, or the older version is not in
the program folder afterwards, the newer version stays, with the profile as the snapshot put it back.
Setup starts Thoron again in each case. Each step goes into `update.log`. A copy installed
for every user has no way back from the About page: reinstall the older release as its administrator.
After three crashed starts of a new version an installed Thoron goes back by itself from 0.1.13 (above).
If you start Thoron with another `--user-data-dir`, the daily task's installs keep no `previous-release`
(the browser's own installs still do). From Thoron 0.1.12, starting an older version of 0.1.12 or later
never moves or deletes your profile.

## 7. Comes later

| What | Stage |
|---|---|
| The same on Linux (a portable copy, a per-user install with a systemd user timer; a `.deb` copy is updated by apt) | P3.23 |
| The badge for a release not installed, checked for a copy installed for every user, a metered connection and a `.deb` copy | P3.33 |
