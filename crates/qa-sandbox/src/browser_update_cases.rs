// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The cases of `sandbox-browser-update-check` beside the update itself (ROADMAP P3.26, P3.32, P3.33), each on an
//! installed copy of the older build, offered the newer one by the stand-in for github.com:
//!
//! * `--modes`: the update mode chosen on the About page, and what the next look and the daily task then do (off
//!   asks nothing until Check again, tell me only tells, automatic installs); then, with the update addresses
//!   blocked and the Sandbox's clock moved past the 14 days, the notice under the status, the failure in
//!   update.log and a log with no path, name or address in it.
//! * `--metered`: the Sandbox's own network marked metered, trying in turn the cost a person gave each interface
//!   under DusmSvc, a new start of Wcmsvc, the cost of every Ethernet network in DefaultMediaCost, and the
//!   adapters off and on, recording the cost after each and which way made it read metered; the look tells, the
//!   app menu shows the release, and nothing is downloaded.
//! * `--every-user`: a copy installed for every user, offered a critical release: the look tells, the release
//!   stands out on the page and in the app menu, nothing is installed, and with the clock moved it never says its
//!   update information is overdue (it keeps no record of it).

use std::io::Write;
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyjson::Value;
use thoron_qa::about_updater_states_check::{self as st, asks_relaunch, says};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{folders as list_of, Results};

use crate::install_logon::TASK;
use crate::logon::{self, System};
use crate::sandbox_browser_update_check::{self as bu, Step};
use crate::shared;

/// A case of the check, by its option.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Modes,
    Metered,
    EveryUser,
}

impl Case {
    pub const ALL: [Case; 3] = [Case::Modes, Case::Metered, Case::EveryUser];

    /// Its name: its option without the dashes, and the logon's mode.
    pub fn name(self) -> &'static str {
        match self {
            Case::Modes => "modes",
            Case::Metered => "metered",
            Case::EveryUser => "every-user",
        }
    }

    pub fn option(self) -> String {
        format!("--{}", self.name())
    }

    pub fn of(name: &str) -> Option<Case> {
        Case::ALL.into_iter().find(|case| case.name() == name)
    }
}

/// How far the Sandbox's clock is moved (ROADMAP P3.32): past the 14 days after which a copy gives its notice.
pub const MOVED_DAYS: i64 = 20;
/// The services that set the Sandbox's clock from the host's, stopped before it is moved.
pub const TIME_SERVICES: [&str; 2] = ["vmictimesync", "w32time"];
/// Every name refused, so no look reaches the stand-in (the update addresses blocked).
pub const BLOCKED_RULES: &str = "\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"";
/// What a look that failed with no name resolved leaves in update.log.
pub const LOGGED_FAILURE: &str = " failed reason=network_error_105";
/// The start of the notice, since a date or for more than 14 days.
pub const NOT_VERIFIED: &str = "hasn't been able to verify its update information";
/// Where Windows keeps the cost a person gave a network (Settings, "Metered connection"), by its interface.
pub const COST_PROFILES: &str = r"HKLM\SOFTWARE\Microsoft\DusmSvc\Profiles";
/// The PowerShell script that sets the cost of every Ethernet network, written to the Sandbox's temporary folder.
pub const MEDIA_COST_FILE: &str = "thoron-media-cost.ps1";
/// The older way Windows keeps a cost for each kind of network (`DefaultMediaCost` under NetworkList): takes
/// ownership of the key, gives the Administrators full control, sets Ethernet to 2, and shows the key's values and
/// owner. Only run inside the throwaway Sandbox.
pub const MEDIA_COST_SCRIPT: &str = r#"$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System.Runtime.InteropServices;
public class ThoronPrivilege {
    [DllImport("ntdll.dll")]
    public static extern int RtlAdjustPrivilege(int privilege, bool enable, bool thread,
        out bool was);
}
'@
$was = $false
$null = [ThoronPrivilege]::RtlAdjustPrivilege(9, $true, $false, [ref]$was)
$path = 'SOFTWARE\Microsoft\Windows NT\CurrentVersion\NetworkList\DefaultMediaCost'
$admins = New-Object System.Security.Principal.SecurityIdentifier('S-1-5-32-544')
$readwrite = [Microsoft.Win32.RegistryKeyPermissionCheck]::ReadWriteSubTree
$take = [System.Security.AccessControl.RegistryRights]'TakeOwnership, ReadPermissions'
$key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($path, $readwrite, $take)
$acl = $key.GetAccessControl([System.Security.AccessControl.AccessControlSections]::None)
$acl.SetOwner($admins)
$key.SetAccessControl($acl)
$key.Close()
$change = [System.Security.AccessControl.RegistryRights]'ChangePermissions, ReadPermissions'
$key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($path, $readwrite, $change)
$acl = $key.GetAccessControl()
$rule = New-Object System.Security.AccessControl.RegistryAccessRule($admins, 'FullControl', 'Allow')
$acl.AddAccessRule($rule)
$key.SetAccessControl($acl)
$key.Close()
Set-ItemProperty -Path ('HKLM:\' + $path) -Name Ethernet -Value 2 -Type DWord
$key = [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($path)
'Ethernet ' + $key.GetValue('Ethernet')
'WiFi ' + $key.GetValue('WiFi')
'Default ' + $key.GetValue('Default')
'Owner ' + $key.GetAccessControl().GetOwner([System.Security.Principal.NTAccount]).Value
$key.Close()
"#;
/// The network interfaces of the computer.
pub const INTERFACES: &str = r"HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces";
/// NLM_CONNECTION_COST_UNRESTRICTED: Chromium takes any cost but it and NLM_CONNECTION_COST_UNKNOWN (0) for
/// metered (net/base/network_cost_change_notifier_win.cc).
pub const COST_UNRESTRICTED: u32 = 1;
/// The ways `--metered` tries in turn, by the key each leaves in the results and the name `metered_by` and the
/// problems give that way. `metered_by` names the step after which the cost first read metered, with the earlier
/// steps still in place: they are not undone.
const METERED_WAYS: [(&str, &str); 4] = [
    ("after_service", "user cost"),
    ("after_wcm", "connection manager"),
    ("after_media_cost", "media cost"),
    ("adapters_again", "adapters"),
];

/// Whether Chromium takes the cost Windows gives for metered.
pub fn metered(cost: Option<u32>) -> bool {
    matches!(cost, Some(cost) if cost != 0 && cost & COST_UNRESTRICTED == 0)
}

/// Whether `line` says the words of `key`, which a drive waits for.
pub fn words_of(key: &str, line: &str) -> bool {
    match key {
        "off_not_looked" => says(line, st::OFF_NOT_LOOKED),
        "off_told" => says(line, st::OFF_TOLD),
        "tell_only" => says(line, st::TELL_ONLY),
        "relaunch" => asks_relaunch(line),
        "up_to_date" => says(line, "up to date"),
        "blocked" => says(line, st::BLOCKED),
        "metered" => says(line, st::METERED),
        "every_user" => says(line, st::EVERY_USER),
        _ => false,
    }
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// The folders of the installed copy.
pub struct Copy {
    pub app: String,
    pub exe: String,
    pub new_exe: String,
    /// Its update folder (%LOCALAPPDATA%\Thoron\Update); a copy for every user has none.
    pub update: String,
}

impl Copy {
    fn in_folder(system: &dyn System, app: String) -> Copy {
        Copy {
            exe: logon::join(&app, "thoron.exe"),
            new_exe: logon::join(&app, "new_thoron.exe"),
            update: logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Update"),
            app,
        }
    }

    /// The copy installed for this user (%LOCALAPPDATA%\Thoron\Application).
    pub fn per_user(system: &dyn System) -> Copy {
        Copy::in_folder(system, logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Application"))
    }

    /// The copy installed for every user (%ProgramFiles%\Thoron\Application).
    pub fn every_user(system: &dyn System) -> Copy {
        Copy::in_folder(system, logon::join(&system.env("ProgramFiles"), r"Thoron\Application"))
    }
}

/// The steps of a case. Err: what threw.
pub fn steps(system: &dyn System, case: Case, r: &mut Ps) -> Step<()> {
    match case {
        Case::Modes => modes(system, r),
        Case::Metered => metered_steps(system, r),
        Case::EveryUser => every_user(system, r),
    }
}

/// What changes Windows itself (its clock, its network's cost) runs only in Windows Sandbox, whose account is
/// this one; the logon has stopped already under any other.
fn in_sandbox(system: &dyn System) -> Step<()> {
    if system.user().eq_ignore_ascii_case("WDAGUtilityAccount") {
        Ok(())
    } else {
        Err("only inside Windows Sandbox".into())
    }
}

/// The lines of the stand-in's log (out\served.txt): "200 /path" for each file asked for.
fn served(system: &dyn System) -> Vec<String> {
    logon::read_text(system, &bu::out_path("served.txt"))
        .map(|text| logon::lines_of(&text))
        .unwrap_or_default()
}

fn texts(items: Vec<String>) -> Ps {
    Ps::List(items.into_iter().map(Ps::Str).collect())
}

/// What the stand-in was asked for after the first `from` lines of its log.
fn asked_since(system: &dyn System, from: usize) -> Ps {
    texts(served(system).into_iter().skip(from).collect())
}

/// What a drive with an argument saw: its last line, the note under it, the mode switch, what it pressed or set,
/// and what went wrong.
fn seen(d: Option<&Ps>) -> Ps {
    let get = |key: &str| d.and_then(|d| d.get(key)).cloned().unwrap_or(Ps::Null);
    Ps::ordered([
        ("line", get("last")),
        ("note", get("note")),
        ("switch", get("switch")),
        ("pressed", get("pressed")),
        ("set", get("set")),
        ("errors", Ps::List(bu::list_at(d, "errors"))),
    ])
}

/// The app menu read as a person opens it (ROADMAP P3.33): the buttons pressed, its items, what stopped a read.
fn menu(system: &dyn System) -> Ps {
    let (buttons, items, notes) = system.app_menu("thoron");
    Ps::ordered([
        ("buttons", texts(buttons)),
        ("items", texts(items)),
        ("notes", texts(notes)),
    ])
}

/// P3.29: a take-up share of 0, so a look that installs by itself does so at once.
fn seed_share(system: &dyn System, update: &str) {
    if let Err(e) = system.make_dirs(update).and_then(|()| {
        system.write_bytes(
            &logon::join(update, st::TAKE_UP_FILE),
            st::take_up_record(0.0).as_bytes(),
        )
    }) {
        eprintln!("take-up : {}", logon::system_message(&e));
    }
}

/// The copy's `update-mode` file, trimmed ("" when it is not there).
fn mode_file(system: &dyn System, app: &str) -> String {
    logon::read_text(system, &logon::join(app, "update-mode"))
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

/// The daily task run by Task Scheduler at once (`schtasks /Run /I`: without /I its run waits for a network, and
/// the Sandbox has none), then up to two minutes for the line its ThoronSetup adds to update.log: schtasks' exit
/// code and that line ("" when none came).
fn daily_task(system: &dyn System, update: &str) -> Step<Ps> {
    let log = logon::join(update, "update.log");
    let lines = || {
        logon::read_text(system, &log)
            .map(|text| logon::lines_of(&text))
            .unwrap_or_default()
    };
    let from = lines().len();
    let name = format!("{TASK}{}", system.user_sid());
    let run = system
        .run_quiet("schtasks.exe", &["/Run", "/I", "/TN", &name])
        .map_err(|e| logon::start_failed(&e))?;
    let end = system.now_ms() + 120_000;
    let ended = loop {
        let found = lines()
            .into_iter()
            .skip(from)
            .find(|line| line.contains(" setup_ended "));
        if found.is_some() || system.now_ms() >= end {
            break found.unwrap_or_default();
        }
        system.sleep(2000);
    };
    Ok(Ps::ordered([("run", Ps::Int(run)), ("ended", Ps::Str(ended))]))
}

/// The steps of `--modes` (ROADMAP P3.26, then P3.32's notice). Err: what threw.
fn modes(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &[], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));
    seed_share(system, &copy.update);
    // off, as a person left it, before the first start
    if let Err(e) = system.write_bytes(&logon::join(&copy.app, "update-mode"), b"off\n") {
        eprintln!("update-mode : {}", logon::system_message(&e));
    }

    bu::mark(system, r, "off");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("off_not_looked"), "off-opened", 120)?;
    let asked_opened = asked_since(system, from);
    let task = daily_task(system, &copy.update)?;
    let pressed = bu::drive_as(system, "press", Some("off_told"), "off-pressed", 120)?;
    r.set(
        "off",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("opened", seen(opened.as_ref())),
            ("asked_opened", asked_opened),
            ("task", task),
            ("pressed", seen(pressed.as_ref())),
            ("asked", asked_since(system, from)),
        ]),
    );

    bu::mark(system, r, "notify");
    let set = bu::drive_as(system, "mode", Some("notify"), "set-notify", 30)?;
    let file = mode_file(system, &copy.app);
    // the next look: the browser started again, and About opened
    let closed = bu::stop_thoron(system)?;
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("tell_only"), "notify-opened", 120)?;
    let task = daily_task(system, &copy.update)?;
    r.set(
        "notify",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("restarted", Ps::Bool(closed && started)),
            ("opened", seen(opened.as_ref())),
            ("task", task),
            ("asked", asked_since(system, from)),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    // off, chosen on the page this time: the next look asks nothing again
    bu::mark(system, r, "off_chosen");
    let set = bu::drive_as(system, "mode", Some("off"), "set-off", 30)?;
    let file = mode_file(system, &copy.app);
    let closed = bu::stop_thoron(system)?;
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let opened = bu::drive_as(system, "look", Some("off_not_looked"), "off-chosen-opened", 120)?;
    r.set(
        "off_chosen",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("restarted", Ps::Bool(closed && started)),
            ("opened", seen(opened.as_ref())),
            ("asked", asked_since(system, from)),
        ]),
    );

    bu::mark(system, r, "auto");
    let from = served(system).len();
    let set = bu::drive_as(system, "mode", Some("auto"), "set-auto", 30)?;
    let file = mode_file(system, &copy.app);
    let opened = bu::drive_as(system, "look", Some("relaunch"), "auto-opened", 960)?;
    r.set(
        "auto",
        Ps::ordered([
            ("set", seen(set.as_ref())),
            ("file", Ps::Str(file)),
            ("opened", seen(opened.as_ref())),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );

    bu::mark(system, r, "relaunch");
    let closed = bu::stop_thoron(system)?;
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let running = bu::version_of(system, &copy.exe);
    let after = bu::drive_as(system, "look", Some("up_to_date"), "after", 120)?;
    let closed_again = bu::stop_thoron(system)?;
    r.set(
        "relaunch",
        Ps::ordered([
            ("restarted", Ps::Bool(closed && started)),
            ("running", running),
            ("after", seen(after.as_ref())),
            ("closed", Ps::Bool(closed_again)),
        ]),
    );

    overdue(system, r, &copy, &flags)
}

/// The Sandbox's clock moved [`MOVED_DAYS`] ahead, its time services stopped first so it stays there: the time
/// before and after (ms since 1970), the services' exit codes, and "moved" or why it was not.
fn move_clock(system: &dyn System) -> Step<(i64, Ps, String, i64)> {
    in_sandbox(system)?;
    let before = system.now_ms();
    let stopped = Ps::List(
        TIME_SERVICES
            .iter()
            .map(|service| system.run_quiet("sc.exe", &["stop", service]).map_or(Ps::Null, Ps::Int))
            .collect(),
    );
    let moved = match system.move_clock(MOVED_DAYS * 86_400) {
        Ok(()) => "moved".to_string(),
        Err(e) => logon::system_message(&e),
    };
    Ok((before, stopped, moved, system.now_ms()))
}

/// P3.32: a look with every name refused, first on the Sandbox's own clock (no notice yet), then with the clock
/// moved: each look's line and note, whether the clock stayed moved, and the copy's update.log: whether the lines
/// it gained after the clock moved name the failure, and what a read of it finds that it must not hold (a path, a
/// name, an address). Err: what threw.
fn overdue(system: &dyn System, r: &mut Ps, copy: &Copy, flags: &[String]) -> Step<()> {
    let mut blocked: Vec<String> = flags
        .iter()
        .filter(|flag| !flag.contains("--host-resolver-rules="))
        .cloned()
        .collect();
    blocked.push(BLOCKED_RULES.into());
    let log_path = logon::join(&copy.update, "update.log");
    let read_log = || logon::read_text(system, &log_path).unwrap_or_default();

    bu::mark(system, r, "not_overdue");
    let started = bu::start_thoron(system, &copy.exe, &blocked)?;
    let look = bu::drive_as(system, "look", Some("blocked"), "not-yet-overdue", 120)?;
    let closed = bu::stop_thoron(system)?;
    r.set(
        "not_overdue",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("closed", Ps::Bool(closed)),
        ]),
    );

    bu::mark(system, r, "overdue");
    // what the look on the moved clock logs comes after these lines
    let log_from = logon::lines_of(&read_log()).len();
    let (before, stopped, moved, after) = move_clock(system)?;
    let started = bu::start_thoron(system, &copy.exe, &blocked)?;
    let look = bu::drive_as(system, "look", Some("blocked"), "overdue", 120)?;
    let after_look = system.now_ms();
    let closed = bu::stop_thoron(system)?;
    let log = read_log();
    let failed = logon::lines_of(&log)
        .iter()
        .skip(log_from)
        .any(|line| line.contains(LOGGED_FAILURE));
    let root = logon::join(&system.env("LOCALAPPDATA"), "Thoron");
    let found = st::log_problems_of(&log, &root, &system.env("USERNAME"), &system.env("COMPUTERNAME"));
    r.set(
        "overdue",
        Ps::ordered([
            (
                "clock",
                Ps::ordered([
                    ("before", Ps::Int(before)),
                    ("services_stopped", stopped),
                    ("moved", Ps::Str(moved)),
                    ("after", Ps::Int(after)),
                    ("after_look", Ps::Int(after_look)),
                ]),
            ),
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("closed", Ps::Bool(closed)),
            ("update_folder", Ps::Bool(system.exists(&copy.update))),
            ("log_from", Ps::Int(log_from as i64)),
            ("log_lines", Ps::Int(logon::lines_of(&log).len() as i64)),
            ("log_failed", Ps::Bool(failed)),
            ("log_problems", texts(found)),
        ]),
    );
    Ok(())
}

/// The first way: every network interface marked metered as Settings marks it (`UserCost` 2 under
/// [`COST_PROFILES`], for the interfaces Windows lists and the ones it keeps a cost for), recorded as `profiles`
/// with each interface and reg.exe's exit code before the Data Usage service starts again.
fn set_metered(system: &dyn System) -> Step<Ps> {
    in_sandbox(system)?;
    let mut interfaces = system.subkeys(INTERFACES).unwrap_or_default();
    let kept = COST_PROFILES.replacen(r"HKLM\", r"HKLM:\", 1);
    for known in system.subkeys(&kept).unwrap_or_default() {
        if !interfaces.iter().any(|i| i.eq_ignore_ascii_case(&known)) {
            interfaces.push(known);
        }
    }
    Ok(Ps::List(
        interfaces
            .into_iter()
            .map(|interface| {
                let key = format!(r"{COST_PROFILES}\{interface}\*");
                let args = [
                    "add",
                    key.as_str(),
                    "/v",
                    "UserCost",
                    "/t",
                    "REG_DWORD",
                    "/d",
                    "2",
                    "/f",
                ];
                let exit = system.run_quiet("reg.exe", &args).map_or(Ps::Null, Ps::Int);
                Ps::ordered([("interface", Ps::Str(interface)), ("exit", exit)])
            })
            .collect(),
    ))
}

fn cost_of(cost: Option<u32>) -> Ps {
    cost.map_or(Ps::Null, |cost| Ps::Int(i64::from(cost)))
}

/// What Windows shows of the Sandbox's network, kept as text when its cost does not read metered: the adapters, the
/// connection profiles and the cost the Windows Runtime gives the internet profile (no double quotes in it: they
/// do not reach powershell.exe through its command line as written).
pub const NETWORK_SHOWN: &str = "Get-NetAdapter | Format-Table -AutoSize Name,InterfaceGuid,Status | Out-String -Width 200; \
Get-NetConnectionProfile | Format-Table -AutoSize InterfaceAlias,NetworkCategory,IPv4Connectivity | Out-String -Width 200; \
$null = [Windows.Networking.Connectivity.NetworkInformation,Windows.Networking.Connectivity,ContentType=WindowsRuntime]; \
$p = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile(); \
if ($p) { 'runtime cost ' + $p.GetConnectionCost().NetworkCostType + ', profile ' + $p.ProfileName } else { 'runtime: no internet profile' }";

/// Each adapter that is up switched off and on again, so that Windows reads its cost as the network comes up.
pub const ADAPTERS_AGAIN: &str = "Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object { \
Disable-NetAdapter -Name $_.Name -Confirm:$false; Start-Sleep 3; Enable-NetAdapter -Name $_.Name -Confirm:$false }";

/// Stops and starts the Windows Connection Manager (`Wcmsvc`) with `net.exe`, which has full control of the cost
/// of each kind of network: its two exit codes.
fn restart_wcmsvc(system: &dyn System) -> Ps {
    Ps::List(
        [&["stop", "Wcmsvc", "/y"][..], &["start", "Wcmsvc"][..]]
            .iter()
            .map(|args| system.run_quiet("net.exe", args).map_or(Ps::Null, Ps::Int))
            .collect(),
    )
}

/// A program's output and errors as text, or the words of what kept it from starting.
fn output_of(system: &dyn System, program: &str, args: &[&str]) -> Ps {
    Ps::Str(match system.run_merged(program, args) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).trim().to_string(),
        Err(e) => logon::system_message(&e),
    })
}

/// The cost Chromium reads, asked every 2 s for up to a minute until it reads metered.
fn cost_within_a_minute(system: &dyn System) -> Option<u32> {
    let end = system.now_ms() + 60_000;
    let mut cost = system.network_cost();
    while !metered(cost) && system.now_ms() < end {
        system.sleep(2000);
        cost = system.network_cost();
    }
    cost
}

/// The steps of `--metered` (ROADMAP P3.33): the Sandbox's network (on, for this case) marked metered and read
/// back as Chromium reads it, before Thoron starts. Four ways are tried in turn, only while the cost does not read
/// metered, and each is recorded in `cost` with the cost it left: the cost a person gave each interface under
/// DusmSvc (`after_service`), a new start of the Windows Connection Manager Wcmsvc (`after_wcm`), the Ethernet cost
/// in DefaultMediaCost (`after_media_cost`), and the adapters off and on (`after`). `metered_by` names the way that
/// made it read metered, null when none did. Err: what threw, or a network that does not read as metered.
fn metered_steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::per_user(system);
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &[], &copy.exe)?;
    // the network is on: the daily task is switched off, so it never looks at the real github.com
    let task = format!("{TASK}{}", system.user_sid());
    let task_off = system.run_quiet("schtasks.exe", &["/Change", "/TN", &task, "/Disable"]);
    r.set("task_off", task_off.as_ref().map_or(Ps::Null, |code| Ps::Int(*code)));
    if !matches!(task_off, Ok(0)) {
        return Err(format!("the daily task {task} could not be switched off"));
    }
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));
    seed_share(system, &copy.update);

    bu::mark(system, r, "metered");
    let before = system.network_cost();
    let kept = |system: &dyn System| output_of(system, "reg.exe", &["query", COST_PROFILES, "/s"]);
    let kept_before = kept(system);
    let profiles = set_metered(system)?;
    // the Data Usage service reads the costs when it starts
    let service = Ps::List(
        [&["stop", "DusmSvc", "/y"][..], &["start", "DusmSvc"][..]]
            .iter()
            .map(|args| system.run_quiet("net.exe", args).map_or(Ps::Null, Ps::Int))
            .collect(),
    );
    let mut cost = cost_within_a_minute(system);
    let mut found = vec![
        ("before", cost_of(before)),
        ("kept_before", kept_before),
        ("profiles", profiles),
        ("service", service),
        ("after_service", cost_of(cost)),
    ];
    let mut metered_by = if metered(cost) { Some(METERED_WAYS[0].1) } else { None };
    if metered_by.is_none() {
        // the Windows Connection Manager, whose service reads the cost of a network by its kind
        let wcm = restart_wcmsvc(system);
        cost = cost_within_a_minute(system);
        found.push(("wcm", wcm));
        found.push(("after_wcm", cost_of(cost)));
        if metered(cost) {
            metered_by = Some(METERED_WAYS[1].1);
        }
    }
    if metered_by.is_none() {
        // the older way: the cost of every Ethernet network, in a key only the Sandbox may give away (set_metered
        // made sure this is the Sandbox); a script that cannot be written is recorded, and the steps go on
        let script = logon::join(&system.env("TEMP"), MEDIA_COST_FILE);
        let media_cost = match system.set_content(&script, MEDIA_COST_SCRIPT) {
            Ok(()) => output_of(
                system,
                "powershell.exe",
                &["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", &script],
            ),
            Err(e) => Ps::Str(logon::system_message(&e)),
        };
        found.push(("media_cost", media_cost));
        let media_cost_wcm = restart_wcmsvc(system);
        cost = cost_within_a_minute(system);
        found.push(("media_cost_wcm", media_cost_wcm));
        found.push(("after_media_cost", cost_of(cost)));
        if metered(cost) {
            metered_by = Some(METERED_WAYS[2].1);
        }
    }
    if metered_by.is_none() {
        // what Windows shows, then the adapters off and on (in the Sandbox), in case the cost is read as they come up
        let shell = |system: &dyn System, script: &str| {
            output_of(system, "powershell.exe", &["-NoProfile", "-Command", script])
        };
        found.push(("kept_after", kept(system)));
        found.push(("network", shell(system, NETWORK_SHOWN)));
        found.push(("adapters_again", shell(system, ADAPTERS_AGAIN)));
        cost = cost_within_a_minute(system);
        found.push(("network_again", shell(system, NETWORK_SHOWN)));
        if metered(cost) {
            metered_by = Some(METERED_WAYS[3].1);
        }
    }
    found.push(("metered_by", metered_by.map_or(Ps::Null, |name| Ps::Str(name.into()))));
    found.push(("after", cost_of(cost)));
    r.set("cost", Ps::ordered(found));
    if !metered(cost) {
        let shown = cost.map_or("none".to_string(), |cost| cost.to_string());
        return Err(format!("the Sandbox's network does not read as metered (cost {shown})"));
    }

    bu::mark(system, r, "look");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("metered"), "metered", 120)?;
    let read = menu(system);
    r.set(
        "look",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
            // a cost that changed back is the Sandbox's doing, not the browser's
            ("cost", cost_of(system.network_cost())),
        ]),
    );
    r.set("closed", Ps::Bool(bu::stop_thoron(system)?));
    Ok(())
}

/// The steps of `--every-user` (ROADMAP P3.33, P3.32): installed for every user, offered a critical release, then
/// the clock moved. Err: what threw.
fn every_user(system: &dyn System, r: &mut Ps) -> Step<()> {
    let copy = Copy::every_user(system);
    let mut flags = bu::browser_flags(false);
    bu::install(system, r, &["--system-level"], &copy.exe)?;
    bu::mark(system, r, "server");
    let (serving, spki) = bu::stand_in(system, false)?;
    flags.push(format!("--ignore-certificate-errors-spki-list={spki}"));
    r.set("server_running", Ps::Bool(serving));

    bu::mark(system, r, "look");
    let from = served(system).len();
    let started = bu::start_thoron(system, &copy.exe, &flags)?;
    let look = bu::drive_as(system, "look", Some("every_user"), "every-user", 120)?;
    let read = menu(system);
    r.set(
        "look",
        Ps::ordered([
            ("started", Ps::Bool(started)),
            ("look", seen(look.as_ref())),
            ("menu", read),
            ("asked", asked_since(system, from)),
            ("new_exe", Ps::Bool(system.exists(&copy.new_exe))),
            ("folders", bu::folders_in(system, &copy.app)),
        ]),
    );
    r.set("closed", Ps::Bool(bu::stop_thoron(system)?));
    overdue(system, r, &copy, &flags)?;
    // its own update folder would be next to its program, where it is not to be made either
    let beside = logon::join(&system.env("ProgramFiles"), r"Thoron\Update");
    r.set("program_update_folder", Ps::Bool(system.exists(&beside)));
    Ok(())
}

// --- the findings -----------------------------------------------------------------------------------------------

/// `r[path...]`: a finding inside the findings of a step.
fn at<'a>(r: &'a Results, path: &[&str]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let mut value = r.get(*first)?;
    for key in rest {
        value = value.as_object()?.get(*key)?;
    }
    Some(value)
}

fn text_at(r: &Results, path: &[&str]) -> String {
    at(r, path)
        .filter(|v| !matches!(v, Value::Null))
        .map(py::str)
        .unwrap_or_default()
}

fn texts_at(r: &Results, path: &[&str]) -> Vec<String> {
    list_of(at(r, path))
        .iter()
        .filter(|v| !matches!(v, Value::Null))
        .map(py::str)
        .collect()
}

fn yes_at(r: &Results, path: &[&str]) -> bool {
    matches!(at(r, path), Some(Value::Bool(true)))
}

fn shown(text: &str) -> String {
    thoron_common::python::repr(text)
}

/// `name=value` of an update.log line ("" when it has none).
pub fn log_value<'a>(line: &'a str, name: &str) -> &'a str {
    line.split(' ')
        .find_map(|word| word.strip_prefix(name).and_then(|rest| rest.strip_prefix('=')))
        .unwrap_or_default()
}

/// What the stand-in was asked for: whether the manifest, and whether a package.
fn asked(r: &Results, path: &[&str]) -> (bool, bool) {
    let lines = texts_at(r, path);
    (
        lines.iter().any(|line| line.ends_with("/update.json")),
        lines.iter().any(|line| line.ends_with(".exe")),
    )
}

/// The daily task's run in a mode that does not install: it ended at once, as that mode.
fn task_problems(r: &Results, step: &str, mode: &str, out: &mut Vec<String>) {
    let ended = text_at(r, &[step, "task", "ended"]);
    let as_mode = log_value(&ended, "scheduled") == "yes"
        && log_value(&ended, "exit") == "9"
        && log_value(&ended, "reason") == format!("mode_{mode}");
    if !as_mode {
        out.push(format!(
            "{step}: the daily task did not end as {mode} (schtasks {}, update.log {})",
            text_at(r, &[step, "task", "run"]),
            shown(&ended)
        ));
    }
}

/// The app menu read: its button named [`st::MENU_LABEL`] and an item `item`.
fn menu_problems(r: &Results, item: &str, out: &mut Vec<String>) {
    let buttons = texts_at(r, &["look", "menu", "buttons"]);
    let items = texts_at(r, &["look", "menu", "items"]);
    if !buttons.iter().any(|b| b == st::MENU_LABEL) || !items.iter().any(|i| i.contains(item)) {
        out.push(format!(
            "menu: no button {} with the item {} (buttons {}, items {}, notes {})",
            shown(st::MENU_LABEL),
            shown(item),
            thoron_common::python::list(&buttons),
            thoron_common::python::list(&items),
            thoron_common::python::list(&texts_at(r, &["look", "menu", "notes"]))
        ));
    }
}

/// A look that tells and installs nothing: no package asked for, no newer folder, no new_thoron.exe.
fn installs_nothing(r: &Results, step: &str, newer: &str, out: &mut Vec<String>) {
    let (_, package) = asked(r, &[step, "asked"]);
    let folders = texts_at(r, &[step, "folders"]);
    if package || folders.iter().any(|f| f == newer) || yes_at(r, &[step, "new_exe"]) {
        out.push(format!(
            "{step}: it installed or downloaded {newer} (asked for {}, folders {})",
            thoron_common::python::list(&texts_at(r, &[step, "asked"])),
            thoron_common::python::list(&folders)
        ));
    }
}

const DAY_MS: i64 = 86_400_000;

/// P3.32: the clock moved and kept there through the look, and a look that failed.
fn overdue_problems(r: &Results, out: &mut Vec<String>) {
    let clock = |key: &str| at(r, &["overdue", "clock", key]).and_then(Value::as_i64);
    let moved = text_at(r, &["overdue", "clock", "moved"]);
    if moved != "moved" {
        out.push(format!("overdue: the clock was not moved ({})", shown(&moved)));
    }
    let gone = |key: &str| match (clock("before"), clock(key)) {
        (Some(before), Some(then)) => then - before >= (MOVED_DAYS - 1) * DAY_MS,
        _ => false,
    };
    if !(gone("after") && gone("after_look")) {
        out.push(format!(
            "overdue: the clock did not stay {MOVED_DAYS} days ahead through the look (before {:?}, after {:?}, \
             after the look {:?})",
            clock("before"),
            clock("after"),
            clock("after_look")
        ));
    }
    let line = text_at(r, &["overdue", "look", "line"]);
    if !says(&line, st::BLOCKED) {
        out.push(format!("overdue: the look did not fail as blocked ({})", shown(&line)));
    }
}

/// P3.32: the blocked look before the clock moved failed as blocked.
fn not_overdue_problems(r: &Results, out: &mut Vec<String>) {
    let line = text_at(r, &["not_overdue", "look", "line"]);
    if !says(&line, st::BLOCKED) {
        out.push(format!(
            "not_overdue: the look before the clock moved did not fail as blocked ({})",
            shown(&line)
        ));
    }
}

/// What `--modes` found wrong.
fn modes_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    // off: opening the page asks nothing, the daily task ends at once, Check again looks and only tells
    let opened = text_at(r, &["off", "opened", "line"]);
    if !says(&opened, st::OFF_NOT_LOOKED) {
        out.push(format!(
            "off: opening the page did not say it did not look ({})",
            shown(&opened)
        ));
    }
    let asked_opened = texts_at(r, &["off", "asked_opened"]);
    if !asked_opened.is_empty() {
        out.push(format!(
            "off: opening the page asked for {}",
            thoron_common::python::list(&asked_opened)
        ));
    }
    task_problems(r, "off", "off", out);
    let pressed = text_at(r, &["off", "pressed", "pressed"]);
    let told = text_at(r, &["off", "pressed", "line"]);
    if pressed != "pressed" || !says(&told, st::OFF_TOLD) {
        out.push(format!(
            "off: Check again ({}) did not look and tell ({})",
            shown(&pressed),
            shown(&told)
        ));
    }
    let (manifest, package) = asked(r, &["off", "asked"]);
    if !manifest || package {
        out.push(format!(
            "off: Check again asked for {}, not the manifest only",
            thoron_common::python::list(&texts_at(r, &["off", "asked"]))
        ));
    }
    // tell me, off and automatic: each chosen on the page and written to the mode file
    for (step, mode) in [("notify", "notify"), ("off_chosen", "off"), ("auto", "auto")] {
        let set = text_at(r, &[step, "set", "set"]);
        let file = text_at(r, &[step, "file"]);
        if set != "set" || file != mode {
            out.push(format!(
                "{step}: choosing {mode} on the page ({}) left the file {}",
                shown(&set),
                shown(&file)
            ));
        }
    }
    // off chosen on the page: the next start's look asks nothing
    let line = text_at(r, &["off_chosen", "opened", "line"]);
    let asked_off = texts_at(r, &["off_chosen", "asked"]);
    if !yes_at(r, &["off_chosen", "restarted"]) || !says(&line, st::OFF_NOT_LOOKED) || !asked_off.is_empty() {
        out.push(format!(
            "off_chosen: the next look did not stay off ({}; asked for {})",
            shown(&line),
            thoron_common::python::list(&asked_off)
        ));
    }
    let line = text_at(r, &["notify", "opened", "line"]);
    let switch = text_at(r, &["notify", "opened", "switch"]);
    if !yes_at(r, &["notify", "restarted"]) || !says(&line, st::TELL_ONLY) || switch != "notify" {
        out.push(format!(
            "notify: the next look did not only tell ({}; the switch {})",
            shown(&line),
            shown(&switch)
        ));
    }
    task_problems(r, "notify", "notify", out);
    let (manifest, _) = asked(r, &["notify", "asked"]);
    if !manifest {
        out.push("notify: the next look did not ask for the manifest".into());
    }
    installs_nothing(r, "notify", newer, out);
    // automatic: the look installs
    let line = text_at(r, &["auto", "opened", "line"]);
    let (_, package) = asked(r, &["auto", "asked"]);
    let folders = texts_at(r, &["auto", "folders"]);
    if !asks_relaunch(&line) || !package || !folders.iter().any(|f| f == newer) {
        out.push(format!(
            "auto: the look did not install {newer} ({}; folders {})",
            shown(&line),
            thoron_common::python::list(&folders)
        ));
    }
    if !yes_at(r, &["relaunch", "restarted"]) || text_at(r, &["relaunch", "running"]) != newer {
        out.push(format!(
            "relaunch: thoron.exe is {}, not {newer}",
            shown(&text_at(r, &["relaunch", "running"]))
        ));
    }
    let after = text_at(r, &["relaunch", "after", "line"]);
    let note = text_at(r, &["relaunch", "after", "note"]);
    if !says(&after, "up to date") || !says(&note, st::NOTE_VERIFIED) {
        out.push(format!(
            "relaunch: the About page said {} with the note {}, not up to date and verified",
            shown(&after),
            shown(&note)
        ));
    }
    // P3.32: no notice from a failed look alone, then the notice once the days have passed, the failure in the
    // log, and nothing in the log that it must not hold
    not_overdue_problems(r, out);
    let note = text_at(r, &["not_overdue", "look", "note"]);
    if !says(&note, st::NOTE_VERIFIED) || says(&note, st::NOTE_OVERDUE) {
        out.push(format!(
            "not_overdue: a failed look gave the notice before the days had passed ({})",
            shown(&note)
        ));
    }
    overdue_problems(r, out);
    let note = text_at(r, &["overdue", "look", "note"]);
    if !says(&note, st::NOTE_OVERDUE) {
        out.push(format!(
            "overdue: no notice since the last verified look ({})",
            shown(&note)
        ));
    }
    if !yes_at(r, &["overdue", "log_failed"]) {
        out.push(format!(
            "overdue: update.log does not name the failure ({})",
            LOGGED_FAILURE.trim()
        ));
    }
    for found in texts_at(r, &["overdue", "log_problems"]) {
        out.push(format!("overdue: {found}"));
    }
}

/// What `--metered` found wrong.
fn metered_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    let cost = at(r, &["cost", "after"]).and_then(Value::as_i64);
    if !metered(cost.and_then(|cost| u32::try_from(cost).ok())) {
        let tried: Vec<&str> = METERED_WAYS
            .into_iter()
            .filter(|&(key, _)| at(r, &["cost", key]).is_some())
            .map(|(_, name)| name)
            .collect();
        let tried = if tried.is_empty() {
            "none".to_string()
        } else {
            tried.join(", ")
        };
        out.push(format!(
            "metered: the Sandbox's network did not read as metered (cost {cost:?}); tried {tried}"
        ));
    }
    let line = text_at(r, &["look", "look", "line"]);
    if !says(&line, st::METERED) {
        out.push(format!(
            "look: the line does not wait for a network that isn't metered ({})",
            shown(&line)
        ));
    }
    menu_problems(r, st::MENU_ITEM, out);
    installs_nothing(r, "look", newer, out);
}

/// What `--every-user` found wrong.
fn every_user_problems(r: &Results, newer: &str, out: &mut Vec<String>) {
    // "no notice" and "no switch" count only on a page that was read
    for step in ["look", "not_overdue", "overdue"] {
        let errors = texts_at(r, &[step, "look", "errors"]);
        if !errors.is_empty() {
            out.push(format!("{step}: the About page was not read ({})", errors.join("; ")));
        }
    }
    let line = text_at(r, &["look", "look", "line"]);
    if !says(&line, st::EVERY_USER) || !says(&line, st::CRITICAL) {
        out.push(format!(
            "look: the line does not say a critical release is for an administrator to install ({})",
            shown(&line)
        ));
    }
    let switch = text_at(r, &["look", "look", "switch"]);
    if !switch.is_empty() {
        out.push(format!(
            "look: a copy for every user shows the mode switch ({})",
            shown(&switch)
        ));
    }
    menu_problems(r, st::CRITICAL_MENU_ITEM, out);
    installs_nothing(r, "look", newer, out);
    not_overdue_problems(r, out);
    overdue_problems(r, out);
    for step in ["not_overdue", "overdue"] {
        let note = text_at(r, &[step, "look", "note"]);
        if says(&note, NOT_VERIFIED) {
            out.push(format!(
                "{step}: a copy for every user says its information is overdue ({})",
                shown(&note)
            ));
        }
    }
    if yes_at(r, &["overdue", "update_folder"]) {
        out.push("overdue: a copy for every user made an update folder".into());
    }
    if !matches!(at(r, &["program_update_folder"]), Some(Value::Bool(false))) {
        out.push(format!(
            "overdue: a copy for every user made an update folder in Program Files ({})",
            py::str_of(r.get("program_update_folder"))
        ));
    }
}

/// What a case found wrong.
pub fn problems(r: &Results, case: Case, older: &str, newer: &str) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(r.get("error")) {
        out.push(format!("the steps stopped: {}", py::str_of(r.get("error"))));
    }
    let installed = text_at(r, &["installed_version"]);
    if installed != older {
        out.push(format!(
            "install: the installed version is {}, not {older}",
            shown(&installed)
        ));
    }
    if !yes_at(r, &["server_running"]) {
        out.push("the stand-in for github.com did not start".into());
    }
    match case {
        Case::Modes => modes_problems(r, newer, &mut out),
        Case::Metered => metered_problems(r, newer, &mut out),
        Case::EveryUser => every_user_problems(r, newer, &mut out),
    }
    out
}

// --- on this PC -------------------------------------------------------------------------------------------------

/// The Sandbox's configuration for a case: [`bu::wsb`] with the case's logon, the network on for `--metered`
/// (Windows keeps a cost only for a network there is).
pub fn wsb(work: &Path, case: Case) -> String {
    let config = bu::wsb(work, case.name());
    if case == Case::Metered {
        config.replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>")
    } else {
        config
    }
}

/// [`bu::prepare`] for a case: for `--every-user` the release is critical; the Sandbox's configuration is the
/// case's.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    case: Case,
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    older: &str,
    newer: &str,
    tools: Option<&Path>,
) -> Result<()> {
    bu::prepare(installer, newer_installer, work, key, older, newer, tools, false)?;
    if case == Case::EveryUser {
        let package = work.join("in/www").join(format!(
            "thoron-{newer}-{}-installer.exe",
            bu::variant_of(newer_installer)
        ));
        let (raw, sig) = st::signed_release(
            newer,
            bu::packages(&package, bu::variant_of(newer_installer), "installed")?,
            Some(older),
            key,
            bu::NEWER_THORON,
            true,
        )?;
        std::fs::write(work.join("in/www/update.json"), raw)?;
        std::fs::write(work.join("in/www/update.json.sig"), sig)?;
    }
    files::write_text(&work.join("thoron-test.wsb"), &wsb(work, case))?;
    Ok(())
}

/// The run of a case in Windows Sandbox: its findings and the two builds (older, newer).
pub fn run(
    case: Case,
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    timeout: f64,
    tools: &Path,
) -> Result<(Results, String, String)> {
    let (older, newer) = bu::versions(installer, newer_installer)?;
    prepare(case, installer, newer_installer, work, key, &older, &newer, Some(tools))?;
    shared::start(&work.join("thoron-test.wsb"))?;
    let found = shared::wait(&work.join("out/results.json"), timeout);
    Ok((found, older, newer))
}

/// The check's lines for a case run: its findings, each problem, and the verdict; the exit status.
pub fn report(r: &Results, case: Case, older: &str, newer: &str, out: &mut dyn Write) -> u8 {
    let found = problems(r, case, older, newer);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(r.clone()), 1));
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if found.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", found.len())
    };
    let _ = writeln!(
        out,
        "SANDBOX BROWSER UPDATE CHECK ({}, {older} to {newer}): {verdict}",
        case.option()
    );
    u8::from(!found.is_empty())
}
