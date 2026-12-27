// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Windows SSE4 build on an emulated processor without AVX (ROADMAP P2.7). Windows only.
//!
//! In Windows Sandbox with no network, the browser of each build (the installer's `Chrome-bin`, read-only) runs
//! headless with its child processes, first as it is and then under Intel SDE emulating an Intel Westmere (2010:
//! SSE4.2, no AVX). SDE follows every child process; it logs each instruction the emulated processor lacks into
//! one file per process and lets the process go on (`-chip_check_die 0`), so no process can die of one unseen.
//!
//! ```text
//! sse4, native    the SSE4 browser draws a local page (a screenshot) on the real processor
//! sse4, Westmere  every process the SSE4 browser starts under the emulation logs no invalid instruction
//! avx2, control   the AVX2 browser under the same emulation logs invalid instructions: the emulation refuses AVX
//! ```
//!
//! The SSE4 browser does not get to draw the page under SDE: in every child process, and under the emulation of
//! a Haswell (with AVX2) as well, SDE reports an access fault at one address outside the browser's modules
//! (checked 2026-11-23), so it is the emulator's, not the build's. On Linux, QEMU's Westmere draws the page
//! (`thoron-qa-linux linux-sse4-smoke-check`).
//!
//! Intel SDE (free for any use under the Intel Simplified Software License) comes from Intel's download page;
//! check its SHA-256 there and unpack it as data. It only ever runs inside the Sandbox.
//!
//! ```text
//! thoron-sandbox-sse4-sde-check --sde <sde-external-...-win folder>
//!     --sse4 <SSE4 build's Chrome-bin> --avx2 <AVX2 build's Chrome-bin> [--timeout 3600]
//! ```
//!
//! Exit status 0 only when every step passes. This is `thoron-sandbox-sse4-sde-check`, the Rust program that replaced
//! the Python check.

use crate::py::{self, Crash};
use crate::values::num;
use crate::{crashed, stop};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use thoron_common::powershell::{self, Ps};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Value};
use thoron_common::windows_sandbox::lists_a_sandbox;

pub const PROG: &str = "thoron-sandbox-sse4-sde-check";
pub const DOC: &str = r"The Windows SSE4 build on an emulated processor without AVX (ROADMAP P2.7). Windows only.

In Windows Sandbox with no network, the browser of each build (the installer's `Chrome-bin`, read-only) runs
headless with its child processes, first as it is and then under Intel SDE emulating an Intel Westmere (2010:
SSE4.2, no AVX). SDE follows every child process; it logs each instruction the emulated processor lacks into one
file per process and lets the process go on (`-chip_check_die 0`), so no process can die of one unseen.

    sse4, native    the SSE4 browser draws a local page (a screenshot) on the real processor
    sse4, Westmere  every process the SSE4 browser starts under the emulation logs no invalid instruction
    avx2, control   the AVX2 browser under the same emulation logs invalid instructions: the emulation refuses AVX

The SSE4 browser does not get to draw the page under SDE: in every child process, and under the emulation of a
Haswell (with AVX2) as well, SDE reports an access fault at one address outside the browser's modules (checked
2026-11-23), so it is the emulator's, not the build's. On Linux, QEMU's Westmere draws the page
(`thoron-qa-linux linux-sse4-smoke-check`).

Intel SDE (free for any use under the Intel Simplified Software License) comes from Intel's download page; check
its SHA-256 there and unpack it as data. It only ever runs inside the Sandbox.

    thoron-sandbox-sse4-sde-check --sde <sde-external-...-win folder>
        --sse4 <SSE4 build's Chrome-bin> --avx2 <AVX2 build's Chrome-bin> [--timeout 3600]
Exit status 0 only when every step passes.
";

pub const SANDBOX: &str = r"C:\Windows\System32\WindowsSandbox.exe";
pub const INVALID: &str = "not valid for specified chip";
pub const PAGE: &str = "<!doctype html><title>t</title><body><script>let s = 0; for (let i = 0; i < 200000; i++) s = \
                        (s + i * 7) % 1000003; document.body.textContent = 'sse4 smoke ' + s;</script></body>";

/// The program that runs in the Sandbox at logon where PowerShell ran run.ps1; cargo builds it beside this one.
pub const INSIDE_PROG: &str = "thoron-sandbox-sse4-sde-inside";
/// Where it is in the Sandbox: the folder of the page, shared read-only.
pub const INSIDE_EXE: &str = r"C:\Check\in\thoron-sandbox-sse4-sde-inside.exe";
pub const INSIDE_DOC: &str = "What Windows Sandbox runs at logon for thoron-sandbox-sse4-sde-check (its run.ps1 was): \
                              each browser headless, as it is and under Intel SDE, the screenshots' sizes in \
                              C:\\Check\\out\\results.json, then the PC shut down. Only inside Windows Sandbox.";
/// The three runs in order: the build, and how it runs.
pub const STEPS: [(&str, &str); 3] = [("sse4", "native"), ("sse4", "sde"), ("avx2", "sde")];
const RESULTS: &str = r"C:\Check\out\results.json";

/// `xml.sax.saxutils.escape`.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('>', "&gt;").replace('<', "&lt;")
}

/// The Sandbox's configuration: no network, no GPU, `read_only` folders mapped read-only under C:\Check, `out`
/// writable as C:\Check\out, and [`INSIDE_EXE`] started at logon.
pub fn wsb(read_only: &[(&str, &Path)], out: &Path) -> String {
    let mut folders: String = read_only
        .iter()
        .map(|(name, host)| {
            format!(
                "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>C:\\Check\\{name}</SandboxFolder>\
                 <ReadOnly>true</ReadOnly></MappedFolder>",
                escape(&host.to_string_lossy())
            )
        })
        .collect();
    folders.push_str(&format!(
        "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>C:\\Check\\out</SandboxFolder>\
         <ReadOnly>false</ReadOnly></MappedFolder>",
        escape(&out.to_string_lossy())
    ));
    format!(
        "<Configuration><Networking>Disable</Networking><VGpu>Disable</VGpu><MemoryInMB>5120</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>{INSIDE_EXE}</Command></LogonCommand>\
         </Configuration>"
    )
}

/// `found.get(key, 0)` as a number to compare.
fn number(found: &Value, key: &str, op: &str) -> Result<f64, Crash> {
    match found.get(key) {
        None => Ok(0.0),
        Some(value) => num(value).map(|n| n.f64()).ok_or_else(|| {
            Crash(format!(
                "TypeError: '{op}' not supported between instances of '{}' and 'int'",
                value.type_name()
            ))
        }),
    }
}

/// The chip-check reports of `build` in `out`, in pathlib's order.
fn reports(out: &Path, build: &str) -> Vec<PathBuf> {
    let start = format!("{build}-chip-check");
    let mut found = py::glob(out, |name| {
        name.len() >= start.len() + 4 && name.starts_with(&start) && name.ends_with(".txt")
    });
    found.sort_by_cached_key(|p| py::sort_key(p));
    found
}

fn invalid_in(files: &[PathBuf]) -> Result<usize, Crash> {
    let mut count = 0;
    for file in files {
        let text = py::read_text_as(file, false, true).map_err(|e| e.crash())?;
        count += text.matches(INVALID).count();
    }
    Ok(count)
}

/// Each step's problems, from the results and the chip-check reports in `out`.
pub fn problems(found: &Value, out: &Path) -> Result<Vec<(&'static str, Vec<String>)>, Crash> {
    if !found.is_map() {
        return Err(Crash(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            found.type_name()
        )));
    }
    let sse4 = reports(out, "sse4");
    let avx2 = reports(out, "avx2");
    let sse4_invalid = invalid_in(&sse4)?;
    let avx2_invalid = invalid_in(&avx2)?;
    let (mut native, mut westmere, mut control) = (Vec::new(), Vec::new(), Vec::new());
    if !found.get("done").is_some_and(Value::truthy) {
        native.push("the Sandbox's script did not finish".to_string());
    }
    if number(found, "sse4-native-png", "<=")? <= 1000.0 {
        native.push("the SSE4 browser drew no page on the real processor".to_string());
    }
    if sse4.len() < 3 {
        westmere.push(format!(
            "only {} process report(s): the emulation did not follow the browser",
            sse4.len()
        ));
    }
    if sse4_invalid > 0 {
        westmere.push(format!("{sse4_invalid} instruction(s) a Westmere lacks"));
    }
    if avx2_invalid == 0 {
        control.push("the emulation let the AVX2 build run: it refuses nothing".to_string());
    }
    Ok(vec![
        ("sse4, native", native),
        ("sse4, Westmere", westmere),
        ("avx2, control", control),
    ])
}

fn sandbox_open() -> Result<bool, Crash> {
    let args: [&OsStr; 3] = ["/FO".as_ref(), "CSV".as_ref(), "/NH".as_ref()];
    Ok(lists_a_sandbox(&crate::process::output("tasklist".as_ref(), &args)?))
}

fn io_crash(err: std::io::Error, path: &Path) -> Crash {
    py::ReadError::Os(py::os_error(&err, path)).crash()
}

type Outcome = (Value, Vec<(&'static str, Vec<String>)>, usize);

/// Runs the three steps in Windows Sandbox: what the script recorded, each step's problems and the number of SSE4
/// process reports.
pub fn run(sde: &Path, sse4: &Path, avx2: &Path, timeout: f64) -> Result<Outcome, Crash> {
    for (folder, name) in [(sde, "sde.exe"), (sse4, "thoron.exe"), (avx2, "thoron.exe")] {
        if !folder.join(name).is_file() {
            return Err(Crash(format!("{} has no {name}", folder.display())));
        }
    }
    let inside = inside_program()?;
    if sandbox_open()? {
        return Err(Crash(
            "a Windows Sandbox is open; close it first (only one can run)".into(),
        ));
    }
    let work = py::mkdtemp("sse4-sde-", None).map_err(|e| io_crash(e, &std::env::temp_dir()))?;
    let found = in_sandbox(&work, sde, sse4, avx2, timeout, &inside);
    py::rmtree_quiet(&work);
    found
}

/// [`INSIDE_PROG`] beside this program, where cargo builds both; refused before anything starts when it is not
/// there.
pub fn inside_program() -> Result<PathBuf, Crash> {
    let folder = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let program = folder.join(format!("{INSIDE_PROG}.exe"));
    if program.is_file() {
        Ok(program)
    } else {
        Err(Crash(format!(
            "{} has no {INSIDE_PROG}.exe (cargo build --release -p thoron-qa-checks builds it)",
            folder.display()
        )))
    }
}

fn in_sandbox(
    work: &Path,
    sde: &Path,
    sse4: &Path,
    avx2: &Path,
    timeout: f64,
    inside: &Path,
) -> Result<Outcome, Crash> {
    let (input, out) = (work.join("in"), work.join("out"));
    fs::create_dir(&input).map_err(|e| io_crash(e, &input))?;
    fs::create_dir(&out).map_err(|e| io_crash(e, &out))?;
    let page = input.join("page.html");
    py::write_text(&page, PAGE).map_err(|e| io_crash(e, &page))?;
    let program = input.join(format!("{INSIDE_PROG}.exe"));
    fs::copy(inside, &program).map_err(|e| io_crash(e, &program))?;
    let config = work.join("check.wsb");
    let folders: [(&str, &Path); 4] = [("in", &input), ("sde", sde), ("sse4", sse4), ("avx2", avx2)];
    py::write_text(&config, &wsb(&folders, &out)).map_err(|e| io_crash(e, &config))?;
    Command::new(SANDBOX)
        .arg(&config)
        .spawn()
        .map_err(|e| crate::process::not_started(SANDBOX.as_ref(), &e))?;
    let started = Instant::now();
    let in_time = |since: Instant, seconds: f64| since.elapsed().as_secs_f64() < seconds;
    let mut found = Value::Map(Default::default());
    while in_time(started, timeout) && !found.get("done").is_some_and(Value::truthy) {
        std::thread::sleep(Duration::from_secs(10));
        found = py::read_text_as(&out.join("results.json"), true, false)
            .ok()
            .and_then(|text| pyjson::loads(&text).ok())
            .unwrap_or_else(|| Value::Map(Default::default()));
    }
    let grace = Instant::now();
    while in_time(grace, 90.0) && sandbox_open()? {
        std::thread::sleep(Duration::from_secs(3));
    }
    for name in ["WindowsSandboxClient.exe", "WindowsSandbox.exe"] {
        let args: [&OsStr; 3] = ["/IM".as_ref(), name.as_ref(), "/F".as_ref()];
        crate::process::run_quiet("taskkill".as_ref(), &args)?;
    }
    let count = reports(&out, "sse4").len();
    let steps = problems(&found, &out)?;
    Ok((found, steps, count))
}

/// The program: its command line, the Sandbox run, the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--sde").required(),
            Opt::value("--sse4").required(),
            Opt::value("--avx2").required(),
            Opt::value("--timeout").float(),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let folder = |name: &str| thoron_common::paths::resolve(&py::path(a.get(name).unwrap_or_default()));
    let timeout = a.float("timeout").unwrap_or(3600.0);
    let (found, steps, count) = match run(&folder("sde"), &folder("sse4"), &folder("avx2"), timeout) {
        Ok(outcome) => outcome,
        Err(crash) => return crashed(crash, err),
    };
    let mut failed = 0;
    for (step, issues) in &steps {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
        failed += issues.len();
    }
    let drawn = match number(&found, "sse4-sde-png", ">") {
        Ok(png) => png > 1000.0,
        Err(crash) => return crashed(crash, err),
    };
    let drawn = if drawn { "True" } else { "False" };
    let _ = writeln!(
        out,
        "({count} SSE4 process report(s); the page under SDE: drawn {drawn})"
    );
    let verdict = if failed == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({failed} problem(s))")
    };
    let _ = writeln!(out, "WINDOWS SSE4 SDE CHECK: {verdict}");
    u8::from(failed > 0)
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// What [`INSIDE_PROG`] does to the Sandbox; the tests give their own.
pub trait Sandbox {
    /// `$env:USERNAME`.
    fn user(&self) -> String;
    /// `Start-Process program -ArgumentList args -PassThru -NoNewWindow -RedirectStandardOutput stdout
    /// -RedirectStandardError stderr`: the process started (its handle here), or why it could not start.
    fn start(&self, program: &str, args: &[String], stdout: &str, stderr: &str) -> std::io::Result<usize>;
    /// `$p.WaitForExit(ms)`: whether it ended in time.
    fn wait(&self, process: usize, ms: u64) -> bool;
    /// `Stop-Process -Id $p.Id -Force`.
    fn kill(&self, process: usize);
    /// `Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force`.
    fn kill_browsers(&self);
    /// `Start-Sleep -Seconds seconds`.
    fn sleep(&self, seconds: u64);
    /// `if (Test-Path $path) { (Get-Item $path).Length } else { 0 }`.
    fn size(&self, path: &str) -> Ps;
    /// `Set-Content -Encoding utf8 path text`; a failure is not fatal (`$ErrorActionPreference = 'Continue'`).
    fn save(&self, path: &str, text: &str);
    /// `Stop-Computer -Force`.
    fn stop_computer(&self);
}

/// The steps run.ps1 took, one after the other, with the findings saved after each; the exit status. Anywhere but
/// in Windows Sandbox (whose account is WDAGUtilityAccount) it stops at once, since it ends every browser and
/// shuts the PC down (run.ps1 had no such guard: only the Sandbox ever ran it).
pub fn inside(sandbox: &dyn Sandbox, out: &mut dyn Write) -> u8 {
    if sandbox.user().to_lowercase() != "wdagutilityaccount" {
        let _ = writeln!(out, "only inside Windows Sandbox");
        return 2;
    }
    let mut r = Ps::ordered([("done", false.into())]);
    let save = |r: &Ps| sandbox.save(RESULTS, &powershell::convert_to_json(r, 3));
    // the script's $p and $ended: a step whose program did not start left both as the step before had them
    let mut last: Option<usize> = None;
    let mut ended: Option<bool> = None;
    for (b, mode) in STEPS {
        let shot = format!(r"C:\Check\out\{b}-{mode}.png");
        let mut flags: Vec<String> = ["--no-sandbox", "--headless=new", "--disable-gpu", "--no-first-run"]
            .map(String::from)
            .to_vec();
        flags.extend([
            format!(r"--user-data-dir=C:\prof-{b}-{mode}"),
            format!("--screenshot={shot}"),
            "--window-size=480,200".to_string(),
            "file:///C:/Check/in/page.html".to_string(),
        ]);
        let (program, args) = if mode == "sde" {
            let mut args: Vec<String> = [
                "-wsm",
                "-chip_check_die",
                "0",
                "-chip_check_emit_file",
                "1",
                "-chip_check_file",
            ]
            .map(String::from)
            .to_vec();
            args.extend([
                format!(r"C:\Check\out\{b}-chip-check.txt"),
                "--".to_string(),
                format!(r"C:\Check\{b}\thoron.exe"),
            ]);
            args.extend(flags);
            (r"C:\Check\sde\sde.exe".to_string(), args)
        } else {
            (format!(r"C:\Check\{b}\thoron.exe"), flags)
        };
        let started = sandbox.start(
            &program,
            &args,
            &format!(r"C:\Check\out\{b}-{mode}-out.txt"),
            &format!(r"C:\Check\out\{b}-{mode}-err.txt"),
        );
        if let Ok(process) = started {
            last = Some(process);
        }
        let limit = if b == "avx2" { 300_000 } else { 1_200_000 };
        // $p.WaitForExit: the step before's process (ended by then) says true; on $null it threw and $ended stayed
        if let Some(process) = last {
            ended = Some(sandbox.wait(process, limit));
        }
        // -not $ended: true while it is $null (the first step's program did not start), so every browser is ended
        if !ended.unwrap_or(false) {
            if let Some(process) = last {
                sandbox.kill(process);
            }
            sandbox.kill_browsers();
        }
        sandbox.sleep(3);
        r.set(format!("{b}-{mode}-png"), sandbox.size(&shot));
        save(&r);
    }
    r.set("done", true.into());
    save(&r);
    sandbox.stop_computer();
    0
}

/// The Sandbox itself.
#[derive(Default)]
pub struct RealSandbox {
    processes: std::cell::RefCell<Vec<std::process::Child>>,
}

impl Sandbox for RealSandbox {
    fn user(&self) -> String {
        std::env::var("USERNAME").unwrap_or_default()
    }

    fn start(&self, program: &str, args: &[String], stdout: &str, stderr: &str) -> std::io::Result<usize> {
        let mut command = Command::new(program);
        // Start-Process joins its arguments with spaces and quotes none of them
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.raw_arg(args.join(" "));
        }
        #[cfg(not(windows))]
        command.args(args);
        let child = command
            .stdout(fs::File::create(stdout)?)
            .stderr(fs::File::create(stderr)?)
            .spawn()?;
        let mut processes = self.processes.borrow_mut();
        processes.push(child);
        Ok(processes.len() - 1)
    }

    fn wait(&self, process: usize, ms: u64) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            let ended = self.processes.borrow_mut()[process].try_wait();
            match ended {
                Ok(Some(_)) => return true,
                Err(_) => return false,
                Ok(None) if Instant::now() >= end => return false,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            }
        }
    }

    fn kill(&self, process: usize) {
        let _ = self.processes.borrow_mut()[process].kill();
    }

    fn kill_browsers(&self) {
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", "thoron.exe"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    fn sleep(&self, seconds: u64) {
        std::thread::sleep(Duration::from_secs(seconds));
    }

    fn size(&self, path: &str) -> Ps {
        match fs::metadata(path) {
            Ok(meta) if meta.is_file() => Ps::Int(meta.len() as i64),
            // a folder has no Length: PowerShell wrote null
            Ok(_) => Ps::Null,
            Err(_) => Ps::Int(0),
        }
    }

    fn save(&self, path: &str, text: &str) {
        let _ = powershell::set_content_utf8(Path::new(path), text);
    }

    fn stop_computer(&self) {
        let _ = Command::new("shutdown.exe").args(["/s", "/f", "/t", "0"]).status();
    }
}

/// The program inside the Sandbox: its command line (no options), the steps, the exit status.
pub fn inside_cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(exit) = Parser::new(INSIDE_PROG, INSIDE_DOC, Vec::new()).parse(argv) {
        return stop(exit.into(), out, err);
    }
    inside(&RealSandbox::default(), out)
}
