// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-thoron-setup-check`: ThoronSetup installs real Thoron releases, one after the other, on a
//! clean Windows (ROADMAP P3.19). Its whole description is [`DOC`], its help.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `thoron-setup-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value as Manifest;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::about_updater_states_check as st;
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{self as sb, Results};
use thoron_qa::{files, py};
use thoron_update_manifest as mf;

use crate::logon::{self, Start, System};
use crate::sandbox_browser_update_check as bu;
use crate::sandbox_profile_question_check as pq;
use crate::shared::{self, Inside, INSIDE_PROGRAM};
use crate::update_checks as uc;

/// The docstring: the help of the command.
pub const DOC: &str = r#"ThoronSetup installs real Thoron releases, one after the other, on a clean Windows (ROADMAP P3.19). Windows only.

thoron-qa-mail thoron-setup-check runs ThoronSetup's build for tests on this PC with a stand-in for the installer.
This check gives it the real installers of two builds, in Windows Sandbox (a clean Windows, gone when it closes,
its network off). The releases are made and signed here with the published test key, the only key the build for
tests trusts; it reads a release from a folder (`--from-folder`) and says its outcome in a file
(`--message-file`). Then the same thoron_setup_for_tests.exe:

    first     with nothing installed, release A, its first two looks failing (--fail-first-looks=2, as a
              network that is still coming up; ROADMAP P3.24): Setup looks again, checks A's installer against
              the signed manifest and runs it: exit 0, and A's version folder is installed
    profile   A started (Application\thoron.exe) and closed as a person closes it: User Data has its Local State,
              a profile for B's snapshot, and there is no Update\pending-snapshot yet, so the marker B's start
              finds is the daily task's, never one of A's own updater
    next      release B, a newer build (--next must be newer than --first), installed over A by Setup with the
              daily task's switches (--scheduled --variant=win-x64-avx2, its installer silent, no dialog; the
              copy is named with --program-folder, which only the build for tests reads without --way-back); the
              copy's take-up share is set to 0 first (Update\take-up, ROADMAP P3.29), so it does not wait its
              turn: exit 0, B's folder is there. Setup is run with --pause-before-launch (ROADMAP P3.35): once its
              download has kept the installer's full size for three seconds, so it is checked and held, the
              check writes over it, renames it, deletes it and renames its folder, notes whether an installer
              already runs, then runs ThoronSetup by hand (locked, ROADMAP P3.46) before letting Setup go on;
              each swap must be refused, and the installer then seen running must run from the download and be,
              by its SHA-256 read while it runs, the file Setup checked
    locked    while "next" is paused holding the copy's update lock, a second thoron_setup_for_tests.exe run by
              hand (no --scheduled, no --way-back, --program-folder naming the copy, the signed manifest of "next"
              without its installer): stops before any download with exit 15 ("Another update of this Thoron is
              running") and logs setup_ended scheduled=no exit=15 reason=busy in update.log (ROADMAP P3.46)
    locked_free  after "next" returns (before "start"), the same hand run once more against the manifest without
              its installer: the lock is free again, so Setup gets past the lock and stops at the missing
              installer with exit 4 (setup_ended scheduled=no exit=4 reason=download_failed, no busy line)
    start     B's first start (Application\thoron.exe), up to a minute for update.log's snapshot line, then
              closed (ROADMAP P3.39). When B's major version is above A's, the daily task left
              Update\pending-snapshot holding A's version, and the first start took Snapshots\before-<B> with
              its snapshot.json, removed the marker and logged snapshot_taken of at least one profile; else
              there is no marker and no
              snapshot
    changed   a newer release whose installer differs by one byte from what its signed manifest names: the
              download is deleted and never run (exit 5); the version folders stay as they were after "next"
    forged    a manifest changed after it was signed: Setup cannot verify it (exit 2, bad_signature); the version
              folders stay as they were after "next"

With --older <runs|shutdown|starts> (ROADMAP P3.40; A must be Thoron 0.1.12 or later, and --setup built from A's
tree, since the daily task runs A's own Setup), A is used while B, a release of a higher major version, is put in
place, and "start" must still find the marker and take its snapshot:

    runs      A is started before "next" and runs through it: when Setup ends, thoron.exe is still A and B's waits
              beside it as new_thoron.exe. A is then closed as a person closes it and puts B in its place as it
              ends, so "start" is B's first. A's version folder, in use until then, may be gone after it
    shutdown  the same, but A is ended without a word, as Windows ends it when the PC is switched off: B still waits
              as new_thoron.exe, and "start" is a start of A, which puts B in its place and starts it
    starts    before "next", the marker is written as Setup writes it before its installer runs (A's version), A is
              started and closed, and the marker must still hold A's version: the part an A before 0.1.12 fails. A
              start in the middle of an install does the same to the marker, at a moment a check cannot hit each
              time

With --way-back (ROADMAP P3.27; give the --setup built as A, since Setup records only a release not older than
itself), "first" names the copy too (--program-folder), so A's release is recorded; after A's start a marker is
put into its profile and the profile's snapshot taken (thoron-profile-check, from --tools); after the steps:

    way-back  Setup's own way back (--way-back --program-folder, the build for tests, A's installer in
              www\first under the name in the release's address): exit 0, "is installed again", the Thoron it
              starts opens a window and closes when asked, A's folder there, thoron.exe A, passed-over naming B,
              and the DowngradeVersion put under HKCU\Software\Thoron before it (B's version, as an older
              installer writes it) gone, that key read and holding the installer's pv
    passed    the daily task's run with B on offer again: exit 8, "was passed over", the folders unchanged
    A         started as a person starts it: the marker is there and the profile compares equal with its
              snapshot from before B

With --hold-newer as well, a file of our own in B's version folder is held open through the way back, so the
installer cannot remove that folder: it must be left, and the way back must still pass every check above.

With --crashed-starts as well (ROADMAP P3.30), "start" is left out, since a version that started well is not
watched any more, and "way-back" is not run by the check but by B itself. A and B are of one major version unless
--answer gives the person's answer across two (the browser asks before it goes back across a major version):

    crashed   B, a build made for tests that ends in a crash with --thoron-test-crash (a local edit, in no release
              and not in source/) and that has the browser's own way back of an installed copy (ROADMAP P3.30, not
              in Thoron 0.1.12: such a build only counts the crashes and never hands off), is started three times
              with it; each start must leave a new crash report and no process. ThoronSetup.exe in B's folder is replaced by a stand-in first. The fourth start, without the
              switch, must hand off: the stand-in, copied into the temporary folder as Setup is, gets the
              browser's own switches (--way-back --program-folder --without-snapshot --crashed-starts) and runs
              the build for tests with them on A's release.
              update.log must count start_crashed 1, 2 and 3 and then say start_handed_off, and Setup must say
              that Thoron did not start three times in a row; the way back then passes every check above. A removes
              the copy of Setup at a start, once that runs no more, so one may be left until A's last start.
    after     with --after, release C, newer than B: the daily task's run with C on offer, once A has started: exit
              0, "is installed", C's folder there, and thoron.exe, started as a person starts it, is C and opens a
              window. Only the release that crashed is passed over

With --answer <put-back|keep> across two major versions (ROADMAP P3.52), B's first start takes
Snapshots\before-<B> before it crashes, since the daily task's marker was for a higher major version. After the
three crashed starts the fourth start opens the browser's task dialog before the hand-off: the check waits up to
a minute for it, saves its picture as out\question-installed.png and presses 100 for put-back (the way back puts
the profile back from the snapshot) or 101 for keep (the way back keeps it). update.log then has start_asked with
reason=put_back or reason=keep before start_handed_off; the switches lack --without-snapshot only for put-back;
and Setup says the profile is as it was before the update only for put-back. After A's last start the profile's
Bookmarks and Local State are judged against the answer. One major version refuses --answer, and two without it.

What --crashed-starts does not show: the shipped Setup's own download from github.com, and the Setup of B's folder
with the window that tells the person, as the build for tests runs in its place and writes its words to a file.

The About page's button is not driven: the shipped Setup it runs reaches only the real github.com, which the
Sandbox, its network off, does not.

After every step of Setup no download folder of it may be left (ThoronSetup<process>_<random>, which it makes for
each download in %windir%\SystemTemp, the Sandbox's account being an administrator without a split token, or in
%TEMP%), nor a ThoronWayBack* copy of Setup. A fresh install
updates automatically (no update-mode file), so the daily task's run needs no setting.

It needs an x64 host with AVX2: the releases are the win-x64-avx2 build, and the Sandbox has the host's
processor. Elsewhere Setup finds no installer for this computer (exit 3) and the check fails.

What runs in the Sandbox at logon stops at once under any other account. The check refuses to start while a
Windows Sandbox already runs (only one can, and it closes its own at the end), and deletes --work only when that
holds nothing but what it writes there itself (in, out and a .wsb file).

The shipped ThoronSetup.exe differs from this build only by the key it trusts and by the switches for tests,
which it does not have (thoron-qa-mail thoron-setup-check --shipped checks that, and thoron-release release before a release). It cannot
be pointed at another server, so its own run with Thoron's key waits for the first published release: in the
Sandbox neither a hosts file entry nor Windows' proxy setting reached its HTTP client (measured 2026-11-27).

    thoron-qa-sandbox sandbox-thoron-setup-check --setup <out>\thoron_setup_for_tests.exe
        --first <installer of release A> --next <installer of release B> --work <scratch dir>
        [--older <runs|shutdown|starts>] [--way-back [--hold-newer | --crashed-starts [--answer <put-back|keep>]
        [--after <installer of release C>]]] [--tools <target>\release]
Exit status 0 only when every step passes.
"#;

pub const VARIANT: &str = "win-x64-avx2";
pub const STEPS: [&str; 4] = ["first", "next", "changed", "forged"];
/// The exit status and the words of Setup's message each step should end with.
pub const WANT: [(&str, i64, &str); 4] = [
    ("first", 0, "is installed"),
    ("next", 0, "is installed"),
    ("changed", 5, "is not the installer"),
    ("forged", 2, "cannot verify the release (bad_signature)"),
];
/// The findings of A's start after its install, which makes the profile B's snapshot copies.
pub const PROFILE: &str = "profile";
/// The step that is the daily task's run (ROADMAP P3.10), and the findings of the new version's first start after
/// it (P3.39).
pub const SCHEDULED: &str = "next";
pub const START: &str = "start";
/// The marker the first start of a new major version takes its profile snapshot for
/// (components/thoron_update/snapshot.h).
pub const PENDING_SNAPSHOT: &str = "pending-snapshot";
/// `--older` (ROADMAP P3.40): the findings of A in use while the daily task puts B in place.
pub const OLDER: &str = "older";
/// `--older runs`: A runs through "next", so its thoron.exe is in use and B's waits as [`WAITING`]; then it is closed.
pub const OLDER_RUNS: &str = "older-runs";
/// `--older shutdown`: as [`OLDER_RUNS`], but A is ended as Windows ends it when the PC is switched off.
pub const OLDER_SHUTDOWN: &str = "older-shutdown";
/// `--older starts`: A is started and closed with the marker already there, before "next".
pub const OLDER_STARTS: &str = "older-starts";
/// The new version's program while the older one runs. The older one puts it in the place of thoron.exe when it is
/// closed (browser_shutdown.cc), or at its next start when Windows ended it (upgrade_util_win.cc, DoUpgradeTasks).
pub const WAITING: &str = "new_thoron.exe";
/// How long the first start may take for its snapshot, in milliseconds.
pub const SNAPSHOT_LIMIT: i64 = 60_000;
/// What prepare() makes in --work, beside the Sandbox's .wsb file.
pub const OWN: [&str; 2] = ["in", "out"];

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "thoron-setup-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon, followed by `way_back`
/// ([`WAY_BACK`] or [`WAY_BACK_HELD`]) when it is not empty.
pub fn wsb(work: &Path, way_back: &str) -> String {
    let command = if way_back.is_empty() {
        LOGON.to_string()
    } else {
        format!("{LOGON} {way_back}")
    };
    sb::wsb(work, &logon::logon_command(&command))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];

/// Whether `arg` is any of the crashed-starts runs (with or without an answer).
fn crashed_starts(arg: &str) -> bool {
    matches!(arg, CRASHED_STARTS | CRASHED_STARTS_PUT_BACK | CRASHED_STARTS_KEEP)
}

/// The answer of a crashed-starts run across a major version, if it has one.
fn answer_of(arg: &str) -> Option<&'static str> {
    match arg {
        CRASHED_STARTS_PUT_BACK => Some(ANSWER_PUT_BACK),
        CRASHED_STARTS_KEEP => Some(ANSWER_KEEP),
        _ => None,
    }
}
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// With `--way-back`, also the program that snapshots and compares the profile.
pub const WAY_BACK_PROGRAMS: [(&str, &str); 2] = [
    (INSIDE_PROGRAM, "thoron-qa-sandbox"),
    ("thoron-profile-check", "thoron-qa-checks"),
];

/// P3.35: the file the build for tests waits for between its check of the installer and its launch
/// (`--pause-before-launch`), in %TEMP%; the swaps are tried before it is written.
pub const READY: &str = "setup-ready";
/// What is written over the checked installer in the swap.
pub const SWAPPED: &[u8] = b"MZ swapped";
/// The swaps tried on the checked installer: written over, renamed, deleted, its folder renamed.
pub const SWAPS: [&str; 4] = ["write", "rename", "delete", "folder"];
/// How many polls (a second each) the download must keep its full size before the swaps: hashing it is done.
pub const SWAP_STABLE: u32 = 3;

/// P3.46: a run of ThoronSetup by hand (no `--scheduled`, no `--way-back`) while `next` holds the copy's update
/// lock during `--pause-before-launch`: stops before any download with exit 15, tells the person another update
/// is running and logs `busy` in `update.log`. After `next` returns, [`LOCKED_FREE`] runs the same command once
/// more and expects exit 4 (`download_failed`) with no `busy` line, proving the lock let go.
pub const LOCKED: &str = "locked";
pub const LOCKED_FREE: &str = "locked_free";
pub const LOCKED_EXIT: i64 = 15;
pub const LOCKED_FREE_EXIT: i64 = 4;
pub const LOCKED_WORDS: &str = "Another update of this Thoron is running";
/// How long a locked hand run may take before it is killed so `next` still finishes, in milliseconds.
pub const LOCKED_LIMIT: i64 = 30_000;

/// P3.27, `--way-back`: Setup's own way back (the build for tests run as the About page runs the shipped one), and
/// the daily task's run with B on offer after it.
pub const WAY_BACK: &str = "way-back";
/// `--way-back --hold-newer`: the way back with a file of B's version folder held open through it, so the
/// installer cannot remove that folder; a newer folder left behind must still count as a way back.
pub const WAY_BACK_HELD: &str = "way-back-held";
/// `--way-back --crashed-starts` (ROADMAP P3.30): the way back B itself starts after three crashed starts.
pub const CRASHED_STARTS: &str = "crashed-starts";
/// `--way-back --crashed-starts --answer put-back` (ROADMAP P3.52): across two major versions the browser asks
/// first, and the person puts the profile back from the snapshot.
pub const CRASHED_STARTS_PUT_BACK: &str = "crashed-starts-put-back";
/// `--way-back --crashed-starts --answer keep`: across two major versions the browser asks first, and the person
/// keeps the profile.
pub const CRASHED_STARTS_KEEP: &str = "crashed-starts-keep";
/// The answers to the browser's question across a major version.
pub const ANSWER_PUT_BACK: &str = "put-back";
pub const ANSWER_KEEP: &str = "keep";
/// Its findings: the crashed starts, what the browser handed to Setup, and update.log's lines of the start guard.
pub const CRASHED: &str = "crashed";
/// The switch that makes the build made for tests crash at its start (a local edit of that build, in no release).
pub const TEST_CRASH: &str = "--thoron-test-crash";
/// How many crashed starts in a row hand off (start_guard.h, kCrashedStartsBeforeFallBack).
pub const CRASHES: usize = 3;
/// How long a crashed start may take to write its report and end, in milliseconds.
pub const CRASH_LIMIT: i64 = 90_000;
/// The program of B's folder the browser copies and starts for the way back; the program inside takes its place
/// under this name ([`stand_in`]).
pub const STAND_IN: &str = "ThoronSetup.exe";
/// What the stand-in leaves in out: its own path and the switches it got, one a line; the exit status of the Setup
/// it ran.
pub const HANDED: &str = "handed-off.txt";
pub const HANDED_EXIT: &str = "handed-off-exit.txt";
pub const CRASHED_ROUTE: &str = "the browser's hand-off, its Setup replaced by thoron_setup_for_tests";
pub const CRASHED_WORDS: &str = "did not start three times in a row";
/// Setup's words at the end after the person chose to put the profile back.
pub const PUT_BACK_WORDS: &str = "with your profile as it was before the update";
/// `--after` (ROADMAP P3.30): the daily task's run with the release after B on offer, once the copy has gone back
/// from B, and the start after it.
pub const AFTER: &str = "after";
pub const AFTER_START: &str = "after_start";
/// The file put into B's version folder and held.
pub const HELD_FILE: &str = "way-back-held.txt";
pub const PASSED: &str = "passed";
pub const WAY_BACK_WANT: [(&str, i64, &str); 2] = [(WAY_BACK, 0, "is installed again"), (PASSED, 8, "was passed over")];
/// What the copy's update folder keeps for the way back (release_record.h, start_guard.h).
pub const RECORDS: [&str; 4] = ["installed-release", "previous-release", "start-guard", "passed-over"];
/// The value Chromium's installer leaves for a downgrade, which would move the profile aside at the next start;
/// Thoron's installer and the way back delete it, so the check puts one there before the way back.
pub const DOWNGRADE_KEY: &str = r"HKCU:\Software\Thoron";
pub const DOWNGRADE_VALUE: &str = "DowngradeVersion";
/// A value the installer writes into [`DOWNGRADE_KEY`] (the installed version): a read that finds it read the
/// installer's own key.
pub const INSTALLER_VALUE: &str = "pv";
/// A file put into A's profile before B: it is there again after the way back.
pub const MARKER: &str = r"User Data\Default\way-back-marker.txt";
/// The findings of the way back and of A's start after it.
pub const WENT_BACK: &str = "went_back";
pub const BACK_START: &str = "back_start";
/// How the way back was driven: Setup's own run (`--way-back`), not the About page's button, whose shipped Setup
/// reaches only the real github.com, which the Sandbox (network off) does not.
pub const ROUTE: &str = "thoron_setup_for_tests --way-back";
/// How long Setup may take for a step, in milliseconds.
pub const STEP_LIMIT: i64 = 600_000;
/// The task dialog buttons pressed by their IDs (no button's text is read: that is in Windows' language): IDYES,
/// Install, when the installer asks; IDOK, the result's OK, once the install has run.
pub const IDYES: i32 = 6;
pub const IDOK: i32 = 1;
/// What a method called on `$null` threw (Setup's message file there, but empty).
pub const NULL_CALL: &str = "You cannot call a method on a null-valued expression.";

/// `thoron-setup-logon`, what the Sandbox runs at logon (run.ps1 was): each step of [`STEPS`] in turn, the same
/// thoron_setup_for_tests.exe run on that step's release, the installer it starts answered (Install, then OK),
/// and what Setup said and left written to out\results.json after each (the steps' times to out\trace.txt);
/// after `first`, A's start ([`PROFILE`]); after [`SCHEDULED`], the new version's first start ([`START`]); then the
/// PC is shut down. A step that threw in the script ends the steps with its message as `error`. Under any other
/// account than the Sandbox's it stops at once, as the script's first line did.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    logon_as(system, "", out)
}

/// [`logon`], with `way_back` ([`WAY_BACK`], [`WAY_BACK_HELD`] or [`CRASHED_STARTS`]) the steps of `--way-back` too ([`go_back`]): A's
/// release is recorded at its install (`--program-folder`), a marker is put into A's profile and its snapshot taken.
pub fn logon_as(system: &dyn System, arg: &str, out: &mut dyn Write) -> u8 {
    let way_back = way_back_arg(arg);
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let folder = logon::inside_path(&["out"]);
    let thoron = logon::join(&system.env("LOCALAPPDATA"), "Thoron");
    let mut r = Ps::Ordered(Vec::new());
    let mut outcome = Ok(());
    for step in STEPS {
        outcome = run_setup(system, step, &thoron, &mut r, arg);
        if step == "first" {
            outcome = outcome.and_then(|()| use_profile(system, &thoron, &mut r));
            if way_back {
                outcome = outcome.and_then(|()| mark_profile(system, &thoron, &mut r, answer_of(arg)));
            }
            if older_arg(arg) {
                outcome = outcome.and_then(|()| use_older(system, &thoron, &mut r, arg));
            }
        }
        // a version that started well once is not watched any more (start_guard.cc, BeginStart)
        if step == SCHEDULED && !crashed_starts(arg) {
            outcome = outcome.and_then(|()| first_start(system, &thoron, &mut r));
        }
        if outcome.is_err() {
            break;
        }
    }
    if way_back {
        outcome = outcome.and_then(|()| go_back(system, &thoron, &mut r, arg));
    }
    if let Err(error) = outcome {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    logon::save(system, &logon::join(&folder, "results.json"), &r, 5);
    logon::trace(system, &folder, "done");
    system.stop_computer();
    0
}

fn logon_main(args: &[String]) -> u8 {
    let arg = args.first().map_or("", String::as_str);
    logon_as(&logon::Real::default(), arg, &mut io::stdout())
}

/// `$_.Path -like '*\ThoronSetup*\*.exe'`: a program Setup downloaded. It runs the installer from
/// `<temp>\ThoronSetup<process>_<random>\<start of its SHA-256>.exe`, a new folder base names (ROADMAP P3.35), in
/// %windir%\SystemTemp for an administrator without a split token (the Sandbox's account is one) and in %TEMP%
/// else.
pub fn setup_download(path: &str) -> bool {
    let path = path.to_lowercase();
    let marker = r"\thoronsetup";
    path.ends_with(".exe")
        && path.match_indices(marker).any(|(at, _)| {
            // the folder's name goes on to its end; the program's name is at least ".exe"
            let rest = &path[at + marker.len()..];
            rest.find('\\').is_some_and(|slash| rest.len() - slash > 4)
        })
}

/// %TEMP% and %windir%\SystemTemp, where Setup makes its download folders.
fn temp_folders(system: &dyn System) -> Vec<String> {
    let windows = system.env("SystemRoot");
    let system_temp = if windows.is_empty() {
        String::new()
    } else {
        logon::join(&windows, "SystemTemp")
    };
    [system.env("TEMP"), system_temp]
        .into_iter()
        .filter(|folder| !folder.is_empty())
        .collect()
}

/// Setup's download folders (`ThoronSetup*`) left in %TEMP% and %windir%\SystemTemp: it removes each once it has
/// run the installer, or once it found it is not the one the release names. The copies of Setup the About page's
/// way back runs (`ThoronWayBack*`, ROADMAP P3.27) count too.
pub fn downloads_left(system: &dyn System) -> usize {
    temp_folders(system)
        .iter()
        .flat_map(|folder| system.list(folder).unwrap_or_default())
        .filter(|item| {
            let name = item.name.to_lowercase();
            item.folder && (name.starts_with("thoronsetup") || name.starts_with("thoronwayback"))
        })
        .count()
}

/// The installer Setup downloaded and has not run yet: the first program in a `ThoronSetup*` folder.
fn downloaded(system: &dyn System) -> Option<String> {
    temp_folders(system)
        .iter()
        .flat_map(|temp| {
            system
                .list(temp)
                .unwrap_or_default()
                .into_iter()
                .filter(|item| item.folder && item.name.to_lowercase().starts_with("thoronsetup"))
                .map(|item| logon::join(temp, &item.name))
                .collect::<Vec<_>>()
        })
        .find_map(|folder| {
            system
                .list(&folder)
                .unwrap_or_default()
                .into_iter()
                .find(|item| !item.folder && item.name.to_lowercase().ends_with(".exe"))
                .map(|item| logon::join(&folder, &item.name))
        })
}

/// P3.35 and P3.46: while `next` waits before launching its verified installer (`--pause-before-launch`), it
/// holds both the verified file open and the copy's update lock; the swaps and the locked hand run are tried
/// before `setup-ready` lets it go on.
struct Swap {
    /// The size of the release's installer.
    size: Option<u64>,
    /// The SHA-256 of the release's installer: what Setup checked.
    checked: String,
    /// The download, once the swaps were tried.
    file: String,
    /// The installer seen running after the swaps: whether it runs from the download and is the file Setup checked.
    ran: Option<Ps>,
    /// The file Setup waits for.
    ready: String,
    /// The copy of `thoron_setup_for_tests.exe` in %TEMP%, started again by hand for P3.46.
    setup: String,
    /// The installed copy's root (%LOCALAPPDATA%\Thoron).
    thoron: String,
    /// The polls the download has kept its full size.
    stable: u32,
    /// What came of the swaps, once tried.
    tried: Option<Ps>,
    /// What came of the locked hand run (P3.46), once tried.
    locked: Option<Ps>,
}

/// "done", or "refused <Windows' error code>".
fn swap_outcome(done: io::Result<()>) -> String {
    match done {
        Ok(()) => "done".into(),
        Err(e) => format!("refused {}", e.raw_os_error().unwrap_or(0)),
    }
}

/// P3.46: ThoronSetup run by hand (no `--scheduled`, no `--way-back`) on the copy in `thoron` against
/// `www\locked` (the signed manifest of `next` without its installer). Called as [`LOCKED`] while `next` holds
/// the update lock during `--pause-before-launch` (expecting exit 15 `busy`) and again as [`LOCKED_FREE`] after
/// `next` returns (expecting exit 4 `download_failed` with no `busy` line, so nothing installs).
fn run_hand_locked(system: &dyn System, setup: &str, thoron: &str, step_name: &str) -> Ps {
    let input = logon::inside_path(&["in"]);
    let out = logon::inside_path(&["out"]);
    let app = logon::join(thoron, "Application");
    let www = logon::join(&input, &format!(r"www\{LOCKED}"));
    let message = logon::join(&out, &format!("message-{step_name}.txt"));
    let log_path = logon::join(thoron, r"Update\update.log");
    let log_before = logon::lines_of(&logon::read_text(system, &log_path).unwrap_or_default()).len();
    let temp_before = downloads_left(system);
    let args = vec![
        format!("--program-folder={app}"),
        format!("--from-folder={www}"),
        format!("--message-file={message}"),
    ];
    let p = match system.start(setup, &args, &Start::default()) {
        Ok(p) => p,
        Err(e) => {
            return Ps::ordered([
                ("exit", Ps::Str(logon::start_failed(&e))),
                ("said", Ps::from("")),
                ("temp_added", Ps::from("0")),
                ("log", Ps::from("")),
            ]);
        }
    };
    let until = system.now_ms() + LOCKED_LIMIT;
    while !system.wait(p, Some(0)) && system.now_ms() < until {
        system.sleep(1000);
    }
    let code = if system.wait(p, Some(0)) {
        system.exit_code(p).map(|c| c.to_string()).unwrap_or_default()
    } else {
        system.kill(p);
        "timeout".to_string()
    };
    let said = logon::read_text(system, &message)
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    let temp_added = downloads_left(system).saturating_sub(temp_before);
    let log_after = logon::lines_of(&logon::read_text(system, &log_path).unwrap_or_default());
    let added: Vec<String> = log_after
        .iter()
        .skip(log_before)
        .filter_map(|line| line.split_once(' ').map(|(_, rest)| rest.to_string()))
        .collect();
    let log = added.join("; ");
    logon::trace(
        system,
        &out,
        &format!("step {step_name} exit {code}; added in ThoronSetup {temp_added}; log '{log}'"),
    );
    Ps::ordered([
        ("exit", Ps::Str(code)),
        ("said", Ps::Str(said)),
        ("temp_added", Ps::Str(temp_added.to_string())),
        ("log", Ps::Str(log)),
    ])
}

impl Swap {
    fn new(system: &dyn System, www: &str, temp: &str, setup: &str, thoron: &str) -> Swap {
        let installer = logon::first_named(system, www, ".exe");
        let size = installer.as_ref().and_then(|installer| system.file_size(installer));
        let checked = installer
            .and_then(|installer| system.read(&installer).ok())
            .map(|bytes| thoron_common::sha256::hex(&thoron_common::sha256::digest(&bytes)))
            .unwrap_or_default();
        Swap {
            size,
            checked,
            file: String::new(),
            ran: None,
            ready: logon::join(temp, READY),
            setup: setup.to_string(),
            thoron: thoron.to_string(),
            stable: 0,
            tried: None,
            locked: None,
        }
    }

    /// One poll: once the download has kept its full size for [`SWAP_STABLE`] polls, Setup holds what it checked
    /// and the update lock; the swaps and the locked hand run (P3.46) are tried, whether an installer of it
    /// already runs is noted, then the ready file is written.
    fn poll(&mut self, system: &dyn System) {
        if self.tried.is_some() {
            self.watch(system);
            return;
        }
        let Some(file) = downloaded(system) else {
            self.stable = 0;
            return;
        };
        if self.size.is_none() || system.file_size(&file) != self.size {
            self.stable = 0;
            return;
        }
        self.stable += 1;
        if self.stable < SWAP_STABLE {
            return;
        }
        let launched = system.processes().iter().any(|(_, path)| setup_download(path));
        let folder = file
            .rsplit_once('\\')
            .map(|(folder, _)| folder.to_string())
            .unwrap_or_default();
        let write = swap_outcome(system.write_bytes(&file, SWAPPED));
        let rename = swap_outcome(system.move_item(&file, &format!("{file}.old")));
        system.remove_file(&file);
        let delete = if system.exists(&file) { "refused" } else { "done" };
        let moved = swap_outcome(system.move_item(&folder, &format!("{folder}-old")));
        self.file = file.clone();
        self.tried = Some(Ps::ordered([
            ("launched_before", Ps::Bool(launched)),
            ("write", Ps::Str(write)),
            ("rename", Ps::Str(rename)),
            ("delete", Ps::from(delete)),
            ("folder", Ps::Str(moved)),
        ]));
        self.locked = Some(run_hand_locked(system, &self.setup, &self.thoron, LOCKED));
        if let Err(e) = system.write_bytes(&self.ready, b"ready") {
            eprintln!("{READY} : {}", logon::system_message(&e));
        }
    }

    /// After the swaps, the first installer of Setup's seen running: whether it runs from the download, and whether
    /// its file is, byte for byte, the one Setup checked (its SHA-256 read while it runs).
    fn watch(&mut self, system: &dyn System) {
        if self.ran.is_some() {
            return;
        }
        let Some((_, path)) = system.processes().into_iter().find(|(_, path)| setup_download(path)) else {
            return;
        };
        let ran = system
            .read(&path)
            .map(|bytes| thoron_common::sha256::hex(&thoron_common::sha256::digest(&bytes)))
            .unwrap_or_default();
        self.ran = Some(Ps::ordered([
            // %TEMP% may name the Sandbox's account by its short name; the process's path is the long one
            (
                "from_download",
                Ps::Bool(
                    system
                        .long_path(&path)
                        .eq_ignore_ascii_case(&system.long_path(&self.file)),
                ),
            ),
            ("checked_file", Ps::Bool(!ran.is_empty() && ran == self.checked)),
        ]));
    }

    /// What came of it: the swaps (with the installer that ran) and the locked hand run, or `tried` false when
    /// the download was never seen held.
    fn found(self) -> (Ps, Ps) {
        let swap = match self.tried {
            Some(mut tried) => {
                tried.set(
                    "ran",
                    self.ran.unwrap_or_else(|| Ps::ordered([("seen", Ps::Bool(false))])),
                );
                tried
            }
            None => Ps::ordered([("tried", Ps::Bool(false))]),
        };
        let locked = self.locked.unwrap_or_else(|| Ps::ordered([("tried", Ps::Bool(false))]));
        (swap, locked)
    }
}

/// The version folders in `app`, with commas between them.
fn version_folders(system: &dyn System, app: &str) -> String {
    let names: Vec<String> = system
        .list(app)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.folder && !item.hidden && version_folder().is_match(&item.name))
        .map(|item| item.name)
        .collect();
    names.join(",")
}

/// Whether the logon's argument is one of `--older`'s.
fn older_arg(arg: &str) -> bool {
    [OLDER_RUNS, OLDER_SHUTDOWN, OLDER_STARTS].contains(&arg)
}

/// Whether the logon's argument is one of `--way-back`'s.
fn way_back_arg(arg: &str) -> bool {
    arg == WAY_BACK || arg == WAY_BACK_HELD || crashed_starts(arg)
}

/// The script's `RunSetup`: Setup started on the step's release and watched for up to ten minutes, the
/// installer's dialog answered, a Thoron the installer started closed again, and the step's findings saved.
/// [`SCHEDULED`] is the daily task's run of the copy in `thoron` (%LOCALAPPDATA%\Thoron), its take-up share 0
/// first. `arg` is the logon's: with [`OLDER_RUNS`] and [`OLDER_SHUTDOWN`] A runs through that run. Err: what threw.
fn run_setup(system: &dyn System, step: &str, thoron: &str, r: &mut Ps, arg: &str) -> std::result::Result<(), String> {
    let input = logon::inside_path(&["in"]);
    let out = logon::inside_path(&["out"]);
    let trace = |text: &str| logon::trace(system, &out, text);
    let app = logon::join(thoron, "Application");
    // the way back downloads A again, the daily task after it is offered B again
    let release = match step {
        WAY_BACK => "first",
        PASSED => SCHEDULED,
        _ => step,
    };
    let www = logon::join(&input, &format!(r"www\{release}"));
    let mut args = Vec::new();
    if step == WAY_BACK {
        args.extend(["--way-back".to_string(), format!("--program-folder={app}")]);
    }
    if [SCHEDULED, PASSED, AFTER].contains(&step) {
        // P3.29: a share of 0, so the daily task installs at once and does not wait its turn
        let update = logon::join(thoron, "Update");
        system
            .make_dirs(&update)
            .and_then(|()| {
                system.write_bytes(
                    &logon::join(&update, st::TAKE_UP_FILE),
                    st::take_up_record(0.0).as_bytes(),
                )
            })
            .map_err(|e| logon::system_message(&e))?;
        // as the task its installer registers starts it (chrome/installer/setup/thoron_update_task.h)
        args.extend([
            "--scheduled".to_string(),
            format!("--variant={VARIANT}"),
            format!("--program-folder={app}"),
        ]);
    }
    let temp = system.env("TEMP");
    let copy = logon::join(&temp, "thoron_setup_for_tests.exe");
    if let Err(e) = system.copy(&logon::join(&input, "thoron_setup_for_tests.exe"), &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let message = logon::join(&out, &format!("message-{step}.txt"));
    args.extend([format!("--from-folder={www}"), format!("--message-file={message}")]);
    if step == "first" {
        args.push("--fail-first-looks=2".into());
        // P3.27: A's release recorded at its install, for the way back (the copy is named as the daily task's is)
        if way_back_arg(arg) {
            args.push(format!("--program-folder={app}"));
        }
    }
    let mut swap = (step == SCHEDULED).then(|| Swap::new(system, &www, &temp, &copy, thoron));
    if let Some(swap) = &swap {
        args.push(format!("--pause-before-launch={}", swap.ready));
    }
    let p = system
        .start(&copy, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let mut asked: Vec<(u32, i64)> = Vec::new();
    let until = system.now_ms() + STEP_LIMIT;
    while !system.wait(p, Some(0)) && system.now_ms() < until {
        system.sleep(1000);
        if let Some(swap) = swap.as_mut() {
            swap.poll(system);
        }
        let mut installers: Vec<(u32, String)> = system
            .processes()
            .into_iter()
            .filter(|(_, path)| setup_download(path))
            .collect();
        installers.sort_by(logon::process_order);
        for (installer, _) in installers {
            let Some(dialog) = system.find_dialog(installer) else {
                continue;
            };
            match asked.iter().find(|(pid, _)| *pid == installer) {
                None => {
                    system.click(dialog, IDYES);
                    asked.push((installer, system.now_ms()));
                    trace(&format!("step {step} installer asked, Install pressed"));
                }
                Some((_, at)) if system.now_ms() - at > 5000 => system.click(dialog, IDOK),
                Some(_) => {}
            }
        }
    }
    let code = if system.wait(p, Some(0)) {
        system.exit_code(p).map(|code| code.to_string()).unwrap_or_default()
    } else {
        system.kill(p);
        "timeout".to_string()
    };
    if step == SCHEDULED && (arg == OLDER_RUNS || arg == OLDER_SHUTDOWN) {
        end_older(system, &app, r, arg);
    }
    // the way back ends by starting A itself (ROADMAP P3.27): its window shows that A runs, and it is closed as a
    // person closes it, so the profile compared later was not left by a hard stop
    let started = (step == WAY_BACK).then(|| (uc::wait_window(system, 90), uc::close_browser(system)));
    // a Thoron the installer started is closed again, so the next step updates a copy that is not running
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    system.sleep(8000);
    system.kill_named("thoron");
    let folders = version_folders(system, &app);
    let said = if system.exists(&message) {
        // Get-Content -Raw gives $null for a file it cannot read or one with nothing in it; .Trim() then throws
        match logon::read_text(system, &message) {
            Some(text) if !text.is_empty() => text.trim().to_string(),
            _ => return Err(NULL_CALL.into()),
        }
    } else {
        String::new()
    };
    let left = downloads_left(system);
    let mut found = Ps::ordered([
        ("exit", Ps::Str(code.clone())),
        ("said", Ps::Str(said)),
        ("folders", Ps::Str(folders.clone())),
        ("temp_left", Ps::Str(left.to_string())),
    ]);
    let mut locked = None;
    let mut locked_free = None;
    if let Some(swap) = swap {
        let ran_locked = swap.locked.is_some();
        let (swap_found, locked_found) = swap.found();
        found.set("swap", swap_found);
        locked = Some(locked_found);
        locked_free = Some(if ran_locked {
            run_hand_locked(system, &copy, thoron, LOCKED_FREE)
        } else {
            Ps::ordered([("tried", Ps::Bool(false))])
        });
    }
    if let Some((window, closed)) = started {
        found.set("started", Ps::Bool(window));
        found.set("closed", Ps::Bool(closed));
    }
    r.set(step, found);
    if let Some(locked) = locked {
        r.set(LOCKED, locked);
    }
    if let Some(locked_free) = locked_free {
        r.set(LOCKED_FREE, locked_free);
    }
    logon::save(system, &logon::join(&out, "results.json"), r, 5);
    trace(&format!(
        "step {step} exit {code}; folders {folders}; left in ThoronSetup {left}"
    ));
    Ok(())
}

/// After `first`, A started once as a person starts it and closed again, so B's snapshot has a profile to copy
/// (A's installer may have started it or not): whether it opened a window and made its profile, as [`PROFILE`].
/// Err: the browser did not start.
fn use_profile(system: &dyn System, thoron: &str, r: &mut Ps) -> std::result::Result<(), String> {
    uc::start(
        system,
        &logon::join(thoron, r"Application\thoron.exe"),
        &uc::quiet_flags(),
    )?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    let closed = uc::close_browser(system);
    r.set(
        PROFILE,
        Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            (
                "profile_made",
                Ps::Bool(system.exists(&logon::join(thoron, r"User Data\Local State"))),
            ),
            (
                "marker",
                Ps::Bool(system.exists(&logon::join(thoron, &format!(r"Update\{PENDING_SNAPSHOT}")))),
            ),
        ]),
    );
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
    Ok(())
}

/// `--older` (ROADMAP P3.40), after A's first start: [`OLDER_RUNS`] and [`OLDER_SHUTDOWN`] start A and leave it
/// running (see [`end_older`]); [`OLDER_STARTS`] writes the marker as Setup does before its installer runs, starts A and closes it, and reads what the marker
/// holds then, as [`OLDER`]. Err: what threw.
fn use_older(system: &dyn System, thoron: &str, r: &mut Ps, arg: &str) -> std::result::Result<(), String> {
    let exe = logon::join(thoron, r"Application\thoron.exe");
    if arg != OLDER_STARTS {
        uc::start(system, &exe, &uc::quiet_flags())?;
        uc::wait_window(system, 90);
        system.sleep(10_000);
        return Ok(());
    }
    let update = logon::join(thoron, "Update");
    let marker = logon::join(&update, PENDING_SNAPSHOT);
    let version = system.file_version(&exe).unwrap_or_default();
    system
        .make_dirs(&update)
        .and_then(|()| system.write_bytes(&marker, version.as_bytes()))
        .map_err(|e| logon::system_message(&e))?;
    uc::start(system, &exe, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    let closed = uc::close_browser(system);
    let left = logon::read_text(system, &marker).unwrap_or_default().trim().to_string();
    r.set(
        OLDER,
        Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            ("marker", Ps::Str(left)),
        ]),
    );
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
    Ok(())
}

/// `--older runs` and `shutdown`, once the daily task's run is over: whether A still runs and which versions its
/// program and [`WAITING`] are; A closed as a person closes it, or ended as Windows does at a shutdown; and the two
/// versions again, saved as [`OLDER`].
fn end_older(system: &dyn System, app: &str, r: &mut Ps, arg: &str) {
    let version = |name: &str| Ps::Str(system.file_version(&logon::join(app, name)).unwrap_or_default());
    let mut found = Ps::ordered([
        ("ran_through", Ps::Bool(!system.main_windows("thoron").is_empty())),
        ("program", version("thoron.exe")),
        ("waiting", version(WAITING)),
    ]);
    if arg == OLDER_RUNS {
        found.set("closed", Ps::Bool(uc::close_browser(system)));
    } else {
        system.kill_named("thoron");
        system.sleep(2000);
    }
    found.set("program_after", version("thoron.exe"));
    found.set("waiting_after", version(WAITING));
    r.set(OLDER, found);
}

/// After the daily task's run, the new version's first start (ROADMAP P3.39): the marker Setup left read, the
/// installed `thoron.exe` started as a person starts it, up to [`SNAPSHOT_LIMIT`] for update.log's snapshot line,
/// then closed; the snapshots with their record, whether the marker is still there, and update.log's snapshot
/// lines (counts only, the time taken off) saved as [`START`]. Err: the browser did not start.
fn first_start(system: &dyn System, thoron: &str, r: &mut Ps) -> std::result::Result<(), String> {
    let out = logon::inside_path(&["out"]);
    let update = logon::join(thoron, "Update");
    let marker = logon::join(&update, PENDING_SNAPSHOT);
    let left = logon::read_text(system, &marker).unwrap_or_default().trim().to_string();
    let log = logon::join(&update, "update.log");
    let snapshot_lines = || -> Vec<String> {
        logon::lines_of(&logon::read_text(system, &log).unwrap_or_default())
            .iter()
            .filter_map(|line| line.split_once(' ').map(|(_, rest)| rest.to_string()))
            .filter(|rest| rest.starts_with("snapshot_"))
            .collect()
    };
    uc::start(
        system,
        &logon::join(thoron, r"Application\thoron.exe"),
        &uc::quiet_flags(),
    )?;
    let end = system.now_ms() + SNAPSHOT_LIMIT;
    while snapshot_lines().is_empty() && system.now_ms() < end {
        system.sleep(1000);
    }
    let window = uc::wait_window(system, 30);
    let closed = uc::close_browser(system);
    let snapshots = logon::join(thoron, "Snapshots");
    let taken: Vec<String> = system
        .list(&snapshots)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.folder && system.exists(&logon::join(&snapshots, &format!(r"{}\snapshot.json", item.name))))
        .map(|item| item.name)
        .collect();
    let lines = snapshot_lines().join("; ");
    r.set(
        START,
        Ps::ordered([
            ("marker", Ps::Str(left.clone())),
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            ("snapshots", Ps::Str(taken.join(","))),
            ("marker_left", Ps::Bool(system.exists(&marker))),
            ("snapshot_log", Ps::Str(lines.clone())),
        ]),
    );
    logon::save(system, &logon::join(&out, "results.json"), r, 5);
    logon::trace(
        system,
        &out,
        &format!(
            "first start: marker '{left}'; snapshots '{}'; log '{lines}'",
            taken.join(",")
        ),
    );
    Ok(())
}

/// `--way-back`, after A's first start: a marker put into its profile and the profile's snapshot taken
/// (thoron-profile-check), so the profile A opens after the way back can be compared with it. With an answer
/// across a major version, `BEFORE` is put into `Bookmarks` first, as the profile before the update had it. Err:
/// what threw.
fn mark_profile(
    system: &dyn System,
    thoron: &str,
    r: &mut Ps,
    answer: Option<&str>,
) -> std::result::Result<(), String> {
    system
        .write_bytes(&logon::join(thoron, MARKER), b"kept?")
        .map_err(|e| logon::system_message(&e))?;
    if answer.is_some() {
        pq::put_bookmarks(system, &logon::join(thoron, "User Data"), pq::BEFORE)?;
    }
    let snapshot = bu::snapshot(system, &logon::join(thoron, "User Data"), "before")?;
    r.set("snapshot_before", snapshot);
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
    Ok(())
}

/// The update folder's records for the way back, trimmed ("" for one that is not there).
fn records(system: &dyn System, thoron: &str) -> Ps {
    Ps::ordered(RECORDS.map(|name| {
        let text = logon::read_text(system, &logon::join(thoron, &format!(r"Update\{name}")));
        (name, Ps::Str(text.map(|t| t.trim().to_string()).unwrap_or_default()))
    }))
}

/// `--way-back`, after the steps (ROADMAP P3.27): the records read; Setup's way back run as [`WAY_BACK`], by B
/// itself with [`CRASHED_STARTS`] ([`crash`]); what it
/// left (the version that runs, `passed-over`, `DowngradeVersion`, the records) as [`WENT_BACK`]; the daily task
/// with B on offer again as [`PASSED`]; then A started as a person starts it and its profile compared with the
/// one before B, as [`BACK_START`]. Err: what threw.
fn go_back(system: &dyn System, thoron: &str, r: &mut Ps, arg: &str) -> std::result::Result<(), String> {
    let hold = arg == WAY_BACK_HELD;
    let crashed = crashed_starts(arg);
    let answer = answer_of(arg);
    let out = logon::inside_path(&["out"]);
    let results = logon::join(&out, "results.json");
    let exe = logon::join(thoron, r"Application\thoron.exe");
    r.set("records_before", records(system, thoron));
    // --hold-newer: a file of our own in B's version folder, held open through the way back
    let newer = system.file_version(&exe).unwrap_or_default();
    let held_file = logon::join(thoron, &format!(r"Application\{newer}\{HELD_FILE}"));
    let holding = hold
        && !newer.is_empty()
        && system
            .write_bytes(&held_file, b"held")
            .and_then(|()| system.hold(&held_file))
            .is_ok();
    // DowngradeVersion as an older release's installer writes it (the version gone back from): gone after the way back
    let key = DOWNGRADE_KEY.replacen(':', "", 1);
    let planted = system.run_quiet(
        "reg.exe",
        &["add", &key, "/v", DOWNGRADE_VALUE, "/t", "REG_SZ", "/d", &newer, "/f"],
    );
    let went = if crashed {
        crash(system, thoron, &newer, r, answer)
    } else {
        run_setup(system, WAY_BACK, thoron, r, WAY_BACK)
    };
    system.let_go();
    went?;
    let values = system.value_names(DOWNGRADE_KEY);
    let names = values.as_ref().map(Vec::clone).unwrap_or_default();
    r.set(
        WENT_BACK,
        Ps::ordered([
            ("route", Ps::from(if crashed { CRASHED_ROUTE } else { ROUTE })),
            ("running", system.file_version(&exe).map_or(Ps::Null, Ps::Str)),
            ("downgrade_planted", planted.map_or(Ps::Null, Ps::Int)),
            (
                "key_read",
                Ps::Str(values.as_ref().map_or_else(logon::system_message, |_| "read".into())),
            ),
            (
                "downgrade_version",
                Ps::Bool(names.iter().any(|name| name.eq_ignore_ascii_case(DOWNGRADE_VALUE))),
            ),
            ("key_values", Ps::List(names.into_iter().map(Ps::Str).collect())),
            ("records", records(system, thoron)),
        ]),
    );
    if hold {
        r.set(
            "held",
            Ps::ordered([
                ("version", Ps::Str(newer.clone())),
                ("holding", Ps::Bool(holding)),
                (
                    "folder_left",
                    Ps::Bool(system.exists(&logon::join(thoron, &format!(r"Application\{newer}")))),
                ),
            ]),
        );
    }
    logon::save(system, &results, r, 5);
    run_setup(system, PASSED, thoron, r, WAY_BACK)?;
    uc::start(system, &exe, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    // the copy of Setup that B ran goes in the background of a start (RemoveWayBackCopies)
    let end = system.now_ms() + CRASH_LIMIT;
    while downloads_left(system) > 0 && system.now_ms() < end {
        system.sleep(1000);
    }
    let temp_left = downloads_left(system);
    let closed = uc::close_browser(system);
    let marker_kept = system.exists(&logon::join(thoron, MARKER));
    let data = logon::join(thoron, "User Data");
    let bookmarks = answer.map(|_| pq::read_field(system, &logon::join(&data, r"Default\Bookmarks")));
    let local_state = answer.map(|_| pq::read_field(system, &logon::join(&data, "Local State")));
    let snapshot = bu::snapshot(system, &logon::join(thoron, "User Data"), "after")?;
    let args = [
        "compare".to_string(),
        format!("\"{}\"", logon::join(&out, "profile-before.json")),
        format!("\"{}\"", logon::join(&out, "profile-after.json")),
    ];
    let (p, _) = bu::profile_check(system, &args, "profile-compare")?;
    let compare = logon::read_text(system, &logon::join(&out, "profile-compare.txt")).unwrap_or_default();
    let mut back = Ps::ordered([
        ("running", system.file_version(&exe).map_or(Ps::Null, Ps::Str)),
        ("window", Ps::Bool(window)),
        ("temp_left", Ps::Str(temp_left.to_string())),
        ("closed", Ps::Bool(closed)),
        ("marker_kept", Ps::Bool(marker_kept)),
        ("snapshot_after", snapshot),
        ("compare_exit", bu::exit_of(system, p)),
        ("compare", Ps::Str(compare.trim().to_string())),
    ]);
    if let (Some(bookmarks), Some(local_state)) = (bookmarks, local_state) {
        back.set("bookmarks", bookmarks);
        back.set("local_state", local_state);
    }
    r.set(BACK_START, back);
    logon::save(system, &results, r, 5);
    logon::trace(system, &out, &format!("way back: marker kept {marker_kept}"));
    if system.exists(&logon::inside_path(&["in", "www", AFTER])) {
        run_setup(system, AFTER, thoron, r, WAY_BACK)?;
        uc::start(system, &exe, &uc::quiet_flags())?;
        let window = uc::wait_window(system, 90);
        let running = system.file_version(&exe).map_or(Ps::Null, Ps::Str);
        r.set(
            AFTER_START,
            Ps::ordered([
                ("running", running),
                ("window", Ps::Bool(window)),
                ("closed", Ps::Bool(uc::close_browser(system))),
            ]),
        );
        logon::save(system, &results, r, 5);
    }
    Ok(())
}

/// `--crashed-starts` (ROADMAP P3.30): B (`newer`) started [`CRASHES`] times with [`TEST_CRASH`], each start waited
/// for until its report is there and no process is left (the crash handler is a thoron.exe too), then once as a
/// person starts it, which hands off to the stand-in put in the place of its Setup ([`stand_in`]); what came of it
/// as [`CRASHED`] and, as Setup's own run would leave it, as [`WAY_BACK`]. With an answer across a major version
/// (ROADMAP P3.52), after the first crash the newer version's marks are written, and the fourth start's question is
/// answered with the matching button. Err: what threw.
fn crash(
    system: &dyn System,
    thoron: &str,
    newer: &str,
    r: &mut Ps,
    answer: Option<&str>,
) -> std::result::Result<(), String> {
    let out = logon::inside_path(&["out"]);
    let app = logon::join(thoron, "Application");
    let exe = logon::join(&app, "thoron.exe");
    let setup = logon::join(&app, &format!(r"{newer}\{STAND_IN}"));
    let update = logon::join(thoron, "Update");
    let marker = answer.map(|_| {
        logon::read_text(system, &logon::join(&update, PENDING_SNAPSHOT))
            .unwrap_or_default()
            .trim()
            .to_string()
    });
    let shipped = system.exists(&setup);
    system
        .copy(&logon::inside_program(), &setup)
        .map_err(|e| logon::system_message(&e))?;
    let reports = logon::join(thoron, r"User Data\Crashpad\reports");
    let written = || {
        let items = system.list(&reports).unwrap_or_default();
        items.iter().filter(|i| i.name.to_lowercase().ends_with(".dmp")).count()
    };
    let mut starts = Vec::new();
    for n in 0..CRASHES {
        let before = written();
        let mut flags = uc::quiet_flags();
        flags.insert(0, TEST_CRASH.into());
        uc::start(system, &exe, &flags)?;
        let end = system.now_ms() + CRASH_LIMIT;
        while (written() == before || system.running("thoron")) && system.now_ms() < end {
            system.sleep(1000);
        }
        starts.push(Ps::ordered([
            ("report", Ps::Bool(written() > before)),
            ("ended", Ps::Bool(!system.running("thoron"))),
        ]));
        system.kill_named("thoron");
        system.sleep(2000);
        if n == 0 && answer.is_some() {
            pq::mark_after_update(system, &logon::join(thoron, "User Data"))?;
        }
    }
    let (handed, ended) = (logon::join(&out, HANDED), logon::join(&out, HANDED_EXIT));
    uc::start(system, &exe, &uc::quiet_flags())?;
    let dialog = answer.and_then(|_| pq::wait_question(system, "installed"));
    if let Some(dialog) = dialog {
        let button = match answer {
            Some(ANSWER_PUT_BACK) => pq::BUTTON_PUT_BACK,
            _ => pq::BUTTON_KEEP,
        };
        // Until the question is gone it would count as a window of B that went on.
        pq::answer(system, dialog, button);
    }
    let end = system.now_ms() + STEP_LIMIT;
    // a window with nothing handed off: B went on instead
    while !system.exists(&ended)
        && (system.exists(&handed) || system.main_windows("thoron").is_empty())
        && system.now_ms() < end
    {
        system.sleep(1000);
    }
    let read = |path: &str| logon::read_text(system, path).unwrap_or_default().trim().to_string();
    let window = uc::wait_window(system, 90);
    let closed = uc::close_browser(system);
    system.sleep(8000);
    let log = logon::read_text(system, &logon::join(&update, "update.log")).unwrap_or_default();
    let lines: Vec<Ps> = logon::lines_of(&log)
        .iter()
        .filter_map(|line| line.split_once(' '))
        .filter(|(_, rest)| rest.starts_with("start_"))
        .map(|(_, rest)| Ps::from(rest))
        .collect();
    let mut found = Ps::ordered([
        ("shipped_setup", Ps::Bool(shipped)),
        ("starts", Ps::List(starts)),
        ("handed", Ps::Str(read(&handed))),
        ("log", Ps::List(lines)),
        ("question", Ps::Bool(dialog.is_some())),
    ]);
    if let Some(marker) = marker {
        found.set("marker", Ps::Str(marker));
    }
    r.set(CRASHED, found);
    r.set(
        WAY_BACK,
        Ps::ordered([
            ("exit", Ps::Str(read(&ended))),
            (
                "said",
                Ps::Str(read(&logon::join(&out, &format!("message-{WAY_BACK}.txt")))),
            ),
            ("folders", Ps::Str(version_folders(system, &app))),
            ("temp_left", Ps::Str(downloads_left(system).to_string())),
            ("started", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
        ]),
    );
    logon::save(system, &logon::join(&out, "results.json"), r, 5);
    Ok(())
}

/// The program inside when it runs as [`STAND_IN`]: `own`, the path it runs from, and the switches the browser gave
/// its Setup written to [`HANDED`], the build for tests run with them on A's release (the shipped Setup reaches only
/// the real github.com, which the Sandbox does not), and its exit status written to [`HANDED_EXIT`].
pub fn stand_in(system: &dyn System, own: &str, args: &[String], out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let folder = logon::inside_path(&["out"]);
    let write = |name: &str, text: &str| {
        if let Err(e) = system.write_bytes(&logon::join(&folder, name), text.as_bytes()) {
            logon::trace(system, &folder, &format!("{name}: {}", logon::system_message(&e)));
        }
    };
    write(HANDED, &format!("{own}\n{}", args.join("\n")));
    let mut args = args.to_vec();
    args.extend([
        format!("--from-folder={}", logon::inside_path(&["in", "www", "first"])),
        format!(
            "--message-file={}",
            logon::join(&folder, &format!("message-{WAY_BACK}.txt"))
        ),
    ]);
    let setup = logon::inside_path(&["in", "thoron_setup_for_tests.exe"]);
    let ended = match system.start(&setup, &args, &Start::default()) {
        Ok(p) => {
            system.wait(p, Some(STEP_LIMIT as u64));
            system
                .exit_code(p)
                .map_or_else(|| "timeout".into(), |code| code.to_string())
        }
        Err(e) => logon::start_failed(&e),
    };
    write(HANDED_EXIT, &ended);
    u8::from(ended != "0")
}

/// `$_.Name -match '^\d+\.\d+\.\d+\.\d+$'`: a version's folder.
fn version_folder() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| Regex::new(r"^\d+\.\d+\.\d+\.\d+$").expect("a valid pattern"))
}

fn installer_version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\d+\.\d+\.\d+\.\d+").expect("a valid pattern"))
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The build version a Thoron installer holds (its name says it: thoron_<version>_AVX2_mini_installer.exe).
pub fn installer_version(installer: &Path) -> Result<String> {
    let name = name_of(installer);
    match installer_version_re().find(&name) {
        Some(m) => Ok(m.as_str().to_string()),
        None => Err(Error::Value(format!("{name} does not name its version"))),
    }
}

/// `path.mkdir(parents=True)`: FileExistsError (an OSError) when it is there already.
fn mkdir(path: &Path) -> Result<()> {
    if path.exists() {
        let why = if cfg!(windows) {
            "[WinError 183] Cannot create a file when that file already exists"
        } else {
            "[Errno 17] File exists"
        };
        return Err(Error::Os(format!(
            "{why}: {}",
            thoron_common::python::repr(&path.display().to_string())
        )));
    }
    Ok(fs::create_dir_all(path)?)
}

/// The oldest updater the releases of the run accept: the one Thoron 0.1.13's signed manifest names, or `first` where
/// that is of an older major version (a manifest names none newer than its release). `first` itself would be wrong
/// for a Setup built from the development tree, whose build numbers stay below the released ones.
pub fn oldest_updater(first: &str) -> &str {
    const RELEASED: &str = "159.0.8154.3401";
    if major(first) > major(RELEASED) {
        RELEASED
    } else {
        first
    }
}

/// A step's release, as `step_folder` takes it.
pub struct Release<'a> {
    pub step: &'a str,
    pub version: &'a str,
    pub thoron: &'a str,
    pub installer: &'a [u8],
    pub name: &'a str,
    pub min_updater: &'a str,
    /// What the signed manifest names when the file given differs from it.
    pub named: Option<&'a [u8]>,
    /// The manifest is changed after it was signed.
    pub forge: bool,
}

/// A step's release: the installer and the manifest that names it (or names `named` when the file given differs
/// from it), signed; `forge` changes the manifest after it was signed.
pub fn step_folder(www: &Path, release: &Release, key: &[u8; 32]) -> Result<()> {
    let folder = www.join(release.step);
    mkdir(&folder)?;
    fs::write(folder.join(release.name), release.installer)?;
    let listed = folder.join(format!(".named-{}", release.name));
    fs::write(&listed, release.named.unwrap_or(release.installer))?;
    let url = format!(
        "https://github.com/{}/releases/download/v{}/{}",
        st::GH_REPO,
        release.thoron,
        release.name
    );
    let entry = mf::file_entry(&listed, &url)?;
    fs::remove_file(&listed)?;
    let packages = Manifest::map([(
        VARIANT,
        Manifest::map([("installed", Manifest::map([("full", entry)]))]),
    )]);
    let (mut raw, sig) = st::signed_packages(
        release.version,
        packages,
        Some(release.min_updater),
        key,
        release.thoron,
    )?;
    if release.forge {
        raw = forged(&raw);
    }
    fs::write(folder.join(mf::MANIFEST_NAME), &raw)?;
    fs::write(folder.join(mf::SIGNATURE_NAME), &sig)?;
    Ok(())
}

/// `--after`: the release after B in the Sandbox's input, beside those of [`prepare`].
fn prepare_after(work: &Path, installer: &Path, versions: &Versions, key: &[u8; 32]) -> Result<String> {
    let version = installer_version(installer)?;
    let release = Release {
        step: AFTER,
        version: &version,
        thoron: "0.1.3",
        installer: &fs::read(installer)?,
        name: &name_of(installer),
        min_updater: oldest_updater(&versions.first),
        named: None,
        forge: false,
    };
    step_folder(&work.join("in").join("www"), &release, key)?;
    Ok(version)
}

/// The manifest changed after it was signed: its first `"stable"` made `"stablE"`, or a space added.
fn forged(raw: &[u8]) -> Vec<u8> {
    let needle = b"\"stable\"";
    match raw.windows(needle.len()).position(|w| w == needle) {
        Some(at) => {
            let mut out = raw.to_vec();
            out[at..at + needle.len()].copy_from_slice(b"\"stablE\"");
            out
        }
        None => {
            let mut out = raw.to_vec();
            out.push(b' ');
            out
        }
    }
}

/// `Path.suffix`: the last dot and what follows it, none for a name that starts with its only dot.
fn suffix(name: &str) -> &str {
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[i..],
        _ => "",
    }
}

/// Why --work may not be deleted; None when it is not there or holds only what this check writes there.
pub fn work_refusal(work: &Path) -> Option<String> {
    if !work.exists() {
        return None;
    }
    if !work.is_dir() {
        return Some(format!("--work {} is not a folder", work.display()));
    }
    let mut others: Vec<String> = fs::read_dir(work)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let path = e.path();
                    !((OWN.contains(&name.as_str()) && path.is_dir())
                        || (suffix(&name).to_lowercase() == ".wsb" && path.is_file()))
                })
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    others.sort();
    if others.is_empty() {
        return None;
    }
    let shown: Vec<&str> = others.iter().take(5).map(String::as_str).collect();
    Some(format!(
        "--work {} holds more than this check writes there ({}); give it an empty or a new folder",
        work.display(),
        shown.join(", ")
    ))
}

/// The versions of a run: release A, release B and the one after B.
#[derive(Debug, Clone, PartialEq)]
pub struct Versions {
    pub first: String,
    pub next: String,
    pub newer: String,
}

/// The Sandbox's input in `work`, the program inside (from `tools`) under in\tools. ValueError, before anything
/// is deleted, when --next is not newer than --first, `work` holds more than this check writes there, or `tools`
/// has not the program inside.
pub fn prepare(work: &Path, setup: &Path, first: &Path, nxt: &Path, tools: &Path, key: &[u8; 32]) -> Result<Versions> {
    shared::check_tools(tools, &PROGRAMS).map_err(|e| Error::Value(e.0))?;
    let a = installer_version(first)?;
    let b = installer_version(nxt)?;
    if sb::version(&b) <= sb::version(&a) {
        return Err(Error::Value(format!("--next ({b}) is not newer than --first ({a})")));
    }
    if let Some(refused) = work_refusal(work) {
        return Err(Error::Value(refused));
    }
    if work.exists() {
        files::rmtree(work);
    }
    for name in OWN {
        mkdir(&work.join(name))?;
    }
    let newer = st::bump(&b, 1)?;
    let www = work.join("in").join("www");
    let first_bytes = fs::read(first)?;
    let next_bytes = fs::read(nxt)?;
    let first_name = name_of(first);
    let next_name = name_of(nxt);
    let release = |step, version, thoron, installer, name| Release {
        step,
        version,
        thoron,
        installer,
        name,
        min_updater: oldest_updater(&a),
        named: None,
        forge: false,
    };
    step_folder(&www, &release("first", &a, "0.1.1", &first_bytes, &first_name), key)?;
    step_folder(&www, &release("next", &b, "0.1.2", &next_bytes, &next_name), key)?;
    // P3.46: the signed release of "next" without its installer, so a hand run that misses the update lock fails
    // to download at once instead of launching a second installer.
    let locked_www = www.join(LOCKED);
    mkdir(&locked_www)?;
    for file in [mf::MANIFEST_NAME, mf::SIGNATURE_NAME] {
        files::copy2(&www.join(SCHEDULED).join(file), &locked_www.join(file))?;
    }
    let mut changed = next_bytes.clone();
    if changed.is_empty() {
        return Err(Error::Index("bytearray index out of range".into()));
    }
    let middle = changed.len() / 2;
    changed[middle] ^= 0xFF;
    let later = format!("thoron_{newer}_AVX2_mini_installer.exe");
    step_folder(
        &www,
        &Release {
            named: Some(&next_bytes),
            ..release("changed", &newer, "0.1.3", &changed, &later)
        },
        key,
    )?;
    step_folder(
        &www,
        &Release {
            forge: true,
            ..release("forged", &newer, "0.1.3", &next_bytes, &later)
        },
        key,
    )?;
    files::copy2(setup, &work.join("in").join("thoron_setup_for_tests.exe"))?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in").join("tools")).map_err(|e| Error::Os(e.0))?;
    Ok(Versions {
        first: a.clone(),
        next: b,
        newer,
    })
}

/// `(r.get(step) or {}).get(key)`: a field of a step's findings.
fn step_field<'a>(r: &'a Results, step: &str, key: &str) -> Option<&'a Value> {
    r.get(step)
        .filter(|v| py::truthy(v))
        .and_then(Value::as_object)
        .and_then(|o| o.get(key))
}

/// The version folders after a step, sorted.
fn folders(r: &Results, step: &str) -> Vec<String> {
    let text = step_field(r, step, "folders").map(py::str).unwrap_or_default();
    let mut out: Vec<String> = text.split(',').filter(|f| !f.is_empty()).map(String::from).collect();
    out.sort();
    out
}

fn list(items: &[String]) -> String {
    thoron_common::python::list(items)
}

/// What the run found wrong.
pub fn problems(r: &Results, versions: &Versions) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(r.get("error"))));
    }
    for (step, code, words) in WANT {
        let exit = step_field(r, step, "exit");
        let said = step_field(r, step, "said");
        if py::str_of(exit) != code.to_string() {
            let message = said
                .filter(|s| py::truthy(s))
                .map(py::str)
                .unwrap_or_else(|| "no message".into());
            out.push(format!(
                "{step}: Setup ended with {}, not {code} ({message})",
                py::repr_of(exit)
            ));
        } else if !said.map(py::str).unwrap_or_default().contains(words) {
            out.push(format!(
                "{step}: Setup's message does not say {}: {}",
                thoron_common::python::repr(words),
                py::repr_of(said)
            ));
        }
        let left = step_field(r, step, "temp_left");
        if py::str_of(left) != "0" {
            out.push(format!(
                "{step}: Setup left download folders (ThoronSetup*) after it ({} left)",
                py::repr_of(left)
            ));
        }
    }
    if !folders(r, "first").contains(&versions.first) {
        out.push(format!(
            "first: {} is not installed ({})",
            versions.first,
            list(&folders(r, "first"))
        ));
    }
    if !folders(r, "next").contains(&versions.next) {
        out.push(format!(
            "next: {} is not installed ({})",
            versions.next,
            list(&folders(r, "next"))
        ));
    }
    // --older runs and shutdown: A's folder is in use while B is installed, and goes at some time after B has taken
    // its place (setup_main.cc, RepeatDeleteOldVersions)
    let mut without_a = folders(r, "next");
    without_a.retain(|folder| !uc::yes(r, OLDER, "ran_through") || *folder != versions.first);
    for step in ["changed", "forged"] {
        if folders(r, step) != folders(r, "next") && folders(r, step) != without_a {
            out.push(format!(
                "{step}: the version folders are {}, not {} as after next",
                list(&folders(r, step)),
                list(&folders(r, "next"))
            ));
        }
    }
    out.extend(snapshot_problems(r, versions));
    out.extend(swap_problems(r));
    out.extend(locked_problems(r, versions));
    out
}

/// P3.46: a run of ThoronSetup by hand while another update (`next`) holds the update lock stops before any
/// download with exit 15, tells the person another update is running and writes `busy` into `update.log`; once
/// `next` returns, the same hand run against `www\locked` (no installer) gets past the lock and ends with exit 4
/// (`download_failed`) and no `busy` line, proving the lock let go.
pub fn locked_problems(r: &Results, versions: &Versions) -> Vec<String> {
    let mut out = Vec::new();
    let version_field = format!("version={}", versions.next);
    let setup_ended_line = |line: &str, exit_field: &str, reason_field: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        words.first().copied() == Some("setup_ended")
            && words.contains(&"scheduled=no")
            && words.contains(&exit_field)
            && words.contains(&reason_field)
            && words.contains(&version_field.as_str())
            && !words.iter().any(|w| w.starts_with("installer="))
    };
    let exit = step_field(r, LOCKED, "exit");
    if exit.is_none() {
        out.push(format!(
            "{LOCKED}: hand run while the update lock was held was not tried (next's download was never seen at \
             its full size before the launch)"
        ));
        return out;
    }
    let said = step_field(r, LOCKED, "said");
    if py::str_of(exit) != LOCKED_EXIT.to_string() {
        let message = said
            .filter(|s| py::truthy(s))
            .map(py::str)
            .unwrap_or_else(|| "no message".into());
        out.push(format!(
            "{LOCKED}: Setup ended with {}, not {LOCKED_EXIT} ({message})",
            py::repr_of(exit)
        ));
    } else if !said.map(py::str).unwrap_or_default().contains(LOCKED_WORDS) {
        out.push(format!(
            "{LOCKED}: Setup's message does not say {}: {}",
            thoron_common::python::repr(LOCKED_WORDS),
            py::repr_of(said)
        ));
    }
    let added = step_field(r, LOCKED, "temp_added");
    if py::str_of(added) != "0" {
        out.push(format!(
            "{LOCKED}: Setup left download folders (ThoronSetup*) after it ({} added)",
            py::repr_of(added)
        ));
    }
    let log = uc::text(r, LOCKED, "log");
    if !log
        .split("; ")
        .any(|line| setup_ended_line(line, "exit=15", "reason=busy"))
    {
        out.push(format!(
            "{LOCKED}: update.log has no busy hand run (setup_ended scheduled=no exit=15 reason=busy {version_field}): {}",
            thoron_common::python::repr(&log)
        ));
    }

    // After `next` returns, the lock must be free again: the same hand run against www\locked (no installer) must
    // get past the lock and end with exit 4 (download_failed) and no busy line.
    let free_exit = step_field(r, LOCKED_FREE, "exit");
    if free_exit.is_none() {
        out.push(format!("{LOCKED_FREE}: hand run after next finished was not tried"));
        return out;
    }
    let free_said = step_field(r, LOCKED_FREE, "said");
    if py::str_of(free_exit) != LOCKED_FREE_EXIT.to_string() {
        let message = free_said
            .filter(|s| py::truthy(s))
            .map(py::str)
            .unwrap_or_else(|| "no message".into());
        out.push(format!(
            "{LOCKED_FREE}: Setup ended with {}, not {LOCKED_FREE_EXIT} ({message})",
            py::repr_of(free_exit)
        ));
    }
    let free_added = step_field(r, LOCKED_FREE, "temp_added");
    if py::str_of(free_added) != "0" {
        out.push(format!(
            "{LOCKED_FREE}: Setup left download folders (ThoronSetup*) after it ({} added)",
            py::repr_of(free_added)
        ));
    }
    let free_log = uc::text(r, LOCKED_FREE, "log");
    let has_busy = free_log
        .split("; ")
        .any(|line| line.split_whitespace().any(|w| w == "reason=busy"));
    if has_busy
        || !free_log
            .split("; ")
            .any(|line| setup_ended_line(line, "exit=4", "reason=download_failed"))
    {
        out.push(format!(
            "{LOCKED_FREE}: update.log has no download_failed hand run without busy (setup_ended scheduled=no exit=4 \
             reason=download_failed {version_field}): {}",
            thoron_common::python::repr(&free_log)
        ));
    }
    out
}

/// P3.35: every swap of the checked installer, tried before its launch, was refused.
pub fn swap_problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    let swap = |key: &str| {
        step_field(r, SCHEDULED, "swap")
            .and_then(Value::as_object)
            .and_then(|o| o.get(key))
            .cloned()
    };
    if swap("write").is_none() {
        out.push(format!(
            "{SCHEDULED}: no swap was tried (the download was never seen at its full size before the launch)"
        ));
        return out;
    }
    if swap("launched_before") != Some(Value::Bool(false)) {
        out.push(format!(
            "{SCHEDULED}: the installer was already running when the swaps were tried"
        ));
    }
    for name in SWAPS {
        let outcome = swap(name).map(|v| py::str(&v)).unwrap_or_default();
        if !outcome.starts_with("refused") {
            out.push(format!(
                "{SCHEDULED}: the {name} swap of the checked installer was not refused ({})",
                thoron_common::python::repr(&outcome)
            ));
        }
    }
    // never a launch of anything but the file Setup checked
    let ran = swap("ran").unwrap_or(Value::Null);
    if ran.get("from_download").is_none() {
        out.push(format!(
            "{SCHEDULED}: the installer that ran after the swaps was never seen"
        ));
    } else if !py::truthy(&ran["from_download"]) || !py::truthy(&ran["checked_file"]) {
        out.push(format!(
            "{SCHEDULED}: the installer that ran is not the file Setup checked (from the download {}, same SHA-256 {})",
            py::str(&ran["from_download"]),
            py::str(&ran["checked_file"])
        ));
    }
    out
}

/// `--way-back` (ROADMAP P3.27): A ran again, passed over B, the daily task did not take B again, no
/// DowngradeVersion, nothing left in %TEMP%, and A opened the profile it held before B. With an answer across a
/// major version, the two files kept or put back are judged instead of the profile of a kept copy.
pub fn way_back_problems(r: &Results, versions: &Versions, answer: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let field = |step: &str, key: &str| uc::text(r, step, key);
    let previous = field("records_before", "previous-release");
    if !previous.starts_with(&format!("{} ", versions.first)) {
        out.push(format!(
            "{SCHEDULED}: B's install recorded no previous release {} ({})",
            versions.first,
            thoron_common::python::repr(&previous)
        ));
    }
    if !py::eq_of(r.get("snapshot_before"), &json!(0)) {
        out.push(format!(
            "profile: its snapshot before B failed ({})",
            py::str_of(r.get("snapshot_before"))
        ));
    }
    for (step, code, words) in WAY_BACK_WANT {
        let exit = field(step, "exit");
        let said = field(step, "said");
        if exit != code.to_string() || !said.contains(words) {
            out.push(format!(
                "{step}: Setup ended with {}, not {code} with {} ({})",
                thoron_common::python::repr(&exit),
                thoron_common::python::repr(words),
                thoron_common::python::repr(&said)
            ));
        }
        // the copy of Setup that B ran stays while it runs; a later start of A removes it (RemoveWayBackCopies)
        let left = field(step, "temp_left");
        if left != "0" && !(left == "1" && r.contains_key(CRASHED)) {
            out.push(format!(
                "{step}: Setup left folders in %TEMP% (ThoronSetup*, ThoronWayBack*: {left})"
            ));
        }
    }
    if !uc::yes(r, WAY_BACK, "started") || !uc::yes(r, WAY_BACK, "closed") {
        out.push(format!(
            "{WAY_BACK}: the Thoron Setup starts at its end opened no window, or did not close"
        ));
    }
    if !folders(r, WAY_BACK).contains(&versions.first) {
        out.push(format!(
            "{WAY_BACK}: {} is not installed ({})",
            versions.first,
            list(&folders(r, WAY_BACK))
        ));
    }
    if folders(r, PASSED) != folders(r, WAY_BACK) {
        out.push(format!(
            "{PASSED}: the daily task changed the version folders ({}, after the way back {})",
            list(&folders(r, PASSED)),
            list(&folders(r, WAY_BACK))
        ));
    }
    if field(WENT_BACK, "running") != versions.first || field(BACK_START, "running") != versions.first {
        out.push(format!(
            "{WENT_BACK}: thoron.exe is {}, not {}",
            thoron_common::python::repr(&field(BACK_START, "running")),
            versions.first
        ));
    }
    let passed = uc::field(r, WENT_BACK, "records")
        .and_then(Value::as_object)
        .and_then(|o| o.get("passed-over"))
        .map(py::str)
        .unwrap_or_default();
    if passed != versions.next {
        out.push(format!(
            "{WENT_BACK}: passed-over is {}, not {}",
            thoron_common::python::repr(&passed),
            versions.next
        ));
    }
    if let Some(held) = r.get("held") {
        let version = py::str(&held["version"]);
        if version != versions.next || !py::truthy(&held["holding"]) || !py::truthy(&held["folder_left"]) {
            out.push(format!(
                "held: B's folder was not held and left through the way back (version {}, held {}, left {})",
                thoron_common::python::repr(&version),
                py::str_of(held.get("holding")),
                py::str_of(held.get("folder_left"))
            ));
        }
    }
    // the value was there before the way back, and its key was read after it
    let planted = field(WENT_BACK, "downgrade_planted");
    if planted != "0" {
        out.push(format!(
            "{WENT_BACK}: {DOWNGRADE_VALUE} could not be put there before the way back (reg.exe {planted})"
        ));
    }
    let read = field(WENT_BACK, "key_read");
    let values: Vec<String> = uc::field(r, WENT_BACK, "key_values")
        .and_then(Value::as_array)
        .map(|names| names.iter().map(py::str).collect())
        .unwrap_or_default();
    if read != "read" {
        out.push(format!("{WENT_BACK}: {DOWNGRADE_KEY} could not be read ({read})"));
    } else if !values.iter().any(|name| name.eq_ignore_ascii_case(INSTALLER_VALUE)) {
        out.push(format!(
            "{WENT_BACK}: {DOWNGRADE_KEY} holds no {INSTALLER_VALUE}, the version its installer writes ({})",
            list(&values)
        ));
    }
    if uc::yes(r, WENT_BACK, "downgrade_version") {
        out.push(format!("{WENT_BACK}: {DOWNGRADE_VALUE} is still in the registry"));
    }
    if !uc::yes(r, BACK_START, "window") || !uc::yes(r, BACK_START, "marker_kept") {
        out.push(format!(
            "{BACK_START}: A opened no window or lost the file put into its profile before B"
        ));
    }
    if field(BACK_START, "temp_left") != "0" {
        out.push(format!(
            "{BACK_START}: Setup's folders are still in %TEMP% after A's start (ThoronSetup*, ThoronWayBack*: {})",
            field(BACK_START, "temp_left")
        ));
    }
    if answer != Some(ANSWER_KEEP)
        && (field(BACK_START, "snapshot_after") != "0" || field(BACK_START, "compare_exit") != "0")
    {
        out.push(format!(
            "{BACK_START}: the profile differs from the one before B ({})",
            thoron_common::python::repr(&field(BACK_START, "compare"))
        ));
    }
    if let Some(answer) = answer {
        let put_back = answer == ANSWER_PUT_BACK;
        let (want, other) = if put_back {
            ("https://example.com/before", "https://example.com/after")
        } else {
            ("https://example.com/after", "https://example.com/before")
        };
        let text = |key: &str| uc::field(r, BACK_START, key).and_then(Value::as_str);
        match text("bookmarks") {
            None => out.push(format!("{BACK_START}: Bookmarks could not be read")),
            Some(kept) if !kept.contains(want) || kept.contains(other) => {
                out.push(format!(
                    "{BACK_START}: Bookmarks does not hold {want}, or holds {other}"
                ));
            }
            Some(_) => {}
        }
        match text("local_state") {
            None => out.push(format!("{BACK_START}: Local State could not be read")),
            Some(kept) if kept.contains(pq::MARK_AFTER_UPDATE) == put_back => out.push(format!(
                "{BACK_START}: Local State {} {}",
                if put_back { "holds" } else { "does not hold" },
                pq::MARK_AFTER_UPDATE
            )),
            Some(_) => {}
        }
    }
    out
}

/// The major version of a build version (its first number).
fn major(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
}

/// `--after` (ROADMAP P3.30): the daily task installed the release after the one that crashed, and it runs.
pub fn after_problems(r: &Results, version: &str) -> Vec<String> {
    let mut out = Vec::new();
    let repr = thoron_common::python::repr;
    let (exit, said) = (uc::text(r, AFTER, "exit"), uc::text(r, AFTER, "said"));
    if exit != "0" || !said.contains("is installed") {
        out.push(format!(
            "{AFTER}: the daily task did not install {version} (exit {}, {})",
            repr(&exit),
            repr(&said)
        ));
    }
    if !folders(r, AFTER).iter().any(|folder| folder == version) {
        out.push(format!(
            "{AFTER}: {version} is not there ({})",
            list(&folders(r, AFTER))
        ));
    }
    let running = uc::text(r, AFTER_START, "running");
    if running != version || !uc::yes(r, AFTER_START, "window") || !uc::yes(r, AFTER_START, "closed") {
        out.push(format!(
            "{AFTER_START}: thoron.exe is {}, not {version}, or it opened no window or did not close",
            repr(&running)
        ));
    }
    out
}

/// Why --crashed-starts does not run with these two installers and this answer: across two major versions the
/// browser asks first, so --answer is needed; two of one major version never ask. A name without a version is left
/// to [`prepare`], which refuses it.
fn across_major(first: &Path, next: &Path, answer: Option<&str>) -> Option<String> {
    let (a, b) = (installer_version(first).ok()?, installer_version(next).ok()?);
    let across = major(&a) != major(&b);
    match (across, answer) {
        (true, None) => Some(format!(
            "--crashed-starts needs two releases of one major version, or --answer across two, not {a} and {b}"
        )),
        (false, Some(_)) => Some(format!(
            "--answer needs two releases of different major versions, not {a} and {b}"
        )),
        _ => None,
    }
}

/// Why --after does not run: C is not newer than B, or a name says no version.
fn not_after(next: &Path, after: &Path) -> Option<String> {
    match (installer_version(next), installer_version(after)) {
        (Ok(b), Ok(c)) if sb::version(&c) > sb::version(&b) => None,
        (Ok(b), Ok(c)) => Some(format!("--after ({c}) is not newer than --next ({b})")),
        (Err(e), _) | (_, Err(e)) => Some(e.to_string()),
    }
}

/// P3.39: what the daily task left for the new version's first start, and what that start took: for a higher
/// major version the marker holding A's version, the snapshot before-<B> with its record and snapshot_taken of at
/// least one profile in update.log; for a minor update no marker and no snapshot. Either way the marker is gone after the start.
fn snapshot_problems(r: &Results, versions: &Versions) -> Vec<String> {
    let mut out = Vec::new();
    let marker = uc::text(r, START, "marker");
    let taken: Vec<String> = uc::text(r, START, "snapshots")
        .split(',')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let lines = uc::text(r, START, "snapshot_log");
    if !uc::yes(r, PROFILE, "profile_made") {
        out.push(format!(
            "{PROFILE}: A's start made no profile (no User Data\\Local State)"
        ));
    }
    if uc::yes(r, PROFILE, "marker") {
        out.push(format!(
            "{PROFILE}: {PENDING_SNAPSHOT} was there before the daily task ran, so its marker cannot be told apart"
        ));
    }
    // --crashed-starts has no such start; across a major version it reads the marker before B's first crash
    if r.contains_key(CRASHED) {
        if let Some(marker) = uc::field(r, CRASHED, "marker").and_then(Value::as_str) {
            if marker != versions.first {
                out.push(format!(
                    "{SCHEDULED}: the daily task left no {PENDING_SNAPSHOT} holding {} ({})",
                    versions.first,
                    thoron_common::python::repr(marker)
                ));
            }
        }
        return out;
    }
    if !uc::yes(r, START, "window") {
        out.push(format!("{START}: the new version's first start opened no window"));
    }
    if uc::yes(r, START, "marker_left") {
        out.push(format!(
            "{START}: {PENDING_SNAPSHOT} is still there after the first start"
        ));
    }
    if major(&versions.next) > major(&versions.first) {
        if marker != versions.first {
            out.push(format!(
                "{SCHEDULED}: the daily task left no {PENDING_SNAPSHOT} holding {} ({})",
                versions.first,
                thoron_common::python::repr(&marker)
            ));
        }
        let label = format!("before-{}", versions.next);
        if !taken.contains(&label) {
            out.push(format!(
                "{START}: no Snapshots\\{label} with its snapshot.json ({})",
                list(&taken)
            ));
        }
        let of_a_profile = |line: &str| {
            line.starts_with("snapshot_taken")
                && line.split(' ').any(|word| {
                    word.strip_prefix("profiles=")
                        .and_then(|n| n.parse::<u64>().ok())
                        .is_some_and(|n| n > 0)
                })
        };
        if !lines.split("; ").any(of_a_profile) {
            out.push(format!(
                "{START}: update.log has no snapshot_taken of a profile ({})",
                thoron_common::python::repr(&lines)
            ));
        }
    } else {
        if !marker.is_empty() {
            out.push(format!(
                "{SCHEDULED}: the daily task left {PENDING_SNAPSHOT} for a minor update ({})",
                thoron_common::python::repr(&marker)
            ));
        }
        if !taken.is_empty() {
            out.push(format!("{START}: a minor update took a snapshot ({})", list(&taken)));
        }
    }
    out
}

/// `--older` (ROADMAP P3.40): A was in use while B was put in place, as `arg` says; what B's first start then took
/// is judged by [`problems`].
pub fn older_problems(r: &Results, versions: &Versions, arg: &str) -> Vec<String> {
    let mut out = Vec::new();
    let repr = thoron_common::python::repr;
    if arg != OLDER_STARTS {
        if !uc::yes(r, OLDER, "ran_through") {
            out.push(format!("{OLDER}: A did not run through {SCHEDULED}"));
        }
        let (a, b) = (versions.first.as_str(), versions.next.as_str());
        // closed by a person, A puts B in its place as it ends; ended by Windows, it does so at its next start
        let (after, program, waiting) = if arg == OLDER_RUNS {
            if !uc::yes(r, OLDER, "closed") {
                out.push(format!("{OLDER}: A did not end when its window was closed"));
            }
            ("closed", b, "")
        } else {
            ("ended by Windows", a, b)
        };
        for (key, name, when, want) in [
            ("program", "thoron.exe", "running", a),
            ("waiting", WAITING, "running", b),
            ("program_after", "thoron.exe", after, program),
            ("waiting_after", WAITING, after, waiting),
        ] {
            let version = uc::text(r, OLDER, key);
            if version != want {
                out.push(format!(
                    "{OLDER}: with A {when}, {name} is {}, not {}",
                    repr(&version),
                    repr(want)
                ));
            }
        }
        return out;
    }
    if !uc::yes(r, OLDER, "window") || !uc::yes(r, OLDER, "closed") {
        out.push(format!("{OLDER}: A opened no window or did not close"));
    }
    let marker = uc::text(r, OLDER, "marker");
    if marker != versions.first {
        out.push(format!(
            "{OLDER}: after a start of A {PENDING_SNAPSHOT} holds {}, not {}",
            repr(&marker),
            versions.first
        ));
    }
    out
}

/// Why --older does not run: B is of no higher major version, so there is no marker, or a name says no version.
fn not_higher_major(first: &Path, next: &Path) -> Option<String> {
    match (installer_version(first), installer_version(next)) {
        (Ok(a), Ok(b)) if major(&b) > major(&a) => None,
        (Ok(a), Ok(b)) => Some(format!(
            "--older needs a --next of a higher major version, not {a} and {b}"
        )),
        (Err(e), _) | (_, Err(e)) => Some(e.to_string()),
    }
}

/// The preparation: (work, setup, first, next, tools) to the versions of the run.
pub type Prepare<'a> = &'a dyn Fn(&Path, &Path, &Path, &Path, &Path) -> Result<Versions>;

/// What the tests change: Windows Sandbox's program and whether one runs, the preparation, the start of a Sandbox
/// and its close.
pub struct Hooks<'a> {
    pub sandbox: PathBuf,
    pub sandbox_running: &'a dyn Fn() -> bool,
    pub prepare: Prepare<'a>,
    pub start: &'a dyn Fn(&Path) -> io::Result<()>,
    pub close: &'a dyn Fn(),
}

/// `--crashed-starts` (ROADMAP P3.30): three crashed starts of B, each with its report, counted one by one; the
/// fourth start handed off to a copy of Setup in the temporary folder with the browser's own switches; and Setup's
/// words say why it went back. With an answer across a major version, the question must have come, update.log has
/// the `start_asked` line with its reason, the switches match the answer, and Setup's words say the profile was put
/// back only for put-back.
pub fn crashed_problems(r: &Results, versions: &Versions, answer: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let repr = thoron_common::python::repr;
    if !uc::yes(r, CRASHED, "shipped_setup") {
        out.push(format!("{CRASHED}: B's folder holds no {STAND_IN}"));
    }
    if answer.is_some() && !uc::yes(r, CRASHED, "question") {
        out.push(format!("{CRASHED}: the question did not come"));
    }
    let list_of = |key: &str| {
        uc::field(r, CRASHED, key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let starts = list_of("starts");
    if starts.len() != CRASHES
        || starts
            .iter()
            .any(|s| !py::truthy(&s["report"]) || !py::truthy(&s["ended"]))
    {
        out.push(format!(
            "{CRASHED}: not every one of the {CRASHES} starts left a crash report and ended ({})",
            py::str(&Value::List(starts))
        ));
    }
    let of_b = format!("running={}", versions.next);
    let lines: Vec<String> = list_of("log")
        .iter()
        .map(py::str)
        .filter(|line| line.split(' ').any(|part| part == of_b))
        .collect();
    let mut want: Vec<String> = (1..=CRASHES)
        .map(|n| format!("start_crashed {of_b} crashed={n}"))
        .collect();
    if let Some(answer) = answer {
        let reason = if answer == ANSWER_PUT_BACK { "put_back" } else { "keep" };
        want.push(format!(
            "start_asked {of_b} crashed={CRASHES} back={} reason={reason}",
            versions.first
        ));
    }
    want.push(format!("start_handed_off {of_b} crashed={CRASHES}"));
    if lines != want {
        out.push(format!(
            "{CRASHED}: update.log's start lines of B are {}, not {}",
            list(&lines),
            list(&want)
        ));
    }
    let handed = uc::text(r, CRASHED, "handed");
    let mut switches: Vec<&str> = handed.lines().collect();
    let copy = !switches.is_empty() && switches.remove(0).contains(r"\ThoronWayBack");
    let folder = switches
        .iter()
        .position(|s| s.starts_with("--program-folder=") && s.ends_with(r"\Thoron\Application"))
        .map(|at| switches.remove(at));
    let want_switches: &[&str] = if answer == Some(ANSWER_PUT_BACK) {
        &["--way-back", "--crashed-starts"]
    } else {
        &["--way-back", "--without-snapshot", "--crashed-starts"]
    };
    if !copy || folder.is_none() || switches.as_slice() != want_switches {
        out.push(format!(
            "{CRASHED}: the browser did not start a copy of its Setup with the way back's switches ({})",
            repr(&handed)
        ));
    }
    let said = uc::text(r, WAY_BACK, "said");
    if !said.contains(CRASHED_WORDS) {
        out.push(format!(
            "{WAY_BACK}: Setup's message does not say {} ({})",
            repr(CRASHED_WORDS),
            repr(&said)
        ));
    }
    if answer == Some(ANSWER_PUT_BACK) && !said.contains(PUT_BACK_WORDS) {
        out.push(format!(
            "{WAY_BACK}: Setup's message does not say {} ({})",
            repr(PUT_BACK_WORDS),
            repr(&said)
        ));
    } else if answer == Some(ANSWER_KEEP) && said.contains(PUT_BACK_WORDS) {
        out.push(format!(
            "{WAY_BACK}: Setup's message says {} for keep ({})",
            repr(PUT_BACK_WORDS),
            repr(&said)
        ));
    }
    out
}

fn real_prepare(work: &Path, setup: &Path, first: &Path, nxt: &Path, tools: &Path) -> Result<Versions> {
    prepare(work, setup, first, nxt, tools, &st::test_key())
}

fn real_close() {
    sb::close_sandbox(60.0);
}

impl Hooks<'static> {
    /// The real ones.
    pub fn real() -> Hooks<'static> {
        Hooks {
            sandbox: PathBuf::from(sb::SANDBOX),
            sandbox_running: &sb::sandbox_running,
            prepare: &real_prepare,
            start: &shared::start,
            close: &real_close,
        }
    }
}

/// Why Windows Sandbox cannot be started for this check; None when it can.
pub fn sandbox_refusal(hooks: &Hooks) -> Option<String> {
    if !hooks.sandbox.is_file() {
        return Some("Windows Sandbox is not on".into());
    }
    if (hooks.sandbox_running)() {
        return Some("a Windows Sandbox already runs; only one can, and this check closes its own at the end".into());
    }
    None
}

/// The Sandbox of `work` started and its findings read until it is done or `timeout` seconds have passed.
pub fn run(hooks: &Hooks, work: &Path, timeout: f64, way_back: &str) -> Results {
    if let Some(refused) = sandbox_refusal(hooks) {
        let mut found = Map::new();
        found.insert("error".into(), json!(refused));
        return found;
    }
    let config = work.join("thoron-setup.wsb");
    let started = files::write_text(&config, &wsb(work, way_back)).and_then(|()| (hooks.start)(&config));
    if let Err(e) = started {
        let mut found = Map::new();
        found.insert(
            "error".into(),
            json!(format!("OSError: {}", thoron_qa::error::os_text(&e))),
        );
        return found;
    }
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = sb::read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = sb::read_results(&results);
    }
    (hooks.close)();
    found
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-thoron-setup-check";
    let opts = [
        Opt::new("--setup", Kind::Text)
            .required()
            .help("thoron_setup_for_tests.exe"),
        Opt::new("--first", Kind::Text)
            .required()
            .help("the installer of release A"),
        Opt::new("--next", Kind::Text)
            .required()
            .help("the installer of release B, a newer build"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--older", Kind::Text).help(
            "A (0.1.12 or later, --setup built from its tree) in use while B, of a higher major version, is put in \
             place (ROADMAP P3.40): runs (A runs through the daily task's install, then is closed), shutdown (the \
             same, ended as Windows ends it) or starts (A is started and closed with the marker already left)",
        ),
        Opt::new("--way-back", Kind::Flag).help(
            "after the steps, Setup's way back to A (ROADMAP P3.27): A runs again, B is passed over, the daily task \
             does not take it again, and A opens the profile it held before B; give the --setup built as A",
        ),
        Opt::new("--hold-newer", Kind::Flag).help(
            "with --way-back: a file of B's version folder held open through the way back, so B's folder is left; \
             it must still count as a way back",
        ),
        Opt::new("--crashed-starts", Kind::Flag).help(
            "with --way-back: B itself goes back after three starts that crash (ROADMAP P3.30); --next must be a \
             build made for tests, which crashes with --thoron-test-crash",
        ),
        Opt::new("--answer", Kind::Text).help(
            "with --way-back --crashed-starts across two major versions: what the person answers in the browser's \
             question, put-back (put the profile back from the snapshot) or keep (keep it)",
        ),
        Opt::new("--after", Kind::Text).help(
            "with --crashed-starts: the installer of release C, newer than --next, which the daily task must install \
             after the way back",
        ),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.get(name).unwrap_or_default()));
    let work = resolve("--work");
    let way_back = a.flag("--way-back");
    let crashed = a.flag("--crashed-starts");
    let answer = match a.get("--answer") {
        Some(value) if value != ANSWER_PUT_BACK && value != ANSWER_KEEP => {
            let _ = writeln!(err, "error: --answer must be put-back or keep, not {value}");
            return 2;
        }
        Some(_) if !(way_back && crashed) => {
            let _ = writeln!(err, "error: --answer needs --way-back --crashed-starts");
            return 2;
        }
        other => other,
    };
    let older = match a.get("--older") {
        None => None,
        Some(_) if way_back => {
            let _ = writeln!(err, "error: --older and --way-back are two runs");
            return 2;
        }
        Some("runs") => Some(OLDER_RUNS),
        Some("shutdown") => Some(OLDER_SHUTDOWN),
        Some("starts") => Some(OLDER_STARTS),
        Some(value) => {
            let _ = writeln!(err, "error: --older must be runs, shutdown or starts, not {value}");
            return 2;
        }
    };
    let logon_arg = match (way_back, a.flag("--hold-newer"), crashed) {
        (true, true, false) => WAY_BACK_HELD,
        (true, false, true) => match answer {
            Some(ANSWER_PUT_BACK) => CRASHED_STARTS_PUT_BACK,
            Some(ANSWER_KEEP) => CRASHED_STARTS_KEEP,
            _ => CRASHED_STARTS,
        },
        (true, false, false) => WAY_BACK,
        (false, false, false) => older.unwrap_or_default(),
        (true, true, true) => {
            let _ = writeln!(err, "error: --hold-newer and --crashed-starts are two runs");
            return 2;
        }
        (false, held, _) => {
            let option = if held { "--hold-newer" } else { "--crashed-starts" };
            let _ = writeln!(err, "error: {option} needs --way-back");
            return 2;
        }
    };
    let after = a.get("--after").map(|_| resolve("--after"));
    if after.is_some() && !crashed_starts(logon_arg) {
        let _ = writeln!(err, "error: --after needs --way-back --crashed-starts");
        return 2;
    }
    let timeout = a.float("--timeout").unwrap_or(if way_back { 3600.0 } else { 2400.0 });
    let mut versions = None;
    let mut refused = sandbox_refusal(hooks);
    let tools = shared::tools_folder(&a);
    if refused.is_none() && way_back {
        refused = shared::check_tools(&tools, &WAY_BACK_PROGRAMS).err().map(|e| e.0);
    }
    if refused.is_none() && crashed_starts(logon_arg) {
        refused = across_major(&resolve("--first"), &resolve("--next"), answer)
            .or_else(|| after.as_deref().and_then(|after| not_after(&resolve("--next"), after)));
    }
    if refused.is_none() && older.is_some() {
        refused = not_higher_major(&resolve("--first"), &resolve("--next"));
    }
    let mut last = None;
    if refused.is_none() {
        match (hooks.prepare)(
            &work,
            &resolve("--setup"),
            &resolve("--first"),
            &resolve("--next"),
            &tools,
        ) {
            Ok(v) => {
                if way_back {
                    if let Err(e) = shared::copy_tools(&tools, &WAY_BACK_PROGRAMS, &work.join("in").join("tools")) {
                        let _ = writeln!(err, "{}", e.0);
                        return 1;
                    }
                }
                if let Some(after) = &after {
                    match prepare_after(&work, after, &v, &st::test_key()) {
                        Ok(version) => last = Some(version),
                        Err(e) => {
                            let _ = writeln!(err, "{}: {e}", e.kind());
                            return 1;
                        }
                    }
                }
                versions = Some(v)
            }
            Err(Error::Value(text)) => refused = Some(text),
            Err(e) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    let versions = match (refused, versions) {
        (None, Some(versions)) => versions,
        (refused, _) => {
            let _ = writeln!(out, "THORON SETUP CHECK: refused ({})", refused.unwrap_or_default());
            return 2;
        }
    };
    let found = run(hooks, &work, timeout, logon_arg);
    let mut keys = vec!["first", PROFILE, SCHEDULED, LOCKED, START, "changed", "forged"];
    if older.is_some() {
        keys.push(OLDER);
    }
    if way_back {
        keys.extend(["records_before", WAY_BACK, WENT_BACK, PASSED, BACK_START]);
    }
    if crashed_starts(logon_arg) {
        keys.push(CRASHED);
    }
    if last.is_some() {
        keys.extend([AFTER, AFTER_START]);
    }
    let shown: Map = keys
        .iter()
        .map(|k| (k.to_string(), found.get(*k).cloned().unwrap_or(Value::Null)))
        .collect();
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(shown), 1));
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(out, "THORON SETUP CHECK: NOT FINISHED ({error})");
        return 1;
    }
    let mut issues = problems(&found, &versions);
    if let Some(older) = older {
        issues.extend(older_problems(&found, &versions, older));
    }
    if way_back {
        issues.extend(way_back_problems(&found, &versions, answer));
    }
    if crashed_starts(logon_arg) {
        issues.extend(crashed_problems(&found, &versions, answer));
    }
    if let Some(version) = &last {
        issues.extend(after_problems(&found, version));
    }
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let verdict = if issues.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", issues.len())
    };
    let _ = writeln!(
        out,
        "THORON SETUP CHECK ({} then {}): {verdict}",
        versions.first, versions.next
    );
    if issues.is_empty() {
        0
    } else {
        1
    }
}
