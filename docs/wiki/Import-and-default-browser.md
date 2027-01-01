# Import and default browser

Thoron brings your bookmarks, history, saved passwords, cookies, open tabs and extensions over from the
browser you use now, and offers to become your default browser. Both are offers. Nothing is taken over
silently, and declining leaves everything as it was.

Every import copies and never moves. The other browser's files are only read and stay exactly as they were,
so that browser keeps working and stays your backup.

## The first start

At its first start, after Chromium's own first-run screens, an installed Thoron opens a welcome page with two
offers:

- Choose **Import...** to open Settings' import dialog, with the browsers Thoron found on the PC.
- Choose **Open Windows' setting** to open Windows' own page for the default browser, where you confirm it
  or not. Thoron changes nothing there by itself, and the welcome page shows when Thoron is the default.

Close the tab to skip both. The page does not come again, and both stay in Settings. A portable copy offers
the import but not the default browser, because Windows does not know a portable copy as a program.

## What comes over from which browser

| From | What comes over | How |
|---|---|---|
| Thorium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX, Chromium | Bookmarks, history, saved passwords and cookies (not those Chrome locks to itself), search engines, form entries, the home page and startup pages, extensions from the Chrome Web Store, and the open windows, tabs and tab groups | [Settings](#import-in-settings) |
| Thorium, same Windows account | Everything: the whole profile, with passwords and cookies, extensions, settings, open tabs and tab groups | [A command-line tool](#a-whole-thorium-profile) |
| Chrome | Saved passwords, through Chrome's own export | [The Chrome passwords guide](#chromes-saved-passwords) |
| Firefox | Bookmarks, history and saved passwords | [Settings](#firefox) |
| Firefox | Open windows, tabs and tab groups, pinned tabs, each tab's history | [A command-line tool](#firefox) |
| uBlock Origin, from its backup file | Your own filters, lists, trusted sites, rules, switches and changed settings, into Thoron adblock | [chrome://adblock](#ublock-origins-settings) |

Chrome's cookies cannot come over. Chrome locks its saved passwords and cookies to itself (app-bound
encryption), so no other program can read them. Thoron does not try to get around that, because the tricks
that do are what password-stealing programs use. Passwords come over through Chrome's own export. For
cookies there is no such way, so sign in to your sites again in Thoron.

## Import in Settings

1. Close the browser you import from, completely.
2. In Thoron open **Settings**, then **Import bookmarks and settings**, or type
   `chrome://settings/importData` into the address bar. The welcome page's **Import...** opens the same
   dialog.
3. Pick the browser in the list. It names each one found in your own account, with the profile's name when
   it has several, such as "Brave (Work)". Thoron never lists itself.
4. Leave ticked what you want, and choose **Import**.

If that browser still runs, Thoron asks you to close it and imports nothing until you have. It never closes
it for you. Close it and choose **Try again**.

What each choice brings:

- Bookmarks go into a folder of their own, "Imported from" and the browser's name. While Thoron's bookmarks
  bar is still empty they go straight onto it, as Chromium does.
- Saved passwords and cookies (**Cookies and site sign-ins**) come over when they belong to your Windows
  account. Those that Chrome locks to itself are left out and never forced. Cookies that end when the other
  browser closes, and expired ones, are left out.
- With **Home page and startup pages** ticked, Thoron brings the home page (and whether the home button shows) and what the
  browser opens at its start. Only web pages come over, never a script or a browser's internal page. When
  the import is done, its window names each of the two it changed, with the address, so a page you did not
  expect is seen at once. Change them in Settings, **On startup** and **Appearance**.
- The choice **Extensions (installed again from the Chrome Web Store)** is off until you tick it. Thoron reads which
  extensions you installed from the store (only their IDs) and downloads each one again from the store, as
  a fresh install would. They arrive within a few minutes, each one off. Thoron's menu names each one ("Dark
  Reader was added remotely", for example): **Enable** shows the access it asks for before it is turned on,
  and **Remove** takes it away. Extensions that came with the browser, that a policy or another program put
  there, or that were loaded unpacked are left out. Their own settings and data stay behind.
- The choice **Open tabs and tab groups (they open now, in new windows)** is off until you tick it too. Thoron reads the
  other browser's last session and opens its windows, tabs and tab groups, with the groups' names, colours
  and whether they were collapsed, in new windows straight away. Each tab keeps its back and forward history
  (up to 50 pages). Pages load fresh from their addresses, so form entries and scroll positions stay behind.
  At most 500 tabs in 50 windows come over.

How it works: Thoron copies the files it needs into a temporary folder, checks each database copy with
SQLite and leaves out one that is damaged, reads the copies and deletes them at the end.

### The import report

Each import writes `Thoron import report.json` into the Thoron profile's folder (for an installed Thoron,
`%LOCALAPPDATA%\Thoron\User Data\Default`), replacing the one before. It says when, from which browser, how
many of each kind came over, and how many were left out and why: passwords and cookies locked by Chrome, not
readable, extensions not from the store, a damaged database. It holds counts and the browser's name only,
never an address, a name, a password or any other value.

## Chrome's saved passwords

Chrome's passwords need Chrome's own export, because Chrome locks them to itself. Thoron's repository has a
small tool that guides you through it and removes the exported file afterwards. That file holds every
password in plain text while it exists.

Use an installed Thoron for this, not a portable copy ([why](Portable#usb-drives-and-other-pcs)).

The tool is a small program, `thoron-chrome-passwords.exe`, that needs nothing else installed. The full steps are in
[IMPORT.md, section 4](https://github.com/KuchiSofts/thoron/blob/main/docs/user/IMPORT.md#4-chromes-saved-passwords).
The guide goes like this:

1. You start the tool with the paths of Chrome and Thoron. It checks both and names one that is wrong.
2. Chrome opens. You type `chrome://password-manager/settings`, choose **Export passwords**, confirm it is
   you, and save the file in your Downloads folder.
3. You drag the file into the terminal. The tool checks it: Chrome's columns, at least one password, and not
   in a folder that a cloud service copies (OneDrive, Google Drive, Dropbox, iCloud, Box, Proton Drive or
   Nextcloud) or outside your own folders.
4. Thoron opens. You type `chrome://password-manager/settings`, choose **Import passwords** and pick the same
   file.
5. You press Enter in the terminal. The tool overwrites the file with random bytes and deletes it, with any
   other copies of Chrome's file beside it, such as `... (1).csv`.

Once the tool has accepted the file, it wipes it however the guide ends, also on an error or Ctrl+C. It reads
only the file's first line and counts its lines: it never shows, logs or keeps a password. A copy that a
backup, a snapshot or a synced folder made on its own is out of its reach, so check there if the file was
ever in such a place.

## Firefox

- Bookmarks, history and saved passwords come with Chromium's own importer, which Thoron keeps. Close
  Firefox, open `chrome://settings/importData`, choose Mozilla Firefox and what to bring. It reads the
  passwords with Firefox's own security library, so a Firefox primary password is asked for if you set one.
  Thoron's tests do not cover that importer yet.
- Open windows, tabs and tab groups come over with a command-line program, `thoron-firefox-sessions.exe`. It reads
  Firefox's `sessionstore.jsonlz4`, writes the same windows into Thoron as a session file of Thoron's own,
  and reads that file back to check it. Only web pages come over (addresses that start with `http`, `https`,
  `ftp` or `file`), at most 50 pages of each tab's history, and Firefox's recently closed tabs do not. It
  was tested with a session Firefox 160 wrote.

## A whole Thorium profile

To bring everything from Thorium in one go, including saved passwords and cookies, the program
`thoron-import-profile.exe` copies Thorium's whole `User Data` folder into Thoron. It works only into an
empty Thoron profile, so do it before Thoron's first start.

- It copies every file and compares each copy with the original (SHA-256).
- It checks that Thorium's files were the same before and after, and every database of the copy with
  SQLite.
- Saved passwords and cookies keep working, because they come along with their key. It belongs to your
  Windows account, so this works only for the same account.
- It refuses, and changes nothing, while Thorium or Thoron runs, and when Thoron's folder already holds a
  profile. In that case close Thoron, rename its `User Data` folder (for example to `User Data before
  import`, so nothing is lost) and run it again.

Afterwards use Thoron and keep Thorium closed, as your backup. Two copies of one profile online at the same
time can make sites sign one of them out, and both sync as the same device.

The command, for an installed Thoron and for a portable copy, is in
[IMPORT.md, section 2](https://github.com/KuchiSofts/thoron/blob/main/docs/user/IMPORT.md#2-thorium-the-whole-profile).

## Open tabs from the command line

Settings' import brings the open tabs of the Chromium family with Thoron running. With both browsers closed,
`thoron-sessions.exe` does the same from Chrome, Thorium or Thoron into a Thoron profile that has started once: the
tab order, pinned tabs, tab groups with their names, colours and collapsed state, each tab's history and the
recently closed tabs. It was tested with Chrome 157, Edge 157, Brave 1.97, Vivaldi 8.3, Opera, Thorium 156
and Thoron 158.

- `--set-aside` keeps Thoron's own last session in a folder inside `Sessions`. Without it the import refuses
  when Thoron has a session of its own.
- `--restore-on-next-start` makes the next start of Thoron open the imported windows once, without changing
  your start-up setting.
- Tab groups come over as Thoron's own. Their link to the other browser's saved groups is left out, because
  Thoron would otherwise take them for groups deleted elsewhere and close them with their tabs.

The commands: [IMPORT.md, section 3](https://github.com/KuchiSofts/thoron/blob/main/docs/user/IMPORT.md#3-open-tabs-and-tab-groups).

## uBlock Origin's settings

Thoron adblock reads uBlock Origin's own backup file. uBlock Origin itself is not changed.

1. In uBlock Origin: its **Dashboard**, the **Settings** tab, **Back up to file**.
2. In Thoron: open `chrome://adblock`, the **Backup** tab, **Restore from file**, and pick that file.

Your own filters, the lists you had on, trusted sites, your rules and the switches of sites, and the settings
you changed come over. The page names what has no place in Thoron adblock: a list it does not know, and
uBlock Origin's advanced settings. Like any restore, it replaces Thoron adblock's lists, filters, trusted
sites and switches with the file's. Thoron's own phishing list stays as it is.

## On Linux

Linux development is paused. These notes describe the import tests for archived builds.

Settings' import works with the browsers in `~/.config` (Thorium, Chrome, Edge, Brave, Vivaldi, Opera,
Chromium).

- Saved passwords and cookies there are encrypted either with Chromium's fixed key, or with the browser's own
  key, kept in your desktop's keyring (GNOME's keyring and others that offer the Secret Service). Thoron reads
  it from the keyring while the keyring is unlocked. It never adds, changes or unlocks anything there.
- With KDE's KWallet it reads the keys of Thorium, Chromium and Chrome from a wallet that is open already,
  as it is after you sign in to KDE. A closed wallet is not opened, so KWallet asks for nothing.
- Passwords behind a locked keyring or a closed wallet are counted in the report as not readable.

## Default browser

Windows 11 asks you to confirm your default browser for web links and files such as `.html`.
Thoron opens the Windows settings page from the welcome page or from Settings. If you decline,
your existing defaults stay in place.

The full guide, with every command: [IMPORT.md](https://github.com/KuchiSofts/thoron/blob/main/docs/user/IMPORT.md).
