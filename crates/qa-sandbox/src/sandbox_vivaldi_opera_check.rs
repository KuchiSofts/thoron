// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_vivaldi_opera_check.py: Vivaldi and Opera, installed on a clean Windows, found and read by
//! Thoron's import tools (ROADMAP P3.13, P3.15). Its description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-vivaldi-opera-check`.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server and the golden
//! files; this one copies thoron-qa-sandbox-inside.exe (`serve-pages`) and thoron-qa-portable.exe
//! (`session-golden`) from `--tools` instead. The Sandbox with networking on ([`wsb`]) and the reading of the
//! session reader ([`tab_urls`]) are thoron-qa's, which other checks share.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
pub use thoron_qa::sandbox_vivaldi_opera_check::{tab_urls, wsb};

use crate::sandbox_import_guide_check::{need, os_error};
use crate::shared::{self, SystemExit};

/// The two browsers, by the names thoron-detect gives them.
pub const BROWSERS: [&str; 2] = ["Vivaldi", "Opera"];
/// The names of the two local pages each browser is opened with.
pub const MARKS: [&str; 2] = ["thoron-tab-one", "thoron-tab-two"];
/// What runs in the Sandbox besides the two programs handed in: the page server, and the golden files
/// (thoron-qa-portable, QA group 7's program).
pub const PROGRAMS: [(&str, &str); 2] = [
    ("thoron-qa-sandbox-inside", "thoron-qa-sandbox"),
    ("thoron-qa-portable", "thoron-qa-portable"),
];

/// `[x for x in ...]` of texts as Python prints a list of them.
fn list_repr(items: &[String]) -> String {
    py::repr(&Value::Array(items.iter().cloned().map(Value::String).collect()))
}

/// The browsers thoron-detect listed (`--json`), by name; none when the reading is not a JSON list.
fn detected_names(found: &Results) -> Vec<String> {
    let text = match found.get("detect") {
        Some(Value::String(text)) if !text.is_empty() => text.as_str(),
        _ => "null",
    };
    match py::loads(text) {
        Ok(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_object)
            .map(|b| b.get("browser").map(py::str).unwrap_or_default())
            .collect(),
        _ => Vec::new(),
    }
}

/// What each browser's steps found wrong, by browser (Vivaldi first).
pub fn problems(found: &Results) -> Vec<(String, Vec<String>)> {
    let names = detected_names(found);
    let mut out = Vec::new();
    for browser in BROWSERS {
        let key = browser.to_lowercase();
        let mut steps = Vec::new();
        if !py::truthy_of(found.get(&format!("{key}_installed"))) {
            steps.push(format!("{browser}: not installed in the Sandbox"));
        }
        if !names.iter().any(|name| name == browser) {
            steps.push(format!("detect: {browser} not listed ({})", list_repr(&names)));
        }
        let reading = match found.get(&format!("{key}_tabs")) {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let urls = tab_urls(&reading);
        let missing: Vec<String> = MARKS
            .iter()
            .filter(|m| !urls.iter().any(|u| u.contains(*m)))
            .map(|m| m.to_string())
            .collect();
        if !missing.is_empty() {
            steps.push(format!(
                "tabs: {browser}'s open tabs lack {} (files: {})",
                list_repr(&missing),
                py::str_of(found.get(&format!("{key}_session_files")))
            ));
        }
        out.push((browser.to_string(), steps));
    }
    out
}

/// The Sandbox run: the two programs and the ones of `tools` handed in, the Sandbox started, its findings read
/// until it is done or `timeout` seconds have passed.
pub fn run(detect: &Path, sessions: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
    if !detect.is_file() {
        return Err(SystemExit(format!(
            "--detect {} is not there (cargo build --release -p thoron-detect builds it)",
            detect.display()
        )));
    }
    if !sessions.is_file() {
        return Err(SystemExit(format!(
            "--sessions {} is not there (cargo build --release -p thoron-sessions builds it)",
            sessions.display()
        )));
    }
    need(tools, &PROGRAMS)?;
    if work.exists() {
        files::rmtree(work);
    }
    std::fs::create_dir_all(work.join("out")).map_err(os_error)?;
    std::fs::create_dir_all(work.join("in")).map_err(os_error)?;
    files::copy2(detect, &work.join("in/thoron-detect.exe")).map_err(os_error)?;
    files::copy2(sessions, &work.join("in/thoron-sessions.exe")).map_err(os_error)?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools"))?;
    shared::write_script(&work.join("in/run.ps1"), RUN).map_err(os_error)?;
    let config = work.join("thoron-vivaldi-opera.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(shared::wait(&work.join("out/results.json"), timeout))
}

/// The report of a run: each browser's verdict and problems; the exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    if py::truthy_of(found.get("error")) {
        let _ = writeln!(
            out,
            "VIVALDI AND OPERA: NOT CHECKED ({})",
            py::str_of(found.get("error"))
        );
        return 1;
    }
    let found_problems = problems(found);
    for (browser, steps) in &found_problems {
        let version = if browser == "Vivaldi" {
            format!(" {}", found.get("vivaldi_version").map(py::str).unwrap_or_default())
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "{}  {browser}{version}",
            if steps.is_empty() { "PASS" } else { "FAIL" }
        );
        for step in steps {
            let _ = writeln!(out, "    {step}");
        }
    }
    let failed = found_problems.iter().any(|(_, steps)| !steps.is_empty());
    let _ = writeln!(
        out,
        "{}",
        if failed {
            "VIVALDI AND OPERA: FAILED"
        } else {
            "VIVALDI AND OPERA: PASSED"
        }
    );
    u8::from(failed)
}

/// The command line of `thoron-qa-sandbox sandbox-vivaldi-opera-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--detect", Kind::Text)
            .required()
            .help("thoron-detect.exe as built (target/release)"),
        Opt::new("--sessions", Kind::Text)
            .required()
            .help("thoron-sessions.exe as built (target/release)"),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let description = shared::doc(DOC, "sandbox_vivaldi_opera_check.py", "sandbox-vivaldi-opera-check");
    let a = match shared::parse("sandbox-vivaldi-opera-check", &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--detect"),
        &path("--sessions"),
        &shared::tools_folder(&a),
        &path("--work"),
        a.float("--timeout").unwrap_or(1800.0),
    ) {
        Ok(found) => report(&found, out),
        Err(stop) => stop.exit(err),
    }
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Vivaldi and Opera, installed on a clean Windows, found and read by Thoron's import tools (ROADMAP P3.13, P3.15).

Neither browser is on the build PC, so they are installed inside Windows Sandbox, which is gone when it closes:
this one run has networking on to download their current installers from the makers' own addresses. Inside, each
browser is installed for the user without questions, started once with two local pages, and closed the way a
person closes it, so that it writes its session. Then, with Thoron's own programs (thoron-qa-sandbox-inside.exe
for the page server, thoron-qa-portable.exe for the golden files: `--tools`, the folder cargo builds them into),
thoron-detect.exe and thoron-sessions.exe handed in from the PC (the tools need nothing else):

    detect    thoron-detect.exe lists Vivaldi and Opera with their profiles (P3.13)
    tabs      thoron-sessions.exe read finds both local pages among each browser's open tabs (P3.15)

    py -3 -I tools/qa/sandbox_vivaldi_opera_check.py --detect <thoron-detect.exe> --sessions <thoron-sessions.exe>
        --work <scratch> [--tools <folder>] [--timeout 1800]
Exit status 0 only when both steps pass for both browsers. Nothing is installed on the PC itself.
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Mark($step) { $r.reached = $step; Save }
$tools = 'C:\ThoronTest\in\tools'
function Tool($arguments) {
  $o = Join-Path $env:TEMP 'tool-out.txt'; $e = Join-Path $env:TEMP 'tool-err.txt'
  $p = Start-Process (Join-Path $tools 'thoron-qa-portable.exe') -ArgumentList $arguments -RedirectStandardOutput $o `
         -RedirectStandardError $e `
         -NoNewWindow -PassThru -WorkingDirectory $tools
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return @{ exit = 'timeout'; text = '' } }
  return @{ exit = $p.ExitCode; text = ("$(Get-Content $o -Raw -ErrorAction SilentlyContinue)");
           errors = ("$(Get-Content $e -Raw -ErrorAction SilentlyContinue)") }
}
function Program($name, $arguments) {
  # one of the programs handed in, with these arguments: its exit code and what it printed (UTF-8)
  $o = Join-Path $env:TEMP 'program-out.txt'; $e = Join-Path $env:TEMP 'program-err.txt'
  $p = Start-Process (Join-Path 'C:\ThoronTest\in' $name) -ArgumentList $arguments -RedirectStandardOutput $o `
         -RedirectStandardError $e -NoNewWindow -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return @{ exit = 'timeout'; text = '' } }
  return @{ exit = $p.ExitCode; text = ("$(Get-Content $o -Raw -Encoding utf8 -ErrorAction SilentlyContinue)");
           errors = ("$(Get-Content $e -Raw -Encoding utf8 -ErrorAction SilentlyContinue)") }
}
function Detect {
  # thoron-detect.exe --json: its exit code and what it printed
  return (Program 'thoron-detect.exe' @('--json'))
}
function CloseAll($name) {
  Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(40)
  while ((Get-Process $name -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $r["$($name)_left_running"] = [bool](Get-Process $name -ErrorAction SilentlyContinue)
  Get-Process $name -ErrorAction SilentlyContinue | Stop-Process -Force
}
try {
  $pages = Join-Path $env:USERPROFILE 'pages'
  New-Item -ItemType Directory -Force $pages | Out-Null
  $one = Join-Path $pages 'thoron-tab-one.html'; $two = Join-Path $pages 'thoron-tab-two.html'
  Set-Content -Encoding ascii $one '<title>thoron-tab-one</title>one'
  Set-Content -Encoding ascii $two '<title>thoron-tab-two</title>two'
  # the pages of session_golden's server (thoron-qa-sandbox-inside serve-pages), which thoron-qa-portable
  # session-import-check serves again on the host
  $server = Start-Process (Join-Path $tools 'thoron-qa-sandbox-inside.exe') -ArgumentList 'serve-pages', '47640' -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 3
  $urls = @('http://127.0.0.1:47640/p/thoron-tab-one', 'http://127.0.0.1:47640/p/thoron-tab-two')
  $downloads = Join-Path $env:USERPROFILE 'Downloads'
  New-Item -ItemType Directory -Force $downloads | Out-Null

  Mark 'network'
  # the Sandbox's network may come up a little after logon
  for ($i = 0; $i -lt 90; $i++) {
    try { [void][System.Net.Dns]::GetHostAddresses('update.vivaldi.com'); break } catch { Start-Sleep -Seconds 2 }
  }
  Mark 'vivaldi download'
  $feed = [xml](Invoke-WebRequest -UseBasicParsing 'https://update.vivaldi.com/update/1.0/public/appcast.x64.xml').Content
  $item = $feed.rss.channel.item | Select-Object -First 1
  $vivaldiUrl = $item.enclosure.url
  $r.vivaldi_version = $item.enclosure.version
  $vivaldiSetup = Join-Path $downloads 'Vivaldi.x64.exe'
  Invoke-WebRequest -UseBasicParsing $vivaldiUrl -OutFile $vivaldiSetup
  Mark 'vivaldi install'
  $p = Start-Process $vivaldiSetup -ArgumentList '--vivaldi-silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(600000)
  $vivaldi = Join-Path $env:LOCALAPPDATA 'Vivaldi\Application\vivaldi.exe'
  $r.vivaldi_installed = Test-Path $vivaldi
  if ($r.vivaldi_installed) {
    Mark 'vivaldi start'
    Start-Process $vivaldi -ArgumentList (@('--no-first-run', '--no-default-browser-check') + $urls)
    Start-Sleep -Seconds 30
    CloseAll 'vivaldi'
  }

  Mark 'opera download'
  $operaSetup = Join-Path $downloads 'OperaSetup.exe'
  Invoke-WebRequest -UseBasicParsing 'https://net.geo.opera.com/opera/stable/windows' -OutFile $operaSetup
  Mark 'opera install'
  $p = Start-Process $operaSetup -ArgumentList '--silent', '--allusers=0', '--launchopera=0', '--setdefaultbrowser=0', '--import-browser-data=0', '--enable-stats=0' -PassThru
  $null = $p.WaitForExit(900000)
  $opera = Get-ChildItem (Join-Path $env:LOCALAPPDATA 'Programs\Opera') -Filter 'opera.exe' -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
  $r.opera_installed = [bool]$opera
  if ($opera) {
    Mark 'opera start'
    Start-Process $opera.FullName -ArgumentList (@('--no-first-run', '--no-default-browser-check') + $urls)
    Start-Sleep -Seconds 40
    CloseAll 'opera'
  }

  Mark 'golden'
  # each browser's own session (the two pages it was opened with) as golden files, with what describes the machine
  # taken out (thoron-qa-portable session-golden --from-profile): the host restores them in Thoron (thoron-qa-portable
  # session-import-check)
  $vp0 = Join-Path $env:LOCALAPPDATA 'Vivaldi\User Data\Default'
  $op0 = Join-Path $env:APPDATA 'Opera Software\Opera Stable\Default'
  if (-not (Test-Path $op0)) { $op0 = Join-Path $env:APPDATA 'Opera Software\Opera Stable' }
  foreach ($pair in @(@('vivaldi', $vp0), @('opera', $op0))) {
    $g = Tool @('session-golden', '--browser', 'unused', '--work', $env:TEMP, '--out',
                ('"' + (Join-Path $out ('golden\' + $pair[0])) + '"'), '--from-profile', ('"' + $pair[1] + '"'))
    $r["$($pair[0])_golden_exit"] = $g.exit
    $r["$($pair[0])_golden"] = ($g.text + $g.errors)
  }
  Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
  Mark 'detect'
  $d = Detect
  $r.detect_exit = $d.exit
  $r.detect = $d.text
  Mark 'tabs'
  $vp = Join-Path $env:LOCALAPPDATA 'Vivaldi\User Data\Default'
  $op = Join-Path $env:APPDATA 'Opera Software\Opera Stable\Default'
  if (-not (Test-Path $op)) { $op = Join-Path $env:APPDATA 'Opera Software\Opera Stable' }
  foreach ($pair in @(@('vivaldi', $vp), @('opera', $op))) {
    # Start-Process joins the arguments with spaces: a path with a space is quoted
    $t = Program 'thoron-sessions.exe' @('read', '--profile', ('"' + $pair[1] + '"'))
    $r["$($pair[0])_tabs_exit"] = $t.exit
    $r["$($pair[0])_tabs"] = $t.text
    $r["$($pair[0])_tabs_errors"] = $t.errors
    $r["$($pair[0])_session_files"] = @(Get-ChildItem (Join-Path $pair[1] 'Sessions') -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
  }
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
"#;
