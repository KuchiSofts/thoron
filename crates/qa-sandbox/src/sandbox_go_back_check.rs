// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-go-back-check`: the About page's "Go back to Thoron <version>" on a portable copy in
//! a clean Windows (ROADMAP P3.27). Its whole description is [`DOC`], its help.
//!
//! What the Sandbox runs at logon is [`logon`], the command `go-back-logon` of
//! `thoron-qa-sandbox-inside`; the page is pressed by `go-back-drive`, the same program's command for
//! [`thoron_qa::way_back_page::main`].

use std::io::{self, Write};
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};
use thoron_qa::way_back_page::{self, Act, Expected, Left};

use crate::logon::{self, Start, System};
use crate::sandbox_browser_update_check::{drive_found, start_thoron_at, DEVTOOLS};
use crate::sandbox_profile_question_check::{self as pq, mark_after_update};
use crate::sandbox_start_guard_check::version_numbers;
use crate::sandbox_start_snapshot_check::label;
use crate::shared::{self, Inside, INSIDE_PROGRAM};
use crate::update_checks::{self as uc, Hooks, Step};

/// The docstring: the help of the command.
pub const DOC: &str = r#"A portable copy's way back from its About page (ROADMAP P3.27). Windows only.

A portable copy keeps the version before its current one in its folder. The About page offers "Go back to Thoron
<old>": a warning, then the browser restarts and that start goes back. When the two versions have different
Chromium major versions, the profile is put back from the snapshot taken before the update, or, when no snapshot
verifies, kept after a second warning. On a portable copy in Windows Sandbox (a clean Windows, gone when it closes,
its network off) each case gets a fresh copy of --portable with the version folder of --previous beside it:

    go-back    one major version: the warning is confirmed; the old version runs alone, `current` names it
               first, `passed-over` names the new one, the profile keeps the newer `Bookmarks` and marker, and
               update.log has went_back_as_asked reason=keep
    put-back   two major versions: the warning is confirmed; the snapshot's `Bookmarks` and `Local State` are
               put back, `current` names the old version first, `passed-over` names the new one, and update.log
               has went_back_as_asked reason=put_back and local_state_put_back
    damaged    two major versions: one byte is added to the snapshot's `Default\Bookmarks`, so it no longer
               verifies; the second warning is confirmed and the profile is kept
    no-copy    two major versions: the snapshot's folder is removed; the second warning is confirmed and the
               profile is kept
    called-off both: the warning is confirmed, a page asks whether to leave it and the answer is to stay; then
               the browser is started again for another reason, still in the new version, with nothing passed over

--portable is the portable package (its .zip or its folder) of the new version, a build that has this way back, and
--previous the one of the version before: of the same Chromium major version (go-back and called-off run), or of a
lower one (the other four run). A run of each proves the whole. The check refuses to start while a Windows Sandbox
already runs, and deletes --work only when it holds nothing but what it writes there itself (in, out and a .wsb file).

Look at the pictures of the page in --work's out folder: drive-<case>-page.png, -warning.png and -second-warning.png.

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside from --tools (by default the folder of this
program).

    thoron-qa-sandbox sandbox-go-back-check --portable <portable .zip or folder> --previous <.zip or folder>
        --work <scratch dir> [--timeout <s>] [--tools <folder>]
Exit status 0 only when every case passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "go-back-logon";
/// The command that presses the About page in a second process of this program.
pub const DRIVE: &str = "go-back-drive";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main), (DRIVE, drive_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The cases of a pair of one major version.
pub const ONE_MAJOR: [&str; 2] = ["go-back", "called-off"];
/// The cases of a pair whose new version has a higher major version.
pub const HIGHER_MAJOR: [&str; 4] = ["put-back", "damaged", "no-copy", "called-off"];

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}

/// `go-back-logon`, what the Sandbox runs at logon: the cases of [`DOC`], each written to out\results.json as it is
/// reached; a step that cannot go on ends the steps with its reason as `error`; then the PC is shut down. Anywhere
/// but in Windows Sandbox it stops at once.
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

/// `go-back-drive <act> <port> <file>`: the page pressed, in a process of its own. Only in Windows Sandbox: it takes
/// the copy behind the port back to its older version.
fn drive_main(args: &[String]) -> u8 {
    logon::outside_sandbox(&logon::Real::default(), &mut io::stdout()).unwrap_or_else(|| way_back_page::main(args))
}

/// Whether `new` has a higher Chromium major version than `old` (false: the same one); None for any other pair.
fn new_major(new: &str, old: &str) -> Option<bool> {
    let (new, old) = (version_numbers(new)?[0], version_numbers(old)?[0]);
    (new >= old).then_some(new > old)
}

/// What the drive does on the page in `case`.
fn act_of(case: &str) -> &'static str {
    match case {
        "go-back" | "put-back" => "go-back",
        "damaged" | "no-copy" => "go-back-anyway",
        _ => "called-off",
    }
}

/// The page driven with `act`, ten minutes at most; what it saw goes to `drive-<case>.json`.
pub(crate) fn drive_page(system: &dyn System, case: &str, act: &str) -> Step<()> {
    let file = uc::out_path(&format!("drive-{case}.json"));
    let how = Start {
        no_new_window: true,
        stderr: Some(uc::out_path(&format!("drive-{case}-err.txt"))),
        ..Start::default()
    };
    let args = [
        DRIVE.to_string(),
        act.to_string(),
        DEVTOOLS.to_string(),
        format!("\"{file}\""),
    ];
    logon::trace(system, &logon::inside_path(&["out"]), &format!("drive {case}"));
    let p = system
        .start(&logon::inside_program(), &args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    if !system.wait(p, Some(600_000)) {
        system.kill(p);
    }
    Ok(())
}

/// One case on a fresh copy: the old version makes the profile, the new one starts once (across a major version it
/// takes the snapshot then), what the person does after the update is written, the page is driven, and what became of
/// the copy is read.
fn one_case(system: &dyn System, base: &str, case: &str, new: &str, old: &str, major: bool) -> Step<Ps> {
    let (root, _, _) = pq::fresh_copy(system, base, case)?;
    let root = system.long_path(&root);
    let first_window = pq::updated(system, &root, new, old, major)?;

    let launcher = logon::join(&root, "Thoron.exe");
    uc::start(system, &launcher, &uc::quiet_flags())?;
    let second_window = uc::wait_window(system, 90);
    system.sleep(20_000);
    uc::close_browser(system);
    let snapshot_folder = logon::join(&root, &format!(r"Snapshots\{}", label(new)));
    let snapshot = system.exists(&logon::join(&snapshot_folder, "snapshot.json"));

    mark_after_update(system, &logon::join(&root, "User Data"))?;

    match case {
        "damaged" => {
            let snapshot_bookmarks = logon::join(&snapshot_folder, r"Default\Bookmarks");
            let mut bytes = system
                .read(&snapshot_bookmarks)
                .map_err(|e| logon::system_message(&e))?;
            bytes.push(b' ');
            system
                .write_bytes(&snapshot_bookmarks, &bytes)
                .map_err(|e| logon::system_message(&e))?;
        }
        "no-copy" => system.remove_tree(&snapshot_folder),
        _ => {}
    }

    let mut flags = uc::quiet_flags();
    flags.push("--lang=en-US".into());
    flags.push(format!("--remote-debugging-port={DEVTOOLS}"));
    let devtools = start_thoron_at(system, &launcher, &flags, DEVTOOLS)?;

    drive_page(system, case, act_of(case))?;
    let mut fields = vec![
        ("first_window", Ps::Bool(first_window)),
        ("second_window", Ps::Bool(second_window)),
        ("snapshot", Ps::Bool(snapshot)),
        ("devtools", Ps::Bool(devtools)),
        ("page", drive_found(system, case).unwrap_or(Ps::Null)),
        ("current", uc::ps_list(&uc::current(system, &root))),
        ("passed_over", pq::passed_over(system, &root)),
        ("running", uc::ps_list(&uc::running_versions(system, &root))),
        (
            "log",
            logon::read_text(system, &logon::join(&uc::update_folder(&root), "update.log")).map_or(Ps::Null, Ps::Str),
        ),
    ];
    fields.extend(pq::profile(system, &root));
    Ok(Ps::ordered(fields))
}

/// The cases of a pair of versions.
fn cases(major: bool) -> &'static [&'static str] {
    if major {
        &HIGHER_MAJOR
    } else {
        &ONE_MAJOR
    }
}

fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let temp = system.env("TEMP");
    if temp.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let base = logon::join(&temp, "go-back-test");
    uc::mark(system, r, "unpack");
    let (_, new, old) = pq::fresh_copy(system, &base, "probe")?;
    r.set("new", Ps::Str(new.clone()));
    r.set("old", Ps::Str(old.clone()));
    let major = new_major(&new, &old).ok_or_else(|| {
        format!(
            "--portable is {new} and --previous {old}, not a version and one before it of the same or a lower major"
        )
    })?;
    let mut ran = Vec::new();
    for case in cases(major) {
        ran.push(Ps::from(*case));
        r.set("cases", Ps::List(ran.clone()));
        uc::mark(system, r, case);
        let found = one_case(system, &base, case, &new, &old, major)?;
        r.set(*case, found);
    }
    Ok(())
}

/// What one case found wrong.
fn case_problems(r: &Results, case: &str, new: &str, old: &str, major: bool) -> Vec<String> {
    let mut out = Vec::new();
    for (key, there, what) in [
        (
            "first_window",
            true,
            "no window came up at the old version's first start",
        ),
        (
            "second_window",
            true,
            "no window came up at the new version's first start",
        ),
        ("snapshot", major, "the new version's first start took no snapshot"),
        ("devtools", true, "no page came up in DevTools"),
    ] {
        if there && !uc::yes(r, case, key) {
            out.push(what.to_string());
        }
    }
    let expected = Expected {
        act: Act::named(act_of(case)).unwrap_or(Act::CalledOff),
        new,
        old,
        major,
        no_copy: case == "no-copy",
    };
    match uc::field(r, case, "page") {
        None | Some(Value::Null) => out.push("the page's run wrote nothing".into()),
        Some(page) => out.extend(way_back_page::problems(page, &expected)),
    }

    let text = |key: &str| uc::field(r, case, key).and_then(Value::as_str).map(str::to_string);
    let left = Left {
        current: uc::texts(r, case, "current"),
        running: uc::texts(r, case, "running"),
        passed_over: text("passed_over"),
        log: text("log"),
        bookmarks: text("bookmarks"),
        local_state: text("local_state"),
    };
    out.extend(way_back_page::copy_problems(&left, &expected));
    out
}

/// What the run found wrong.
pub fn problems(r: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the run stopped: {}", py::str_of(r.get("error"))));
    }
    let (new, old) = (py::str_of(r.get("new")), py::str_of(r.get("old")));
    let Some(major) = new_major(&new, &old) else {
        out.push(format!("{new:?} and {old:?} are no pair of versions this check knows"));
        return out;
    };
    let ran: Vec<String> = r
        .get("cases")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(py::str)
        .collect();
    if ran != cases(major) {
        out.push(format!("the cases {ran:?} ran, not {:?}", cases(major)));
    }
    for case in cases(major) {
        out.extend(
            case_problems(r, case, &new, &old, major)
                .iter()
                .map(|what| format!("{case}: {what}")),
        );
    }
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
    let command = "sandbox-go-back-check";
    let opts = [
        Opt::new("--portable", Kind::Text)
            .required()
            .help("the portable package (.zip or folder) of the new version, a build that has this way back"),
        Opt::new("--previous", Kind::Text)
            .required()
            .help("the portable package (.zip or folder) of the version before"),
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
        let _ = writeln!(out, "GO BACK CHECK: refused ({why})");
        return 2;
    }
    let found = uc::run(hooks, &work, "go-back.wsb", &wsb(&work), timeout);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(out, "GO BACK CHECK: NOT FINISHED ({})", py::str_of(found.get("error")));
        return 1;
    }
    let issues = problems(&found);
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let (words, code) = uc::verdict(&issues);
    let _ = writeln!(
        out,
        "GO BACK CHECK ({} back to {}): {words}",
        py::str_of(found.get("new")),
        py::str_of(found.get("old"))
    );
    code
}
