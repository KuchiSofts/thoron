// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_settings_import_check.py: Settings' import from another browser of the Chromium family, on a
//! clean Windows (ROADMAP P3.13, P3.14). Its description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-settings-import-check`.
//!
//! The Python check copied Python into the Sandbox to write the made-up bookmark and history entry into the
//! Thorium profile and to look into both profiles afterwards (its data.py); that is
//! `thoron-qa-sandbox-inside settings-data write|read <user data folder>` now ([`settings_data`], with the
//! system's own SQLite), handed in from `--tools`.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::sqlite::{self, Connection};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb, Results};

use crate::sandbox_import_guide_check::{
    at_least, check, head, json_of, need, os_error, report, repr, wait_quietly, Steps,
};
use crate::shared::{self, Inside, SystemExit};

/// The made-up bookmark written into the Thorium profile.
pub const BOOKMARK: &str = "https://example.org/thoron-import-bookmark";
/// The made-up history entry written into the Thorium profile.
pub const HISTORY: &str = "https://example.org/thoron-import-history";
/// The program that writes and reads the profiles in the Sandbox, handed in from `--tools`.
pub const PROGRAMS: [(&str, &str); 1] = [("thoron-qa-sandbox-inside", "thoron-qa-sandbox")];

/// What runs inside the Sandbox for this check: `settings-data`.
pub const INSIDE: &[Inside] = &[("settings-data", settings_data)];

/// `settings-data write|read <user data folder>`: data.py of the Python check, on stdout and stderr.
pub fn settings_data(argv: &[String]) -> u8 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    settings_data_to(argv, &mut out, &mut err)
}

/// The last line of the traceback of Python's sqlite3 module for an error of opening a database.
fn sql_error(e: sqlite::Error) -> String {
    format!("sqlite3.{}: {}", e.python_name(), sqlite::error_text(e))
}

/// The same for an error of a statement on `db`: SQLite's own words for it ("no such table: urls").
fn statement_error(db: &Connection) -> impl Fn(sqlite::Error) -> String + '_ {
    move |e| match e {
        sqlite::Error::Code(_) => format!("sqlite3.{}: {}", e.python_name(), db.message()),
        other => sql_error(other),
    }
}

/// Chromium's time an hour ago (microseconds since 1601): history keeps visits of the last 90 days only.
pub fn an_hour_ago() -> i64 {
    ((py::time() - 3600.0 + 11644473600.0) * 1000000.0) as i64
}

fn folder_of(name: &str, id: i64, children: Value) -> Value {
    json!({"children": children, "date_added": "13380000000000000", "date_modified": "0", "id": id.to_string(),
           "name": name, "type": "folder"})
}

/// The made-up bookmark and history entry written into a profile (`write`), or whether a profile holds them
/// (`read`: JSON).
pub fn settings_data_to(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let [mode, user_data] = argv else {
        let _ = writeln!(
            err,
            "usage: thoron-qa-sandbox-inside settings-data write|read <user data folder>"
        );
        return 2;
    };
    let folder = Path::new(user_data).join("Default");
    let done = if mode == "write" {
        write_data(&folder).map(|()| "written".to_string())
    } else {
        read_data(&folder).map(|found| py::dumps(&found))
    };
    match done {
        Ok(text) => {
            let _ = writeln!(out, "{text}");
            0
        }
        Err(e) => {
            let _ = writeln!(err, "{e}");
            1
        }
    }
}

fn write_data(folder: &Path) -> Result<(), String> {
    let bar = folder_of(
        "Bookmarks bar",
        1,
        json!([{"date_added": "13380000000000000", "id": "4", "name": "Thoron import test", "type": "url",
                "url": BOOKMARK}]),
    );
    let marks = json!({"checksum": "", "version": 1, "roots": {
        "bookmark_bar": bar, "other": folder_of("Other bookmarks", 2, json!([])),
        "synced": folder_of("Mobile bookmarks", 3, json!([]))}});
    let bookmarks = folder.join("Bookmarks");
    std::fs::write(&bookmarks, py::dumps(&marks)).map_err(|e| files::open_error(&e, &bookmarks).line())?;
    let db = Connection::open(&folder.join("History"), false).map_err(sql_error)?;
    db.run(
        "INSERT INTO urls (url, title, visit_count, typed_count, last_visit_time, hidden) \
         VALUES (?, 'Thoron import test', 3, 1, ?, 0)",
        &[
            sqlite::Value::Text(HISTORY.into()),
            sqlite::Value::Integer(an_hour_ago()),
        ],
    )
    .map_err(statement_error(&db))?;
    Ok(())
}

fn read_data(folder: &Path) -> Result<Value, String> {
    let bookmarks = folder.join("Bookmarks");
    let marks = if bookmarks.is_file() {
        files::read_text_py(&bookmarks).map_err(|e| match e {
            thoron_qa::Error::Value(text) => format!("UnicodeDecodeError: {text}"),
            other => other.line(),
        })?
    } else {
        String::new()
    };
    let mut rows = Vec::new();
    let history = folder.join("History");
    if history.is_file() {
        let db = Connection::open(&history, true).map_err(sql_error)?;
        rows = db
            .rows(
                "SELECT url FROM urls WHERE url = ?",
                &[sqlite::Value::Text(HISTORY.into())],
            )
            .map_err(statement_error(&db))?
            .into_iter()
            .filter_map(|row| row.into_iter().next())
            .collect();
    }
    let in_history = rows.iter().any(|url| url.as_text() == Some(HISTORY));
    Ok(json!({"bookmark": marks.contains(BOOKMARK), "history": in_history}))
}

/// `_list()`: the names the dialog listed (JSON the page made, or a text of its own).
fn names(value: Option<&Value>) -> Vec<String> {
    let value = match value {
        Some(Value::String(text)) => match py::loads(text) {
            Ok(read) => read,
            Err(_) => return vec![text.clone()],
        },
        Some(other) => other.clone(),
        None => Value::Null,
    };
    match value {
        Value::Array(items) => items.iter().map(py::str).collect(),
        Value::Object(map) => map.keys().cloned().collect(),
        Value::String(text) => text.chars().map(String::from).collect(),
        _ => Vec::new(),
    }
}

/// `_flags()`: a text read as JSON ({} when it is not JSON), or what the script saved ({} for nothing).
fn flags(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(_)) => json_of(value, json!({})),
        Some(other) if py::truthy(other) => other.clone(),
        _ => json!({}),
    }
}

/// `d.get(key)` of a JSON object (None for anything else).
fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

fn list_repr(items: &[String]) -> String {
    py::repr(&Value::Array(items.iter().cloned().map(Value::String).collect()))
}

/// `(x or 0)` of a count the script saved.
fn count(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Steps {
    let mut out = Steps::new();
    let truthy = |key: &str| py::truthy_of(r.get(key));
    let both = json!({"bookmark": true, "history": true});
    if truthy("error") {
        let error = py::str_of(r.get("error"));
        check(&mut out, "script", false, || format!("it stopped: {error}"));
    }
    check(
        &mut out,
        "setup",
        truthy("installed") && py::eq(&flags(r.get("thorium_before")), &both),
        || {
            format!(
                "Thoron was not installed, or the Thorium profile has not the made-up data: {}",
                py::repr_of(r.get("thorium_before"))
            )
        },
    );
    let listed = names(r.get("listed"));
    check(
        &mut out,
        "listed",
        listed.iter().any(|n| n.starts_with("Thorium")),
        || format!("Thorium is not listed: {}", list_repr(&listed)),
    );
    check(
        &mut out,
        "listed",
        !listed.iter().any(|n| n.starts_with("Thoron")),
        || format!("Thoron lists itself: {}", list_repr(&listed)),
    );
    check(
        &mut out,
        "running",
        count(r.get("windows_with_request")) > count(r.get("windows_before")),
        || "no request to close Thorium came up".into(),
    );
    check(
        &mut out,
        "running",
        !py::str_of(r.get("status_while_running")).contains("succeeded"),
        || {
            format!(
                "it imported while Thorium ran ({})",
                py::str_of(r.get("status_while_running"))
            )
        },
    );
    check(&mut out, "running", truthy("thorium_still_runs"), || {
        "Thorium did not keep running (Thoron must never close it)".into()
    });
    check(
        &mut out,
        "import",
        truthy("thorium_closed") && py::str_of(r.get("status")).contains("succeeded"),
        || {
            format!(
                "after Thorium closed and Try again, the import ended with {}",
                py::repr_of(r.get("status"))
            )
        },
    );
    check(
        &mut out,
        "the data",
        py::eq(&flags(r.get("thoron_after")), &both),
        || {
            format!(
                "Thoron's profile does not hold the bookmark and the history entry: {}",
                py::repr_of(r.get("thoron_after"))
            )
        },
    );
    check(
        &mut out,
        "the data",
        py::eq(&flags(r.get("thorium_after")), &both),
        || {
            format!(
                "Thorium's profile lost the data: {}",
                py::repr_of(r.get("thorium_after"))
            )
        },
    );
    let found_report = flags(r.get("report"));
    let imported = get(&found_report, "imported")
        .filter(|v| py::truthy(v))
        .cloned()
        .unwrap_or(json!({}));
    let source = get(&found_report, "source").map(py::str).unwrap_or_default();
    check(
        &mut out,
        "the report",
        py::eq_of(get(&found_report, "format"), &json!(1))
            && source.starts_with("Thorium")
            && at_least(Some(get(&imported, "bookmarks").unwrap_or(&json!(0))), 1.0)
            && at_least(Some(get(&imported, "history").unwrap_or(&json!(0))), 1.0)
            && get(&found_report, "left_out").is_some_and(Value::is_object),
        || {
            format!(
                "no report with the counts of the import: {}",
                repr(&head(&py::str_of(r.get("report")), 200))
            )
        },
    );
    let report_text = py::str_of(r.get("report"));
    check(
        &mut out,
        "the report",
        !report_text.contains("example.org") && !report_text.contains("came-along"),
        || "the report holds an address or a value".into(),
    );
    check(&mut out, "the cookie", truthy("cookie_in_thoron"), || {
        "the cookie Thorium set is not in Thoron's cookie jar".into()
    });
    let start = flags(r.get("thoron_settings"));
    check(
        &mut out,
        "the start",
        get(&start, "home").is_some_and(|h| h == "https://example.org/thoron-home")
            && get(&start, "ntp") == Some(&Value::Bool(false))
            && get(&start, "button") == Some(&Value::Bool(true))
            && py::eq_of(get(&start, "startup"), &json!(4))
            && py::eq_of(get(&start, "pages"), &json!(["https://example.org/thoron-start"])),
        || {
            format!(
                "Thoron's home page and startup pages are not Thorium's: {}",
                py::repr_of(r.get("thoron_settings"))
            )
        },
    );
    let named = flags(r.get("named"));
    let items: Vec<String> = match get(&named, "items") {
        Some(Value::Array(items)) => items.iter().map(py::str).collect(),
        _ => Vec::new(),
    };
    check(
        &mut out,
        "named",
        get(&named, "hidden") == Some(&Value::Bool(false))
            && items.len() == 2
            && items.iter().any(|i| i.contains("https://example.org/thoron-home"))
            && items.iter().any(|i| i.contains("https://example.org/thoron-start")),
        || {
            format!(
                "the dialog does not name the home page and the startup page it set: {}",
                py::repr_of(r.get("named"))
            )
        },
    );
    if py::truthy(&imported) {
        // a missing report is the report's own finding
        check(
            &mut out,
            "the cookie",
            at_least(Some(get(&imported, "cookies").unwrap_or(&json!(0))), 1.0),
            || "the report counts no cookie".into(),
        );
    }
    out
}

/// The Sandbox run (networking off), its findings read until it is done or `timeout` seconds have passed.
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
    let config = work.join("thoron-settings-import.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(wait_quietly(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-settings-import-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let command = "sandbox-settings-import-check";
    let description = shared::doc(DOC, "sandbox_settings_import_check.py", command);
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
            "SETTINGS IMPORT CHECK: NOT FINISHED (reached {}; {})",
            py::str_of(found.get("reached")),
            found.get("error").map(py::str).unwrap_or_default()
        );
        return 1;
    }
    report(&problems(&found), "SETTINGS IMPORT CHECK", out)
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Settings' import from another browser of the Chromium family, on a clean Windows (ROADMAP P3.13, P3.14).
Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking off) Thoron is installed for the user.
There is no other browser of the family in it, so the script makes a Thorium profile the way Thorium would:
Thoron's own program started on `%LOCALAPPDATA%\Thorium\User Data`, then closed; a bookmark and a history
entry, both made up, are written into that profile by thoron-qa-sandbox-inside.exe (handed in from the PC
with `--tools`; it uses the system's own SQLite). Thoron is then started on a profile of its own with its DevTools port
open on 127.0.0.1, and through it the script uses Settings' import dialog as a person would, reading and
pressing it by its element ids, never by its words:

    listed           the dialog lists "Thorium" among the browsers it found, and not Thoron itself
    running          with Thorium running, Import shows Thoron's request to close it (a dialog of its own):
                     nothing is imported, and Thorium keeps running
    import           Thorium closed and the request's default button (Try again) pressed: the import ends
                     with success
    the data         after Thoron is closed, its profile holds the bookmark (in a folder of its own) and the
                     history entry; Thorium's profile still holds both, unchanged
    the cookie       a persistent cookie Thorium set for example.org (secure, HTTP only) is in Thoron's cookie
                     jar with its value, read through DevTools (Thorium encrypted it in its store as it does
                     every cookie; the import decrypts it with Thorium's key, which this Windows account owns)
    the start        the home page and startup pages Thorium was given in its own Settings (a web page as the
                     home page, its button shown, a startup page of its own) are Thoron's, read back from
                     Thoron's Settings
    named            the dialog, once the import has succeeded, names the two settings it changed, each with
                     its address (I5 of docs/security/THREAT_MODEL.md)
    the report       the profile holds `Thoron import report.json`: from Thorium, at least the bookmark, the
                     history entry and the cookie counted, what was left out counted, and no address or other
                     value

    py -3 -I tools/qa/sandbox_settings_import_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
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
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($tab, $method, $params) {
  # one DevTools call in a tab, and its answer as text
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 1048576
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(15000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function EvaluateAsync($tab, $expression) {
  # Runtime.evaluate of an expression that gives a promise, and the value it settles with
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true; awaitPromise = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $text }
}
function Evaluate($tab, $expression) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = 'Runtime.evaluate'; params = @{ expression = $expression; returnByValue = $true } } | ConvertTo-Json -Compress -Depth 5
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 262144
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(15000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  # the value the expression gave, which the page makes JSON itself
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $text }
}
# finds the import dialog through the shadow roots of Settings
$dialog = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) return g; } return null; }; const d = deep(document, 'settings-import-data-dialog');"
function Inside($arguments) { (& $inside @arguments 2>&1 | Out-String).Trim() }
function Thoriums { @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'thoron.exe' -and $_.CommandLine -like '*Thorium\User Data*' }) }
function TopWindows($ids) {
  # the visible top-level windows of these processes
  Add-Type -AssemblyName UIAutomationClient
  $all = [System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, [System.Windows.Automation.Condition]::TrueCondition)
  @($all | Where-Object { $ids -contains $_.Current.ProcessId })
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

  Mark 'a Thorium profile with a bookmark, a history entry and a cookie'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thorium`"", '--no-first-run', '--remote-debugging-port=9335', 'about:blank' | Out-Null
  Start-Sleep -Seconds 20
  $page = @((Invoke-RestMethod 'http://127.0.0.1:9335/json/list' -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) | Select-Object -First 1
  $expires = [int]([DateTimeOffset]::UtcNow.ToUnixTimeSeconds() + 30 * 86400)
  if ($page) {
    $r.cookie_set = Cdp $page 'Network.setCookie' @{ name = 'thoron_import'; value = 'came-along'; domain = 'example.org'; path = '/'; secure = $true; httpOnly = $true; expires = $expires }
    # a navigation the browser makes, as when a person types the address (a page may not open chrome://)
    $r.thorium_navigate = (Cdp $page 'Page.navigate' @{ url = 'chrome://settings/' })
    Start-Sleep -Seconds 6
    $settings = @((Invoke-RestMethod 'http://127.0.0.1:9335/json/list' -TimeoutSec 10) | Where-Object { $_.url -like 'chrome://settings*' }) | Select-Object -First 1
    if ($settings) {
      $r.home_set = EvaluateAsync $settings "(async () => { const s = chrome.settingsPrivate; await s.setPref('homepage', 'https://example.org/thoron-home', ''); await s.setPref('homepage_is_newtabpage', false, ''); await s.setPref('browser.show_home_button', true, ''); await s.setPref('session.restore_on_startup', 4, ''); await s.setPref('session.startup_urls', ['https://example.org/thoron-start'], ''); return 'set'; })()"
    }
  }
  Thoriums | ForEach-Object { $q = Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue; if ($q -and $q.MainWindowHandle -ne 0) { try { [void]$q.CloseMainWindow() } catch {} } }
  $end = (Get-Date).AddSeconds(30); while ((Thoriums) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Start-Sleep -Seconds 3
  $r.data_written = Inside @('settings-data', 'write', "`"$thorium`"")
  $r.thorium_before = Inside @('settings-data', 'read', "`"$thorium`"")

  Mark 'Thorium runs; Settings import'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thorium`"", '--no-first-run', 'about:blank' | Out-Null
  Start-Sleep -Seconds 15
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thoron`"", '--no-first-run', "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 25
  # an address on the command line opens no chrome:// page: the first tab goes there, as when a person types it
  $first = Tabs | Select-Object -First 1
  if ($first) { [void](Evaluate $first "location.href = 'chrome://settings/importData'; 'going'") }
  Start-Sleep -Seconds 8
  $r.tabs_seen = @(Tabs | ForEach-Object { $_.url })
  $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
  $r.settings_open = [bool]$tab
  if ($tab) {
    $r.listed = Evaluate $tab "(() => { $dialog if (!d) return 'no dialog'; const s = d.shadowRoot.getElementById('browserSelect'); return JSON.stringify(Array.from(s.options).map(o => o.textContent.trim())); })()"
    $r.chosen = Evaluate $tab "(() => { $dialog const s = d.shadowRoot.getElementById('browserSelect'); const i = Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('Thorium')); if (i < 0) return -1; s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; })()"
    Start-Sleep -Seconds 2
    $r.boxes = Evaluate $tab "(() => { $dialog const boxes = Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c => !c.hidden); boxes.forEach(c => c.checked = true); return JSON.stringify(boxes.map(c => c.id)); })()"
    $ours = @(Get-CimInstance Win32_Process | Where-Object { $_.Name -eq 'thoron.exe' -and $_.CommandLine -like '*Import test*' } | ForEach-Object { [int]$_.ProcessId })
    $r.windows_before = @(TopWindows $ours).Count
    $r.import_pressed = Evaluate $tab "(() => { $dialog d.shadowRoot.getElementById('import').click(); return 'pressed'; })()"
    Start-Sleep -Seconds 6
    $windows = @(TopWindows $ours)
    $r.windows_with_request = $windows.Count
    $r.status_while_running = Evaluate $tab "(() => { $dialog return String(d.importStatus_); })()"
    $r.thorium_still_runs = [bool](Thoriums)

    Mark 'Thorium closed; Try again'
    Thoriums | ForEach-Object { $q = Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue; if ($q -and $q.MainWindowHandle -ne 0) { try { [void]$q.CloseMainWindow() } catch {} } }
    $end = (Get-Date).AddSeconds(30); while ((Thoriums) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
    Start-Sleep -Seconds 3
    $r.thorium_closed = -not (Thoriums)
    # the request is the newest window: Enter presses its default button, Try again
    $request = $windows | Where-Object { $_.Current.Name -ne ($windows | Select-Object -First 1).Current.Name } | Select-Object -Last 1
    if (-not $request) { $request = $windows | Select-Object -Last 1 }
    Add-Type -AssemblyName System.Windows.Forms
    try { $request.SetFocus() } catch {}
    Start-Sleep -Milliseconds 500
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
    $end = (Get-Date).AddSeconds(90)
    $again = (Get-Date).AddSeconds(20)
    $r.presses = 1
    do {
      Start-Sleep -Seconds 3
      $status = Evaluate $tab "(() => { $dialog return String(d.importStatus_); })()"
      # a press the request did not get (it was not in front yet) is made again, at most twice more
      if ($status -notmatch 'succeeded|failed' -and (Get-Date) -gt $again -and $r.presses -lt 3) {
        try { $request.SetFocus() } catch {}
        Start-Sleep -Milliseconds 500
        [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
        $r.presses++
        $again = (Get-Date).AddSeconds(20)
      }
    } while ($status -notmatch 'succeeded|failed' -and (Get-Date) -lt $end)
    $r.status = $status
    # the settings the import changed, named in the dialog (they show once the changed settings reach the page)
    $end = (Get-Date).AddSeconds(15)
    do { Start-Sleep -Seconds 1; $r.named = Evaluate $tab "(() => { $dialog const box = d.shadowRoot.getElementById('changedSettings'); if (!box) return 'no list'; return JSON.stringify({hidden: box.hidden, items: Array.from(box.querySelectorAll('.changed-setting')).map(e => e.textContent.trim().replace(/\s+/g, ' '))}); })()" } while ($r.named -notmatch 'thoron-start' -and (Get-Date) -lt $end)
  }
  Mark 'the data'
  if ($tab) {
    $r.thoron_settings = EvaluateAsync $tab "(async () => { const g = n => chrome.settingsPrivate.getPref(n).then(p => p.value); return JSON.stringify({ home: await g('homepage'), ntp: await g('homepage_is_newtabpage'), button: await g('browser.show_home_button'), startup: await g('session.restore_on_startup'), pages: await g('session.startup_urls') }); })()"
    $jar = Cdp $tab 'Network.getAllCookies' @{}
    $r.cookie_in_thoron = ($jar -match '"name":"thoron_import"') -and ($jar -match '"value":"came-along"')
  }
  Get-Process thoron -ErrorAction SilentlyContinue | Where-Object { $_.MainWindowHandle -ne 0 } | ForEach-Object { try { [void]$_.CloseMainWindow() } catch {} }
  $end = (Get-Date).AddSeconds(30); while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
  $r.thoron_after = Inside @('settings-data', 'read', "`"$thoron`"")
  $r.report = "$(Get-Content (Join-Path $thoron 'Default\Thoron import report.json') -Raw -ErrorAction SilentlyContinue)"
  $r.thorium_after = Inside @('settings-data', 'read', "`"$thorium`"")
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Trace 'done'
Stop-Computer -Force
"#;
