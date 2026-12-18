// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-mini-installer-check`: the mini installer's window tells an update from a first
//! install by Thoron's own registry keys, beside an installed copy of upstream's browser (ROADMAP P3.28). Its whole
//! description is [`DOC`], its help.
//!
//! What the Sandbox runs at logon is [`logon`], the command `mini-installer-logon` of `thoron-qa-sandbox-inside`.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value;
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};
use thoron_qa::{files, py};

use crate::logon::{self, System};
use crate::sandbox_thoron_setup_check::{IDOK, IDYES};

/// The task dialog's Close button (IDCLOSE), the only button of a failed install's page.
pub const IDCLOSE: i32 = 8;
use crate::shared::{self, Inside, INSIDE_PROGRAM};
use crate::update_checks::{self as uc, Hooks, Step};

/// The docstring: the help of the command.
pub const DOC: &str = r#"The mini installer's window tells an update from a first install, beside upstream's browser (ROADMAP P3.28). Windows only.

A run of the mini installer that shows its window (not --silent) asks Install, installs, and shows a result page
with OK. It reads `InstallLocation` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Thoron`: when that
is there the run is an update, when it is not the run is a first install, and only then does it give setup.exe
--do-not-launch-chrome and start the browser itself once OK is pressed (chrome/installer/mini_installer,
`RunInstallerDialog`). In Windows Sandbox (a clean Windows, gone when it closes, its network off), with the
window's buttons pressed by their IDs (Install, then OK once setup.exe has ended):

    first     --installer with nothing installed: exit 0, setup.exe got --do-not-launch-chrome and the browser
              starts after OK; `HKCU\Software\Thoron` and `...\Uninstall\Thoron` are there
    update    the same installer again: exit 0, an update: setup.exe got no --do-not-launch-chrome and no browser
              starts after OK; both keys are still there
    upstream  --upstream, upstream's own mini installer (with --do-not-launch-chrome): its keys,
              `HKCU\Software\<its name>` and `...\Uninstall\<its name>`, are written down (reg export)
    again     Thoron's installer once more: still an update, and upstream's two keys are byte for byte what
              they were before it

Upstream's name is the ProductName of --upstream's version resource without its " Installer", or
--upstream-name; it also names upstream's browser process, which is ended before its keys are written down.
Upstream's installer gets its window answered the same way if it shows one. Thoron's browser is closed and ended
between the runs, so that no run is an update of a browser in use. A run whose result page is still there 5 s
after OK has Close pressed as well (a failed install's page has only Close).

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside from --tools (by default the folder of
this program).

    thoron-qa-sandbox sandbox-mini-installer-check --installer <new mini_installer.exe>
        --upstream <upstream's mini installer> --work <scratch dir> [--upstream-name <name>] [--timeout <s>]
        [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "mini-installer-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// Thoron's runs of its installer, in order.
pub const THORON_RUNS: [&str; 3] = ["first", "update", "again"];
/// The product whose keys the mini installer reads.
pub const PRODUCT: &str = "Thoron";
/// How long one run of an installer may take, in milliseconds.
pub const RUN_LIMIT: i64 = 600_000;
/// The switch a first install gives setup.exe (the mini installer starts the browser itself, after OK).
pub const NO_LAUNCH: &str = "--do-not-launch-chrome";

/// The Sandbox's configuration: thoron-qa's (no network), with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
}

/// A product's two keys of the current user: its own and its Add/Remove Programs entry.
pub fn keys(product: &str) -> [String; 2] {
    [
        format!(r"HKCU\Software\{product}"),
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{product}"),
    ]
}

/// The export files of upstream's keys: `upstream-<0|1>-<when>.reg` in out.
pub fn export_name(index: usize, when: &str) -> String {
    format!("upstream-{index}-{when}.reg")
}

/// Why `name` cannot be upstream's product name; None when it can.
pub fn name_refusal(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("upstream's product name is empty: give --upstream-name".into());
    }
    if name.eq_ignore_ascii_case(PRODUCT) {
        return Some(format!("upstream's product name is {PRODUCT}'s own"));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_' || c == '.')
    {
        return Some(format!("upstream's product name {name:?} is not a plain name"));
    }
    None
}

/// `mini-installer-logon`, what the Sandbox runs at logon: the steps of [`DOC`], each written to out\results.json
/// as it is reached; a step that cannot go on ends the steps with its reason as `error`; then the PC is shut down.
/// Anywhere but in Windows Sandbox it stops at once.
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

/// Whether a key is there (`reg query` ends with 0).
fn key_there(system: &dyn System, key: &str) -> Step<bool> {
    system
        .run_quiet("reg.exe", &["query", key])
        .map(|code| code == 0)
        .map_err(|e| logon::not_run("reg.exe", &e))
}

/// A key written to a file (`reg export`): its exit code.
fn export(system: &dyn System, key: &str, file: &str) -> Step<i64> {
    system
        .run_quiet("reg.exe", &["export", key, file, "/y"])
        .map_err(|e| logon::not_run("reg.exe", &e))
}

/// The installer brought in as the only .exe of `in\<folder>`, copied to %TEMP% under `name`.
fn installer(system: &dyn System, folder: &str, name: &str) -> Step<String> {
    let found = logon::first_named(system, &logon::inside_path(&["in", folder]), ".exe")
        .ok_or_else(|| format!("no installer was brought in as {folder}"))?;
    let copy = logon::join(&system.env("TEMP"), name);
    system.copy(&found, &copy).map_err(|e| logon::system_message(&e))?;
    Ok(copy)
}

/// What a run of an installer did, as [`drive`] saw it.
pub struct Run {
    pub exit: Ps,
    pub facts: Vec<(&'static str, Ps)>,
}

/// An installer started with `args` and its window answered, if it shows one: Install pressed, then OK once
/// setup.exe has ended (or two minutes after Install when setup.exe was never seen), and Close too when the page
/// is still there 5 s after OK (a failed install's page has only Close). `browser` is the name of the browser's
/// process, looked for just before OK. Up to ten minutes; then it is ended.
pub fn drive(system: &dyn System, copy: &str, args: &[String], browser: &str) -> Step<Run> {
    let p = uc::start(system, copy, args)?;
    let pid = system.process_id(p);
    let until = system.now_ms() + RUN_LIMIT;
    let mut install_at: Option<i64> = None;
    let mut ok_at: Option<i64> = None;
    let (mut setup_seen, mut setup_gone, mut no_launch) = (false, false, false);
    let (mut browser_before_ok, mut close_pressed) = (false, false);
    while !system.wait(p, Some(0)) && system.now_ms() < until {
        system.sleep(500);
        let setups: Vec<String> = system
            .cim_processes()
            .into_iter()
            .filter(|(_, name, _)| name.eq_ignore_ascii_case("setup.exe"))
            .map(|(_, _, line)| line)
            .collect();
        if !setups.is_empty() {
            setup_seen = true;
            no_launch |= setups.iter().any(|line| line.contains(NO_LAUNCH));
        } else if setup_seen {
            setup_gone = true;
        }
        let Some(dialog) = system.find_dialog(pid) else {
            continue;
        };
        match (install_at, ok_at) {
            (None, _) => {
                system.click(dialog, IDYES);
                install_at = Some(system.now_ms());
            }
            (Some(at), None) if setup_gone || system.now_ms() - at > 120_000 => {
                system.sleep(2000);
                browser_before_ok = system.running(browser);
                system.click(dialog, IDOK);
                ok_at = Some(system.now_ms());
            }
            (_, Some(at)) if system.now_ms() - at > 5000 => {
                system.click(dialog, IDOK);
                system.click(dialog, IDCLOSE);
                close_pressed = true;
                ok_at = Some(system.now_ms());
            }
            _ => {}
        }
    }
    let exit = if system.wait(p, Some(0)) {
        system.exit_code(p).map_or(Ps::Null, |code| Ps::Str(code.to_string()))
    } else {
        system.kill(p);
        Ps::from("timeout")
    };
    Ok(Run {
        exit,
        facts: vec![
            ("asked", Ps::Bool(install_at.is_some())),
            ("ok_pressed", Ps::Bool(ok_at.is_some())),
            ("close_pressed", Ps::Bool(close_pressed)),
            ("setup_seen", Ps::Bool(setup_seen)),
            ("no_launch", Ps::Bool(no_launch)),
            ("browser_before_ok", Ps::Bool(browser_before_ok)),
        ],
    })
}

/// One run of Thoron's installer with its window ([`drive`]), the browser looked for after it ended, then closed;
/// and Thoron's two keys.
fn run_thoron(system: &dyn System, copy: &str) -> Step<Ps> {
    let run = drive(system, copy, &[], "thoron")?;
    // a first start makes its profile first: as long as the other checks give a first start
    let browser_after_ok = uc::wait_window(system, 90);
    let from_installer = system
        .command_lines("thoron.exe")
        .iter()
        .any(|(_, line)| line.contains("--from-installer"));
    uc::close_browser(system);
    let [own, uninstall] = keys(PRODUCT);
    let mut found = vec![("exit", run.exit)];
    found.extend(run.facts);
    found.extend([
        ("browser_after_ok", Ps::Bool(browser_after_ok)),
        ("from_installer", Ps::Bool(from_installer)),
        ("key", Ps::Bool(key_there(system, &own)?)),
        ("uninstall_key", Ps::Bool(key_there(system, &uninstall)?)),
    ]);
    Ok(Ps::ordered(found))
}

fn steps(system: &dyn System, r: &mut Ps) -> Step<()> {
    if system.env("TEMP").is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let upstream = logon::read_text(system, &logon::inside_path(&["in", "upstream-name.txt"]))
        .map(|text| text.trim().to_string())
        .unwrap_or_default();
    if let Some(why) = name_refusal(&upstream) {
        return Err(why);
    }
    r.set("upstream_name", Ps::Str(upstream.clone()));
    let thoron = installer(system, "thoron", "thoron-installer.exe")?;
    let theirs = installer(system, "upstream", "upstream-installer.exe")?;
    let upstream_keys = keys(&upstream);

    for step in ["first", "update"] {
        uc::mark(system, r, step);
        let found = run_thoron(system, &thoron)?;
        r.set(step, found);
    }

    uc::mark(system, r, "upstream");
    // its window, if it shows one, is answered as Thoron's is
    let process = upstream.to_lowercase();
    let run = drive(system, &theirs, &[NO_LAUNCH.to_string()], &process)?;
    // nothing of upstream's runs when its keys are written down: a running browser writes under its own key
    system.kill_named(&process);
    system.sleep(3000);
    let mut found = vec![("exit", run.exit)];
    found.extend(run.facts);
    let mut exports = Vec::new();
    for (i, key) in upstream_keys.iter().enumerate() {
        exports.push(Ps::Int(export(system, key, &uc::out_path(&export_name(i, "before")))?));
    }
    found.push(("exports", Ps::List(exports)));
    r.set("upstream", Ps::ordered(found));

    uc::mark(system, r, "again");
    let mut found = run_thoron(system, &thoron)?;
    let mut exports = Vec::new();
    for (i, key) in upstream_keys.iter().enumerate() {
        exports.push(Ps::Int(export(system, key, &uc::out_path(&export_name(i, "after")))?));
    }
    found.set("exports", Ps::List(exports));
    r.set("again", found);
    Ok(())
}

/// The exit codes of a step's `reg export`s.
fn exports(r: &Results, step: &str) -> Vec<String> {
    uc::texts(r, step, "exports")
}

/// What the run found wrong; `out` is the Sandbox's out folder, where the exports of upstream's keys are.
pub fn problems(r: &Results, out: &Path) -> Vec<String> {
    let mut issues = Vec::new();
    if py::truthy_of(r.get("error")) {
        issues.push(format!("the run stopped: {}", py::str_of(r.get("error"))));
    }
    for step in THORON_RUNS {
        let mut need = |ok: bool, text: &str| {
            if !ok {
                issues.push(format!("{step}: {text}"));
            }
        };
        need(
            uc::text(r, step, "exit") == "0",
            &format!(
                "the installer ended with {}, not 0",
                py::repr_of(uc::field(r, step, "exit"))
            ),
        );
        need(
            uc::yes(r, step, "asked"),
            "the installer's window never asked to install",
        );
        need(
            uc::yes(r, step, "ok_pressed"),
            "OK was never pressed on the result page",
        );
        need(
            !uc::yes(r, step, "close_pressed"),
            "the result page stayed after OK and was closed (a failed install's page)",
        );
        need(uc::yes(r, step, "key"), r"HKCU\Software\Thoron is not there");
        need(
            uc::yes(r, step, "uninstall_key"),
            r"HKCU\...\Uninstall\Thoron is not there",
        );
        need(
            uc::yes(r, step, "setup_seen"),
            "setup.exe was never seen, so how the installer took the run is not known",
        );
        need(
            !uc::yes(r, step, "browser_before_ok"),
            "the browser ran before OK was pressed",
        );
        if step == "first" {
            need(
                uc::yes(r, step, "no_launch"),
                "a first install that setup.exe was not told to leave to the installer's window (no --do-not-launch-chrome)",
            );
            need(
                uc::yes(r, step, "browser_after_ok"),
                "no browser started after OK on a first install",
            );
        } else {
            need(
                !uc::yes(r, step, "no_launch"),
                "taken for a first install: setup.exe got --do-not-launch-chrome",
            );
            need(
                !uc::yes(r, step, "browser_after_ok"),
                "taken for a first install: the browser started after OK",
            );
        }
    }
    let exit = uc::text(r, "upstream", "exit");
    if exit != "0" {
        issues.push(format!("upstream: its installer ended with {exit:?}, not 0"));
    }
    for (step, when) in [("upstream", "before"), ("again", "after")] {
        let codes = exports(r, step);
        if codes != ["0", "0"] {
            issues.push(format!(
                "{step}: reg export of upstream's keys ended with {}, not 0 and 0",
                codes.join(", ")
            ));
        }
        for i in 0..2 {
            let file = out.join(export_name(i, when));
            if fs::metadata(&file).map_or(true, |m| m.len() == 0) {
                issues.push(format!("{step}: upstream's key {} was not exported", i + 1));
            }
        }
    }
    for i in 0..2 {
        let before = fs::read(out.join(export_name(i, "before")));
        let after = fs::read(out.join(export_name(i, "after")));
        if let (Ok(before), Ok(after)) = (before, after) {
            if before != after {
                issues.push(format!(
                    "again: upstream's key {} changed during Thoron's run ({} then {} bytes)",
                    i + 1,
                    before.len(),
                    after.len()
                ));
            }
        }
    }
    issues
}

/// Upstream's product name: `given`, else the ProductName of the installer's version resource without its
/// " Installer" (`PRODUCT_INSTALLER_FULLNAME`).
pub fn upstream_name(given: Option<&str>, upstream: &Path) -> String {
    match given {
        Some(name) => name.trim().to_string(),
        None => product_of(&crate::sandbox_browser_update_check::version_resource_text(
            upstream,
            "ProductName",
        )),
    }
}

/// The product a mini installer's ProductName names: it is "<product> Installer".
pub fn product_of(product_name: &str) -> String {
    let product = product_name.trim();
    product.strip_suffix(" Installer").unwrap_or(product).trim().to_string()
}

/// The Sandbox's input in `work`: each installer in its folder under `in`, upstream's name in
/// in\upstream-name.txt, the program inside (from `tools`) under in\tools. ValueError, before anything is deleted,
/// when an installer is not there, the name cannot be upstream's, `tools` lacks the program, or `work` holds more
/// than this check writes there.
pub fn prepare(work: &Path, installer: &Path, upstream: &Path, name: &str, tools: &Path) -> Result<()> {
    for (option, path) in [("--installer", installer), ("--upstream", upstream)] {
        if !path.is_file() {
            return Err(Error::Value(format!("{option} {} is not a file", path.display())));
        }
    }
    if let Some(why) = name_refusal(name) {
        return Err(Error::Value(why));
    }
    uc::prepare_work(work, tools, &PROGRAMS)?;
    for (folder, path) in [("thoron", installer), ("upstream", upstream)] {
        let dest = work.join("in").join(folder);
        fs::create_dir_all(&dest)?;
        files::copy2(path, &dest)?;
    }
    fs::write(work.join("in").join("upstream-name.txt"), name)?;
    Ok(())
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(&Hooks::real(), argv, out, err)
}

/// `main()` with the hooks given.
pub fn main_with(hooks: &Hooks, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-mini-installer-check";
    let opts = [
        Opt::new("--installer", Kind::Text)
            .required()
            .help("the new build's mini installer"),
        Opt::new("--upstream", Kind::Text)
            .required()
            .help("upstream's mini installer"),
        Opt::new("--upstream-name", Kind::Text)
            .help("upstream's product name (by default the ProductName of --upstream's version resource)"),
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
    let timeout = a.float("--timeout").unwrap_or(2400.0);
    let mut refused = uc::sandbox_refusal(hooks);
    if refused.is_none() {
        let upstream = resolve("--upstream");
        let name = upstream_name(a.get("--upstream-name"), &upstream);
        match prepare(
            &work,
            &resolve("--installer"),
            &upstream,
            &name,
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
        let _ = writeln!(out, "MINI INSTALLER CHECK: refused ({why})");
        return 2;
    }
    let found = uc::run(hooks, &work, "mini-installer.wsb", &wsb(&work), timeout);
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Map(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "MINI INSTALLER CHECK: NOT FINISHED ({})",
            py::str_of(found.get("error"))
        );
        return 1;
    }
    let issues = problems(&found, &work.join("out"));
    for issue in &issues {
        let _ = writeln!(out, "FAIL  {issue}");
    }
    let (words, code) = uc::verdict(&issues);
    let _ = writeln!(
        out,
        "MINI INSTALLER CHECK (beside {}): {words}",
        py::str_of(found.get("upstream_name"))
    );
    code
}
