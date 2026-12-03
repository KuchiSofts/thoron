// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_import_extensions_check.py: extensions in Settings' import from another browser, on a clean
//! Windows (ROADMAP P3.14; I5 of docs/security/THREAT_MODEL.md). Its description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-import-extensions-check`.
//!
//! The Python check copied Python into the Sandbox to write the Thorium profile's extension entry and to look
//! into both profiles afterwards (its data.py); that is `thoron-qa-sandbox-inside extensions-data write|read
//! <user data folder>` now ([`extensions_data`]), handed in from `--tools`.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb, Results};

use crate::sandbox_import_guide_check::{
    at_least, check, head, json_of, need, os_error, report, repr, wait_quietly, Steps,
};
use crate::shared::{self, Inside, SystemExit};

/// Dark Reader, on the Chrome Web Store.
pub const EXTENSION: &str = "eimadpbcbfnmbkopoojfekhnkhdbieeh";
/// extensions::disable_reason::DISABLE_REMOTE_INSTALL.
pub const REMOTE_INSTALL: i64 = 1 << 11;
/// The program that writes and reads the profiles in the Sandbox, handed in from `--tools`.
pub const PROGRAMS: [(&str, &str); 1] = [("thoron-qa-sandbox-inside", "thoron-qa-sandbox")];

/// What runs inside the Sandbox for this check: `extensions-data`.
pub const INSIDE: &[Inside] = &[("extensions-data", extensions_data)];

/// `extensions-data write|read <user data folder>`: data.py of the Python check, on stdout and stderr.
pub fn extensions_data(argv: &[String]) -> u8 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    extensions_data_to(argv, &mut out, &mut err)
}

fn failed(err: &mut dyn Write, e: impl std::fmt::Display) -> u8 {
    let _ = writeln!(err, "{e}");
    1
}

/// A JSON file read as data.py read it (`json.loads(path.read_text(encoding="utf-8"))`), or the last line of
/// the traceback Python printed.
fn read_json(path: &Path) -> Result<pyjson::Value, String> {
    let text = files::read_text_py(path).map_err(|e| match e {
        thoron_qa::Error::Value(text) => format!("UnicodeDecodeError: {text}"),
        other => other.line(),
    })?;
    pyjson::loads(&text).map_err(|e| format!("{}: {e}", e.qualified_name()))
}

/// `value.setdefault(key, {})` of data.py: the value there (or a new object), or Python's AttributeError.
fn setdefault<'a>(value: &'a mut pyjson::Value, key: &str) -> Result<&'a mut pyjson::Value, String> {
    let name = value.type_name();
    let pyjson::Value::Map(pairs) = value else {
        return Err(format!("AttributeError: '{name}' object has no attribute 'setdefault'"));
    };
    let at = match pairs.iter().position(|(k, _)| *k == key) {
        Some(at) => at,
        None => {
            pairs.push((key.into(), pyjson::Value::Map(Vec::new())));
            pairs.len() - 1
        }
    };
    Ok(&mut pairs[at].1)
}

/// `value.get(key)` of data.py (`default` when it is not there), or Python's AttributeError for a value that is
/// not an object.
fn py_get<'a>(value: &'a pyjson::Value, key: &str, default: &'a pyjson::Value) -> Result<&'a pyjson::Value, String> {
    match value {
        pyjson::Value::Map(_) => Ok(value.get(key).unwrap_or(default)),
        other => Err(format!(
            "AttributeError: '{}' object has no attribute 'get'",
            other.type_name()
        )),
    }
}

/// The Thorium profile's extension entry written (`write`: as Chromium records an extension the person installed
/// from the store), or what a profile says of it (`read`: listed, its disable reasons and state, as JSON). Where
/// data.py stopped with a traceback, the last line of it is on stderr and the exit status is 1.
pub fn extensions_data_to(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let [mode, folder] = argv else {
        let _ = writeln!(
            err,
            "usage: thoron-qa-sandbox-inside extensions-data write|read <user data folder>"
        );
        return 2;
    };
    match extensions_data_text(mode, Path::new(folder)) {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) => failed(err, e),
    }
}

/// What data.py printed, or the last line of its traceback.
fn extensions_data_text(mode: &str, folder: &Path) -> Result<String, String> {
    let profile = folder.join("Default");
    let prefs = profile.join("Preferences");
    let mut data = if prefs.is_file() {
        read_json(&prefs)?
    } else {
        pyjson::Value::Map(Vec::new())
    };
    if mode == "write" {
        let settings = setdefault(setdefault(&mut data, "extensions")?, "settings")?;
        // as Chromium records an extension the person installed from the store
        let entry = pyjson::Value::map([
            ("location", pyjson::Value::int(1)),
            ("from_webstore", pyjson::Value::Bool(true)),
            ("state", pyjson::Value::int(1)),
            ("was_installed_by_default", pyjson::Value::Bool(false)),
            ("creation_flags", pyjson::Value::int(9)),
            ("path", pyjson::Value::str(&format!("{EXTENSION}/4.9.0_0"))),
        ]);
        match settings {
            pyjson::Value::Map(_) => {
                settings.set(EXTENSION, entry);
            }
            pyjson::Value::List(_) => {
                return Err("TypeError: list indices must be integers or slices, not str".into());
            }
            other => {
                return Err(format!(
                    "TypeError: '{}' object does not support item assignment",
                    other.type_name()
                ))
            }
        }
        std::fs::write(&prefs, pyjson::dumps(&data, pyjson::Style::default()))
            .map_err(|e| files::open_error(&e, &prefs).line())?;
        return Ok("written".into());
    }
    // on Windows Chromium keeps the extensions' settings in Secure Preferences; a written entry is in Preferences
    let none = pyjson::Value::Null;
    let empty = pyjson::Value::Map(Vec::new());
    let mut entry = pyjson::Value::Null;
    for name in ["Secure Preferences", "Preferences"] {
        let file = profile.join(name);
        if entry.is_null() && file.is_file() {
            let read = read_json(&file)?;
            let settings = py_get(py_get(&read, "extensions", &empty)?, "settings", &empty)?;
            entry = py_get(settings, EXTENSION, &none)?.clone();
        }
    }
    let known = if entry.truthy() { &entry } else { &empty };
    let reading = pyjson::Value::map([
        ("listed", pyjson::Value::Bool(!entry.is_null())),
        ("disable_reasons", py_get(known, "disable_reasons", &none)?.clone()),
        ("state", py_get(known, "state", &none)?.clone()),
    ]);
    Ok(pyjson::dumps(&reading, pyjson::Style::default()))
}

/// `_names()`: `[value] if isinstance(value, str) else list(value or [])`: a text as a list, a list as it is, a
/// dict's keys.
fn names(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::String(text)) => vec![Value::String(text.clone())],
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(map)) => map.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    }
}

/// `part in s` of Python for what `_names()` gives: a part of a text, an item of a list, a key of a dict.
fn within(part: &str, s: &Value) -> bool {
    match s {
        Value::String(text) => text.contains(part),
        Value::Array(items) => items.iter().any(|item| item.as_str() == Some(part)),
        Value::Object(map) => map.contains_key(part),
        _ => false,
    }
}

/// `d.get(key)` of a JSON object (None for anything else).
fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Steps {
    let mut out = Steps::new();
    if py::truthy_of(r.get("error")) {
        let error = py::str_of(r.get("error"));
        check(&mut out, "script", false, || format!("it stopped: {error}"));
    }
    let before = json_of(r.get("thorium_before"), json!({}));
    check(
        &mut out,
        "setup",
        py::truthy_of(r.get("installed")) && get(&before, "listed") == Some(&Value::Bool(true)),
        || {
            format!(
                "Thoron was not installed, or the Thorium profile does not list the extension: {}",
                py::repr_of(r.get("thorium_before"))
            )
        },
    );
    let found_report = json_of(r.get("report"), json!({}));
    let imported = get(&found_report, "imported")
        .filter(|v| py::truthy(v))
        .cloned()
        .unwrap_or(json!({}));
    check(
        &mut out,
        "import",
        py::str_of(r.get("status")).contains("succeeded"),
        || format!("the import ended with {}", py::repr_of(r.get("status"))),
    );
    let count = get(&imported, "extensions_to_install_from_the_store")
        .cloned()
        .unwrap_or(json!(0));
    check(&mut out, "import", at_least(Some(&count), 1.0), || {
        format!(
            "the import report counts no extension: {}",
            repr(&head(&py::str_of(r.get("report")), 200))
        )
    });
    let found = match json_of(r.get("extension"), json!([])) {
        Value::Array(items) => items,
        _ => Vec::new(),
    };
    let first_name = found.first().and_then(|f| get(f, "name"));
    check(
        &mut out,
        "installed",
        found.len() == 1 && py::truthy_of(first_name),
        || {
            format!(
                "the extension did not come from the store into Thoron (store answered {}): {}",
                py::repr_of(r.get("store_reachable")),
                py::repr_of(r.get("extension"))
            )
        },
    );
    let after = json_of(r.get("thoron_after"), json!({}));
    let reasons: Vec<Value> = match get(&after, "disable_reasons") {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Number(n)) if n.is_i64() || n.is_u64() => vec![Value::Number(n.clone())],
        Some(Value::Bool(b)) => vec![Value::Bool(*b)],
        _ => Vec::new(),
    };
    let mut bits = 0i64;
    for reason in &reasons {
        bits |= match reason {
            Value::Number(n) => n.as_i64().unwrap_or(0),
            Value::Bool(b) => i64::from(*b),
            _ => 0,
        };
    }
    check(
        &mut out,
        "off",
        !found.is_empty()
            && found
                .first()
                .and_then(|f| get(f, "state"))
                .is_some_and(|s| s == "DISABLED"),
        || {
            format!(
                "the extension is not off in Thoron: {}",
                py::repr_of(r.get("extension"))
            )
        },
    );
    check(
        &mut out,
        "off",
        bits & REMOTE_INSTALL != 0 || py::contains(&reasons, &json!(REMOTE_INSTALL)),
        || {
            format!(
                "Thoron's profile does not record it disabled for a remote install: {}",
                py::repr_of(r.get("thoron_after"))
            )
        },
    );
    let name = found
        .first()
        .and_then(|f| get(f, "name"))
        .map(py::str)
        .unwrap_or_default();
    let mut seen = names(r.get("menu"));
    seen.extend(names(r.get("bubble")));
    check(
        &mut out,
        "named",
        !name.is_empty() && seen.iter().any(|s| within(&name, s) && within("added remotely", s)),
        || {
            format!(
                "no menu entry names {} as added remotely: {}",
                repr(&name),
                py::repr(&Value::Array(seen.clone()))
            )
        },
    );
    let source = json_of(r.get("thorium_after"), json!({}));
    check(
        &mut out,
        "the source",
        get(&source, "listed") == Some(&Value::Bool(true)),
        || {
            format!(
                "Thorium's profile no longer lists the extension: {}",
                py::repr_of(r.get("thorium_after"))
            )
        },
    );
    out
}

/// The Sandbox run (networking on: the extension comes from the Chrome Web Store), its findings read until it is
/// done or `timeout` seconds have passed.
pub fn run(installer: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
    need(tools, &PROGRAMS)?;
    if work.exists() {
        files::rmtree(work);
    }
    for name in ["in/install", "out"] {
        std::fs::create_dir_all(work.join(name)).map_err(os_error)?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )
    .map_err(os_error)?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools"))?;
    shared::write_script(&work.join("in/run.ps1"), RUN).map_err(os_error)?;
    let config = work.join("thoron-import-extensions.wsb");
    // the extension comes from the Chrome Web Store: the one check with the Sandbox's network on
    let configuration = wsb(work).replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>");
    files::write_text(&config, &configuration).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(wait_quietly(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-import-extensions-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-import-extensions-check";
    let description = shared::doc(DOC, "sandbox_import_extensions_check.py", command);
    let a = match shared::parse(command, &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let found = match run(
        &path("--installer"),
        &shared::tools_folder(&a),
        &path("--work"),
        a.float("--timeout").unwrap_or(1500.0),
    ) {
        Ok(found) => found,
        Err(stop) => return stop.exit(err),
    };
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "IMPORT EXTENSIONS CHECK: NOT FINISHED (reached {}; {})",
            py::str_of(found.get("reached")),
            found.get("error").map(py::str).unwrap_or_default()
        );
        return 1;
    }
    report(&problems(&found), "IMPORT EXTENSIONS CHECK", out)
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Extensions in Settings' import from another browser, on a clean Windows (ROADMAP P3.14; I5 of
docs/security/THREAT_MODEL.md). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking on, since the extension comes from the
Chrome Web Store) Thoron is installed for the user. The script makes a Thorium profile the way Thorium would
(Thoron's own program started on `%LOCALAPPDATA%\Thorium\User Data`, then closed) and writes into its
`Preferences` one extension as Chromium records one installed from the store: Dark Reader, a well-known
extension, by its store ID. Thoron is then started (`--lang=en-US`) on a profile of its own with its DevTools
port open on 127.0.0.1, and the script uses Settings' import dialog as a person would, by its element ids:

    import      Thorium is chosen, every box ticked (the extensions' box among them): the import ends with
                success, and its report counts the extension to install from the store
    installed   the extension comes from the store into Thoron's profile (chrome://extensions lists it)
    off         it stays off: Thoron's profile records it disabled for a remote install (Chromium's
                DISABLE_REMOTE_INSTALL, 1 << 11), the person's own decision still to make
    named       Thoron's menu names it: an entry "<its name> was added remotely" (read through UI Automation,
                never from the screen), where Enable shows the access it asks for and Remove takes it away
    the source  Thorium's profile still lists it, unchanged

    py -3 -I tools/qa/sandbox_import_extensions_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
        [--tools <folder>]
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 5 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$inside = 'C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe'
$port = 9334
$extension = 'eimadpbcbfnmbkopoojfekhnkhdbieeh'
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($tab, $method, $params) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 1048576
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(20000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Evaluate($tab, $expression) {
  # the value of an expression (a promise is waited for), which the page makes JSON itself
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true; awaitPromise = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $text }
}
$dialog = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) return g; } return null; }; const d = deep(document, 'settings-import-data-dialog');"
function Inside($arguments) { (& $inside @arguments 2>&1 | Out-String).Trim() }
function Ours { @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'thoron.exe' -and $_.CommandLine -like '*Import test*' } | ForEach-Object { [int]$_.ProcessId }) }
function CloseAll {
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { [void]$_.CloseMainWindow() } catch {} }
  $end = (Get-Date).AddSeconds(30); while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
}
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName System.Windows.Forms
function Named($words) {
  # the names of every element of Thoron's windows (its menus are windows of their own) that hold these words
  $ids = Ours
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $tops = @($root.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $ids -contains $_.Current.ProcessId })
  $found = @()
  foreach ($top in $tops) {
    foreach ($e in $top.FindAll([System.Windows.Automation.TreeScope]::Subtree, [System.Windows.Automation.Condition]::TrueCondition)) {
      $name = $e.Current.Name
      if ($name -and $name -like "*$words*") { $found += $name }
    }
  }
  @($found | Select-Object -Unique)
}
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$thorium = "$env:LOCALAPPDATA\Thorium\User Data"
$thoron = Join-Path $env:LOCALAPPDATA 'Thoron\Import test'
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.installed = Test-Path (Join-Path $app 'thoron.exe')
  $r.store_reachable = try { (Invoke-WebRequest 'https://clients2.google.com/service/update2/crx' -UseBasicParsing -TimeoutSec 20).StatusCode } catch { "$($_.Exception.Message)" }

  Mark 'a Thorium profile with a store extension'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thorium`"", '--no-first-run', '--lang=en-US', 'about:blank' | Out-Null
  Start-Sleep -Seconds 20
  CloseAll
  $r.written = Inside @('extensions-data', 'write', "`"$thorium`"")
  $r.thorium_before = Inside @('extensions-data', 'read', "`"$thorium`"")

  Mark 'Settings import'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thoron`"", '--no-first-run', '--lang=en-US', "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 25
  $first = Tabs | Select-Object -First 1
  if ($first) { [void](Evaluate $first "location.href = 'chrome://settings/importData'; 'going'") }
  Start-Sleep -Seconds 8
  $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
  if ($tab) {
    $r.chosen = Evaluate $tab "(() => { $dialog if (!d) return -2; const s = d.shadowRoot.getElementById('browserSelect'); const i = Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('Thorium')); if (i < 0) return -1; s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; })()"
    Start-Sleep -Seconds 2
    $r.boxes = Evaluate $tab "(() => { $dialog const boxes = Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c => !c.hidden); boxes.forEach(c => c.checked = true); return JSON.stringify(boxes.map(c => c.id)); })()"
    $r.import_pressed = Evaluate $tab "(() => { $dialog d.shadowRoot.getElementById('import').click(); return 'pressed'; })()"
    $end = (Get-Date).AddSeconds(120)
    do { Start-Sleep -Seconds 3; $status = Evaluate $tab "(() => { $dialog return String(d.importStatus_); })()" } while ($status -notmatch 'succeeded|failed' -and (Get-Date) -lt $end)
    $r.status = $status
  }

  Mark 'the extension from the store'
  try { [void](Invoke-RestMethod -Method Put "http://127.0.0.1:$port/json/new?chrome://extensions/" -TimeoutSec 10) } catch {}
  Start-Sleep -Seconds 5
  $page = Tabs | Where-Object { $_.url -like 'chrome://extensions*' } | Select-Object -First 1
  $end = (Get-Date).AddSeconds(240)
  do {
    Start-Sleep -Seconds 5
    $info = if ($page) { Evaluate $page "chrome.developerPrivate.getExtensionsInfo({includeDisabled: true, includeTerminated: true}).then(l => JSON.stringify(l.filter(e => e.id === '$extension').map(e => ({name: e.name, state: e.state, location: e.location}))))" } else { '' }
  } while ($info -notmatch '"name"' -and (Get-Date) -lt $end)
  $r.extension = $info

  Mark 'the menu'
  $window = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { (Ours) -contains $_.Current.ProcessId } | Select-Object -First 1
  try { $window.SetFocus() } catch {}
  Start-Sleep -Seconds 1
  $r.bubble = @(Named 'added remotely')
  [System.Windows.Forms.SendKeys]::SendWait('%f')
  Start-Sleep -Seconds 3
  $r.menu = @(Named 'added remotely')
  [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
  Start-Sleep -Seconds 1

  Mark 'the profiles'
  $r.report = "$(Get-Content (Join-Path $thoron 'Default\Thoron import report.json') -Raw -ErrorAction SilentlyContinue)"
  CloseAll
  $r.thoron_after = Inside @('extensions-data', 'read', "`"$thoron`"")
  $r.thorium_after = Inside @('extensions-data', 'read', "`"$thorium`"")
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"#;
