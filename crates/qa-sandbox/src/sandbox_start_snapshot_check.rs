// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-start-snapshot-check`: the browser takes the profile snapshot a major update asked
//! for at its first start, on a clean Windows (ROADMAP P3.27). Its whole description is [`DOC`], its help.
//!
//! What the Sandbox runs at logon is [`logon`], the command `start-snapshot-logon` of `thoron-qa-sandbox-inside`.

use std::io::{self, Write};
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};

use crate::logon::{self, System};
use crate::shared::{self, Inside, INSIDE_PROGRAM};
use crate::update_checks::{self as uc, Hooks, Step};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The browser takes the snapshot a major update asked for, at its first start (ROADMAP P3.27). Windows only.

After the updater installed a release with a higher major version it leaves the marker `pending-snapshot` in the
update folder, holding the version it ran. The new version's first start then takes a verified snapshot of the
profiles, before it opens them (components/thoron_update/snapshot.h, `TakePendingSnapshot`). This check does that
on a portable copy in Windows Sandbox (a clean Windows, gone when it closes, its network off):

    first start   the launcher (Thoron.exe) starts the copy, which makes its profile; it is closed as a person
                  closes it, and thoron-profile-check takes the profile's snapshot
    marker        `Application\Update\pending-snapshot` is written as the updater writes it, holding an older
                  major version (<major - 1>.0.0.0 of the version `Application\current` names)
    other folder  the same version is started with another --user-data-dir: the marker must stay, and no
                  snapshot is taken (only the copy's own profile folder is the copy's)
    own start     the launcher starts the copy again: `Snapshots\before-<version>` beside `User Data` holds
                  `snapshot.json`, the marker is gone (no `pending-snapshot.try` left either), `update.log` has
                  `snapshot_taken`, and thoron-profile-check finds the profile 1:1

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside and thoron-profile-check from --tools
(by default the folder of this program). --portable is the new build's portable package, its .zip or its
unpacked folder (the folder that holds Thoron.exe, or one above it).

    thoron-qa-sandbox sandbox-start-snapshot-check --portable <portable .zip or folder> --work <scratch dir>
        [--timeout <s>] [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "start-snapshot-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The programs the check copies into the Sandbox, with their cargo packages.
pub const PROGRAMS: [(&str, &str); 2] = [
    (INSIDE_PROGRAM, "thoron-qa-sandbox"),
    ("thoron-profile-check", "thoron-qa-checks"),
];
/// The other profile folder of the start that must leave the marker alone (no space in it: it is one argument).
pub const OTHER_FOLDER: &str = "other-profile";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}

/// The version the marker names: the major version before the running one's (`<major - 1>.0.0.0`). None for a
/// version that is not four numbers or has major version 0.
pub fn older_major(running: &str) -> Option<String> {
    let parts: Vec<&str> = running.split('.').collect();
    if parts.len() != 4
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let major: u64 = parts[0].parse().ok()?;
    (major > 0).then(|| format!("{}.0.0.0", major - 1))
}

/// The snapshot's folder name, as the rollback looks for it.
pub fn label(running: &str) -> String {
    format!("before-{running}")
}

/// `start-snapshot-logon`, what the Sandbox runs at logon: the steps of [`DOC`], each written to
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

fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let temp = system.env("TEMP");
    if temp.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    uc::mark(system, r, "unpack");
    let root = uc::unpack(system, "portable", &logon::join(&temp, "snapshot-test"), "Thoron.exe")?;
    let launcher = logon::join(&root, "Thoron.exe");
    let data = logon::join(&root, "User Data");
    let versions = uc::current(system, &root);
    let running = versions
        .first()
        .cloned()
        .ok_or("the package's Application\\current names no version")?;
    let before = older_major(&running).ok_or_else(|| format!("{running} has no major version before it"))?;
    r.set("running", Ps::Str(running.clone()));
    r.set("before", Ps::Str(before.clone()));
    let update = uc::update_folder(&root);
    let marker = logon::join(&update, "pending-snapshot");
    let snapshot = logon::join(&logon::join(&root, "Snapshots"), &label(&running));

    uc::mark(system, r, "first start");
    uc::start(system, &launcher, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    let closed = uc::close_browser(system);
    r.set(
        "first",
        Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            (
                "profile_made",
                Ps::Bool(system.exists(&logon::join(&data, "Local State"))),
            ),
            ("snapshot", uc::profile_snapshot(system, &data, "before")?),
        ]),
    );

    uc::mark(system, r, "marker");
    if let Err(e) = system.make_dirs(&update) {
        return Err(logon::system_message(&e));
    }
    // as WritePendingSnapshot writes it: the version alone, no end of line
    system
        .write_bytes(&marker, before.as_bytes())
        .map_err(|e| logon::system_message(&e))?;
    r.set("marker_written", Ps::Bool(system.exists(&marker)));

    uc::mark(system, r, "other folder");
    let other = logon::join(&temp, OTHER_FOLDER);
    let browser = logon::join(&root, &format!(r"Application\{running}\thoron.exe"));
    let mut flags = vec![format!("--user-data-dir={other}")];
    flags.extend(uc::quiet_flags());
    uc::start(system, &browser, &flags)?;
    let window = uc::wait_window(system, 90);
    let used = system
        .command_lines("thoron.exe")
        .iter()
        .any(|(_, line)| line.to_lowercase().contains(&other.to_lowercase()));
    system.sleep(10_000);
    let closed = uc::close_browser(system);
    r.set(
        "other",
        Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            ("folder_used", Ps::Bool(used)),
            ("marker_kept", Ps::Bool(system.exists(&marker))),
            ("snapshot_taken", Ps::Bool(system.exists(&snapshot))),
        ]),
    );

    uc::mark(system, r, "own start");
    uc::start(system, &launcher, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(15_000);
    let closed = uc::close_browser(system);
    let events = uc::read_log(system, &root);
    r.set(
        "own",
        Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
            ("snapshot_folder", Ps::Bool(system.exists(&snapshot))),
            (
                "snapshot_record",
                Ps::Bool(system.exists(&logon::join(&snapshot, "snapshot.json"))),
            ),
            ("marker_left", Ps::Bool(system.exists(&marker))),
            (
                "try_left",
                Ps::Bool(system.exists(&logon::join(&update, "pending-snapshot.try"))),
            ),
            ("events", uc::ps_list(&events)),
        ]),
    );

    uc::mark(system, r, "profile");
    let after = uc::profile_snapshot(system, &data, "after")?;
    let (code, said) = uc::profile_compare(system, "before", "after")?;
    r.set(
        "profile",
        Ps::ordered([("snapshot", after), ("compare_exit", code), ("compare", Ps::Str(said))]),
    );
    Ok(())
}

/// What the run found wrong.
pub fn problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the run stopped: {}", py::str_of(r.get("error"))));
    }
    let running = py::str_of(r.get("running"));
    let mut need = |ok: bool, text: String| {
        if !ok {
            out.push(text);
        }
    };
    need(
        uc::yes(r, "first", "window"),
        "first start: no window of the browser".into(),
    );
    need(
        uc::yes(r, "first", "profile_made"),
        "first start: the profile has no Local State".into(),
    );
    need(
        uc::text(r, "first", "snapshot") == "0",
        format!(
            "first start: thoron-profile-check snapshot ended with {}",
            py::repr_of(uc::field(r, "first", "snapshot"))
        ),
    );
    need(
        py::truthy_of(r.get("marker_written")),
        "marker: pending-snapshot could not be written".into(),
    );
    need(
        uc::yes(r, "other", "window"),
        "other folder: no window of the browser".into(),
    );
    need(
        uc::yes(r, "other", "folder_used"),
        "other folder: the browser did not run with the other --user-data-dir".into(),
    );
    need(
        uc::yes(r, "other", "marker_kept"),
        "other folder: a start with another profile folder took the marker".into(),
    );
    need(
        !uc::yes(r, "other", "snapshot_taken"),
        "other folder: a start with another profile folder took a snapshot".into(),
    );
    need(
        uc::yes(r, "own", "window"),
        "own start: no window of the browser".into(),
    );
    need(
        uc::yes(r, "own", "snapshot_folder"),
        format!("own start: no Snapshots\\{} beside User Data", label(&running)),
    );
    need(
        uc::yes(r, "own", "snapshot_record"),
        "own start: the snapshot has no snapshot.json".into(),
    );
    need(
        !uc::yes(r, "own", "marker_left"),
        "own start: pending-snapshot is still there".into(),
    );
    need(
        !uc::yes(r, "own", "try_left"),
        "own start: pending-snapshot.try is still there".into(),
    );
    let events = uc::texts(r, "own", "events");
    need(
        events.iter().any(|e| e == "snapshot_taken"),
        format!("own start: update.log has no snapshot_taken ({})", events.join(", ")),
    );
    need(
        uc::text(r, "profile", "compare_exit") == "0",
        format!(
            "profile: thoron-profile-check found a difference: {}",
            uc::text(r, "profile", "compare").trim()
        ),
    );
    out
}

/// The Sandbox's input in `work`: the package under `in`, the programs inside (from `tools`) under in\tools.
/// ValueError, before anything is deleted, when `tools` lacks a program, `work` holds more than this check writes
/// there, or the package is neither a folder nor a .zip.
pub fn prepare(work: &Path, portable: &Path, tools: &Path) -> Result<()> {
    if !portable.exists() {
        return Err(Error::Value(format!("--portable {} is not there", portable.display())));
    }
    uc::prepare_work(work, tools, &PROGRAMS)?;
    uc::bring_in(portable, work, "--portable", "portable")
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-start-snapshot-check";
    let opts = [
        Opt::new("--portable", Kind::Text)
            .required()
            .help("the new build's portable package: its .zip or its folder"),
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
    let timeout = a.float("--timeout").unwrap_or(1800.0);
    let mut refused = uc::sandbox_refusal(hooks);
    if refused.is_none() {
        match prepare(&work, &resolve("--portable"), &shared::tools_folder(&a)) {
            Ok(()) => {}
            Err(Error::Value(text)) => refused = Some(text),
            Err(e) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    if let Some(why) = refused {
        let _ = writeln!(out, "START SNAPSHOT CHECK: refused ({why})");
        return 2;
    }
    let found = uc::run(hooks, &work, "start-snapshot.wsb", &wsb(&work), timeout);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "START SNAPSHOT CHECK: NOT FINISHED ({})",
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
        "START SNAPSHOT CHECK ({}, marker {}): {words}",
        py::str_of(found.get("running")),
        py::str_of(found.get("before"))
    );
    code
}
