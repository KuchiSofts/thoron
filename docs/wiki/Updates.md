# Updates

Thoron updates itself from signed releases on GitHub. An update only replaces the program: it never
deletes, moves or changes your bookmarks, passwords, history, tabs or extensions.

Status: the updater is in the browser and covered by its unit tests. With builds signed by Thoron's real
release key, an installed Thoron and a portable copy have each updated themselves from the About page to the
next build, with one relaunch and the profile kept. Releases are published since 0.1.5, and on 2026-12-15 an
installed Thoron updated itself from build 3401 to the published 0.1.5 this way. On 2026-12-17 an installed
Thoron 0.1.5 and a portable copy of 0.1.5, each started and left alone, updated themselves to the published
0.1.9 ten minutes after their start, with one relaunch. You can also update by hand
([below](#updating-by-hand)).

## How it works

These steps are for an installed Thoron on Windows.

1. When it looks. 10 minutes after Thoron starts and then every 5 hours (in the update mode `auto`), and
   every time you open the About page (`chrome://settings/help`). A Thoron installed for one user also looks
   once a day through a task in Task Scheduler, whether it runs or not.
2. What it fetches. Three small public files of the newest release, from
   `https://github.com/KuchiSofts/thoron/releases/latest/download/`: `update.json` (the manifest: which
   release is the newest, and the size and SHA-256 of each of its packages), `update.json.sig` (its
   signature) and, only when a release moves to a new signing key, `update.key`.
3. What it checks. The signature comes first, before a single byte of the manifest is read. Then it refuses
   a manifest that is older than one it has already accepted, one that has expired (a manifest is good for
   30 days by default and never for more than 90), one dated in the future (your clock may be off by up to
   24 hours), and one that names a version older than yours.
4. The download. When the manifest names a newer release, Thoron downloads its package. It tries a smaller
   delta package first, when the release has one, and the full package otherwise or when the delta fails. A
   download is used only when its length and SHA-256 are exactly the ones in the signed manifest. A download
   that breaks goes on where it stopped, also after a restart.
5. The install. Chromium's own installer puts the new version in place while Thoron runs. The About page,
   and the browser's menu, then offer to relaunch, and the new version starts with the relaunch.

A delta holds only what changed. From build 158.0.8127.3010 to .6500 an installed copy's delta was 31 MB,
where the installer is 143 MB. For a portable copy a delta is about 2 % of the package.

On a metered connection the looks Thoron makes on its own fetch the three small files and download no
package. A look you ask for on the About page still updates.

An updater that is too old to apply a release by itself never tries: it fetches the release's full package
and hands the update to the updater inside it, after checking that updater's hash, or it tells you to use
the release's installer.

Before a release is published, the updater of the release before it must have installed it.

### What the requests carry

They are plain HTTPS requests for public files through the browser's own network: no profile, no cookies or
other credentials, no referrer, nothing stored in the cache, no identifier and no usage data. The
User-Agent is `Thoron-Update` instead of the browser's, so not even the version goes along. A redirect away
from HTTPS is refused. GitHub answers with a redirect to its file host (`objects.githubusercontent.com` or
`release-assets.githubusercontent.com`). A proxy set in Windows is used, as for any page.

The update never opens a profile. What the updater keeps (the serial number of the newest manifest it
accepted, and the statements that introduce a new signing key) is in the browser's `Local State`, outside
every profile.

Starting Thoron with `--disable-background-networking` stops the looks it makes on its own. The About page
still looks when you open it.

### Installed for every user of the PC

Such a copy is in Program Files, and only someone with administrator rights may change it. Thoron never
asks for those rights, so it does not install the update. The About page says that a newer release is out,
and someone with administrator rights installs it with Thoron's installer. There is no daily task for such a
copy.

## What the About page says

Open it with `chrome://settings/help`. Opening it counts as asking for an update, in every update mode.
The two rows of a release its installer refused (from Thoron 0.1.12) rest on unit tests and on a stand-in
installer until the next check in a running browser.

| The page shows | What it means |
|---|---|
| No update line | This build has no release key (an older build, or one made for tests). It does not look for updates |
| Checking | It is fetching and checking the release's files |
| Updating, with a percentage | It is downloading. At 100 % the installer puts the new version in place |
| An offer to relaunch | The new version is installed. Relaunch to start it |
| Up to date | The signed manifest names the version you have. Also shown while no release with update information is published yet (the update address answers 404 and this copy has never received update information) |
| "Thoron `<version>` is available. This copy is updated by hand: close Thoron, then replace everything in its folder except User Data with the new package." | A portable copy found a newer release ([update it by hand](#a-portable-copy)) |
| "Thoron `<version>` is available, but not yet for this type of computer." | The newer release has no package for your processor variant yet |
| "Thoron `<version>` is available and needs its own installer. Download it from Thoron's releases page on GitHub." | This copy's updater is too old to apply that release. Install it with the release's installer |
| "Thoron `<version>` is available: its installer starts the copy of Thoron installed for every user of this computer instead of updating this one." | Thoron is installed for every user of this PC too, and the installer started that copy. This copy's own looks and its daily task do not download that release again; in `auto`, **Check again** tries it once more |
| "Thoron `<version>` is available: a newer version of Thoron is already installed for you, so this copy doesn't install it." | The installer found a newer version already installed. This copy's own looks and its daily task do not download that release again; in `auto`, **Check again** tries it once more |
| "Thoron couldn't verify the update information, so nothing was installed: `<why>` (`<code>`)." | Something about the release files did not check out. Nothing was installed |
| A red line with a **Check again** button | The look or the download failed. Nothing was installed. The button looks once more |
| "Update information last verified on `<date>`." under the update line | The day of the last look that verified the signed update information |
| "Thoron hasn't been able to verify its update information since `<date>`, so it may be missing security fixes." under the update line | No look has verified the update information for 14 days. The app menu says it too ("Updates not verified"), unless it shows a newer release. Check the internet connection and the PC's date and time, or get the newest version from the releases page |

`<version>` is the Thoron version followed by the build version in brackets ([Versions](Versions)). The
reasons and the failures in the last two lines are listed on
[Troubleshooting](Troubleshooting#update-messages).

## The update modes

| Mode | What Thoron does on its own | When you open the About page |
|---|---|---|
| `auto` (the default) | Looks 10 minutes after the start and every 5 hours. An installed Thoron downloads and installs what it finds, and the new version starts with the next start. A portable copy only looks | Looks, and an installed Thoron installs what it finds |
| `notify` | Meant to tell you that a newer version is out and install only when you ask. Today the browser looks on its own only in `auto`, so in `notify` it looks when you open the About page, and the daily task does nothing | The same |
| `off` | Nothing | The same |

A look that you ask for always shows its answer, in every mode.

### Setting the mode

A switch in Settings comes later. Today the mode is kept in the file `update-mode` in the `Application`
folder, and without that file it is `auto`. The browser and the daily task both read it.

For an installed Thoron, write the word into the file yourself (PowerShell):

```powershell
Set-Content -Path "$env:LOCALAPPDATA\Thoron\Application\update-mode" -Value off
```

For a portable copy, use its updater, `thoron_update.exe`, which is in its version folder:

```powershell
& "<folder>\ThoronPortable\Application\<version>\thoron_update.exe" --root "<folder>\ThoronPortable\Application" --mode notify
```

Put `auto`, `notify` or `off` at the end. `--mode` with nothing after it prints the mode in use.

### The daily task

The installer registers a task in Task Scheduler for your account, named `ThoronUpdateTaskUser` followed by
your account's ID. It runs `ThoronSetup.exe --scheduled` from Thoron's version folder with your own rights,
so there is never an administrator prompt, and it stores no password.

- It runs once a day at a random time between 12:00 and 13:00, or as soon as the PC is on again when it was
  off then, and only with a network.
- In `notify` and `off` it stops there. In `auto` it fetches the same three small files and checks them the
  way the browser does.
- When a newer release of your build (AVX2 or SSE4) is out, it downloads that release's installer, checks its
  size and SHA-256 against the signed manifest, and runs it silently. A running Thoron keeps running, and the
  new version starts with its next start.
- On a metered connection it downloads nothing and tries again the next day.
- Each update registers the task again for the new version. If you switched the task off in Task Scheduler,
  it stays off.
- If you once ran the installer of Thoron 0.1.13 or older as administrator, Windows does not let an update
  change that task. From Thoron 0.1.14 the update makes a second one, with `-own` at the end of its name. The
  first does nothing once its version's folder is gone. When Windows takes neither, the About page says, in
  `auto`, that Thoron looks for updates only while it is open.
- Uninstalling Thoron removes the task. Only a task that an installer of 0.1.13 or older made as administrator
  can stay; it starts nothing, and an administrator can delete it. The browser's own command-line switches do not reach it: the mode
  `off`, or switching the task off in Task Scheduler, stops it.

## A portable copy

A portable copy updates itself from its About page. Its updater unpacks the new
version beside the old one, puts it in place and refreshes `Thoron.exe`, and the relaunch runs it. Your
profile is not touched.

### By hand, with Thoron's updater

This keeps the version before, so you can go back to it.

1. Download the new `thoron-<version>-<variant>-portable.zip` for the same variant as your copy (the file
   `variant` in your folder names it) and check it ([Verifying downloads](Verifying-downloads)). The updater
   takes the file as it is given: checking it is your part here.
2. Close Thoron: every window.
3. In a command prompt, run the updater of the version you have (the one `current` names), with the new
   version's number:

   ```
   "<folder>\Application\<your version>\thoron_update.exe" --root "<folder>\Application" --apply-package "<download>\thoron-<version>-<variant>-portable.zip" --version <version>
   ```

   The last lines say `done` and `launcher: current`. Exit code 0 means it worked; anything else means
   nothing was switched.
4. Start `Thoron.exe`. The About page shows the new version.

To be able to put the profile back as well, add
`--snapshot-profile "<folder>\ThoronPortable\User Data" --snapshots "<folder>\ThoronPortable\Snapshots"` to
that command. The snapshot holds what matters most in every profile (bookmarks, settings, saved passwords,
history, cookies, autofill, open windows and tabs), each file copied and checked, and is kept next to
`User Data`, never inside it.

### By hand, by copying the files

1. Back up first: close Thoron and copy the whole `ThoronPortable` folder, with `User Data`, to another
   place. This copy is your way back.
2. Download the new package for the same variant, check it, and unpack it somewhere else.
3. Make sure Thoron is closed: every window.
4. In your portable folder, delete `Thoron.exe`, `README.txt`, `variant` and the `Application` folder. Keep
   `User Data`.
5. Copy everything inside the new package's `ThoronPortable` folder into your portable folder.
6. Start `Thoron.exe`. The About page shows the new version.

The update mode is kept in `Application`, so after this it is `auto` again. Your folder now holds one
version only, so the updater has nothing to roll back to: your backup from step 1 is the way back.

## Roll back

Never put an older version over a newer one. A profile that a newer Chromium version has opened cannot be
opened by an older one.

### A portable copy: the version before

A portable copy's `Application` folder can hold two versions: the one that starts and the one before it.
The version before is kept when Thoron's updater put the update in place; an update by copying the files
keeps none.

From Thoron 0.1.13 you go back from the About page: "Go back to Thoron 160.0.8195.8000", then **Go back**, then
**Go back** again in the warning. Thoron starts again in the version before, and nothing is downloaded. After an
update across a Chromium major version your profile is put back as it was before that update, once you agreed. A
Thoron installed for you on Linux does the same.

From the command line, also when Thoron does not start:

1. Close Thoron.
2. See what the folder holds, with the `thoron_update.exe` of any version folder:

   ```powershell
   & "<folder>\ThoronPortable\Application\<version>\thoron_update.exe" --root "<folder>\ThoronPortable\Application" --status
   ```

   It prints `current:` (the version that starts), `previous:` (the version before it, or `none`) and
   `mode:` (the update mode).
3. Roll back with `--rollback` in place of `--status`. The first time it only says what it would do (exit
   code 16).
4. Run it again with `--confirm` at the end. It prints `done`, and the next start of `Thoron.exe` runs the
   version before.

It deletes nothing: roll back again to go forward again. With `previous: none` it prints
`nothing_to_roll_back`.

To put the profile back too, as it was before the update, add
`--restore-profile "<folder>\ThoronPortable\User Data" --snapshots "<folder>\ThoronPortable\Snapshots"`. That
works when the update took a snapshot. What changed in the profile since the update is then lost, and the
command says so before it asks for `--confirm`. Every file of the snapshot is checked first: if one does not
verify, nothing is changed.

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | The command is not one the updater knows |
| 10 | `--status`: no version starts in that folder (check the `--root` path) |
| 14 | A rename or a write failed. The version that started before still does |
| 15 | `--rollback`: there is no version before the current one |
| 16 | `--rollback`: it said what it would do. Run it again with `--confirm` |
| 17 | `--rollback`: there is no snapshot from before the update, or it does not verify. Nothing changed |

PowerShell shows the exit code of the last command with `$LASTEXITCODE`.

### A portable copy: your backup

1. Close Thoron.
2. Rename your portable folder (for example to `ThoronPortable new`). Do not delete it before the old copy
   works.
3. Put the copy you made before the update in its place, and start `Thoron.exe`.

What you did after the backup (new bookmarks, saved passwords, open tabs) is only in the renamed folder.

### A new version that crashes at start

After three starts in a row that crashed, a portable copy and a Thoron installed for you go back to the version
before by themselves and skip the failed release (from Thoron 0.1.13 on Linux too). When that update crossed a
Chromium major version, Thoron 0.1.13 and later ask first what happens to your profile: put it back as it was
before the update, keep it as it is, start the new version once more, or close. Nothing changes before you
answer.

### An installed Thoron

From Thoron 0.1.12, a Thoron installed for you goes back to the release it ran before from the About page:
"Go back to Thoron 0.1.x", then **Go back**, then **Go back** again in the warning. Thoron closes, Thoron
Setup downloads that release's installer again, checks it against the size and SHA-256 recorded when that
release was installed, installs it and starts Thoron again. The release you left is skipped until a newer
one comes out. When the update crossed a Chromium major version, the snapshot taken before it is put back
first: your bookmarks, settings, saved passwords, history, cookies, autofill data, address bar
suggestions, most visited sites and open tabs, so what changed in them since is lost; the rest of the
profile stays as it is, and site icons may be lost. If that snapshot does not verify, a second warning
asks first. The line is there once a 0.1.12 or later copy has updated from a release it recorded
(after the first update when ThoronSetup 0.1.12 or later installed it, else after the second), while no
update is under way and Thoron runs on its own profile folder, and not on a copy installed for every
user. Before you install a newer version by hand, close Thoron and copy
`%LOCALAPPDATA%\Thoron\User Data` somewhere.

## Updating by hand

Every build since 159.0.8154.1300 holds Thoron's release key (made on 2026-11-22) and checks every update
against it, so Thoron finds the published releases by itself. To update by hand instead:

- Update a portable copy by hand, as above.
- Update an installed Thoron by closing it, copying `%LOCALAPPDATA%\Thoron\User Data` somewhere as a backup,
  and running the newer installer. It replaces the program and keeps your profile.
- ThoronSetup run by hand while Thoron or its daily task updates the same copy says so and stops, with exit
  code 15 (from 0.1.12); start it again once that update has finished.

## On Linux

- The `.deb` is updated by apt, from Thoron's signed APT repository, which goes live with the first Linux release
  ([Install on Linux](Install-on-Linux#updates-through-apt)).
- A portable copy and a per-user install update themselves from inside Thoron: the next release is
  downloaded, one relaunch runs it, and the profile stays as it was. Nothing asks for `sudo`.
- A per-user install also looks once a day through a systemd user timer, while Thoron is closed.
- A Linux release carries a `.zip` of the new version for this (`-update.zip`), because the browser's
  updater does not open a `.tar.xz`.

## What never happens

- An update does not delete, move or change your profile. The updater never writes into `User Data`.
- An update is not installed if it is unsigned, altered, expired or older than what you have.
- The update check sends no identifier and no usage data, and not even the browser's version.
- The browser never asks for administrator rights to update itself.
- Nothing is installed from a download whose size and SHA-256 differ from the signed manifest's.

## Comes later

- The update mode in Settings.

The full guide, with every command: [UPDATES.md](https://github.com/KuchiSofts/thoron/blob/main/docs/user/UPDATES.md).
