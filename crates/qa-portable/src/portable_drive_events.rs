// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_drive_events.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyjson::Value;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::portable_check::{self as pc, Found};
use crate::winsys::{self, Started};
use thoron_release::portable as po;

pub const LETTER: &str = "W";
/// The account of Windows Sandbox.
pub const SANDBOX_ACCOUNT: &str = "WDAGUtilityAccount";
/// The launcher's kStartFailed: it said why and started nothing.
pub const REFUSED: i64 = 4;
pub const VHD: &str = "C:\\usb-events.vhdx";
/// How long after the pull the check looks whether Thoron ended.
pub const PULL_WAIT_S: f64 = 30.0;
pub const FILES: [&str; 2] = ["Local State", "Default/Preferences"];
pub const KEPT: &str = "the same as before the pull";

/// What the disk steps ask of the machine; tests stand in for it.
pub trait Machine {
    /// `os.environ.get("USERNAME")`.
    fn username(&self) -> Option<String>;
    /// `os.environ.get("TEMP", r"C:\Windows\Temp")`.
    fn temp(&self) -> PathBuf;
    /// A program run to its end with its output caught: its exit status.
    fn run(&self, args: &[String]) -> i64;
    fn file_system(&self, letter: &str) -> String;
    fn letter_there(&self) -> bool;
    fn sleep(&self, seconds: f64);
    /// Where the virtual disk is made.
    fn vhd(&self) -> PathBuf;
}

/// This Windows itself.
pub struct Real;

impl Machine for Real {
    fn username(&self) -> Option<String> {
        std::env::var("USERNAME").ok()
    }

    fn temp(&self) -> PathBuf {
        std::env::var_os("TEMP").map_or_else(|| PathBuf::from("C:\\Windows\\Temp"), PathBuf::from)
    }

    fn run(&self, args: &[String]) -> i64 {
        thoron_qa::process::run(Command::new(&args[0]).args(&args[1..]), None).map_or(1, |done| done.code)
    }

    fn file_system(&self, letter: &str) -> String {
        file_system(letter)
    }

    fn letter_there(&self) -> bool {
        letter_there()
    }

    fn sleep(&self, seconds: f64) {
        py::sleep(seconds);
    }

    fn vhd(&self) -> PathBuf {
        PathBuf::from(VHD)
    }
}

pub fn in_sandbox(m: &dyn Machine) -> bool {
    cfg!(windows) && m.username().as_deref() == Some(SANDBOX_ACCOUNT)
}

/// The lines run as a diskpart script; diskpart's exit status (0: every line worked).
pub fn diskpart(m: &dyn Machine, lines: &[String]) -> i64 {
    let script = m.temp().join("thoron-diskpart.txt");
    // no \r\r\n on Windows
    if fs::write(&script, format!("{}\r\n", lines.join("\r\n"))).is_err() {
        return 1;
    }
    m.run(&["diskpart".to_string(), "/s".to_string(), script.display().to_string()])
}

/// The file system Windows reports for a drive ("FAT32", "exFAT", "NTFS"), "" when there is no such drive.
/// These names are the same in every Windows language.
pub fn file_system(letter: &str) -> String {
    winsys::file_system(letter)
}

pub fn letter_there() -> bool {
    Path::new(&format!("{LETTER}:\\")).exists()
}

fn select(m: &dyn Machine) -> String {
    format!("select vdisk file={}", m.vhd().display())
}

pub fn attach(m: &dyn Machine, readonly: bool) -> bool {
    diskpart(
        m,
        &[
            select(m),
            format!("attach vdisk{}", if readonly { " readonly" } else { "" }),
        ],
    );
    for _ in 0..30 {
        if m.letter_there() {
            return true;
        }
        diskpart(
            m,
            &[
                select(m),
                "select partition 1".into(),
                format!("assign letter={LETTER}"),
            ],
        );
        m.sleep(1.0);
    }
    false
}

/// The disk detached: true once its drive letter is gone.
pub fn detach(m: &dyn Machine) -> bool {
    diskpart(m, &[select(m), "detach vdisk".into()]);
    for _ in 0..30 {
        if !m.letter_there() {
            return true;
        }
        m.sleep(1.0);
    }
    !m.letter_there()
}

pub fn make_disk(m: &dyn Machine) -> bool {
    let _ = fs::remove_file(m.vhd());
    let code = diskpart(
        m,
        &[
            format!("create vdisk file={} maximum=4000 type=expandable", m.vhd().display()),
            "attach vdisk".into(),
            "create partition primary".into(),
            "format fs=fat32 quick label=THORONUSB".into(),
            format!("assign letter={LETTER}"),
        ],
    );
    code == 0 && m.file_system(LETTER) == "FAT32"
}

pub fn whole_json(path: &Path) -> bool {
    files::read_text(path).is_ok_and(|text| py::loads(&text).is_ok())
}

/// The profile's key as Local State keeps it (os_crypt.encrypted_key); None when it cannot be read. It is only
/// compared, never printed.
pub fn encrypted_key(local_state: &Path) -> Option<Value> {
    let text = files::read_text(local_state).ok()?;
    let state = py::loads(&text).ok()?;
    let key = state.as_object()?.get("os_crypt")?.as_object()?.get("encrypted_key")?;
    py::truthy(key).then(|| key.clone())
}

/// A process held by its number, so the check sees when it ends.
pub trait Held {
    fn wait(&self, timeout: Option<f64>) -> Result<i64>;
    fn close(&mut self);
}

impl Held for Started {
    fn wait(&self, timeout: Option<f64>) -> Result<i64> {
        Started::wait(self, timeout)
    }

    fn close(&mut self) {
        Started::close(self);
    }
}

/// Each process held by its number (`pc.Started`), so the check sees when it ends: once its drive is gone, a
/// process's program path no longer opens. One that already ended is left out.
pub fn hold(pids: &[u32], started: &mut dyn FnMut(u32) -> Result<Box<dyn Held>>) -> Vec<Box<dyn Held>> {
    pids.iter().filter_map(|pid| started(*pid).ok()).collect()
}

pub fn ended(process: &dyn Held) -> bool {
    process.wait(Some(0.0)).is_ok()
}

/// Seconds until every held process had ended; None when one still ran `limit_s` seconds on.
pub fn ended_within(
    held: &[Box<dyn Held>],
    limit_s: f64,
    monotonic: &mut dyn FnMut() -> f64,
    sleep: &mut dyn FnMut(f64),
) -> Option<f64> {
    let began = monotonic();
    loop {
        let waited = monotonic() - began;
        if held.iter().all(|p| ended(p.as_ref())) {
            return Some(py::round(waited, 1));
        }
        if waited >= limit_s {
            return None;
        }
        sleep(0.5);
    }
}

/// What the pulled step saw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    /// None: the drive was not pulled.
    pub detached: Option<bool>,
    pub ended_s: Option<f64>,
    pub back: bool,
    /// Each profile file and whether it is whole JSON, read before Thoron starts again.
    pub whole: Option<Vec<(String, bool)>>,
    pub key: Option<String>,
    pub again: Option<Found>,
}

/// What became of Thoron at the pull, as the step reports it.
pub fn fate(seen: &Seen) -> String {
    match seen.detached {
        None => "the drive was not pulled".into(),
        Some(false) => format!("the drive was not detached ({LETTER}: was still there)"),
        Some(true) => match seen.ended_s {
            None => format!("the drive detached; Thoron still ran {} s after", py::num(PULL_WAIT_S)),
            Some(s) => format!("the drive detached; Thoron ended {} s after", py::format_g(s)),
        },
    }
}

/// What is wrong in what the pulled step saw (see pulled()).
pub fn pulled_problems(seen: &Seen) -> Vec<String> {
    let mut found = Vec::new();
    if seen.detached == Some(false) {
        found.push(format!(
            "the drive was not detached ({LETTER}: was still there), so nothing was pulled from under Thoron"
        ));
    }
    if !seen.back {
        found.push("the drive was not attached again".into());
        return found;
    }
    for (name, whole) in seen.whole.iter().flatten() {
        if !whole {
            found.push(format!("{name} is not whole JSON after the pull"));
        }
    }
    if seen.key.as_deref() != Some(KEPT) {
        let key = seen.key.as_deref().filter(|k| !k.is_empty()).unwrap_or("not known");
        found.push(format!("the profile's key in Local State is {key}"));
    }
    let again = seen.again.clone().unwrap_or_default();
    if let Some(error) = again.error.as_deref().filter(|e| !e.is_empty()) {
        found.push(format!("the next start: {error}"));
    }
    let before_ok = again
        .before
        .as_ref()
        .is_some_and(|b| py::eq(b, &thoron_common::py_json!(21)) || py::eq(b, &thoron_common::py_json!(33)));
    if !before_ok {
        found.push(format!(
            "the setting reads {}, neither the one from before nor the new one",
            py::repr_of(again.before.as_ref())
        ));
    }
    found
}

/// A launcher that was started, to be waited for.
pub trait Launched {
    fn wait(&mut self, timeout: f64) -> Result<i64>;
}

impl Launched for thoron_qa::process::Process {
    fn wait(&mut self, timeout: f64) -> Result<i64> {
        self.wait_timeout(timeout)
    }
}

/// What the pulled step does to the drive, the launcher and the browser; tests stand in for it.
pub trait Events {
    fn detach(&mut self) -> bool;
    fn attach(&mut self, readonly: bool) -> bool;
    /// The launcher started as a double click starts it (`subprocess.Popen(pc.start_line(package), ...)`).
    fn launch(&mut self, package: &Path, working: &Path, temp: &Path, said: &Path) -> Result<Box<dyn Launched>>;
    /// The setting changed on chrome://settings through DevTools: what it reads afterwards.
    fn set_setting(&mut self, profile: &Path, value: i64) -> Result<Value>;
    fn sleep(&mut self, seconds: f64);
    fn own_processes(&mut self, belongs: &dyn Fn(&str) -> bool) -> Result<Vec<(u32, u32)>>;
    fn hold(&mut self, pid: u32) -> Result<Box<dyn Held>>;
    fn ended_within(&mut self, held: &[Box<dyn Held>], limit_s: f64) -> Option<f64>;
    fn stop_own(&mut self, belongs: &dyn Fn(&str) -> bool, scratch: &Path, patience_s: f64) -> Result<i64>;
    /// A program run to its end with its output caught (`subprocess.run(args, capture_output=True)`).
    fn run(&mut self, args: &[String]);
    fn one_start(
        &mut self,
        package: &Path,
        working: &Path,
        temp: &Path,
        change: Option<i64>,
        belongs: &dyn Fn(&str) -> bool,
    ) -> Result<Found>;
}

impl Events for Real {
    fn detach(&mut self) -> bool {
        detach(self)
    }

    fn attach(&mut self, readonly: bool) -> bool {
        attach(self, readonly)
    }

    fn launch(&mut self, package: &Path, working: &Path, temp: &Path, said: &Path) -> Result<Box<dyn Launched>> {
        Ok(Box::new(pc::start_launcher(package, working, temp, said, true)?))
    }

    fn set_setting(&mut self, profile: &Path, value: i64) -> Result<Value> {
        let port = pc::devtools_port(profile, 3)?;
        let mut ws = pc::open_socket(port, "chrome://settings/")?;
        pc::wait_for(&mut ws, pc::READY_JS, &|v| Ok(py::truthy(v)), 40.0)?;
        pc::evaluate(&mut ws, &pc::set_js(value))?;
        let changed = pc::evaluate(&mut ws, pc::GET_JS)?;
        ws.close();
        Ok(changed)
    }

    fn sleep(&mut self, seconds: f64) {
        py::sleep(seconds);
    }

    fn own_processes(&mut self, belongs: &dyn Fn(&str) -> bool) -> Result<Vec<(u32, u32)>> {
        pc::own_processes(belongs, po::PROGRAM)
    }

    fn hold(&mut self, pid: u32) -> Result<Box<dyn Held>> {
        Ok(Box::new(Started::new(pid)?))
    }

    fn ended_within(&mut self, held: &[Box<dyn Held>], limit_s: f64) -> Option<f64> {
        ended_within(held, limit_s, &mut py::monotonic, &mut py::sleep)
    }

    fn stop_own(&mut self, belongs: &dyn Fn(&str) -> bool, scratch: &Path, patience_s: f64) -> Result<i64> {
        pc::stop_own(belongs, scratch, patience_s)
    }

    fn run(&mut self, args: &[String]) {
        let _ = thoron_qa::process::run(Command::new(&args[0]).args(&args[1..]), None);
    }

    fn one_start(
        &mut self,
        package: &Path,
        working: &Path,
        temp: &Path,
        change: Option<i64>,
        belongs: &dyn Fn(&str) -> bool,
    ) -> Result<Found> {
        pc::one_start(package, working, temp, change, belongs)
    }
}

/// The disk detached while Thoron runs, attached again, and Thoron started on it: (problems, what was seen).
pub fn pulled(
    ev: &mut dyn Events,
    package: &Path,
    working: &Path,
    temp: &Path,
    belongs: &dyn Fn(&str) -> bool,
) -> Result<(Vec<String>, String)> {
    ev.detach();
    if !ev.attach(false) {
        return Ok((
            vec![format!("the disk was not attached writable again on {LETTER}:")],
            String::new(),
        ));
    }
    let mut found = Vec::new();
    let mut seen = Seen::default();
    let mut changed: Option<Value> = None;
    let mut held: Vec<Box<dyn Held>> = Vec::new();
    let profile = package.join(po::PROFILE_DIR);
    let key_before = encrypted_key(&profile.join("Local State")); // compared after the pull, never printed
    let _ = fs::remove_file(profile.join("DevToolsActivePort"));
    let said = temp.parent().unwrap_or(temp).join(pc::SAID);
    let mut launcher = ev.launch(package, working, temp, &said)?;
    let tried = (|| -> Result<()> {
        launcher.wait(pc::LAUNCHER_S)?;
        changed = Some(ev.set_setting(&profile, 33)?);
        ev.sleep(3.0);
        let pids: Vec<u32> = ev.own_processes(belongs)?.into_iter().map(|(pid, _)| pid).collect();
        held = pids.iter().filter_map(|pid| ev.hold(*pid).ok()).collect();
        if held.is_empty() {
            return Err(Error::Runtime(
                "no Thoron process ran from the drive before the pull".into(),
            ));
        }
        let detached = ev.detach(); // pulled out, Thoron still running
        seen.detached = Some(detached);
        if detached {
            seen.ended_s = ev.ended_within(&held, PULL_WAIT_S);
        }
        Ok(())
    })();
    if let Err(e) = tried {
        found.push(format!("{}: {e}", crate::util::type_name(&e)));
    }
    ev.stop_own(belongs, temp, 5.0)?;
    // processes of a detached drive are matched by their program path, which no longer opens: stop by name
    ev.run(&["taskkill".into(), "/F".into(), "/IM".into(), po::PROGRAM.into()]);
    for process in &mut held {
        process.close();
    }
    seen.back = ev.attach(false);
    if seen.back {
        // read before Thoron starts again: its next start rewrites both files
        seen.whole = Some(
            FILES
                .iter()
                .map(|name| (name.to_string(), whole_json(&profile.join(name))))
                .collect(),
        );
        let key_after = encrypted_key(&profile.join("Local State"));
        seen.key = Some(
            match (&key_before, &key_after) {
                (None, _) => "not there before the pull",
                (Some(before), Some(after)) if py::eq(before, after) => KEPT,
                _ => "not the one from before the pull",
            }
            .to_string(),
        );
        seen.again = Some(ev.one_start(package, working, temp, None, belongs)?);
    }
    found.extend(pulled_problems(&seen));
    let whole = if seen.back {
        let all = seen.whole.iter().flatten().all(|(_, w)| *w);
        if all {
            "True"
        } else {
            "False"
        }
    } else {
        "None"
    };
    let detail = format!(
        "setting 33 set ({}), {} Thoron processes ran; {}; attached again: {}; before the next start Local State and \
         Preferences whole: {whole}, the key {}; the next start read setting {}",
        py::str_of(changed.as_ref()),
        held.len(),
        fate(&seen),
        if seen.back { "True" } else { "False" },
        seen.key.as_deref().unwrap_or("None"),
        py::repr_of(seen.again.as_ref().and_then(|a| a.before.as_ref()))
    );
    Ok((found, detail))
}

/// What `run` is given.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub updater: PathBuf,
    pub work: PathBuf,
    pub variant: String,
}

pub fn run(m: &dyn Machine, a: &Options, out: &mut dyn Write) -> Result<Vec<String>> {
    if !in_sandbox(m) {
        // it makes and detaches disks and stops every thoron.exe after a pull: never on a person's own PC
        return Ok(vec!["refused: it runs only in Windows Sandbox".into()]);
    }
    let mut problems: Vec<String> = Vec::new();
    let mut step = |name: &str, found: &[String], detail: &str, out: &mut dyn Write| {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let tail: String = found.iter().map(|p| format!(" | {p}")).collect();
        let _ = writeln!(out, "{verdict}  {name}: {detail}{tail}");
        let _ = out.flush();
        problems.extend(found.iter().map(|p| format!("{name}: {p}")));
    };
    fs::create_dir_all(&a.work)?;
    let (working, temp) = (a.work.join("working directory"), a.work.join("temp"));
    fs::create_dir_all(&working)?;
    fs::create_dir_all(&temp)?;
    if !make_disk(m) {
        let fs_name = m.file_system(LETTER);
        let shown = if fs_name.is_empty() {
            "no drive".to_string()
        } else {
            fs_name
        };
        step(
            "disk",
            &["the FAT32 virtual disk was not made".into()],
            &format!("{LETTER}: ({shown})"),
            out,
        );
        return Ok(problems);
    }
    let made = po::build(
        &a.chrome_bin,
        &a.work.join("dist"),
        &a.variant,
        &a.launcher,
        &a.updater,
        po::EPOCH,
        true,
    )
    .map_err(|e| Error::Os(e.0))?;
    // a drive's root holds System Volume Information too
    let place = PathBuf::from(format!("{LETTER}:\\portable"));
    fs::create_dir(&place)?;
    let bad = pc::unpack(&made.zip.clone().unwrap_or_default(), &place, &made.package)?;
    let package = place.join(po::FOLDER);
    let root = pc_normcase(&format!("{LETTER}:\\"));
    let belongs = move |image: &str| crate::util::normcase(image).starts_with(&root);
    let first = pc::one_start(&package, &working, &temp, Some(21), &belongs)?;
    let mut found = bad;
    found.extend(first.error.clone().filter(|e| !e.is_empty()));
    if !py::eq_of(first.after.as_ref(), &thoron_common::py_json!(21)) {
        found.push("the setting was not changed".into());
    }
    step(
        "first",
        &found,
        &format!(
            "started from {LETTER}: (FAT32), setting {} -> {}, closed",
            Found::shown(&first.before),
            Found::shown(&first.after)
        ),
        out,
    );

    // write-protected: the same disk, attached read-only; the launcher started as a double click starts it
    let before = pc::names_in(&pc::real_places());
    detach(m);
    let attached = attach(m, true);
    let writable = fs::write(package.join("probe.txt"), "x").is_ok();
    let said_file = temp.parent().unwrap_or(&temp).join(pc::SAID);
    let _ = fs::remove_file(&said_file);
    let (mut code, mut running) = (None, None);
    if attached {
        let mut proc = pc::start_launcher(&package, &working, &temp, &said_file, true)?;
        match proc.wait_timeout(pc::LAUNCHER_S) {
            Ok(c) => code = Some(c),
            Err(Error::Expired(_)) => proc.kill(),
            Err(e) => return Err(e),
        }
        m.sleep(10.0);
        running = Some(pc::own_processes(&belongs, po::PROGRAM)?.len());
        pc::stop_own(&belongs, &temp, 5.0)?;
    }
    let said = pc::read_said(&said_file).unwrap_or_default();
    let after = pc::names_in(&pc::real_places());
    let mut found = Vec::new();
    if !attached || writable {
        found.push(format!(
            "the disk was not write-protected (attached {}, writable {})",
            if attached { "True" } else { "False" },
            if writable { "True" } else { "False" }
        ));
    }
    if let Some(n) = running.filter(|n| *n > 0) {
        found.push(format!("{n} Thoron processes ran on a profile they cannot write"));
    }
    let code_shown = code.map_or("None".to_string(), |c| c.to_string());
    if code != Some(REFUSED) || !said.contains("write-protected") {
        found.push(format!(
            "the launcher did not refuse with its message (exit {code_shown})"
        ));
    }
    let host = pc::host_problems(&before, &after);
    found.extend(host.clone());
    let said_repr: String = thoron_common::python::repr(py::strip(&said))
        .chars()
        .take(200)
        .collect();
    step(
        "protected",
        &found,
        &format!(
            "launcher exit {code_shown}, it said {said_repr}; Thoron processes after 10 s: {}; nothing new in the \
             computer's own Thoron folders: {}",
            running.map_or("None".to_string(), |n| n.to_string()),
            if host.is_empty() { "True" } else { "False" }
        ),
        out,
    );

    // pulled out while Thoron runs
    let (found, detail) = pulled(&mut Real, &package, &working, &temp, &belongs)?;
    step("pulled", &found, &detail, out);
    detach(m);
    Ok(problems)
}

fn pc_normcase(text: &str) -> String {
    crate::util::normcase(text)
}

/// The check's run: its problems.
pub type RunFn<'a> = dyn Fn(&dyn Machine, &Options, &mut dyn Write) -> Result<Vec<String>> + 'a;

/// What `main` uses that tests replace.
pub struct Hooks<'a> {
    pub machine: &'a dyn Machine,
    pub run: &'a RunFn<'a>,
}

pub const PROG: &str = "thoron-qa-portable portable-drive-events";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(
        &Hooks {
            machine: &Real,
            run: &run,
        },
        argv,
        out,
        err,
    )
}

pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--variant", Kind::Text).choices(po::VARIANTS),
    ];
    let a = match crate::parse(PROG, crate::texts::PORTABLE_DRIVE_EVENTS, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !cfg!(windows) {
        let _ = writeln!(
            out,
            "PORTABLE DRIVE EVENTS: does not apply here (the package is for Windows)"
        );
        return 0;
    }
    if !in_sandbox(hooks.machine) {
        // it makes and detaches disks and stops every thoron.exe after a pull: never on a person's own PC
        let _ = writeln!(out, "PORTABLE DRIVE EVENTS: refused, it runs only in Windows Sandbox");
        return 2;
    }
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    let options = Options {
        chrome_bin: path("--chrome-bin"),
        launcher: path("--launcher"),
        updater: path("--updater"),
        work: path("--work"),
        variant: a.get("--variant").unwrap_or("win-x64-avx2").to_string(),
    };
    let problems = match (hooks.run)(hooks.machine, &options, out) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE DRIVE EVENTS: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE DRIVE EVENTS: FAILED ({} problem(s))", problems.len());
        1
    }
}
