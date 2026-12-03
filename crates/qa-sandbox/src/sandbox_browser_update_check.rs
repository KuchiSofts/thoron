// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_browser_update_check.py: an installed Thoron updated by its own updater, on a clean Windows
//! (ROADMAP P3.20, P3.6). Its whole description is [`DOC`], the help of `thoron-qa-sandbox
//! sandbox-browser-update-check`.
//!
//! The Sandbox runs no Python. What ran there as Python is a command of thoron-qa-sandbox-inside ([`INSIDE`]):
//! `serve-github` is the stand-in for github.com (and the proxy that asks for an NTLM sign-in), `drive` reads the
//! About page through DevTools; the profile's snapshots are thoron-profile-check's. The stand-in makes its
//! certificate inside the Sandbox (Windows' SChannel keeps the key where it serves) and writes the hash of its
//! public key to a file, which the script hands to the browser.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::Value as ManifestValue;
use thoron_common::tls;
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{self as st, GH_REPO, VARIANT};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::sandbox_install_check::{folders, wsb, Results, INSIDE as SANDBOX_INSIDE};
use thoron_qa::{files, http, py};

use crate::shared::{self, Inside, SystemExit, INSIDE_PROGRAM};

/// The stand-in for github.com, on the Sandbox's own 127.0.0.1.
pub const PORT: u16 = 4443;
/// The browser's DevTools port in the Sandbox.
pub const DEVTOOLS: u16 = 9335;
/// The Thoron version the manifest names for the newer build.
pub const NEWER_THORON: &str = "0.1.2";
/// The proxy that asks for an NTLM sign-in.
pub const PROXY_PORT: u16 = 3128;
/// The programs the Sandbox runs, copied in from `--tools`: each with its cargo package.
pub const PROGRAMS: [(&str, &str); 2] = [
    (INSIDE_PROGRAM, "thoron-qa-sandbox"),
    ("thoron-profile-check", "thoron-qa-checks"),
];

/// The docstring: the help of the command.
pub const DOC: &str = r#"An installed Thoron updated by its own updater, on a clean Windows (ROADMAP P3.20, P3.6). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes, networking off) the older build is installed for the
user. github.com, where the updater looks, is a server on the Sandbox's own 127.0.0.1 (`--host-resolver-rules`,
every other name unresolvable) with a certificate made for this run and trusted by this browser only
(`--ignore-certificate-errors-spki-list`); it serves an update manifest, signed on this PC as `thoron-release release` signs a
release's, that names the newer build's installer as the package of an installed copy. Then, as a person would:

    first start  Thoron starts, makes its profile and is closed; a file is put into the profile, and
                 thoron-profile-check takes its snapshot
    update       Thoron starts again and its About page is opened, which asks the updater to look: the line
                 says "checking", then "updating" with its percentage, then asks for a relaunch; the installer
                 ran while Thoron was running (Chromium's in-use update: new_thoron.exe beside thoron.exe)
    relaunch     Thoron is closed and started again: thoron.exe is the newer build, new_thoron.exe is gone, the
                 About page says it is up to date
    profile      the file is still there, and thoron-profile-check finds the profile 1:1

The build must trust the key the manifest is signed with: a release build holds Thoron's key, so give its private
half with `--manifest-key` (the file the key ceremony unlocked; never printed); a build that trusts the published
test key needs none.

The Sandbox runs no Python: the check copies in thoron-qa-sandbox-inside (the stand-in for github.com, which
makes its certificate there, and the reading of the About page) and thoron-profile-check, from --tools (by
default the folder of this program).

    py -3 -I tools/qa/sandbox_browser_update_check.py --installer <older thoron_AVX2_mini_installer.exe>
        --newer <newer thoron_AVX2_mini_installer.exe> --work <scratch dir> [--manifest-key <file>]
        [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// The script that runs in the Sandbox at logon (`@ROUTE@`, `@MODE@`, `@DEVTOOLS@` and `@PORT@` filled in).
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$inside = 'C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe'
$profileCheck = 'C:\ThoronTest\in\tools\thoron-profile-check.exe'
$port = @DEVTOOLS@
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$exe = Join-Path $app 'thoron.exe'
$data = Join-Path $env:LOCALAPPDATA 'Thoron\User Data'
$read = Get-Content 'C:\ThoronTest\in\read_status.js' -Raw
# --lang: the Sandbox takes this PC's display language, and the update line is read in English
# (--ignore-certificate-errors-spki-list is added once the stand-in has made its certificate)
$flags = @('--no-first-run', '--no-default-browser-check', '--lang=en-US', "--remote-debugging-port=$port",
           @ROUTE@)
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($target, $method, $params) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$target.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 1048576
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  # an answer that does not come in time is no answer: reading .Result of an unfinished receive waits for ever
  if (-not $got.Wait(30000)) { Trace "no answer to $method"; try { $ws.Abort() } catch {}; $ws.Dispose(); return '' }
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Beat($text) {
  # every 30 s while waiting: what the line says, which programs run, which version folders there are
  $names = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'thoron|setup|installer' } | ForEach-Object { $_.Name }) | Sort-Object -Unique
  $folders = @(Get-ChildItem $app -Directory -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
  Trace "waiting: line '$text'; running $($names -join ','); folders $($folders -join ','); new_thoron.exe $(Test-Path (Join-Path $app 'new_thoron.exe'))"
}
function Evaluate($tab, $expression) {
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $null }
}
function Running { [bool](Get-Process thoron -ErrorAction SilentlyContinue) }
function Start-Thoron {
  Trace "start $exe"
  Start-Process $exe -ArgumentList $flags | Out-Null
  $end = (Get-Date).AddSeconds(90)
  while (-not (Tabs) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 2 }
  return [bool](Tabs)
}
function Drive($what, $seconds) {
  # the drive command with a hard limit: whatever it saw is in its JSON file, also when it had to be stopped
  $file = Join-Path $out "drive-$what.json"
  Trace "drive $what"
  $p = Start-Process $inside -ArgumentList 'drive', $what, "$port", ('"' + $file + '"') `
         -NoNewWindow -PassThru -RedirectStandardError (Join-Path $out "drive-$what-err.txt")
  $null = $p.Handle
  if (-not $p.WaitForExit(($seconds + 60) * 1000)) { Trace "drive $what stopped after $($seconds + 60) s"; Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
  try { return (Get-Content $file -Raw -Encoding utf8 | ConvertFrom-Json) } catch { return $null }
}
function Stop-Thoron {
  # a normal exit of the whole browser through DevTools, as from its menu
  $null = Drive 'close' 30
  $end = (Get-Date).AddSeconds(90)
  while ((Running) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $left = Running
  Start-Sleep -Seconds 5
  return -not $left
}
$script:told = 0
function Line($tab) {
  $raw = Cdp $tab 'Runtime.evaluate' @{ expression = $read; returnByValue = $true }
  $v = $null
  try { $v = ($raw | ConvertFrom-Json).result.result.value } catch {}
  try { $s = $v | ConvertFrom-Json; if ($s.shown) { return [string]$s.text } } catch {}
  # the first few empty readings are kept as they came, so a reader that does not fit the page shows why
  if ($script:told -lt 3) { $script:told++; Trace "line not read: $($raw.Substring(0, [Math]::Min(600, $raw.Length)))" }
  return ''
}
function Snapshot($name) {
  $o = Join-Path $out "profile-$name.txt"
  $p = Start-Process $profileCheck -ArgumentList 'snapshot', ('"' + $data + '"'), '--out', ('"' + (Join-Path $out "profile-$name.json") + '"') `
         -RedirectStandardOutput $o -RedirectStandardError (Join-Path $out "profile-$name-err.txt") -NoNewWindow -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return 'timeout' }
  return $p.ExitCode
}
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.install_exit = $p.ExitCode
  $r.installed_version = if (Test-Path $exe) { (Get-Item $exe).VersionInfo.FileVersion } else { '' }

  Mark 'server'
  # the stand-in makes its certificate and writes the hash of its public key, which the browser is told to trust
  $pin = Join-Path $env:TEMP 'github-spki.txt'
  $server = Start-Process $inside -ArgumentList 'serve-github', '@PORT@', '@MODE@', ('"' + $pin + '"') -PassThru -WindowStyle Hidden
  $end = (Get-Date).AddSeconds(60)
  while (-not (Test-Path $pin) -and -not $server.HasExited -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 500 }
  Start-Sleep -Seconds 3
  $spki = "$(Get-Content $pin -Raw -ErrorAction SilentlyContinue)".Trim()
  $flags += "--ignore-certificate-errors-spki-list=$spki"
  $r.server_running = (-not $server.HasExited) -and [bool]$spki

  Mark 'first start'
  $r.first_start = Start-Thoron
  Start-Sleep -Seconds 10
  $r.first_closed = Stop-Thoron
  Set-Content -Encoding utf8 (Join-Path $data 'Default\update-marker.txt') 'kept?'
  $r.snapshot_before = Snapshot 'before'

  Mark 'update'
  $r.second_start = Start-Thoron
  $d = Drive 'update' 900
  $r.texts = @($d.texts)
  $r.update_errors = @($d.errors)
  $r.new_exe_waiting = Test-Path (Join-Path $app 'new_thoron.exe')
  $r.folders_after_update = @(Get-ChildItem $app -Directory | ForEach-Object { $_.Name })

  Mark 'relaunch'
  $r.second_closed = Stop-Thoron
  $r.third_start = Start-Thoron
  $r.running_version = (Get-Item $exe).VersionInfo.FileVersion
  $r.new_exe_left = Test-Path (Join-Path $app 'new_thoron.exe')
  $d = Drive 'after' 90
  $r.text_after = if ($d -and $d.texts) { [string]@($d.texts)[-1] } else { '' }
  $r.after_errors = @($d.errors)
  $r.third_closed = Stop-Thoron

  Mark 'profile'
  $r.marker_kept = Test-Path (Join-Path $data 'Default\update-marker.txt')
  $r.snapshot_after = Snapshot 'after'
  $o = Join-Path $out 'profile-compare.txt'
  $p = Start-Process $profileCheck -ArgumentList 'compare', ('"' + (Join-Path $out 'profile-before.json') + '"'), ('"' + (Join-Path $out 'profile-after.json') + '"') `
         -RedirectStandardOutput $o -RedirectStandardError (Join-Path $out 'profile-compare-err.txt') -NoNewWindow -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force }
  $r.compare_exit = $p.ExitCode
  $r.compare = "$(Get-Content $o -Raw -ErrorAction SilentlyContinue)"
  $r.proxy = @(Get-Content (Join-Path $out 'proxy.txt') -ErrorAction SilentlyContinue | ForEach-Object { [string]$_ })
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Stop-Computer -Force
"#;

/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[("serve-github", serve_github_main), ("drive", drive_main)];

/// `file_version()`: the Windows file version of a program (the build number of a Thoron installer), as
/// `(Get-Item -LiteralPath <path>).VersionInfo.FileVersion` printed it: the FileVersion text of its version
/// resource, found as .NET's FileVersionInfo finds it, spaces around it left out; "" for a file without one or one
/// that is not there (PowerShell's error went to its error output, which was not read).
pub fn file_version(path: &Path) -> Result<String> {
    Ok(py::strip(&version_resource_text(path, "FileVersion")).to_string())
}

/// A text of a program's version resource (`FileVersion`, `ProductName`, ...) as .NET Framework's FileVersionInfo
/// reads it: in the language and code page the resource names first (`\VarFileInfo\Translation`; 0409/04E4 when
/// it names none), else in US English with code page 04B0, 04E4 or 0000, the first that has it; "" when none does.
#[cfg(windows)]
pub fn version_resource_text(path: &Path, name: &str) -> String {
    use std::ffi::c_void;
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let file = HSTRING::from(path.as_os_str());
    // SAFETY: the file name is a valid wide string. The block is as large as Windows asked for (u64s: the
    // structures VerQueryValueW points into need that alignment) and lives until the end of this block; every
    // pointer VerQueryValueW gives back points into it, and no read goes past its end.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return String::new();
        }
        let mut block = vec![0u64; (size as usize).div_ceil(8)];
        if GetFileVersionInfoW(&file, None, size, block.as_mut_ptr().cast()).is_err() {
            return String::new();
        }
        let start = block.as_ptr() as usize;
        let end = start + size as usize;
        let query = |sub: &str| -> Option<(usize, u32)> {
            let mut found: *mut c_void = std::ptr::null_mut();
            let mut length = 0u32;
            let ok = VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(sub), &mut found, &mut length).as_bool();
            let at = found as usize;
            (ok && at >= start && at < end).then_some((at, length))
        };
        // GetVarEntry: (language << 16) + code page, each read as a signed 16-bit number
        let id: i32 = match query(r"\VarFileInfo\Translation") {
            Some((at, length)) if length >= 4 && at + 4 <= end => {
                let language = std::ptr::read_unaligned(at as *const i16) as i32;
                let code_page = std::ptr::read_unaligned((at + 2) as *const i16) as i32;
                (language << 16).wrapping_add(code_page)
            }
            _ => 0x040904E4,
        };
        // Marshal.PtrToStringAuto: the text up to its NUL
        let text = |id: i32| -> String {
            match query(&format!(r"\StringFileInfo\{:08X}\{name}", id as u32)) {
                Some((at, _)) => {
                    let mut units = Vec::new();
                    let mut here = at;
                    while here + 2 <= end {
                        let unit = std::ptr::read_unaligned(here as *const u16);
                        if unit == 0 {
                            break;
                        }
                        units.push(unit);
                        here += 2;
                    }
                    String::from_utf16_lossy(&units)
                }
                None => String::new(),
            }
        };
        let found = text(id);
        if !found.is_empty() {
            return found;
        }
        for guess in [0x040904B0, 0x040904E4, 0x04090000] {
            if guess != id {
                let found = text(guess);
                if !found.is_empty() {
                    return found;
                }
            }
        }
        String::new()
    }
}

/// Elsewhere there is no version resource to read (and there was no `powershell` to start).
#[cfg(not(windows))]
pub fn version_resource_text(_path: &Path, _name: &str) -> String {
    String::new()
}

/// `str(x)` of a value, a text as it is (the regular expressions read texts).
fn text_of(value: &Value) -> String {
    py::str(value)
}

/// The last `count` characters (`text[-count:]`).
fn last_chars(text: &str, count: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(count)..].iter().collect()
}

/// The first `count` characters (`text[:count]`).
fn first_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

/// What went wrong, in the order of the steps.
pub fn problems(r: &Results, older: &str, newer: &str, ntlm_proxy: bool) -> Vec<String> {
    let mut out = Vec::new();
    let get = |key: &str| r.get(key);
    if ntlm_proxy {
        // plain lines, or the objects PowerShell makes of Get-Content lines ({"value": ...})
        let log = folders(get("proxy"))
            .iter()
            .map(|x| match x {
                Value::Object(map) => map.get("value").map(py::str).unwrap_or_default(),
                other => py::str(other),
            })
            .collect::<Vec<_>>()
            .join(" | ");
        for step in [
            "asked for an NTLM sign-in",
            "NTLM message 1",
            "NTLM message 3",
            "tunnel to github.com:443",
        ] {
            if !log.contains(step) {
                out.push(format!("proxy: no '{step}' ({})", first_chars(&log, 300)));
            }
        }
    }
    if py::truthy_of(get("error")) {
        out.push(format!("the script stopped: {}", py::str_of(get("error"))));
    }
    if !py::eq_of(get("installed_version"), &json!(older)) {
        out.push(format!(
            "install: the installed version is {}, not {older}",
            py::repr_of(get("installed_version"))
        ));
    }
    if !py::truthy_of(get("server_running")) {
        out.push("the stand-in for github.com did not start".into());
    }
    if !(py::truthy_of(get("first_start")) && py::truthy_of(get("first_closed"))) {
        out.push("first start: Thoron did not start and close".into());
    }
    if !py::eq_of(get("snapshot_before"), &json!(0)) {
        out.push(format!(
            "first start: the profile snapshot failed ({})",
            py::str_of(get("snapshot_before"))
        ));
    }
    let texts = folders(get("texts"));
    let lines: Vec<String> = texts.iter().map(text_of).collect();
    let shown = py::repr(&Value::Array(texts.clone()));
    if !lines.iter().any(|t| st::checking().is_match(t)) {
        out.push(format!("update: the line never said 'checking' ({shown})"));
    }
    if !lines.iter().any(|t| st::updating().is_match(t)) {
        out.push(format!(
            "update: the line never showed the download's percentage ({shown})"
        ));
    }
    if lines.last().is_none_or(|last| !st::relaunch().is_match(last)) {
        out.push(format!("update: the line never asked for a relaunch ({shown})"));
    }
    if lines.iter().any(|t| t.contains("Chromium")) {
        out.push("update: a line names Chromium".into());
    }
    if !py::contains(&folders(get("folders_after_update")), &json!(newer)) {
        out.push(format!(
            "update: no {newer} folder after the update ({})",
            py::str_of(get("folders_after_update"))
        ));
    }
    if !py::truthy_of(get("new_exe_waiting")) {
        out.push("update: new_thoron.exe was not waiting beside the running thoron.exe (no in-use update)".into());
    }
    if !(py::truthy_of(get("second_closed")) && py::truthy_of(get("third_start"))) {
        out.push("relaunch: Thoron did not close and start again".into());
    }
    if !py::eq_of(get("running_version"), &json!(newer)) {
        out.push(format!(
            "relaunch: thoron.exe is {}, not {newer}",
            py::repr_of(get("running_version"))
        ));
    }
    if py::truthy_of(get("new_exe_left")) {
        out.push("relaunch: new_thoron.exe is still there".into());
    }
    let after = get("text_after")
        .filter(|v| py::truthy(v))
        .map(text_of)
        .unwrap_or_default();
    if !after.to_lowercase().contains("up to date") {
        out.push(format!(
            "relaunch: the About page said {}, not up to date",
            py::repr_of(get("text_after"))
        ));
    }
    if !py::truthy_of(get("marker_kept")) {
        out.push("profile: the file put into it is gone".into());
    }
    if !py::eq_of(get("compare_exit"), &json!(0)) {
        let compare = get("compare")
            .filter(|v| py::truthy(v))
            .map(text_of)
            .unwrap_or_default();
        out.push(format!(
            "profile: thoron-profile-check found a difference: {}",
            last_chars(py::strip(&compare), 400)
        ));
    }
    out
}

/// The route to github.com: the stand-in mapped to, or (through the sign-in proxy) no direct route at all.
fn route(ntlm_proxy: bool) -> &'static str {
    if ntlm_proxy {
        "'--proxy-server=http://127.0.0.1:3128', '\"--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"'"
    } else {
        "'\"--host-resolver-rules=MAP github.com 127.0.0.1:@PORT@, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1\"'"
    }
}

/// The script with its places filled in.
pub fn script(ntlm_proxy: bool) -> String {
    RUN.replace("@ROUTE@", route(ntlm_proxy))
        .replace("@MODE@", if ntlm_proxy { "ntlm" } else { "direct" })
        .replace("@DEVTOOLS@", &DEVTOOLS.to_string())
        .replace("@PORT@", &PORT.to_string())
}

/// The package entry of the manifest: the newer installer, for an installed copy of the test variant.
fn packages(package: &Path) -> Result<ManifestValue> {
    let name = package
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let url = format!("https://github.com/{GH_REPO}/releases/download/v{NEWER_THORON}/{name}");
    let entry = thoron_update_manifest::file_entry(package, &url)?;
    Ok(ManifestValue::map([(
        VARIANT,
        ManifestValue::map([("installed", ManifestValue::map([("full", entry)]))]),
    )]))
}

/// `prepare()`: the Sandbox's folders: the older installer, the stand-in's files (the newer installer, the
/// signed manifest), the programs it runs (from `tools`; none for a test), the script and the Sandbox's
/// configuration.
#[allow(clippy::too_many_arguments)]
pub fn prepare(
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    older: &str,
    newer: &str,
    tools: Option<&Path>,
    ntlm_proxy: bool,
) -> Result<()> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    for name in ["in/install", "in/www", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )?;
    let package = work
        .join("in/www")
        .join(format!("thoron-{newer}-{VARIANT}-installer.exe"));
    files::copy2(newer_installer, &package)?;
    let (raw, sig) = st::signed_packages(newer, packages(&package)?, Some(older), key, NEWER_THORON)?;
    fs::write(work.join("in/www/update.json"), raw)?;
    fs::write(work.join("in/www/update.json.sig"), sig)?;
    files::write_text(&work.join("in/read_status.js"), READ_STATUS)?;
    if let Some(tools) = tools {
        shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools")).map_err(|e| Error::Os(e.0))?;
    }
    shared::write_script(&work.join("in/run.ps1"), &script(ntlm_proxy))?;
    files::write_text(&work.join("thoron-test.wsb"), &wsb(work))?;
    Ok(())
}

/// The run in Windows Sandbox: its findings and the two builds (older, newer).
pub fn run(
    installer: &Path,
    newer_installer: &Path,
    work: &Path,
    key: &[u8; 32],
    timeout: f64,
    ntlm_proxy: bool,
    tools: &Path,
) -> Result<(Results, String, String)> {
    let older = file_version(installer)?;
    let newer = file_version(newer_installer)?;
    if older.is_empty() || newer.is_empty() || older == newer {
        return Err(Error::Value(format!(
            "the two installers must be two builds ({}, {})",
            thoron_common::python::repr(&older),
            thoron_common::python::repr(&newer)
        )));
    }
    prepare(
        installer,
        newer_installer,
        work,
        key,
        &older,
        &newer,
        Some(tools),
        ntlm_proxy,
    )?;
    shared::start(&work.join("thoron-test.wsb"))?;
    let found = shared::wait(&work.join("out/results.json"), timeout);
    Ok((found, older, newer))
}

/// `report_text()`: for release.py prepare --installed-update-check (THREAT_MODEL U14): which build the installed
/// copy of which release updated itself to, and whether every step passed.
pub fn report_text(installer_name: &str, older: &str, newer: &str, ntlm_proxy: bool, found: &[String]) -> String {
    let mut lines = vec![
        "Installed update check (thoron-qa-sandbox sandbox-browser-update-check)".to_string(),
        format!("Build: {newer}"),
        format!("From: {older}"),
        format!("Previous installer: {installer_name}"),
        format!(
            "Route: {}",
            if ntlm_proxy {
                "a proxy that asks for a Windows (NTLM) sign-in"
            } else {
                "direct"
            }
        ),
    ];
    lines.extend(found.iter().map(|f| format!("Problem: {f}")));
    lines.push(format!(
        "SANDBOX BROWSER UPDATE CHECK: {}",
        if found.is_empty() { "PASSED" } else { "FAILED" }
    ));
    lines.join("\n") + "\n"
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text)
            .required()
            .help("the older build's installer, installed first"),
        Opt::new("--newer", Kind::Text)
            .required()
            .help("the newer build's installer, offered as the update"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("a scratch folder; shared with the Sandbox"),
        Opt::new("--manifest-key", Kind::Text).help("sign with this private key (a release build trusts Thoron's)"),
        Opt::new("--through-ntlm-proxy", Kind::Flag)
            .help("every request through a proxy that asks for a Windows (NTLM) sign-in (ROADMAP P4.3)"),
        Opt::new("--report", Kind::Text)
            .help("write the result for thoron-release release prepare --installed-update-check"),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-browser-update-check";
    let description = shared::doc(DOC, "sandbox_browser_update_check.py", command);
    let a = match shared::parse(command, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !cfg!(windows) {
        let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: not on Windows, nothing to check");
        return 0;
    }
    let mut key = st::test_key();
    if let Some(file) = a.get("--manifest-key") {
        match thoron_update_manifest::read_private_key(Path::new(file)) {
            Ok(read) => key = read,
            Err(e) => {
                let kind = match e {
                    thoron_update_manifest::Error::Os(_) => "OSError",
                    _ => "ValueError",
                };
                let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: the key could not be read ({kind})");
                return 1;
            }
        }
    }
    let tools = shared::tools_folder(&a);
    for (name, package) in PROGRAMS {
        if !shared::program(&tools, name).is_file() {
            return SystemExit(format!(
                "--tools {} has no {name}.exe (cargo build --release -p {package} builds it)",
                tools.display()
            ))
            .exit(err);
        }
    }
    let installer = PathBuf::from(a.get("--installer").unwrap_or_default());
    let newer = PathBuf::from(a.get("--newer").unwrap_or_default());
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    let ntlm_proxy = a.flag("--through-ntlm-proxy");
    let resolve = |p: &Path| thoron_common::paths::resolve(p);
    let (r, older, newer) = match run(
        &resolve(&installer),
        &resolve(&newer),
        &resolve(&work),
        &key,
        a.float("--timeout").unwrap_or(1800.0),
        ntlm_proxy,
        &tools,
    ) {
        Ok(done) => done,
        Err(e) if e.is_os() || matches!(e, Error::Value(_)) => {
            let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK: FAILED ({e})");
            return 1;
        }
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            return 1;
        }
    };
    let found = problems(&r, &older, &newer, ntlm_proxy);
    let mut shown = r.clone();
    shown.remove("compare");
    let _ = writeln!(
        out,
        "{}",
        first_chars(&py::dumps_indent(&Value::Object(shown), 1), 3000)
    );
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if found.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", found.len())
    };
    let _ = writeln!(out, "SANDBOX BROWSER UPDATE CHECK ({older} to {newer}): {verdict}");
    if let Some(report) = a.get("--report") {
        let name = installer
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let text = report_text(&name, &older, &newer, ntlm_proxy, &found);
        if let Err(e) = files::write_text(Path::new(report), &text) {
            let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
            return 1;
        }
    }
    if found.is_empty() {
        0
    } else {
        1
    }
}

// --- inside the Sandbox --------------------------------------------------------------------------------------

/// A file of the shared output folder, inside the Sandbox.
fn out_file(name: &str) -> PathBuf {
    PathBuf::from(format!("{SANDBOX_INSIDE}\\out\\{name}"))
}

/// The time of day as `time.strftime("%H:%M:%S")` gives it (local time).
#[cfg(windows)]
pub fn clock() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTimeParts {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        milliseconds: u16,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(time: *mut SystemTimeParts);
    }
    let mut t = SystemTimeParts::default();
    // SAFETY: GetLocalTime fills the SYSTEMTIME it is given, which lives on this stack for the call.
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// The time of day as `time.strftime("%H:%M:%S")` gives it (here in UTC: the Sandbox is Windows).
#[cfg(not(windows))]
pub fn clock() -> String {
    let t = py::gmtime(py::time());
    format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second)
}

/// A line added to a log file, as Python's text mode writes it.
fn append_line(path: &Path, text: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(format!("{text}{}", files::LINESEP).as_bytes());
    }
}

/// `serve-github <port> <mode> <pin file>`: github.com on the Sandbox's 127.0.0.1 (the files of in\www by their
/// names, under the release paths) with a certificate made now; with the mode `ntlm` also the proxy on port 3128
/// that asks for an NTLM sign-in. The hash of the certificate's public key goes to the pin file once both listen.
pub fn serve_github_main(args: &[String]) -> u8 {
    let (Some(port), Some(mode), Some(pin)) = (args.first().and_then(|p| py::int(p)), args.get(1), args.get(2)) else {
        eprintln!("usage: {INSIDE_PROGRAM} serve-github <port> <direct|ntlm> <pin file>");
        return 2;
    };
    let port = port as u16;
    let www = PathBuf::from(format!("{SANDBOX_INSIDE}\\in\\www"));
    match serve_github(
        port,
        mode == "ntlm",
        Path::new(pin),
        &www,
        &out_file("served.txt"),
        &out_file("proxy.txt"),
    ) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("serve-github: {e}");
            1
        }
    }
}

/// The stand-in for github.com, for ever: see [`serve_github_main`].
pub fn serve_github(port: u16, ntlm: bool, pin: &Path, www: &Path, log: &Path, proxy_log: &Path) -> io::Result<()> {
    let now = tls::now();
    let certificate = tls::Certificate::self_signed(
        "github.com",
        &[tls::Name::Dns("github.com".into())],
        now - 86400,
        now + 2 * 86400,
    )?;
    let server = tls::Server::new(&certificate)?;
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    if ntlm {
        let proxy = TcpListener::bind(("127.0.0.1", PROXY_PORT))?;
        let proxy_log = proxy_log.to_path_buf();
        thread::spawn(move || {
            for conn in proxy.incoming().flatten() {
                let proxy_log = proxy_log.clone();
                thread::spawn(move || proxy_connection(conn, port, &proxy_log));
            }
        });
    }
    // written whole under another name first, so the script never reads half of it
    let part = pin.with_extension("part");
    fs::write(&part, certificate.spki_pin())?;
    fs::rename(&part, pin)?;
    // the SERVE script's ThreadingHTTPServer with its handler (HTTP/1.1, do_GET only), its socket wrapped in TLS:
    // here the TLS of each connection is taken off in front of the same server on a port of its own
    let files = serve_files(www, log)?;
    let inner = files.port();
    for conn in listener.incoming().flatten() {
        let server = server.clone();
        thread::spawn(move || {
            if let Ok(stream) = server.accept(conn) {
                pump(stream, inner);
            }
        });
    }
    Ok(())
}

/// What one TLS connection sends goes to the server on `inner`, and what that answers goes back, until either
/// side ends; one thread, each side read with a short wait (TLS keeps a record it has half read).
fn pump(mut outer: tls::TlsStream<TcpStream>, inner: u16) {
    let Ok(mut plain) = TcpStream::connect(("127.0.0.1", inner)) else {
        return;
    };
    let wait = Some(Duration::from_millis(20));
    if outer.get_mut().set_read_timeout(wait).is_err() || plain.set_read_timeout(wait).is_err() {
        return;
    }
    let mut block = vec![0u8; 1 << 16];
    let mut outer_open = true;
    loop {
        let mut moved = false;
        if outer_open {
            match outer.read(&mut block) {
                Ok(0) => {
                    outer_open = false;
                    let _ = plain.shutdown(Shutdown::Write);
                }
                Ok(n) => {
                    if plain.write_all(&block[..n]).is_err() {
                        break;
                    }
                    moved = true;
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        match plain.read(&mut block) {
            Ok(0) => break,
            Ok(n) => {
                if outer.write_all(&block[..n]).and_then(|()| outer.flush()).is_err() {
                    break;
                }
                moved = true;
            }
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
        if !moved && !outer_open {
            thread::sleep(Duration::from_millis(5));
        }
    }
    let _ = outer.shutdown();
}

/// Where `buffered` holds a whole head (`\r\n\r\n`).
fn head_end(buffered: &[u8]) -> Option<usize> {
    buffered.windows(4).position(|w| w == b"\r\n\r\n")
}

/// The next request's head (without its blank line) from the connection; None at its end.
fn read_head(stream: &mut dyn Read, buffered: &mut Vec<u8>) -> Option<Vec<u8>> {
    loop {
        if let Some(at) = head_end(buffered) {
            let head = buffered[..at].to_vec();
            buffered.drain(..at + 4);
            return Some(head);
        }
        if buffered.len() > 65536 {
            return None;
        }
        let mut block = [0u8; 4096];
        match stream.read(&mut block) {
            Ok(0) | Err(_) => return None,
            Ok(n) => buffered.extend_from_slice(&block[..n]),
        }
    }
}

/// The file a request asks for: in `www` by the last part of its path, under the release paths only.
pub fn release_file(path: &str, www: &Path) -> Option<PathBuf> {
    let name = path.rsplit('/').next().unwrap_or("");
    let file = www.join(name);
    let found = path.starts_with("/KuchiSofts/thoron/releases/")
        && !name.contains(':')
        && file.parent() == Some(www)
        && file.is_file();
    found.then_some(file)
}

/// The SERVE script's server without its TLS: `http.server.ThreadingHTTPServer` on 127.0.0.1 and a free port, its
/// handler answering in HTTP/1.1 with `do_GET` only. A release file is sent (update.json after 4 s, an .exe at
/// about 30 MB a second); anything else gets a 404; each GET is logged with its status.
pub fn serve_files(www: &Path, log: &Path) -> io::Result<http::Server> {
    let handling = http::Handling {
        protocol: http::Protocol::Http11,
        methods: Some(&["GET"]),
        read_body: false,
        ..http::Handling::default()
    };
    let (www, log) = (www.to_path_buf(), log.to_path_buf());
    http::Server::start_handling(0, handling, move |request, reply| {
        let file = release_file(&request.path, &www);
        append_line(
            &log,
            &format!("{} {}", if file.is_some() { 200 } else { 404 }, request.path),
        );
        let Some(file) = file else {
            reply.send_response(404);
            reply.send_header("Content-Length", "0");
            let _ = reply.end_headers();
            return;
        };
        let Ok(data) = fs::read(&file) else {
            reply.abort();
            return;
        };
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        // slower than a loopback, as in the portable check: "checking" and the percentages get time to be seen
        if name == "update.json" {
            py::sleep(4.0);
        }
        reply.send_response(200);
        reply.send_header("Content-Type", "application/octet-stream");
        reply.send_header("Content-Length", &data.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_err() {
            return;
        }
        for chunk in data.chunks(1 << 20) {
            if reply.write(chunk).is_err() {
                return;
            }
            if name.ends_with(".exe") {
                py::sleep(1.0 / 30.0); // about 30 MB a second
            }
        }
    })
}

/// `challenge()`: an NTLM challenge (MS-NLMP 2.2.1.2) for a made-up domain, so that Windows answers with its
/// account; `now` in seconds since 1970, `nonce` the server's 8 random bytes.
pub fn challenge(now: f64, nonce: [u8; 8]) -> Vec<u8> {
    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }
    fn av(id: u16, value: &[u8]) -> Vec<u8> {
        let mut out = id.to_le_bytes().to_vec();
        out.extend_from_slice(&(value.len() as u16).to_le_bytes());
        out.extend_from_slice(value);
        out
    }
    let name = utf16("THORONTEST");
    let stamp = (((now + 11644473600.0) * 10000000.0) as u64).to_le_bytes();
    let mut info = av(2, &name);
    info.extend(av(1, &utf16("PROXY")));
    info.extend(av(4, &utf16("thoron.test")));
    info.extend(av(3, &utf16("proxy.thoron.test")));
    info.extend(av(7, &stamp));
    info.extend(av(0, b""));
    let flags: u32 = 0xE2898205;
    let head: u32 = 56;
    let mut msg = b"NTLMSSP\0".to_vec();
    msg.extend_from_slice(&2u32.to_le_bytes());
    msg.extend_from_slice(&(name.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(name.len() as u16).to_le_bytes());
    msg.extend_from_slice(&head.to_le_bytes());
    msg.extend_from_slice(&flags.to_le_bytes());
    msg.extend_from_slice(&nonce);
    msg.extend_from_slice(&[0u8; 8]);
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(info.len() as u16).to_le_bytes());
    msg.extend_from_slice(&(head + name.len() as u32).to_le_bytes());
    msg.extend_from_slice(&[10, 0, 0x61, 0x4A, 0, 0, 0, 15]);
    msg.extend_from_slice(&name);
    msg.extend_from_slice(&info);
    msg
}

/// `proxy_note()`: what happened, never what was in it: an NTLM answer holds the account's name and a hash of its
/// password.
fn proxy_note(log: &Path, text: &str) {
    append_line(log, &format!("{} {text}", clock()));
}

/// `base64.b64decode(text)`: characters outside the alphabet are left out; wrong padding is an error.
fn b64decode(text: &str) -> Option<Vec<u8>> {
    let kept: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
        .collect();
    base64::engine::general_purpose::STANDARD.decode(kept).ok()
}

/// `Proxy.handle()`: CONNECT github.com:443 only, and only after an NTLM sign-in on the same connection; then the
/// connection is a tunnel to the stand-in on `upstream` until it ends or 120 s pass without a byte.
pub fn proxy_connection(mut conn: TcpStream, upstream: u16, log: &Path) {
    let _ = conn.set_read_timeout(Some(Duration::from_secs(60)));
    let mut buffered: Vec<u8> = Vec::new();
    loop {
        let Some(head) = read_head(&mut conn, &mut buffered) else {
            return;
        };
        let head: String = head.iter().map(|&b| b as char).collect();
        let lines: Vec<&str> = head.split("\r\n").collect();
        let parts = py::split(lines[0]);
        if parts.len() != 3 || parts[0] != "CONNECT" || parts[1] != "github.com:443" {
            let shown: Vec<String> = parts.iter().take(2).map(|p| p.to_string()).collect();
            proxy_note(log, &format!("refused {}", thoron_common::python::list(&shown)));
            let _ = conn.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
            return;
        }
        let auth = lines[1..]
            .iter()
            .find(|l| l.to_ascii_lowercase().starts_with("proxy-authorization:"))
            .and_then(|l| l.split_once(':'))
            .map(|(_, v)| py::strip(v).to_string())
            .unwrap_or_default();
        if !auth.starts_with("NTLM ") {
            proxy_note(log, "asked for an NTLM sign-in");
            let _ = conn.write_all(
                b"HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM\r\n\
                  Content-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n",
            );
            continue;
        }
        let Some(message) = b64decode(&auth[5..]) else {
            return;
        };
        let kind = if message.starts_with(b"NTLMSSP\0") {
            match message.get(8..12) {
                Some(bytes) => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                None => return,
            }
        } else {
            0
        };
        proxy_note(log, &format!("NTLM message {kind}"));
        if kind == 1 {
            let mut nonce = [0u8; 8];
            let _ = files::urandom(&mut nonce);
            let encoded = base64::engine::general_purpose::STANDARD.encode(challenge(py::time(), nonce));
            let reply = format!(
                "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: NTLM {encoded}\r\n\
                 Content-Length: 0\r\nProxy-Connection: keep-alive\r\n\r\n"
            );
            let _ = conn.write_all(reply.as_bytes());
            continue;
        }
        if kind != 3 {
            let _ = conn.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n");
            return;
        }
        break;
    }
    proxy_note(log, "tunnel to github.com:443");
    let Ok(mut far) = TcpStream::connect(("127.0.0.1", upstream)) else {
        return;
    };
    if conn.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").is_err() {
        return;
    }
    if !buffered.is_empty() && far.write_all(&buffered).is_err() {
        return;
    }
    tunnel(conn, far, Duration::from_secs(120));
}

/// Bytes both ways between two connections until one ends or `idle` passes without a byte either way.
fn tunnel(a: TcpStream, b: TcpStream, idle: Duration) {
    let last = Arc::new(Mutex::new(Instant::now()));
    let stop = Arc::new(AtomicBool::new(false));
    let pump = move |mut from: TcpStream, mut to: TcpStream, last: Arc<Mutex<Instant>>, stop: Arc<AtomicBool>| {
        let _ = from.set_read_timeout(Some(Duration::from_secs(1)));
        let mut block = vec![0u8; 65536];
        while !stop.load(Ordering::SeqCst) {
            match from.read(&mut block) {
                Ok(0) => break,
                Ok(n) => {
                    if to.write_all(&block[..n]).is_err() {
                        break;
                    }
                    if let Ok(mut at) = last.lock() {
                        *at = Instant::now();
                    }
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if last.lock().map(|at| at.elapsed() >= idle).unwrap_or(true) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        stop.store(true, Ordering::SeqCst);
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    };
    let (Ok(a2), Ok(b2)) = (a.try_clone(), b.try_clone()) else {
        return;
    };
    let (last2, stop2) = (last.clone(), stop.clone());
    let other = thread::spawn(move || pump(b2, a2, last2, stop2));
    pump(a, b, last, stop);
    let _ = other.join();
}

/// `drive <update|after|close> <port> <file>`: the browser's About page through DevTools, with real socket time
/// limits (PowerShell's own sockets hung there twice); `update` waits for the relaunch request, `after` for "up to
/// date", `close` ends the browser as from its menu. Each writes what it saw to the JSON file it is given.
pub fn drive_main(args: &[String]) -> u8 {
    let (Some(what), Some(port), Some(file)) = (args.first(), args.get(1).and_then(|p| py::int(p)), args.get(2)) else {
        eprintln!("usage: {INSIDE_PROGRAM} drive <update|after|close> <port> <file>");
        return 2;
    };
    let read = match files::read_text(Path::new(&format!("{SANDBOX_INSIDE}\\in\\read_status.js"))) {
        Ok(read) => read,
        Err(e) => {
            eprintln!("OSError: {}", thoron_qa::error::os_text(&e));
            return 1;
        }
    };
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let mut drive = Drive {
        port: port as u16,
        read,
        app: PathBuf::from(home).join("AppData/Local/Thoron/Application"),
        out: PathBuf::from(file),
        trace: out_file("trace.txt"),
        found: Map::new(),
    };
    drive.run(what);
    0
}

/// What `drive` reads and keeps.
pub struct Drive {
    pub port: u16,
    /// The script that reads the update line (read_status.js).
    pub read: String,
    /// Thoron's Application folder.
    pub app: PathBuf,
    /// The JSON file of what it saw.
    pub out: PathBuf,
    /// The trace of the run.
    pub trace: PathBuf,
    pub found: Map<String, Value>,
}

fn list_of<'a>(found: &'a mut Map<String, Value>, key: &str) -> &'a mut Vec<Value> {
    let entry = found.entry(key.to_string()).or_insert_with(|| json!([]));
    if !entry.is_array() {
        *entry = json!([]);
    }
    entry.as_array_mut().expect("an array")
}

fn kind_and_text(e: &Error) -> String {
    format!("{}: {e}", shared::type_name(e))
}

/// `tab["webSocketDebuggerUrl"]`.
fn socket_url(target: &Value) -> Result<String> {
    target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))
}

impl Drive {
    /// The whole drive: what it saw is saved at the end, whatever happened.
    pub fn run(&mut self, what: &str) {
        self.found = Map::new();
        for key in ["texts", "beats", "errors"] {
            self.found.insert(key.into(), json!([]));
        }
        let done = match what {
            "update" => self.open_about().map(|()| {
                let last = self.wait(900.0, &|t| t.to_lowercase().contains("relaunch"));
                self.found.insert("last".into(), json!(last));
            }),
            "after" => self.open_about().map(|()| {
                let last = self.wait(90.0, &|t| t.to_lowercase().contains("up to date"));
                self.found.insert("last".into(), json!(last));
            }),
            "close" => self.close(),
            _ => Ok(()),
        };
        if let Err(e) = done {
            let text = format!("{what}: {}", kind_and_text(&e));
            list_of(&mut self.found, "errors").push(json!(text));
        }
        self.save();
    }

    fn save(&self) {
        let _ = files::write_text(&self.out, &py::dumps_indent(&Value::Object(self.found.clone()), 1));
    }

    fn trace(&self, text: &str) {
        append_line(&self.trace, &format!("{} drive: {text}", clock()));
    }

    fn targets(&self) -> Result<Vec<Value>> {
        let all = http::get_json(&format!("http://127.0.0.1:{}/json/list", self.port), 10.0)?;
        Ok(all
            .as_array()
            .map(|all| {
                all.iter()
                    .filter(|t| t.get("type").is_some_and(|k| k == "page"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }

    fn settings_tab(&self) -> Result<Option<Value>> {
        Ok(self.targets()?.into_iter().find(|t| {
            t.get("url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .starts_with("chrome://settings")
        }))
    }

    /// The update line as the page shows it ("" when it is not shown).
    fn line(&mut self) -> Result<String> {
        let Some(tab) = self.settings_tab()? else {
            return Ok(String::new());
        };
        let mut ws = WebSocket::with_timeout(&socket_url(&tab)?, 20.0)?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": self.read, "returnByValue": true}),
        );
        ws.close();
        let reply = reply?;
        let result = reply.get("result").ok_or_else(|| Error::key("result"))?;
        let value = match result.get("value") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(v) if py::truthy(v) => {
                return Err(Error::Value("the JSON object must be str, bytes or bytearray".into()))
            }
            _ => "{}".to_string(),
        };
        let status = py::loads(&value)?;
        let shown = py::truthy_of(status.get("shown"));
        let errors = list_of(&mut self.found, "errors");
        if !shown && errors.len() < 3 {
            errors.push(json!(format!("line not shown: {}", first_chars(&value, 300))));
        }
        Ok(if shown {
            status.get("text").map(py::str).unwrap_or_default()
        } else {
            String::new()
        })
    }

    fn open_about(&mut self) -> Result<()> {
        let targets = self.targets()?;
        let tab = targets
            .first()
            .ok_or_else(|| Error::Index("list index out of range".into()))?;
        let mut ws = WebSocket::with_timeout(&socket_url(tab)?, 20.0)?;
        let done = ws.call("Page.navigate", json!({"url": "chrome://settings/help"}));
        ws.close();
        done?;
        py::sleep(0.5);
        Ok(())
    }

    /// The line read until `done` says so or `seconds` have passed: the last line, or "".
    fn wait(&mut self, seconds: f64, done: &dyn Fn(&str) -> bool) -> String {
        let end = py::time() + seconds;
        let mut beat = 0.0;
        while py::time() < end {
            let text = match self.line() {
                Ok(text) => text,
                // a page that is reloading or a browser that is restarting
                Err(e) => {
                    let errors = list_of(&mut self.found, "errors");
                    if errors.len() < 10 {
                        errors.push(json!(kind_and_text(&e)));
                    }
                    String::new()
                }
            };
            let texts = list_of(&mut self.found, "texts");
            if !text.is_empty() && texts.last().is_none_or(|last| last != &json!(text)) {
                texts.push(json!(text));
                self.trace(&format!("line: {text}"));
                self.save();
            }
            if py::time() >= beat {
                let mut folders: Vec<String> = fs::read_dir(&self.app)
                    .map(|entries| {
                        entries
                            .flatten()
                            .filter(|e| e.path().is_dir())
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                folders.sort();
                let new_exe = self.app.join("new_thoron.exe").is_file();
                let at = clock();
                list_of(&mut self.found, "beats").push(json!({
                    "at": at, "line": text, "folders": folders, "new_exe": new_exe
                }));
                self.save();
                beat = py::time() + 30.0;
            }
            if !text.is_empty() && done(&text) {
                return text;
            }
            py::sleep(0.7);
        }
        String::new()
    }

    fn close(&mut self) -> Result<()> {
        let version = http::get_json(&format!("http://127.0.0.1:{}/json/version", self.port), 10.0)?;
        let mut ws = WebSocket::with_timeout(&socket_url(&version)?, 20.0)?;
        if let Err(e) = ws.call("Browser.close", json!({})) {
            let text = format!("close: {}", kind_and_text(&e));
            list_of(&mut self.found, "errors").push(json!(text));
        }
        Ok(())
    }
}
