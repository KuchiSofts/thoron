// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks of the updater's parts in the browser share (`sandbox-mini-installer-check`,
//! `sandbox-start-snapshot-check`, `sandbox-start-guard-check`): on the PC, the work folder made and the Sandbox
//! started and read; inside the Sandbox, a portable package unpacked, its `current` read, the browser started,
//! waited for and closed, and the update folder's files read (components/thoron_update: `current`, `update.log`,
//! `pending-snapshot`, `start-guard`, `passed-over`).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{self as sb, Results};
use thoron_qa::{files, py};

use crate::logon::{self, Start, System};
use crate::sandbox_portable_passphrase_check::copytree_ignoring;
use crate::sandbox_thoron_setup_check::work_refusal;
use crate::shared;

/// A step's outcome inside the Sandbox: Err is the message of what stopped it.
pub type Step<T> = std::result::Result<T, String>;

/// What the tests change: Windows Sandbox's program and whether one runs, the start of a Sandbox and its close.
pub struct Hooks<'a> {
    pub sandbox: PathBuf,
    pub sandbox_running: &'a dyn Fn() -> bool,
    pub start: &'a dyn Fn(&Path) -> io::Result<()>,
    pub close: &'a dyn Fn(),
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
            start: &shared::start,
            close: &real_close,
        }
    }
}

/// Why Windows Sandbox cannot be started for a check; None when it can.
pub fn sandbox_refusal(hooks: &Hooks) -> Option<String> {
    if !hooks.sandbox.is_file() {
        return Some("Windows Sandbox is not on".into());
    }
    if (hooks.sandbox_running)() {
        return Some("a Windows Sandbox already runs; only one can, and this check closes its own at the end".into());
    }
    None
}

/// `work` made new with an empty `in` and `out`, and the programs (from `tools`) in `in\tools`. ValueError, before
/// anything is deleted, when `tools` lacks one of them or `work` holds more than a check writes there.
pub fn prepare_work(work: &Path, tools: &Path, programs: &[(&str, &str)]) -> Result<()> {
    shared::check_tools(tools, programs).map_err(|e| Error::Value(e.0))?;
    if let Some(refused) = work_refusal(work) {
        return Err(Error::Value(refused));
    }
    if work.exists() {
        files::rmtree(work);
    }
    fs::create_dir_all(work.join("in"))?;
    fs::create_dir_all(work.join("out"))?;
    shared::copy_tools(tools, programs, &work.join("in").join("tools")).map_err(|e| Error::Os(e.0))?;
    Ok(())
}

/// A package given as a .zip or a folder, put into `work\in` as `<name>.zip` or the folder `<name>`. ValueError
/// for anything else.
pub fn bring_in(source: &Path, work: &Path, option: &str, name: &str) -> Result<()> {
    let inside = work.join("in");
    if source.is_dir() {
        copytree_ignoring(source, &inside.join(name), &[])
    } else if source.is_file() && source.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        Ok(files::copy2(source, &inside.join(format!("{name}.zip")))?)
    } else {
        Err(Error::Value(format!(
            "{option} {} is neither a folder nor a .zip",
            source.display()
        )))
    }
}

/// The Sandbox of `work` started with `config` (a .wsb file written there) and its findings read until it is done
/// or `timeout` seconds have passed; then it is closed. A run that never ended says how far it got (`error`).
pub fn run(hooks: &Hooks, work: &Path, config_name: &str, config: &str, timeout: f64) -> Results {
    let refused = |text: String| {
        let mut found = Map::new();
        found.insert("error".into(), json!(text));
        found
    };
    if let Some(why) = sandbox_refusal(hooks) {
        return refused(why);
    }
    let file = work.join(config_name);
    if let Err(e) = files::write_text(&file, config).and_then(|()| (hooks.start)(&file)) {
        return refused(format!("OSError: {}", thoron_qa::error::os_text(&e)));
    }
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = sb::read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = sb::read_results(&results);
    }
    (hooks.close)();
    if !py::truthy_of(found.get("done")) {
        let reached = found.get("reached").map(py::str).unwrap_or_else(|| "nothing".into());
        found.insert(
            "error".into(),
            json!(format!(
                "no end within {} s; it got as far as: {reached}",
                py::format_g(timeout)
            )),
        );
    }
    found
}

/// `r[step][key]`: a field of a step's findings.
pub fn field<'a>(r: &'a Results, step: &str, key: &str) -> Option<&'a Value> {
    r.get(step).and_then(Value::as_object).and_then(|o| o.get(key))
}

/// A field that is the JSON `true`.
pub fn yes(r: &Results, step: &str, key: &str) -> bool {
    matches!(field(r, step, key), Some(Value::Bool(true)))
}

/// A field as text ("" for none).
pub fn text(r: &Results, step: &str, key: &str) -> String {
    field(r, step, key).map(py::str).unwrap_or_default()
}

/// A field that is a list of texts (one text is a list of it: PowerShell's JSON made a list of one a text).
pub fn texts(r: &Results, step: &str, key: &str) -> Vec<String> {
    sb::folders(field(r, step, key)).iter().map(py::str).collect()
}

/// The verdict line's words and the exit status of a run's problems.
pub fn verdict(issues: &[String]) -> (String, u8) {
    if issues.is_empty() {
        ("PASSED".into(), 0)
    } else {
        (format!("FAILED ({} problem(s))", issues.len()), 1)
    }
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// The file `out\<name>` inside the Sandbox.
pub fn out_path(name: &str) -> String {
    logon::inside_path(&["out", name])
}

/// The step reached, saved and traced.
pub fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), &format!("step: {step}"));
}

/// The findings so far, to out\results.json.
pub fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &out_path("results.json"), r, 6);
}

/// The end of a logon command: the error (if any) and `done` saved, then the PC shut down.
pub fn finish(system: &dyn System, r: &mut Ps, outcome: Step<()>) {
    if let Err(error) = outcome {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), "done");
    system.stop_computer();
}

/// The folder that holds `file`: `folder` itself or one of its folders (a zip's top folder).
pub fn holding(system: &dyn System, folder: &str, file: &str) -> Option<String> {
    if system.exists(&logon::join(folder, file)) {
        return Some(folder.to_string());
    }
    system
        .list(folder)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.folder)
        .map(|item| logon::join(folder, &item.name))
        .find(|inner| system.exists(&logon::join(inner, file)))
}

/// The package brought in as `in\<name>.zip` or `in\<name>` put into `dest`: the folder in it that holds `file`.
/// Err: nothing brought in, the unpacking failed, or no such folder.
pub fn unpack(system: &dyn System, name: &str, dest: &str, file: &str) -> Step<String> {
    let zip = logon::inside_path(&["in", &format!("{name}.zip")]);
    let folder = logon::inside_path(&["in", name]);
    if system.exists(&zip) {
        system.make_dirs(dest).map_err(|e| logon::system_message(&e))?;
        system.expand_archive(&zip, dest)?;
    } else if system.exists(&folder) {
        system
            .copy_tree(&folder, &logon::join(dest, name))
            .map_err(|e| logon::system_message(&e))?;
    } else {
        return Err(format!("nothing was brought in as {name}"));
    }
    holding(system, dest, file).ok_or_else(|| format!("{name} holds no {file}"))
}

/// The versions `Application\current` of a portable copy names: the one that starts, then the one before.
pub fn current(system: &dyn System, root: &str) -> Vec<String> {
    logon::read_text(system, &logon::join(root, r"Application\current"))
        .map(|text| {
            logon::lines_of(&text)
                .into_iter()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The update folder of a portable copy: `Application\Update`, beside the version folders.
pub fn update_folder(root: &str) -> String {
    logon::join(root, r"Application\Update")
}

/// The events of an `update.log` (`<UTC time> <event> <name>=<value>...`), in order.
pub fn log_events(text: &str) -> Vec<String> {
    logon::lines_of(text)
        .iter()
        .filter_map(|line| line.split_whitespace().nth(1).map(String::from))
        .collect()
}

/// The events of the copy's `update.log`.
pub fn read_log(system: &dyn System, root: &str) -> Vec<String> {
    logon::read_text(system, &logon::join(&update_folder(root), "update.log"))
        .map(|text| log_events(&text))
        .unwrap_or_default()
}

/// One file of the update folder, trimmed ("" when it is not there).
pub fn update_file(system: &dyn System, root: &str, name: &str) -> String {
    logon::read_text(system, &logon::join(&update_folder(root), name))
        .map(|text| text.trim().to_string())
        .unwrap_or_default()
}

/// The crash reports (`*.dmp`) in `folder`.
pub fn crash_reports(system: &dyn System, folder: &str) -> usize {
    system
        .list(folder)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| !item.folder && item.name.to_lowercase().ends_with(".dmp"))
        .count()
}

/// The version folders the copy's running browsers were started from (`<root>\Application\<version>\thoron.exe`).
pub fn running_versions(system: &dyn System, root: &str) -> Vec<String> {
    let prefix = format!("{}\\", logon::join(root, "Application").to_lowercase());
    let mut found: Vec<String> = system
        .processes()
        .into_iter()
        .filter_map(|(_, path)| {
            let lower = path.to_lowercase();
            let rest = lower.strip_prefix(&prefix)?;
            let (version, program) = rest.split_once('\\')?;
            (program == "thoron.exe").then(|| version.to_string())
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

/// The browser's flags for a start that asks nothing: no first-run page, no default-browser question, a blank page.
pub fn quiet_flags() -> Vec<String> {
    ["--no-first-run", "--no-default-browser-check", "about:blank"]
        .map(String::from)
        .to_vec()
}

/// `program` started with `args`. Err: it did not start.
pub fn start(system: &dyn System, program: &str, args: &[String]) -> Step<usize> {
    logon::trace(system, &logon::inside_path(&["out"]), &format!("start {program}"));
    system
        .start(program, args, &Start::default())
        .map_err(|e| logon::start_failed(&e))
}

/// Up to `seconds` for a main window of the browser; whether there is one.
pub fn wait_window(system: &dyn System, seconds: i64) -> bool {
    let end = system.now_ms() + seconds * 1000;
    while system.main_windows("thoron").is_empty() && system.now_ms() < end {
        system.sleep(1000);
    }
    !system.main_windows("thoron").is_empty()
}

/// Up to `seconds` for every browser process to end; whether they did.
pub fn wait_gone(system: &dyn System, seconds: i64) -> bool {
    let end = system.now_ms() + seconds * 1000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    !system.running("thoron")
}

/// The browser closed as a person closes it (its windows asked to close), up to 30 s for it to end, then whatever
/// still runs ended; whether it ended by itself.
pub fn close_browser(system: &dyn System) -> bool {
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    let ended = wait_gone(system, 30);
    system.kill_named("thoron");
    system.sleep(2000);
    ended
}

/// thoron-profile-check (copied into `in\tools`) run with `args`, its output and errors in `out\<name>.txt` and
/// `out\<name>-err.txt`: its exit code, or "timeout" after five minutes (then it is ended). Err: it did not start.
pub fn profile_check(system: &dyn System, args: &[String], name: &str) -> Step<Ps> {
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
    if !system.wait(p, Some(300_000)) {
        system.kill(p);
        return Ok(Ps::from("timeout"));
    }
    Ok(system.exit_code(p).map_or(Ps::Null, Ps::Int))
}

/// A profile's snapshot (`thoron-profile-check snapshot`) to `out\profile-<name>.json`: its exit code.
pub fn profile_snapshot(system: &dyn System, data: &str, name: &str) -> Step<Ps> {
    let args = [
        "snapshot".to_string(),
        format!("\"{data}\""),
        "--out".to_string(),
        format!("\"{}\"", out_path(&format!("profile-{name}.json"))),
    ];
    profile_check(system, &args, &format!("profile-{name}"))
}

/// The two snapshots compared (`thoron-profile-check compare`): its exit code and what it printed.
pub fn profile_compare(system: &dyn System, before: &str, after: &str) -> Step<(Ps, String)> {
    let args = [
        "compare".to_string(),
        format!("\"{}\"", out_path(&format!("profile-{before}.json"))),
        format!("\"{}\"", out_path(&format!("profile-{after}.json"))),
    ];
    let code = profile_check(system, &args, "profile-compare")?;
    let said = logon::read_text_default(system, &out_path("profile-compare.txt")).unwrap_or_default();
    Ok((code, said))
}

/// A list of texts as findings.
pub fn ps_list(items: &[String]) -> Ps {
    Ps::List(items.iter().cloned().map(Ps::Str).collect())
}
