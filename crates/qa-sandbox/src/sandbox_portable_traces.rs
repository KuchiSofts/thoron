// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_portable_traces.py: what a portable copy leaves on a PC that never had Thoron, measured in
//! Windows Sandbox (ROADMAP P3.10, P3.12). Its whole description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-portable-traces`.
//!
//! The portable package is made with thoron-release's library (`portable::build`), where the Python check ran
//! tools/release/portable.py.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb, Results};
use thoron_release::portable;

use crate::shared;

/// The docstring: the help of the command.
pub const DOC: &str = r#"What a portable copy leaves on a PC that never had Thoron (ROADMAP P3.10, P3.12). Windows only.

docs/release/PORTABLE.md lists what a portable copy writes outside its folder, measured on a PC that has an
installed Thoron, where the check cannot tell the portable copy's writes from the installed one's. Windows
Sandbox is a PC that never had Thoron (a clean Windows, gone when it closes; networking off). In it the
portable package is unpacked to a folder, and before and after two starts of its launcher (each with a
window, closed the way a person closes it, the second one after the folder was moved) this is written down:

    registry      every key and value under HKEY_CURRENT_USER (reg export)
    tasks         the scheduled tasks
    folders       the names under %LOCALAPPDATA%, %APPDATA% and %TEMP%, two levels deep

The two snapshots are compared here: what is new or changed after the starts is the portable copy's trace.

    py -3 -I tools/qa/sandbox_portable_traces.py --chrome-bin <Chrome-bin> --launcher <out>\thoron_launcher.exe
        --updater <out>\thoron_update.exe --work <scratch> [--md <report.md>]
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Snapshot($name) {
  reg.exe export HKCU (Join-Path $out "$name-hkcu.reg") /y | Out-Null
  schtasks.exe /query /fo csv /nh 2>$null | Set-Content -Encoding utf8 (Join-Path $out "$name-tasks.csv")
  $names = foreach ($root in @($env:LOCALAPPDATA, $env:APPDATA, $env:TEMP)) {
    Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
      $_.FullName
      if ($_.PSIsContainer) { Get-ChildItem $_.FullName -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName } }
    }
  }
  $names | Sort-Object | Set-Content -Encoding utf8 (Join-Path $out "$name-folders.txt")
}
function StartAndClose($launcher) {
  Start-Process $launcher -ArgumentList '--no-first-run', 'about:blank' | Out-Null
  Start-Sleep -Seconds 25
  $r["windows_$($r.Count)"] = @(Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 }).Count
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { [void]$_.CloseMainWindow() }
  $end = (Get-Date).AddSeconds(30)
  while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
}
try {
  $folder = Join-Path ([Environment]::GetFolderPath('MyDocuments')) 'Portable test'
  New-Item -ItemType Directory -Force $folder | Out-Null
  Trace 'unpack'
  Expand-Archive -Path (Get-ChildItem 'C:\ThoronTest\in' -Filter '*.zip' | Select-Object -First 1).FullName -DestinationPath $folder
  $r.unpacked = Test-Path (Join-Path $folder 'ThoronPortable\Thoron.exe')
  Trace 'before'
  Snapshot 'before'
  Trace 'start 1'
  StartAndClose (Join-Path $folder 'ThoronPortable\Thoron.exe')
  $moved = Join-Path ([Environment]::GetFolderPath('Desktop')) 'Thoron moved'
  Move-Item (Join-Path $folder 'ThoronPortable') $moved
  Trace 'start 2 after the move'
  StartAndClose (Join-Path $moved 'Thoron.exe')
  $r.profile = Test-Path (Join-Path $moved 'User Data\Local State')
  Trace 'after'
  Snapshot 'after'
} catch {
  $r.error = "$_"
}
$r.done = $true
$r | ConvertTo-Json | Set-Content -Encoding utf8 (Join-Path $out 'results.json')
Trace 'done'
Stop-Computer -Force
"#;

static KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(.+)\]$").expect("a valid pattern"));

/// What Windows changes under HKCU by itself while a program runs (what Explorer and the shell record about
/// programs, window places, the notification area): Windows' own record, not Thoron's.
pub static WINDOWS_OWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\\Software\\Microsoft\\Windows\\(CurrentVersion\\(Explorer|Search|Notifications|CloudStore|Shell Extensions|Internet Settings|ContentDeliveryManager|PushNotifications|FileAssociations|Store|BackgroundAccessApplications|CapabilityAccessManager)|Shell(NoRoam)?|Winlogon)|\\Software\\Classes\\Local Settings|\\Software\\Microsoft\\(Windows NT|InputPersonalization|Input|CTF|IdentityCRL|Office|OneDrive|Edge|EdgeUpdate|Speech_OneCore)|\\System\\GameConfigStore"#).expect("a valid pattern")
});

static USER_FOLDER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^C:\\Users\\[^\\]+").expect("a valid pattern")); // privacy-check: allow (it hides them)

/// A `reg export` file read: {key: {value name: data}}.
pub type Entries = BTreeMap<String, BTreeMap<String, String>>;

/// What the run left, by kind.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Traces {
    pub registry: Vec<String>,
    pub registry_windows_own: Vec<String>,
    pub tasks: Vec<String>,
    pub folders: Vec<String>,
}

/// A `reg export` file as {key: {value name: data}} (a value's data may span lines ending in a backslash).
pub fn reg_entries(text: &str) -> Entries {
    let mut keys = Entries::new();
    let mut current: Option<String> = None;
    let mut pending = String::new();
    for raw in py::splitlines(text) {
        let line = if pending.is_empty() {
            py::rstrip(raw).to_string()
        } else {
            format!("{pending}{}", py::strip(raw))
        };
        if line.ends_with('\\') && current.is_some() && !KEY.is_match(&line) {
            pending = line[..line.len() - 1].to_string();
            continue;
        }
        pending.clear();
        if let Some(found) = KEY.captures(&line) {
            let key = found[1].to_string();
            keys.entry(key.clone()).or_default();
            current = Some(key);
        } else if let Some(key) = &current {
            if let Some((name, data)) = line.split_once('=') {
                keys.entry(key.clone())
                    .or_default()
                    .insert(name.to_string(), data.to_string());
            }
        }
    }
    keys
}

/// The keys and values that are new or changed in `after`.
pub fn reg_changes(before: &Entries, after: &Entries) -> Vec<String> {
    let mut out = Vec::new();
    for (key, values) in after {
        let Some(old) = before.get(key) else {
            let count = if values.is_empty() {
                String::new()
            } else {
                format!(" ({} value(s))", values.len())
            };
            out.push(format!("new key {key}{count}"));
            continue;
        };
        for (name, data) in values {
            match old.get(name) {
                None => out.push(format!("new value {key} {name}")),
                Some(was) if was != data => out.push(format!("changed value {key} {name}")),
                Some(_) => {}
            }
        }
    }
    out
}

/// The lines of `after` that `before` does not have, sorted.
pub fn line_changes(before: &str, after: &str) -> Vec<String> {
    let old: BTreeSet<&str> = py::splitlines(before).into_iter().collect();
    let new: BTreeSet<&str> = py::splitlines(after).into_iter().collect();
    new.difference(&old)
        .filter(|line| !py::strip(line).is_empty())
        .map(|line| line.to_string())
        .collect()
}

/// New scheduled tasks, by name (a task's line also holds its next run time, which Windows changes).
pub fn task_changes(before: &str, after: &str) -> Vec<String> {
    let name = |text: &str| -> BTreeSet<String> {
        py::splitlines(text)
            .into_iter()
            .filter(|line| !py::strip(line).is_empty())
            .map(|line| line.split("\",\"").next().unwrap_or("").trim_matches('"').to_string())
            .collect()
    };
    name(after).difference(&name(before)).cloned().collect()
}

/// `bytes.decode("utf-16", errors="replace")`: the byte order its BOM says (little-endian without one).
fn utf16(bytes: &[u8]) -> String {
    let (big, body) = match bytes {
        [0xff, 0xfe, rest @ ..] => (false, rest),
        [0xfe, 0xff, rest @ ..] => (true, rest),
        _ => (false, bytes),
    };
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|pair| {
            if big {
                u16::from_be_bytes([pair[0], pair[1]])
            } else {
                u16::from_le_bytes([pair[0], pair[1]])
            }
        })
        .collect();
    let mut text = String::from_utf16_lossy(&units);
    if body.len() % 2 == 1 {
        text.push('\u{fffd}');
    }
    text
}

/// A snapshot file of the run as Python reads it: UTF-16 for a registry export, UTF-8 (with or without its BOM)
/// for the rest; empty when it is not there.
fn read(out: &Path, name: &str) -> String {
    let path = out.join(name);
    if !path.is_file() {
        return String::new();
    }
    let bytes = fs::read(&path).unwrap_or_default();
    let text = if name.ends_with(".reg") {
        utf16(&bytes)
    } else {
        let body = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        String::from_utf8_lossy(body).into_owned()
    };
    files::universal_newlines(&text)
}

/// The two snapshots in `out` compared: what is new or changed after the starts.
pub fn traces(out: &Path) -> Traces {
    let registry = reg_changes(
        &reg_entries(&read(out, "before-hkcu.reg")),
        &reg_entries(&read(out, "after-hkcu.reg")),
    );
    let (own, thorons): (Vec<String>, Vec<String>) = registry.into_iter().partition(|c| WINDOWS_OWN.is_match(c));
    Traces {
        registry: thorons,
        registry_windows_own: own,
        tasks: task_changes(&read(out, "before-tasks.csv"), &read(out, "after-tasks.csv")),
        folders: line_changes(&read(out, "before-folders.txt"), &read(out, "after-folders.txt"))
            .iter()
            .map(|f| USER_FOLDER.replace(f, "%USERPROFILE%").into_owned())
            .collect(),
    }
}

/// What the run left, as the report says it.
pub fn report(found: &Traces) -> String {
    let mut lines = vec![
        "What a portable copy left on a PC that never had Thoron (two starts, the second after a move):".to_string(),
        String::new(),
    ];
    for (list, title) in [
        (&found.registry, "Registry under HKEY_CURRENT_USER"),
        (&found.tasks, "Scheduled tasks"),
        (&found.folders, "Names in %LOCALAPPDATA%, %APPDATA% and %TEMP%"),
    ] {
        lines.push(format!("{title}: {}", if list.is_empty() { "none" } else { "" }));
        lines.extend(list.iter().map(|c| format!("- {c}")));
    }
    lines.push(format!(
        "(Windows' own records of the run left aside: {} registry change(s) under Explorer, the shell and the like.)",
        found.registry_windows_own.len()
    ));
    lines.join("\n") + "\n"
}

/// The last `n` characters of a text (`text[-n:]`).
pub fn tail(text: &str, n: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(n)).collect()
}

/// The portable package made in `dist` from a build's Chrome-bin folder, its launcher and its updater, as
/// `tools/release/portable.py build ... --variant win-x64-avx2` made it (`--no-zip` when not `zipped`); when it
/// cannot be made, the check's words for it with what that program printed (nothing on stdout, `portable: <why>`
/// on stderr), each cut to its last 300 characters.
pub fn make_package(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    dist: &Path,
    zipped: bool,
) -> std::result::Result<portable::Made, String> {
    portable::build(
        chrome_bin,
        dist,
        "win-x64-avx2",
        launcher,
        updater,
        portable::EPOCH,
        zipped,
    )
    .map_err(|e| {
        format!(
            "the portable package could not be made: {} {}",
            tail("", 300),
            tail(
                &format!(
                    "portable: {e}
"
                ),
                300
            )
        )
    })
}

/// The Sandbox run: the portable package made and put in, the Sandbox started, its findings read until it is done
/// or `timeout` seconds have passed, then the Sandbox closed and the snapshots compared.
pub fn run(chrome_bin: &Path, launcher: &Path, updater: &Path, work: &Path, timeout: f64) -> Result<(Results, Traces)> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("in"))?;
    fs::create_dir(work.join("out"))?;
    let made = match make_package(chrome_bin, launcher, updater, &work.join("dist"), true) {
        Ok(made) => made,
        Err(why) => {
            let mut found = Map::new();
            found.insert("error".into(), json!(why));
            return Ok((found, Traces::default()));
        }
    };
    files::copy2(&made.zip.unwrap_or_default(), &work.join("in"))?;
    shared::write_script(&work.join("in").join("run.ps1"), RUN)?;
    let config = work.join("thoron-portable.wsb");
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
    Ok((found, traces(&work.join("out"))))
}

/// What the run found, printed (and the report written to `md`); the exit status.
pub fn report_run(found: &Results, left: &Traces, md: Option<&Path>, out: &mut dyn Write) -> Result<u8> {
    let _ = writeln!(out, "{}", py::dumps(&Value::Object(found.clone())));
    if py::truthy_of(found.get("error")) || !py::truthy_of(found.get("done")) || !py::truthy_of(found.get("profile")) {
        let why = match found.get("error").filter(|e| py::truthy(e)) {
            Some(error) => py::str(error),
            None => "the run did not end with a profile".into(),
        };
        let _ = writeln!(out, "PORTABLE TRACES: NOT MEASURED ({why})");
        return Ok(1);
    }
    let text = report(left);
    let _ = writeln!(out, "{text}");
    if let Some(md) = md {
        fs::write(md, &text)?;
    }
    let clean = left.registry.is_empty() && left.tasks.is_empty() && left.folders.is_empty();
    let _ = writeln!(out, "PORTABLE TRACES: {}", if clean { "NONE" } else { "FOUND" });
    Ok(0)
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--chrome-bin", Kind::Text).required(),
        Opt::new("--launcher", Kind::Text).required(),
        Opt::new("--updater", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        Opt::new("--md", Kind::Text),
    ];
    let command = "sandbox-portable-traces";
    let help = shared::doc(DOC, "sandbox_portable_traces.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let md = a.get("--md").map(PathBuf::from);
    let done = run(
        &path("--chrome-bin"),
        &path("--launcher"),
        &path("--updater"),
        &path("--work"),
        a.float("--timeout").unwrap_or(900.0),
    )
    .and_then(|(found, left)| report_run(&found, &left, md.as_deref(), out));
    match done {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
