// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks' docstrings, word for word: the help of each command, its command lines naming this program; and the
//! scripts the checks send to their pages that are theirs alone.

/// The help of `thoron-qa-mail mail-auto-backup-check`.
pub const MAIL_AUTO_BACKUP_DOC: &str = r#"Thoron M-Notifier's backup written by itself into a chosen folder, checked end to end and offline (ROADMAP
P5.77).

A local server stands in for the mail server, with made-up mailboxes, as in `thoron-qa-mail mail-imap-check`; nothing leaves
the PC and no real account is used. The M-Notifier's own page is opened as a tab and its Backup tab is worked
through its own switch, buttons and fields. The browser is told to look every few seconds instead of every two
minutes, and is given the folder instead of the system's dialog. Steps:

    off        while it is off nothing is written, and "Save one now" says so
    plain      turned on: a backup comes into the folder by itself; without a passphrase it holds the mailboxes and
               not one password
    unchanged  nothing changed: no new file
    changed    the order changed: a new file, with the new order
    sealed     a passphrase kept: the next one is sealed, shows no password or address, and opens with that
               passphrase only; a short one is refused; the passphrase is in neither the profile nor the page
    kept       with 3 kept, only its own 3 newest files stay; the person's other files there are untouched
    restart    after a restart nothing new is written while nothing changed; its newest file deleted, it is
               written again
    gone       the folder taken away: the page says so, "Save one now" answers "folder", nothing crashes
    now        the folder back: "Save one now" writes one at once, even with nothing changed

    thoron-qa-mail mail-auto-backup-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-bridge-check`.
pub const MAIL_BRIDGE_DOC: &str = r#"Thoron M-Notifier reading Proton Mail through Proton Mail Bridge, checked end to end and offline (ROADMAP P5.77).

Proton Mail Bridge is Proton's own app on the person's computer: it serves the mailbox over IMAP on 127.0.0.1
with a certificate it makes itself, which no authority signs. Thoron trusts that certificate by its SHA-256,
pinned when the mailbox is added. Here local servers stand in for Bridge (`ImapServer` with TLS, certificates
made for the run), with made-up mailboxes; nothing leaves the PC and no real account is used. Steps:

    form       a Proton address in the page's form fills in Bridge's address and port, and says to use the
               password Bridge shows
    starttls   a mailbox on a Bridge that greets in plain text (its default): added over STARTTLS, counted, and
               its certificate pinned (the one the server has)
    ssl        a mailbox on a Bridge that waits for TLS at once: added and counted
    refused    a wrong Bridge password: not added
    plain      a server on this computer without TLS: not added, and no password was sent to it
    changed    Bridge with another certificate: the look says so, and the password is not sent to it
    retrust    the mailbox edited with its password typed again: the new certificate is pinned, and it is counted
    kept       the mailbox edited without its password (only its mail page): the pin stays, nothing signed in
    restart    after a restart the mailbox is counted with its pin; its password is in no file as it is

    thoron-qa-mail mail-bridge-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-check`.
pub const MAIL_DOC: &str = r#"Thoron M-Notifier, Thoron's mail notifier, checked end to end and offline (ROADMAP P5.75, P5.76).

The notifier reads Gmail's feed of unread mail (mail.google.com/mail/u/N/feed/atom) of every Google account the
profile is signed in to. Here a local server stands in for Gmail (the browser is told so with a switch only a
local server is accepted for), with made-up accounts; nothing leaves the PC and no real account is used. The
notifier's menu is opened as a tab and asked for what it shows. Steps:

    accounts  the two accounts the server has are found, each with its unread count and newest messages, and
              the third address (no account there) ends the look; what was there at the first look is not new,
              and the settings have their defaults
    new       a message the server adds is found at the next look: the unread count goes up and it is new
    seen      the account's inbox opened from the menu: its new mail is counted from then (0 new, still unread)
    settings  a setting changes (and a value it does not know is refused), and an account not watched is not
              counted
    alerts    (P5.78) as it comes, the M-Notifier only counts: new mail made a sound and no notice; with the
              notice switched on and the sound off, the next new mail makes a notice and no sound
    which     (P5.77) what of Gmail is counted: only the Primary tab (its own feed), the inbox and spam (the
              spam's feed added, its messages marked), and the whole inbox again; where Gmail does not know
              the Primary tab's feed, the inbox is counted
    links     a message whose link leads off Gmail is shown without the link
    out       an answer of 401 for the first account (no sign-in) is told as "signed-out", with no account
    broken    a feed that is not XML leaves the notifier working (no account, no crash), and it reads the next

    thoron-qa-mail mail-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-imap-check`.
pub const MAIL_IMAP_DOC: &str = r#"Thoron M-Notifier's mailboxes by address and password, and its backup, checked end to end and offline
(ROADMAP P5.77).

A mailbox a person adds with its address and password is looked at over IMAP. Here a local server stands in
for the mail server (the browser is told so with a switch that only takes a loopback address, and talks to it
in plain text; a real server is always reached over TLS), with a made-up mailbox; nothing leaves the PC and no
real account is used. The M-Notifier's page is opened as a tab and worked as a person works it. Steps:

    refused   a wrong password: the mailbox is not added, and the answer says the sign-in was refused
    added     the right password: it is added, its unread mail is counted and the newest messages are read,
              their words decoded from the form mail carries them in (UTF-8 and another charset)
    secret    the password is nowhere in the profile's files as it is, and the page is never given it
    new       a message that comes later is new, and makes the M-Notifier's sound
    seen      the mailbox opened from the menu: its new mail is counted from then
    restart   the browser closed and started again: the mailbox is there and is looked at
    backup    a backup sealed with a passphrase holds no password as it is; one without a passphrase holds
              none at all unless asked; the mailbox removed and the sealed backup read brings it back; the
              wrong passphrase, no passphrase and a changed file are refused

    thoron-qa-mail mail-imap-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-manage-check`.
pub const MAIL_MANAGE_DOC: &str = r#"Thoron M-Notifier's accounts in the person's order, its mailboxes and the accounts of its list edited, and its
backup saved by the browser into a file, checked end to end and offline (ROADMAP P5.81).

A local server stands in for the mail server, with made-up mailboxes, as in `thoron-qa-mail mail-imap-check`; nothing leaves
the PC and no real account is used. The M-Notifier's own page is opened as a tab and worked as a person works it,
through its own buttons where a person would press one. Steps:

    order      two mailboxes put in another order: the list follows it at once, the page's arrows and dragging
               change it, and it is the same after a restart
    refused    a mailbox edited with a wrong password: refused, and the mailbox stays as it was
    password   its password changed at the server: the edit with the new one is signed in to and kept; the new
               password is nowhere in the profile's files as it is, and the page is never given it
    renamed    its address changed: its password, its place in the order and whether it is watched go with it
    webmail    only its mail page changed: kept without signing in again
    list       an account of the list edited: its address and name change and its password stays; the address
               of another account of the list is refused; a new app password makes it a mailbox too
    saved      the backup saved by the browser into a file holds the whole backup, with the order; through the
               page's own button, sealed with a passphrase, it holds no password and no address as they are
    unwritable a file that cannot be written is told ("write") and nothing is left there

    thoron-qa-mail mail-manage-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-place-check`.
pub const MAIL_PLACE_DOC: &str = r#"Thoron M-Notifier's envelope, where it is and what it says, checked end to end and offline (ROADMAP P5.76).
Windows only.

The envelope is next to the address bar (in the toolbar), in the address bar, or in both, where the person
chooses, as Thoron adblock's shield. The toolbar and the address bar are part of the window, which a headless
browser does not draw, so this check runs the browser with a window placed off the screen and finds the
envelopes with Windows UI Automation (their names follow what they say). A local server stands in for Gmail
(as in thoron-qa-mail mail-check) with a made-up account; nothing leaves the PC. The M-Notifier's menu is opened as a tab
and its settings are changed there as a person does. Steps:

    place     in the toolbar only (the default), in the address bar only, and in both
    says      the envelope says how much mail there is: unread mail there at the first look is not new; a new
              message is; opening the account's inbox counts the new mail from then
    position  where in the toolbar (right after the address bar, next to the menu, after the extensions) and
              where in the address bar (at the far end, before the other icons, with them); the order of the
              buttons shows it
    drag      (P5.78) the toolbar's envelope is moved with the mouse: past Thoron adblock's shield next to it
              the two change places, back again, and from next to the menu to the address bar's end it
              is the first button there; a press that moved it opens no menu (the mouse messages are sent to the window; the real
              mouse is not moved)

    thoron-qa-mail mail-place-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 when every step passes (or the check does not apply, on another system).
"#;

/// The help of `thoron-qa-mail mail-settings-check`.
pub const MAIL_SETTINGS_DOC: &str = r#"Thoron M-Notifier's settings page and its sounds, checked end to end and offline (ROADMAP P5.82).

A local server stands in for the mail server, with made-up mailboxes (`thoron-qa-mail mail-imap-check`); nothing leaves the
PC and no real account is used. The sound is counted, not heard (the offline checks' switch), so what was
played and what was held back are read from the page's state. Steps:

    tabs       the page has its five tabs; each shows its own part and the address keeps it (#manage/alerts)
    settings   the menu's Settings button opens the page in a tab
    one list   every account is listed once on the page: two mailboxes and an account of the list, one of
               them in the list and a mailbox at once; no address shows twice
    sounds     Windows' own sound and ten made ones; each can be heard (played on asking); the sound and its
               volume chosen are kept
    own sound  an account with no sound of its own takes the one for all; one set to "no sound" stays quiet
               when its mail comes, the others play theirs
    quiet      in quiet hours no sound plays and no notice shows; without them it plays again
    backup     the backup holds the sound, the volume, the quiet rules and each account's own sound

    thoron-qa-mail mail-settings-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-signin-check`.
pub const MAIL_SIGNIN_DOC: &str = r#"Thoron M-Notifier asks Gmail only while somebody is signed in to Google, checked offline (ROADMAP S.15).

A profile nobody signed in to Google with must not tell Google that it is running, so the notifier looks at
Gmail's feed only while the browser's own list of the Google accounts in its cookies has an entry. Here no
outside name can be resolved, so nothing leaves the PC and no real account is used; that also tells the two
cases apart: a look that did not ask Gmail ends as "signed-out", one that asked ends as "offline". Steps:

    quiet     a new profile: the look ends as "signed-out" without asking Gmail
    asked     the same profile with a made-up account in the browser's list of signed-in Google accounts (and
              a made-up Google cookie, without which the browser empties that list): the look asks Gmail

    thoron-qa-mail mail-signin-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail mail-xn-check`.
pub const MAIL_XN_DOC: &str = r#"Thoron M-Notifier reads X-notifier's file of accounts, checked end to end and offline (ROADMAP P5.80).

X-notifier exports its accounts to a file sealed with a passphrase ("chrome.xn"). The M-Notifier's page reads
such a file: its Google accounts go into a list the M-Notifier keeps (address, the name the person gave it, the
password encrypted by the system), one whose password is an app password becomes a mailbox, and what is not
mail is left out. Here the file is written by thoron-qa-checks' `xn_file` with made-up accounts, local servers stand in for
Gmail and for a mail server, and no outside name can be resolved: nothing leaves the PC. Steps:

    wrong     a wrong passphrase: the page says so and nothing is taken
    read      the right one: its three Google accounts are in the list (one written without "@", so it is a
              Gmail address; one with the name it had), the one with an app password is a mailbox as well, two
              entries that are not mail are left out
    secret    no password of the file is in the profile's settings as text, and none in what the page is told
    counted   an account of the list that Gmail answers for (written another way) is shown as counted, and
              so is the one that is read as a mailbox; the one nobody is signed in to is not
    many      twelve Google accounts are all found (the M-Notifier stopped after ten)
    sign-in   "Sign in" opens Google's page with the address filled in, and only for an address of the list
    kept      after the browser starts again the list is there, with its passwords kept
    backup    the M-Notifier's own backup holds the list: without passwords, with them, and sealed; a removed
              account comes back from it

    thoron-qa-mail mail-xn-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail about-updater-check`.
pub const ABOUT_UPDATER_DOC: &str = r#"What the About page says about updates, and what the updater asks for, in a real build (ROADMAP P3.9, P3.20).

The build starts headless with a fresh profile of its own and every outside name unresolvable, without
--disable-background-networking (so the updater may do what it does on its own), and with a network log.
The About page (chrome://settings/help) is opened, as a person opening it asks for a look.

    without a key (every build until the key ceremony, P2.11): the page shows no update line, and the
    updater asks no host at all, neither on its own nor when the page opens (no name that belongs to
    GitHub in the network log)
    with --expect-key: the page shows a line, and the updater asked github.com (offline here, so the
    line says Thoron couldn't check for updates)

    based on   when the page shows the line under the version ("Based on Chromium <version>", in builds with a
               Thoron rebuild number), it names Chromium: on 2026-11-25 every 159 build read "Based on Thoron"

    thoron-qa-mail about-updater-check --browser <Chrome-bin>\thoron.exe --work <scratch dir> [--expect-key]
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail about-updater-states-check`.
pub const ABOUT_UPDATER_STATES_DOC: &str = r#"Every state of the About page's update line, in a running Thoron (ROADMAP P3.9). Windows only.

It needs a build that trusts the published TEST key (`thoron_update_public_key` set to the test key of
`thoron-update-manifest vectors`, whose private half is in the repository; nothing shipped trusts it). That build
runs as a portable copy (`thoron-release portable build`), so an update goes into the copy's own folder and never
into this PC's own Thoron. github.com, where the updater looks, is mapped to a local HTTPS
server (`--host-resolver-rules`) with a certificate made for this run and trusted by this browser only
(`--ignore-certificate-errors-spki-list`); every other name is unresolvable. The manifests are signed with the
test key, as `thoron-release release` signs a release's.

Each case starts from a fresh copy of the portable folder, opens chrome://settings/help (which asks the
updater to look and to install what it finds) and reads the update line every 0.3 s. A line that names
Chromium instead of Thoron is a problem too (the first run found "Chromium is up to date": a tree where
upstream's string step had not run):

    up to date        the manifest names this build's version                     "... is up to date"
    no release        there is no manifest (404), and the copy never accepted one  "... is up to date"
    error             the server answers the manifest with 503                     "... isn't available right now"
    cannot verify     the manifest is signed with another key                      "couldn't verify the update ..."
    no package        a newer version, only for SSE4 computers                     "... not yet for this type"
    needs installer   a newer version whose updater must be newer than this one,
                      with an installer only (no portable package)                 "... needs its own installer"
    update            a newer version (this build under the newer version's folder name); the manifest
                      comes after 3 s and the package slowly: "checking", then "updating" with its
                      percentage, then "relaunch"; the copy's `current` then names the newer version

    thoron-qa-mail about-updater-states-check --chrome-bin <test key build's Chrome-bin>
        --launcher <out>\thoron_launcher.exe --updater <out>\thoron_update.exe --work <scratch dir>
With `--through-proxy` (ROADMAP P4.3) every case goes through a local HTTP proxy (CONNECT, as a company's):
the browser is given it as its proxy and every direct connection fails, so an update arrives only through it;
the proxy must have carried the tunnel to github.com. A proxy that asks for a sign-in is not part of it.
With `--manifest-key <file>` (ROADMAP P3.20) the build is a release build, which trusts Thoron's real key, and
the manifests are signed with that key's private half, read from the file the key ceremony unlocked
(docs/release/KEYS.md; never printed, never copied). The "cannot verify" case is then signed with the test key.

Then the update modes (ROADMAP P3.26, P3.33), each on a fresh copy with a newer release and its package served;
the server keeps the name of every file asked for, so a look and a download are told apart:

    mode notify   update-mode "notify": the page says it only tells, its switch shows "notify", the manifest is
                  asked for and the package never; the copy keeps its version
    mode off      update-mode "off": opening the page says it did not look and asks for nothing, nor does
                  another section and back; the Check again button looks and only tells (no package)
    critical      the same release marked critical, in "notify": the line begins "Important security update."
    switch        the page's switch set to off, notify, then auto: each writes Application\update-mode; auto
                  then installs the release (the line asks for a relaunch, `current` names it)
    take-up       (ROADMAP P3.29) "auto" with a take-up share of 1 in the copy's take-up record: the page says the
                  release installs by itself within 48 hours and downloads nothing, the line under the status
                  says when the update information was last verified (P3.32), and Check again installs at once
    halted        a signed manifest naming an older release, as a halt does: the page says this version is
                  newer than the release Thoron offers now, nothing is downloaded, and update.log names the
                  verified manifest and the downgrade
    overdue       (P3.32) last-verified written 20 days back and github.com blocked (its name does not resolve):
                  the line says the look failed, the line under it gives the notice, also after the switch is set
                  to off, and update.log names the failure (network_error_105) and holds no path, name or address
    off-overdue   (P3.32) a copy started in "off" with last-verified 20 days back: the page says it did not look,
                  the line under it gives the notice from the record, and nothing is asked for
    schedule      (with --schedule, about 11 minutes, in a window) "notify" without the About page: the
                  browser's own look 10 minutes after the start is in update.log as update_available, nothing
                  is downloaded, and the app menu has the item "Thoron 0.1.2 is available" (UI Automation;
                  read up to four times, and the line says how many browser processes it found and every
                  error on the way)

Every copy starts with a take-up record of a share of 0 in its update folder, so an automatic look installs at once.
`--modes` runs only these. Exit status 0 only when every case shows its state.
"#;

/// The help of `thoron-qa-mail thoron-setup-check`.
pub const THORON_SETUP_DOC: &str = r#"ThoronSetup.exe, the one installer for good, with real programs and offline (ROADMAP P3.19).

The build of ThoronSetup for tests (thoron_setup_for_tests.exe: it trusts only the published test key of the
reference tool and takes its release from a folder) is given releases that the reference tool,
thoron-update-manifest, makes and signs with that test key. The "installer" of a release is a stand-in
program (any program that ends by itself with 1; thoron_update.exe prints its usage and does). Only 0 is
an install (ROADMAP P3.45): 1 is the mini installer's GENERIC_ERROR, so Setup says the installer stopped with
code 1 and ends with 6. The runs by hand have thoron-installer-stand-in for installer, a program of this
package (cargo puts it beside thoron-qa-mail) that ends with the code THORON_STAND_IN_EXIT gives it, which
Setup passes on. Then:

    good        the release verifies: the stand-in is downloaded, checked and run (exit 6)
    changed     one byte of the installer differs from what the signed manifest names: it is deleted, never
                run (exit 5)
    forged      the manifest's signature does not hold: nothing is downloaded (exit 2)
    expired     the clock is past the manifest's end: nothing is installed (exit 2)
    processor   on a processor without AVX2 the release, which has an AVX2 installer only, has none for it
                (exit 3); on one without SSE4.2 Thoron cannot run at all (exit 3)
    too old     the release asks for a newer updater than this ThoronSetup (exit 7)
    scheduled   (ROADMAP P3.10) the daily look of an installed copy, `--scheduled`, with a program folder made
                for it (each version folder holds a chrome.dll, as the installer leaves it): a release newer
                than its newest version folder is downloaded, checked and run (exit 6); one that is not
                newer is left (exit 8); with updates set to notify or off nothing is fetched (exit 9); the copy
                keeps its build (`--variant=win-x64-sse4`: the release has no SSE4 installer, exit 3); on a
                metered connection nothing is downloaded (exit 10); the take-up record in the update folder
                beside the program folders holds a share of 0, and with a share of 1 the copy waits its turn
                (ROADMAP P3.29, exit 11) and downloads nothing: that case's release has no installer, so a
                download would end in exit 4; a release kept as refused before (refused-release in the update
                folder names it with every_user_copy, ROADMAP P3.47) is not downloaded either (exit 16, its
                release has no installer), and Setup says it was not downloaded again and why; a release older
                than what a browser of the copy accepted (update-serial in the update folder is one higher,
                ROADMAP P3.49) is a replay, and nothing is downloaded (exit 2)
    by hand     (ROADMAP P3.45, P3.46, P3.47) a run without `--scheduled` of a copy installed for this user,
                given a program folder: an installer that ends with 3 (a copy for every user is there, which
                it started) ends Setup with 16, with 4 (a newer version is installed) with 17, and with 125
                (Cancel) with 18, each with words of its own, and after 4 the refusal kept in the update folder
                names the release with newer_installed; the last ends with 0 and installs, so Setup says
                the release is installed (exit 0), and the refusal the runs before it kept is gone from the
                update folder
    update.log  (ROADMAP P3.32) the daily looks wrote one line each into the update folder beside their
                program folders (installer_failed with installer=1, up_to_date, mode_notify, mode_off,
                metered, take_up, refused_before, replayed), and the runs by hand one each (every_user_copy with
                installer=3, newer_installed with installer=4, cancelled with installer=125, installed with
                installer=0), with codes and numbers only, and the verified manifest renewed last-verified there. The build for tests keeps
                its serial only in the folder --program-folder names, and update.log, last-verified and take-up
                only in the Update folder beside it (<program folder>\..\Update); without --program-folder it
                keeps nothing
    shipped     (with --shipped) the ThoronSetup.exe that ships holds none of the switches only the build
                for tests takes, and not the test key (thoron-release release checks it the same way)

    thoron-qa-mail thoron-setup-check --setup <out>\thoron_setup_for_tests.exe
        --stand-in <out>\thoron_update.exe --work <scratch dir> [--shipped <out>\ThoronSetup.exe]
"#;

/// The help of `thoron-qa-mail mail-portable-bind-check`.
pub const MAIL_PORTABLE_BIND_DOC: &str = r#"Where Thoron M-Notifier's saved passwords go in a portable copy, checked end to end and offline.
Windows only.

A portable copy may be on a drive somebody else can write to, so a mailbox's password is kept together with the
server it is for, and an entry without that (saved by Thoron 0.1.12 or earlier, or put there) waits until the
person confirms its server. A local server stands in for every mail server, with made-up mailboxes, as in
`thoron-qa-mail mail-imap-check`, and counts each connection; nothing leaves the PC. The copies are made around
the build with junctions and each has a throwaway profile. The old entries are saved by the browser given with
--legacy-browser, or else by the build itself run as an installed copy, which keeps the old form. "Asked" means:
the mailbox is in the list with "Confirm its server", and nothing connected in the first look, 15 seconds after
the start, nor after "Check now". Steps (those marked setup only prepare, and pass with an older Thoron too):

    old-entries          (setup) two mailboxes are added and read; the profile keeps them in the old form
    asked                the portable copy asks about both; the page names the server, the port and the name
    confirmed            "This is its server" pressed for one: signed in to and counted; the other is still asked
    one-question         the confirmed one edited, the other not editable without its password: the other is still
                         kept in the old form and still asked about
    restart              after a restart the confirmed one is read without a question, the other is asked about
    changed              another host written into the confirmed one's entry: it is gone and nothing signs in to it
    installed            an installed copy reads the old entry without a question, and keeps the old form after
                         an edit
    installed-legacy     (with --legacy-browser) Thoron 0.1.12 on that profile again still signs in
    installed-restored   a backup without passwords read back unchanged asks nothing; with another host in it
                         the mailbox is asked about, after a restart too
    portable-added       (setup) a mailbox added in a portable copy is read
    portable-restored    the same backups in the portable copy
    planted              (setup) a copy locked with a passphrase; the saved password of an account of its list is
                         copied into a new mailbox entry that names another server
    planted-locked       the copy opened with its passphrase asks about that entry
    planted-removed      the lock removed without an answer: the next start still asks
    planted-relocked     locked again: the next start still asks
    backup-old           (setup) the backup written by itself, sealed with a passphrase kept in the old form
    backup-installed     an installed copy goes on writing it without a question
    backup-asked         a portable copy writes none, and the page says to type the passphrase again
    backup-typed         typed again, a backup is written that opens with it, and it is kept in the new form
    backup-restart       a restart asks nothing and still writes
    backup-legacy        (with --legacy-browser) Thoron 0.1.12 on that profile writes one without any password
    backup-swapped       another saved value put in the place of the passphrase: no backup is written

    thoron-qa-mail mail-portable-bind-check --browser <out>\thoron.exe --work <scratch dir>
        [--legacy-browser <Thoron 0.1.12>\thoron.exe]
Exit status 0 only when every step passes.
"#;

/// The help of `thoron-qa-mail update-fuzz`.
pub const UPDATE_FUZZ_DOC: &str = r#"Coverage-guided fuzzing of the updater's readers (ROADMAP S.2, U9): seeds and a timed run.

Two libFuzzer targets of components/thoron_update, built with a fuzzing engine (use_libfuzzer = true; on
Windows also is_asan = true, a release and static build, where the build's own protoc stops on
AddressSanitizer reports of its own before the targets are built, so they are run on the Linux build):

    thoron_update_manifest_fuzzer     the signed manifest past its signature: the first byte of an input
                                      picks the copy, the rest is the manifest; the target signs it with the
                                      published test key and runs the whole check
    thoron_update_delta_list_fuzzer   a delta's file list (delta.json), from 158.0.8127.3010 to .6500

`seeds` writes valid inputs for both, made with the reference tools (thoron-update-manifest, the
format of thoron-release delta), so the run starts from inputs that get all the way through.
`run` runs a target for a time with its corpus and dictionary, keeps what it finds in the corpus, and
reports the number of inputs, the coverage it reached and every crash (libFuzzer writes the input that
crashed as crash-<hash> in the artifact folder).

    thoron-qa-mail update-fuzz seeds --out <corpus root>
    thoron-qa-mail update-fuzz run --fuzzer <out>\thoron_update_manifest_fuzzer.exe
        --corpus <corpus root>\manifest --dict <src>\components\thoron_update\manifest_fuzzer.dict
        --seconds 3600 --artifacts <folder> [--md <report.md>]
"#;

/// `thoron-qa-mail mail-settings-check`: TAB_SCRIPT, every tab of the settings page pressed, and the parts each
/// shows.
pub const TAB_SCRIPT: &str = r#"(async () => {
  const shown = () => [...document.querySelectorAll('#page .panel')].filter((p) => !p.hidden).map((p) => p.id);
  const tabs = [...document.querySelectorAll('#tabs [role=tab]')];
  const out = {tabs: tabs.map((tab) => tab.dataset.tab)};
  for (const tab of tabs) {
    tab.click();
    await new Promise((done) => setTimeout(done, 150));
    out[tab.dataset.tab] = shown();
  }
  out.address = location.hash;
  return JSON.stringify(out);
})()"#;

/// `thoron-qa-mail mail-xn-check`: STATE_TEXT, what the page's backup part says.
pub const STATE_TEXT: &str = "document.getElementById('backup-state').textContent";
