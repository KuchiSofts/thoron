// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_smartscreen_check.py: the install guide's step for the "Windows protected your PC" warning,
//! on a clean Windows (ROADMAP D.2, S.8). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-smartscreen-check`.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `smartscreen-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools`. Its UI Automation is thoron-qa's
//! ([`thoron_qa::uia`]), the same searches System.Windows.Automation made.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::sandbox_vivaldi_opera_check::wsb;
use thoron_qa::uia::{self, Condition, Desktop, Element, Failure, Scope};

use crate::logon::{self, Start, System};
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The install guide's step for the "Windows protected your PC" warning, on a clean Windows (ROADMAP D.2, S.8).
Windows only.

Thoron's programs are not signed yet (S.8), so Windows' SmartScreen may stop an installer downloaded from the
web. docs/user/INSTALL.md step 5 says to choose **More info**, then **Run anyway**. In Windows Sandbox (a clean
Windows; networking on, since SmartScreen asks Microsoft about the file) the installer is put into Downloads
marked the way a browser marks a download from the web (the Zone.Identifier stream: the Internet zone and
the release's address) and opened the way Explorer opens it. Then, by UI Automation and never by the words of
the PC's language:

    warning      SmartScreen's window comes up for the installer (or Windows lets it start without one: then
                 the step is not needed on this Windows, which is reported as such)
    run anyway   its link (More info) shows a second button; pressing it starts Thoron's installer, which
                 shows its own question

    py -3 -I tools/qa/sandbox_smartscreen_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
        [--tools <target>\release]
Exit status 0 when the warning came and Run anyway started the installer, or when no warning came and the
installer started at once (reported). Nothing is installed on the PC itself.
"#;

/// Where the release's installer is downloaded from (the Zone.Identifier's HostUrl).
pub const RELEASE_URL: &str =
    r#"https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/thoron_AVX2_mini_installer.exe"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "smartscreen-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program copied into the Sandbox from `--tools`, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The installer's processes: the file as it was downloaded, and the Setup it starts.
pub const INSTALLERS: [&str; 2] = ["thoron_AVX2_mini_installer", "setup"];
/// SmartScreen's processes: its own, and (Windows 11) the one that draws the warning's content inside a frame
/// window Explorer owns.
pub const SMARTSCREEN: [&str; 2] = ["smartscreen", "CHXSmartScreen"];
/// ControlType.Hyperlink's ID.
pub const HYPERLINK: i32 = 50005;

/// What a browser writes beside a file it downloaded from the web: the text of its Zone.Identifier stream (the
/// Internet zone, the release page and the release's address).
pub fn zone_identifier() -> String {
    format!(
        "[ZoneTransfer]\r\nZoneId=3\r\nReferrerUrl=https://github.com/KuchiSofts/thoron/releases\r\nHostUrl={RELEASE_URL}"
    )
}

/// `smartscreen-logon`, what the Sandbox runs at logon (run.ps1 was): the network waited for; the installer put
/// into Downloads, marked as a download from the web and opened through Explorer; SmartScreen's warning waited
/// for (or the installer starting without one); what runs and what the desktop shows written down (programs,
/// window classes and kinds of controls, never words); on the warning, More info and then the button it added
/// pressed by UI Automation; then the installer ended. Each step is saved as `reached` in out\results.json; a step
/// that threw in the script ends the steps with its message as `error`; then the PC is shut down. Its waits are
/// the desktop's clock. Under any other account than the Sandbox's it stops at once.
pub fn logon<D: Desktop>(system: &dyn System, desktop: &D, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, desktop, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    desktop.sleep(2.0);
    // `shutdown.exe /s /t 0`, a line of the script: one that does not start was an error it wrote
    if let Err(e) = system.run_quiet("shutdown.exe", &["/s", "/t", "0"]) {
        eprintln!("{}", logon::not_run("shutdown.exe", &e));
    }
    0
}

#[cfg(windows)]
fn logon_main(_args: &[String]) -> u8 {
    let desktop = match uia::com::ComDesktop::new() {
        Ok(desktop) => Screen::Com(desktop),
        Err(failure) => Screen::Broken(failure),
    };
    logon(&logon::Real::default(), &desktop, &mut io::stdout())
}

/// UI Automation is Windows' own, and so is the Sandbox.
#[cfg(not(windows))]
fn logon_main(_args: &[String]) -> u8 {
    let _ = writeln!(io::stdout(), "only inside Windows Sandbox");
    2
}

/// The logon's desktop: UI Automation's, or, when it could not be had, one whose root is that failure (the
/// script's `[AutomationElement]::RootElement` threw where it was first used).
#[cfg(windows)]
enum Screen {
    Com(uia::com::ComDesktop),
    Broken(Failure),
}

#[cfg(windows)]
impl Desktop for Screen {
    type Element = uia::com::ComElement;

    fn root(&self) -> std::result::Result<Self::Element, Failure> {
        match self {
            Screen::Com(desktop) => desktop.root(),
            Screen::Broken(failure) => Err(failure.clone()),
        }
    }

    fn pids(&self, name: &str) -> HashSet<u32> {
        match self {
            Screen::Com(desktop) => desktop.pids(name),
            Screen::Broken(_) => logon::Real::default().pids(name).into_iter().collect(),
        }
    }

    fn enter(&self) -> std::result::Result<(), Failure> {
        match self {
            Screen::Com(desktop) => desktop.enter(),
            Screen::Broken(failure) => Err(failure.clone()),
        }
    }

    fn sleep(&self, seconds: f64) {
        py::sleep(seconds);
    }

    fn now(&self) -> f64 {
        py::monotonic()
    }
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
}

/// The script's `Mark`: the step reached, saved.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
}

fn failed(failure: Failure) -> String {
    failure.to_string()
}

/// `[bool](Get-Process -Name <names> -ErrorAction SilentlyContinue)`: a process of one of them runs.
fn running<D: Desktop>(desktop: &D, names: &[&str]) -> bool {
    names.iter().any(|name| !desktop.pids(name).is_empty())
}

/// The script's `SmartScreenWindow`: the top-level window that is SmartScreen's, or that holds an element of one
/// of SmartScreen's processes; none when no such process runs. Err: what threw.
fn smartscreen_window<D: Desktop>(desktop: &D) -> std::result::Result<Option<D::Element>, String> {
    let ids: Vec<u32> = SMARTSCREEN.iter().flat_map(|name| desktop.pids(name)).collect();
    if ids.is_empty() {
        return Ok(None);
    }
    let windows = desktop
        .root()
        .map_err(failed)?
        .find_all(Scope::Children, Condition::True)
        .map_err(failed)?;
    for window in windows {
        if ids.contains(&window.process_id().map_err(failed)?) {
            return Ok(Some(window));
        }
        for id in &ids {
            if window
                .find_first(Scope::Descendants, Condition::ProcessId(*id))
                .map_err(failed)?
                .is_some()
            {
                return Ok(Some(window));
            }
        }
    }
    Ok(None)
}

/// `Sort-Object -Unique` of names: in the culture's order, case ignored, each once. Names that differ only in
/// case are kept as one; which of them stays depends on how .NET's sort met them (measured) and is not followed:
/// here the first is kept. (`$null`, a process that was gone, Sort-Object left out.)
pub fn sort_unique(mut names: Vec<String>) -> Vec<String> {
    logon::culture_sort(&mut names);
    names.dedup_by(|later, kept| later.to_lowercase() == kept.to_lowercase());
    names
}

/// The script's line for a top-level window: "<its program>: <its class> [<the programs of the elements inside>]
/// {<kind>=<count> ...}", the programs sorted and each once, the kinds (each without "ControlType.", "" for one
/// System.Windows.Automation does not know) in the order they first come, case ignored (Group-Object, measured).
/// Err: what threw.
pub fn window_line<E: Element>(system: &dyn System, window: &E) -> std::result::Result<String, String> {
    let inside = window.find_all(Scope::Descendants, Condition::True).map_err(failed)?;
    let names = system.process_names();
    let name_of = |pid: u32| names.iter().find(|(p, _)| *p == pid).map(|(_, name)| name.clone());
    let mut owners = Vec::new();
    for element in &inside {
        if let Some(name) = name_of(element.process_id().map_err(failed)?) {
            owners.push(name);
        }
    }
    let mut kinds: Vec<(String, usize)> = Vec::new();
    for element in &inside {
        let kind = uia::programmatic_name(element.control_type().map_err(failed)?)
            .unwrap_or_default()
            .replace("ControlType.", "");
        match kinds.iter_mut().find(|(k, _)| k.to_lowercase() == kind.to_lowercase()) {
            Some((_, count)) => *count += 1,
            None => kinds.push((kind, 1)),
        }
    }
    let own = name_of(window.process_id().map_err(failed)?).unwrap_or_default();
    let class = window.class_name().map_err(failed)?;
    let kinds: Vec<String> = kinds.iter().map(|(kind, count)| format!("{kind}={count}")).collect();
    Ok(format!(
        "{own}: {class} [{}] {{{}}}",
        sort_unique(owners).join(","),
        kinds.join(" ")
    ))
}

/// What the script kept of a button to know it again: its AutomationId and Name.
fn button_key<E: Element>(button: &E) -> std::result::Result<String, String> {
    Ok(format!(
        "{}|{}",
        button.automation_id().map_err(failed)?,
        button.name().map_err(failed)?
    ))
}

/// The script's `OfType`: the elements of a control type inside the warning.
fn of_type<E: Element>(root: &E, kind: i32) -> std::result::Result<Vec<E>, String> {
    root.find_all(Scope::Descendants, Condition::ControlType(kind))
        .map_err(failed)
}

/// The script's steps, in its order. Err: what threw.
fn steps<D: Desktop>(system: &dyn System, desktop: &D, r: &mut Ps) -> std::result::Result<(), String> {
    mark(system, r, "network");
    for _ in 0..90 {
        if system.resolves("www.microsoft.com") {
            break;
        }
        desktop.sleep(2.0);
    }
    mark(system, r, "download");
    let downloads = logon::join(&system.env("USERPROFILE"), "Downloads");
    if let Err(e) = system.make_dirs(&downloads) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }
    let file = logon::join(&downloads, "thoron_AVX2_mini_installer.exe");
    let installer =
        logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe").ok_or(logon::NULL_PATH)?;
    if let Err(e) = system.copy(&installer, &file) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    // what a browser writes beside a file it downloaded from the web (Set-Content's ANSI: the text is ASCII)
    let stream = format!("{file}:Zone.Identifier");
    if let Err(e) = logon::set_content_ascii(system, &stream, &zone_identifier()) {
        eprintln!("Set-Content : {}", logon::system_message(&e));
    }
    r.set(
        "marked",
        Ps::Str(logon::read_text_default(system, &stream).unwrap_or_default()),
    );
    mark(system, r, "open");
    // as a person opens it: Explorer opens the file through the shell, which applies the download's zone (the
    // shell's own ShellExecute call returns "cancelled" to its caller at once when SmartScreen steps in)
    if let Err(e) = system.start("explorer.exe", &[format!("\"{file}\"")], &Start::default()) {
        r.set("open_error", Ps::Str(logon::start_failed(&e)));
    }
    // SmartScreen asks Microsoft about the file first, which can take a while on a Windows that just started
    let end = desktop.now() + 180.0;
    let (warning, mut installer) = loop {
        desktop.sleep(1.0);
        let warning = smartscreen_window(desktop)?;
        let installer = running(desktop, &INSTALLERS);
        if warning.is_some() || installer || desktop.now() >= end {
            break (warning, installer);
        }
    };
    r.set("warning", Ps::Bool(warning.is_some()));
    // what was there, for a run that saw neither: the programs that run and the windows they show
    let names = sort_unique(system.process_names().into_iter().map(|(_, name)| name).collect());
    r.set("processes", Ps::List(names.into_iter().map(Ps::Str).collect()));
    // each top-level window: its program, its class, and the processes and kinds of the controls inside it (no
    // words: a control's name is in the PC's language)
    let mut windows = Vec::new();
    for window in desktop
        .root()
        .map_err(failed)?
        .find_all(Scope::Children, Condition::True)
        .map_err(failed)?
    {
        windows.push(Ps::Str(window_line(system, &window)?));
    }
    r.set("windows", Ps::List(windows));
    r.set("started_without_warning", Ps::Bool(warning.is_none() && installer));
    if let Some(warning) = &warning {
        mark(system, r, "run anyway");
        let mut before = Vec::new();
        for button in of_type(warning, uia::BUTTON)? {
            before.push(button_key(&button)?);
        }
        r.set("buttons_before", Ps::Int(before.len() as i64));
        let link = of_type(warning, HYPERLINK)?.into_iter().next();
        r.set("more_info", Ps::Bool(link.is_some_and(|link| link.invoke().is_ok())));
        desktop.sleep(2.0);
        let after = of_type(warning, uia::BUTTON)?;
        r.set("buttons_after", Ps::Int(after.len() as i64));
        // the button More info added: Run anyway (-notcontains: case ignored)
        let mut added = None;
        for button in after {
            let key = button_key(&button)?.to_lowercase();
            if !before.iter().any(|known| known.to_lowercase() == key) {
                added = Some(button);
                break;
            }
        }
        r.set(
            "run_anyway",
            Ps::Bool(added.is_some_and(|button| button.invoke().is_ok())),
        );
        let end = desktop.now() + 60.0;
        loop {
            desktop.sleep(1.0);
            installer = running(desktop, &INSTALLERS);
            if installer || desktop.now() >= end {
                break;
            }
        }
    }
    r.set("installer_started", Ps::Bool(installer));
    desktop.sleep(5.0);
    // the script's `WindowsOf`: the top-level windows of the installer's processes
    let ids: HashSet<u32> = INSTALLERS.iter().flat_map(|name| desktop.pids(name)).collect();
    let mut shown = 0;
    for window in desktop
        .root()
        .map_err(failed)?
        .find_all(Scope::Children, Condition::True)
        .map_err(failed)?
    {
        if ids.contains(&window.process_id().map_err(failed)?) {
            shown += 1;
        }
    }
    r.set("installer_windows", Ps::Int(shown));
    for name in INSTALLERS {
        system.kill_named(name);
    }
    Ok(())
}

/// What the run found wrong.
pub fn problems(found: &Results) -> Vec<String> {
    let mut out = Vec::new();
    if py::truthy_of(found.get("error")) {
        out.push(format!("it stopped: {}", py::str_of(found.get("error"))));
    }
    if !py::str_of(found.get("marked")).contains("ZoneId=3") {
        out.push("the installer could not be marked as a download from the web".into());
    }
    if py::truthy_of(found.get("warning")) {
        if !py::truthy_of(found.get("more_info")) {
            out.push("More info could not be pressed".into());
        }
        if !py::truthy_of(found.get("run_anyway")) {
            out.push(format!(
                "no Run anyway button came ({} buttons, then {})",
                py::str_of(found.get("buttons_before")),
                py::str_of(found.get("buttons_after"))
            ));
        }
        if !py::truthy_of(found.get("installer_started")) {
            out.push("Run anyway did not start the installer".into());
        }
    } else if !py::truthy_of(found.get("started_without_warning")) {
        out.push("neither the warning nor the installer came up".into());
    }
    out
}

/// The Sandbox run: the installer and the program inside (from `tools`, under in\tools) put in, the Sandbox
/// started (networking on), its findings read until it is done or `timeout` seconds have passed.
pub fn run(installer: &Path, work: &Path, tools: &Path, timeout: f64) -> Result<Results> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/install", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )?;
    fs::create_dir_all(work.join("in").join("tools"))?;
    for (name, _) in PROGRAMS {
        let file = format!("{name}.exe");
        files::copy2(&tools.join(&file), &work.join("in").join("tools").join(&file))?;
    }
    let config = work.join("thoron-smartscreen.wsb");
    fs::write(&config, logon::with_logon(&wsb(work), LOGON))?;
    shared::start(&config)?;
    Ok(shared::wait(&work.join("out/results.json"), timeout))
}

/// What the run found, printed, and the exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    let issues = problems(found);
    if py::truthy_of(found.get("warning")) {
        let _ = writeln!(out, "the warning came up for the installer");
    } else if py::truthy_of(found.get("started_without_warning")) {
        let _ = writeln!(
            out,
            "no warning on this Windows: the installer started at once (the guide's step 5 was not needed)"
        );
    }
    for issue in &issues {
        let _ = writeln!(out, "      {issue}");
    }
    let verdict = if issues.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", issues.len())
    };
    let _ = writeln!(out, "SMARTSCREEN STEP: {verdict}");
    if issues.is_empty() {
        0
    } else {
        1
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-smartscreen-check";
    let help = shared::doc(DOC, "sandbox_smartscreen_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let tools = shared::tools_folder(&a);
    if let Err(stop) = shared::check_tools(&tools, &PROGRAMS) {
        return stop.exit(err);
    }
    match run(
        &path("--installer"),
        &path("--work"),
        &tools,
        a.float("--timeout").unwrap_or(900.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
