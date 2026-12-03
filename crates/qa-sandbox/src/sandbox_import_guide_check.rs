// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_import_guide_check.py: the import guide, sections 1 and 2, followed on a clean Windows with
//! thoron-detect.exe and thoron-import-profile.exe as built (ROADMAP D.2). Its description is [`DOC`], the help
//! of `thoron-qa-sandbox sandbox-import-guide-check`.
//!
//! The Python check also held `copy_python`, a copy of Python for the other Sandbox checks; they copy Thoron's
//! Rust programs in now, so it is not here. What the import checks share instead is: the steps and their
//! problems ([`Steps`], [`check`], [`report`]), the wait for a run that does not add an error of its own
//! ([`wait_quietly`]), and the programs of `--tools` refused before anything is deleted or started ([`need`]).

use std::fmt::Display;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb, Results};

use crate::shared::{self, SystemExit};

/// The guide's two programs, copied into the Sandbox from `--tools`.
pub const PROGRAMS: [&str; 2] = ["thoron-detect.exe", "thoron-import-profile.exe"];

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
        Some(Value::String(text)) => py::loads(text).unwrap_or(default),
        Some(Value::Null) | None => default,
        Some(other) => other.clone(),
    }
}

/// `x >= n` for a number as Python compares it (a bool counts as 0 or 1; anything else is not counted).
pub fn at_least(value: Option<&Value>, n: f64) -> bool {
    match value {
        Some(Value::Bool(b)) => f64::from(u8::from(*b)) >= n,
        Some(Value::Number(x)) => x.as_f64().is_some_and(|x| x >= n),
        _ => false,
    }
}

/// `(r.get(key) or {})` of a result that is an object.
fn entry<'a>(r: &'a Results, key: &str) -> Option<&'a Map<String, Value>> {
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

/// `prepare()`: the Sandbox's input: the installer, the two programs and the script.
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
    shared::write_script(&work.join("in/run.ps1"), RUN).map_err(os_error)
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
        Opt::new("--tools", Kind::Text)
            .required()
            .help("the folder that holds thoron-detect.exe and thoron-import-profile.exe (target/release)"),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let description = shared::doc(DOC, "sandbox_import_guide_check.py", "sandbox-import-guide-check");
    let a = match shared::parse("sandbox-import-guide-check", &description, &opts, argv, out, err) {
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
Python). There is no Thorium in it, so the script makes a Thorium profile the way Thorium would: Thoron's own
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

    py -3 -I tools/qa/sandbox_import_guide_check.py --installer <thoron_AVX2_mini_installer.exe> --tools <folder
        with thoron-detect.exe and thoron-import-profile.exe, such as target\release> --work <scratch>
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
function Tool($program, $arguments) {
  # one of the guide's commands, in the folder that holds the programs: its exit code and what it printed
  $o = Join-Path $env:TEMP 'tool-out.txt'; $e = Join-Path $env:TEMP 'tool-err.txt'
  $run = @{ FilePath = (Join-Path (Get-Location) $program); RedirectStandardOutput = $o; RedirectStandardError = $e }
  if ($arguments) { $run.ArgumentList = $arguments }
  $p = Start-Process @run -NoNewWindow -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return @{ exit = 'timeout'; text = '' } }
  return @{ exit = $p.ExitCode; text = ("$(Get-Content $o -Raw -ErrorAction SilentlyContinue)" + "$(Get-Content $e -Raw -ErrorAction SilentlyContinue)") }
}
function Windows { Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } }
function Close {
  Windows | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(30)
  while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
}
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$thorium = "$env:LOCALAPPDATA\Thorium\User Data"
$thoron = "$env:LOCALAPPDATA\Thoron\User Data"
try {
  Mark 'install Thoron (not its first start)'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.installed = Test-Path (Join-Path $app 'thoron.exe')

  Mark 'section 1: the programs in a folder, a terminal in it'
  $programs = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Thoron tools'
  Copy-Item 'C:\ThoronTest\in\programs' $programs -Recurse
  Set-Location $programs

  Mark 'a Thorium profile'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thorium`"", '--no-first-run', 'about:blank' | Out-Null
  Start-Sleep -Seconds 25
  $r.thorium_window = [bool](Windows)
  $r.thorium_profile = Test-Path (Join-Path $thorium 'Local State')

  Mark 'detect while Thorium runs'
  $t = Tool 'thoron-detect.exe' @(); $r.detect_running = $t
  Mark 'import while Thorium runs'
  $t = Tool 'thoron-import-profile.exe' @('--from', "`"$thorium`"", '--to', "`"$thoron`""); $r.import_running = $t
  Close
  Set-Content -Path (Join-Path $thorium 'Default\thorium-marker.txt') -Value 'came along'
  Mark 'import right after Thorium closed'
  $t = Tool 'thoron-import-profile.exe' @('--from', "`"$thorium`"", '--to', "`"$thoron`""); $r.import_too_soon = $t
  Start-Sleep -Seconds 40

  Mark 'detect'
  $t = Tool 'thoron-detect.exe' @(); $r.detect = $t
  Mark 'import'
  $t = Tool 'thoron-import-profile.exe' @('--from', "`"$thorium`"", '--to', "`"$thoron`""); $r.import = $t
  $r.report = Test-Path "$env:LOCALAPPDATA\Thoron\Thoron import report.json"
  $r.marker_copied = Test-Path (Join-Path $thoron 'Default\thorium-marker.txt')

  Mark 'first start on the imported profile'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList '--no-first-run', 'about:blank' | Out-Null
  Start-Sleep -Seconds 25
  $r.thoron_window = [bool](Windows)
  Close
  Start-Sleep -Seconds 40
  $r.marker_kept = Test-Path (Join-Path $thoron 'Default\thorium-marker.txt')

  Mark 'import again'
  $t = Tool 'thoron-import-profile.exe' @('--from', "`"$thorium`"", '--to', "`"$thoron`""); $r.import_again = $t
  $r.marker_after_again = Test-Path (Join-Path $thoron 'Default\thorium-marker.txt')
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"#;
