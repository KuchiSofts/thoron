// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_first_run_check.py: Thoron's first start on a clean Windows, in Windows Sandbox. Its whole
//! description is [`DOC`], the help of `thoron-qa-sandbox sandbox-first-run-check`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb, Results};

use crate::shared;

/// The docstring: the help of the command.
pub const DOC: &str = r#"Thoron's first start on a clean Windows (ROADMAP P3.21): the offer shows once, each choice does what it
says, and declining changes nothing. Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking off) Thoron is installed for the user and
started on a new profile with its DevTools port open on 127.0.0.1 (Chromium opens that port only for a
profile folder that is not the default one, so the check uses one of its own; for the browser it is a first
start all the same). Through the port the script reads the open tabs and presses the page's buttons, so
nothing depends on the words on the screen:

    first start      after Chromium's own first-run screens (the sign-in offer, declined; a default-browser
                     step, skipped, when Windows allows it), the first tab is chrome://thoron-welcome/
    import           its Import button opens chrome://settings/importData, Settings' own import dialog
    default          its button opens Windows' own settings page for the default browser (the Settings app
                     starts); nothing is confirmed there, and the browser for web links stays as it was
    declined         the browser closed with the tab, started again: no welcome page, and the browser for
                     web links (http, https) and .html is still the one Windows had before Thoron

    py -3 -I tools/qa/sandbox_first_run_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
"#;

/// Thoron's welcome page.
pub const WELCOME: &str = r#"chrome://thoron-welcome/"#;
/// Settings' import dialog.
pub const IMPORT: &str = r#"chrome://settings/importData"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$port = 9333
function Tabs {
  try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() }
}
function Evaluate($tab, $expression) {
  # Runtime.evaluate in a tab, through its DevTools socket
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = 'Runtime.evaluate'; params = @{ expression = $expression; returnByValue = $true } } | ConvertTo-Json -Compress -Depth 5
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 65536
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(10000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Choice($what) {
  # the program Windows opens for links or a file type, as the person chose it (empty: none chosen)
  $key = if ($what -like '.*') { "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$what\UserChoice" } else { "HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\$what\UserChoice" }
  "$((Get-ItemProperty $key -ErrorAction SilentlyContinue).ProgId)"
}
function Choices { [ordered]@{ http = (Choice 'http'); https = (Choice 'https'); html = (Choice '.html') } }
function Close {
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(30)
  while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
}
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$testData = Join-Path $env:LOCALAPPDATA 'Thoron\First run test'
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.installed = Test-Path (Join-Path $app 'thoron.exe')
  $r.choices_before = Choices

  Mark 'first start'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$testData`"", "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 20
  # Chromium's own first-run screens come first (chrome://intro): the sign-in offer, where the person says
  # no (Google sign-in does not work in Thoron), and, when Windows allows it, a default-browser step,
  # skipped here so that the welcome page's own offer is tried
  $deep = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) return g; } return null; };"
  $r.intro = @()
  $end = (Get-Date).AddSeconds(90)
  do {
    $tabs = @(Tabs)
    $intro = $tabs | Where-Object { $_.url -like 'chrome://intro*' } | Select-Object -First 1
    if ($intro) {
      $r.intro += "$($intro.url)"
      [void](Evaluate $intro "(() => { $deep const b = deep(document, '#declineSignInButton') || deep(document, '#skip-button'); if (b) { b.click(); return 'pressed'; } return 'none'; })()")
      Start-Sleep -Seconds 5
    }
  } while ($intro -and (Get-Date) -lt $end)
  Start-Sleep -Seconds 5
  $tabs = @(Tabs)
  $r.first_tabs = @($tabs | ForEach-Object { $_.url })
  $welcome = $tabs | Where-Object { $_.url -like 'chrome://thoron-welcome*' } | Select-Object -First 1

  if ($welcome) {
    Mark 'default'
    $r.default_state = Evaluate $welcome "JSON.stringify({button: !document.getElementById('make-default').hidden, already: !document.getElementById('already').hidden})"
    $before = @(Get-Process SystemSettings -ErrorAction SilentlyContinue).Count
    $r.default_click = Evaluate $welcome "document.getElementById('make-default').click(); 'clicked'"
    $end = (Get-Date).AddSeconds(30)
    while (@(Get-Process SystemSettings -ErrorAction SilentlyContinue).Count -le $before -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
    $r.default_settings_opened = @(Get-Process SystemSettings -ErrorAction SilentlyContinue).Count -gt $before
    Start-Sleep -Seconds 5
    Get-Process SystemSettings -ErrorAction SilentlyContinue | Stop-Process -Force
    $r.choices_after_default = Choices

    Mark 'import'
    $r.import_click = Evaluate $welcome "document.getElementById('import').click(); 'clicked'"
    Start-Sleep -Seconds 5
    $r.import_tabs = @(Tabs | ForEach-Object { $_.url })
  }

  Mark 'declined: closed and started again'
  Close
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$testData`"", "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 20
  $r.second_tabs = @(Tabs | ForEach-Object { $_.url })
  Close
  $r.choices_after = Choices
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"#;

/// What each step found wrong, by step, in the order the steps were checked.
pub type Problems = Vec<(String, Vec<String>)>;

/// `_list()`: a list of tabs as the script saved it (PowerShell can turn a list of one into a string).
fn list(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::String(s)) => vec![Value::String(s.clone())],
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(map)) => map.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    }
}

fn starts(tab: &Value, start: &str) -> bool {
    tab.as_str().is_some_and(|t| t.starts_with(start))
}

fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    py::eq(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null))
}

/// What each step found wrong, by step.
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
    if py::truthy_of(r.get("error")) {
        check("script", false, format!("it stopped: {}", py::str_of(r.get("error"))));
    }
    check(
        "install",
        py::truthy_of(r.get("installed")),
        "Thoron was not installed".into(),
    );
    let first = list(r.get("first_tabs"));
    check(
        "first start",
        !first.is_empty() && starts(&first[0], WELCOME),
        format!(
            "the first tab is not the welcome page: {}",
            py::repr(&Value::Array(first.clone()))
        ),
    );
    let state = r.get("default_state").map(py::str).unwrap_or_default();
    check(
        "default",
        state.replace(' ', "").replace("\\\"", "\"").contains("\"button\":true"),
        format!(
            "the page does not offer to make Thoron the default: {}",
            py::repr_of(r.get("default_state"))
        ),
    );
    check(
        "default",
        py::truthy_of(r.get("default_settings_opened")),
        "Windows' settings page did not open".into(),
    );
    check(
        "default",
        same(r.get("choices_after_default"), r.get("choices_before")),
        format!(
            "the browser for links changed without the person: {} -> {}",
            py::str_of(r.get("choices_before")),
            py::str_of(r.get("choices_after_default"))
        ),
    );
    let tabs = list(r.get("import_tabs"));
    check(
        "import",
        tabs.iter().any(|t| starts(t, IMPORT)),
        format!(
            "Settings' import dialog did not open: {}",
            py::repr(&Value::Array(tabs.clone()))
        ),
    );
    let second = list(r.get("second_tabs"));
    check(
        "declined",
        !second.is_empty() && !second.iter().any(|t| starts(t, WELCOME)),
        format!(
            "the welcome page came again, or the browser did not start: {}",
            py::repr(&Value::Array(second.clone()))
        ),
    );
    check(
        "declined",
        same(r.get("choices_after"), r.get("choices_before")),
        format!(
            "the browser for links or .html changed: {} -> {}",
            py::str_of(r.get("choices_before")),
            py::str_of(r.get("choices_after"))
        ),
    );
    out
}

/// The Sandbox run: the installer put in, the Sandbox started, its findings read until it is done or `timeout`
/// seconds have passed, then the Sandbox closed.
pub fn run(installer: &Path, work: &Path, timeout: f64) -> Result<Results> {
    if work.exists() {
        files::rmtree(work);
    }
    for name in ["in/install", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )?;
    shared::write_script(&work.join("in/run.ps1"), RUN)?;
    let config = work.join("thoron-first-run.wsb");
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

/// What the run found, printed, and the exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(
            out,
            "FIRST RUN CHECK: NOT FINISHED (reached {}; {error})",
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
    let _ = writeln!(out, "FIRST RUN CHECK: {verdict}");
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
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-first-run-check";
    let help = shared::doc(DOC, "sandbox_first_run_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--installer"),
        &path("--work"),
        a.float("--timeout").unwrap_or(1200.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
