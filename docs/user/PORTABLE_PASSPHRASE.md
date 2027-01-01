# Portable passphrase

A portable copy of Thoron can lock its saved passwords and cookies (your sign-ins) with a passphrase, so
they open on any PC once you type it and stay locked for anyone else who holds the drive (ROADMAP P4.9).
This guide covers Windows 11. Linux development is paused. Section 5 records earlier test builds.

**Status:** built and tested on test copies, and on a second PC (a copy locked on one PC opened on a clean
Windows with its passphrase and its sign-ins intact), and on Linux end to end on a clean Ubuntu with
GNOME's keyring (lock, unlock, recovery key, remember, change, removal). It is in the Windows releases since
0.1.5. Its own security review by someone other than its author is still to come
([issue #128](https://github.com/KuchiSofts/thoron/issues/128) asks for one), so read section 4 for
what it covers before you rely on it. An internal review of 2026-12-24 found weaknesses that someone who
could change files on the drive, without the passphrase, could have used. Thoron 0.1.13 fixes them: use
0.1.13 or later with a locked copy ([changelog](../../CHANGELOG.md), under Security).

**Known problem on Windows, in Thoron 0.1.12 and 0.1.13 (earlier ones were not tried):** the first start after a
copy is locked resets settings Thoron protects against other programs, such as the home page, the pages opened at
start and the pinned tabs, and perhaps the default search engine. It can also remove extensions. Saved sign-ins
stayed in our tests. Removing the lock may do the same. Before you lock a copy, write down those settings and your
extensions, and set them again after its next start. From Thoron 0.1.14 they stay; settings a lock has already
reset do not come back by themselves.

## 1. Without a passphrase

A portable copy protects saved passwords and cookies the way an installed browser does: with a key that
Windows keeps for **your Windows account** (DPAPI). So:

- On the PC and the Windows account where you saved them, they work.
- On another PC, or under another Windows account, they cannot be read and may be lost. Your bookmarks,
  history, settings and extensions still come along.
- Thoron does not use the browser's switch that would keep them unprotected instead, on purpose.

## 2. Lock a copy with a passphrase

1. In the portable copy, open `chrome://thoron-portable`.
2. Type a passphrase twice: at least 12 characters. A few unrelated words are long and easy to type.
3. Leave **Make a recovery key** ticked, and tick **Remember this PC** if you want this PC (for this
   Windows account) to open the copy without asking. Choose **Next**.
4. Write down the recovery key shown (eight groups of four characters) and keep it apart from the drive.
   Type its last group to confirm, and choose **Lock this copy**.

The copy keeps working at once. Close Thoron and start it again soon: the lock gives the copy a new key, and
that start (it asks for the passphrase) encrypts the saved passwords, cookies, cards and Thoron Mail's
passwords again with it. Thoron first makes a copy of each database and checks it, reads each value back, and
removes the copies once all is done; if anything fails, the database is put back, the page names it, and Thoron
tries again at its next start. After that, a backup of the copy's `Local State` file from before the lock no
longer opens them. The copy's former key stays inside the copy, sealed with the new one, only to read what
Chromium keeps elsewhere (sync's keys, for example) until Chromium saves those again. From now on:

- On another PC, Thoron shows its own small window before it opens anything: type the passphrase and
  choose **Unlock**. **Quit** closes Thoron without opening anything.
- Tick **Remember this PC** in that window, and you need not type it there next time. It is kept in the copy's folder,
  locked by Windows for that PC and that Windows account only, so the drive alone does not open with it.
- If you forgot the passphrase, choose **Use the recovery key** in the window and type the key you wrote down,
  with or without its dashes.

From Thoron 0.1.13, if a database of saved passwords or cookies is found damaged or missing at a start while
the copy Thoron made of it is still there (a power cut or a pulled drive in the middle of that work), Thoron
puts it back from the copy and sets the damaged one aside (section 3, files set aside). If the copy can be
neither put back nor kept safe, Thoron quits before it opens the profile and says why. Check that the drive is
not full, read-only or damaged and that no other program uses the copy's folder, then start Thoron again.

## 3. Change it, forget a PC, or remove the lock

All on `chrome://thoron-portable` in the unlocked copy:

- To change the passphrase, choose **Change the passphrase** and type the current one and the new one twice. Your data is not encrypted again;
  only the lock changes. The old passphrase no longer opens the key file that is now in the copy. An earlier
  copy of the key file (in a backup, say) still opens with the old passphrase, because a change keeps the
  copy's key. If the old passphrase may be known to someone, remove the lock and lock the copy again: that
  makes a new key.
- A new recovery key (**Make a new recovery key**) needs the passphrase; the old recovery key stops working.
- Remembering or forgetting this PC (**Remember this PC**, **Forget this PC**) acts on the PC and Windows account
  you are on.
- Removing the lock (**Remove the lock**) needs the passphrase. The passwords and sign-ins then open only on this PC and this
  Windows account again, as in section 1, and every saved value opens, also one a start could not encrypt again.
  Removed before the copy was started again after its lock, the lock leaves its file
  `Thoron Portable Key.prelock` behind; the next start uses it to move the values still under the keys it
  keeps, then removes it.
- From Thoron 0.1.13, a copy whose lock was removed and that is then started on another PC or under another
  Windows account asks first, when it still holds values the lock encrypted: it "looks locked", because this
  account cannot open the key in its `Local State` file. If you removed the lock yourself, choose **Yes**: the copy
  starts, those passwords and sign-ins stay unreadable there, as section 1 says, and new ones are kept for
  that PC and account. If the copy was locked when you last used it, choose **No** and put its key file back
  from a backup: someone may have taken it.
- The file `Thoron Portable Key.prelock` beside the key file belongs to the lock: keep it with the key file in
  every backup. If it is missing or damaged while some saved values still need it, the start says so: **No**
  quits, so you can put it back from a backup; **Yes** keeps a whole copy of each of those databases beside it
  (`.thoron-without-key`), never deleted, and takes out only the values that cannot be opened. A copy locked
  by Thoron 0.1.9 has no such file and is not asked.
- Files set aside. A file whose name ends in `.thoron-without-key` (or `-2` to `-99` after it) in a profile
  folder of the copy is a database Thoron set aside: at a start without the pre-lock file, on Linux also at
  one without the key file, or, from 0.1.13, when it found the database damaged. It holds your saved passwords and sign-ins as they were
  then, and some of them may open without the passphrase: a database damaged halfway through a lock holds
  values from before the lock. Thoron never deletes such a file, because it may be the only good copy. From
  0.1.13 `chrome://thoron-portable` names the files set aside. Once nothing is missing, delete them yourself
  (deleted files on a USB drive can often be recovered).
- From Thoron 0.1.13, a lock and its removal delete the snapshots of the profile kept in `Snapshots` (taken
  before an update to a new major version): one from before the lock holds your passwords outside it, and one from
  before a removal needs the lock's key. Until the next such update, a way back across a major version then keeps
  the profile as it is.
- Do not go back to Thoron 0.1.9 with a copy that Thoron 0.1.10 or later has opened. From 0.1.10 on, the
  copy's values are kept in a form 0.1.9 cannot read on Windows: 0.1.9 would drop such cookies and could not
  open the passwords saved since. A locked copy is protected: 0.1.10 marks its key file at the first start, and
  0.1.9 then refuses it ("written by a newer Thoron"). A copy whose lock was removed by 0.1.10 has no key file
  to carry that mark, so nothing stops 0.1.9 there: keep using 0.1.10 or later with it.

## 4. What it covers, and what it does not

- What Chromium encrypts is locked: saved passwords, cookies, cards and sign-in tokens (encrypted again with the
  copy's new key at the first start after the lock, and every value saved while locked uses that key). A few
  values Chromium keeps elsewhere (sync's keys, the passkey service's state) stay under the copy's former key
  until Chromium saves them again; a backup of `Local State` from before the lock still opens those. History, bookmarks, open tabs, the cache, downloads and what
  sites keep in their own storage stay readable to whoever holds the folder, and some sites keep a sign-in there.
  For those, an encrypted drive is still needed.
- A forgotten passphrase without the recovery key cannot be undone. Nobody, Thoron included, can open the
  passwords and sign-ins then. That is the point of the lock.
- Choose a long passphrase: a short or common one can be guessed, whatever the protection. Thoron makes each guess
  slow on purpose (Argon2id, at least 64 MiB of memory per try).
- The lock lives in the file `Thoron Portable Key` in the copy's `User Data` folder. Keep it
  with the copy and in your backups of it. If it is missing or damaged, Thoron says so at start and does not
  carry on as if nothing happened; if it was changed by someone who could not open it, Thoron refuses it.
- To take over a Thorium portable folder, which keeps passwords unprotected (ROADMAP P4.10):
  with Thoron's portable copy closed and its `User Data` empty, run
  `thoron-adopt-portable.exe --from <the Thorium portable folder> --into <ThoronPortable>` (the program is
  in each release's tools file, `thoron-<version>-win-x64-tools.zip`, as [IMPORT.md](IMPORT.md#1-before-you-start)
  says; `cargo build --release --locked -p thoron-adopt-portable` builds it from the repository into
  `target\release`). It
  copies the folder and checks every file, leaves the original as it was, writes the copy's key protected from
  the start (it is never unprotected on the copy's drive) and checks that every saved password and cookie still
  opens. Then start the Thoron copy and lock it here. The original
  still holds them unprotected: delete it yourself once you are sure (deleted files on a USB drive can often be
  recovered).
- A locked copy writes no crash reports on Windows, because they would be on its drive and may hold its key. Unlocked, it keeps them in its own folder as before ([crash reports](../qa/CRASH_TRIAGE.md)). This holds from the first start after you lock the copy: the Thoron that was open while you set the lock can still write one, so close it and start it again right after locking, as the page asks.
- The lock keeps the saved values secret. It does not stop someone who can write to the drive from changing
  the files on it. Thoron 0.1.13 closes the ways found so far to turn that into reading your passwords (a
  mailbox of Thoron M-Notifier made to sign in elsewhere, section 6), into damage to other files of yours (a
  link left in the profile: Thoron now changes and wipes nothing through a link, and refuses a profile folder
  or database that is one, so keep the real folders and files in the copy's folder) or into a start without
  the lock. One way stays, because it is Chromium's own format: a saved password moved to another site's entry
  in the password database is offered on that site. If the drive was out of your hands, look at your saved
  passwords and the sites they belong to before you let one be filled, and compare the program with the
  release (the [threat model](../security/THREAT_MODEL.md#6-portable-encryption), residuals 3 and 11).

In a copy that is not locked:

1. **Do not keep passwords in a portable copy.** Keep them in an installed Thoron, or wherever you keep them
   now. When a portable copy offers to save a password, decline.
2. Do not import passwords into a portable copy ([Import](IMPORT.md#4-chromes-saved-passwords)).
3. Expect to sign in to your sites again when you use the copy on another PC or Windows account.

## 5. On Linux

> **Archived.** Linux development is paused. The following notes describe test packages only.

The Linux portable package (`ThoronPortable`, [archived installation guide](INSTALL_LINUX.md#3-the-portable-package))
locks the same way, on `chrome://thoron-portable`, with these differences:

- The question comes from the `thoron` file you start the copy with, before Thoron itself starts: a small
  desktop dialog (zenity or kdialog, whichever the desktop has), or the terminal. Type the passphrase or the
  recovery key in the same field. What you type goes to Thoron on its input, never on its command line, so other
  programs on the PC do not see it in the list of processes. Start the copy with that file, not with the program
  inside `Application`, which only says it is locked. When Thoron starts again by itself (**Relaunch** after an
  update), there is no terminal to ask in: without zenity and kdialog, start the copy again by hand.
- From Thoron 0.1.13 the `thoron` file does not keep what you typed while Thoron runs: it is handed to
  Thoron by a small process that ends at once. Before, it stayed in the memory of the `thoron` file's shell
  until you closed Thoron.
- Started right after it was closed, a locked copy may take a moment: the `thoron` file gives the closing
  Thoron up to 20 seconds to let go of the profile, and asks for the passphrase as always once it has.
  Before 0.1.13 such a start ended without a word. It still does when the closing Thoron has not let go
  after 20 seconds: start the copy again then.
- Going back to the version before from the About page starts the copy twice, so it asks twice ([Updates](UPDATES.md), section 6).
- The first start after the lock encrypts the saved passwords, cookies and cards again (and sign-in tokens
  and Autofill's other saved values). Linux keeps no key of its own for a portable copy, so the lock gives the
  copy a new key. At that start Thoron first makes a copy of each database, checks that the copy is the same,
  encrypts every value again, reads each one back, and only then wipes the copy (it overwrites it before deleting
  it). If anything fails, the database is put back from its copy and Thoron tries again at its next start. A value
  the old keys cannot read (with the desktop's keyring locked, or one saved on another PC's keyring) is left as it
  is and waited for at later starts, and Thoron says so in the terminal; it is never encrypted again as something
  it is not.
- With **Remember this PC**, a key is kept in the desktop's keyring for your user (GNOME's keyring, KDE's KWallet, or
  another Secret Service such as KeePassXC). Tick it when you lock, or choose **Remember this PC** on the page
  later. A start then asks nothing while that keyring is unlocked (it is, once you have signed in to the
  desktop). **Forget this PC** on the page takes it out of the copy and deletes its entry in the keyring
  ("Thoron portable copy: this PC") too. With the keyring locked it cannot, and the page says so.
- Removing the lock takes one more start: on the page, type the passphrase and choose **Remove the lock**,
  then close Thoron and start it again with the passphrase once more. At that start Thoron puts every saved
  password, cookie and card back under Chromium's own key for Linux, which anyone can use, as an unlocked copy
  has them, the same careful way (a checked copy first, each value read back), and only then removes the key
  file. If anything fails, the lock stays and the next start tries again. The copy keeps its former key in its
  `Local State` file, only to read anything else still under it (it encrypts nothing new); if you lock the copy
  again later, the lock makes a new key and the first start encrypts what is under the former one again too. Only the page can ask for the removal: a `Local State` changed by someone else does not remove the
  lock.
- From Thoron 0.1.13 a removal that is cut short (a power cut, a drive pulled out) is finished by the next
  start. Thoron writes the former key into `Local State` and reads it back before it removes the key file,
  which goes last. If the key file is still there, the next start asks for the passphrase and removes the
  lock; if it is gone, the next start asks nothing and every saved password opens. If `Local State` cannot be
  written or the key file cannot be removed, the lock stays whole and Thoron says so in the terminal.
- Without its key file (lost, or taken away), a locked copy does not start as if it had never been locked,
  also when someone changed its `Local State` to say so: the `thoron` file asks whether to start without its saved
  passwords and sign-ins. If you choose to, Thoron sets the databases that hold them aside, next to the new ones
  (`Login Data.thoron-without-key` and so on), and does not delete them: put the key file back and those files in
  place to have them again. If one of them cannot be set aside (a full or read-only drive, or a profile
  folder or database that is a link), Thoron 0.1.13 stops, leaves the databases as they were and says
  why.
- The passphrase is right, but the copy's saved values do not open with its key. That happens when the file
  `Thoron Portable Key.prelock` is lost while values still need it. If the key opens none of them, the
  `thoron` file asks (0.1.13): **Quit** leaves every file as it was, so you can put that file back from a
  backup; **Start without them** asks for the passphrase once more, keeps a whole copy of each database
  aside and starts. Without zenity and kdialog it says how to start without them instead of asking. If the
  key opens some values and not others (a damaged one, say), Thoron takes out the ones it does not open
  without a question, keeps a whole copy of each database aside first and says so in the terminal; every
  other password and sign-in stays.
- Crash reports of a locked copy stay off the drive: they go into your user's runtime folder on the PC (kept
  in memory, gone when you sign out), because they may hold the copy's key.
- What was saved before the lock was protected only by the desktop's keyring or by Chromium's fixed key
  (when there is no keyring), which anyone can use. Thoron overwrites what it can, but a flash drive may keep
  older blocks of its own. Lock a new copy before you save passwords in it, or change those passwords after
  the lock.

## 6. Thoron M-Notifier in a portable copy

Thoron M-Notifier keeps the password of each mailbox you added by address and password, and the passphrase
of the backup it writes by itself, encrypted in the profile. Until 0.1.12 nothing in such a value said which
mailbox or server it was for. Someone who could write to the drive while you were away could, without the
passphrase, copy another saved value of the profile into a mailbox entry that named a server of their own,
and your next start would have sent it there. From Thoron 0.1.13 a portable copy, locked or not, keeps each
of these values sealed together with what it is for, and uses none that does not match. What you see:

- **Confirm its server.** After the update, each mailbox you had added by address and password says "Confirm
  its server", once. Open it: it shows the server, the port and the sign-in name its password would be sent
  to. If that is your mail server, choose **This is its server**; typing its password again under **Edit**
  does the same. If you do not know the server shown, do not confirm it: choose **Remove**. Thoron does not
  connect to the mailbox until you have answered. A mailbox confirmed or added in 0.1.13 is not asked about
  again, and one whose entry is changed on the drive afterwards is no longer used.
- **The backup's passphrase.** If the backup written by itself has a passphrase, the Backup tab says "Type
  its passphrase again: Thoron now keeps it in a safer form. No backup is saved until then." Type it and
  choose "Keep"; backups are written as before.
- **A backup read back.** On every copy, a mailbox that a backup names another server for than the one its
  kept password belongs to asks for the same confirmation.
- **Going back to Thoron 0.1.12.** It does not read the new form. On a portable copy it leaves out the
  mailboxes confirmed in 0.1.13 and writes the automatic backup without passwords, until they are typed
  there again.

An installed Thoron asks only about a backup read back, and keeps the old form otherwise: whoever can write
its profile already runs as you.

More about what a portable copy keeps and leaves: [PORTABLE.md](../release/PORTABLE.md#6-not-there-yet). How
it works and the threats it answers: the
[design](../design/2026-11-07-thoron-design.md#78-portable-encryption-owner-passphrase-encrypted) and the
[threat model](../security/THREAT_MODEL.md#6-portable-encryption) (ROADMAP S.2).
