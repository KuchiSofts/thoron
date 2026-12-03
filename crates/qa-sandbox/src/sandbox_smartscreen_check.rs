// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_smartscreen_check.py: the install guide's step for the "Windows protected your PC" warning,
//! on a clean Windows (ROADMAP D.2, S.8). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-smartscreen-check`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::sandbox_vivaldi_opera_check::wsb;

use crate::shared;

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
Exit status 0 when the warning came and Run anyway started the installer, or when no warning came and the
installer started at once (reported). Nothing is installed on the PC itself.
"#;

/// Where the release's installer is downloaded from (the Zone.Identifier's HostUrl).
pub const RELEASE_URL: &str =
    r#"https://github.com/KuchiSofts/thoron/releases/download/v0.1.1/thoron_AVX2_mini_installer.exe"#;

/// The script as written, before the release's address is put in.
const RUN_TEMPLATE: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Mark($step) { $r.reached = $step; Save }
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
$T = [System.Windows.Automation.TreeScope]
$C = [System.Windows.Automation.Condition]
function WindowsOf($names) {
  $ids = @(Get-Process -Name $names -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
  @($A::RootElement.FindAll($T::Children, $C::TrueCondition) | Where-Object { $ids -contains $_.Current.ProcessId })
}
function SmartScreenWindow {
  # the warning's window: SmartScreen's own, or (Windows 11) an application frame that holds SmartScreen's content
  # (on Windows 11 the warning's content belongs to CHXSmartScreen, inside a frame window Explorer owns)
  $ids = @(Get-Process -Name 'smartscreen', 'CHXSmartScreen' -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
  if (-not $ids) { return $null }
  foreach ($w in $A::RootElement.FindAll($T::Children, $C::TrueCondition)) {
    if ($ids -contains $w.Current.ProcessId) { return $w }
    foreach ($id in $ids) {
      $cond = New-Object System.Windows.Automation.PropertyCondition($A::ProcessIdProperty, [int]$id)
      if ($w.FindFirst($T::Descendants, $cond)) { return $w }
    }
  }
  return $null
}
function OfType($root, $type) {
  $cond = New-Object System.Windows.Automation.PropertyCondition($A::ControlTypeProperty, $type)
  @($root.FindAll($T::Descendants, $cond))
}
function Press($element) {
  try { $element.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); return $true } catch { return $false }
}
try {
  Mark 'network'
  for ($i = 0; $i -lt 90; $i++) { try { [void][System.Net.Dns]::GetHostAddresses('www.microsoft.com'); break } catch { Start-Sleep -Seconds 2 } }
  Mark 'download'
  $downloads = Join-Path $env:USERPROFILE 'Downloads'
  New-Item -ItemType Directory -Force $downloads | Out-Null
  $file = Join-Path $downloads 'thoron_AVX2_mini_installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $file
  # what a browser writes beside a file it downloaded from the web
  Set-Content -Path $file -Stream 'Zone.Identifier' -Value "[ZoneTransfer]`r`nZoneId=3`r`nReferrerUrl=https://github.com/KuchiSofts/thoron/releases`r`nHostUrl=__URL__"
  $r.marked = "$(Get-Content -Path $file -Stream 'Zone.Identifier' -Raw)"
  Mark 'open'
  # as a person opens it: Explorer opens the file through the shell, which applies the download's zone (the shell's
  # own ShellExecute call returns "cancelled" to its caller at once when SmartScreen steps in)
  try { Start-Process explorer.exe -ArgumentList ('"' + $file + '"') } catch { $r.open_error = "$_" }
  # SmartScreen asks Microsoft about the file first, which can take a while on a Windows that just started
  $end = (Get-Date).AddSeconds(180)
  $warning = $null
  do {
    Start-Sleep -Seconds 1
    $warning = SmartScreenWindow
    $installer = [bool](Get-Process -Name 'thoron_AVX2_mini_installer', 'setup' -ErrorAction SilentlyContinue)
  } while (-not $warning -and -not $installer -and (Get-Date) -lt $end)
  $r.warning = [bool]$warning
  # what was there, for a run that saw neither: the programs that run and the windows they show
  $r.processes = @(Get-Process | ForEach-Object { $_.Name } | Sort-Object -Unique)
  # each top-level window: its program, its class, and the processes and kinds of the controls inside it (no
  # words: a control's name is in the PC's language)
  $r.windows = @($A::RootElement.FindAll($T::Children, $C::TrueCondition) | ForEach-Object {
    $inside = @($_.FindAll($T::Descendants, $C::TrueCondition))
    $owners = @($inside | ForEach-Object { (Get-Process -Id $_.Current.ProcessId -ErrorAction SilentlyContinue).Name } | Sort-Object -Unique)
    $kinds = @($inside | ForEach-Object { $_.Current.ControlType.ProgrammaticName -replace 'ControlType\.', '' } | Group-Object | ForEach-Object { "$($_.Name)=$($_.Count)" })
    "$((Get-Process -Id $_.Current.ProcessId -ErrorAction SilentlyContinue).Name): $($_.Current.ClassName) [$($owners -join ',')] {$($kinds -join ' ')}" })
  $r.started_without_warning = (-not $warning) -and $installer
  if ($warning) {
    Mark 'run anyway'
    $before = @(OfType $warning ([System.Windows.Automation.ControlType]::Button) | ForEach-Object { $_.Current.AutomationId + '|' + $_.Current.Name })
    $r.buttons_before = $before.Count
    $link = OfType $warning ([System.Windows.Automation.ControlType]::Hyperlink) | Select-Object -First 1
    $r.more_info = if ($link) { Press $link } else { $false }
    Start-Sleep -Seconds 2
    $after = @(OfType $warning ([System.Windows.Automation.ControlType]::Button))
    $r.buttons_after = $after.Count
    # the button More info added: Run anyway
    $new = $after | Where-Object { $before -notcontains ($_.Current.AutomationId + '|' + $_.Current.Name) } | Select-Object -First 1
    $r.run_anyway = if ($new) { Press $new } else { $false }
    $end = (Get-Date).AddSeconds(60)
    do { Start-Sleep -Seconds 1; $installer = [bool](Get-Process -Name 'thoron_AVX2_mini_installer', 'setup' -ErrorAction SilentlyContinue) } while (-not $installer -and (Get-Date) -lt $end)
  }
  $r.installer_started = $installer
  Start-Sleep -Seconds 5
  $r.installer_windows = @(WindowsOf @('thoron_AVX2_mini_installer', 'setup')).Count
  Get-Process -Name 'thoron_AVX2_mini_installer', 'setup' -ErrorAction SilentlyContinue | Stop-Process -Force
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
"#;

/// The script that runs in the Sandbox at logon.
pub static RUN: LazyLock<String> = LazyLock::new(|| RUN_TEMPLATE.replace("__URL__", RELEASE_URL));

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

/// The Sandbox run: the installer put in, the Sandbox started (networking on), its findings read until it is done
/// or `timeout` seconds have passed.
pub fn run(installer: &Path, work: &Path, timeout: f64) -> Result<Results> {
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
    shared::write_script(&work.join("in/run.ps1"), &RUN)?;
    let config = work.join("thoron-smartscreen.wsb");
    fs::write(&config, wsb(work))?;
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
    ];
    let command = "sandbox-smartscreen-check";
    let help = shared::doc(DOC, "sandbox_smartscreen_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--installer"),
        &path("--work"),
        a.float("--timeout").unwrap_or(900.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
