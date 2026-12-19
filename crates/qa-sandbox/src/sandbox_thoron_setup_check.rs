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
              copy is named with --program-folder, which only the build for tests reads); the copy's take-up
              share is set to 0 first (Update\take-up, ROADMAP P3.29), so it does not wait its turn: exit 0,
              B's folder is there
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

After every step of Setup no download folder of it may be left (ThoronSetup<process>_<random>, which it makes for
each download in %windir%\SystemTemp, the Sandbox's account being an administrator without a split token, or in
%TEMP%). A fresh install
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
        [--tools <target>\release]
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
/// How long the first start may take for its snapshot, in milliseconds.
pub const SNAPSHOT_LIMIT: i64 = 60_000;
/// What prepare() makes in --work, beside the Sandbox's .wsb file.
pub const OWN: [&str; 2] = ["in", "out"];

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "thoron-setup-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sb::wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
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
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let folder = logon::inside_path(&["out"]);
    let thoron = logon::join(&system.env("LOCALAPPDATA"), "Thoron");
    let mut r = Ps::Ordered(Vec::new());
    for step in STEPS {
        let mut outcome = run_setup(system, step, &thoron, &mut r);
        if step == "first" {
            outcome = outcome.and_then(|()| use_profile(system, &thoron, &mut r));
        }
        if step == SCHEDULED {
            outcome = outcome.and_then(|()| first_start(system, &thoron, &mut r));
        }
        if let Err(error) = outcome {
            r.set("error", Ps::Str(error));
            break;
        }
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

/// Setup's download folders (`ThoronSetup*`) left in %TEMP% and %windir%\SystemTemp: it removes each once it has
/// run the installer, or once it found it is not the one the release names.
pub fn downloads_left(system: &dyn System) -> usize {
    let windows = system.env("SystemRoot");
    let system_temp = if windows.is_empty() {
        String::new()
    } else {
        logon::join(&windows, "SystemTemp")
    };
    [system.env("TEMP"), system_temp]
        .iter()
        .filter(|folder| !folder.is_empty())
        .flat_map(|folder| system.list(folder).unwrap_or_default())
        .filter(|item| item.folder && item.name.to_lowercase().starts_with("thoronsetup"))
        .count()
}

/// The script's `RunSetup`: Setup started on the step's release and watched for up to ten minutes, the
/// installer's dialog answered, a Thoron the installer started closed again, and the step's findings saved.
/// [`SCHEDULED`] is the daily task's run of the copy in `thoron` (%LOCALAPPDATA%\Thoron), its take-up share 0
/// first. Err: what threw.
fn run_setup(system: &dyn System, step: &str, thoron: &str, r: &mut Ps) -> std::result::Result<(), String> {
    let input = logon::inside_path(&["in"]);
    let out = logon::inside_path(&["out"]);
    let trace = |text: &str| logon::trace(system, &out, text);
    let app = logon::join(thoron, "Application");
    let mut args = Vec::new();
    if step == SCHEDULED {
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
    args.extend([
        format!("--from-folder={}", logon::join(&input, &format!(r"www\{step}"))),
        format!("--message-file={message}"),
    ]);
    if step == "first" {
        args.push("--fail-first-looks=2".into());
    }
    let p = system
        .start(&copy, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let mut asked: Vec<(u32, i64)> = Vec::new();
    let until = system.now_ms() + STEP_LIMIT;
    while !system.wait(p, Some(0)) && system.now_ms() < until {
        system.sleep(1000);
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
    // a Thoron the installer started is closed again, so the next step updates a copy that is not running
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    system.sleep(8000);
    system.kill_named("thoron");
    let folders: Vec<String> = system
        .list(&app)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.folder && !item.hidden && version_folder().is_match(&item.name))
        .map(|item| item.name)
        .collect();
    let folders = folders.join(",");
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
    r.set(
        step,
        Ps::ordered([
            ("exit", Ps::Str(code.clone())),
            ("said", Ps::Str(said)),
            ("folders", Ps::Str(folders.clone())),
            ("temp_left", Ps::Str(left.to_string())),
        ]),
    );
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
        min_updater: &a,
        named: None,
        forge: false,
    };
    step_folder(&www, &release("first", &a, "0.1.1", &first_bytes, &first_name), key)?;
    step_folder(&www, &release("next", &b, "0.1.2", &next_bytes, &next_name), key)?;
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
    for step in ["changed", "forged"] {
        if folders(r, step) != folders(r, "next") {
            out.push(format!(
                "{step}: the version folders are {}, not {} as after next",
                list(&folders(r, step)),
                list(&folders(r, "next"))
            ));
        }
    }
    out.extend(snapshot_problems(r, versions));
    out
}

/// The major version of a build version (its first number).
fn major(version: &str) -> Option<u64> {
    version.split('.').next()?.parse().ok()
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
pub fn run(hooks: &Hooks, work: &Path, timeout: f64) -> Results {
    if let Some(refused) = sandbox_refusal(hooks) {
        let mut found = Map::new();
        found.insert("error".into(), json!(refused));
        return found;
    }
    let config = work.join("thoron-setup.wsb");
    let started = files::write_text(&config, &wsb(work)).and_then(|()| (hooks.start)(&config));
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
    let timeout = a.float("--timeout").unwrap_or(2400.0);
    let mut versions = None;
    let mut refused = sandbox_refusal(hooks);
    if refused.is_none() {
        let tools = shared::tools_folder(&a);
        match (hooks.prepare)(
            &work,
            &resolve("--setup"),
            &resolve("--first"),
            &resolve("--next"),
            &tools,
        ) {
            Ok(v) => versions = Some(v),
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
    let found = run(hooks, &work, timeout);
    let shown: Map = ["first", PROFILE, SCHEDULED, START, "changed", "forged"]
        .iter()
        .map(|k| (k.to_string(), found.get(*k).cloned().unwrap_or(Value::Null)))
        .collect();
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(shown), 1));
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(out, "THORON SETUP CHECK: NOT FINISHED ({error})");
        return 1;
    }
    let issues = problems(&found, &versions);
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
