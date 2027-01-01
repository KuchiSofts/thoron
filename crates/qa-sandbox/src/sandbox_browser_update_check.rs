// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-browser-update-check`: an installed Thoron updated by its own updater, on a clean Windows
//! (ROADMAP P3.20, P3.6). Its whole description is [`DOC`], its help.
//!
//! The Sandbox runs no Python. What ran there as Python is a command of thoron-qa-sandbox-inside ([`INSIDE`]):
//! `serve-github` is the stand-in for github.com (and the proxy that asks for an NTLM sign-in), `drive` reads the
//! About page through DevTools; the profile's snapshots are thoron-profile-check's. The stand-in makes its
//! certificate inside the Sandbox (Windows' SChannel keeps the key where it serves) and writes the hash of its
//! public key to a file, which the script hands to the browser.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `browser-update-logon` of the
//! same program. The script's functions that no step called (Beat, Line, Evaluate and their Cdp), and its reading
//! of read_status.js for them, are not carried over: `drive` reads the page.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use thoron_common::powershell::{self, Ps};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value as ManifestValue;
use thoron_common::pyjson::{json, Map, Text, Value};
use thoron_common::tls;
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{self as st, asks_relaunch, waits_its_turn, GH_REPO, VARIANT};

/// The release variant an installer is for, read from its name (`thoron_SSE4.2_mini_installer.exe`,
/// `thoron-<version>-win-x64-sse4-installer.exe`): the manifest must name the variant the installed copy is,
/// or the copy rightly says there is no update for its kind of computer.
pub fn variant_of(installer: &Path) -> &'static str {
    let name = installer
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if name.contains("sse4") {
        "win-x64-sse4"
    } else if name.contains("arm64") {
        "win-arm64-armv8"
    } else {
        VARIANT
    }
}
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{folders, wsb as sandbox_wsb, Results, INSIDE as SANDBOX_INSIDE};
use thoron_qa::{files, http, py};

use crate::browser_update_cases::{self as cases, Case};
use crate::logon::{self, Start, System};
use crate::published_update as published;
use crate::shared::{self, Inside, SystemExit, INSIDE_PROGRAM};
use crate::update_checks as uc;

/// The stand-in for github.com, on the Sandbox's own 127.0.0.1.
pub const PORT: u16 = 4443;
/// The browser's DevTools port in the Sandbox.
pub const DEVTOOLS: u16 = 9335;
/// The Thoron version the manifest names for the newer build.
pub const NEWER_THORON: &str = "0.1.2";
/// The Thoron version the manifest names for the older build, the last good release.
pub const OLDER_THORON: &str = "0.1.1";
/// The proxy that asks for an NTLM sign-in.
pub const PROXY_PORT: u16 = 3128;
/// `--portable` (ROADMAP P3.36): the DevTools port of the copy's second browser.
pub const SECOND_DEVTOOLS: u16 = 9336;
/// `--portable`: the second browser's profile folder in the copy (no space: it is one argument).
pub const SECOND_PROFILE: &str = "second-profile";
/// `--portable`: the words of a look that found another update of the copy running (update.log's `busy`).
pub const BUSY: &str = "busy";
/// The programs the Sandbox runs, copied in from `--tools`: each with its cargo package.
pub const PROGRAMS: [(&str, &str); 2] = [
    (INSIDE_PROGRAM, "thoron-qa-sandbox"),
    ("thoron-profile-check", "thoron-qa-checks"),
];

/// The docstring: the help of the command.
pub const DOC: &str = r#"An installed Thoron updated by its own updater, on a clean Windows (ROADMAP P3.20, P3.6). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes, networking off but for --published) the older build is installed for the
user. github.com, where the updater looks, is a server on the Sandbox's own 127.0.0.1 (`--host-resolver-rules`,
every other name unresolvable) with a certificate made for this run and trusted by this browser only
(`--ignore-certificate-errors-spki-list`); it serves an update manifest, signed on this PC as `thoron-release release` signs a
release's, that names the newer build's installer as the package of an installed copy. Then, as a person would:

    first start  Thoron starts, makes its profile and is closed; a file is put into the profile, and
                 thoron-profile-check takes its snapshot
    update       Thoron starts again and its About page is opened, which asks the updater to look. An older
                 build with the staged take-up (from Thoron 0.1.11, ROADMAP P3.29) waits its turn first: the
                 check gives the copy a share of 1 (the whole 48 hours) in its take-up record
                 (`Update\take-up` beside `Application`), so the line says it installs by itself within 48
                 hours, nothing is downloaded or installed, and update.log has the look (`reason=take_up`); then
                 Check again is pressed, as a person asks. The line says "checking", then "updating" with its
                 percentage, then asks for a relaunch; the installer ran while Thoron was running (Chromium's
                 in-use update: new_thoron.exe beside thoron.exe). An older build without the take-up installs
                 at once, and a NOTE says it did not wait
    relaunch     Thoron is closed and started again: thoron.exe is the newer build, new_thoron.exe is gone, the
                 About page says it is up to date
    profile      the file is still there, and thoron-profile-check finds the profile 1:1

With --portable (ROADMAP P3.36), two browsers of one portable copy update it at once instead. The older build's
package (its .zip, as `thoron-release portable build` makes it) is unpacked, with a take-up record that holds a
share of 0 (it installs at once); --newer is the newer build's package, the manifest's `portable` entry (sent at
about 30 MB a second, so the two looks meet). Then:

    two at once  two browsers of the copy start, the launcher (the copy's profile, DevTools 9335) and the
                 version's thoron.exe with a profile of its own (9336), and both About pages are opened at once,
                 so both look to install. One holds the update folder's lock, downloads, installs and asks for a
                 relaunch; the other finds the update busy (update.log: `busy`), which ends its look without a
                 line. Its tab then leaves the About page and opens it again (`drive again`), a new look: its
                 line asks for a relaunch too, not that the update couldn't be installed, and update.log holds
                 one `download_done` (ROADMAP P3.42). A copy of Thoron 0.1.11 or older downloads the release
                 again there, and its install answers that the version is already current
    relaunch     both are closed and the launcher starts the copy again: `current` names the next version, then
                 the older one, no staging folder is left, the next version runs and its About page says it is
                 up to date

In place of the update, one case of the installed copy (each needs --installer and --newer; the manifest offers
the newer build as Thoron 0.1.2):

    --modes      off written in Application\update-mode before the first start. Off: opening About says it
                 did not look and asks the stand-in nothing; the daily task (schtasks /Run /I) logs
                 `setup_ended ... exit=9 reason=mode_off`; Check again asks for the manifest only and says off
                 does not install. Tell me, chosen on the page (the file says notify): the browser started
                 again and About opened only tell, asking for the manifest only; the daily task logs
                 reason=mode_notify. Off, chosen on the page: the file says off, and the next start's look asks
                 nothing. Automatic, chosen on the page: the look installs and asks for a relaunch.
                 Relaunched, the newer build says it is up to date with the date of its verified look. A start
                 with every name refused then shows a look that couldn't check and still the date of the
                 verified look, no notice. Then the Sandbox's time services are stopped and its clock moved
                 20 days ahead (only there), and the same start shows the notice since that date, on the page
                 and in the app menu (P3.44: Thoron 0.1.12 and older have none in the menu, so they fail); the
                 lines update.log gained after the clock moved name network_error_105, and a read of it finds only
                 codes and numbers, no path, address, or the Sandbox's user or computer name (ROADMAP P3.26,
                 P3.32)
    --metered    needs a build made for tests as --installer: it is started with --thoron-test-metered, which tells
                 it that its network is metered (a release has no such switch; Windows Sandbox's own network
                 never read as metered, whatever Windows was told). About says it
                 downloads once on a network that isn't metered, the app menu's button says "Update" with the
                 item "Thoron 0.1.2 is available", and nothing is downloaded (P3.33)
    --every-user installed with --system-level into Program Files, offered a critical release: About says it
                 is an important security update that an administrator installs, shows no mode switch, the
                 menu item says "Important security update: Thoron 0.1.2", nothing is installed, and a blocked
                 look brings no notice, then, with the clock moved 20 days, the one of --modes, on the page and
                 in the app menu; neither makes an update folder (in %LOCALAPPDATA%\Thoron or in Program
                 Files); a page read with errors fails (P3.33, P3.44)
    --halt       set to tell first, the copy is offered the newer release, which is then halted by a signed
                 manifest with a higher serial that names the last good release: the open browser's next look
                 says it is up to date and takes the offer out of the app menu, and automatic, chosen then,
                 installs nothing. The newer release again installs over it, and its halt leaves the copy on
                 it, saying it is newer than the release offered, with no offer in the menu, asking for no
                 package and logging the downgrade (P3.29). --installer is 0.1.11 or later: before it, About
                 installed whatever the mode. The daily task is not part of it: the ThoronSetup inside an
                 installed copy reaches only the real GitHub, and the Sandbox has no network;
                 thoron-setup-check and the unit tests cover it

With --published (ROADMAP P3.26, P3.27), the daily task's update from the real releases and the way back from it,
with the Sandbox's network on, no stand-in for github.com and no key: --installer is the last release's own
installer and --newer the newest release's (read for its build number only; the copy downloads its own), each beside
the SHA256SUMS of its release, which must name it, and --installer beside its release's update.json too. --installer
is Thoron 0.1.12 or later (the way back), of the same Chromium major version as --newer.

    network      github.com is reached, and its newest release is noted; a critical one stops the check, as no copy
                 waits its turn for it and the browser would install it first
    page         the older release is installed, which registers the daily task; its mode is tell me, and its share
                 of the staged take-up 1. The About page tells of the new release; Automatic, chosen there, writes
                 `auto`, and the browser leaves the release to the copy's turn: nothing is installed. Thoron is
                 closed
    task         the share is set to 0, and the registered task is run once (schtasks /Run /I): update.log says
                 `setup_ended scheduled=yes exit=0 reason=installed` with both builds, and thoron.exe is the newer
    next start   Thoron runs from the newer version's folder, and its About page says it is up to date
    way back     (P3.27) the About page offers the older release; its warning is cancelled once, then confirmed.
                 Thoron closes, its own ThoronSetup downloads the older release's installer from GitHub, installs it
                 and starts Thoron: update.log has each step, the older version runs, `passed-over` names the newer
                 one, and the daily task run after it leaves that one alone. The check puts the older release's
                 record (`installed-release`) there before the update, as ThoronSetup does when it installs a
                 release: a copy installed by hand from the full installer has none of its first release

The build must trust the key the manifest is signed with: a release build holds Thoron's key, so give its private
half with `--manifest-key` (the file the key ceremony unlocked; never printed); a build that trusts the published
test key needs none.

What the key signed for a run, each manifest and its signature, is removed from --work when the run is over and the
Sandbox closed, whatever the run came to: with `--manifest-key` the release key signed them, and a copy of the
release would take them from the channel's address for as long as they are good. A file that is still there is a
problem of the run, and so is a Sandbox that is still open half a minute after it: close it, its script can write
into out\www. A run that is stopped from outside leaves them in --work (in\www; with --halt also in\halt and
out\www): the next run starts by removing that folder, and so can a person.

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside (the stand-in for github.com, which
makes its certificate there, and the reading of the About page) and thoron-profile-check, from --tools (by
default the folder of this program).

    thoron-qa-sandbox sandbox-browser-update-check --installer <older thoron_AVX2_mini_installer.exe>
        --newer <newer thoron_AVX2_mini_installer.exe> --work <scratch dir> [--manifest-key <file>]
        [--tools <folder>]
    thoron-qa-sandbox sandbox-browser-update-check --portable <older thoron-*-portable.zip>
        --newer <newer thoron-*-portable.zip> --work <scratch dir> [--manifest-key <file>] [--tools <folder>]
    thoron-qa-sandbox sandbox-browser-update-check --modes|--metered|--every-user|--halt --installer <older>
        --newer <newer> --work <scratch dir> [--manifest-key <file>] [--tools <folder>]
    thoron-qa-sandbox sandbox-browser-update-check --published --installer <the last release's installer>
        --newer <the newest release's installer> --work <scratch dir> [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself. A Windows Sandbox that is open
already is left alone, and the check does not start.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`, with the
/// way to github.com: `direct` or `ntlm` (through the sign-in proxy).
pub const LOGON: &str = "browser-update-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] and the route (`direct` or `ntlm`) at
/// logon.
pub fn wsb(work: &Path, mode: &str) -> String {
    sandbox_wsb(work, &logon::logon_command(&format!("{LOGON} {mode}")))
}

/// A step's outcome: Err is the message of what threw.
pub(crate) type Step<T> = std::result::Result<T, String>;

/// The way to the stand-in: github.com mapped to it, or every name refused and the sign-in proxy in front (each
/// rule as one argument, quoted, as the script wrote it).
pub fn route_flags(ntlm_proxy: bool) -> Vec<String> {
    if ntlm_proxy {
        vec![
            format!("--proxy-server=http://127.0.0.1:{PROXY_PORT}"),
            "\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"".into(),
        ]
    } else {
        vec![format!(
            "\"--host-resolver-rules=MAP github.com 127.0.0.1:{PORT}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\""
        )]
    }
}

/// Thoron started with no first run, in English (the Sandbox takes this PC's display language, and the update line is
/// read in English), with its DevTools port.
pub fn plain_flags() -> Vec<String> {
    vec![
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        "--lang=en-US".to_string(),
        format!("--remote-debugging-port={DEVTOOLS}"),
    ]
}

/// The script's `$flags`: [`plain_flags`] and the way to the stand-in.
pub fn browser_flags(ntlm_proxy: bool) -> Vec<String> {
    let mut flags = plain_flags();
    flags.extend(route_flags(ntlm_proxy));
    flags
}

/// `browser-update-logon <direct|ntlm|portable|published|modes|metered|every-user|halt>`, what the Sandbox runs at logon
/// (run.ps1 was; `portable`, `published`: the steps of `--portable` and `--published`; the others: a case of [`crate::browser_update_cases`]).
/// Otherwise: the older Thoron
/// installed; the stand-in for github.com started; Thoron started and closed, the profile marked and its snapshot
/// taken; the update driven from the About page (`drive update`), Thoron relaunched and read again (`drive
/// after`); the profile compared. Each step is written to out\results.json as it is reached (its time to
/// out\trace.txt); a step that threw ends the steps with its message as `error`; then the PC is shut down. Under
/// any other account than the Sandbox's it stops at once.
pub fn logon(system: &dyn System, mode: Option<&str>, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let case = mode.and_then(Case::of);
    let (ntlm_proxy, portable) = match mode {
        Some("direct") => (false, false),
        Some("ntlm") => (true, false),
        Some("portable") => (false, true),
        Some(published::MODE) => (false, false),
        _ if case.is_some() => (false, false),
        _ => {
            eprintln!("usage: {INSIDE_PROGRAM} {LOGON} <direct|ntlm|portable|published|modes|metered|every-user|halt>");
            return 2;
        }
    };
    let mut r = Ps::Ordered(Vec::new());
    let done = if mode == Some(published::MODE) {
        published::steps(system, &mut r)
    } else if let Some(case) = case {
        cases::steps(system, case, &mut r)
    } else if portable {
        portable_steps(system, &mut r)
    } else {
        steps(system, ntlm_proxy, &mut r)
    };
    if let Err(error) = done {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    system.stop_computer();
    0
}

fn logon_main(args: &[String]) -> u8 {
    logon(
        &logon::Real::default(),
        args.first().map(String::as_str),
        &mut io::stdout(),
    )
}

pub(crate) fn out_path(name: &str) -> String {
    logon::inside_path(&["out", name])
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 6.
pub(crate) fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &out_path("results.json"), r, 6);
}

pub(crate) fn trace(system: &dyn System, text: &str) {
    logon::trace(system, &logon::inside_path(&["out"]), text);
}

/// The script's `Mark`: the step reached, saved and traced.
pub(crate) fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    trace(system, &format!("step: {step}"));
}

/// `@($d.<key>)`: a list as itself, one value as a list of it, and a $null `$d` or a missing key as a list of
/// one $null (measured).
pub(crate) fn list_at(found: Option<&Ps>, key: &str) -> Vec<Ps> {
    match found.and_then(|d| d.get(key)) {
        Some(Ps::List(items)) => items.clone(),
        Some(one) => vec![one.clone()],
        None => vec![Ps::Null],
    }
}

/// The script's `Running`.
fn running(system: &dyn System) -> bool {
    system.running("thoron")
}

/// The script's `Start-Thoron`: Thoron started with the flags, then up to 90 s for a page of it in DevTools;
/// whether there is one. Err: Start-Process threw.
pub(crate) fn start_thoron(system: &dyn System, exe: &str, flags: &[String]) -> Step<bool> {
    start_thoron_at(system, exe, flags, DEVTOOLS)
}

/// [`start_thoron`] for a browser with its DevTools on `port`.
pub(crate) fn start_thoron_at(system: &dyn System, exe: &str, flags: &[String], port: u16) -> Step<bool> {
    trace(system, &format!("start {exe}"));
    system
        .start(exe, flags, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    let end = system.now_ms() + 90_000;
    while logon::page_tabs(system, port).is_empty() && system.now_ms() < end {
        system.sleep(2000);
    }
    Ok(!logon::page_tabs(system, port).is_empty())
}

/// The script's `Drive`: `drive <what>` with a hard limit (its time and 60 s more); whatever it saw is in its
/// JSON file, also when it had to be stopped. None: no file, or one that is not JSON. Err: it could not start.
pub(crate) fn drive(system: &dyn System, what: &str, seconds: u64) -> Step<Option<Ps>> {
    drive_as(system, what, None, what, seconds)
}

/// [`drive`] with the argument `arg` of `what` (the words a look waits for, a mode to choose), what it sees going
/// to `drive-<name>.json`.
pub(crate) fn drive_as(
    system: &dyn System,
    what: &str,
    arg: Option<&str>,
    name: &str,
    seconds: u64,
) -> Step<Option<Ps>> {
    let p = start_drive_with(system, what, arg, DEVTOOLS, name)?;
    if !system.wait(p, Some((seconds + 60) * 1000)) {
        trace(system, &format!("drive {what} stopped after {} s", seconds + 60));
        system.kill(p);
    }
    Ok(drive_found(system, name))
}

/// `drive <what> <port>` started, what it sees going to `drive-<name>.json`: the process. Err: it could not start.
fn start_drive(system: &dyn System, what: &str, port: u16, name: &str) -> Step<usize> {
    start_drive_with(system, what, None, port, name)
}

/// [`start_drive`] with the argument of `what`, after the file.
fn start_drive_with(system: &dyn System, what: &str, arg: Option<&str>, port: u16, name: &str) -> Step<usize> {
    let file = out_path(&format!("drive-{name}.json"));
    trace(system, &format!("drive {what}"));
    let how = Start {
        no_new_window: true,
        stderr: Some(out_path(&format!("drive-{name}-err.txt"))),
        ..Start::default()
    };
    let mut args = vec![
        "drive".to_string(),
        what.to_string(),
        port.to_string(),
        format!("\"{file}\""),
    ];
    args.extend(arg.map(String::from));
    system
        .start(&logon::inside_program(), &args, &how)
        .map_err(|e| logon::start_failed(&e))
}

/// What the drive that wrote `drive-<name>.json` saw; None: no file, or one that is not JSON.
pub(crate) fn drive_found(system: &dyn System, name: &str) -> Option<Ps> {
    logon::read_text(system, &out_path(&format!("drive-{name}.json")))
        .and_then(|text| powershell::convert_from_json(&text).ok())
}

/// The script's `Stop-Thoron`: a normal exit of the whole browser through DevTools, as from its menu (`drive
/// close`), up to 90 s for it to end, then 5 s; whether it ended. Err: the drive could not start.
pub(crate) fn stop_thoron(system: &dyn System) -> Step<bool> {
    drive(system, "close", 30)?;
    let end = system.now_ms() + 90_000;
    while running(system) && system.now_ms() < end {
        system.sleep(1000);
    }
    let left = running(system);
    system.sleep(5000);
    Ok(!left)
}

/// thoron-profile-check with these arguments, its output and errors to these files in out: its exit code, or
/// "timeout" when it had not ended after five minutes (then ended). Err: it could not start.
pub(crate) fn profile_check(system: &dyn System, args: &[String], name: &str) -> Step<(usize, bool)> {
    let how = Start {
        no_new_window: true,
        stdout: Some(out_path(&format!("{name}.txt"))),
        stderr: Some(out_path(&format!("{name}-err.txt"))),
        ..Start::default()
    };
    let program = logon::inside_path(&["in", "tools", "thoron-profile-check.exe"]);
    let p = system
        .start(&program, args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    let ended = system.wait(p, Some(300_000));
    if !ended {
        system.kill(p);
    }
    Ok((p, ended))
}

/// The script's `Snapshot`: the profile's snapshot taken (thoron-profile-check snapshot); its exit code, or
/// "timeout".
pub(crate) fn snapshot(system: &dyn System, data: &str, name: &str) -> Step<Ps> {
    let args = [
        "snapshot".to_string(),
        format!("\"{data}\""),
        "--out".to_string(),
        format!("\"{}\"", out_path(&format!("profile-{name}.json"))),
    ];
    let (p, ended) = profile_check(system, &args, &format!("profile-{name}"))?;
    Ok(if ended {
        system.exit_code(p).map_or(Ps::Null, Ps::Int)
    } else {
        Ps::from("timeout")
    })
}

/// `$p.ExitCode`.
pub(crate) fn exit_of(system: &dyn System, p: usize) -> Ps {
    system.exit_code(p).map_or(Ps::Null, Ps::Int)
}

/// `(Get-Item <exe>).VersionInfo.FileVersion`: $null for a program that is not there.
pub(crate) fn version_of(system: &dyn System, exe: &str) -> Ps {
    system.file_version(exe).map_or(Ps::Null, Ps::Str)
}

/// `@(Get-ChildItem <app> -Directory | ForEach-Object { $_.Name })`.
pub(crate) fn folders_in(system: &dyn System, app: &str) -> Ps {
    match system.list(app) {
        Ok(items) => Ps::List(
            items
                .into_iter()
                .filter(|item| item.folder && !item.hidden)
                .map(|item| Ps::Str(item.name))
                .collect(),
        ),
        Err(e) => {
            eprintln!("Get-ChildItem : {}", logon::system_message(&e));
            Ps::List(Vec::new())
        }
    }
}

/// The stand-in for github.com started; it makes its certificate and writes the hash of its public key, which
/// the browser is told to trust: whether it serves, and that hash. Err: it could not start.
pub(crate) fn stand_in(system: &dyn System, ntlm_proxy: bool) -> Step<(bool, String)> {
    let pin = logon::join(&system.env("TEMP"), "github-spki.txt");
    let how = Start {
        hidden: true,
        ..Start::default()
    };
    let args = [
        "serve-github".to_string(),
        PORT.to_string(),
        (if ntlm_proxy { "ntlm" } else { "direct" }).to_string(),
        format!("\"{pin}\""),
    ];
    let server = system
        .start(&logon::inside_program(), &args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    let end = system.now_ms() + 60_000;
    while !system.exists(&pin) && !system.wait(server, Some(0)) && system.now_ms() < end {
        system.sleep(500);
    }
    system.sleep(3000);
    let spki = logon::read_text_default(system, &pin)
        .unwrap_or_default()
        .trim()
        .to_string();
    Ok((!system.wait(server, Some(0)) && !spki.is_empty(), spki))
}

/// The steps with `--portable` (ROADMAP P3.36): two browsers of one portable copy update it at once. Err: what
/// threw.
fn portable_steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    mark(system, r, "unpack");
    let temp = system.env("TEMP");
    if temp.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let root = uc::unpack(system, "portable", &logon::join(&temp, "two-at-once"), "Thoron.exe")?;
    let versions = uc::current(system, &root);
    r.set("current_before", uc::ps_list(&versions));
    let older = versions
        .first()
        .cloned()
        .ok_or("the package's Application\\current names no version")?;
    // P3.29: a share of 0, so both browsers install at once
    let update = uc::update_folder(&root);
    system
        .make_dirs(&update)
        .and_then(|()| {
            system.write_bytes(
                &logon::join(&update, st::TAKE_UP_FILE),
                st::take_up_record(0.0).as_bytes(),
            )
        })
        .map_err(|e| logon::system_message(&e))?;

    mark(system, r, "server");
    let (serving, spki) = stand_in(system, false)?;
    r.set("server_running", Ps::Bool(serving));
    let mut flags = browser_flags(false);
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    let launcher = logon::join(&root, "Thoron.exe");

    mark(system, r, "two at once");
    r.set("first_start", Ps::Bool(start_thoron(system, &launcher, &flags)?));
    let mut second: Vec<String> = flags
        .iter()
        .map(|f| f.replace(&format!("={DEVTOOLS}"), &format!("={SECOND_DEVTOOLS}")))
        .collect();
    second.push(format!("\"--user-data-dir={}\"", logon::join(&root, SECOND_PROFILE)));
    let browser = logon::join(&root, &format!(r"Application\{older}\thoron.exe"));
    r.set(
        "second_start",
        Ps::Bool(start_thoron_at(system, &browser, &second, SECOND_DEVTOOLS)?),
    );
    // both About pages at once; the drive of the one that installs ends at its relaunch line
    let ports = [DEVTOOLS, SECOND_DEVTOOLS];
    let drives = [
        start_drive(system, "update", DEVTOOLS, &format!("update-{DEVTOOLS}"))?,
        start_drive(system, "update", SECOND_DEVTOOLS, &format!("update-{SECOND_DEVTOOLS}"))?,
    ];
    let end = system.now_ms() + 960_000;
    while !drives.iter().any(|p| system.wait(*p, Some(0))) && system.now_ms() < end {
        system.sleep(1000);
    }
    // the other found the update busy, which ends its look without a line; it gets two minutes more, then its
    // About page is opened again, a look of its own
    let end = system.now_ms() + 120_000;
    while !drives.iter().all(|p| system.wait(*p, Some(0))) && system.now_ms() < end {
        system.sleep(1000);
    }
    let mut waiting = Ps::Null;
    for (p, port) in drives.iter().zip(ports) {
        if !system.wait(*p, Some(0)) {
            system.kill(*p);
            waiting = Ps::Int(i64::from(port));
        }
    }
    for port in ports {
        let found = drive_found(system, &format!("update-{port}"));
        r.set(format!("texts_{port}"), Ps::List(list_at(found.as_ref(), "texts")));
    }
    r.set("again_on", waiting.clone());
    if let Ps::Int(port) = waiting {
        let p = start_drive(system, "again", port as u16, "update-again")?;
        if !system.wait(p, Some(960_000)) {
            trace(system, "drive update stopped after 960 s");
            system.kill(p);
        }
        let found = drive_found(system, "update-again");
        r.set("again_texts", Ps::List(list_at(found.as_ref(), "texts")));
    }
    let log = logon::read_text_default(system, &logon::join(&update, "update.log")).unwrap_or_default();
    r.set("update_log", uc::ps_list(&logon::lines_of(&log)));

    mark(system, r, "relaunch");
    let other = start_drive(system, "close", SECOND_DEVTOOLS, &format!("close-{SECOND_DEVTOOLS}"))?;
    if !system.wait(other, Some(90_000)) {
        system.kill(other);
    }
    r.set("both_closed", Ps::Bool(stop_thoron(system)?));
    r.set("current_after", uc::ps_list(&uc::current(system, &root)));
    r.set("folders_after", folders_in(system, &logon::join(&root, "Application")));
    r.set("third_start", Ps::Bool(start_thoron(system, &launcher, &flags)?));
    r.set("running_versions", uc::ps_list(&uc::running_versions(system, &root)));
    let d = drive(system, "after", 90)?;
    let last = list_at(d.as_ref(), "texts").pop().unwrap_or(Ps::Null).text();
    r.set("text_after", Ps::Str(last));
    r.set("third_closed", Ps::Bool(stop_thoron(system)?));
    Ok(())
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, ntlm_proxy: bool, r: &mut Ps) -> Step<()> {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let exe = logon::join(&app, "thoron.exe");
    let data = logon::join(&local, r"Thoron\User Data");
    let new_exe = logon::join(&app, "new_thoron.exe");
    let marker = logon::join(&data, r"Default\update-marker.txt");
    // the copy's update folder, beside Application and User Data (ROADMAP P3.29: the take-up record, update.log)
    let update = logon::join(&local, r"Thoron\Update");
    // --ignore-certificate-errors-spki-list is added once the stand-in has made its certificate
    let mut flags = browser_flags(ntlm_proxy);

    install(system, r, &[], &exe)?;

    mark(system, r, "server");
    let (serving, spki) = stand_in(system, ntlm_proxy)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));

    mark(system, r, "first start");
    r.set("first_start", Ps::Bool(start_thoron(system, &exe, &flags)?));
    system.sleep(10_000);
    r.set("first_closed", Ps::Bool(stop_thoron(system)?));
    if let Err(e) = system.set_content(&marker, "kept?") {
        eprintln!("Set-Content : {}", logon::system_message(&e));
    }
    r.set("snapshot_before", snapshot(system, &data, "before")?);

    mark(system, r, "update");
    // P3.29: a share of 1, so an older build with the staged take-up waits its whole turn until Check again
    if let Err(e) = system.make_dirs(&update).and_then(|()| {
        system.write_bytes(
            &logon::join(&update, st::TAKE_UP_FILE),
            st::take_up_record(1.0).as_bytes(),
        )
    }) {
        eprintln!("take-up : {}", logon::system_message(&e));
    }
    r.set("second_start", Ps::Bool(start_thoron(system, &exe, &flags)?));
    let d = drive(system, "update", 900)?;
    r.set(
        "take_up",
        d.as_ref().and_then(|d| d.get("take_up")).cloned().unwrap_or(Ps::Null),
    );
    let log = logon::read_text_default(system, &logon::join(&update, "update.log")).unwrap_or_default();
    r.set("take_up_logged", Ps::Bool(log.contains("reason=take_up")));
    r.set("texts", Ps::List(list_at(d.as_ref(), "texts")));
    r.set("update_errors", Ps::List(list_at(d.as_ref(), "errors")));
    r.set("new_exe_waiting", Ps::Bool(system.exists(&new_exe)));
    r.set("folders_after_update", folders_in(system, &app));

    mark(system, r, "relaunch");
    r.set("second_closed", Ps::Bool(stop_thoron(system)?));
    r.set("third_start", Ps::Bool(start_thoron(system, &exe, &flags)?));
    let running = version_of(system, &exe);
    // the binary the copy updated to and now runs (ROADMAP Q.16): the release takes the report only for its own
    let binary = match &running {
        Ps::Str(version) if !version.is_empty() => system
            .read(&logon::join(
                &logon::join(&app, version),
                thoron_qa::binary::WINDOWS_BINARY,
            ))
            .map(|data| thoron_qa::binary::bytes_sha256(&data))
            .unwrap_or_default(),
        _ => String::new(),
    };
    r.set("running_version", running);
    r.set(thoron_qa::binary::FIELD, Ps::Str(binary));
    r.set("new_exe_left", Ps::Bool(system.exists(&new_exe)));
    let d = drive(system, "after", 90)?;
    // if ($d -and $d.texts) { [string]@($d.texts)[-1] } else { '' }
    let texts = d.as_ref().and_then(|d| d.get("texts"));
    let text_after = if d.as_ref().is_some_and(Ps::truthy) && texts.is_some_and(Ps::truthy) {
        list_at(d.as_ref(), "texts").pop().unwrap_or(Ps::Null).text()
    } else {
        String::new()
    };
    r.set("text_after", Ps::Str(text_after));
    r.set("after_errors", Ps::List(list_at(d.as_ref(), "errors")));
    r.set("third_closed", Ps::Bool(stop_thoron(system)?));

    mark(system, r, "profile");
    r.set("marker_kept", Ps::Bool(system.exists(&marker)));
    r.set("snapshot_after", snapshot(system, &data, "after")?);
    let args = [
        "compare".to_string(),
        format!("\"{}\"", out_path("profile-before.json")),
        format!("\"{}\"", out_path("profile-after.json")),
    ];
    let (p, _) = profile_check(system, &args, "profile-compare")?;
    r.set("compare_exit", exit_of(system, p));
    let compare = logon::read_text_default(system, &out_path("profile-compare.txt")).unwrap_or_default();
    r.set("compare", Ps::Str(compare));
    let proxy = logon::read_text_default(system, &out_path("proxy.txt"))
        .map(|text| logon::lines_of(&text))
        .unwrap_or_default();
    r.set("proxy", Ps::List(proxy.into_iter().map(Ps::Str).collect()));
    Ok(())
}

/// The older Thoron installed from in\install, silent, with `more` switches (`--system-level`): its exit code and
/// the version of `exe` after it ("" when it is not there). Err: the installer could not start.
pub(crate) fn install(system: &dyn System, r: &mut Ps, more: &[&str], exe: &str) -> Step<()> {
    mark(system, r, "install");
    let copy = logon::join(&system.env("TEMP"), "installer.exe");
    let installer =
        logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe").ok_or(logon::NULL_PATH)?;
    if let Err(e) = system.copy(&installer, &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let mut args = ["--silent", "--do-not-launch-chrome"].map(String::from).to_vec();
    args.extend(more.iter().map(|a| a.to_string()));
    let p = system
        .start(&copy, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(300_000));
    r.set("install_exit", exit_of(system, p));
    let installed = if system.exists(exe) {
        version_of(system, exe)
    } else {
        Ps::from("")
    };
    r.set("installed_version", installed);
    Ok(())
}

/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[
    ("serve-github", serve_github_main),
    ("drive", drive_main),
    (LOGON, logon_main),
];

/// `file_version()`: the Windows file version of a program (the build number of a Thoron installer), as
/// `(Get-Item -LiteralPath <path>).VersionInfo.FileVersion` printed it: the FileVersion text of its version
/// resource, found as .NET's FileVersionInfo finds it, spaces around it left out; "" for a file without one or one
/// that is not there (PowerShell's error went to its error output, which was not read).
pub fn file_version(path: &Path) -> Result<String> {
    Ok(py::strip(&version_resource_text(path, "FileVersion")).to_string())
}

/// A text of a program's version resource (`FileVersion`, `ProductName`, ...) as .NET Framework's FileVersionInfo
/// reads it: in the language and code page the resource names first (`\VarFileInfo\Translation`; 0409/04E4 when
/// it names none), else in US English with code page 04B0, 04E4 or 0000, the first that has it; "" when none does.
pub fn version_resource_text(path: &Path, name: &str) -> String {
    version_resource(path, name).unwrap_or_default()
}

/// [`version_resource_text`], with None for a file that has no version resource (or none Windows can read), where
/// FileVersionInfo's texts stay $null (measured).
#[cfg(windows)]
pub fn version_resource(path: &Path, name: &str) -> Option<String> {
    use std::ffi::c_void;
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: the file name is a valid wide string. The block is as large as Windows asked for (u64s: the
    // structures VerQueryValueW points into need that alignment) and lives until the end of this block; every
    // pointer VerQueryValueW gives back points into it, and no read goes past its end.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u64; (size as usize).div_ceil(8)];
        if GetFileVersionInfoW(&file, None, size, block.as_mut_ptr().cast()).is_err() {
            return None;
        }
        let start = block.as_ptr() as usize;
        let end = start + size as usize;
        let query = |sub: &str| -> Option<(usize, u32)> {
            let mut found: *mut c_void = std::ptr::null_mut();
            let mut length = 0u32;
            let ok = VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(sub), &mut found, &mut length).as_bool();
            let at = found as usize;
            (ok && at >= start && at < end).then_some((at, length))
        };
        // GetVarEntry: (language << 16) + code page, each read as a signed 16-bit number
        let id: i32 = match query(r"\VarFileInfo\Translation") {
            Some((at, length)) if length >= 4 && at + 4 <= end => {
                let language = std::ptr::read_unaligned(at as *const i16) as i32;
                let code_page = std::ptr::read_unaligned((at + 2) as *const i16) as i32;
                (language << 16).wrapping_add(code_page)
            }
            _ => 0x040904E4,
        };
        // Marshal.PtrToStringAuto: the text up to its NUL
        let text = |id: i32| -> String {
            match query(&format!(r"\StringFileInfo\{:08X}\{name}", id as u32)) {
                Some((at, _)) => {
                    let mut units = Vec::new();
                    let mut here = at;
                    while here + 2 <= end {
                        let unit = std::ptr::read_unaligned(here as *const u16);
                        if unit == 0 {
                            break;
                        }
                        units.push(unit);
                        here += 2;
                    }
                    String::from_utf16_lossy(&units)
                }
                None => String::new(),
            }
        };
        let found = text(id);
        if !found.is_empty() {
            return Some(found);
        }
        for guess in [0x040904B0, 0x040904E4, 0x04090000] {
            if guess != id {
                let found = text(guess);
                if !found.is_empty() {
                    return Some(found);
                }
            }
        }
        Some(String::new())
    }
}

/// Elsewhere there is no version resource to read (and there was no `powershell` to start).
#[cfg(not(windows))]
pub fn version_resource(_path: &Path, _name: &str) -> Option<String> {
    None
}

/// `str(x)` of a value, a text as it is (the regular expressions read texts).
fn text_of(value: &Value) -> String {
    py::str(value)
}

/// The last `count` characters (`text[-count:]`).
fn last_chars(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

/// The first `count` characters (`text[:count]`).
fn first_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// What went wrong, in the order of the steps.
pub fn problems(r: &Results, older: &str, newer: &str, ntlm_proxy: bool) -> Vec<String> {
    let mut out = Vec::new();
    let get = |key: &str| r.get(key);
    if ntlm_proxy {
        // plain lines, or the objects PowerShell makes of Get-Content lines ({"value": ...})
        let log = folders(get("proxy"))
            .iter()
            .map(|x| match x {
                Value::Map(map) => map.get("value").map(py::str).unwrap_or_default(),
                other => py::str(other),
            })
            .collect::<Vec<_>>()
            .join(" | ");
        for step in [
            "asked for an NTLM sign-in",
            "NTLM message 1",
            "NTLM message 3",
            "tunnel to github.com:443",
        ] {
            if !log.contains(step) {
                out.push(format!("proxy: no '{step}' ({})", first_chars(&log, 300)));
            }
        }
    }
    if py::truthy_of(get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(get("error"))));
    }
    if !py::eq_of(get("installed_version"), &json!(older)) {
        out.push(format!(
            "install: the installed version is {}, not {older}",
            py::repr_of(get("installed_version"))
        ));
    }
    if !py::truthy_of(get("server_running")) {
        out.push("the stand-in for github.com did not start".into());
    }
    if !(py::truthy_of(get("first_start")) && py::truthy_of(get("first_closed"))) {
        out.push("first start: Thoron did not start and close".into());
    }
    if !py::eq_of(get("snapshot_before"), &json!(0)) {
        out.push(format!(
            "first start: the profile snapshot failed ({})",
            py::str_of(get("snapshot_before"))
        ));
    }
    let texts = folders(get("texts"));
    let lines: Vec<String> = texts.iter().map(text_of).collect();
    let shown = py::repr(&Value::List(texts.clone()));
    if !lines.iter().any(|t| st::checking().is_match(t)) {
        out.push(format!("update: the line never said 'checking' ({shown})"));
    }
    if !lines.iter().any(|t| st::updating().is_match(t)) {
        out.push(format!(
            "update: the line never showed the download's percentage ({shown})"
        ));
    }
    if lines.last().is_none_or(|last| !st::relaunch().is_match(last)) {
        out.push(format!("update: the line never asked for a relaunch ({shown})"));
    }
    if lines.iter().any(|t| t.contains("Chromium")) {
        out.push("update: a line names Chromium".into());
    }
    // P3.29: an older build with the staged take-up waited its turn, kept nothing of the release, and Check again
    // installed it
    if let Some(Value::Map(turn)) = get("take_up") {
        let asked: Vec<String> = folders(turn.get("served")).iter().map(text_of).collect();
        if !asked.is_empty() {
            out.push(format!(
                "update: the package was asked for while the copy waited its turn ({asked:?})"
            ));
        }
        if py::truthy_of(turn.get("new_exe")) || py::contains(&folders(turn.get("folders")), &json!(newer)) {
            out.push("update: the copy installed while it waited its turn".into());
        }
        if !py::eq_of(turn.get("pressed"), &json!("pressed")) {
            out.push(format!(
                "update: Check again could not be pressed ({})",
                py::repr_of(turn.get("pressed"))
            ));
        }
        if !py::truthy_of(get("take_up_logged")) {
            out.push("update: update.log has no look that waited its turn (reason=take_up)".into());
        }
    }
    if !py::contains(&folders(get("folders_after_update")), &json!(newer)) {
        out.push(format!(
            "update: no {newer} folder after the update ({})",
            py::str_of(get("folders_after_update"))
        ));
    }
    if !py::truthy_of(get("new_exe_waiting")) {
        out.push("update: new_thoron.exe was not waiting beside the running thoron.exe (no in-use update)".into());
    }
    if !(py::truthy_of(get("second_closed")) && py::truthy_of(get("third_start"))) {
        out.push("relaunch: Thoron did not close and start again".into());
    }
    if !py::eq_of(get("running_version"), &json!(newer)) {
        out.push(format!(
            "relaunch: thoron.exe is {}, not {newer}",
            py::repr_of(get("running_version"))
        ));
    }
    if py::truthy_of(get("new_exe_left")) {
        out.push("relaunch: new_thoron.exe is still there".into());
    }
    let after = get("text_after")
        .filter(|v| py::truthy(v))
        .map(text_of)
        .unwrap_or_default();
    if !st::up_to_date(&after) {
        out.push(format!(
            "relaunch: the About page said {}, not up to date",
            py::repr_of(get("text_after"))
        ));
    }
    if !py::truthy_of(get("marker_kept")) {
        out.push("profile: the file put into it is gone".into());
    }
    if !py::eq_of(get("compare_exit"), &json!(0)) {
        let compare = get("compare")
            .filter(|v| py::truthy(v))
            .map(text_of)
            .unwrap_or_default();
        out.push(format!(
            "profile: thoron-profile-check found a difference: {}",
            last_chars(py::strip(&compare), 400)
        ));
    }
    out
}

/// Whether the older build waited its turn in the staged take-up before it installed (ROADMAP P3.29).
pub fn waited_its_turn(r: &Results) -> bool {
    matches!(r.get("take_up"), Some(Value::Map(_)))
}

/// The package entry of the manifest: the newer package, for a copy of `kind` (`installed`, `portable`) of the
/// test variant.
pub(crate) fn packages(package: &Path, variant: &str, kind: &str) -> Result<ManifestValue> {
    let name = package.file_name().unwrap_or_default().to_string_lossy();
    packages_named(package, &name, variant, kind)
}

/// As [`packages`], with the name `name` in its address.
pub(crate) fn packages_named(package: &Path, name: &str, variant: &str, kind: &str) -> Result<ManifestValue> {
    let url = format!("https://github.com/{GH_REPO}/releases/download/v{NEWER_THORON}/{name}");
    let entry = thoron_update_manifest::file_entry(package, &url)?;
    Ok(ManifestValue::map([(
        variant,
        ManifestValue::map([(kind, ManifestValue::map([("full", entry)]))]),
    )]))
}

/// The version a portable package (`.zip`) starts: the first line of its `ThoronPortable/Application/current`.
pub fn package_version(package: &Path) -> Result<String> {
    let unreadable = |e: thoron_release::zip::ZipError| Error::Value(format!("{}: {e:?}", package.display()));
    let mut z = thoron_release::zip::open(package).map_err(unreadable)?;
    let info = z
        .getinfo("ThoronPortable/Application/current")
        .cloned()
        .ok_or_else(|| Error::Value(format!("{} holds no Application/current", package.display())))?;
    let data = z.read(&info, None).map_err(unreadable)?;
    Ok(String::from_utf8_lossy(&data)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string())
}

/// `--portable` (ROADMAP P3.36): the Sandbox's folders: the older portable package, the stand-in's files (the
/// newer package and the signed manifest that names it for a portable copy), the programs it runs (from `tools`;
/// none for a test) and the Sandbox's configuration. The older and the newer version.
pub fn prepare_portable(
    package: &Path,
    newer_package: &Path,
    work: &Path,
    key: &[u8; 32],
    tools: Option<&Path>,
) -> Result<(String, String)> {
    let (older, newer) = (package_version(package)?, package_version(newer_package)?);
    if older == newer {
        return Err(Error::Value(format!("both packages start {older}")));
    }
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/www", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(package, &work.join("in/portable.zip"))?;
    let variant = variant_of(package);
    let next = work
        .join("in/www")
        .join(format!("thoron-{newer}-{variant}-portable.zip"));
    files::copy2(newer_package, &next)?;
    let (raw, sig) = st::signed_packages(
        &newer,
        packages(&next, variant, "portable")?,
        Some(&older),
        key,
        NEWER_THORON,
    )?;
    fs::write(work.join("in/www/update.json"), raw)?;
    fs::write(work.join("in/www/update.json.sig"), sig)?;
    files::write_text(&work.join("in/read_status.js"), READ_STATUS)?;
    if let Some(tools) = tools {
        shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools")).map_err(|e| Error::Os(e.0))?;
    }
    files::write_text(&work.join("thoron-test.wsb"), &wsb(work, "portable"))?;
    Ok((older, newer))
}

/// What went wrong with `--portable` (ROADMAP P3.36), in the order of the steps.
pub fn portable_problems(r: &Results, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    let get = |key: &str| r.get(key);
    let lines = |key: &str| -> Vec<String> { folders(get(key)).iter().map(text_of).collect() };
    if py::truthy_of(get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(get("error"))));
    }
    if lines("current_before") != [older] {
        out.push(format!(
            "unpack: current names {}, not {older}",
            py::str_of(get("current_before"))
        ));
    }
    if !py::truthy_of(get("server_running")) {
        out.push("the stand-in for github.com did not start".into());
    }
    if !(py::truthy_of(get("first_start")) && py::truthy_of(get("second_start"))) {
        out.push("two at once: the two browsers did not both start".into());
    }
    let ports = [DEVTOOLS, SECOND_DEVTOOLS];
    let texts: Vec<Vec<String>> = ports.iter().map(|port| lines(&format!("texts_{port}"))).collect();
    if !texts.iter().any(|t| t.last().is_some_and(|last| asks_relaunch(last))) {
        out.push(format!("two at once: neither line asked for a relaunch ({texts:?})"));
    }
    let log = lines("update_log");
    let events: Vec<&str> = log.iter().filter_map(|l| l.split_whitespace().nth(1)).collect();
    if !events.contains(&BUSY) {
        out.push(format!(
            "two at once: update.log has no look that found the update busy, so the two did not meet ({events:?})"
        ));
    }
    if !events.contains(&"installed") {
        out.push(format!("two at once: update.log has no install ({events:?})"));
    }
    for line in log.iter().filter(|l| l.contains("install_failed")) {
        out.push(format!("update.log: {line}"));
    }
    out.extend(st::downloads_problem(&log.join("\n"), older));
    let again = lines("again_texts");
    if py::truthy_of(get("again_on")) && again.last().is_none_or(|last| !asks_relaunch(last)) {
        out.push(format!(
            "again: the browser that found the update busy did not ask for a relaunch after its next look ({again:?})"
        ));
    }
    for line in texts.iter().flatten().chain(&again) {
        if line.contains("couldn't be installed") || line.contains("Chromium") {
            out.push(format!("a line says {line:?}"));
        }
    }
    if lines("current_after") != [newer, older] {
        out.push(format!(
            "relaunch: current names {}, not {newer} then {older}",
            py::str_of(get("current_after"))
        ));
    }
    let left = lines("folders_after");
    if !left.contains(&newer.to_string()) || left.iter().any(|f| f.ends_with(".staging")) {
        out.push(format!("relaunch: the Application folder holds {left:?}"));
    }
    if !(py::truthy_of(get("both_closed")) && py::truthy_of(get("third_start"))) {
        out.push("relaunch: the browsers did not close and the copy did not start again".into());
    }
    if lines("running_versions") != [newer] {
        out.push(format!(
            "relaunch: the copy runs {}, not {newer}",
            py::str_of(get("running_versions"))
        ));
    }
    let after = get("text_after").map(text_of).unwrap_or_default();
    if !st::up_to_date(&after) {
        out.push(format!("relaunch: the About page said {after:?}, not up to date"));
    }
    out
}

/// The run of `--portable` in Windows Sandbox: its findings and the two versions (older, newer).
pub fn run_portable(
    package: &Path,
    newer_package: &Path,
    work: &Path,
    key: &[u8; 32],
    timeout: f64,
    tools: &Path,
) -> Result<(Results, String, String)> {
    let (older, newer) = prepare_portable(package, newer_package, work, key, Some(tools))?;
    shared::start(&work.join("thoron-test.wsb"))?;
    let found = shared::wait(&work.join("out/results.json"), timeout);
    Ok((found, older, newer))
}

/// `prepare()`: the Sandbox's folders: the older installer, the stand-in's files (the newer installer, the
/// signed manifest), the programs it runs (from `tools`; none for a test), the script and the Sandbox's
/// configuration.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    older: &str,
    newer: &str,
    tools: Option<&Path>,
    ntlm_proxy: bool,
) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/install", "in/www", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )?;
    let package = work
        .join("in/www")
        .join(format!("thoron-{newer}-{}-installer.exe", variant_of(newer_installer)));
    files::copy2(newer_installer, &package)?;
    let (raw, sig) = st::signed_packages(
        newer,
        packages(&package, variant_of(newer_installer), "installed")?,
        Some(older),
        key,
        NEWER_THORON,
    )?;
    fs::write(work.join("in/www/update.json"), raw)?;
    fs::write(work.join("in/www/update.json.sig"), sig)?;
    files::write_text(&work.join("in/read_status.js"), READ_STATUS)?;
    if let Some(tools) = tools {
        shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools")).map_err(|e| Error::Os(e.0))?;
    }
    let mode = if ntlm_proxy { "ntlm" } else { "direct" };
    let config = wsb(work, mode);
    files::write_text(&work.join("thoron-test.wsb"), &config)?;
    Ok(())
}

/// The builds of the two installers (older, newer). ValueError: one has no version, or both the same.
pub fn versions(installer: &Path, newer_installer: &Path) -> Result<(String, String)> {
    let older = file_version(installer)?;
    let newer = file_version(newer_installer)?;
    if older.is_empty() || newer.is_empty() || older == newer {
        return Err(Error::Value(format!(
            "the two installers must be two builds ({}, {})",
            thoron_common::python::repr(&older),
            thoron_common::python::repr(&newer)
        )));
    }
    Ok((older, newer))
}

/// The run in Windows Sandbox: its findings and the two builds (older, newer).
pub fn run(
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    timeout: f64,
    ntlm_proxy: bool,
    tools: &Path,
) -> Result<(Results, String, String)> {
    let (older, newer) = versions(installer, newer_installer)?;
    prepare(
        installer,
        newer_installer,
        work,
        key,
        &older,
        &newer,
        Some(tools),
        ntlm_proxy,
    )?;
    shared::start(&work.join("thoron-test.wsb"))?;
    let found = shared::wait(&work.join("out/results.json"), timeout);
    Ok((found, older, newer))
}

/// The folders of a run's work folder that can hold a manifest the key signed and its signature, each from the work
/// folder with `/`, in the order they are cleared: the three of `--halt` and the stand-in's (`in\www`), then
/// `out\www`, where the script in the Sandbox puts each of those three in its turn for the stand-in to serve in
/// place of the first. The copies go last: once what they are made from is gone, a Sandbox that is still open can
/// put nothing more there.
pub fn signed_folders() -> Vec<&'static str> {
    let mut folders = cases::HALT_FOLDERS.to_vec();
    folders.extend(["in/www", "out/www"]);
    folders
}

/// What a run says of a Sandbox that is still open when the run is over.
pub const STILL_OPEN: &str = "Windows Sandbox is still open after the run: close it, then delete update.json and \
                              update.json.sig in out\\www of the work folder if its script wrote them there again";

/// Whether a Sandbox is still open `grace` seconds from now, looked at every 3 s until it is gone. The wait for a
/// run's results closes its Sandbox, but it returns as soon as it has told one that outstayed its own grace to go
/// (`close_sandbox`). While a Sandbox is open it holds the run's folders, and its script can copy a manifest of
/// `--halt` into out\www.
pub fn outstays(sandbox_running: &dyn Fn() -> bool, grace: f64) -> bool {
    let end = py::monotonic() + grace;
    while sandbox_running() {
        if py::monotonic() >= end {
            return true;
        }
        py::sleep(3.0);
    }
    false
}

/// What the key signed for a run, removed from its work folder once the run is over and the Sandbox closed, however
/// the run ended ([`st::forget_signed`], THREAT_MODEL U7): with `--manifest-key` the key is the release key. Returns
/// a line for each file that is still there, which is a problem of the run.
pub fn forget_signed(work: &Path) -> Vec<String> {
    st::forget_signed(work, &signed_folders())
}

/// `report_text()`: for `thoron-release release prepare --installed-update-check` (THREAT_MODEL U14): which build the
/// installed copy of which release updated itself to, and whether every step passed.
pub fn report_text(
    installer_name: &str,
    older: &str,
    newer: &str,
    binary_sha256: &str,
    ntlm_proxy: bool,
    found: &[String],
) -> String {
    let mut lines = vec![
        "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)".to_string(),
        format!("Build: {newer}"),
        format!("From: {older}"),
        thoron_qa::binary::line(binary_sha256),
        format!("Previous installer: {installer_name}"),
        format!(
            "Route: {}",
            if ntlm_proxy {
                "a proxy that asks for a Windows (NTLM) sign-in"
            } else {
                "direct"
            }
        ),
    ];
    lines.extend(found.iter().map(|f| format!("Problem: {f}")));
    lines.push(format!(
        "SANDBOX BROWSER UPDATE CHECK: {}",
        if found.is_empty() { "PASSED" } else { "FAILED" }
    ));
    lines.join("\n") + "\n"
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).help("the older build's installer, installed first"),
        Opt::new("--newer", Kind::Text)
            .required()
            .help("the newer build's installer (its portable package with --portable), offered as the update"),
        Opt::new("--portable", Kind::Text).help(
            "the older build's portable package: two browsers of it update it at once (ROADMAP P3.36), in place \
             of an install",
        ),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; shared with the Sandbox"),
        Opt::new("--manifest-key", Kind::Text).help("sign with this private key (a release build trusts Thoron's)"),
        Opt::new("--through-ntlm-proxy", Kind::Flag)
            .help("every request through a proxy that asks for a Windows (NTLM) sign-in (ROADMAP P4.3)"),
        Opt::new("--report", Kind::Text).help(
            "write the result for thoron-release release prepare --installed-update-check, with the SHA-256 of \
                 the chrome.dll it updated to (binary_sha256)",
        ),
        Opt::new("--modes", Kind::Flag).help(
            "in place of the update: the mode chosen on the About page and what the next look and the daily task do, \
             then the notice once the update addresses are blocked and the Sandbox's clock is moved (ROADMAP P3.26, \
             P3.32)",
        ),
        Opt::new("--metered", Kind::Flag).help(
            "in place of the update: a build made for tests told that its network is metered; the look tells, the app menu shows \
             the release, nothing downloads (ROADMAP P3.33)",
        ),
        Opt::new("--every-user", Kind::Flag).help(
            "in place of the update: installed for every user and offered a critical release; it stands out, \
             nothing installs, and the moved clock brings the notice (ROADMAP P3.33, P3.44)",
        ),
        Opt::new("--halt", Kind::Flag).help(
            "in place of the update: a halted release, signed again with a higher serial to name the last good \
             release; the copy on the good release installs nothing, and the copy on the halted release stays and \
             says it is newer (ROADMAP P3.29)",
        ),
        Opt::new("--published", Kind::Flag).help(
            "in place of the update: the last published release, installed with the network on and set to Automatic on \
             its About page, is updated to the newest one on GitHub by its daily task (ROADMAP P3.26), and goes \
             back from its About page (P3.27)",
        ),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-browser-update-check";
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let portable = a.get("--portable").map(PathBuf::from);
    let chosen: Vec<Case> = Case::ALL.into_iter().filter(|case| a.flag(&case.option())).collect();
    let refused = if a.flag("--published") {
        [
            "--portable",
            "--through-ntlm-proxy",
            "--report",
            "--manifest-key",
            "--modes",
            "--metered",
            "--every-user",
            "--halt",
        ]
        .into_iter()
        .find(|name| a.get(name).is_some() || a.flag(name))
        .map(|name| format!("--published takes no {name}"))
        .or_else(|| {
            a.get("--installer")
                .is_none()
                .then(|| "--published needs --installer".to_string())
        })
    } else if let Some(case) = chosen.first() {
        if chosen.len() > 1 {
            Some(format!(
                "give one of --modes, --metered, --every-user and --halt, not {}",
                chosen.len()
            ))
        } else {
            ["--portable", "--through-ntlm-proxy", "--report"]
                .into_iter()
                .find(|name| a.get(name).is_some() || a.flag(name))
                .map(|name| format!("{} takes no {name}", case.option()))
                .or_else(|| {
                    a.get("--installer")
                        .is_none()
                        .then(|| format!("{} needs --installer", case.option()))
                })
        }
    } else if portable.is_some() {
        ["--installer", "--through-ntlm-proxy", "--report"]
            .into_iter()
            .find(|name| a.get(name).is_some() || a.flag(name))
            .map(|name| format!("--portable takes no {name}"))
    } else {
        a.get("--installer")
            .is_none()
            .then(|| "give --installer, or --portable".to_string())
    };
    if let Some(text) = refused {
        let prog = format!("{} {command}", shared::PROGRAM);
        let usage = thoron_common::pyargs::usage(&prog, &opts, None);
        let _ = write!(err, "{usage}\n{prog}: error: {text}\n");
        return 2;
    }
    if !cfg!(windows) {
        let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: not on Windows, nothing to check");
        return 0;
    }
    let hooks = uc::Hooks::real();
    if a.flag("--published") {
        let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.get(name).unwrap_or_default()));
        return match published::run(
            &hooks,
            &resolve("--installer"),
            &resolve("--newer"),
            &resolve("--work"),
            a.float("--timeout").unwrap_or(published::TIMEOUT),
            &shared::tools_folder(&a),
        ) {
            Ok((r, older, newer)) => published::report(&r, &older, &newer, out),
            Err(e) => {
                let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: FAILED ({e})");
                1
            }
        };
    }
    let mut key = st::test_key();
    if let Some(file) = a.get("--manifest-key") {
        match thoron_update_manifest::read_private_key(Path::new(file)) {
            Ok(read) => key = read,
            Err(e) => {
                let kind = match e {
                    thoron_update_manifest::Error::Os(_) => "OSError",
                    _ => "ValueError",
                };
                let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: the key could not be read ({kind})");
                return 1;
            }
        }
    }
    let tools = shared::tools_folder(&a);
    for (name, package) in PROGRAMS {
        if !shared::program(&tools, name).is_file() {
            return SystemExit(format!(
                "--tools {} has no {name}.exe (cargo build --release -p {package} builds it)",
                tools.display()
            ))
            .exit(err);
        }
    }
    if let Some(why) = uc::sandbox_refusal(&hooks) {
        let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: FAILED ({why})");
        return 1;
    }
    let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.get(name).unwrap_or_default()));
    let (work, newer_file) = (resolve("--work"), resolve("--newer"));
    let installer = PathBuf::from(a.get("--installer").unwrap_or_default());
    let ntlm_proxy = a.flag("--through-ntlm-proxy");
    let case = chosen.first().copied();
    let timeout = |usual: f64| a.float("--timeout").unwrap_or(usual);
    // the run, whichever it is
    let ran = match (case, &portable) {
        (Some(case), _) => cases::run(
            case,
            &resolve("--installer"),
            &newer_file,
            &work,
            &key,
            timeout(3600.0),
            &tools,
        ),
        (None, Some(package)) => run_portable(
            &thoron_common::paths::resolve(package),
            &newer_file,
            &work,
            &key,
            timeout(1800.0),
            &tools,
        ),
        (None, None) => run(
            &resolve("--installer"),
            &newer_file,
            &work,
            &key,
            timeout(1800.0),
            ntlm_proxy,
            &tools,
        ),
    };
    // what the key signed for the run does not outlast it, however the run ended. The Sandbox goes first, as far as
    // it can be waited for. A file that is still there, and a Sandbox that is, are problems of the run, said with
    // its other lines
    let open = outstays(hooks.sandbox_running, 30.0);
    let mut left = forget_signed(&work);
    if open {
        left.push(STILL_OPEN.to_string());
    }
    let (r, older, newer) = match ran {
        Ok(done) => done,
        Err(e) => {
            for line in &left {
                let _ = writeln!(err, "{line}");
            }
            // the update of an installed copy tells what is no fault of its files or its values apart
            if case.is_some() || portable.is_some() || e.is_os() || matches!(e, Error::Value(_)) {
                let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: FAILED ({e})");
            } else {
                let _ = writeln!(err, "{}: {e}", e.kind());
            }
            return 1;
        }
    };
    let mut found = match (case, &portable) {
        (Some(case), _) => cases::problems(&r, case, &older, &newer),
        (None, Some(_)) => portable_problems(&r, &older, &newer),
        (None, None) => problems(&r, &older, &newer, ntlm_proxy),
    };
    found.extend(left);
    if let Some(case) = case {
        return cases::report(&r, case, &older, &newer, &found, out);
    }
    if portable.is_some() {
        let _ = writeln!(out, "{}", first_chars(&py::dumps_indent(&Value::Map(r), 1), 4000));
        for problem in &found {
            let _ = writeln!(out, "FAIL  {problem}");
        }
        if let Some(note) = st::downloads_note(&older) {
            let _ = writeln!(out, "NOTE  {note}");
        }
        let verdict = if found.is_empty() {
            "PASSED".to_string()
        } else {
            format!("FAILED ({} problem(s))", found.len())
        };
        let _ = writeln!(
            out,
            "SANDBOX BROWSER UPDATE CHECK (portable, two at once, {older} to {newer}): {verdict}"
        );
        return u8::from(!found.is_empty());
    }
    let mut shown = r.clone();
    shown.remove("compare");
    let _ = writeln!(out, "{}", first_chars(&py::dumps_indent(&Value::Map(shown), 1), 3000));
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    if !waited_its_turn(&r) {
        let _ = writeln!(
            out,
            "NOTE  {older} did not wait its turn: a build before Thoron 0.1.11 has no staged take-up (ROADMAP P3.29)"
        );
    }
    let verdict = if found.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", found.len())
    };
    let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK ({older} to {newer}): {verdict}");
    if let Some(report) = a.get("--report") {
        let name = installer
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // the hash the Sandbox read of the binary it updated to
        let binary = r
            .get(thoron_qa::binary::FIELD)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        let text = report_text(&name, &older, &newer, &binary, ntlm_proxy, &found);
        if let Err(e) = files::write_text(Path::new(report), &text) {
            let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
            return 1;
        }
    }
    if found.is_empty() {
        0
    } else {
        1
    }
}

// --- inside the Sandbox --------------------------------------------------------------------------------------

/// A file of the shared output folder, inside the Sandbox.
fn out_file(name: &str) -> PathBuf {
    PathBuf::from(format!("{SANDBOX_INSIDE}\\out\\{name}"))
}

/// The time of day as `time.strftime("%H:%M:%S")` gives it (local time).
#[cfg(windows)]
pub fn clock() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeParts {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SystemTimeParts);
    }
    let mut t = SystemTimeParts::default();
    // SAFETY: GetLocalTime fills the SYSTEMTIME it is given, which lives on this stack for the call.
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// The time of day as `time.strftime("%H:%M:%S")` gives it (here in UTC: the Sandbox is Windows).
#[cfg(not(windows))]
pub fn clock() -> String {
    let t = py::gmtime(py::time());
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// A line added to a log file, as Python's `path.open("a", encoding="utf-8")` writes it; Err is the OSError
/// Python raised.
fn append_line(path: &Path, text: &str) -> Result<()> {
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| files::open_error(&e, path))?;
    file.write_all(format!("{text}{}", files::LINESEP).as_bytes())
        .map_err(|e| {
            // a write to an open file: open()'s words, without the file's name
            let text = files::open_error(&e, path).to_string();
            let named = format!(": {}", thoron_common::python::repr(&files::py_path(path)));
            Error::Os(text.strip_suffix(&named).unwrap_or(&text).to_string())
        })
}

/// `serve-github <port> <mode> <pin file>`: github.com on the Sandbox's 127.0.0.1 (the files of in\www by their
/// names, under the release paths, with a file in out\www of the same name served in its place) with a
/// certificate made now; with the mode `ntlm` also the proxy on port 3128 that asks for an NTLM sign-in. The
/// hash of the certificate's public key goes to the pin file once both listen.
pub fn serve_github_main(args: &[String]) -> u8 {
    let (Some(port), Some(mode), Some(pin)) = (args.first().and_then(|p| py::int(p)), args.get(1), args.get(2)) else {
        eprintln!("usage: {INSIDE_PROGRAM} serve-github <port> <direct|ntlm> <pin file>");
        return 2;
    };
    let port = port as u16;
    let www = PathBuf::from(format!("{SANDBOX_INSIDE}\\in\\www"));
    let over = PathBuf::from(format!("{SANDBOX_INSIDE}\\out\\www"));
    match serve_github(
        port,
        mode == "ntlm",
        Path::new(pin),
        &www,
        &over,
        &out_file("served.txt"),
        &out_file("proxy.txt"),
    ) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("serve-github: {e}");
            1
        }
    }
}

/// The stand-in for github.com, for ever: see [`serve_github_main`].
pub fn serve_github(
    port: u16,
    ntlm: bool,
    pin: &Path,
    www: &Path,
    over: &Path,
    log: &Path,
    proxy_log: &Path,
) -> io::Result<()> {
    // the SERVE script's order: the proxy's server, the stand-in's, then the stand-in's certificate; both servers'
    // sockets as their classes made them (allow_reuse_address, listen(5))
    let loopback = |port: u16| SocketAddr::from(([127, 0, 0, 1], port));
    if ntlm {
        let proxy = thoron_common::net::tcp_server(loopback(PROXY_PORT), true)?;
        let proxy_log = proxy_log.to_path_buf();
        thread::spawn(move || {
            for conn in proxy.incoming().flatten() {
                let proxy_log = proxy_log.clone();
                thread::spawn(move || proxy_connection(conn, port, &proxy_log));
            }
        });
    }
    let listener = thoron_common::net::tcp_server(loopback(port), true)?;
    let now = tls::now();
    let certificate = tls::Certificate::self_signed(
        "github.com",
        &[tls::Name::Dns("github.com".into())],
        now - 86400,
        now + 2 * 86400,
    )?;
    let server = tls::Server::new(&certificate)?;
    // written whole under another name first, so the script never reads half of it
    let part = pin.with_extension("part");
    fs::write(&part, certificate.spki_pin())?;
    fs::rename(&part, pin)?;
    // the SERVE script's ThreadingHTTPServer with its handler (HTTP/1.1, do_GET only), its socket wrapped in TLS:
    // here the TLS of each connection is taken off in front of the same server on a port of its own
    let files = serve_files(www, over, log)?;
    let inner = files.port();
    for conn in listener.incoming().flatten() {
        let server = server.clone();
        thread::spawn(move || {
            if let Ok(stream) = server.accept(conn) {
                pump(stream, inner);
            }
        });
    }
    Ok(())
}

/// What one TLS connection sends goes to the server on `inner`, and what that answers goes back, until either
/// side ends; one thread, each side read with a short wait (TLS keeps a record it has half read).
fn pump(mut outer: tls::TlsStream<TcpStream>, inner: u16) {
    let Ok(mut plain) = TcpStream::connect(("127.0.0.1", inner)) else {
        return;
    };
    let wait = Some(Duration::from_millis(20));
    if outer.get_mut().set_read_timeout(wait).is_err() || plain.set_read_timeout(wait).is_err() {
        return;
    }
    let mut block = vec![0u8; 1 << 16];
    let mut outer_open = true;
    loop {
        let mut moved = false;
        if outer_open {
            match outer.read(&mut block) {
                Ok(0) => {
                    outer_open = false;
                    let _ = plain.shutdown(Shutdown::Write);
                }
                Ok(n) => {
                    if plain.write_all(&block[..n]).is_err() {
                        break;
                    }
                    moved = true;
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        match plain.read(&mut block) {
            Ok(0) => break,
            Ok(n) => {
                if outer.write_all(&block[..n]).and_then(|()| outer.flush()).is_err() {
                    break;
                }
                moved = true;
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        if !moved && !outer_open {
            thread::sleep(Duration::from_millis(5));
        }
    }
    let _ = outer.shutdown();
}

/// Where `buffered` holds a whole head (`\r\n\r\n`).
fn head_end(buffered: &[u8]) -> Option<usize> {
    buffered.windows(4).position(|w| w == b"\r\n\r\n")
}

/// The next request's head (without its blank line) from the connection; None at its end; Err is what `recv`
/// raised.
fn read_head(stream: &mut dyn Read, buffered: &mut Vec<u8>) -> std::result::Result<Option<Vec<u8>>, String> {
    loop {
        if let Some(at) = head_end(buffered) {
            let head = buffered[..at].to_vec();
            buffered.drain(..at + 4);
            return Ok(Some(head));
        }
        let mut block = [0u8; 4096];
        match stream.read(&mut block) {
            Ok(0) => return Ok(None),
            Ok(n) => buffered.extend_from_slice(&block[..n]),
            Err(e) => return Err(socket_raised(&e)),
        }
    }
}

/// What Python's socket with a time limit raised for `error`: "TimeoutError: timed out" when the limit passed,
/// else the OSError of the system's error ("ConnectionResetError: [WinError 10054] ...").
fn socket_raised(error: &io::Error) -> String {
    if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) {
        "TimeoutError: timed out".to_string()
    } else {
        http::raised_by(error)
    }
}

/// `conn.sendall(data)`; Err is what it raised.
fn sendall(conn: &mut TcpStream, data: &[u8]) -> std::result::Result<(), String> {
    conn.write_all(data).map_err(|e| socket_raised(&e))
}

/// The file a request asks for: in `www` by the last part of its path, under the release paths only. Err is
/// what pathlib's `is_file()` raised (an error of `stat` that is not "not there").
pub fn release_file(path: &str, www: &Path) -> Result<Option<PathBuf>> {
    if !path.starts_with("/KuchiSofts/thoron/releases/") {
        return Ok(None);
    }
    let name = path.rsplit('/').next().unwrap_or("");
    let file = join_name(www, name);
    let is_file = stat(&file)?.is_some_and(|meta| meta.is_file());
    Ok((is_file && file.parent() == Some(www)).then_some(file))
}

/// `sorted(p.name for p in APP.iterdir() if p.is_dir()) if APP.is_dir() else []`: each name as Python's str of
/// it, a lone surrogate kept (json.dumps writes it `\udXXX`), in code point order.
pub(crate) fn app_folders(app: &Path) -> Result<Vec<Text>> {
    let mut folders = Vec::new();
    if stat(app)?.is_some_and(|meta| meta.is_dir()) {
        let listed = |e: io::Error| files::os_error(&e, app);
        for entry in fs::read_dir(app).map_err(listed)? {
            let entry = entry.map_err(listed)?;
            if stat(&entry.path())?.is_some_and(|meta| meta.is_dir()) {
                folders.push(Text::from_os(&entry.file_name()));
            }
        }
    }
    folders.sort();
    Ok(folders)
}

/// `stat` as pathlib's `is_file()` and `is_dir()` use it: None for "not there", any other error raised.
fn stat(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if stat_ignored(&e) => Ok(None),
        Err(e) => Err(files::os_error(&e, path)),
    }
}

/// `WWW / name` as pathlib joins them (`ntpath.join` on Windows): a name with a drive of its own ("c:x") goes on
/// under `www`, with the name's drive, when it is www's drive in any case; another drive stands alone.
fn join_name(www: &Path, name: &str) -> PathBuf {
    let mut chars = name.chars();
    if let (true, Some(letter), Some(':')) = (cfg!(windows), chars.next(), chars.next()) {
        let base = www.to_string_lossy();
        let mut own = base.chars();
        if letter != '\\' {
            return match (own.next(), own.next()) {
                (Some(drive), Some(':')) if drive.to_lowercase().eq(letter.to_lowercase()) => {
                    PathBuf::from(format!("{letter}:{}", own.as_str())).join(chars.as_str())
                }
                _ => PathBuf::from(name),
            };
        }
    }
    www.join(name)
}

/// Whether pathlib answers False for an error of `stat` (its `_ignore_error`: ENOENT, ENOTDIR, EBADF, ELOOP, and
/// Windows' 21, 123 and 1921); any other is raised.
fn stat_ignored(error: &io::Error) -> bool {
    let Some(code) = error.raw_os_error() else {
        // not the system's: a NUL in the name, Python's ValueError, which is_file() answers False for
        return true;
    };
    if cfg!(windows) {
        let errno = thoron_common::python::winerror_to_errno(code);
        [2, 9, 20, 114].contains(&errno) || [21, 123, 1921].contains(&code)
    } else {
        [2, 9, 20, 40].contains(&code)
    }
}

/// The SERVE script's server without its TLS: `http.server.ThreadingHTTPServer` on 127.0.0.1 and a free port, its
/// handler answering in HTTP/1.1 with `do_GET` only. A release file is sent (update.json after 4 s, an .exe at
/// about 30 MB a second), from `over` when it has a file of that name, else from `www`; anything else gets a 404;
/// each GET is logged with its status. What `do_GET` raised ends its connection, and the server reports it on
/// stderr as socketserver's `handle_error()` does; only the sending of a file's bytes catches its OSError.
pub fn serve_files(www: &Path, over: &Path, log: &Path) -> io::Result<http::Server> {
    let handling = http::Handling {
        protocol: http::Protocol::Http11,
        methods: Some(&["GET"]),
        read_body: false,
        ..http::Handling::default()
    };
    let (www, over, log) = (www.to_path_buf(), over.to_path_buf(), log.to_path_buf());
    http::Server::start_handling(0, handling, move |request, reply| {
        let found = release_file(&request.path, &over).and_then(|in_over| match in_over {
            Some(file) => Ok(Some(file)),
            None => release_file(&request.path, &www),
        });
        let file = match found {
            Ok(file) => file,
            Err(e) => return reply.fail(e.line()),
        };
        let line = format!("{} {}", if file.is_some() { 200 } else { 404 }, request.path);
        if let Err(e) = append_line(&log, &line) {
            return reply.fail(e.line());
        }
        let Some(file) = file else {
            reply.send_response(404);
            reply.send_header("Content-Length", "0");
            if let Err(e) = reply.end_headers() {
                reply.fail_os(&e);
            }
            return;
        };
        let data = match fs::read(&file) {
            Ok(data) => data,
            Err(e) => return reply.fail(files::open_error(&e, &file).line()),
        };
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // slower than a loopback, as in the portable check: "checking" and the percentages get time to be seen
        if name == "update.json" {
            py::sleep(4.0);
        }
        reply.send_response(200);
        reply.send_header("Content-Type", "application/octet-stream");
        reply.send_header("Content-Length", &data.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if let Err(e) = reply.end_headers() {
            return reply.fail_os(&e);
        }
        for chunk in data.chunks(1 << 20) {
            // `except OSError: pass`
            if reply.write(chunk).is_err() {
                reply.caught();
                return;
            }
            // about 30 MB a second; for the portable package too, so that two looks of one copy meet (P3.36)
            if name.ends_with(".exe") || name.ends_with(".zip") {
                py::sleep(1.0 / 30.0);
            }
        }
    })
}

/// `challenge()`: an NTLM challenge (MS-NLMP 2.2.1.2) for a made-up domain, so that Windows answers with its
/// account; `now` in seconds since 1970, `nonce` the server's 8 random bytes.
pub fn challenge(now: f64, nonce: [u8; 8]) -> Vec<u8> {
    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    fn av(id: u16, value: &[u8]) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        out.extend_from_slice(value);
        out
    }
    let name = utf16("THORONTEST");
    let stamp = (((now + 11644473600.0) * 10000000.0) as u64).to_le_bytes();
    let mut info = av(2, &name);
    info.extend(av(1, &utf16("PROXY")));
    info.extend(av(4, &utf16("thoron.test")));
    info.extend(av(3, &utf16("proxy.thoron.test")));
    info.extend(av(7, &stamp));
    info.extend(av(0, b""));
    let flags: u32 = 0xE2898205;
    let head: u32 = 56;
    let mut msg = b"NTLMSSP\0".to_vec();
    msg.extend_from_slice(&2u32.to_le_bytes());
    msg.extend_from_slice(&(name.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(name.len() as u16).to_le_bytes());
    msg.extend_from_slice(&head.to_le_bytes());
    msg.extend_from_slice(&flags.to_le_bytes());
    msg.extend_from_slice(&nonce);
    msg.extend_from_slice(&[0u8; 8]);
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(head + name.len() as u32).to_le_bytes());
    msg.extend_from_slice(&[10, 0, 0x61, 0x4A, 0, 0, 0, 15]);
    msg.extend_from_slice(&name);
    msg.extend_from_slice(&info);
    msg
}

/// `proxy_note()`: what happened, never what was in it: an NTLM answer holds the account's name and a hash of its
/// password.
fn proxy_note(log: &Path, text: &str) -> std::result::Result<(), String> {
    append_line(log, &format!("{} {text}", clock())).map_err(|e| e.line())
}

/// The proxy's socketserver for one connection: [`proxy_handle`], what it raised reported on stderr as
/// `handle_error()` reports it, then `shutdown_request()` (the sending side shut, the connection closed).
pub fn proxy_connection(conn: TcpStream, upstream: u16, log: &Path) {
    let client = conn.peer_addr();
    let closer = conn.try_clone();
    if let Err(raised) = proxy_handle(conn, upstream, log) {
        if let Ok(client) = client {
            let _ = io::stderr().write_all(http::error_report(client, &raised).as_bytes());
        }
    }
    if let Ok(closer) = closer {
        let _ = closer.shutdown(Shutdown::Write);
    }
}

/// `Proxy.handle()`: CONNECT github.com:443 only, and only after an NTLM sign-in on the same connection; then the
/// connection is a tunnel to the stand-in on `upstream` until it ends or 120 s pass without a byte. Err is what
/// it raised, as the last line of its traceback.
pub fn proxy_handle(mut conn: TcpStream, upstream: u16, log: &Path) -> std::result::Result<(), String> {
    // conn.settimeout(60): sending as well as receiving
    let limit = Some(Duration::from_secs(60));
    let _ = conn.set_read_timeout(limit);
    let _ = conn.set_write_timeout(limit);
    let mut buffered: Vec<u8> = Vec::new();
    loop {
        let Some(head) = read_head(&mut conn, &mut buffered)? else {
            return Ok(());
        };
        let head: String = head.iter().map(|&b| b as char).collect();
        let lines: Vec<&str> = head.split("\r\n").collect();
        let parts = py::split(lines[0]);
        if parts.len() != 3 || parts[0] != "CONNECT" || parts[1] != "github.com:443" {
            let shown: Vec<String> = parts.iter().take(2).map(|p| p.to_string()).collect();
            proxy_note(log, &format!("refused {}", thoron_common::python::list(&shown)))?;
            sendall(&mut conn, b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")?;
            return Ok(());
        }
        let auth = lines[1..]
            .iter()
            .find(|l| l.to_ascii_lowercase().starts_with("proxy-authorization:"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| py::strip(v).to_string())
            .unwrap_or_default();
        if !auth.starts_with("NTLM ") {
            proxy_note(log, "asked for an NTLM sign-in")?;
            sendall(
                &mut conn,
                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM\r\n\
                  Content-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n",
            )?;
            continue;
        }
        // base64.b64decode(auth[5:]): binascii.Error for bad padding, ValueError for a character not ASCII
        let message = thoron_common::base64::decode_text(&auth[5..], false).map_err(|e| {
            let class = if auth[5..].is_ascii() {
                "binascii.Error"
            } else {
                "ValueError"
            };
            format!("{class}: {e}")
        })?;
        let kind = if message.starts_with(b"NTLMSSP\0") {
            match message.get(8..12) {
                Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                None => return Err("struct.error: unpack requires a buffer of 4 bytes".into()),
            }
        } else {
            0
        };
        proxy_note(log, &format!("NTLM message {kind}"))?;
        if kind == 1 {
            let mut nonce = [0u8; 8];
            files::urandom(&mut nonce).map_err(|e| http::raised_by(&e))?;
            let encoded = base64::engine::general_purpose::STANDARD.encode(challenge(py::time(), nonce));
            let reply = format!(
                "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM {encoded}\r\n\
                 Content-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n"
            );
            sendall(&mut conn, reply.as_bytes())?;
            continue;
        }
        if kind != 3 {
            sendall(
                &mut conn,
                b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
            )?;
            return Ok(());
        }
        break;
    }
    proxy_note(log, "tunnel to github.com:443")?;
    // socket.create_connection(("127.0.0.1", UPSTREAM)): no time limit
    let mut far = TcpStream::connect(("127.0.0.1", upstream)).map_err(|e| http::raised_by(&e))?;
    sendall(&mut conn, b"HTTP/1.1 200 Connection established\r\n\r\n")?;
    if !buffered.is_empty() {
        far.write_all(&buffered).map_err(|e| http::raised_by(&e))?;
    }
    // its errors end it quietly (`except OSError: return`)
    tunnel(conn, far, Duration::from_secs(120));
    Ok(())
}

/// Bytes both ways between two connections until one ends or `idle` passes without a byte either way.
fn tunnel(a: TcpStream, b: TcpStream, idle: Duration) {
    let last = Arc::new(Mutex::new(Instant::now()));
    let stop = Arc::new(AtomicBool::new(false));
    let pump = move |mut from: TcpStream, mut to: TcpStream, last: Arc<Mutex<Instant>>, stop: Arc<AtomicBool>| {
        let _ = from.set_read_timeout(Some(Duration::from_secs(1)));
        let mut block = vec![0u8; 65536];
        while !stop.load(Ordering::SeqCst) {
            match from.read(&mut block) {
                Ok(0) => break,
                Ok(n) => {
                    if to.write_all(&block[..n]).is_err() {
                        break;
                    }
                    if let Ok(mut at) = last.lock() {
                        *at = Instant::now();
                    }
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if last.lock().map(|at| at.elapsed() >= idle).unwrap_or(true) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        stop.store(true, Ordering::SeqCst);
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    };
    let (Ok(a2), Ok(b2)) = (a.try_clone(), b.try_clone()) else {
        return;
    };
    let (last2, stop2) = (last.clone(), stop.clone());
    let other = thread::spawn(move || pump(b2, a2, last2, stop2));
    pump(a, b, last, stop);
    let _ = other.join();
}

/// `drive <update|again|after|close> <port> <file>`: the browser's About page through DevTools, with real socket
/// time limits (PowerShell's own sockets hung there twice); `update` waits for the relaunch request (`again` the
/// same, after a blank page), `after` for "up to date", `close` ends the browser as from its menu. Each writes what
/// it saw to the JSON file it is given.
pub fn drive_main(args: &[String]) -> u8 {
    let (Some(what), Some(port), Some(file)) = (args.first(), args.get(1).and_then(|p| py::int(p)), args.get(2)) else {
        eprintln!(
            "usage: {INSIDE_PROGRAM} drive <update|again|after|close|look|press|mode> <port> <file> [<words|mode>]"
        );
        return 2;
    };
    let read = match files::read_text_py(Path::new(&format!("{SANDBOX_INSIDE}\\in\\read_status.js"))) {
        Ok(read) => read,
        Err(e) => {
            eprintln!("{}", e.line());
            return 1;
        }
    };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let mut drive = Drive {
        port: port as u16,
        read,
        app: PathBuf::from(home).join("AppData/Local/Thoron/Application"),
        out: PathBuf::from(file),
        trace: out_file("trace.txt"),
        served: out_file("served.txt"),
        found: Map::new(),
    };
    let done = match args.get(3) {
        Some(arg) => drive.run_with(what, arg),
        None => drive.run(what),
    };
    match done {
        Ok(()) => 0,
        // the last save() raised: the script ended with its traceback
        Err(e) => {
            eprintln!("{}", e.line());
            1
        }
    }
}

/// What `drive` reads and keeps.
pub struct Drive {
    pub port: u16,
    /// The script that reads the update line (read_status.js).
    pub read: String,
    /// Thoron's Application folder.
    pub app: PathBuf,
    /// The JSON file of what it saw.
    pub out: PathBuf,
    /// The trace of the run.
    pub trace: PathBuf,
    /// The stand-in's log of what it was asked for (`served.txt`).
    pub served: PathBuf,
    pub found: Map,
}

fn list_of<'a>(found: &'a mut Map, key: &str) -> &'a mut Vec<Value> {
    let entry = found.entry(key.to_string()).or_insert_with(|| json!([]));
    if !entry.is_array() {
        *entry = json!([]);
    }
    entry.as_array_mut().expect("an array")
}

/// How a look that found no update line is noted.
const NOT_SHOWN: &str = "line not shown: ";

/// The page's line was read for the first time: the looks before it came while the page was still being drawn, and
/// are taken out of the notes. A line that goes away later stays noted.
pub(crate) fn drop_not_shown(errors: &mut Vec<Value>) {
    errors.retain(|e| !e.as_str().is_some_and(|text| text.starts_with(NOT_SHOWN)));
}

fn kind_and_text(e: &Error) -> String {
    format!("{}: {e}", shared::type_name(e))
}

/// `tab["webSocketDebuggerUrl"]`.
fn socket_url(target: &Value) -> Result<String> {
    thoron_qa::cdp::address(py::index_of(target, "webSocketDebuggerUrl")?)
}

impl Drive {
    /// A drive with an argument (ROADMAP P3.26, P3.32, P3.33), `look <words>`: About opened and its line read until
    /// it says [`cases::words_of`] (up to two minutes, an install fifteen); `press <words>`: Check again pressed, then the same; `mode
    /// <mode>`: the mode chosen on the page, then the line read once. Each keeps the last line, the line under it
    /// (`note`) and the mode switch's value (`switch`); what it saw is saved at the end, whatever happened.
    pub fn run_with(&mut self, what: &str, arg: &str) -> Result<()> {
        self.found = Map::new();
        for key in ["texts", "beats", "errors"] {
            self.found.insert(key.into(), json!([]));
        }
        let done = match what {
            "look" => self.open_about().and_then(|()| self.look(arg)),
            "press" => self.press_check_again().and_then(|pressed| {
                self.found.insert("pressed".into(), json!(pressed));
                self.look(arg)
            }),
            "mode" => self.evaluate(&st::js_set_mode(arg)).and_then(|set| {
                self.found.insert("set".into(), json!(set));
                py::sleep(3.0);
                let line = self.line()?;
                self.found.insert("last".into(), json!(line));
                self.read_below()
            }),
            _ => Ok(()),
        };
        if let Err(e) = done {
            let text = format!("{what}: {}", kind_and_text(&e));
            list_of(&mut self.found, "errors").push(json!(text));
        }
        self.save()
    }

    /// The line read until it says the words of `key`: the last line, the note under it and the switch kept. An
    /// install (`relaunch`) is waited for as long as `update` waits for it.
    fn look(&mut self, key: &str) -> Result<()> {
        let seconds = if key == "relaunch" { 900.0 } else { 120.0 };
        let last = self.wait(seconds, &|t| cases::words_of(key, t))?;
        self.found.insert("last".into(), json!(last));
        // the page draws the switch by itself, maybe after the line
        py::sleep(3.0);
        self.read_below()
    }

    /// The line under the status (`note`, ROADMAP P3.32) and the mode switch's value (`switch`, "" without one).
    fn read_below(&mut self) -> Result<()> {
        let note = self.evaluate(&st::js_note())?;
        self.found.insert("note".into(), json!(note));
        let switch = self.evaluate(&st::js_switch())?;
        self.found.insert("switch".into(), json!(switch));
        Ok(())
    }

    /// The whole drive: what it saw is saved at the end, whatever happened; Err is what that last save raised.
    pub fn run(&mut self, what: &str) -> Result<()> {
        self.found = Map::new();
        for key in ["texts", "beats", "errors"] {
            self.found.insert(key.into(), json!([]));
        }
        // "again" (--portable): the About page left first, so that opening it again is a new look of its own
        let left = if what == "again" { self.leave_page() } else { Ok(()) };
        let done = match what {
            "update" | "again" => left.and_then(|()| self.open_about()).and_then(|()| {
                let mut last = self.wait(900.0, &|t| asks_relaunch(t) || waits_its_turn(t))?;
                if waits_its_turn(&last) {
                    // P3.29: the copy waits its turn; what it held then, and Check again pressed, as a person asks
                    let turn = self.turn(&last)?;
                    let pressed = turn["pressed"] == json!("pressed");
                    self.found.insert("take_up".into(), turn);
                    self.save()?;
                    if pressed {
                        last = self.wait(900.0, &asks_relaunch)?;
                    }
                }
                self.found.insert("last".into(), json!(last));
                Ok(())
            }),
            "after" => self.open_about().and_then(|()| {
                let last = self.wait(90.0, &st::up_to_date)?;
                self.found.insert("last".into(), json!(last));
                Ok(())
            }),
            "close" => self.close(),
            _ => Ok(()),
        };
        if let Err(e) = done {
            let text = format!("{what}: {}", kind_and_text(&e));
            list_of(&mut self.found, "errors").push(json!(text));
        }
        self.save()
    }

    fn save(&self) -> Result<()> {
        files::write_text_py(&self.out, &py::dumps_indent(&Value::Map(self.found.clone()), 1))
    }

    fn trace(&self, text: &str) -> Result<()> {
        append_line(&self.trace, &format!("{} drive: {text}", clock()))
    }

    /// `[t for t in json.load(r) if t.get("type") == kind]`: Python's iteration and get.
    fn targets(&self) -> Result<Vec<Value>> {
        let all = http::get_json(&format!("http://127.0.0.1:{}/json/list", self.port), 10.0)?;
        let mut pages = Vec::new();
        for t in py::iter_of(&all)? {
            if py::eq_of(py::get_of(&t, "type")?, &json!("page")) {
                pages.push(t);
            }
        }
        Ok(pages)
    }

    /// The first page whose `t.get("url", "").startswith("chrome://settings")`, a url of another type refused by
    /// Python's startswith.
    fn settings_tab(&self) -> Result<Option<Value>> {
        for t in self.targets()? {
            let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
            if py::text_for(&url, "startswith")?.starts_with("chrome://settings") {
                return Ok(Some(t));
            }
        }
        Ok(None)
    }

    /// The update line as the page shows it ("" when it is not shown).
    fn line(&mut self) -> Result<String> {
        let Some(tab) = self.settings_tab()? else {
            return Ok(String::new());
        };
        let mut ws = WebSocket::with_timeout(&socket_url(&tab)?, 20.0)?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": self.read, "returnByValue": true}),
        );
        ws.close();
        let reply = reply?;
        // `value = ...["result"].get("value") or "{}"`, `status = json.loads(value)`, then `status.get(...)` and
        // `value[:300]`, as Python read them
        let result = py::index_of(&reply, "result")?;
        let value = py::or_else(
            py::get_of(result, "value")?.cloned().unwrap_or(Value::Null),
            json!("{}"),
        );
        let status = py::loads_of(&value)?;
        let shown = py::truthy_of(py::get_of(&status, "shown")?);
        let errors_len = list_of(&mut self.found, "errors").len();
        if !shown && errors_len < 3 {
            let cut = py::slice_to(&value, 300)?;
            list_of(&mut self.found, "errors").push(json!(format!("{NOT_SHOWN}{}", py::str(&cut))));
        }
        Ok(if shown {
            py::str(py::get_of(&status, "text")?.unwrap_or(&json!("")))
        } else {
            String::new()
        })
    }

    /// While the copy waits its turn (ROADMAP P3.29): the line, the packages the stand-in was asked for so far,
    /// the Application folder's versions and whether new_thoron.exe is there; then Check again pressed on the
    /// page ("pressed", "hidden", or what reading the page raised).
    fn turn(&mut self, line: &str) -> Result<Value> {
        let served = match fs::read_to_string(&self.served) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(files::os_error(&e, &self.served)),
        };
        let asked: Vec<Value> = served
            .lines()
            .filter(|l| l.trim_end().ends_with(".exe"))
            .map(|l| json!(l.trim_end()))
            .collect();
        let folders = app_folders(&self.app)?;
        let new_exe = stat(&self.app.join("new_thoron.exe"))?.is_some_and(|meta| meta.is_file());
        let pressed = match self.press_check_again() {
            Ok(said) => said,
            Err(e) => kind_and_text(&e),
        };
        self.trace(&format!("waits its turn; Check again: {pressed}"))?;
        Ok(json!({"line": line, "served": asked, "folders": folders, "new_exe": new_exe, "pressed": pressed}))
    }

    /// The About page's Check again button pressed (`js_press_check_again`): "pressed", or "hidden".
    fn press_check_again(&mut self) -> Result<String> {
        self.evaluate(&st::js_press_check_again())
    }

    /// A script's value as text on the settings page ("no About page" when none is open).
    fn evaluate(&mut self, expression: &str) -> Result<String> {
        let Some(tab) = self.settings_tab()? else {
            return Ok("no About page".into());
        };
        let mut ws = WebSocket::with_timeout(&socket_url(&tab)?, 20.0)?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
        );
        ws.close();
        let reply = reply?;
        let result = py::index_of(&reply, "result")?;
        Ok(py::get_of(result, "value")?.map(py::str).unwrap_or_default())
    }

    /// The first page tab sent to about:blank.
    fn leave_page(&mut self) -> Result<()> {
        let targets = self.targets()?;
        let tab = targets
            .first()
            .ok_or_else(|| Error::Index("list index out of range".into()))?;
        let mut ws = WebSocket::with_timeout(&socket_url(tab)?, 20.0)?;
        let done = ws.call("Page.navigate", json!({"url": "about:blank"}));
        ws.close();
        done?;
        py::sleep(1.0);
        Ok(())
    }

    fn open_about(&mut self) -> Result<()> {
        let targets = self.targets()?;
        let tab = targets
            .first()
            .ok_or_else(|| Error::Index("list index out of range".into()))?;
        let mut ws = WebSocket::with_timeout(&socket_url(tab)?, 20.0)?;
        let done = ws.call("Page.navigate", json!({"url": "chrome://settings/help"}));
        ws.close();
        done?;
        py::sleep(0.5);
        Ok(())
    }

    /// The line read until `done` says so or `seconds` have passed: the last line, or "". Err is what its trace,
    /// its saves and its look at the Application folder raised (what reading the line raised is noted).
    fn wait(&mut self, seconds: f64, done: &dyn Fn(&str) -> bool) -> Result<String> {
        let end = py::time() + seconds;
        let mut beat = 0.0;
        while py::time() < end {
            let text = match self.line() {
                Ok(text) => text,
                // a page that is reloading or a browser that is restarting
                Err(e) => {
                    let errors = list_of(&mut self.found, "errors");
                    if errors.len() < 10 {
                        errors.push(json!(kind_and_text(&e)));
                    }
                    String::new()
                }
            };
            if !text.is_empty() && list_of(&mut self.found, "texts").is_empty() {
                drop_not_shown(list_of(&mut self.found, "errors"));
            }
            let texts = list_of(&mut self.found, "texts");
            if !text.is_empty() && texts.last().is_none_or(|last| last != &json!(text)) {
                texts.push(json!(text));
                self.trace(&format!("line: {text}"))?;
                self.save()?;
            }
            if py::time() >= beat {
                let folders = app_folders(&self.app)?;
                let at = clock();
                let new_exe = stat(&self.app.join("new_thoron.exe"))?.is_some_and(|meta| meta.is_file());
                list_of(&mut self.found, "beats").push(json!({
                    "at": at, "line": text, "folders": folders, "new_exe": new_exe
                }));
                self.save()?;
                beat = py::time() + 30.0;
            }
            if !text.is_empty() && done(&text) {
                return Ok(text);
            }
            py::sleep(0.7);
        }
        Ok(String::new())
    }

    fn close(&mut self) -> Result<()> {
        let version = http::get_json(&format!("http://127.0.0.1:{}/json/version", self.port), 10.0)?;
        let mut ws = WebSocket::with_timeout(&socket_url(&version)?, 20.0)?;
        if let Err(e) = ws.call("Browser.close", json!({})) {
            let text = format!("close: {}", kind_and_text(&e));
            list_of(&mut self.found, "errors").push(json!(text));
        }
        Ok(())
    }
}
