// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_portable_passphrase_check.py: a portable copy locked with a passphrase on this PC, opened on
//! another PC, Windows Sandbox (ROADMAP P4.9, P3.12). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-portable-passphrase-check`.
//!
//! The portable package is made with thoron-release's library (`portable::build`), where the Python check ran
//! tools/release/portable.py.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::portable_passphrase_check::{CookieServer, Session, KEY_FILE, PAGE_URL, PASSPHRASE};
use thoron_qa::process::Process;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb};

use crate::sandbox_portable_traces::make_package;
use crate::shared;

/// The docstring: the help of the command.
pub const DOC: &str = r#"A portable copy locked with a passphrase on this PC, opened on another PC (ROADMAP P4.9, P3.12). Windows only.

P4.9 is done when its round trip passes: encrypt, move to a "new PC" with a fresh system key store, decrypt.
Windows Sandbox is that PC: a clean Windows with its own machine identity and its own DPAPI keys, gone when it
closes, networking off. The steps:

    here      the portable package of the build is made and unpacked; started through its launcher, a page sets a
              cookie (which the profile key encrypts), Settings gets a home page and startup pages (settings
              Chromium protects with a signature), and chrome://thoron-portable locks the copy with "Remember this
              PC" ticked; the browser is closed as a person closes it
    asked     in the Sandbox the copy asks for its passphrase: this PC's remembered lock does not open there
    cookie    after the passphrase, the cookie is sent to a page in the Sandbox: the profile key opened on the
              new PC
    settings  the home page and the startup pages are still the ones set here, and no settings were reset

    py -3 -I tools/qa/sandbox_portable_passphrase_check.py --chrome-bin <release>\Chrome-bin
        --launcher <out>\thoron_launcher.exe --updater <out>\thoron_update.exe --work <scratch>
Exit status 0 only when every step passes.
"#;

/// The home page set here.
pub const HOME: &str = r#"https://example.com/thoron-home"#;
/// The startup pages set here.
pub const STARTUP: [&str; 2] = [
    r#"https://example.com/thoron-start-1"#,
    r#"https://example.com/thoron-start-2"#,
];
/// The port of the page in the Sandbox that shows the cookie it gets.
pub const SANDBOX_PORT: u16 = 8123;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r##"$ErrorActionPreference = 'Continue'
$in = 'C:\ThoronTest\in'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { $r.reached = $text; Save }
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class Win {
  public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc proc, IntPtr lparam);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr w, IntPtr l);
  // The unlock window of one of the processes `pids`: a dialog with the passphrase field (102).
  public static IntPtr Unlock(uint[] pids) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((h, l) => {
      uint pid; GetWindowThreadProcessId(h, out pid);
      var name = new StringBuilder(64); GetClassName(h, name, 64);
      if (Array.IndexOf(pids, pid) >= 0 && IsWindowVisible(h) && name.ToString() == "#32770" &&
          GetDlgItem(h, 102) != IntPtr.Zero) { found = h; return false; }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
'@
try {
  $settings = Get-Content -Raw -Encoding utf8 (Join-Path $in 'expect.json') | ConvertFrom-Json
  $copy = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'ThoronPortable'
  Trace 'copy'
  Copy-Item -Recurse (Join-Path $in 'ThoronPortable') $copy
  $data = Join-Path $copy 'User Data'
  # a port file left by the start on the other PC says nothing about this one
  Remove-Item (Join-Path $data 'DevToolsActivePort') -Force -ErrorAction SilentlyContinue
  # a page here that writes down the cookies it gets
  $listener = Start-Process powershell.exe -PassThru -WindowStyle Hidden -ArgumentList '-NoProfile', '-Command', @"
`$l = [System.Net.HttpListener]::new(); `$l.Prefixes.Add('http://127.0.0.1:$($settings.port)/'); `$l.Start()
while (`$true) { `$c = `$l.GetContext(); Set-Content -Encoding utf8 '$out\cookie.txt' ([string]`$c.Request.Headers['Cookie'])
  `$b = [Text.Encoding]::UTF8.GetBytes('seen'); `$c.Response.OutputStream.Write(`$b, 0, `$b.Length); `$c.Response.Close() }
"@
  Start-Sleep -Seconds 3
  Trace 'start'
  Start-Process (Join-Path $copy 'Thoron.exe') -ArgumentList '--headless=new', '--no-first-run',
      '--no-default-browser-check', '--remote-debugging-address=127.0.0.1', '--remote-debugging-port=0', 'about:blank'
  $window = [IntPtr]::Zero
  $end = (Get-Date).AddSeconds(90)
  while ($window -eq [IntPtr]::Zero -and (Get-Date) -lt $end -and -not (Test-Path (Join-Path $data 'DevToolsActivePort'))) {
    $pids = [uint32[]]@(Get-Process thoron -ErrorAction SilentlyContinue | ForEach-Object { [uint32]$_.Id })
    if ($pids.Count) { $window = [Win]::Unlock($pids) }
    Start-Sleep -Milliseconds 300
  }
  $r.asked = $window -ne [IntPtr]::Zero
  if ($r.asked) {
    Trace 'unlock'
    [void][Win]::SendMessage([Win]::GetDlgItem($window, 102), 0x000C, [IntPtr]::Zero, $settings.passphrase)
    [void][Win]::PostMessage($window, 0x0111, [IntPtr]1, [Win]::GetDlgItem($window, 1))
  }
  $end = (Get-Date).AddSeconds(90)
  while (-not (Test-Path (Join-Path $data 'DevToolsActivePort')) -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 500 }
  $r.started = Test-Path (Join-Path $data 'DevToolsActivePort')
  if ($r.started) {
    Trace 'cookie'
    Start-Sleep -Seconds 3
    $port = (Get-Content (Join-Path $data 'DevToolsActivePort') | Select-Object -First 1).Trim()
    $page = [uri]::EscapeDataString("http://127.0.0.1:$($settings.port)/get")
    Invoke-WebRequest -UseBasicParsing -Method Put "http://127.0.0.1:$port/json/new?$page" | Out-Null
    $end = (Get-Date).AddSeconds(30)
    while (-not (Test-Path "$out\cookie.txt") -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 500 }
    $r.cookie = if (Test-Path "$out\cookie.txt") { (Get-Content -Raw -Encoding utf8 "$out\cookie.txt").Trim() } else { '' }
    Trace 'settings'
    # the profile writes its settings a few seconds after a change (a reset is one)
    Start-Sleep -Seconds 20
    foreach ($name in 'Preferences', 'Secure Preferences') {
      $file = Join-Path $data "Default\$name"
      if (Test-Path $file) { Copy-Item $file (Join-Path $out (($name -replace ' ', '-') + '.json')) }
    }
  }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Stop-Process -Id $listener.Id -Force -ErrorAction SilentlyContinue
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
"##;

const SET_PREF: &str = r#"new Promise((ok) => chrome.settingsPrivate.setPref({name}, {value}, '', () => ok(1)))"#;

/// A text as `json.dumps` writes it.
fn dumps(value: Value) -> String {
    py::dumps(&value)
}

/// The last `n` characters of a text (`text[-n:]`).
fn last(text: &str, n: usize) -> String {
    crate::sandbox_portable_traces::tail(text, n)
}

/// Starts the unpacked package through its launcher, sets the cookie and the settings, locks the copy with
/// "Remember this PC", and closes it. Returns its problems and the cookie's value.
pub fn lock_here(package: &Path, cookies: &CookieServer) -> Result<(Vec<String>, String)> {
    let user_data = package.join("User Data");
    let launcher = package.join("Thoron.exe");
    let mut problems = Vec::new();
    let _ = fs::remove_file(user_data.join("DevToolsActivePort"));
    let proc = Process::spawn(
        Command::new(&launcher)
            .args([
                "--headless=new",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0",
                "about:blank",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )?;
    let mut session = Session::new(proc, &user_data)?;
    let mut steps = || -> Result<()> {
        session.body(&cookies.url("/set"))?;
        session.go("chrome://settings/", 4.0)?;
        let prefs = [
            ("homepage", json!(HOME)),
            ("homepage_is_newtabpage", json!(false)),
            ("browser.show_home_button", json!(true)),
            ("session.restore_on_startup", json!(4)),
            ("session.startup_urls", json!(STARTUP)),
        ];
        for (name, value) in prefs {
            session.run(
                &SET_PREF
                    .replace("{name}", &dumps(json!(name)))
                    .replace("{value}", &dumps(value)),
            )?;
        }
        session.go(PAGE_URL, 3.0)?;
        let passphrase = dumps(json!(PASSPHRASE));
        session.page(&format!(
            "document.getElementById('pass').value = {passphrase};
                         document.getElementById('repeat').value = {passphrase};
                         document.getElementById('with-recovery').checked = true;
                         document.getElementById('remember').checked = true;
                         document.getElementById('next').click();"
        ))?;
        py::sleep(1.5);
        let recovery = session.run("document.getElementById('recovery-key').textContent")?;
        let recovery = if py::truthy(&recovery) {
            py::str(&recovery)
        } else {
            String::new()
        };
        session.page(&format!(
            "document.getElementById('last-group').value = {};
                         document.getElementById('lock').click();",
            dumps(json!(last(&recovery, 4)))
        ))?;
        let said = session.wait_text("message", "locked with your passphrase", 90.0)?;
        if !said.contains("locked") {
            problems.push(format!("here: the page said {}", thoron_common::python::repr(&said)));
        }
        Ok(())
    };
    let done = steps();
    // finally: the browser closed; an error there is the one Python raises
    session.close()?;
    done?;
    if !user_data.join(KEY_FILE).is_file() {
        problems.push("here: no key file".into());
    }
    Ok((problems, cookies.value.clone()))
}

fn field<'a>(object: Option<&'a Value>, key: &str) -> Option<&'a Value> {
    object
        .filter(|o| py::truthy(o))
        .and_then(|o| o.as_object())
        .and_then(|o| o.get(key))
}

/// The home page and startup pages set here are still there in the Sandbox, and nothing was reset.
pub fn settings_problems(out: &Path) -> Result<Vec<String>> {
    let mut merged: Map<String, Value> = Map::new();
    for name in ["Preferences.json", "Secure-Preferences.json"] {
        let path = out.join(name);
        if !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path)?;
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        let text = String::from_utf8(body.to_vec()).map_err(|e| thoron_qa::Error::Value(e.to_string()))?;
        let Value::Object(data) = py::loads(&files::universal_newlines(&text))? else {
            continue;
        };
        for (key, value) in data {
            match (value, merged.get_mut(&key)) {
                (Value::Object(value), Some(Value::Object(old))) => {
                    // {**merged[key], **value}
                    for (k, v) in value {
                        old.insert(k, v);
                    }
                }
                (value, None) => {
                    merged.insert(key, value);
                }
                // setdefault: the first file's value stays
                (_, Some(_)) => {}
            }
        }
    }
    if merged.is_empty() {
        return Ok(vec![
            "settings: the profile's settings were not saved in the Sandbox".into()
        ]);
    }
    let mut problems = Vec::new();
    if !py::eq_of(merged.get("homepage"), &json!(HOME)) {
        problems.push(format!(
            "settings: the home page is {}, not the one set",
            py::repr_of(merged.get("homepage"))
        ));
    }
    let urls = field(merged.get("session"), "startup_urls");
    if !py::eq_of(urls, &json!(STARTUP)) {
        problems.push(format!("settings: the startup pages are {}", py::repr_of(urls)));
    }
    if py::truthy_of(field(merged.get("prefs"), "preference_reset_time")) {
        problems.push("settings: Thoron reset protected settings on the new PC".into());
    }
    Ok(problems)
}

/// `shutil.copytree(source, dest, ignore=shutil.ignore_patterns(*ignore))`: a new folder with the same files and
/// folders (links followed), without the names `ignore` lists, at any depth (without regard to case on Windows).
pub fn copytree_ignoring(source: &Path, dest: &Path, ignore: &[&str]) -> Result<()> {
    let left_out = |n: &str| {
        ignore.iter().any(|name| {
            if cfg!(windows) {
                n.eq_ignore_ascii_case(name)
            } else {
                n == *name
            }
        })
    };
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        if left_out(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if fs::metadata(&from)?.is_dir() {
            copytree_ignoring(&from, &to, ignore)?;
        } else {
            files::copy2(&from, &to)?;
        }
    }
    let times = fs::FileTimes::new().set_modified(fs::metadata(source)?.modified()?);
    // copystat of a folder; a system that cannot set a folder's times keeps the copy as it is
    let _ = fs::File::open(dest).and_then(|f| f.set_times(times));
    Ok(())
}

/// The whole check: the copy locked here, then opened in the Sandbox. Each step's verdict printed as it is
/// known; the problems.
pub fn run(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    timeout: f64,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("in"))?;
    fs::create_dir(work.join("out"))?;
    if let Err(why) = make_package(chrome_bin, launcher, updater, &work.join("dist"), false) {
        return Ok(vec![why]);
    }
    let package = work.join("dist").join("ThoronPortable");
    let mut cookies = CookieServer::start()?;
    let locked = lock_here(&package, &cookies);
    cookies.close();
    let (mut problems, value) = locked?;
    let _ = writeln!(
        out,
        "{}  here: locked with this PC remembered",
        if problems.is_empty() { "PASS" } else { "FAIL" }
    );
    if !problems.is_empty() {
        return Ok(problems);
    }
    copytree_ignoring(
        &package,
        &work.join("in").join("ThoronPortable"),
        &["DevToolsActivePort"],
    )?;
    fs::write(
        work.join("in").join("expect.json"),
        dumps(json!({"passphrase": PASSPHRASE, "port": SANDBOX_PORT})),
    )?;
    shared::write_script(&work.join("in").join("run.ps1"), RUN)?;
    let config = work.join("thoron-portable-passphrase.wsb");
    fs::write(&config, wsb(work))?;
    shared::start(&config)?;
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    if !py::truthy_of(found.get("done")) {
        let reached = found.get("reached").map(py::str).unwrap_or_else(|| "nothing".into());
        return Ok(vec![format!(
            "the Sandbox run did not end; it got as far as: {reached}"
        )]);
    }
    if py::truthy_of(found.get("error")) {
        return Ok(vec![format!(
            "the Sandbox run failed: {}",
            py::str_of(found.get("error"))
        )]);
    }
    let cookie = found
        .get("cookie")
        .filter(|c| py::truthy(c))
        .map(py::str)
        .unwrap_or_default();
    let steps = [
        (
            "asked",
            if py::truthy_of(found.get("asked")) {
                Vec::new()
            } else {
                vec!["asked: the copy opened on the new PC without its passphrase".to_string()]
            },
        ),
        (
            "cookie",
            if cookie.contains(&format!("thoronportable={value}")) {
                Vec::new()
            } else {
                vec![format!("cookie: the new PC sent {}", py::repr_of(found.get("cookie")))]
            },
        ),
        ("settings", settings_problems(&work.join("out"))?),
    ];
    for (name, found_problems) in steps {
        let _ = writeln!(
            out,
            "{}  {name}",
            if found_problems.is_empty() { "PASS" } else { "FAIL" }
        );
        problems.extend(found_problems);
    }
    Ok(problems)
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-portable-passphrase-check";
    let help = shared::doc(DOC, "sandbox_portable_passphrase_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let problems = match run(
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work"),
        a.float("--timeout").unwrap_or(900.0),
        out,
    ) {
        Ok(problems) => problems,
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            return 1;
        }
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "SANDBOX PORTABLE PASSPHRASE: PASSED");
        0
    } else {
        let _ = writeln!(
            out,
            "SANDBOX PORTABLE PASSPHRASE: FAILED ({} problem(s))",
            problems.len()
        );
        1
    }
}
