// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_thoron_setup_check.py: ThoronSetup installs real Thoron releases, one after the other, on a
//! clean Windows (ROADMAP P3.19). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-thoron-setup-check`.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Map, Value};
use thoron_qa::about_updater_states_check as st;
use thoron_qa::args::{Kind, Opt};
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{self as sb, Results};
use thoron_qa::{files, py};
use thoron_update_manifest as mf;
use thoron_update_manifest::json::Value as Manifest;

use crate::about_updater_states_check::signed;
use crate::shared;

/// The docstring: the help of the command.
pub const DOC: &str = r#"ThoronSetup installs real Thoron releases, one after the other, on a clean Windows (ROADMAP P3.19). Windows only.

thoron-qa-mail thoron-setup-check runs ThoronSetup's build for tests on this PC with a stand-in for the installer.
This check gives it the real installers of two builds, in Windows Sandbox (a clean Windows, gone when it closes,
its network off). The releases are made and signed here with the published test key, the only key the build for
tests trusts; it reads a release from a folder (`--from-folder`) and says its outcome in a file
(`--message-file`). Then the same thoron_setup_for_tests.exe:

    first     with nothing installed, release A: Setup checks A's installer against the signed manifest and runs
              it: exit 0, and A's version folder is installed
    next      release B, a newer build (--next must be newer than --first): the same Setup installs it over A:
              exit 0, B's folder is there
    changed   a newer release whose installer differs by one byte from what its signed manifest names: the
              download is deleted and never run (exit 5); the version folders stay as they were after "next"
    forged    a manifest changed after it was signed: Setup cannot verify it (exit 2, bad_signature); the version
              folders stay as they were after "next"

After every step Setup's download folder (%TEMP%\ThoronSetup in the Sandbox) must be empty.

It needs an x64 host with AVX2: the releases are the win-x64-avx2 build, and the Sandbox has the host's
processor. Elsewhere Setup finds no installer for this computer (exit 3) and the check fails.

The script that runs in the Sandbox stops at once under any other account. The check refuses to start while a
Windows Sandbox already runs (only one can, and it closes its own at the end), and deletes --work only when that
holds nothing but what it writes there itself (in, out and a .wsb file).

The shipped ThoronSetup.exe differs from this build only by the key it trusts and by the switches for tests,
which it does not have (thoron-qa-mail thoron-setup-check --shipped checks that, and thoron-release release before a release). It cannot
be pointed at another server, so its own run with Thoron's key waits for the first published release: in the
Sandbox neither a hosts file entry nor Windows' proxy setting reached its HTTP client (measured 2026-11-27).

    py -3 -I tools/qa/sandbox_thoron_setup_check.py --setup <out>\thoron_setup_for_tests.exe
        --first <installer of release A> --next <installer of release B> --work <scratch dir>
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
pub const GUARD: &str = "if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }";
/// What prepare() makes in --work, beside the Sandbox's .wsb file.
pub const OWN: [&str; 2] = ["in", "out"];

/// The script the Sandbox runs at logon (GUARD first).
pub const RUN: &str = r##"if ($env:USERNAME -ne 'WDAGUtilityAccount') { 'only inside Windows Sandbox'; exit 2 }
$ErrorActionPreference = 'Continue'
$in = 'C:\ThoronTest\in'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
# The installer Setup runs asks a person first and shows its result (Windows task dialogs, mini_installer.cc):
# its buttons are pressed by their IDs with TDM_CLICK_BUTTON, so no button's text (Windows' language) is needed.
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class Dialogs {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
  public static IntPtr Find(uint pid) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((window, data) => {
      uint owner; GetWindowThreadProcessId(window, out owner);
      var name = new StringBuilder(64); GetClassName(window, name, 64);
      if (owner == pid && IsWindowVisible(window) && name.ToString() == "#32770") { found = window; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
  // TDM_CLICK_BUTTON (WM_USER + 102)
  public static void Click(IntPtr dialog, int button) { SendMessage(dialog, 0x0400 + 102, (IntPtr)button, IntPtr.Zero); }
}
'@
function RunSetup($step) {
  $copy = Join-Path $env:TEMP 'thoron_setup_for_tests.exe'
  Copy-Item (Join-Path $in 'thoron_setup_for_tests.exe') $copy -Force
  $message = Join-Path $out "message-$step.txt"
  $p = Start-Process $copy -ArgumentList "--from-folder=$(Join-Path $in "www\$step")", "--message-file=$message" -PassThru
  $asked = @{}
  $until = (Get-Date).AddMinutes(10)
  while (-not $p.HasExited -and (Get-Date) -lt $until) {
    Start-Sleep -Seconds 1
    # Setup runs the installer from %TEMP%\ThoronSetup\<start of its SHA-256>.exe
    foreach ($installer in @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Path -like '*\ThoronSetup\*.exe' })) {
      $dialog = [Dialogs]::Find([uint32]$installer.Id)
      if ($dialog -eq [IntPtr]::Zero) { continue }
      if (-not $asked.ContainsKey($installer.Id)) {
        [Dialogs]::Click($dialog, 6)          # IDYES: Install
        $asked[$installer.Id] = Get-Date
        Trace "step $step installer asked, Install pressed"
      } elseif (((Get-Date) - $asked[$installer.Id]).TotalSeconds -gt 5) {
        [Dialogs]::Click($dialog, 1)          # IDOK: the result's OK, once the install has run
      }
    }
  }
  if (-not $p.HasExited) { $p.Kill(); $code = 'timeout' } else { $code = $p.ExitCode }
  # a Thoron the installer started is closed again, so the next step updates a copy that is not running
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { [void]$_.CloseMainWindow() } catch {} }
  Start-Sleep -Seconds 8
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
  $folders = @(Get-ChildItem $app -Directory -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } | ForEach-Object { $_.Name })
  $said = if (Test-Path $message) { (Get-Content -Raw -Encoding utf8 $message).Trim() } else { '' }
  # Setup deletes its download once it has run it, or once it found it is not the installer the release names
  $left = @(Get-ChildItem (Join-Path $env:TEMP 'ThoronSetup') -Force -ErrorAction SilentlyContinue).Count
  $r[$step] = [ordered]@{ exit = "$code"; said = $said; folders = ($folders -join ','); temp_left = "$left" }
  Save
  Trace "step $step exit $code; folders $($folders -join ','); left in ThoronSetup $left"
}
try {
  foreach ($step in @('first', 'next', 'changed', 'forged')) { RunSetup $step }
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"##;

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
    let (mut raw, sig) = signed(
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

/// The Sandbox's input in `work`. ValueError, before anything is deleted, when --next is not newer than --first
/// or `work` holds more than this check writes there.
pub fn prepare(work: &Path, setup: &Path, first: &Path, nxt: &Path, key: &[u8; 32]) -> Result<Versions> {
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
    shared::write_script(&work.join("in").join("run.ps1"), RUN)?;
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
                "{step}: Setup's download folder (%TEMP%\\ThoronSetup) is not empty after it ({} left)",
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
    out
}

/// What the tests change: Windows Sandbox's program and whether one runs, the preparation, the start of a Sandbox
/// and its close.
pub struct Hooks<'a> {
    pub sandbox: PathBuf,
    pub sandbox_running: &'a dyn Fn() -> bool,
    pub prepare: &'a dyn Fn(&Path, &Path, &Path, &Path) -> Result<Versions>,
    pub start: &'a dyn Fn(&Path) -> io::Result<()>,
    pub close: &'a dyn Fn(),
}

fn real_prepare(work: &Path, setup: &Path, first: &Path, nxt: &Path) -> Result<Versions> {
    prepare(work, setup, first, nxt, &st::test_key())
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
    let started = files::write_text(&config, &sb::wsb(work)).and_then(|()| (hooks.start)(&config));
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
    ];
    let description = shared::doc(DOC, "sandbox_thoron_setup_check.py", command);
    let a = match shared::parse(command, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let resolve = |name: &str| thoron_common::paths::resolve(Path::new(a.text(name).unwrap_or_default()));
    let work = resolve("--work");
    let timeout = a.float("--timeout", 2400.0);
    let mut versions = None;
    let mut refused = sandbox_refusal(hooks);
    if refused.is_none() {
        match (hooks.prepare)(&work, &resolve("--setup"), &resolve("--first"), &resolve("--next")) {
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
    let shown: Map<String, Value> = STEPS
        .iter()
        .map(|k| (k.to_string(), found.get(*k).cloned().unwrap_or(Value::Null)))
        .collect();
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Object(shown), 1));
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
