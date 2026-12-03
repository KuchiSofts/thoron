// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_import_chrome_firefox_check.py: the Import guide's sections for Chrome and Firefox, followed
//! on a clean Windows (ROADMAP D.2). Its description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-import-chrome-firefox-check`.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server; this one
//! hands in thoron-qa-sandbox-inside.exe (`serve-pages`) from `--tools` with the guide's two programs.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;

use crate::sandbox_import_guide_check::{os_error, report, tail, Steps};
use crate::sandbox_vivaldi_opera_check::{tab_urls, wsb};
use crate::shared::{self, SystemExit};

/// The names of the two local pages each browser is opened with.
pub const MARKS: [&str; 2] = ["thoron-guide-one", "thoron-guide-two"];
/// The guide's two programs, and the page server, handed in from `--tools`.
pub const PROGRAMS: [&str; 3] = [
    "thoron-sessions.exe",
    "thoron-firefox-sessions.exe",
    "thoron-qa-sandbox-inside.exe",
];

fn list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

/// `_all_urls()`: every address in a reading of either program: thoron-sessions' (a session's windows), or
/// thoron-firefox-sessions' own (its windows, or a session's).
pub fn all_urls(reading: &str) -> Vec<String> {
    let urls = tab_urls(reading);
    if !urls.is_empty() {
        return urls;
    }
    let Ok(Value::Object(data)) = py::loads(reading) else {
        return Vec::new();
    };
    let windows = match data.get("windows").filter(|w| py::truthy(w)) {
        Some(windows) => list(Some(windows)),
        None => list(data.get("session").and_then(|s| s.get("windows"))),
    };
    let mut found = Vec::new();
    for window in windows {
        for tab in list(window.get("tabs")) {
            let navigations = match tab.get("navigations") {
                Some(navigations) => list(Some(navigations)),
                None => list(tab.get("entries")),
            };
            found.extend(
                navigations
                    .iter()
                    .map(|n| n.get("url").map(py::str).unwrap_or_default()),
            );
        }
    }
    found
}

/// The addresses Thoron's next start opened, as the script saved them (a list of one may be a text, whose
/// characters Python then went through).
fn opened(value: Option<&Value>) -> (Vec<String>, String) {
    match value.filter(|v| py::truthy(v)) {
        None => (Vec::new(), "[]".into()),
        Some(Value::String(text)) => (text.chars().map(String::from).collect(), text.clone()),
        Some(Value::Array(items)) => (items.iter().map(py::str).collect(), py::str(&json!(items))),
        Some(other) => (Vec::new(), py::str(other)),
    }
}

/// What each step found wrong: the first start, Chrome's and Firefox's.
pub fn problems(found: &Results) -> Steps {
    let mut out: Steps = ["first start", "chrome", "firefox"]
        .iter()
        .map(|s| (s.to_string(), Vec::new()))
        .collect();
    if py::truthy_of(found.get("error")) {
        out[0].1.push(format!("it stopped: {}", py::str_of(found.get("error"))));
    }
    if !py::truthy_of(found.get("thoron_installed")) || !py::truthy_of(found.get("thoron_profile")) {
        out[0]
            .1
            .push("Thoron was not installed, or its first start made no profile".into());
    }
    for (at, browser) in [(1, "chrome"), (2, "firefox")] {
        let steps = &mut out[at].1;
        if !py::truthy_of(found.get(&format!("{browser}_installed"))) {
            steps.push(format!("{browser} was not installed in the Sandbox"));
            continue;
        }
        let reading = match found.get(&format!("{browser}_read")) {
            Some(Value::String(text)) => text.clone(),
            _ => String::new(),
        };
        let read = all_urls(&reading);
        let read_exit = found.get(&format!("{browser}_read_exit"));
        if !py::eq_of(read_exit, &json!(0)) || !MARKS.iter().all(|m| read.iter().any(|u| u.contains(m))) {
            steps.push(format!(
                "read: exit {}, the pages are not both listed",
                py::repr_of(read_exit)
            ));
        }
        let import_exit = found.get(&format!("{browser}_import_exit"));
        if !py::eq_of(import_exit, &json!(0)) {
            steps.push(format!(
                "import: exit {}: {}",
                py::repr_of(import_exit),
                tail(&py::str_of(found.get(&format!("{browser}_import"))), 300)
            ));
        }
        let (pages, shown) = opened(found.get(&format!("{browser}_opened")));
        if !MARKS.iter().all(|m| pages.iter().any(|u| u.contains(m))) {
            steps.push(format!("Thoron's next start did not open both pages: {shown}"));
        }
    }
    out
}

/// The Sandbox run: the installer and the programs handed in, the Sandbox started, its findings read until it
/// is done or `timeout` seconds have passed.
pub fn run(installer: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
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
    shared::write_script(&work.join("in/run.ps1"), RUN).map_err(os_error)?;
    let config = work.join("thoron-import-chrome-firefox.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(shared::wait(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-import-chrome-firefox-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--tools", Kind::Text).required().help(
            "the folder that holds thoron-sessions.exe, thoron-firefox-sessions.exe and thoron-qa-sandbox-inside.exe \
             (target/release)",
        ),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-import-chrome-firefox-check";
    let description = shared::doc(DOC, "sandbox_import_chrome_firefox_check.py", command);
    let a = match shared::parse(command, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--installer"),
        &path("--tools"),
        &path("--work"),
        a.float("--timeout").unwrap_or(2400.0),
    ) {
        Ok(found) => report(&problems(&found), "IMPORT GUIDE, CHROME AND FIREFOX", out),
        Err(stop) => stop.exit(err),
    }
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"The Import guide's sections for Chrome and Firefox, followed on a clean Windows (ROADMAP D.2). Windows only.

Neither browser is on a clean Windows, so both are installed inside Windows Sandbox, which is gone when it
closes: this run has networking on, to download Chrome's installer and Firefox's from their makers' own addresses.
Thoron is installed for the user. Each browser is started once with two local pages (served on 127.0.0.1 by
session_golden's page server) and closed the way a person closes it, so that it writes its session. Then
docs/user/IMPORT.md section 3 is followed as written, with its two programs as built (`--tools`, the folder that
holds them; they need nothing else) and thoron-qa-sandbox-inside.exe for the page server, handed in from the PC:

    first start  Thoron is started once and closed (step 1)
    chrome       `thoron-sessions.exe read` on Chrome's profile lists both pages; `thoron-sessions.exe import
                 --set-aside --restore-on-next-start` copies the session; Thoron's next start opens both pages
    firefox      `thoron-firefox-sessions.exe read` on Firefox's sessionstore.jsonlz4 lists both pages;
                 `thoron-firefox-sessions.exe import --set-aside --restore-on-next-start` writes them as
                 Thoron's; Thoron's next start opens both pages

    py -3 -I tools/qa/sandbox_import_chrome_firefox_check.py --installer <thoron_AVX2_mini_installer.exe>
        --tools <folder with thoron-sessions.exe, thoron-firefox-sessions.exe and thoron-qa-sandbox-inside.exe,
        such as target\release>
        --work <scratch> [--timeout 2400]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Mark($step) { $r.reached = $step; Save }
$port = 9336
$programs = 'C:\ThoronTest\in\programs'
function Tool($program, $arguments) {
  # one of the guide's commands, in the folder that holds the programs: its exit code and what it printed (UTF-8)
  $o = Join-Path $env:TEMP 'tool-out.txt'; $e = Join-Path $env:TEMP 'tool-err.txt'
  $p = Start-Process (Join-Path $programs $program) -ArgumentList $arguments -RedirectStandardOutput $o `
         -RedirectStandardError $e -NoNewWindow -PassThru -WorkingDirectory $programs
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return @{ exit = 'timeout'; text = '' } }
  return @{ exit = $p.ExitCode; text = ("$(Get-Content $o -Raw -Encoding utf8 -ErrorAction SilentlyContinue)");
           errors = ("$(Get-Content $e -Raw -Encoding utf8 -ErrorAction SilentlyContinue)") }
}
function CloseAll($name) {
  Get-Process $name -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(45)
  while ((Get-Process $name -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $r["$($name)_left_running"] = [bool](Get-Process $name -ErrorAction SilentlyContinue)
  Get-Process $name -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 2
}
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application\thoron.exe'
$thoronProfile = Join-Path $env:LOCALAPPDATA 'Thoron\User Data\Default'
function ThoronOpens($label) {
  # Thoron's next start, with DevTools on 127.0.0.1: the addresses of its open pages
  Start-Process $app -ArgumentList '--no-first-run', '--no-default-browser-check', "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 25
  $pages = @()
  try { $pages = @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' } | ForEach-Object { $_.url }) } catch {}
  $r["$($label)_opened"] = $pages
  CloseAll 'thoron'
}
try {
  $server = Start-Process (Join-Path $programs 'thoron-qa-sandbox-inside.exe') -ArgumentList 'serve-pages', '47640' -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 3
  $urls = @('http://127.0.0.1:47640/p/thoron-guide-one', 'http://127.0.0.1:47640/p/thoron-guide-two')
  $downloads = Join-Path $env:USERPROFILE 'Downloads'
  New-Item -ItemType Directory -Force $downloads | Out-Null

  Mark 'install Thoron'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.thoron_installed = Test-Path $app

  Mark 'network'
  for ($i = 0; $i -lt 90; $i++) { try { [void][System.Net.Dns]::GetHostAddresses('dl.google.com'); break } catch { Start-Sleep -Seconds 2 } }

  Mark 'chrome'
  $chromeMsi = Join-Path $downloads 'googlechromestandaloneenterprise64.msi'
  Invoke-WebRequest -UseBasicParsing 'https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi' -OutFile $chromeMsi
  $p = Start-Process msiexec.exe -ArgumentList '/i', ('"' + $chromeMsi + '"'), '/qn', '/norestart' -PassThru
  $null = $p.WaitForExit(900000)
  $chrome = @('C:\Program Files\Google\Chrome\Application\chrome.exe', (Join-Path $env:LOCALAPPDATA 'Google\Chrome\Application\chrome.exe')) | Where-Object { Test-Path $_ } | Select-Object -First 1
  $r.chrome_installed = [bool]$chrome
  if ($chrome) {
    Start-Process $chrome -ArgumentList (@('--no-first-run', '--no-default-browser-check') + $urls)
    Start-Sleep -Seconds 30
    CloseAll 'chrome'
  }

  Mark 'firefox'
  $firefoxSetup = Join-Path $downloads 'FirefoxSetup.exe'
  Invoke-WebRequest -UseBasicParsing 'https://download.mozilla.org/?product=firefox-latest-ssl&os=win64&lang=en-US' -OutFile $firefoxSetup
  $p = Start-Process $firefoxSetup -ArgumentList '/S' -PassThru
  $null = $p.WaitForExit(900000)
  $firefox = 'C:\Program Files\Mozilla Firefox\firefox.exe'
  $r.firefox_installed = Test-Path $firefox
  if ($r.firefox_installed) {
    Start-Process $firefox -ArgumentList $urls
    Start-Sleep -Seconds 40
    CloseAll 'firefox'
  }
  Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
  $server = Start-Process (Join-Path $programs 'thoron-qa-sandbox-inside.exe') -ArgumentList 'serve-pages', '47640' -PassThru -WindowStyle Hidden

  Mark 'first start'
  Start-Process $app -ArgumentList '--no-first-run', '--no-default-browser-check' | Out-Null
  Start-Sleep -Seconds 20
  CloseAll 'thoron'
  $r.thoron_profile = Test-Path (Join-Path $thoronProfile 'Preferences')

  Mark 'chrome tabs'
  $chromeProfile = Join-Path $env:LOCALAPPDATA 'Google\Chrome\User Data\Default'
  $t = Tool 'thoron-sessions.exe' @('read', '--profile', ('"' + $chromeProfile + '"'))
  $r.chrome_read_exit = $t.exit; $r.chrome_read = $t.text
  $t = Tool 'thoron-sessions.exe' @('import', '--from', ('"' + $chromeProfile + '"'), '--to', ('"' + $thoronProfile + '"'), '--set-aside', '--restore-on-next-start')
  $r.chrome_import_exit = $t.exit; $r.chrome_import = ($t.text + $t.errors)
  ThoronOpens 'chrome'

  Mark 'firefox tabs'
  $ffProfile = Get-ChildItem (Join-Path $env:APPDATA 'Mozilla\Firefox\Profiles') -Directory -ErrorAction SilentlyContinue | Where-Object { Test-Path (Join-Path $_.FullName 'sessionstore.jsonlz4') } | Select-Object -First 1
  $r.firefox_session_found = [bool]$ffProfile
  if ($ffProfile) {
    $t = Tool 'thoron-firefox-sessions.exe' @('read', '--file', ('"' + (Join-Path $ffProfile.FullName 'sessionstore.jsonlz4') + '"'))
    $r.firefox_read_exit = $t.exit; $r.firefox_read = $t.text
    $t = Tool 'thoron-firefox-sessions.exe' @('import', '--from', ('"' + $ffProfile.FullName + '"'), '--to', ('"' + $thoronProfile + '"'), '--set-aside', '--restore-on-next-start')
    $r.firefox_import_exit = $t.exit; $r.firefox_import = ($t.text + $t.errors)
    ThoronOpens 'firefox'
  }
  Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
"#;
