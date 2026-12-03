// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_guides_check.py: the Windows user guides followed step by step on a clean Windows, in Windows
//! Sandbox (ROADMAP D.2). Its whole description is [`DOC`], the help of `thoron-qa-sandbox sandbox-guides-check`.
//!
//! The portable package is made with thoron-release's library (`portable::build`), where the Python check ran
//! tools/release/portable.py.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::sha256;
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb, Results};

use crate::sandbox_portable_traces::make_package;
use crate::shared;

/// The docstring: the help of the command.
pub const DOC: &str = r#"The Windows user guides followed step by step on a clean Windows (ROADMAP D.2). Windows only.

Windows Sandbox (a clean Windows, gone when it closes; networking off) gets the installer, the portable
package and a SHA256SUMS for both. A script in it does what docs/user/INSTALL.md and UPDATES.md tell a
person to do, the clicks included, and writes down what each step showed. Windows names a dialog's buttons
in its own language, so they are pressed by their IDs (the installer's task dialogs) or with Enter (the
default button of the uninstall question), never by their words; UI Automation reads what the dialogs say.

    install, step 3   the installer started from a folder it may not write to stops with a message that
                      names the code 109
    install, steps 3 to 7  copied to Downloads and started: it asks (an Install button), installs, says so
                      (an OK button); then Thoron is in %LOCALAPPDATA%\Thoron\Application, in the list of
                      installed apps with its version, and its daily update task is there
    first start       Thoron starts with a window and makes its profile
    updates, section 4  the guide's Set-Content command writes `update-mode`; the daily look then does
                      nothing (ThoronSetup --scheduled ends with 9)
    remove, installed  the profile copied first (step 2), then what Settings' Uninstall runs (the entry's
                      UninstallString): Thoron's own question, its box that deletes browsing data unticked
                      (step 4), Uninstall pressed; the program, its entry and its task gone, the profile kept
    portable, steps 2 to 4  the zip's SHA-256 matches its line in SHA256SUMS; Extract All (the shell's own
                      unzip) into Documents; Thoron.exe starts with a window and makes User Data in the folder
    remove, portable  the folder deleted: nothing of it is left

Not followed here: downloading from GitHub and the minisign check (no network, no published key yet),
and "Windows protected your PC" (the files carry no mark of a download in the Sandbox).

    py -3 -I tools/qa/sandbox_guides_check.py --installer <thoron_AVX2_mini_installer.exe>
        --chrome-bin <Chrome-bin> --launcher <thoron_launcher.exe> --updater <thoron_update.exe> --work <scratch>
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r##"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$AE = [System.Windows.Automation.AutomationElement]
$TS = [System.Windows.Automation.TreeScope]
$CT = [System.Windows.Automation.ControlType]
Trace "ui automation: $([bool]$AE) $([bool]$CT)"
# The installer's question and result are Windows task dialogs (mini_installer.cc): its buttons are
# pressed by their IDs with TDM_CLICK_BUTTON, so no button's text (which follows Windows' language) is needed.
Add-Type @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Dialogs {
  public delegate bool EnumProc(IntPtr window, IntPtr data);
  [DllImport("user32.dll")] static extern bool EnumWindows(EnumProc proc, IntPtr data);
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
  [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr w, IntPtr l);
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
function WaitDialog($proc, $seconds) {
  $until = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $until -and -not $proc.HasExited) {
    $d = [Dialogs]::Find([uint32]$proc.Id)
    if ($d -ne [IntPtr]::Zero) { return $d }
    Start-Sleep -Milliseconds 500
  }
  return [IntPtr]::Zero
}
function Inside($hwnd) {
  # everything UI Automation sees in a window: its kind and its name
  try {
    $w = $AE::FromHandle($hwnd)
    @($w.FindAll($TS::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | ForEach-Object {
      "$($_.Current.ControlType.ProgrammaticName -replace 'ControlType\.', ''): $($_.Current.Name)" }) -join ' | '
  } catch { "ui automation error: $_" }
}
function Kind($type) { New-Object System.Windows.Automation.PropertyCondition($AE::ControlTypeProperty, $type) }
function Waited($proc, $seconds) {
  if ($proc.WaitForExit($seconds * 1000)) { return $proc.ExitCode }
  Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue; return 'timeout'
}
function Windows { Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } }
function StartAndClose($exe) {
  Start-Process $exe -ArgumentList '--no-first-run', 'about:blank' | Out-Null
  Start-Sleep -Seconds 25
  $shown = [bool](Windows)
  Windows | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(30)
  while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
  return $shown
}
function Entry {
  Get-ChildItem 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall' -ErrorAction SilentlyContinue |
    ForEach-Object { Get-ItemProperty $_.PsPath } | Where-Object { $_.DisplayName -like '*Thoron*' } | Select-Object -First 1
}
$task = 'ThoronUpdateTaskUser' + [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
function TaskThere { & schtasks.exe /Query /TN $task *> $null; return ($LASTEXITCODE -eq 0) }
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$data = Join-Path $env:LOCALAPPDATA 'Thoron\User Data'
$docs = [Environment]::GetFolderPath('MyDocuments')
try {
  $installer = Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1

  Mark 'install, step 3: from a read-only folder'
  $p = Start-Process $installer.FullName -PassThru
  $d = WaitDialog $p 90
  $r.readonly_question = Inside $d
  if ($d -ne [IntPtr]::Zero) {
    [Dialogs]::Click($d, 6)                          # IDYES: Install
    Start-Sleep -Seconds 15
    $d = WaitDialog $p 120
    $r.readonly_result = Inside $d
    if ($d -ne [IntPtr]::Zero) { [Dialogs]::Click($d, 1); [Dialogs]::Click($d, 8) }   # IDOK, IDCLOSE
  }
  $r.readonly_exit = Waited $p 60

} catch { $r.error_readonly = "$_" }
try {
  Mark 'install, steps 3 to 7'
  $downloads = Join-Path $env:USERPROFILE 'Downloads'
  New-Item -ItemType Directory -Force $downloads | Out-Null
  $copy = Join-Path $downloads $installer.Name
  Copy-Item $installer.FullName $copy
  $p = Start-Process $copy -PassThru
  $d = WaitDialog $p 90
  $r.install_question = Inside $d
  $r.install_question_found = ($d -ne [IntPtr]::Zero)
  if ($d -ne [IntPtr]::Zero) {
    [Dialogs]::Click($d, 6)                          # IDYES: Install
    # the result page comes when setup has started and ended
    $until = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $until -and -not (Get-Process setup -ErrorAction SilentlyContinue)) { Start-Sleep -Milliseconds 500 }
    $until = (Get-Date).AddSeconds(300)
    while ((Get-Date) -lt $until -and (Get-Process setup -ErrorAction SilentlyContinue)) { Start-Sleep -Seconds 2 }
    Start-Sleep -Seconds 5
    $d = WaitDialog $p 60
    $r.install_done = Inside $d
    $r.install_done_found = ($d -ne [IntPtr]::Zero)
    # OK on the result page; a press while it still installs is ignored by the installer
    $until = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $until -and -not $p.HasExited) {
      $d = [Dialogs]::Find([uint32]$p.Id)
      if ($d -ne [IntPtr]::Zero) { [Dialogs]::Click($d, 1) }     # IDOK
      Start-Sleep -Seconds 2
    }
  }
  $r.install_exit = Waited $p 120
  $r.install_folder = Test-Path (Join-Path $app 'thoron.exe')
  $e = Entry
  $r.install_entry = if ($e) { "$($e.DisplayName) $($e.DisplayVersion)" } else { $null }
  $r.install_task = TaskThere

} catch { $r.error_install = "$_" }
try {
  Mark 'first start'
  $r.first_window = StartAndClose (Join-Path $app 'thoron.exe')
  $r.first_profile = Test-Path (Join-Path $data 'Local State')

} catch { $r.error_first_start = "$_" }
try {
  Mark 'updates, section 4: update-mode'
  # the guide's command, as it is written there
  Set-Content -Path "$env:LOCALAPPDATA\Thoron\Application\update-mode" -Value off
  $r.mode_file = "$(Get-Content (Join-Path $app 'update-mode') -ErrorAction SilentlyContinue)".Trim()
  $setup = Get-ChildItem $app -Recurse -Filter 'ThoronSetup.exe' | Select-Object -First 1
  if ($setup) {
    $p = Start-Process $setup.FullName -ArgumentList '--scheduled', '--variant=win-x64-avx2' -PassThru
    $r.mode_scheduled_exit = Waited $p 120
  }

} catch { $r.error_mode = "$_" }
try {
  Mark 'remove, installed'
  $e = Entry
  # step 2: the profile copied somewhere first
  Copy-Item $data (Join-Path $docs 'User Data backup') -Recurse
  $r.remove_backup = Test-Path (Join-Path $docs 'User Data backup\Local State')
  # step 3: what Windows Settings runs for Uninstall
  $s = "$($e.UninstallString)"
  $r.remove_command_found = [bool]$s
  if ($s -match '^"([^"]+)"\s*(.*)$') { $exe = $Matches[1]; $rest = $Matches[2] } else { $exe = $s; $rest = '' }
  $p = Start-Process $exe -ArgumentList $rest -PassThru
  # Thoron's own question (its browser shows it): the window of a thoron process with a check box
  $question = $null
  $until = (Get-Date).AddSeconds(120)
  while ((Get-Date) -lt $until -and -not $question) {
    foreach ($w in @($AE::RootElement.FindAll($TS::Children, [System.Windows.Automation.Condition]::TrueCondition))) {
      try {
        if ((Get-Process -Id $w.Current.ProcessId -ErrorAction SilentlyContinue).Name -eq 'thoron' -and
            $w.FindFirst($TS::Descendants, (Kind $CT::CheckBox))) { $question = $w }
      } catch {}
    }
    if (-not $question) { Start-Sleep -Seconds 1 }
  }
  $r.remove_question = [bool]$question
  if ($question) {
    # step 4: the box that also deletes browsing data, left as it is (its state is read, not its words)
    $boxes = @($question.FindAll($TS::Descendants, (Kind $CT::CheckBox)))
    $r.remove_boxes = @($boxes | ForEach-Object {
      "box = $($_.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Current.ToggleState)" })
    $r.remove_buttons = @($question.FindAll($TS::Descendants, (Kind $CT::Button))).Count
    # Uninstall is the question's default button: Enter presses it
    Add-Type -AssemblyName System.Windows.Forms
    try { $question.SetFocus() } catch {}
    Start-Sleep -Milliseconds 500
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  }
  $r.remove_exit = Waited $p 300
  $end = (Get-Date).AddSeconds(60)
  while ((Test-Path (Join-Path $app 'thoron.exe')) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 2 }
  $r.remove_program_gone = -not (Test-Path (Join-Path $app 'thoron.exe'))
  $r.remove_entry_gone = -not (Entry)
  $r.remove_task_gone = -not (TaskThere)
  $r.remove_profile_kept = Test-Path (Join-Path $data 'Local State')

} catch { $r.error_remove = "$_" }
try {
  Mark 'portable, steps 2 to 4'
  $zip = Get-ChildItem 'C:\ThoronTest\in\portable' -Filter '*.zip' | Select-Object -First 1
  $line = Get-Content 'C:\ThoronTest\in\SHA256SUMS' | Where-Object { $_ -match [regex]::Escape($zip.Name) } | Select-Object -First 1
  $hash = (Get-FileHash $zip.FullName -Algorithm SHA256).Hash.ToLower()
  $r.portable_hash_matches = [bool]($line -and $line.StartsWith($hash))
  $shell = New-Object -ComObject Shell.Application
  $shell.NameSpace($docs).CopyHere($shell.NameSpace($zip.FullName).Items(), 16 + 4)
  $folder = Join-Path $docs 'ThoronPortable'
  $end = (Get-Date).AddSeconds(120)
  while (-not (Test-Path (Join-Path $folder 'Thoron.exe')) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 2 }
  Start-Sleep -Seconds 5
  $r.portable_extracted = Test-Path (Join-Path $folder 'Thoron.exe')
  $r.portable_window = StartAndClose (Join-Path $folder 'Thoron.exe')
  $r.portable_profile = Test-Path (Join-Path $folder 'User Data\Local State')

  Mark 'remove, portable'
  Remove-Item $folder -Recurse -Force -ErrorAction SilentlyContinue
  $r.portable_gone = -not (Test-Path $folder)
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"##;

/// What each step found wrong, by step, in the order the steps were checked.
pub type Problems = Vec<(String, Vec<String>)>;

/// What each guide step showed that the guide does not say, by step.
pub fn problems(r: &Results) -> Problems {
    let mut out: Problems = Vec::new();
    let mut check = |step: &str, ok: bool, text: String| {
        let at = match out.iter().position(|(s, _)| s == step) {
            Some(at) => at,
            None => {
                out.push((step.to_string(), Vec::new()));
                out.len() - 1
            }
        };
        if !ok {
            out[at].1.push(text);
        }
    };
    let mut errors: Vec<&String> = r.keys().filter(|k| k.starts_with("error")).collect();
    errors.sort();
    for key in errors {
        check("script", false, format!("{key}: {}", py::str_of(r.get(key))));
    }
    check(
        "install, step 3: read-only folder",
        py::str_of(r.get("readonly_result")).contains("109"),
        format!(
            "the message does not name the code 109: {}",
            py::repr_of(r.get("readonly_result"))
        ),
    );
    check(
        "install, step 3: read-only folder",
        !(py::eq_of(r.get("readonly_exit"), &json!(0)) || py::eq_of(r.get("readonly_exit"), &json!("timeout"))),
        format!(
            "from a read-only folder the installer ended with {}",
            py::str_of(r.get("readonly_exit"))
        ),
    );
    check(
        "install, step 4",
        py::truthy_of(r.get("install_question_found")),
        "no question before installing".into(),
    );
    check(
        "install, step 4",
        py::truthy_of(r.get("install_done_found")),
        "no message at the end".into(),
    );
    check(
        "install, step 4",
        py::eq_of(r.get("install_exit"), &json!(0)),
        format!("the installer ended with {}", py::str_of(r.get("install_exit"))),
    );
    check(
        "install, step 5",
        py::truthy_of(r.get("install_folder")),
        "no thoron.exe in %LOCALAPPDATA%\\Thoron\\Application".into(),
    );
    let entry = r
        .get("install_entry")
        .filter(|e| py::truthy(e))
        .map(py::str)
        .unwrap_or_default();
    check(
        "install, step 6",
        entry.starts_with("Thoron "),
        format!(
            "the list of installed apps shows {}",
            py::repr_of(r.get("install_entry"))
        ),
    );
    check(
        "install, step 7",
        py::truthy_of(r.get("install_task")),
        "no daily update task".into(),
    );
    check(
        "first start",
        py::truthy_of(r.get("first_window")) && py::truthy_of(r.get("first_profile")),
        "Thoron did not start with a window and make its profile".into(),
    );
    check(
        "updates, section 4",
        py::eq_of(r.get("mode_file"), &json!("off")),
        format!("update-mode holds {}", py::repr_of(r.get("mode_file"))),
    );
    check(
        "updates, section 4",
        py::str_of(r.get("mode_scheduled_exit")) == "9",
        format!(
            "the daily look ended with {} (9: not automatic)",
            py::str_of(r.get("mode_scheduled_exit"))
        ),
    );
    check(
        "remove, installed, step 2",
        py::truthy_of(r.get("remove_backup")),
        "the profile was not copied".into(),
    );
    check(
        "remove, installed, step 3",
        py::truthy_of(r.get("remove_question")),
        "no Uninstall question".into(),
    );
    // `boxes = r.get("remove_boxes") or []`, a text made a list; a dict is gone through by its keys and printed
    // as it is
    let shown = match r.get("remove_boxes").filter(|b| py::truthy(b)) {
        Some(Value::String(b)) => Value::Array(vec![Value::String(b.clone())]),
        Some(other) => other.clone(),
        None => Value::Array(Vec::new()),
    };
    let boxes: Vec<Value> = match &shown {
        Value::Array(items) => items.clone(),
        Value::Object(map) => map.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    };
    check(
        "remove, installed, step 4",
        !boxes.is_empty() && boxes.iter().all(|b| b.as_str().is_some_and(|b| b.ends_with("= Off"))),
        format!(
            "the box that deletes browsing data is not unticked: {}",
            py::repr(&shown)
        ),
    );
    for (key, text) in [
        ("remove_program_gone", "the program is still there"),
        ("remove_entry_gone", "the entry is still in the list of installed apps"),
        ("remove_task_gone", "the daily task is still there"),
        ("remove_profile_kept", "the profile was not kept"),
    ] {
        check("remove, installed", py::truthy_of(r.get(key)), text.into());
    }
    check(
        "portable, step 2",
        py::truthy_of(r.get("portable_hash_matches")),
        "the SHA-256 is not the one in SHA256SUMS".into(),
    );
    check(
        "portable, step 3",
        py::truthy_of(r.get("portable_extracted")),
        "Extract All gave no ThoronPortable\\Thoron.exe".into(),
    );
    check(
        "portable, step 4",
        py::truthy_of(r.get("portable_window")) && py::truthy_of(r.get("portable_profile")),
        "Thoron.exe did not start with a window and make User Data in the folder".into(),
    );
    check(
        "remove, portable",
        py::truthy_of(r.get("portable_gone")),
        "the folder could not be deleted".into(),
    );
    out
}

/// The Sandbox run: the installer, the portable package and their SHA256SUMS put in, the Sandbox started, its
/// findings read until it is done or `timeout` seconds have passed, then the Sandbox closed.
pub fn run(
    installer: &Path,
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    timeout: f64,
) -> Result<Results> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/install", "in/portable", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    let installed = work.join("in/install").join(installer.file_name().unwrap_or_default());
    files::copy2(installer, &installed)?;
    let made = match make_package(chrome_bin, launcher, updater, &work.join("dist"), true) {
        Ok(made) => made,
        Err(why) => {
            let mut found = Map::new();
            found.insert("error".into(), json!(why));
            return Ok(found);
        }
    };
    let package = made.zip.unwrap_or_default();
    let portable = work.join("in/portable").join(package.file_name().unwrap_or_default());
    files::copy2(&package, &portable)?;
    let mut sums = String::new();
    for file in [&installed, &portable] {
        let digest = sha256::digest(&fs::read(file)?);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        sums.push_str(&format!("{}  {name}\n", sha256::hex(&digest)));
    }
    fs::write(work.join("in/SHA256SUMS"), sums)?;
    shared::write_script(&work.join("in/run.ps1"), RUN)?;
    let config = work.join("thoron-guides.wsb");
    fs::write(&config, wsb(work))?;
    shared::start(&config)?;
    let results = work.join("out/results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    Ok(found)
}

/// What the run found (`json.dumps(found, indent=1)`), then each step's verdict and problems and the total; the
/// exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    let _ = writeln!(out, "{}", py::dumps_indent(&Value::Object(found.clone()), 1));
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(
            out,
            "GUIDES CHECK: NOT FINISHED (reached {}; {error})",
            py::str_of(found.get("reached"))
        );
        return 1;
    }
    let by_step = problems(found);
    for (step, issues) in &by_step {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
    }
    let count: usize = by_step.iter().map(|(_, v)| v.len()).sum();
    let verdict = if count == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({count} problem(s))")
    };
    let _ = writeln!(out, "GUIDES CHECK: {verdict}");
    if count == 0 {
        0
    } else {
        1
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-guides-check";
    let help = shared::doc(DOC, "sandbox_guides_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--installer"),
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work"),
        a.float("--timeout").unwrap_or(1500.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
