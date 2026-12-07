// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_portable_drive_check.py: the portable package on drives formatted as USB drives are, exFAT
//! and FAT32, in Windows Sandbox (ROADMAP P2.8, P3.12). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-portable-drive-check`.
//!
//! Inside the Sandbox the checks that ran there with Python (portable_check.py, portable_update_check.py and
//! portable_drive_events.py) are the commands of `thoron-qa-portable`, which the check copies in from `--tools`.
//! What the script run.ps1 did there at logon is now [`logon`], the command `portable-drive-logon` of
//! `thoron-qa-sandbox-inside`, copied in with it.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb as sandbox_wsb, Results};

use crate::logon::{self, Start, System};
use crate::sandbox_portable_passphrase_check::copytree_ignoring;
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The portable package on drives formatted as USB drives are: exFAT and FAT32 (ROADMAP P2.8, P3.12). Windows only.

A USB drive brings its own file system (FAT32 or exFAT: no Windows permissions, no links, coarser times, a
4 GB limit for a file on FAT32) and another drive letter. In Windows Sandbox (a clean Windows, gone when it closes;
its network off; what it starts at logon runs as an administrator) `thoron-qa-sandbox-inside portable-drive-logon`
makes two virtual disks with diskpart, one formatted exFAT and one FAT32, each with a drive letter of its own, and
runs on each, with the scratch folder on that drive:

    portable    thoron-qa-portable portable-check: the package unpacked into folders with spaces, several scripts and
                hard characters, started through its launcher, the profile in the folder, started again, the
                folder moved, nothing left beside it, and the package as the root of a drive letter
    update      thoron-qa-portable portable-update-check: an older portable copy updated by its own updater from the
                release's package, the setting kept, the status, the refusals and the rollback with the profile
                put back byte for byte

and then thoron-qa-portable portable-drive-events on a FAT32 disk of its own: the drive write-protected, and the drive
pulled out while Thoron runs.

A disk counts as made when diskpart ends with 0 and Windows reports the file system asked for on its letter;
diskpart's words are never read (the Sandbox shows the host's Windows language). What runs in the Sandbox at
logon stops at once under any other account. The check refuses to start while a Windows Sandbox already runs
(only one can, and it closes its own at the end), and deletes --work only when that holds nothing but what it
writes there itself (in, out and a .wsb file).

What a virtual disk does not show of a real USB drive: its speed (docs/release/PORTABLE.md, section 4.2).

    py -3 -I tools/qa/sandbox_portable_drive_check.py --chrome-bin <Chrome-bin> --launcher <thoron_launcher.exe>
        --updater <thoron_update.exe> --work <scratch dir> [--tools <folder>]
Exit status 0 only when both checks pass on both drives.
"#;

/// Each drive: its file system and its letter.
pub const DRIVES: [(&str, &str); 2] = [("exfat", "U"), ("fat32", "V")];
/// Each check run on a drive: its name, its command of `thoron-qa-portable`, and the line it ends with when it
/// passes.
pub const CHECKS: [(&str, &str, &str); 2] = [
    ("portable", "portable-check", "PORTABLE CHECK: PASSED"),
    ("update", "portable-update-check", "PORTABLE UPDATE CHECK: PASSED"),
];
/// The program inside the Sandbox that runs the checks of a drive (and its package).
pub const PORTABLE_CHECKS: (&str, &str) = ("thoron-qa-portable", "thoron-qa-portable");

/// What prepare() makes in --work, beside the Sandbox's .wsb file.
pub const OWN: [&str; 2] = ["in", "out"];

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "portable-drive-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check (besides `thoron-qa-portable`).
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The programs the check copies into the Sandbox, with their cargo packages.
pub const PROGRAMS: [(&str, &str); 2] = [PORTABLE_CHECKS, (INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// How long a check of `thoron-qa-portable` may run, in milliseconds.
pub const CHECK_LIMIT: u64 = 2_400_000;

/// `portable-drive-logon`, what the Sandbox runs at logon (run.ps1 was). For each drive of [`DRIVES`] diskpart
/// makes a virtual disk with that file system on its letter, and the checks of [`CHECKS`] run on it; then the
/// write protection and pulling-out events run on a disk of their own. Each step's outcome goes to
/// out\results.json as it comes (the steps' times to out\trace.txt), and the PC is shut down. A step that threw
/// in the script ends them with its message as `error`. Under any other account than the Sandbox's it stops at
/// once, as the script's first line did.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let folder = logon::inside_path(&["out"]);
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    logon::save(system, &logon::join(&folder, "results.json"), &r, 5);
    logon::trace(system, &folder, "done");
    system.stop_computer();
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// The diskpart script that makes the virtual disk of a drive.
pub fn diskpart_script(fs: &str, letter: &str) -> String {
    format!(
        "create vdisk file=C:\\usb-{fs}.vhdx maximum=8000 type=expandable\r\nattach vdisk\r\ncreate partition \
         primary\r\nformat fs={fs} quick label=THORONUSB\r\nassign letter={letter}\r\n"
    )
}

/// The script's `try` block, `r` saved after each step. Err: the message of what threw.
fn steps(system: &dyn System, r: &mut Ps) -> Result<(), String> {
    let input = logon::inside_path(&["in"]);
    let folder = logon::inside_path(&["out"]);
    let results = logon::join(&folder, "results.json");
    let portable = logon::join(&input, &format!(r"tools\{}.exe", PORTABLE_CHECKS.0));
    let parts = |command: &str, work: &str| -> Vec<String> {
        vec![
            command.to_string(),
            "--chrome-bin".into(),
            logon::join(&input, "Chrome-bin"),
            "--launcher".into(),
            logon::join(&input, "thoron_launcher.exe"),
            "--updater".into(),
            logon::join(&input, "thoron_update.exe"),
            "--work".into(),
            work.to_string(),
        ]
    };
    let logged = |name: &str| Start {
        no_new_window: true,
        stdout: Some(logon::join(&folder, &format!("{name}.txt"))),
        stderr: Some(logon::join(&folder, &format!("{name}-err.txt"))),
        cwd: None,
        hidden: false,
    };
    for (fs, letter) in DRIVES {
        let order = format!(r"C:\dp-{fs}.txt");
        if let Err(e) = logon::set_content_ascii(system, &order, &diskpart_script(fs, letter)) {
            eprintln!("Set-Content : {}", logon::system_message(&e));
        }
        let code = system
            .run_quiet("diskpart", &["/s", &order])
            .map_err(|e| logon::not_run("diskpart", &e))?;
        r.set(format!("{fs}_disk"), Ps::Str(code.to_string()));
        // the file system Windows reports for the letter (GetVolumeInformation), never diskpart's words: those are
        // in Windows' language
        let made = system.drive_format(letter).map_or(Ps::Null, Ps::Str);
        r.set(format!("{fs}_fs"), made.clone());
        let there = Ps::Bool(system.exists(&format!(r"{letter}:\")));
        r.set(format!("{fs}_letter"), there.clone());
        logon::save(system, &results, r, 5);
        let line = format!("{fs} disk on {letter}: {}, file system {}", there.text(), made.text());
        logon::trace(system, &folder, &line);
        for (name, command, _) in CHECKS {
            let code = run_check(
                system,
                &portable,
                &parts(command, &format!(r"{letter}:\{name}")),
                &logged(&format!("{name}-{fs}")),
            )?;
            r.set(format!("{name}_{fs}"), Ps::Str(code.clone()));
            logon::save(system, &results, r, 5);
            logon::trace(system, &folder, &format!("{name} on {fs} exit {code}"));
        }
    }
    // write protection and pulling the drive out, on a disk of their own (thoron-qa-portable portable-drive-events)
    let code = run_check(
        system,
        &portable,
        &parts("portable-drive-events", r"C:\events"),
        &logged("events"),
    )?;
    r.set("events", Ps::Str(code.clone()));
    logon::save(system, &results, r, 5);
    logon::trace(system, &folder, &format!("events exit {code}"));
    Ok(())
}

/// A check of `thoron-qa-portable` started and given [`CHECK_LIMIT`]: its exit code as text, or `timeout` (it is
/// then ended). Err: Start-Process threw.
fn run_check(system: &dyn System, program: &str, args: &[String], how: &Start) -> Result<String, String> {
    let p = system.start(program, args, how).map_err(|e| logon::start_failed(&e))?;
    if !system.wait(p, Some(CHECK_LIMIT)) {
        system.kill(p);
        return Ok("timeout".into());
    }
    Ok(system.exit_code(p).map(|code| code.to_string()).unwrap_or_default())
}

/// Why the check does not go on: a refusal (exit status 2) or an error.
#[derive(Debug)]
pub enum Stop {
    /// `ValueError`: the check refuses, and says why.
    Refused(String),
    /// Anything else that went wrong.
    Failed(thoron_qa::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Stop {
        Stop::Failed(e.into())
    }
}

/// What the check is given: the build's parts, the folder of the programs it copies in, and its scratch folder.
pub struct Parts {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub updater: PathBuf,
    pub tools: PathBuf,
    pub work: PathBuf,
}

/// What the tests change: whether a Sandbox can start, the scratch folder made, the Sandbox started and closed.
pub struct Hooks<'a> {
    pub sandbox_refusal: &'a dyn Fn() -> Option<String>,
    pub prepare: &'a dyn Fn(&Parts) -> Result<(), Stop>,
    pub start: &'a dyn Fn(&Path) -> io::Result<()>,
    pub close: &'a dyn Fn(),
}

fn close() {
    close_sandbox(60.0);
}

/// The real ones.
pub const HOOKS: Hooks<'static> = Hooks {
    sandbox_refusal: &thoron_qa::sandbox_portable_drive_check::sandbox_refusal,
    prepare: &prepare,
    start: &shared::start,
    close: &close,
};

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
                .filter(|entry| {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let own = OWN.contains(&name.as_str()) && path.is_dir();
                    let wsb = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wsb")) && path.is_file();
                    !(own || wsb)
                })
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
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

/// `shutil.rmtree(path, onexc=_writable)`: a file that is read-only is made writable and deleted.
fn rmtree_writable(path: &Path) -> io::Result<()> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let inside = entry.path();
        let meta = fs::symlink_metadata(&inside)?;
        if meta.is_dir() {
            rmtree_writable(&inside)?;
        } else {
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                fs::set_permissions(&inside, permissions)?;
            }
            if fs::remove_file(&inside).is_err() {
                // a link to a folder is a folder entry on Windows
                fs::remove_dir(&inside)?;
            }
        }
    }
    fs::remove_dir(path)
}

/// --work made again: the build's parts and the programs that run inside the Sandbox.
pub fn prepare(parts: &Parts) -> Result<(), Stop> {
    let work = &parts.work;
    if let Some(refused) = work_refusal(work) {
        return Err(Stop::Refused(refused));
    }
    // a program missing from --tools is refused before anything is deleted
    shared::check_tools(&parts.tools, &PROGRAMS).map_err(|e| Stop::Refused(e.0))?;
    if work.exists() {
        rmtree_writable(work)?;
    }
    for name in OWN {
        fs::create_dir_all(work.join(name))?;
    }
    let inside = work.join("in");
    copytree_ignoring(&parts.chrome_bin, &inside.join("Chrome-bin"), &[]).map_err(Stop::Failed)?;
    files::copy2(&parts.launcher, &inside.join("thoron_launcher.exe"))?;
    files::copy2(&parts.updater, &inside.join("thoron_update.exe"))?;
    shared::copy_tools(&parts.tools, &PROGRAMS, &inside.join("tools")).map_err(|e| Stop::Refused(e.0))?;
    Ok(())
}

/// What the logs said, by name (`portable-exfat`, ..., `events`).
pub type Logs = BTreeMap<String, String>;

/// What the run found wrong.
pub fn problems(r: &Results, logs: &Logs) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(r.get("error"))));
    }
    let log = |name: &str| logs.get(name).map(String::as_str).unwrap_or("");
    for (fs, letter) in DRIVES {
        let made = r
            .get(&format!("{fs}_fs"))
            .filter(|v| py::truthy(v))
            .map(py::str)
            .unwrap_or_default();
        if py::str_of(r.get(&format!("{fs}_disk"))) != "0"
            || made.to_lowercase() != fs
            || !py::truthy_of(r.get(&format!("{fs}_letter")))
        {
            out.push(format!(
                "{fs}: the virtual disk was not made on {letter}: (diskpart {}, file system {})",
                py::repr_of(r.get(&format!("{fs}_disk"))),
                if made.is_empty() { "none" } else { &made }
            ));
            continue;
        }
        for (name, _, passed) in CHECKS {
            let code = py::str_of(r.get(&format!("{name}_{fs}")));
            let said = log(&format!("{name}-{fs}"));
            if code != "0" || !said.contains(passed) {
                let lines: Vec<&str> = py::splitlines(said)
                    .into_iter()
                    .filter(|line| !py::strip(line).is_empty())
                    .collect();
                let last = &lines[lines.len().saturating_sub(3)..];
                out.push(format!("{name} on {fs}: exit {code}; {}", last.join(" | ")));
            }
        }
    }
    let said = log("events");
    if py::str_of(r.get("events")) != "0" || !said.contains("PORTABLE DRIVE EVENTS: PASSED") {
        let failed: Vec<String> = py::splitlines(said)
            .into_iter()
            .filter_map(|line| line.strip_prefix("FAIL  "))
            .map(|rest| format!("events: {rest}"))
            .collect();
        if failed.is_empty() {
            out.push(format!("events: exit {}", py::repr_of(r.get("events"))));
        } else {
            out.extend(failed);
        }
    }
    out
}

/// The Sandbox run: started (unless one cannot be), its findings read every 10 s until it is done or `timeout`
/// seconds have passed, then the Sandbox closed.
pub fn run(hooks: &Hooks, work: &Path, timeout: f64) -> thoron_qa::Result<Results> {
    if let Some(refused) = (hooks.sandbox_refusal)() {
        let mut found = Results::new();
        found.insert("error".into(), json!(refused));
        return Ok(found);
    }
    let config = work.join("portable-drives.wsb");
    fs::write(&config, wsb(work))?;
    (hooks.start)(&config)?;
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(10.0);
        found = read_results(&results);
    }
    (hooks.close)();
    Ok(found)
}

fn read_log(path: &Path) -> String {
    if path.exists() {
        files::read_text_lossy(path).unwrap_or_default()
    } else {
        String::new()
    }
}

/// The command line of the check with `hooks`; the exit status.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-portable-drive-check";
    let help = shared::doc(DOC, "sandbox_portable_drive_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let work = path("--work");
    let mut refused = (hooks.sandbox_refusal)();
    if refused.is_none() {
        let parts = Parts {
            chrome_bin: path("--chrome-bin"),
            launcher: path("--launcher"),
            updater: path("--updater"),
            tools: shared::tools_folder(&a),
            work: work.clone(),
        };
        match (hooks.prepare)(&parts) {
            Ok(()) => {}
            Err(Stop::Refused(why)) => refused = Some(why),
            Err(Stop::Failed(e)) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    if let Some(refused) = refused {
        let _ = writeln!(out, "PORTABLE DRIVE CHECK: refused ({refused})");
        return 2;
    }
    let found = match run(hooks, &work, a.float("--timeout").unwrap_or(10800.0)) {
        Ok(found) => found,
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            return 1;
        }
    };
    let mut logs = Logs::new();
    for (fs, _) in DRIVES {
        for (name, _, _) in CHECKS {
            let key = format!("{name}-{fs}");
            logs.insert(key.clone(), read_log(&work.join("out").join(format!("{key}.txt"))));
        }
    }
    logs.insert("events".into(), read_log(&work.join("out").join("events.txt")));
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Object(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(out, "PORTABLE DRIVE CHECK: NOT FINISHED ({error})");
        return 1;
    }
    let issues = problems(&found, &logs);
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let verdict = if issues.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", issues.len())
    };
    let _ = writeln!(out, "PORTABLE DRIVE CHECK (exFAT and FAT32): {verdict}");
    if issues.is_empty() {
        0
    } else {
        1
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&HOOKS, argv, out, err)
}
