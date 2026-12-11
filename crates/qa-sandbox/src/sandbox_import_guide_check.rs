// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-import-guide-check`: the import guide, sections 1 and 2, followed on a clean Windows with
//! thoron-detect.exe and thoron-import-profile.exe as built (ROADMAP D.2). Its description is [`DOC`], its help.
//!
//! The Python check also held `copy_python`, a copy of Python for the other Sandbox checks; they copy Thoron's
//! Rust programs in now, so it is not here. What the import checks share instead is: the steps and their
//! problems ([`Steps`], [`check`], [`report`]), the wait for a run that does not add an error of its own
//! ([`wait_quietly`]), and the programs of `--tools` refused before anything is deleted or started ([`need`]).
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `import-guide-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools` beside the guide's two programs.

use std::fmt::Display;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb as sandbox_wsb, Results};

use crate::logon::{self, Start, System};
use crate::shared::{self, Inside, SystemExit, INSIDE_PROGRAM};

/// The guide's two programs, copied into the Sandbox from `--tools`.
pub const PROGRAMS: [&str; 2] = ["thoron-detect.exe", "thoron-import-profile.exe"];
/// The program that takes the steps in the Sandbox, copied in from `--tools` too, with its cargo package.
pub const INSIDE_PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];

/// What each step found wrong, by step, in the order the steps were first checked (Python's dict).
pub type Steps = Vec<(String, Vec<String>)>;

/// `check(step, ok, text)`: the step is listed (in the order steps are first checked), with `text` when not ok.
pub fn check(out: &mut Steps, step: &str, ok: bool, text: impl FnOnce() -> String) {
    let at = match out.iter().position(|(name, _)| name == step) {
        Some(at) => at,
        None => {
            out.push((step.to_string(), Vec::new()));
            out.len() - 1
        }
    };
    if !ok {
        out[at].1.push(text());
    }
}

/// Each step's verdict and problems, then the count under `title`; the exit status (1 when anything failed).
pub fn report(steps: &Steps, title: &str, out: &mut dyn Write) -> u8 {
    for (step, issues) in steps {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
    }
    let count: usize = steps.iter().map(|(_, issues)| issues.len()).sum();
    let verdict = if count == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({count} problem(s))")
    };
    let _ = writeln!(out, "{title}: {verdict}");
    u8::from(count != 0)
}

/// `text[:n]`, by characters.
pub fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// `text[-n:]`, by characters.
pub fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(n)).collect()
}

/// `repr()` of a text.
pub fn repr(text: &str) -> String {
    thoron_common::python::repr(text)
}

/// An error Python would have ended with (its traceback's last line).
pub fn os_error(e: impl Display) -> SystemExit {
    SystemExit(format!("OSError: {e}"))
}

/// Each program (its name and its cargo package) is in `tools`; a missing one is refused with the words of
/// `shared::copy_tools`, before anything is deleted or started.
pub fn need(tools: &Path, programs: &[(&str, &str)]) -> Result<(), SystemExit> {
    for (name, package) in programs {
        if !shared::program(tools, name).is_file() {
            return Err(SystemExit(format!(
                "--tools {} has no {name}.exe (cargo build --release -p {package} builds it)",
                tools.display()
            )));
        }
    }
    Ok(())
}

/// The findings of `results` read every 5 s until the script says it is done or `timeout` seconds have passed,
/// then the Sandbox closed; a run without an end is left as it is (the check says how far it got).
pub fn wait_quietly(results: &Path, timeout: f64) -> Results {
    let end = py::monotonic() + timeout;
    let mut found = read_results(results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(results);
    }
    close_sandbox(60.0);
    found
}

/// `_json()`: a text read as JSON (the default when it is not JSON), anything else as it is (None as the default).
pub fn json_of(found: Option<&Value>, default: Value) -> Value {
    match found {
        Some(Value::Str(text)) => py::loads_text(text).unwrap_or(default),
        Some(Value::Null) | None => default,
        Some(other) => other.clone(),
    }
}

/// `x >= n` as Python compares it: a number (a bool counts as 0 or 1), Python's TypeError for anything else.
pub fn at_least(value: &Value, n: i64) -> thoron_qa::error::Result<bool> {
    match value {
        Value::Bool(b) => Ok(i64::from(*b) >= n),
        x @ (Value::Int(_) | Value::Float(_)) => Ok(x.as_f64().is_some_and(|x| x >= n as f64)),
        other => Err(thoron_qa::Error::Type(format!(
            "'>=' not supported between instances of '{}' and 'int'",
            other.type_name()
        ))),
    }
}

/// `(r.get(key) or {})` of a result that is an object.
fn entry<'a>(r: &'a Results, key: &str) -> Option<&'a Map> {
    r.get(key).filter(|v| py::truthy(v)).and_then(Value::as_object)
}

/// `_text()`: what a program printed, as the script saved it.
pub fn text_of(r: &Results, key: &str) -> String {
    entry(r, key)
        .and_then(|e| e.get("text"))
        .map(py::str)
        .unwrap_or_default()
}

/// `_exit()`: a program's exit code, as the script saved it.
pub fn exit_of(r: &Results, key: &str) -> Option<Value> {
    entry(r, key).and_then(|e| e.get("exit")).cloned()
}

/// `exit not in (0, None)`: the program ended with a refusal.
fn refused(exit: &Option<Value>) -> bool {
    match exit {
        None | Some(Value::Null) => false,
        Some(code) => !py::eq(code, &json!(0)),
    }
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Steps {
    let mut out = Steps::new();
    let truthy = |key: &str| py::truthy_of(r.get(key));
    if truthy("error") {
        let error = py::str_of(r.get("error"));
        check(&mut out, "script", false, || format!("it stopped: {error}"));
    }
    let profile = r.get("thorium_profile").map(py::truthy).unwrap_or(true);
    check(
        &mut out,
        "setup",
        truthy("installed") && truthy("thorium_window") && profile,
        || "Thoron was not installed, or the Thorium profile could not be made".into(),
    );
    let running = text_of(r, "detect_running");
    check(
        &mut out,
        "detect, running",
        running.contains("Thorium") && running.contains("(running: close it before an import)"),
        || format!("Thorium is not listed as running: {}", repr(&head(&running, 200))),
    );
    let exit = exit_of(r, "import_running");
    check(
        &mut out,
        "import, running",
        refused(&exit) && text_of(r, "import_running").contains("the source browser is running"),
        || {
            format!(
                "the import did not refuse a running Thorium: {}",
                py::str_of(exit.as_ref())
            )
        },
    );
    let exit = exit_of(r, "import_too_soon");
    let soon = text_of(r, "import_too_soon");
    check(
        &mut out,
        "import, too soon",
        refused(&exit) && soon.contains("half a minute"),
        || {
            format!(
                "right after the close it did not ask to wait: {} {}",
                py::str_of(exit.as_ref()),
                repr(&tail(&soon, 160))
            )
        },
    );
    let detect = text_of(r, "detect");
    check(
        &mut out,
        "detect",
        detect.contains("Thorium") && detect.contains("Default") && !detect.contains("(running"),
        || {
            format!(
                "Thorium's Default profile is not listed as closed: {}",
                repr(&head(&detect, 200))
            )
        },
    );
    let exit = exit_of(r, "import");
    let import = text_of(r, "import");
    check(&mut out, "import", py::eq_of(exit.as_ref(), &json!(0)), || {
        format!(
            "the import ended with {}: {}",
            py::str_of(exit.as_ref()),
            repr(&tail(&import, 200))
        )
    });
    check(&mut out, "import", truthy("report"), || {
        "no Thoron import report.json beside the destination".into()
    });
    // the counts come from the system's own SQLite: on the clean Windows every database must be read
    check(
        &mut out,
        "import",
        !import.contains("not counted") && !import.contains("database:"),
        || {
            format!(
                "the report could not read every database: {}",
                repr(&tail(&import, 200))
            )
        },
    );
    check(&mut out, "import", truthy("marker_copied"), || {
        "the file put into Thorium's profile is not in Thoron's".into()
    });
    check(
        &mut out,
        "first start",
        truthy("thoron_window") && truthy("marker_kept"),
        || "Thoron did not start on the imported profile and keep it".into(),
    );
    let exit = exit_of(r, "import_again");
    check(
        &mut out,
        "import, again",
        refused(&exit)
            && text_of(r, "import_again").contains("already holds a profile")
            && truthy("marker_after_again"),
        || {
            format!(
                "a second import did not refuse and leave the profile: {}",
                py::str_of(exit.as_ref())
            )
        },
    );
    out
}

/// `prepare()`: the Sandbox's input: the installer, the two programs, and the program that takes the steps.
pub fn prepare(installer: &Path, tools: &Path, work: &Path) -> Result<(), SystemExit> {
    let missing: Vec<&str> = PROGRAMS
        .iter()
        .copied()
        .filter(|name| !tools.join(name).is_file())
        .collect();
    if !missing.is_empty() {
        return Err(SystemExit(format!(
            "--tools {} lacks {} (cargo build --release builds them)",
            tools.display(),
            missing.join(", ")
        )));
    }
    shared::check_tools(tools, &INSIDE_PROGRAMS)?;
    if work.exists() {
        files::rmtree(work);
    }
    for name in ["in/install", "in/programs", "out"] {
        std::fs::create_dir_all(work.join(name)).map_err(os_error)?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )
    .map_err(os_error)?;
    for name in PROGRAMS {
        files::copy2(&tools.join(name), &work.join("in/programs").join(name)).map_err(os_error)?;
    }
    shared::copy_tools(tools, &INSIDE_PROGRAMS, &work.join("in").join("tools"))
}

/// The Sandbox run: prepared, started, its findings read until it is done or `timeout` seconds have passed.
pub fn run(installer: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
    prepare(installer, tools, work)?;
    let config = work.join("thoron-import-guide.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(wait_quietly(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-import-guide-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--tools", Kind::Text).required().help(
            "the folder that holds thoron-detect.exe, thoron-import-profile.exe and thoron-qa-sandbox-inside.exe \
                 (target/release)",
        ),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let description = DOC;
    let a = match shared::parse("sandbox-import-guide-check", description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let found = match run(
        &path("--installer"),
        &path("--tools"),
        &path("--work"),
        a.float("--timeout").unwrap_or(1500.0),
    ) {
        Ok(found) => found,
        Err(stop) => return stop.exit(err),
    };
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "IMPORT GUIDE CHECK: NOT FINISHED (reached {}; {})",
            py::str_of(found.get("reached")),
            found.get("error").map(py::str).unwrap_or_default()
        );
        return 1;
    }
    report(&problems(&found), "IMPORT GUIDE CHECK", out)
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"The import guide, sections 1 and 2, followed on a clean Windows (ROADMAP D.2). Windows only.

docs/user/IMPORT.md tells a person to put the two programs in a folder, open a terminal there, close the
browsers, list them with thoron-detect.exe and bring Thorium's whole profile over with thoron-import-profile.exe.
Windows Sandbox (a clean Windows, gone when it closes; networking off) gets Thoron's installer and the two
programs as built (`--tools`, the folder that holds them; they need nothing else, and a clean Windows has no
Python), with thoron-qa-sandbox-inside.exe from the same folder, which takes the steps at logon. There is no
Thorium in it, so a Thorium profile is made the way Thorium would make it: Thoron's own
program started on `%LOCALAPPDATA%\Thorium\User Data` (the tools know a running browser by its `lockfile`,
which any Chromium makes), with a file put into the profile to follow it. Then, with the guide's commands:

    detect, running    Thorium is listed with its profile and marked "(running: close it before an import)"
    import, running    the import refuses while Thorium runs
    import, too soon   right after Thorium closed it asks to wait half a minute
    detect             Thorium is listed with its Default profile, not running
    import             into the installed Thoron before its first start: it ends with 0, the report is
                       beside the destination, and the file put into Thorium's profile is in Thoron's
    first start        Thoron starts on the imported profile, and the file is still there
    import, again      into a Thoron that has a profile: it refuses and changes nothing

    thoron-qa-sandbox sandbox-import-guide-check --installer <thoron_AVX2_mini_installer.exe> --tools <folder
        with thoron-detect.exe, thoron-import-profile.exe and thoron-qa-sandbox-inside.exe, such as
        target\release> --work <scratch>
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "import-guide-logon";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// How long the installer and each of the guide's commands may take, in milliseconds.
pub const TOOL_LIMIT: u64 = 300_000;

/// `import-guide-logon`, what the Sandbox runs at logon (run.ps1 was): Thoron installed, the guide's two programs
/// put in a folder of Documents and started there, a Thorium profile made with Thoron's own program, and each of
/// the guide's commands run as a person runs them, with what it printed and its exit code; each step written to
/// out\results.json as it is reached (its time to out\trace.txt); then the PC is shut down. A step that threw in
/// the script ends the steps with its message as `error`. Under any other account than the Sandbox's it stops at
/// once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let local = system.env("LOCALAPPDATA");
    let places = Places {
        app: logon::join(&local, r"Thoron\Application"),
        thorium: format!(r"{local}\Thorium\User Data"),
        thoron: format!(r"{local}\Thoron\User Data"),
        report: format!(r"{local}\Thoron\Thoron import report.json"),
    };
    let mut r = Ps::Ordered(Vec::new());
    let mut location = system.location();
    if let Err(error) = steps(system, &mut r, &mut location, &places) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    logon::trace(system, &logon::inside_path(&["out"]), "done");
    system.stop_computer();
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// Where the script's steps look: Thoron's programs, the two profiles, and the import's report.
struct Places {
    app: String,
    thorium: String,
    thoron: String,
    report: String,
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
}

/// The script's `Mark`: the step reached, saved and traced.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), &format!("step: {step}"));
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps, location: &mut String, places: &Places) -> Result<(), String> {
    let here = |location: &str| Start {
        cwd: Some(location.to_string()),
        ..Start::default()
    };
    mark(system, r, "install Thoron (not its first start)");
    let copy = logon::join(&system.env("TEMP"), "installer.exe");
    let installer =
        logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe").ok_or(logon::NULL_PATH)?;
    if let Err(e) = system.copy(&installer, &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let args = ["--silent", "--do-not-launch-chrome"].map(String::from);
    let p = system
        .start(&copy, &args, &here(location))
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(TOOL_LIMIT));
    let browser = logon::join(&places.app, "thoron.exe");
    r.set("installed", Ps::Bool(system.exists(&browser)));

    mark(system, r, "section 1: the programs in a folder, a terminal in it");
    let documents = system.special_folder("MyDocuments");
    if documents.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let programs = logon::join(&documents, "Thoron tools");
    let source = logon::inside_path(&["in", "programs"]);
    if let Err(e) = system.copy_tree(&source, &programs) {
        match e.kind() {
            io::ErrorKind::NotFound => eprintln!("Copy-Item : Cannot find path '{source}' because it does not exist."),
            _ => eprintln!("Copy-Item : {}", logon::system_message(&e)),
        }
    }
    // Set-Location to a folder that is not there is an error it writes; the location stays (measured)
    if system.exists(&programs) {
        *location = programs;
    } else {
        eprintln!("Set-Location : Cannot find path '{programs}' because it does not exist.");
    }

    mark(system, r, "a Thorium profile");
    let thorium = &places.thorium;
    let args = [
        format!("--user-data-dir=\"{thorium}\""),
        "--no-first-run".into(),
        "about:blank".into(),
    ];
    system
        .start(&browser, &args, &here(location))
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    r.set("thorium_window", Ps::Bool(!system.main_windows("thoron").is_empty()));
    r.set(
        "thorium_profile",
        Ps::Bool(system.exists(&logon::join(thorium, "Local State"))),
    );

    let import = [
        "--from".to_string(),
        format!("\"{thorium}\""),
        "--to".to_string(),
        format!("\"{}\"", places.thoron),
    ];
    mark(system, r, "detect while Thorium runs");
    let t = tool(system, location, "thoron-detect.exe", &[])?;
    r.set("detect_running", t);
    mark(system, r, "import while Thorium runs");
    let t = tool(system, location, "thoron-import-profile.exe", &import)?;
    r.set("import_running", t);
    close(system);
    let marker = logon::join(thorium, r"Default\thorium-marker.txt");
    // Set-Content with no -Encoding writes the ANSI code page: the same bytes as ASCII for this text
    if let Err(e) = logon::set_content_ascii(system, &marker, "came along") {
        eprintln!("Set-Content : {}", logon::system_message(&e));
    }
    mark(system, r, "import right after Thorium closed");
    let t = tool(system, location, "thoron-import-profile.exe", &import)?;
    r.set("import_too_soon", t);
    system.sleep(40_000);

    mark(system, r, "detect");
    let t = tool(system, location, "thoron-detect.exe", &[])?;
    r.set("detect", t);
    mark(system, r, "import");
    let t = tool(system, location, "thoron-import-profile.exe", &import)?;
    r.set("import", t);
    r.set("report", Ps::Bool(system.exists(&places.report)));
    let copied = logon::join(&places.thoron, r"Default\thorium-marker.txt");
    r.set("marker_copied", Ps::Bool(system.exists(&copied)));

    mark(system, r, "first start on the imported profile");
    let args = ["--no-first-run", "about:blank"].map(String::from);
    system
        .start(&browser, &args, &here(location))
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    r.set("thoron_window", Ps::Bool(!system.main_windows("thoron").is_empty()));
    close(system);
    system.sleep(40_000);
    r.set("marker_kept", Ps::Bool(system.exists(&copied)));

    mark(system, r, "import again");
    let t = tool(system, location, "thoron-import-profile.exe", &import)?;
    r.set("import_again", t);
    r.set("marker_after_again", Ps::Bool(system.exists(&copied)));
    Ok(())
}

/// The script's `Tool`: one of the guide's commands started in the folder that holds the programs (PowerShell's
/// location), its output and errors to files in %TEMP%; what it printed (both files, read as Get-Content reads
/// them) and its exit code, or "timeout" when it had not ended after five minutes (then ended). The Hashtable the
/// script made of them is written in its own key order, measured: text, then exit. Err: Start-Process threw.
pub fn tool(system: &dyn System, location: &str, program: &str, args: &[String]) -> Result<Ps, String> {
    let temp = system.env("TEMP");
    let out = logon::join(&temp, "tool-out.txt");
    let err = logon::join(&temp, "tool-err.txt");
    let how = Start {
        no_new_window: true,
        stdout: Some(out.clone()),
        stderr: Some(err.clone()),
        cwd: Some(location.to_string()),
        hidden: false,
    };
    let p = system
        .start(&logon::join(location, program), args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    if !system.wait(p, Some(TOOL_LIMIT)) {
        system.kill(p);
        return Ok(Ps::ordered([("text", Ps::from("")), ("exit", Ps::from("timeout"))]));
    }
    let exit = system.exit_code(p).map_or(Ps::Null, Ps::Int);
    let text: String = [out, err]
        .iter()
        .map(|file| logon::read_text_default(system, file).unwrap_or_default())
        .collect();
    Ok(Ps::ordered([("text", Ps::Str(text)), ("exit", exit)]))
}

/// The script's `Close`: each browser window closed as a person closes it, up to 30 s for the browser to end,
/// then whatever still runs ended.
fn close(system: &dyn System) {
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    let end = system.now_ms() + 30_000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    system.kill_named("thoron");
}
