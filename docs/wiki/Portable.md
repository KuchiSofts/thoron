# Portable

A portable Thoron is one folder. You unpack it anywhere, start it with its launcher `Thoron.exe`, and it keeps
your profile inside the folder. Nothing is installed. This page covers Windows 11.
The [Linux test packages](Install-on-Linux#the-portable-package) and
[passphrase notes](#on-linux) are archived.

Find the portable packages for Windows 11 x64 in the [latest release](https://github.com/KuchiSofts/thoron/releases/latest).

## What the folder holds

The release file is `thoron-<version>-<variant>-portable.zip`, for example
`thoron-160.0.8195.8001-win-x64-avx2-portable.zip`. It holds one folder:

```
ThoronPortable\
    Thoron.exe      the launcher: always start Thoron with this one
    README.txt      a short note
    variant         which processors this copy is made for
    Application\
        current     the version that starts
        <version>\  the browser, with the updater thoron_update.exe next to thoron.exe
    User Data\      your profile; made at the first start
```

- Each version is in a folder of its own, and the small file `current` names the one that starts. An
  update puts the new version beside the old one and switches `current` in one step, and the version before
  is kept for a rollback.
- Nothing in the folder holds a full path, so the folder can be moved and renamed at any time.

## Start it

1. Download the `.zip` for your processor from the
   [releases page](https://github.com/KuchiSofts/thoron/releases) and check it
   ([Verifying downloads](Verifying-downloads)).
2. Right-click the `.zip`, choose **Extract All...** and pick a folder your account can write to: your
   Documents, the Desktop or a USB drive. Not `C:\Program Files`: the launcher must be able to make the
   profile folder there.
3. Open the unpacked `ThoronPortable` folder and start `Thoron.exe`.
4. Windows may show "Windows protected your PC", because Thoron's programs are not signed yet. If you
   checked the download, choose **More info**, then **Run anyway**.

At its first start a portable copy offers to import from another browser. It does not offer to become the
default browser, because Windows does not know a portable copy as a program.

## The launcher

`Thoron.exe` runs on every x64 processor. Each time it starts, it:

1. finds its folder from its own file name (no path is stored anywhere);
2. reads `variant` and checks that this processor can run the build (AVX2 for `win-x64-avx2`, SSE4.2 for
   `win-x64-sse4`), and otherwise says so and starts nothing;
3. makes `User Data` and checks that it can write there, and otherwise starts nothing;
4. starts the version that `Application\current` names, with the profile in `User Data` and your own
   command line passed on as it is;
5. ends. No console window opens.

Always start `Thoron.exe`. The `thoron.exe` inside `Application`, started on its own, uses the PC's own
profile and not the one in the folder.

The launcher's messages, and what to do about each, are on
[Troubleshooting](Troubleshooting#thoron-does-not-start).

### Processor variants

| `variant` | For |
|---|---|
| `win-x64-avx2` | x64 processors with AVX2 |
| `win-x64-sse4` | Older x64 processors (SSE4.2 at least) |
| `win-arm64-armv8` | Windows 11 ARM64. The beta is not published yet |

If you do not know which processor you have, take the AVX2 package and start it. When it does not fit, the
launcher tells you to take the SSE4 package. Then put your `User Data` folder into the new copy to keep your
profile.

## What it leaves on the PC

- Since 2026-11-20 a portable copy writes nothing into the registry and makes no scheduled task. This was
  measured on a clean Windows: nothing under `HKEY_CURRENT_USER`, no task, no file outside the folder.
- What it may still leave: sometimes a temporary folder, your downloads in the PC's Downloads folder, a web
  app's shortcut on the desktop if you make one, the taskbar's jump list, and what Windows itself records
  about programs that ran.
- Its settings move with it. A copy moved to another PC keeps its home page, startup pages and search
  engine.

## USB drives and other PCs

To move a portable copy:

1. Close Thoron: every window.
2. Move or copy the whole `ThoronPortable` folder. You may rename it.
3. Start `Thoron.exe` in the new place. Your profile comes along.

On a USB drive:

- Thoron starts from any folder on the drive, or from its root, on drives formatted exFAT, FAT32 or NTFS. It was
  tested on a real USB drive (NTFS), its update and the way back too, and on virtual disks formatted exFAT and
  FAT32, including a write-protected drive and a drive pulled out while Thoron ran.
- It starts more slowly than from the PC's own disk: about 6 seconds against 2 on the drive we tried.
- "Access is denied" when you start `Thoron.exe` from the drive: Microsoft Defender has a rule, off unless you or
  your company turned it on, that lets no unsigned program start from a USB drive or a memory card ("Block
  untrusted and unsigned processes that run from USB"). Thoron's programs are not signed yet, so it stops them.
  Leave the rule on and keep the folder on the PC's own disk, or ask whoever manages the PC.
- Close Thoron before you remove the drive. Pulled out while it runs, Thoron keeps running without its
  files: close it then. Its profile stays whole, but what changed in the last seconds can be lost.
- On a write-protected drive the launcher refuses to start, so that nothing is written to the PC instead.
- A drive formatted FAT32 or exFAT has no file permissions: whoever holds the drive can change the program
  on it.

On another PC, or under another Windows account, your bookmarks, history, settings and extensions come
along. Saved passwords and sign-ins do not: they are locked to the Windows account that saved them, and may
be lost. The passphrase lock below is the answer to that. In a copy that is not locked:

1. Do not keep passwords in a portable copy. When it offers to save one, decline.
2. Do not import passwords into a portable copy.
3. Expect to sign in to your sites again on another PC or Windows account.

## The passphrase lock

A portable copy can lock its saved passwords and cookies (your sign-ins) with a passphrase. They then open on
any PC once you type it, and stay locked for anyone else who holds the drive.

Status: in the Windows releases since 0.1.5. It was tested on test copies, on a second PC (a copy locked on
one PC opened on a clean Windows with its passphrase and sign-ins intact) and on Linux end to end.
An independent security review is still to come, and
[issue #128](https://github.com/KuchiSofts/thoron/issues/128) asks for one. An internal review of
2026-12-24 found weaknesses that someone who could change files on the drive, without the passphrase,
could have used. Thoron 0.1.13 fixes them: use 0.1.13 or later with a locked copy.

**Known problem on Windows, in Thoron 0.1.12 and 0.1.13 (earlier ones were not tried):** the first start after a
copy is locked resets settings Thoron protects against other programs, such as the home page, the pages opened at
start and the pinned tabs, and perhaps the default search engine. It can also remove extensions. Saved sign-ins
stayed in our tests. Removing the lock may do the same. Before you lock a copy, write down those settings and your
extensions, and set them again after its next start. From Thoron 0.1.14 they stay; settings a lock has already
reset do not come back by themselves.

### Lock a copy

1. In the portable copy, open `chrome://thoron-portable`.
2. Type a passphrase twice: at least 12 characters. A few unrelated words are long and easy to type.
3. Leave **Make a recovery key** ticked. Tick **Remember this PC** if this PC, for this Windows account,
   should open the copy without asking. Choose **Next**.
4. It shows a recovery key: eight groups of four characters. Write it down and keep it apart from the drive.
   Type its last group to confirm, and choose **Lock this copy**.

The copy keeps working at once. Close Thoron and start it again soon: the lock gives the copy a new key,
and that start encrypts the saved passwords, cookies, cards and Thoron Mail's passwords again with it (a
checked copy of each database first; if anything fails, the page names the database and Thoron tries again
at its next start). From then on, on another PC, Thoron shows its
own small window before it opens anything:

- Type the passphrase and choose **Unlock**. **Quit** closes Thoron without opening anything.
- Tick **Remember this PC** there and you need not type it on that PC again. It is kept in the copy's
  folder, locked by Windows for that PC and that Windows account only, so the drive alone does not open
  with it.
- If you forgot the passphrase, choose **Use the recovery key** and type what you wrote down, with or
  without its dashes.

### Change it, forget a PC, or remove the lock

All on `chrome://thoron-portable` in the unlocked copy:

- Choose **Change the passphrase** and type the current one and the new one twice. Your data is not encrypted
  again; only the lock changes, and the old passphrase no longer opens the key file now in the copy. An
  earlier copy of the key file still opens with the old one: if someone may know it, remove the lock and lock
  the copy again, which makes a new key.
- Making a new recovery key (**Make a new recovery key**) needs the passphrase. The old one stops working.
- Remembering or forgetting this PC (**Remember this PC**, **Forget this PC**) acts on the PC and Windows
  account you are on.
- Removing the lock (**Remove the lock**) needs the passphrase. The passwords and sign-ins then open only on
  this PC and this Windows account again, and every saved value opens.
- Keep `Thoron Portable Key.prelock` with the key file in every backup. If it is missing or damaged while
  saved values still need it, the start asks: **No** quits so you can put it back, **Yes** keeps a copy of
  those databases aside (never deleted) and takes out only the values that cannot be opened.
- A file whose name ends in `.thoron-without-key` in a profile folder is a database Thoron set aside. It
  holds saved passwords and sign-ins as they were then, and some may open without the passphrase. Thoron
  never deletes it, because it may be the only good copy. From 0.1.13 `chrome://thoron-portable` names these
  files: once nothing is missing, delete them yourself.
- From 0.1.13, a copy whose lock was removed and that is started under another Windows account or on another
  PC may ask first, because it "looks locked". If you removed the lock yourself, choose **Yes**. If the copy
  was locked when you last used it, choose **No** and put its key file back from a backup.

### What it covers

- Locked: what Chromium encrypts, which is saved passwords, cookies, cards and sign-in tokens.
- Not locked: history, bookmarks, open tabs, the cache, downloads and what sites keep in their own storage.
  Some sites keep a sign-in there. For those, an encrypted drive is still needed.
- A forgotten passphrase cannot be undone without the recovery key. Nobody, Thoron included, can open the
  passwords and sign-ins then.
- Each guess is slow on purpose (Argon2id, at least 64 MiB of memory per try), but a short or common
  passphrase can still be guessed. Choose a long one.
- The lock lives in the file `Thoron Portable Key` in the copy's `User Data` folder. Keep it with the copy
  and in your backups of it. If it is missing or damaged, Thoron says so at the start and does not carry on
  as if nothing happened. If someone who could not open it changed it, Thoron refuses it.
- A locked copy writes no crash reports on Windows, because they would be on its drive and may hold its
  key.
- The lock keeps the saved values secret. It does not stop someone who can write to the drive from changing
  files on it. Thoron 0.1.13 closes the ways found so far to turn that into reading your passwords, into
  damage to other files of yours (it changes and wipes nothing through a link, and refuses a profile folder
  or database that is one) or into a start without the lock. One way stays, because it is Chromium's own
  format: a saved password moved to another site's entry is offered on that site. If the drive was out of
  your hands, look at your saved passwords and their sites before you let one be filled.
- In a portable copy, locked or not, each mailbox of Thoron M-Notifier added by address and password asks
  once to confirm its server after the update to 0.1.13 ([Mail notifier](Mail-notifier#in-a-portable-copy)).

### On Linux

Linux development is paused. The test builds used the same `chrome://thoron-portable` page.
The following differences apply only to those builds.

- The `thoron` file you start the copy with asks for the passphrase before Thoron starts: a small desktop
  dialog (zenity or kdialog), or the terminal. What you type reaches Thoron on its input, never on its
  command line.
- The first start after the lock encrypts the saved passwords, cookies and cards again under the copy's new
  key, with a checked copy of each database first. If anything fails, the database is put back and Thoron
  tries again at its next start.
- With **Remember this PC**, your desktop's keyring keeps the copy's key (GNOME's keyring, KDE's KWallet, or
  another Secret Service such as KeePassXC), under "Thoron portable copy: this PC".
- Removing the lock takes one more start with the passphrase. From 0.1.13 a removal that is cut short (a
  power cut, a drive pulled out) is finished by the next start; if it cannot be done, the lock stays whole and
  Thoron says so in the terminal.
- Started right after it was closed, a locked copy may take a moment: the `thoron` file gives the closing
  Thoron up to 20 seconds to let go of the profile, and asks for the passphrase as always once it has
  (0.1.13). If it has not let go by then, the start ends without a word: start the copy again.
- If the passphrase is right but its key opens none of the saved values (the file
  `Thoron Portable Key.prelock` is lost), the `thoron` file asks whether to start without them: **Quit**
  leaves every file as it was, **Start without them** keeps a whole copy of each database aside (0.1.13).
- What was saved before the lock was protected only by the keyring or by Chromium's fixed key. A flash drive
  may keep older blocks of its own, so lock a new copy before you save passwords in it, or change those
  passwords after the lock.

The full guide: [PORTABLE_PASSPHRASE.md](https://github.com/KuchiSofts/thoron/blob/main/docs/user/PORTABLE_PASSPHRASE.md).

## Take over a Thorium portable folder

A Thorium portable folder keeps its passwords and cookies unprotected. To move it into a Thoron
portable copy, with the Thoron copy closed and its `User Data` empty, run the program `thoron-adopt-portable.exe`
from the release's tools file, `thoron-<version>-win-x64-tools.zip`, checked against `SHA256SUMS` and unpacked
(or build it from the repository: `cargo build --release --locked -p thoron-adopt-portable` puts it into
`target\release`):

```powershell
.\thoron-adopt-portable.exe --from <the Thorium portable folder> --into <ThoronPortable>
```

It copies the folder and checks every file, leaves the original as it was, writes the copy's key protected
from the start (it is never unprotected on the copy's drive), and checks that every saved password and cookie
still opens. Then start the Thoron copy and lock it with a
passphrase. The original still holds the passwords unprotected: delete it yourself once you are sure, and
remember that deleted files on a USB drive can often be recovered.

## Updates

A portable copy updates itself from its About page: its own updater unpacks the new version beside the old
one, puts it in place and refreshes the launcher, and the relaunch runs it. If you prefer it, you update by
hand. Both ways, and rolling back to the version before, are on
[Updates](Updates#a-portable-copy).

## Remove a portable copy

1. Close Thoron.
2. To keep your profile, copy the `User Data` folder somewhere first.
3. Delete the `ThoronPortable` folder.

Nothing of it stays in the registry.

## Known limits

- Full paths longer than about 250 characters are not tried.
- A network share is not tried.

How the package is made and what was measured:
[PORTABLE.md](https://github.com/KuchiSofts/thoron/blob/main/docs/release/PORTABLE.md).
