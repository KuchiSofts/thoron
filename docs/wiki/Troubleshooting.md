# Troubleshooting

The messages Thoron shows, what each one means, and what to do. If your problem is not here, see
[Questions and answers](Questions-and-answers#how-do-i-report-a-bug) for how to report it.

## Thoron does not start

### The portable launcher's messages

The portable launcher `Thoron.exe` checks the processor and the profile folder before it starts anything. When
something is wrong, it shows a small window and starts nothing.

| The launcher says | What to do |
|---|---|
| "This copy of Thoron is made for processors with AVX2, which this computer's processor does not have. The SSE4 version of Thoron runs here: download it from the same page and put your "User Data" folder into it to keep your profile." | Take the `win-x64-sse4` package, and move your `User Data` folder into it |
| "This computer's processor is too old for Thoron: it needs SSE4.2 at least." | Thoron does not run on this PC |
| "This copy of Thoron is made for ARM64 computers. Download the x64 package of Thoron for this computer." | Take a `win-x64-avx2` or `win-x64-sse4` package for this PC |
| "This copy of Thoron is made for x64 computers. Download the ARM64 package of Thoron for this computer." | Windows 11 on ARM needs `win-arm64-armv8`. The ARM64 beta is not published yet. |
| "This copy of Thoron is made for a kind of processor this launcher does not know. Unpack the whole package again, or download the package for this computer." | The file `variant` is damaged or was changed. Unpack the package again |
| "Thoron cannot use the "User Data" folder beside it: the drive is write-protected, or a file has that name. Nothing was started, so that nothing is written to this computer instead." | Switch off the drive's write protection, or rename the file called `User Data` in the folder |

The launcher refuses on a write-protected drive on purpose: Chromium would otherwise quietly use the PC's own
profile folder.

### An installed Thoron closes at once

An installed AVX2 build does not check the processor. On a processor without AVX2 it stops at once, without a
message. Install the SSE4 build, or use `ThoronSetup.exe`, which picks the right build for you.

### The portable copy opens with the wrong profile

Start the copy with `Thoron.exe` at the top of its folder. The `thoron.exe` inside `Application`, started on
its own, uses the PC's own profile and not the one in the folder.

### Linux: the sandbox needs an AppArmor profile

These notes apply only to archived test packages. Linux development is paused.

On Ubuntu 23.10 and later, the portable launcher may say that this Linux lets only programs with an AppArmor
profile use the sandbox. Thoron never runs without its sandbox. Install the `.deb`, which brings its own
profile, or ask an administrator to add one for the folder's program, as the folder's `README.txt` describes
under "The sandbox" ([Install on Linux](Install-on-Linux#the-portable-package)).

## Windows protected your PC

Thoron's programs are not Authenticode-signed yet, so Windows SmartScreen may show "Windows protected your
PC", or warn about an unknown publisher, for the installer or the launcher.

1. Check the download first ([Verifying downloads](Verifying-downloads)).
2. If the check fails, delete the file and do not run it.
3. If it passes, choose **More info**, then **Run anyway**.

## The installer stops with code 109

The installer unpacks its files into a new folder next to itself. Run from a folder it may not write to (a
read-only share or drive), it stops with code 109 and suggests downloading Thoron again. Downloading again
does not help there: copy the installer to your Downloads folder and run it from there.

## Update messages

The About page (`chrome://settings/help`) says what the updater did. The full list of its lines is on
[Updates](Updates#what-the-about-page-says).

### There is no update line

This build has no release key: a build older than 159.0.8154.1300, or one made for tests. It does not look for
updates. Install a release build.

### "Thoron is up to date"

No newer release is out. This is also what the page says while no release with update information has been
published yet: the update address then answers 404, and a copy that has never received update information
has nothing newer to find. Once a copy has received update information, a missing one is no longer taken as
"up to date" (see "The update information is missing" below).

### "Thoron couldn't verify the update information"

The full line is "Thoron couldn't verify the update information, so nothing was installed: `<why>`
(`<code>`)." Nothing was installed.

| Code | Why |
|---|---|
| `bad_signature` | its signature doesn't match |
| `malformed` | it is damaged or incomplete |
| `wrong_channel` | it belongs to another release channel |
| `replayed` | it is older than update information this copy already received |
| `not_yet_valid` | it is dated in the future, so check this computer's date and time |
| `expired` | it is out of date, so check this computer's date and time |
| `downgrade` | it names a version older than this one |

Your clock may be off by up to 24 hours before a date check fails. If a message stays, report it in the
[issues](https://github.com/KuchiSofts/thoron/issues).

### A look or a download that failed

The line has a red mark and a **Check again** button, which looks once more. Nothing was installed.

| Line | Meaning |
|---|---|
| "Thoron couldn't check for updates. Check your internet connection, then try again (`<error>`)." | No answer came. The line names the network error |
| "The update server isn't available right now (HTTP `<code>`). Try again later." | GitHub answered with that HTTP status |
| "The update information is missing from the update server (HTTP 404). Try again later." | This copy received update information before, and now none is there |
| "Thoron stopped checking for updates because the update server sent it to an address that isn't secure." | A redirect to plain HTTP was refused |
| "Thoron stopped the download because it was sent to an address that isn't secure." | The same, for the package |
| "Thoron couldn't download the update because it couldn't make its download folder. Check that the disk has free space." | Thoron could not write its download folder |
| "The downloaded update didn't pass Thoron's security check, so it wasn't installed. Try again later." | No download matched the signed size and SHA-256, so none was used |
| "The update couldn't be installed. Try again, or download the installer from Thoron's releases page on GitHub." | The new version's installer did not finish |

### Other lines

- "Thoron `<version>` is available. This copy is updated by hand: close Thoron, then replace everything in
  its folder except User Data with the new package." A portable copy found a newer release. See
  [Updates](Updates#a-portable-copy).
- "Thoron `<version>` is available, but not yet for this type of computer." The newer release has no package
  for your processor variant yet. Wait for it.
- "Thoron `<version>` is available and needs its own installer. Download it from Thoron's releases page on
  GitHub." Your updater is too old to apply that release. Install it with the release's installer.

### A Thoron installed for every user does not update

That is by design. The browser never asks for administrator rights, so it only says that a newer release is
out. Someone with administrator rights installs it with the installer ([Install](Install#for-every-user-of-the-pc)).

### The command-line updater's exit codes

`thoron_update.exe` of a portable copy ends with an exit code. PowerShell shows it with `$LASTEXITCODE`.

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | The command is not one the updater knows |
| 10 | `--status`: no version starts in that folder. Check the `--root` path |
| 14 | A rename or a write failed. The version that started before still does |
| 15 | `--rollback`: there is no version before the current one |
| 16 | `--rollback`: it said what it would do. Run it again with `--confirm` |
| 17 | `--rollback`: there is no snapshot from before the update, or it does not verify. Nothing changed |

## Import problems

- Thoron asks you to close the other browser. It imports nothing while that browser runs, and never closes it
  for you. Close it, every window, and choose **Try again**.
- The command-line tools ask you to try again right after you closed a browser. A browser can still be
  writing its profile in the first half minute after closing. Wait and run the command again.
- `thoron-import-profile.exe` refuses because Thoron's folder already holds a profile. It works only into an empty
  profile. Close Thoron, rename its `User Data` folder (for example to `User Data before import`) and run it
  again.
- Chrome's cookies did not come over. They cannot: Chrome locks them to itself. Sign in to your sites again.
  The import report counts them as not brought over.
- Chrome's passwords did not come over through Settings. Use the Chrome passwords guide
  ([Import and default browser](Import-and-default-browser#chromes-saved-passwords)).
- The Chrome passwords guide refuses your file. It refuses a file in a folder that a cloud service copies, and
  one outside your own folders. Save it in your Downloads folder, or, if Downloads is on another drive, in a
  folder under `C:\Users\<name>` that no cloud service copies.
- The guide names a file it could not delete, often one open in Excel. Close that program and run
  `thoron-chrome-passwords.exe --wipe "<the file>"`.
- Imported extensions are off. That is on purpose. Thoron's menu names each one: **Enable** shows the access it
  asks for, **Remove** takes it away.
- In Linux test builds, some passwords were unreadable. The desktop keyring was locked or KDE's wallet was
  closed: Thoron reads a keyring only while it is unlocked, and never opens a closed wallet itself.
- The import report, `Thoron import report.json` in the profile's folder, says how many of each kind came over
  and why the rest did not.

## Extensions stopped working after User Account Control was turned on

Many extensions fail at once, their pages say `ERR_FILE_NOT_FOUND`, and nothing was removed. This happens when
Thoron ran with full administrator rights for a time (User Account Control was off, or you used the built-in
administrator account) and now runs as an ordinary user. What updated in that time got permissions that let only
administrators open it. The extensions and their data are still there.

1. Close Thoron.
2. Right-click **Start** and open **Terminal (Admin)**, with the same Windows account that uses Thoron.
3. In a PowerShell tab, run this line. It looks for what got those permissions in the profile, gives it the
   ordinary permissions of its folder, and deletes nothing:

   ```powershell
   Get-ChildItem "$env:LOCALAPPDATA\Thoron\User Data" -Recurse -Force | Where-Object { (Get-Acl -LiteralPath $_.FullName).AreAccessRulesProtected } | ForEach-Object { icacls $_.FullName /reset /T /C /Q }
   ```

   For a portable copy, put the path of its own `User Data` folder there instead.
4. Start Thoron.

Leave User Account Control on: it isn't the fault. From Thoron 0.1.13 on, updates no longer get those permissions.

## Passwords are gone on another PC

A portable copy's saved passwords and sign-ins are locked to the Windows account that saved them. On another
PC or account they cannot be read. The passphrase lock answers this: it is in the Windows releases, and its
independent security review is still to come ([Portable](Portable#the-passphrase-lock)). With the lock:

- A missing or damaged `Thoron Portable Key` file: Thoron says so at the start and does not carry on as if
  nothing happened. Put the file back from your backup of the copy.
- A forgotten passphrase: choose **Use the recovery key** in Thoron's window. Without the recovery key,
  nobody can open the passwords and sign-ins.

## Thoron M-Notifier

- A wrong password is told at once when you add a mailbox.
- Gmail added by address and password needs an app password, not your normal password.
- Outlook, Hotmail and Live cannot be added by address and password: Microsoft no longer lets mail programs
  sign in with a password.
- A Proton Mail mailbox shows **Certificate changed**. Proton Mail Bridge was installed again and made a new
  certificate. Open the mailbox, choose **Edit**, type Bridge's password again and save.
- The Backup tab says the folder is gone or cannot be written. Choose another folder for the automatic
  backup.

More on [Mail notifier](Mail-notifier).

## A site does not work with Thoron adblock

1. Click the shield and switch blocking off for the site with the big power button. The page reloads.
2. If the site works now, leave it allowed, or turn blocking on again and use the logger to find the rule
   ("Why?" names it and its list).
3. On `chrome://adblock`, "Copy troubleshooting info" copies the browser's version, the lists in use and the
   settings you changed, with no address you visited, to paste into a report.

If both Thoron adblock and uBlock Origin run, the shield's menu says so. Two blockers do the same work and slow
pages down: turn one of them off. More on [Ad blocking](Ad-blocking).

## 3D graphics (WebGL) are off

On a computer without a usable graphics driver, a virtual machine for one, WebGL is off, as in Chromium 159,
which no longer falls back to software rendering by itself. Start Thoron with `--enable-unsafe-swiftshader` to
have it.

## Thoron crashed

Thoron sends no crash reports. A crash leaves a dump file on your PC:

| Install | Folder |
|---|---|
| Windows, installed | `%LOCALAPPDATA%\Thoron\User Data\Crashpad\reports` |
| Windows, portable | `Crashpad\reports` in the `User Data` folder of the copy; none while the copy is locked with a passphrase |
| Linux test builds (archived) | `~/.config/thoron/Crash Reports` |

Never attach a dump to an issue: it is a piece of memory and can hold passwords. Describe the crash in words
instead ([how](https://github.com/KuchiSofts/thoron/blob/main/docs/qa/CRASH_TRIAGE.md)).
