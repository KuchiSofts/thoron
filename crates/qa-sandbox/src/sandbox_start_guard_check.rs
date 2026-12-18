// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-start-guard-check`: a new version that crashes at start is not kept, on a portable
//! copy in a clean Windows (ROADMAP P3.30). Its whole description is [`DOC`], its help.
//!
//! What the Sandbox runs at logon is [`logon`], the command `start-guard-logon` of `thoron-qa-sandbox-inside`.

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
pub const DOC: &str = r#"A new version that crashes at start is not kept (ROADMAP P3.30). Windows only.

At each start of a version that has not yet started well, the browser of a portable copy writes the record
`start-guard` in its update folder (`Application\Update`); its first idle moment marks the version good. A start
left "starting" counts as crashed only when the crash handler wrote a report (`User Data\Crashpad\reports\*.dmp`)
since it began; after three crashed starts in a row the copy writes `passed-over`, switches `current` back to the
version before and starts it (components/thoron_update/start_guard.h). In Windows Sandbox (a clean Windows, gone
when it closes, its network off) each case gets a fresh copy of the package:

    crash   the new version's folder is replaced by --crashing; the launcher (Thoron.exe) starts it three
            times, each start must leave one more crash report; the fourth start falls back: `current` names
            the old version first, `passed-over` names the new one, a window of the old version comes up,
            and update.log shows start_crashed three times, then start_fell_back
    kill    the good new version started three times, each ended with `taskkill /f` while `start-guard`
            says "starting" (before its first idle moment), then once more: it stays on the new version,
            nothing is passed over, and update.log shows start_ended_outside three times and no crash
    close   the good new version started three times, each window closed as a person closes it as soon as
            it is there: it stays on the new version and nothing is passed over (a NOTE says so when every
            start had already passed its first idle moment, so that none logged start_ended)

--portable is a portable package (its .zip or its folder) whose `Application\current` names the new version
first and the good previous one second, each with its folder. A package with the new version only can be given
with --previous, the package of the version before: its version folder is put beside the new one and `current`
names both, as the updater leaves a copy after an update (P3.12).

--crashing is the new version's folder (the folder that holds thoron.exe, as a folder or a .zip) of a build made
to crash at start. It must have the new version's number, and it must crash in the browser process after
`PostBrowserStart` and before the first idle moment, after the record was written (`GuardStart`), through the
crash handler so that a report is written: not a fast-fail (/GS, CFG, a damaged heap), which a portable copy
does not report, and not on a copy locked with a passphrase, which has no crash handler.

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside from --tools (by default the folder of
this program).

    thoron-qa-sandbox sandbox-start-guard-check --portable <portable .zip or folder> [--previous <.zip or folder>]
        --crashing <version folder or .zip> --work <scratch dir> [--timeout <s>] [--tools <folder>]
Exit status 0 only when every case passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "start-guard-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The cases, each on a fresh copy.
pub const CASES: [&str; 3] = ["crash", "kill", "close"];
/// The starts of each case before the one that is looked at.
pub const STARTS: usize = 3;
/// How long the check polls `start-guard` for a start's record, in milliseconds.
pub const POLL: u64 = 100;

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}

/// A build version's four numbers; None for anything else.
pub fn version_numbers(text: &str) -> Option<[u64; 4]> {
    let parts: Vec<u64> = text
        .split('.')
        .map(|p| {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                None
            } else {
                p.parse().ok()
            }
        })
        .collect::<Option<_>>()?;
    parts.try_into().ok()
}

/// Whether `start-guard` says a start of `version` is under way (`<version> <crashed> starting <mark>`).
pub fn says_starting(record: &str, version: &str) -> bool {
    let parts: Vec<&str> = record.split_whitespace().collect();
    parts.len() == 4 && parts[0] == version && parts[2] == "starting"
}

/// The start guard's own events of an `update.log`, in order.
pub fn guard_events(events: &[String]) -> Vec<String> {
    events.iter().filter(|e| e.starts_with("start_")).cloned().collect()
}

/// `start-guard-logon`, what the Sandbox runs at logon: the cases of [`DOC`], each written to out\results.json
/// as it is reached; a step that cannot go on ends the steps with its reason as `error`; then the PC is shut
/// down. Anywhere but in Windows Sandbox it stops at once.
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

/// A fresh copy of the package in `base\<case>`, with the version before put in from --previous when it was
/// given: its root.
fn fresh_copy(system: &dyn System, base: &str, case: &str) -> Step<String> {
    let root = uc::unpack(system, "portable", &logon::join(base, case), "Thoron.exe")?;
    let previous = logon::inside_path(&["in", "previous"]);
    if system.exists(&format!("{previous}.zip")) || system.exists(&previous) {
        let from = uc::unpack(
            system,
            "previous",
            &logon::join(base, &format!("previous-{case}")),
            "Thoron.exe",
        )?;
        let old = uc::current(system, &from)
            .into_iter()
            .next()
            .ok_or("--previous: its Application\\current names no version")?;
        let new = uc::current(system, &root)
            .into_iter()
            .next()
            .ok_or("--portable: its Application\\current names no version")?;
        let folder = |r: &str| logon::join(r, &format!(r"Application\{old}"));
        // Copy-Item -Recurse into a folder that is there would put it one level down
        system.remove_tree(&folder(&root));
        system
            .copy_tree(&folder(&from), &folder(&root))
            .map_err(|e| logon::system_message(&e))?;
        system
            .write_bytes(
                &logon::join(&root, r"Application\current"),
                format!("{new}\n{old}\n").as_bytes(),
            )
            .map_err(|e| logon::system_message(&e))?;
    }
    Ok(root)
}

/// The versions of a copy: the new one and the one before. Err: `current` does not name a newer version first
/// and an older one with its browser second.
fn versions(system: &dyn System, root: &str) -> Step<(String, String)> {
    let named = uc::current(system, root);
    let (Some(new), Some(old)) = (named.first(), named.get(1)) else {
        return Err(format!(
            "Application\\current names {} version(s), not the new one and the one before",
            named.len()
        ));
    };
    match (version_numbers(new), version_numbers(old)) {
        (Some(n), Some(o)) if o < n => {}
        _ => {
            return Err(format!(
                "Application\\current names {new} then {old}, not a newer one first"
            ))
        }
    }
    if !system.exists(&logon::join(root, &format!(r"Application\{old}\thoron.exe"))) {
        return Err(format!("the version before, {old}, has no thoron.exe"));
    }
    Ok((new.clone(), old.clone()))
}

/// What the copy says after a case: `current`, `passed-over`, the versions running, update.log's guard events.
fn state(system: &dyn System, root: &str, window: bool) -> Vec<(&'static str, Ps)> {
    vec![
        ("window", Ps::Bool(window)),
        ("current", uc::ps_list(&uc::current(system, root))),
        ("passed_over", Ps::Str(uc::update_file(system, root, "passed-over"))),
        ("running", uc::ps_list(&uc::running_versions(system, root))),
        ("events", uc::ps_list(&guard_events(&uc::read_log(system, root)))),
    ]
}

fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let temp = system.env("TEMP");
    if temp.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let base = logon::join(&temp, "guard-test");
    uc::mark(system, r, "unpack");
    let mut roots = Vec::new();
    for case in CASES {
        // the long form: %TEMP% may hold the account's short name, and the processes' paths are long
        let root = fresh_copy(system, &base, case)?;
        roots.push(system.long_path(&root));
    }
    let (new, old) = versions(system, &roots[0])?;
    r.set("new", Ps::Str(new.clone()));
    r.set("old", Ps::Str(old.clone()));

    uc::mark(system, r, "crash");
    let crashing = uc::unpack(system, "crashing", &logon::join(&base, "crashing-build"), "thoron.exe")?;
    match system.file_version(&logon::join(&crashing, "thoron.exe")) {
        Some(v) if v == new => {}
        Some(v) => return Err(format!("the crashing build is {v}, not the new version {new}")),
        None => return Err("the crashing build's thoron.exe has no version".into()),
    }
    let root = &roots[0];
    let folder = logon::join(root, &format!(r"Application\{new}"));
    system.remove_tree(&folder);
    system
        .copy_tree(&crashing, &folder)
        .map_err(|e| logon::system_message(&e))?;
    let reports = logon::join(root, r"User Data\Crashpad\reports");
    let launcher = logon::join(root, "Thoron.exe");
    let mut crashes = Vec::new();
    for _ in 0..STARTS {
        let before = uc::crash_reports(system, &reports);
        uc::start(system, &launcher, &uc::quiet_flags())?;
        let end = system.now_ms() + 120_000;
        while (uc::crash_reports(system, &reports) <= before || system.running("thoron")) && system.now_ms() < end {
            system.sleep(1000);
        }
        let reported = uc::crash_reports(system, &reports) > before;
        let ended = !system.running("thoron");
        system.kill_named("thoron");
        system.sleep(2000);
        crashes.push(Ps::ordered([
            ("report", Ps::Bool(reported)),
            ("ended", Ps::Bool(ended)),
        ]));
    }
    uc::start(system, &launcher, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 120);
    system.sleep(10_000);
    let mut found = state(system, root, window);
    uc::close_browser(system);
    found.insert(0, ("starts", Ps::List(crashes)));
    r.set("crash", Ps::ordered(found));

    uc::mark(system, r, "kill");
    let root = &roots[1];
    let launcher = logon::join(root, "Thoron.exe");
    let mut kills = Vec::new();
    for _ in 0..STARTS {
        let record = uc::update_file(system, root, "start-guard");
        let lines = uc::read_log(system, root).len();
        uc::start(system, &launcher, &uc::quiet_flags())?;
        let end = system.now_ms() + 60_000;
        let mut starting = false;
        while system.now_ms() < end {
            let now = uc::update_file(system, root, "start-guard");
            if says_starting(&now, &new) && (now != record || uc::read_log(system, root).len() > lines) {
                starting = true;
                break;
            }
            system.sleep(POLL);
        }
        // ended from outside, as `taskkill /f` ends a program: no crash report, no ordinary end
        if let Err(e) = system.run_quiet("taskkill.exe", &["/f", "/im", "thoron.exe"]) {
            return Err(logon::not_run("taskkill.exe", &e));
        }
        let still = uc::update_file(system, root, "start-guard");
        uc::wait_gone(system, 30);
        system.kill_named("thoron");
        system.sleep(2000);
        kills.push(Ps::ordered([(
            "killed_starting",
            Ps::Bool(starting && says_starting(&still, &new)),
        )]));
    }
    uc::start(system, &launcher, &uc::quiet_flags())?;
    let window = uc::wait_window(system, 90);
    system.sleep(10_000);
    let mut found = state(system, root, window);
    uc::close_browser(system);
    found.insert(0, ("starts", Ps::List(kills)));
    r.set("kill", Ps::ordered(found));

    uc::mark(system, r, "close");
    let root = &roots[2];
    let launcher = logon::join(root, "Thoron.exe");
    let mut closes = Vec::new();
    for _ in 0..STARTS {
        uc::start(system, &launcher, &uc::quiet_flags())?;
        // closed as soon as its window is there, so that some starts end before their first idle moment
        let end = system.now_ms() + 90_000;
        while system.main_windows("thoron").is_empty() && system.now_ms() < end {
            system.sleep(POLL);
        }
        let window = !system.main_windows("thoron").is_empty();
        let closed = uc::close_browser(system);
        closes.push(Ps::ordered([
            ("window", Ps::Bool(window)),
            ("closed", Ps::Bool(closed)),
        ]));
    }
    let mut found = state(system, root, true);
    found.remove(0);
    found.insert(0, ("starts", Ps::List(closes)));
    r.set("close", Ps::ordered(found));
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

/// What the run found wrong.
pub fn problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the run stopped: {}", py::str_of(r.get("error"))));
    }
    let new = py::str_of(r.get("new"));
    let old = py::str_of(r.get("old"));
    let crashed = |events: &[String], name: &str| events.iter().filter(|e| *e == name).count();

    // crash
    let crash = starts(r, "crash");
    if crash.len() != STARTS {
        out.push(format!("crash: {} of {STARTS} starts were made", crash.len()));
    }
    for (i, start) in crash.iter().enumerate() {
        if !start_yes(start, "report") {
            out.push(format!("crash: start {} left no new crash report", i + 1));
        }
    }
    let current = uc::texts(r, "crash", "current");
    if current.first() != Some(&old) {
        out.push(format!(
            "crash: current names {}, not the version before ({old}) first",
            current.join(", ")
        ));
    }
    if uc::text(r, "crash", "passed_over") != new {
        out.push(format!(
            "crash: passed-over is {:?}, not the new version ({new})",
            uc::text(r, "crash", "passed_over")
        ));
    }
    if !uc::yes(r, "crash", "window") {
        out.push("crash: no window came up after the fourth start".into());
    }
    let running = uc::texts(r, "crash", "running");
    if !running.contains(&old) || running.contains(&new) {
        out.push(format!(
            "crash: the browser runs {}, not the version before ({old}) alone",
            running.join(", ")
        ));
    }
    let events = uc::texts(r, "crash", "events");
    let want = ["start_crashed", "start_crashed", "start_crashed", "start_fell_back"];
    if events.len() < want.len() || events[..want.len()] != want {
        out.push(format!(
            "crash: update.log shows {}, not start_crashed three times then start_fell_back",
            events.join(", ")
        ));
    }

    // kill
    let kill = starts(r, "kill");
    if kill.len() != STARTS {
        out.push(format!("kill: {} of {STARTS} starts were made", kill.len()));
    }
    for (i, start) in kill.iter().enumerate() {
        if !start_yes(start, "killed_starting") {
            out.push(format!(
                "kill: start {} was not ended while start-guard said starting (not proven)",
                i + 1
            ));
        }
    }
    // close
    let close = starts(r, "close");
    if close.len() != STARTS {
        out.push(format!("close: {} of {STARTS} starts were made", close.len()));
    }
    for (i, start) in close.iter().enumerate() {
        if !start_yes(start, "window") {
            out.push(format!("close: start {} showed no window", i + 1));
        } else if !start_yes(start, "closed") {
            out.push(format!("close: start {} did not end when its window was closed", i + 1));
        }
    }
    for case in ["kill", "close"] {
        let current = uc::texts(r, case, "current");
        if current.first() != Some(&new) {
            out.push(format!(
                "{case}: current names {}, not the new version ({new}) first",
                current.join(", ")
            ));
        }
        let passed = uc::text(r, case, "passed_over");
        if !passed.is_empty() {
            out.push(format!("{case}: {passed} was passed over"));
        }
        let events = uc::texts(r, case, "events");
        for bad in ["start_crashed", "start_fell_back", "start_fall_back_failed"] {
            if crashed(&events, bad) > 0 {
                out.push(format!("{case}: update.log shows {bad}"));
            }
        }
        if case == "kill" {
            if !uc::yes(r, case, "window") {
                out.push("kill: no window came up after the fourth start".into());
            }
            let outside = crashed(&events, "start_ended_outside");
            if outside != STARTS {
                out.push(format!(
                    "kill: update.log shows start_ended_outside {outside} time(s), not {STARTS}"
                ));
            }
        } else if crashed(&events, "start_ended_outside") > 0 {
            out.push("close: update.log shows start_ended_outside".into());
        }
    }
    out
}

/// What the run leaves unproven without being wrong: a close case where every start had passed its first idle
/// moment (no `start_ended`) shows only that good starts stay.
pub fn notes(r: &Results) -> Vec<String> {
    let events = uc::texts(r, "close", "events");
    if r.get("close").is_some() && !events.iter().any(|e| e == "start_ended") {
        vec!["close: no start was closed before its first idle moment (no start_ended in update.log)".into()]
    } else {
        Vec::new()
    }
}

/// The Sandbox's input in `work`: the packages under `in`, the program inside (from `tools`) under in\tools.
/// ValueError, before anything is deleted, when an input is not there or is neither a folder nor a .zip, `tools`
/// lacks the program, or `work` holds more than this check writes there.
pub fn prepare(work: &Path, portable: &Path, previous: Option<&Path>, crashing: &Path, tools: &Path) -> Result<()> {
    for (option, path) in [
        ("--portable", Some(portable)),
        ("--previous", previous),
        ("--crashing", Some(crashing)),
    ] {
        if let Some(path) = path.filter(|p| !p.exists()) {
            return Err(Error::Value(format!("{option} {} is not there", path.display())));
        }
    }
    uc::prepare_work(work, tools, &PROGRAMS)?;
    uc::bring_in(portable, work, "--portable", "portable")?;
    if let Some(previous) = previous {
        uc::bring_in(previous, work, "--previous", "previous")?;
    }
    uc::bring_in(crashing, work, "--crashing", "crashing")
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-start-guard-check";
    let opts = [
        Opt::new("--portable", Kind::Text)
            .required()
            .help("a portable package (.zip or folder) with the new version and the one before"),
        Opt::new("--previous", Kind::Text)
            .help("the package of the version before, when --portable has only the new one"),
        Opt::new("--crashing", Kind::Text)
            .required()
            .help("the version folder (or .zip) of a build of the new version made to crash at start"),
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
    let previous = a.get("--previous").map(|_| resolve("--previous"));
    let timeout = a.float("--timeout").unwrap_or(3600.0);
    let mut refused = uc::sandbox_refusal(hooks);
    if refused.is_none() {
        match prepare(
            &work,
            &resolve("--portable"),
            previous.as_deref(),
            &resolve("--crashing"),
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
        let _ = writeln!(out, "START GUARD CHECK: refused ({why})");
        return 2;
    }
    let found = uc::run(hooks, &work, "start-guard.wsb", &wsb(&work), timeout);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "START GUARD CHECK: NOT FINISHED ({})",
            py::str_of(found.get("error"))
        );
        return 1;
    }
    let issues = problems(&found);
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    for note in notes(&found) {
        let _ = writeln!(out, "NOTE  {note}");
    }
    let (words, code) = uc::verdict(&issues);
    let _ = writeln!(
        out,
        "START GUARD CHECK ({} back to {}): {words}",
        py::str_of(found.get("new")),
        py::str_of(found.get("old"))
    );
    code
}
