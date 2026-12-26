# Thoron M-Notifier

Thoron M-Notifier is Thoron's own mail notifier: an envelope next to the address bar with the number of new
messages. It counts the mail of every Google account you are signed in to in Thoron (Gmail and Google
Workspace), and of other mailboxes you add by address and password.

![Thoron M-Notifier: a new message arrives, the envelope shows 1, and its menu lists the newest messages of a mailbox](https://github.com/KuchiSofts/thoron/raw/main/docs/media/thoron-m-notifier.gif)

## Gmail without a password

- It needs no password for Gmail. It reads Gmail's own feed with the sign-in Thoron already has, the way
  Gmail's page itself gets your mail. You never type a password into it for this, and it keeps none.
- Each Google account you are signed in to (the ones you switch between in Gmail) is found by itself.
- To add a Google account, choose **Add an account** in its menu and sign in on Google's own page. The
  account is found from then on.
- While nobody is signed in to Google in the profile, Gmail is not asked at all. The first look comes as soon
  as you sign in.
- What Gmail sends is read in a sandboxed process, never in the browser itself. Only links to Gmail are
  opened from it.
- Up to 30 Google accounts are counted. A Gmail address written another way (dots, capitals,
  `googlemail.com`) is the same account.

## What is counted

- The count is the mail that came since you last opened that account's inbox from the M-Notifier. Click the
  account's address (or "Open inbox") and its count starts again from 0; its unread mail is still listed.
  You can count all unread mail instead.
- Only the inbox is counted. Of Gmail you choose the whole inbox, only the Primary tab, or the inbox and spam.
  Spam is never counted unless you choose that, and trash and archived mail never are.
- It looks a moment after Thoron starts, then every 2 minutes (1 to 30, your choice), and each time you open
  its menu.

## The envelope and its menu

The envelope is in the browser theme's colours, with the count in its corner while there is new mail (next
to it in the address bar). Click it for the menu:

- each account with its new and unread mail, by the name your list gives it (from X-notifier, say) or by its
  address. Click an account to open its inbox and reset its count;
- **Check now**, **Add an account**, and **Settings** (the gear), which opens Thoron M-Notifier's own page in a
  tab.

Drag the envelope to another place in the toolbar, or past Thoron adblock's shield to change their order.

To turn it off entirely, set "Thoron M-Notifier" to "Disabled" on `chrome://flags/#thoron-mail-notifier`.

## Its page

The page has five tabs. It keeps the one you chose in its address, so a link to `#manage/alerts` opens
Alerts.

- Accounts lists every account, each once: its name or address, what kind it is, its new and unread mail,
  and a switch to count it or not. One switched off is still listed, but not counted, and you are not told of
  its mail. Open an account (its name, or the arrow at its end) to give it its own sound, move it, edit it or
  remove it. With more than six accounts, "Find an account" narrows the list as you type.
- Alerts and sounds has the sound, "Show a notice for new mail" and "List the messages in this menu". Out
  of the box only the sound is on; the notice and the list of messages are off.
- Counting has "The icon counts" (new mail since you looked, or all unread mail), "Look every" (1 to 30
  minutes) and "Of Gmail, count" (the whole inbox, only the Primary tab, or the inbox and spam).
- Display has "Show it" (next to the address bar, in the address bar, or in both, and where) and "Open
  mail in" (the account's open Gmail tab, or a new tab).
- Backup is described [below](#backup).

## Sounds

- The sound is Windows' own new-mail sound, or one of ten that Thoron makes itself: Chime, Bell, Marimba, Pop,
  Water drops, Bright, Soft, Knock, Ding and Double beep. "Play" lets you hear it first. Thoron's sounds
  have a "Volume" of their own; Windows' sound plays at the system's volume.
- To give an account its own sound, open it under Accounts and choose **Its sound**: the sound for all
  accounts, another one, or "No sound" (its mail is still counted).
- It stays quiet while a full-screen program, a game or a presentation runs (as Windows tells it), while that
  inbox is the tab in front of you, and in the quiet hours you set (from 22:00 to 07:00, say), which hold the
  notices too.
- No recording is used. Each of Thoron's sounds is made from tones when it plays, so none is anyone else's
  work.

## Mailboxes by address and password

You are not limited to the Google accounts Thoron is signed in to. In the menu choose **Add an account**, then
**Add by address and password...**, and Thoron M-Notifier's own page opens.

1. Type the address and the password, and choose "Add".
2. Thoron signs in over a secure connection, only reads, and keeps the password encrypted by Windows. A wrong
   password is told at once.

Which services work:

- Yahoo, AOL, iCloud, GMX, Mail.ru, Yandex, Zoho and Fastmail are known by name. For any other service, open
  **Server** and type its IMAP server.
- Gmail works this way too, but Google accepts only an app password here, not your normal password. You make
  one in your Google Account under Security, 2-Step Verification, App passwords.
- Outlook, Hotmail and Live cannot be added this way: Microsoft no longer lets mail programs sign in with a
  password.
- Proton Mail is read through Proton's own app, Proton Mail Bridge ([below](#proton-mail)).

To change a mailbox (a new password, another address or server), open it under Accounts and choose **Edit**.
Leave the password empty to keep the one it has. A new password, address or server is signed in to first and
kept only when that works, so a typo changes nothing. Only its mail page is kept at once.

To take a mailbox out, open it and choose **Remove** twice (the first press asks).

A mailbox added this way is looked at on the IMAP server you named, over TLS and through the browser's
network settings, every few minutes as you set. A fresh profile contacts no mail server.

### In a portable copy

A [portable copy](Portable) may be on a drive that someone else can write to. From Thoron 0.1.13 it keeps a
mailbox's password sealed together with the server, the port and the sign-in name it is for, and uses none
that does not match, whether the copy is locked with a passphrase or not. Before, someone who could change
files on the drive could have had a saved password sent to a server of their own.

- After the update to 0.1.13, each mailbox you had added says **Confirm its server**, once. Open it: it shows
  the server, the port and the sign-in name its password would be sent to. If that is your mail server,
  choose **This is its server**; typing its password again under **Edit** does the same. If you do not know
  the server shown, choose **Remove**. Thoron does not connect to the mailbox until you have answered.
- A mailbox confirmed or added in 0.1.13 is not asked about again.
- On every copy, an installed one too, a mailbox asks the same when a backup read back names another server
  for it than the one its kept password belongs to.
- If you go back to Thoron 0.1.12 with a portable copy, it leaves out the mailboxes confirmed in 0.1.13 and
  writes the automatic backup without passwords, until they are typed there again.

## Proton Mail

Proton keeps your mail encrypted, so no mail program reads it directly. Proton's own app, Proton Mail
Bridge, runs on your computer and serves your mailbox to mail programs. Thoron M-Notifier reads it there:

1. Install Proton Mail Bridge from Proton, sign in to it, and keep it running.
2. In Bridge, open your address's mailbox details and copy the password Bridge shows. It is not your Proton
   password.
3. In Thoron M-Notifier choose **Add by address and password...**, type your Proton address (the server
   `127.0.0.1` and port `1143` are filled in), paste Bridge's password, and choose "Add".

Bridge makes its own certificate for the encrypted connection, which no authority signs. Thoron trusts the
one Bridge shows when you add the mailbox, and only that one. It connects only to your own computer for it,
never through a proxy, and sends the password only after the encrypted connection is up. Bridge's "STARTTLS"
(its default) and "SSL" settings both work.

If Bridge is installed again and makes a new certificate, the mailbox shows **Certificate changed**. Open it,
choose **Edit**, type Bridge's password again and save, and the new certificate is trusted instead.

## Your order

Under Accounts, drag an account to where you want it, or open it and use "Move up" and "Move down" (with
the keyboard, Alt and an arrow key). The menu lists the accounts in that order. It stays after a restart, and
it is in the backup.

## Coming from X-notifier

X-notifier can save its accounts to a file with a passphrase (its Export). Thoron M-Notifier reads that file:

1. Open Thoron M-Notifier's page (**Settings**, the gear in its menu).
2. On the Backup tab, type the file's passphrase and choose **Read a file of X-notifier...**.
3. Your Google accounts appear under Accounts, each with its name and its password kept encrypted. One that
   Thoron is signed in to at Google shows its mail. For the others, **Sign in** opens Google's page with the
   address filled in, and **Copy password** puts its password on the clipboard to paste there. You do this
   once for an account; Google keeps the sign-in.
4. To change an account's address, name or password, open it and choose **Edit**. A password left empty stays
   as it is. An app password typed there also lets Thoron read the account's mail as a mailbox.

Thoron M-Notifier does not sign in to Google by itself the way X-notifier does, because that is what signs
people out. Entries of X-notifier that are not mail are left out.

## Backup

On Thoron M-Notifier's page, on the Backup tab:

- Choose **Save a backup...** to write your mailboxes, your list of Google accounts, your order and your
  settings to a file you choose in Windows' own Save dialog. The file is named with the day, so older backups stay beside
  it, and the next one starts in the same folder.
- With a passphrase the file is sealed and holds the passwords safely. Without one it holds no passwords,
  unless you tick that you want them in it as they are.
- Thoron reads the file back after writing it. When a folder does not take the whole file, you are told so
  and asked to choose another, and no empty file is left behind.
- Choose **Read a backup...** to bring everything back, on this PC or another.
- Save the file into your Google Drive folder, or any folder that is synced, and it is in the cloud.

### By itself

Turn on **Save a backup by itself after each change** and choose a folder (your Google Drive folder, for
one). Every two minutes Thoron looks whether anything a backup holds has changed (an account, a password,
your order, a setting), and then writes a new backup into that folder, named with the date and time
(`thoron-m-notifier-auto-...`). Nothing is written while nothing changes.

- Only its own newest files stay: 5, unless you choose 3, 10 or 20 under "Backups kept". Your other files in
  the folder, and the backups you saved yourself, are never touched.
- Under "Passphrase", type one (8 characters or more) and choose "Keep". The backups are then sealed with
  it and hold the passwords. Thoron keeps the passphrase encrypted by Windows, so it is not asked for again
  on this PC; on another PC you type it to read a backup. Without a passphrase the backups hold everything
  except the passwords.
- Choose **Save one now** to write one at once. If the folder is gone or cannot be written, the Backup tab says so.
- In a portable copy, after the update to 0.1.13, the Backup tab asks once to type the passphrase again
  ("Thoron now keeps it in a safer form"), and no backup is saved until then. It is kept sealed together
  with what it is for from then on, as the mailboxes' passwords are
  ([above](#in-a-portable-copy)).

## Coming

Outlook and Hotmail, with Microsoft's own sign-in, are planned.
