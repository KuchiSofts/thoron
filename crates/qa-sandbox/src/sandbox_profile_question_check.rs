// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-profile-question-check`: the question a version that crashes at start asks before it
//! goes back across a major version, on a portable copy in a clean Windows (ROADMAP P3.52). Its whole description
//! is [`DOC`], its help.
//!
//! What the Sandbox runs at logon is [`logon`], the command `profile-question-logon` of
//! `thoron-qa-sandbox-inside`.

use std::io::{self, Write};
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};

use crate::logon::{self, System};
use crate::sandbox_start_guard_check::version_numbers;
use crate::sandbox_start_snapshot_check::label;
use crate::shared::{self, Inside, INSIDE_PROGRAM};
use crate::update_checks::{self as uc, Hooks, Step};

/// The docstring: the help of the command.
pub const DOC: &str = r#"A version that crashes at start asks before going back across a major version (ROADMAP P3.52).
Windows only.

After three crashed starts in a row the copy goes back to the version before. When the two versions have different
Chromium major versions, the newer one asks the person first in a Windows task dialog before it opens the profile:
100 goes back and puts the profile back from the snapshot, 101 goes back and keeps the profile, 102 tries this
version again. On a portable copy in Windows Sandbox (a clean Windows, gone when it closes, its network off) each
case gets a fresh copy of --portable with the version folder of --previous beside it:

    put-back  the copy is started; the dialog comes; 100 is pressed: the old version runs alone, `current` names
              it first, `passed-over` names the new one, `Bookmarks` is back to the one from before the update,
              `Local State` has no newer key, and update.log has start_fell_back and local_state_put_back
    keep      the same, with 101: the old version runs alone, and the profile keeps the newer `Bookmarks`; no
              local_state_put_back is logged
    try-again started with --thoron-test-crash, 102 is pressed: the start crashes once more, then a start without
              the switch asks again; 102 again lets the new version run alone, with no fallback and a start_good
    closed    the dialog is closed: the browser ends by itself and `start-guard` still says the start is at its
              second crash; the next start asks again and 101 falls back keeping the profile
    damaged   one byte is added to the snapshot's copy of `Bookmarks` so it no longer verifies; the dialog comes,
              100 leaves it there, then 101 falls back keeping the profile

`--portable` is the portable package of the new version, its .zip or its folder; it is a build made for tests, and
only a build made for tests has `--thoron-test-crash` (the switch ends a start in a crash, after the question would
have been asked; each case uses it three times before the question comes). `--previous` is the portable package of
a version with a lower major version. Both are required. The check refuses to start while
a Windows Sandbox already runs, and deletes --work only when it holds nothing but what it writes there itself (in,
out and a .wsb file).

Each case's question is saved as a picture in --work's out folder (question-<case>.png), to be looked at.

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside from --tools (by default the folder of
this program).

    thoron-qa-sandbox sandbox-profile-question-check --portable <portable .zip or folder>
        --previous <.zip or folder> --work <scratch dir> [--timeout <s>] [--tools <folder>]
Exit status 0 only when every case passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "profile-question-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The cases, each on a fresh copy.
pub const CASES: [&str; 5] = ["put-back", "keep", "try-again", "closed", "damaged"];
/// The crashed starts each case is made ready with.
pub const STARTS: usize = 3;
/// How often the check looks for a question, in milliseconds.
pub const POLL: u64 = 500;
/// The switch of a build made for tests that ends a start in a crash.
pub const TEST_CRASH: &str = "--thoron-test-crash";
/// The task dialog's buttons: go back and put the profile back, go back and keep it, try this version again.
pub const BUTTON_PUT_BACK: i32 = 100;
pub const BUTTON_KEEP: i32 = 101;
pub const BUTTON_TRY_AGAIN: i32 = 102;
/// The key the check writes into `Local State` as the newer version's change.
pub const MARK_AFTER_UPDATE: &str = "thoron_check_after_update";

/// The Bookmarks file a person had before the update.
pub const BEFORE: &str = r#"{
   "checksum": "",
   "roots": {
      "bookmark_bar": {
         "children": [
            {
               "date_added": "13378900000000000",
               "guid": "00000000-0000-4000-8000-000000000004",
               "id": "4",
               "name": "before the update",
               "type": "url",
               "url": "https://example.com/before"
            }
         ],
         "date_added": "13378900000000000",
         "date_last_used": "0",
         "date_modified": "13378900000000000",
         "guid": "00000000-0000-4000-8000-000000000001",
         "id": "1",
         "name": "Bookmarks bar",
         "type": "folder"
      },
      "other": {
         "children": [],
         "date_added": "13378900000000000",
         "date_last_used": "0",
         "date_modified": "0",
         "guid": "00000000-0000-4000-8000-000000000002",
         "id": "2",
         "name": "Other bookmarks",
         "type": "folder"
      },
      "synced": {
         "children": [],
         "date_added": "13378900000000000",
         "date_last_used": "0",
         "date_modified": "0",
         "guid": "00000000-0000-4000-8000-000000000003",
         "id": "3",
         "name": "Mobile bookmarks",
         "type": "folder"
      }
   },
   "version": 1
}"#;

/// The Bookmarks file the newer version wrote after the update.
pub fn after() -> String {
    BEFORE.replace("before", "after")
}

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}

/// `profile-question-logon`, what the Sandbox runs at logon: the cases of [`DOC`], each written to
/// out\results.json as it is reached; a step that cannot go on ends the steps with its reason as `error`; then
/// the PC is shut down. Anywhere but in Windows Sandbox it stops at once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    let outcome = steps(system, &mut r);
    uc::finish(system, &mut r, outcome);
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// The flags of a start that crashes.
fn crash_flags() -> Vec<String> {
    let mut flags = uc::quiet_flags();
    flags.insert(0, TEST_CRASH.into());
    flags
}

/// What one made-ready copy says after its three crashes.
struct Ready {
    root: String,
    first_window: bool,
    snapshot: bool,
    starts: Vec<Ps>,
}

/// A fresh copy in `base\<case>`: the package of the new version with the folder of the version before beside it,
/// and `current` naming only the version before.
pub fn fresh_copy(system: &dyn System, base: &str, case: &str) -> Step<(String, String, String)> {
    let root = uc::unpack(system, "portable", &logon::join(base, case), "Thoron.exe")?;
    let before = uc::unpack(
        system,
        "previous",
        &logon::join(base, &format!("previous-{case}")),
        "Thoron.exe",
    )?;
    let new = uc::current(system, &root)
        .into_iter()
        .next()
        .ok_or("--portable: its Application\\current names no version")?;
    let old = uc::current(system, &before)
        .into_iter()
        .next()
        .ok_or("--previous: its Application\\current names no version")?;
    let folder = |r: &str| logon::join(r, &format!(r"Application\{old}"));
    system.remove_tree(&folder(&root));
    system
        .copy_tree(&folder(&before), &folder(&root))
        .map_err(|e| logon::system_message(&e))?;
    if !system.exists(&logon::join(&folder(&root), "thoron.exe")) {
        return Err(format!("the version before, {old}, has no thoron.exe"));
    }
    system
        .write_bytes(
            &logon::join(&root, r"Application\current"),
            format!("{old}\n").as_bytes(),
        )
        .map_err(|e| logon::system_message(&e))?;
    Ok((root, new, old))
}

/// Up to two minutes for a start to leave a crash report more than `before` in `reports` and end; whether it did both.
fn crashed_start(system: &dyn System, reports: &str, before: usize) -> Ps {
    let end = system.now_ms() + 120_000;
    while (uc::crash_reports(system, reports) <= before || system.running("thoron")) && system.now_ms() < end {
        system.sleep(1000);
    }
    let found = Ps::ordered([
        ("report", Ps::Bool(uc::crash_reports(system, reports) > before)),
        ("ended", Ps::Bool(!system.running("thoron"))),
    ]);
    system.kill_named("thoron");
    system.sleep(2000);
    found
}

/// The copy in `root` (from [`fresh_copy`]) used once by the old version, with [`BEFORE`] in its `Bookmarks`, then
/// updated as the updater leaves it: `current` names the new version, and across a major version `pending-snapshot`
/// asks for a snapshot of the profile. Whether the old version showed a window.
pub fn updated(system: &dyn System, root: &str, new: &str, old: &str, major: bool) -> Step<bool> {
    uc::start(system, &logon::join(root, "Thoron.exe"), &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    uc::close_browser(system);

    let write = |path: &str, text: &str| {
        system
            .write_bytes(&logon::join(root, path), text.as_bytes())
            .map_err(|e| logon::system_message(&e))
    };
    put_bookmarks(system, &logon::join(root, "User Data"), BEFORE)?;
    if major {
        let update = uc::update_folder(root);
        system.make_dirs(&update).map_err(|e| logon::system_message(&e))?;
        // as WritePendingSnapshot writes it: the version alone, no end of line
        write(r"Application\Update\pending-snapshot", old)?;
    }
    write(r"Application\current", &format!("{new}\n{old}\n"))?;
    Ok(window)
}

/// `text` as the bookmarks of the profile folder `data`. The encrypted copy Chromium 160 keeps beside them goes: the
/// browser reads that one first and would not see these.
pub fn put_bookmarks(system: &dyn System, data: &str, text: &str) -> Step<()> {
    system.remove_file(&logon::join(data, r"Default\EncryptedBookmarks2"));
    system
        .write_bytes(&logon::join(data, r"Default\Bookmarks"), text.as_bytes())
        .map_err(|e| logon::system_message(&e))
}

/// Writes the marks of the newer version into the profile folder `data`, as if its first start had left them:
/// [`after`] in `Bookmarks` and the key in `Local State`.
pub fn mark_after_update(system: &dyn System, data: &str) -> Step<()> {
    put_bookmarks(system, data, &after())?;
    let local_state = logon::join(data, "Local State");
    let text =
        logon::read_text(system, &local_state).ok_or(r"User Data\Local State could not be read after the update")?;
    let Some(rest) = text.strip_prefix('{') else {
        return Err(r"User Data\Local State does not start with {".into());
    };
    let marked = format!("{{\"{MARK_AFTER_UPDATE}\": true,{rest}");
    system
        .write_bytes(&local_state, marked.as_bytes())
        .map_err(|e| logon::system_message(&e))
}

/// Makes one case ready: the profile made by the old version, `BEFORE` in its `Bookmarks`, the updater's
/// `pending-snapshot` and `current`, then three starts with [`TEST_CRASH`]; after the first crash the newer
/// version's marks ([`after`] and the key in `Local State`) are written.
fn made_ready(system: &dyn System, base: &str, case: &str) -> Step<(Ready, String, String)> {
    let (root, new, old) = fresh_copy(system, base, case)?;
    let higher = matches!(
        (version_numbers(&new), version_numbers(&old)),
        (Some(n), Some(o)) if n[0] > o[0]
    );
    if !higher {
        return Err(format!(
            "Application\\current names {new} and {old}, not a new version with a higher major number than the \
             one before"
        ));
    }
    let root = system.long_path(&root);
    let first_window = updated(system, &root, &new, &old, true)?;
    let launcher = logon::join(&root, "Thoron.exe");
    let reports = logon::join(&root, r"User Data\Crashpad\reports");
    let snapshot = logon::join(
        &logon::join(&root, "Snapshots"),
        &format!(r"{}\snapshot.json", label(&new)),
    );
    let mut starts = Vec::new();
    let mut snapshot_taken = false;
    for i in 0..STARTS {
        let before = uc::crash_reports(system, &reports);
        uc::start(system, &launcher, &crash_flags())?;
        starts.push(crashed_start(system, &reports, before));
        if i == 0 {
            snapshot_taken = system.exists(&snapshot);
            mark_after_update(system, &logon::join(&root, "User Data"))?;
        }
    }
    Ok((
        Ready {
            root,
            first_window,
            snapshot: snapshot_taken,
            starts,
        },
        new,
        old,
    ))
}

/// The `reason=` values of the `start_asked` lines of the copy's `update.log`, in order.
fn asked_reasons(system: &dyn System, root: &str) -> Vec<String> {
    let path = logon::join(&uc::update_folder(root), "update.log");
    let text = logon::read_text(system, &path).unwrap_or_default();
    logon::lines_of(&text)
        .iter()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            words.next()?;
            if words.next()? != "start_asked" {
                return None;
            }
            words.find_map(|word| word.strip_prefix("reason=").map(String::from))
        })
        .collect()
}

/// One file's text as a finding, or JSON null when it could not be read.
pub fn read_field(system: &dyn System, path: &str) -> Ps {
    logon::read_text(system, path).map_or(Ps::Null, Ps::Str)
}

fn start_guard(system: &dyn System, root: &str) -> Ps {
    read_field(system, &logon::join(&uc::update_folder(root), "start-guard"))
}

/// What `passed-over` says: its trimmed text, "" when the file is not there, JSON null when it cannot be read.
pub fn passed_over(system: &dyn System, root: &str) -> Ps {
    let passed_path = logon::join(&uc::update_folder(root), "passed-over");
    match logon::read_text(system, &passed_path) {
        Some(text) => Ps::Str(text.trim().to_string()),
        None if !system.exists(&passed_path) => Ps::Str(String::new()),
        None => Ps::Null,
    }
}

/// Closes the browser and reads the profile's `Bookmarks` and `Local State`, JSON null for a file that cannot be
/// read.
pub fn profile(system: &dyn System, root: &str) -> Fields {
    uc::close_browser(system);
    let data = logon::join(root, "User Data");
    vec![
        (
            "bookmarks",
            read_field(system, &logon::join(&data, r"Default\Bookmarks")),
        ),
        ("local_state", read_field(system, &logon::join(&data, "Local State"))),
    ]
}

/// What a case says after its last answer: whether a `window` came, `current`, `passed-over`, the versions running,
/// update.log's events, the question's answers and `start-guard`; then the browser is closed and the profile's marks
/// are read.
fn state(system: &dyn System, root: &str, window: bool) -> Fields {
    let mut fields = vec![
        ("window", Ps::Bool(window)),
        ("current", uc::ps_list(&uc::current(system, root))),
        ("passed_over", passed_over(system, root)),
        ("running", uc::ps_list(&uc::running_versions(system, root))),
        ("events", uc::ps_list(&uc::read_log(system, root))),
        ("asked", uc::ps_list(&asked_reasons(system, root))),
        ("start_guard", start_guard(system, root)),
    ];
    fields.extend(profile(system, root));
    fields
}

/// The first dialog of any of the browser's processes.
fn dialog_among(system: &dyn System) -> Option<isize> {
    system
        .pids("thoron")
        .into_iter()
        .find_map(|pid| system.find_dialog(pid))
}

/// Up to a minute for the browser's question, with a picture of it in `out\question-<case>.png`.
pub fn wait_question(system: &dyn System, case: &str) -> Option<isize> {
    let end = system.now_ms() + 60_000;
    loop {
        if let Some(dialog) = dialog_among(system) {
            system.sleep(1000);
            // The picture is for a person to look at: the case goes on without one.
            if let Err(e) = system.picture(dialog, &uc::out_path(&format!("question-{case}.png"))) {
                logon::trace(
                    system,
                    &logon::inside_path(&["out"]),
                    &format!("{case}: no picture: {e}"),
                );
            }
            return Some(dialog);
        }
        if system.now_ms() >= end {
            return None;
        }
        system.sleep(POLL);
    }
}

/// The copy started with `flags`: its question, if one comes within a minute, with a picture of it in
/// `out\question-<case>.png`.
fn question(system: &dyn System, case: &str, root: &str, flags: &[String]) -> Step<Option<isize>> {
    uc::start(system, &logon::join(root, "Thoron.exe"), flags)?;
    Ok(wait_question(system, case))
}

/// `button` pressed: the question gone, then up to two minutes for a window of the browser and 20 s for its start to
/// settle; whether a window came. The question is a window of the browser too, so it is waited out first.
pub fn answer(system: &dyn System, dialog: isize, button: i32) -> bool {
    system.click(dialog, button);
    let end = system.now_ms() + 30_000;
    while dialog_among(system) == Some(dialog) && system.now_ms() < end {
        system.sleep(POLL);
    }
    let window = uc::wait_window(system, 120);
    system.sleep(20_000);
    window && dialog_among(system).is_none()
}

/// What a case found: how many questions came, and its own fields.
type Found = (i64, Fields);
pub type Fields = Vec<(&'static str, Ps)>;

/// `put-back` and `keep`: one question, answered with `button`.
fn fallback(system: &dyn System, case: &str, root: &str, button: i32) -> Step<Found> {
    let Some(dialog) = question(system, case, root, &uc::quiet_flags())? else {
        return Ok((0, Vec::new()));
    };
    let window = answer(system, dialog, button);
    Ok((1, state(system, root, window)))
}

/// `try-again`: a crashing start asks and 102 lets it crash once more; the next start asks again and 102 lets
/// the new version run.
fn try_again(system: &dyn System, case: &str, root: &str) -> Step<Found> {
    let reports = logon::join(root, r"User Data\Crashpad\reports");
    let before = uc::crash_reports(system, &reports);
    let Some(dialog) = question(system, case, root, &crash_flags())? else {
        return Ok((0, Vec::new()));
    };
    system.click(dialog, BUTTON_TRY_AGAIN);
    crashed_start(system, &reports, before);
    let Some(dialog) = question(system, case, root, &uc::quiet_flags())? else {
        return Ok((1, Vec::new()));
    };
    let window = answer(system, dialog, BUTTON_TRY_AGAIN);
    Ok((2, state(system, root, window)))
}

/// `closed`: the first question is closed and the process ends by itself, leaving `start-guard` as the crash left
/// it; the next start asks again and 101 falls back.
fn closed(system: &dyn System, case: &str, root: &str) -> Step<Found> {
    let Some(dialog) = question(system, case, root, &uc::quiet_flags())? else {
        return Ok((0, Vec::new()));
    };
    system.close_window(dialog);
    let mut fields = vec![
        ("ended_after_close", Ps::Bool(uc::wait_gone(system, 30))),
        ("start_guard_after_close", start_guard(system, root)),
    ];
    system.kill_named("thoron");
    system.sleep(2000);
    let Some(dialog) = question(system, case, root, &uc::quiet_flags())? else {
        return Ok((1, fields));
    };
    let window = answer(system, dialog, BUTTON_KEEP);
    fields.extend(state(system, root, window));
    Ok((2, fields))
}

/// `damaged`: one byte is added to the snapshot's copy of `Bookmarks`; 100 then leaves the question there and 101
/// falls back keeping the profile.
fn damaged(system: &dyn System, case: &str, root: &str, new: &str) -> Step<Found> {
    let bookmarks = logon::join(root, &format!(r"Snapshots\{}\Default\Bookmarks", label(new)));
    let mut bytes = system.read(&bookmarks).map_err(|e| logon::system_message(&e))?;
    bytes.push(b' ');
    system
        .write_bytes(&bookmarks, &bytes)
        .map_err(|e| logon::system_message(&e))?;
    let Some(dialog) = question(system, case, root, &uc::quiet_flags())? else {
        return Ok((0, Vec::new()));
    };
    system.click(dialog, BUTTON_PUT_BACK);
    system.sleep(3000);
    let mut fields = vec![("dialog_stayed", Ps::Bool(dialog_among(system) == Some(dialog)))];
    let window = answer(system, dialog, BUTTON_KEEP);
    fields.extend(state(system, root, window));
    Ok((1, fields))
}

fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let temp = system.env("TEMP");
    if temp.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let base = logon::join(&temp, "question-test");
    uc::mark(system, r, "unpack");
    for case in CASES {
        let (ready, new, old) = made_ready(system, &base, case)?;
        let root = &ready.root;
        uc::mark(system, r, case);
        let (dialogs, fields) = match case {
            "put-back" => fallback(system, case, root, BUTTON_PUT_BACK)?,
            "keep" => fallback(system, case, root, BUTTON_KEEP)?,
            "try-again" => try_again(system, case, root)?,
            "closed" => closed(system, case, root)?,
            _ => damaged(system, case, root, &new)?,
        };
        // what a question that did not come left behind
        system.kill_named("thoron");
        let mut found = Ps::ordered([
            ("first_window", Ps::Bool(ready.first_window)),
            ("snapshot", Ps::Bool(ready.snapshot)),
            ("starts", Ps::List(ready.starts)),
            ("dialogs", Ps::Int(dialogs)),
        ]);
        for (key, value) in fields {
            found.set(key, value);
        }
        r.set("new", Ps::Str(new));
        r.set("old", Ps::Str(old));
        r.set(case, found);
    }
    Ok(())
}

/// The starts of a case as the run saved them.
fn starts(r: &Results, case: &str) -> Vec<Value> {
    uc::field(r, case, "starts")
        .and_then(Value::as_list)
        .map(<[Value]>::to_vec)
        .unwrap_or_default()
}

fn start_yes(start: &Value, key: &str) -> bool {
    matches!(start.as_object().and_then(|o| o.get(key)), Some(Value::Bool(true)))
}

/// A text field of a case, None when it is missing or null (a file that could not be read).
fn case_text<'a>(r: &'a Results, case: &str, key: &str) -> Option<&'a str> {
    uc::field(r, case, key).and_then(Value::as_str)
}

/// The problems of the cases where the version before should be the one that runs alone.
fn old_runs(r: &Results, case: &str, new: &str, old: &str, out: &mut Vec<String>) {
    let current = uc::texts(r, case, "current");
    if current.first().map(String::as_str) != Some(old) {
        out.push(format!(
            "{case}: current names {}, not the version before ({old}) first",
            current.join(", ")
        ));
    }
    match case_text(r, case, "passed_over") {
        Some(passed) if passed == new => {}
        Some(passed) => out.push(format!(
            "{case}: passed-over is {passed:?}, not the new version ({new})"
        )),
        None => out.push(format!("{case}: passed-over could not be read")),
    }
    let running = uc::texts(r, case, "running");
    if running.len() != 1 || running[0].as_str() != old {
        out.push(format!(
            "{case}: the browser runs {}, not the version before ({old}) alone",
            running.join(", ")
        ));
    }
}

/// The problem when `Bookmarks` cannot be read or does not hold what it should.
fn bookmarks_problem(r: &Results, case: &str, after: bool, out: &mut Vec<String>) {
    let Some(bookmarks) = case_text(r, case, "bookmarks") else {
        out.push(format!("{case}: Bookmarks could not be read"));
        return;
    };
    if after {
        if !bookmarks.contains("https://example.com/after") {
            out.push(format!("{case}: Bookmarks does not hold https://example.com/after"));
        }
    } else if !bookmarks.contains("https://example.com/before") || bookmarks.contains("https://example.com/after") {
        out.push(format!(
            "{case}: Bookmarks does not hold https://example.com/before and not https://example.com/after"
        ));
    }
}

/// The problems of a kept profile: `Bookmarks` keeps the newer one and no `local_state_put_back` was logged.
fn kept_profile(r: &Results, case: &str, new: &str, old: &str, out: &mut Vec<String>) {
    old_runs(r, case, new, old, out);
    bookmarks_problem(r, case, true, out);
    match case_text(r, case, "local_state") {
        None => out.push(format!("{case}: Local State could not be read")),
        Some(state) if !state.contains(MARK_AFTER_UPDATE) => {
            out.push(format!("{case}: Local State does not hold {MARK_AFTER_UPDATE}"));
        }
        Some(_) => {}
    }
    let events = uc::texts(r, case, "events");
    if events.iter().any(|e| e.as_str() == "local_state_put_back") {
        out.push(format!("{case}: update.log shows local_state_put_back"));
    }
}

/// What the run found wrong.
pub fn problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the run stopped: {}", py::str_of(r.get("error"))));
    }
    let new = py::str_of(r.get("new"));
    let old = py::str_of(r.get("old"));
    let wanted: [(&str, &[&str]); 5] = [
        ("put-back", &["put_back"]),
        ("keep", &["keep"]),
        ("try-again", &["try_again", "try_again"]),
        ("closed", &["closed", "keep"]),
        ("damaged", &["keep"]),
    ];

    for (case, want_asked) in wanted {
        let made = starts(r, case);
        if made.len() != STARTS {
            out.push(format!("{case}: {} of {STARTS} starts were made", made.len()));
        }
        for (i, start) in made.iter().enumerate() {
            if !start_yes(start, "report") {
                out.push(format!("{case}: start {} left no new crash report", i + 1));
            }
            if !start_yes(start, "ended") {
                out.push(format!("{case}: start {} crashed and did not end", i + 1));
            }
        }
        if !uc::yes(r, case, "first_window") {
            out.push(format!(
                "{case}: no window came up for the first start on the old version"
            ));
        }
        if !uc::yes(r, case, "snapshot") {
            out.push(format!(
                "{case}: the snapshot was not taken (no snapshot.json after the first crash)"
            ));
        }
        let expected_dialogs = want_asked.len() as i64;
        let dialogs = uc::field(r, case, "dialogs").and_then(Value::as_int).unwrap_or(0);
        if dialogs != expected_dialogs {
            if dialogs == 0 {
                out.push(format!("{case}: the dialog did not come"));
            } else {
                out.push(format!(
                    "{case}: the dialog came {dialogs} time(s), not {expected_dialogs}"
                ));
            }
        }
        let asked = uc::texts(r, case, "asked");
        if asked.len() != want_asked.len() || asked.iter().zip(want_asked.iter()).any(|(a, b)| a.as_str() != *b) {
            out.push(format!(
                "{case}: asked is [{}], not [{}]",
                asked.join(", "),
                want_asked.join(", ")
            ));
        }
        if !uc::yes(r, case, "window") {
            out.push(format!("{case}: no window of Thoron came up after the last answer"));
        }
        if case_text(r, case, "start_guard").is_none() {
            out.push(format!("{case}: start-guard could not be read"));
        }
    }

    let events = |case: &str| uc::texts(r, case, "events");
    let has_event = |case: &str, name: &str| events(case).iter().any(|e| e.as_str() == name);
    let count_event = |case: &str, name: &str| events(case).iter().filter(|e| e.as_str() == name).count();

    // put-back
    old_runs(r, "put-back", &new, &old, &mut out);
    bookmarks_problem(r, "put-back", false, &mut out);
    match case_text(r, "put-back", "local_state") {
        Some(state) if state.contains(MARK_AFTER_UPDATE) => {
            out.push(format!("put-back: Local State holds {MARK_AFTER_UPDATE}"));
        }
        Some(_) => {}
        None => out.push("put-back: Local State could not be read".into()),
    }
    for name in ["start_fell_back", "local_state_put_back"] {
        if !has_event("put-back", name) {
            out.push(format!("put-back: update.log has no {name}"));
        }
    }

    // keep
    kept_profile(r, "keep", &new, &old, &mut out);

    // try-again
    let current = uc::texts(r, "try-again", "current");
    if current.first().map(String::as_str) != Some(new.as_str()) {
        out.push(format!(
            "try-again: current names {}, not the new version ({new}) first",
            current.join(", ")
        ));
    }
    match case_text(r, "try-again", "passed_over") {
        Some("") => {}
        Some(passed) => out.push(format!("try-again: {passed} was passed over")),
        None => out.push("try-again: passed-over could not be read".into()),
    }
    let running = uc::texts(r, "try-again", "running");
    if running.len() != 1 || running[0].as_str() != new.as_str() {
        out.push(format!(
            "try-again: the browser runs {}, not the new version ({new}) alone",
            running.join(", ")
        ));
    }
    let crashed = count_event("try-again", "start_crashed");
    if crashed != 4 {
        out.push(format!(
            "try-again: update.log shows start_crashed {crashed} time(s), not 4"
        ));
    }
    if !has_event("try-again", "start_good") {
        out.push("try-again: update.log shows no start_good".into());
    }
    if has_event("try-again", "start_fell_back") {
        out.push("try-again: update.log shows start_fell_back".into());
    }

    // closed
    if !uc::yes(r, "closed", "ended_after_close") {
        out.push("closed: the browser did not end by itself after the question was closed".into());
    }
    match case_text(r, "closed", "start_guard_after_close") {
        Some(guard) => {
            let words: Vec<&str> = guard.split_whitespace().take(3).collect();
            if words.len() != 3 || words[0] != new.as_str() || words[1] != "2" || words[2] != "starting" {
                out.push(format!(
                    "closed: start-guard after the question was closed says {}, not {new} 2 starting",
                    guard.trim()
                ));
            }
        }
        None => out.push("closed: start-guard could not be read after the question was closed".into()),
    }
    kept_profile(r, "closed", &new, &old, &mut out);

    // damaged
    if !uc::yes(r, "damaged", "dialog_stayed") {
        out.push("damaged: the dialog did not stay after 100 was pressed".into());
    }
    kept_profile(r, "damaged", &new, &old, &mut out);

    out
}

/// The Sandbox's input in `work`: the packages under `in`, the program inside (from `tools`) under in\tools.
/// ValueError, before anything is deleted, when an input is not there or is neither a folder nor a .zip, `tools`
/// lacks the program, or `work` holds more than this check writes there.
pub fn prepare(work: &Path, portable: &Path, previous: &Path, tools: &Path) -> Result<()> {
    for (option, path) in [("--portable", portable), ("--previous", previous)] {
        if !path.exists() {
            return Err(Error::Value(format!("{option} {} is not there", path.display())));
        }
    }
    uc::prepare_work(work, tools, &PROGRAMS)?;
    uc::bring_in(portable, work, "--portable", "portable")?;
    uc::bring_in(previous, work, "--previous", "previous")
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-profile-question-check";
    let opts = [
        Opt::new("--portable", Kind::Text)
            .required()
            .help("the portable package (.zip or folder) of the new version, a build made for tests"),
        Opt::new("--previous", Kind::Text)
            .required()
            .help("the portable package (.zip or folder) of a version with a lower major version"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let a = match shared::parse(command, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.get(name).unwrap_or_default()));
    let work = resolve("--work");
    let timeout = a.float("--timeout").unwrap_or(3600.0);
    let mut refused = uc::sandbox_refusal(hooks);
    if refused.is_none() {
        match prepare(
            &work,
            &resolve("--portable"),
            &resolve("--previous"),
            &shared::tools_folder(&a),
        ) {
            Ok(()) => {}
            Err(Error::Value(text)) => refused = Some(text),
            Err(e) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    if let Some(why) = refused {
        let _ = writeln!(out, "PROFILE QUESTION CHECK: refused ({why})");
        return 2;
    }
    let found = uc::run(hooks, &work, "profile-question.wsb", &wsb(&work), timeout);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "PROFILE QUESTION CHECK: NOT FINISHED ({})",
            py::str_of(found.get("error"))
        );
        return 1;
    }
    let issues = problems(&found);
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let (words, code) = uc::verdict(&issues);
    let _ = writeln!(
        out,
        "PROFILE QUESTION CHECK ({} back to {}): {words}",
        py::str_of(found.get("new")),
        py::str_of(found.get("old"))
    );
    code
}
