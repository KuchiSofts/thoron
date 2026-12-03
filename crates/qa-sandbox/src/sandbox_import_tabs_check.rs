// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_import_tabs_check.py: open tabs and extensions in Settings' import from the Chromium family,
//! on a clean Windows (ROADMAP P3.22, P3.14). Its description is [`DOC`], the help of
//! `thoron-qa-sandbox sandbox-import-tabs-check`.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server; this one
//! hands in thoron-qa-sandbox-inside.exe (`serve-pages 47615 47640`) from `--tools`. The golden session files are
//! read from the repository (tools/migrate/tests/data/sessions), found from the current folder or this program's.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;

use crate::sandbox_import_guide_check::{head, json_of, need, os_error, report, repr, Steps};
use crate::sandbox_vivaldi_opera_check::wsb;
use crate::shared::{self, SystemExit};

/// (the name Settings lists, the golden folder, where the browser keeps its profiles, whether its only profile is
/// the folder itself); Chrome last, so that the report on record is the one with the extensions.
pub const SOURCES: [(&str, &str, &str, bool); 6] = [
    ("Thorium", "thorium", r"%LOCALAPPDATA%\Thorium\User Data", false),
    ("Edge", "edge", r"%LOCALAPPDATA%\Microsoft\Edge\User Data", false),
    (
        "Brave",
        "brave",
        r"%LOCALAPPDATA%\BraveSoftware\Brave-Browser\User Data",
        false,
    ),
    ("Vivaldi", "vivaldi", r"%LOCALAPPDATA%\Vivaldi\User Data", false),
    ("Opera", "opera", r"%APPDATA%\Opera Software\Opera Stable", true),
    ("Chrome", "chrome", r"%LOCALAPPDATA%\Google\Chrome\User Data", false),
];
/// uBlock Origin Lite, from the Chrome Web Store.
pub const STORE_EXTENSION: &str = "ddkjiahejlhfcafbddmgiahcphecmpfh";
/// Made up.
pub const UNPACKED_EXTENSION: &str = "abcdefghijklmnopabcdefghijklmnop";
/// The ports of the page servers in the Sandbox.
pub const PORTS: [u16; 2] = [47615, 47640];
/// The page server, handed in from `--tools`.
pub const PROGRAMS: [(&str, &str); 1] = [("thoron-qa-sandbox-inside", "thoron-qa-sandbox")];

/// `GOLDEN`: the golden session files of tools/migrate/tests/data/sessions, in the repository this runs from (the
/// current folder or this program's, or the one the program was built from).
pub fn golden() -> PathBuf {
    let inside = Path::new("tools")
        .join("migrate")
        .join("tests")
        .join("data")
        .join("sessions");
    let mut starts = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        starts.push(exe);
    }
    for start in starts {
        for folder in start.ancestors() {
            if folder.join(&inside).is_dir() {
                return folder.join(&inside);
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(inside)
}

/// `make_sources()`: each browser's user data folder the way the browser keeps it: `Local State` listing the
/// profile, the profile's `Preferences` and its golden session file in `Sessions`. What the script reads
/// (sources.json): each browser's name, folder and user data folder.
pub fn make_sources(folder: &Path) -> Result<Vec<Value>, SystemExit> {
    let mut listed = Vec::new();
    for (name, golden_name, user_data, single) in SOURCES {
        let root = folder.join(golden_name);
        let profile = if single { root.clone() } else { root.join("Default") };
        std::fs::create_dir_all(profile.join("Sessions")).map_err(os_error)?;
        let state = if single {
            json!({})
        } else {
            json!({"profile": {"info_cache": {"Default": {"name": "Person 1"}}}})
        };
        files::write_text(&root.join("Local State"), &py::dumps(&state)).map_err(os_error)?;
        let prefs = if name == "Chrome" {
            json!({"extensions": {"settings": {
                STORE_EXTENSION: {"location": 1, "from_webstore": true, "state": 1},
                UNPACKED_EXTENSION: {"location": 4, "path": "C:\\made-up\\extension", "state": 1}}}})
        // privacy-check: allow
        } else {
            json!({})
        };
        files::write_text(&profile.join("Preferences"), &py::dumps(&prefs)).map_err(os_error)?;
        let source = golden().join(golden_name);
        let entries = std::fs::read_dir(&source).map_err(os_error)?;
        for entry in entries {
            let entry = entry.map_err(os_error)?;
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.starts_with("Session_") {
                files::copy2(&entry.path(), &profile.join("Sessions").join(&file)).map_err(os_error)?;
            }
        }
        listed.push(json!({"name": name, "folder": golden_name, "user_data": user_data}));
    }
    Ok(listed)
}

fn list(value: Option<&Value>) -> &[Value] {
    match value {
        Some(Value::Array(items)) => items,
        _ => &[],
    }
}

fn value(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

/// What must come over of a tab: pinned, its group by name, colour and collapsed state, the current page, every
/// page of its history.
#[derive(Debug, Clone)]
pub struct TabShape {
    pub pinned: bool,
    pub group: Option<(Value, Value, bool)>,
    pub current: Value,
    pub urls: Vec<Value>,
}

/// What must come over of a window: its tabs in order and its selected tab.
#[derive(Debug, Clone)]
pub struct Shape {
    pub selected: Value,
    pub tabs: Vec<TabShape>,
}

fn values_eq(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| py::eq(x, y))
}

impl PartialEq for TabShape {
    fn eq(&self, other: &TabShape) -> bool {
        let groups = match (&self.group, &other.group) {
            (None, None) => true,
            (Some((t, c, x)), Some((u, d, y))) => py::eq(t, u) && py::eq(c, d) && x == y,
            _ => false,
        };
        self.pinned == other.pinned
            && groups
            && py::eq(&self.current, &other.current)
            && values_eq(&self.urls, &other.urls)
    }
}

impl PartialEq for Shape {
    fn eq(&self, other: &Shape) -> bool {
        py::eq(&self.selected, &other.selected) && self.tabs == other.tabs
    }
}

/// A tuple as Python prints it: `(a,)` for one item.
fn tuple(items: &[String]) -> String {
    if items.len() == 1 {
        format!("({},)", items[0])
    } else {
        format!("({})", items.join(", "))
    }
}

fn bool_repr(b: bool) -> String {
    if b { "True" } else { "False" }.to_string()
}

impl Shape {
    /// `str()` of the tuple `shape()` gives.
    pub fn repr(&self) -> String {
        let tabs: Vec<String> = self
            .tabs
            .iter()
            .map(|t| {
                let group = match &t.group {
                    None => "None".to_string(),
                    Some((title, color, collapsed)) => {
                        tuple(&[py::repr(title), py::repr(color), bool_repr(*collapsed)])
                    }
                };
                let urls: Vec<String> = t.urls.iter().map(py::repr).collect();
                tuple(&[bool_repr(t.pinned), group, py::repr(&t.current), tuple(&urls)])
            })
            .collect();
        tuple(&[py::repr(&self.selected), tuple(&tabs)])
    }
}

/// `_group()`: a tab's group by its name, colour and collapsed state.
fn group(window: &Value, id: &Value) -> Option<(Value, Value, bool)> {
    list(window.get("groups"))
        .iter()
        .find(|g| py::eq(&value(g.get("id")), id))
        .map(|g| {
            (
                value(g.get("title")),
                value(g.get("color")),
                py::truthy_of(g.get("collapsed")),
            )
        })
}

/// `shape()`: what must come over of a window: its tabs in order (pinned, group by its name, colour and collapsed
/// state, the current page, every page of the history) and its selected tab. Ids, bounds and titles are not
/// compared: a restore makes new ids, and a page's title is the page's own once loaded.
pub fn shape(window: &Value) -> Shape {
    let tabs = list(window.get("tabs"))
        .iter()
        .map(|t| TabShape {
            pinned: py::truthy_of(t.get("pinned")),
            group: group(window, &value(t.get("group"))),
            current: value(t.get("current")),
            urls: list(t.get("navigations")).iter().map(|n| value(n.get("url"))).collect(),
        })
        .collect();
    Shape {
        selected: value(window.get("selected_tab")),
        tabs,
    }
}

/// `is_source_window()`: every page of the window is one of the test pages.
pub fn is_source_window(window: &Value) -> bool {
    list(window.get("tabs")).iter().all(|t| {
        list(t.get("navigations")).iter().all(|n| match n.get("url") {
            None => false,
            Some(url) => url.as_str().is_some_and(|u| u.starts_with("http://127.0.0.1:")),
        })
    })
}

fn read_golden(name: &str) -> Result<Value, SystemExit> {
    let file = golden().join(name).join("expected.json");
    let text = files::read_text(&file).map_err(os_error)?;
    py::loads(&text).map_err(|e| SystemExit(format!("ValueError: {e}")))
}

/// `expected_windows()`: the shape of every normal window of every source's golden session.
pub fn expected_windows() -> Result<Vec<Shape>, SystemExit> {
    let mut out = Vec::new();
    for (_, golden_name, _, _) in SOURCES {
        let reading = read_golden(golden_name)?;
        let windows = list(reading.get("session").and_then(|s| s.get("windows")));
        out.extend(
            windows
                .iter()
                .filter(|w| w.get("type").map(|t| t == "normal").unwrap_or(true))
                .map(shape),
        );
    }
    Ok(out)
}

/// `compare_tabs()`: each expected window must be one of Thoron's windows (each of Thoron's used once).
pub fn compare_tabs(expected: &[Shape], session_reading: &str) -> Vec<String> {
    let reading = match py::loads(session_reading) {
        Ok(reading) => reading,
        Err(_) => {
            return vec![format!(
                "Thoron's session could not be read: {}",
                repr(&head(session_reading, 200))
            )]
        }
    };
    let session = reading.get("session").filter(|s| py::truthy(s));
    let mut left: Vec<Shape> = list(session.and_then(|s| s.get("windows")))
        .iter()
        .filter(|w| is_source_window(w))
        .map(shape)
        .collect();
    let mut problems = Vec::new();
    for want in expected {
        match left.iter().position(|w| w == want) {
            Some(at) => {
                left.remove(at);
            }
            None => problems.push(format!(
                "a source window is not in Thoron's session as it was: {}",
                head(&want.repr(), 300)
            )),
        }
    }
    if !left.is_empty() {
        problems.push(format!(
            "{} window(s) of the test pages in Thoron's session that no source had",
            left.len()
        ));
    }
    problems
}

fn object_of(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    }
}

/// `(d.get(key) or {})` of an object.
fn object_at(map: &Map<String, Value>, key: &str) -> Map<String, Value> {
    map.get(key)
        .filter(|v| py::truthy(v))
        .map(object_of)
        .unwrap_or_default()
}

/// What each step found wrong: the imports, the tabs, the extensions and the report.
pub fn problems(found: &Results) -> Result<Steps, SystemExit> {
    let mut imported = Vec::new();
    let mut tabs = Vec::new();
    let mut extensions = Vec::new();
    let mut the_report = Vec::new();
    if py::truthy_of(found.get("error")) {
        imported.push(format!("it stopped: {}", py::str_of(found.get("error"))));
    }
    if !py::truthy_of(found.get("installed")) {
        imported.push("Thoron was not installed".to_string());
    }
    let imports = object_at(found, "imports");
    for (name, _, _, _) in SOURCES {
        let one = object_at(&imports, name);
        if !py::str_of(one.get("status")).contains("succeeded") {
            imported.push(format!(
                "{name}: the import ended with {} (chosen {}, boxes {})",
                py::repr_of(one.get("status")),
                py::repr_of(one.get("chosen")),
                py::repr_of(one.get("boxes"))
            ));
        }
    }
    if py::truthy_of(found.get("thoron_left_running")) {
        tabs.push("Thoron did not exit through DevTools' Browser.close, so its session may hold less".to_string());
    }
    let session = match found.get("session").filter(|s| py::truthy(s)) {
        Some(Value::String(text)) => text.clone(),
        Some(other) => py::str(other),
        None => String::new(),
    };
    tabs.extend(compare_tabs(&expected_windows()?, &session));
    let listed = json_of(found.get("extensions"), json!([]));
    let mut by_id: Vec<(Value, Map<String, Value>)> = Vec::new();
    for e in list(Some(&listed)) {
        if let Value::Object(e) = e {
            let id = value(e.get("id"));
            match by_id.iter_mut().find(|(k, _)| py::eq(k, &id)) {
                Some(slot) => slot.1 = e.clone(),
                None => by_id.push((id, e.clone())),
            }
        }
    }
    let store = by_id.iter().find(|(k, _)| k == STORE_EXTENSION).map(|(_, e)| e);
    match store.filter(|e| !e.is_empty()) {
        None => {
            let mut ids: Vec<Value> = by_id.iter().map(|(k, _)| k.clone()).collect();
            ids.sort_by_key(py::str);
            extensions.push(format!(
                "the store extension is not installed ({})",
                py::repr(&Value::Array(ids))
            ));
        }
        Some(store) => {
            let state = store.get("state");
            let state_ok = state.is_some_and(|s| s == "DISABLED" || s == "ENABLED");
            if !store.get("location").is_some_and(|l| l == "FROM_STORE") || !state_ok {
                extensions.push(format!(
                    "the store extension is {}, from {}",
                    py::repr_of(state),
                    py::repr_of(store.get("location"))
                ));
            } else if state.is_some_and(|s| s == "DISABLED") && object_at(store, "reasons").values().any(py::truthy) {
                // off until its access is accepted: none of the other reasons (a suspicious or damaged install, a
                // policy)
                extensions.push(format!(
                    "the store extension is off for another reason: {}",
                    py::repr_of(store.get("reasons"))
                ));
            }
        }
    }
    if by_id.iter().any(|(k, _)| k == UNPACKED_EXTENSION) {
        extensions.push("the unpacked extension was installed".to_string());
    }
    let report_found = object_of(&json_of(found.get("report"), json!({})));
    let counted = object_at(&report_found, "imported");
    let left_out = object_at(&report_found, "left_out");
    let chrome = read_golden("chrome")?;
    let want_tabs: usize = list(chrome.get("session").and_then(|s| s.get("windows")))
        .iter()
        .map(|w| list(w.get("tabs")).len())
        .sum();
    if !py::eq_of(counted.get("open_tabs"), &json!(want_tabs)) {
        the_report.push(format!(
            "open tabs counted {}, not {want_tabs}",
            py::repr_of(counted.get("open_tabs"))
        ));
    }
    if !py::eq_of(counted.get("extensions_to_install_from_the_store"), &json!(1)) {
        the_report.push(format!(
            "extensions to install counted {}",
            py::repr_of(counted.get("extensions_to_install_from_the_store"))
        ));
    }
    if !py::eq_of(left_out.get("extensions_not_from_the_store"), &json!(1)) {
        the_report.push(format!(
            "extensions left out counted {}",
            py::repr_of(left_out.get("extensions_not_from_the_store"))
        ));
    }
    let report_text = py::str_of(found.get("report"));
    if report_text.contains("127.0.0.1") || report_text.contains(STORE_EXTENSION) {
        the_report.push("the report names an address or an extension".to_string());
    }
    Ok(vec![
        ("imported".to_string(), imported),
        ("the tabs".to_string(), tabs),
        ("extensions".to_string(), extensions),
        ("the report".to_string(), the_report),
    ])
}

/// The Sandbox run: the installer, thoron-sessions.exe, the page server and the browsers' folders handed in, the
/// Sandbox started, its findings read until it is done or `timeout` seconds have passed.
pub fn run(installer: &Path, sessions: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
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
    for name in ["in/install", "out"] {
        std::fs::create_dir_all(work.join(name)).map_err(os_error)?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )
    .map_err(os_error)?;
    files::copy2(sessions, &work.join("in/thoron-sessions.exe")).map_err(os_error)?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools"))?;
    let listed = make_sources(&work.join("in/sources"))?;
    files::write_text(&work.join("in/sources.json"), &py::dumps(&Value::Array(listed))).map_err(os_error)?;
    shared::write_script(&work.join("in/run.ps1"), RUN).map_err(os_error)?;
    let config = work.join("thoron-import-tabs.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(shared::wait(&work.join("out/results.json"), timeout))
}

/// The command line of `thoron-qa-sandbox sandbox-import-tabs-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--sessions", Kind::Text)
            .required()
            .help("thoron-sessions.exe as built (target/release)"),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let description = shared::doc(DOC, "sandbox_import_tabs_check.py", "sandbox-import-tabs-check");
    let a = match shared::parse("sandbox-import-tabs-check", &description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let found = match run(
        &path("--installer"),
        &path("--sessions"),
        &shared::tools_folder(&a),
        &path("--work"),
        a.float("--timeout").unwrap_or(1800.0),
    ) {
        Ok(found) => found,
        Err(stop) => return stop.exit(err),
    };
    match problems(&found) {
        Ok(steps) => report(&steps, "IMPORT TABS CHECK", out),
        Err(stop) => stop.exit(err),
    }
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Open tabs and extensions in Settings' import from the Chromium family, on a clean Windows (ROADMAP P3.22,
P3.14). Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking on, so that an extension can come from the
Chrome Web Store) Thoron is installed for the user. Thorium, Chrome, Edge, Brave, Vivaldi and Opera are made the
way each keeps its profile, each with the golden session file of tools/migrate/tests/data/sessions (written by
that browser itself: windows, tabs with their back and forward history, pinned tabs, tab groups with names,
colours and collapsed or not), and the made-up pages they show are served again on 127.0.0.1 by
session_golden's page server (thoron-qa-sandbox-inside.exe, from `--tools`). Chrome's profile also lists one extension from the Chrome Web Store (uBlock
Origin Lite) and one unpacked. Thoron is then started with its DevTools port open on 127.0.0.1, and through it
Settings' import dialog is used as a person would, by its element ids: for each browser only **Open tabs and tab
groups** is ticked (for Chrome, **Extensions** too) and Import pressed. Then Thoron exits as from its menu
(DevTools' Browser.close), which writes every open window to its own session file, and the steps are checked:

    imported     every import ends with success
    the tabs     Thoron's session holds each source window: the same tabs in the same order, each with the same
                 pages of its history and the same current page, pinned as before, in groups with the same name,
                 colour and collapsed state, and the same selected tab
    extensions   the store extension is installed in Thoron from the store, switched off until its access is
                 accepted (or on, when it asks for none); the unpacked one is not installed
    the report   the last import's report counts the open tabs, the extension to install and the one left out,
                 and names no address

Thoron's session is read at the end by thoron-sessions.exe (`--sessions`, as built: cargo build --release).

    py -3 -I tools/qa/sandbox_import_tabs_check.py --installer <thoron_AVX2_mini_installer.exe>
        --sessions <thoron-sessions.exe> --work <scratch> [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$out = 'C:\ThoronTest\out'
$r = [ordered]@{}
function Save { $r | ConvertTo-Json -Depth 6 | Set-Content -Encoding utf8 (Join-Path $out 'results.json') }
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
function Mark($step) { $r.reached = $step; Save; Trace "step: $step" }
$port = 9334
function Tabs { try { @((Invoke-RestMethod "http://127.0.0.1:$port/json/list" -TimeoutSec 10) | Where-Object { $_.type -eq 'page' }) } catch { @() } }
function Cdp($tab, $method, $params) {
  $ws = New-Object System.Net.WebSockets.ClientWebSocket
  $none = [Threading.CancellationToken]::None
  [void]$ws.ConnectAsync([Uri]$tab.webSocketDebuggerUrl, $none).Wait(10000)
  $msg = @{ id = 1; method = $method; params = $params } | ConvertTo-Json -Compress -Depth 6
  $bytes = [Text.Encoding]::UTF8.GetBytes($msg)
  [void]$ws.SendAsync((New-Object 'ArraySegment[byte]' (,$bytes)), 'Text', $true, $none).Wait(10000)
  $buffer = New-Object byte[] 4194304
  $got = $ws.ReceiveAsync((New-Object 'ArraySegment[byte]' (,$buffer)), $none)
  [void]$got.Wait(30000)
  $text = [Text.Encoding]::UTF8.GetString($buffer, 0, $got.Result.Count)
  $ws.Dispose()
  return $text
}
function Evaluate($tab, $expression) {
  $text = Cdp $tab 'Runtime.evaluate' @{ expression = $expression; returnByValue = $true; awaitPromise = $true }
  try { return (($text | ConvertFrom-Json).result.result.value) } catch { return $text }
}
function Tool($arguments) {
  # thoron-sessions.exe with these arguments: its exit code and what it printed
  $o = Join-Path $env:TEMP 'tool-out.txt'; $e = Join-Path $env:TEMP 'tool-err.txt'
  $p = Start-Process 'C:\ThoronTest\in\thoron-sessions.exe' -ArgumentList $arguments -RedirectStandardOutput $o `
         -RedirectStandardError $e -NoNewWindow -PassThru
  $null = $p.Handle
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force; return @{ exit = 'timeout'; text = '' } }
  # the tools write UTF-8; the Sandbox's own code page is the PC's, so it is named
  return @{ exit = $p.ExitCode; text = ("$(Get-Content $o -Raw -Encoding utf8 -ErrorAction SilentlyContinue)");
           errors = ("$(Get-Content $e -Raw -Encoding utf8 -ErrorAction SilentlyContinue)") }
}
# finds the import dialog through the shadow roots of Settings
$dialog = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) return g; } return null; }; const d = deep(document, 'settings-import-data-dialog');"
$app = Join-Path $env:LOCALAPPDATA 'Thoron\Application'
$thoron = Join-Path $env:LOCALAPPDATA 'Thoron\Import tabs test'
try {
  Mark 'install'
  $copy = Join-Path $env:TEMP 'installer.exe'
  Copy-Item (Get-ChildItem 'C:\ThoronTest\in\install' -Filter '*.exe' | Select-Object -First 1).FullName $copy
  $p = Start-Process $copy -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  $null = $p.WaitForExit(300000)
  $r.installed = Test-Path (Join-Path $app 'thoron.exe')

  Mark 'the pages'
  $server = Start-Process 'C:\ThoronTest\in\tools\thoron-qa-sandbox-inside.exe' -ArgumentList 'serve-pages', '47615', '47640' `
             -PassThru -WindowStyle Hidden
  Start-Sleep -Seconds 3

  Mark 'the browsers'
  $sources = Get-Content 'C:\ThoronTest\in\sources.json' -Raw | ConvertFrom-Json
  foreach ($s in $sources) {
    $root = [Environment]::ExpandEnvironmentVariables($s.user_data)
    # into the folder itself, which may be there already (Windows comes with Edge, which makes its own)
    New-Item -ItemType Directory -Force $root | Out-Null
    Copy-Item -Recurse -Force (Join-Path (Join-Path 'C:\ThoronTest\in\sources' $s.folder) '*') $root
    $r["made_$($s.folder)"] = @(Get-ChildItem -Recurse -File $root -Filter 'Session_*' -ErrorAction SilentlyContinue | ForEach-Object { $_.FullName.Substring($root.Length) })
  }
  $r.made = @($sources | ForEach-Object { Test-Path ([Environment]::ExpandEnvironmentVariables($_.user_data)) })
  for ($i = 0; $i -lt 60; $i++) { try { [void][System.Net.Dns]::GetHostAddresses('clients2.google.com'); break } catch { Start-Sleep -Seconds 2 } }

  Mark 'Settings import'
  Start-Process (Join-Path $app 'thoron.exe') -ArgumentList "--user-data-dir=`"$thoron`"", '--no-first-run', "--remote-debugging-port=$port" | Out-Null
  Start-Sleep -Seconds 25
  $r.imports = [ordered]@{}
  foreach ($s in $sources) {
    $first = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
    if (-not $first) { $first = Tabs | Select-Object -First 1 }
    [void](Cdp $first 'Page.navigate' @{ url = 'chrome://settings/importData' })
    Start-Sleep -Seconds 6
    $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
    $one = [ordered]@{}
    if ($tab) {
      $one.chosen = Evaluate $tab "(() => { $dialog if (!d) return -2; const s = d.shadowRoot.getElementById('browserSelect'); const i = Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('$($s.name)')); if (i < 0) return -1; s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; })()"
      Start-Sleep -Seconds 2
      $wanted = if ($s.name -eq 'Chrome') { "['importDialogOpenTabs', 'importDialogExtensions']" } else { "['importDialogOpenTabs']" }
      $one.boxes = Evaluate $tab "(() => { $dialog const want = $wanted; const boxes = Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c => !c.hidden); boxes.forEach(c => c.checked = want.includes(c.id)); return JSON.stringify(boxes.filter(c => c.checked).map(c => c.id)); })()"
      $one.pressed = Evaluate $tab "(() => { $dialog d.shadowRoot.getElementById('import').click(); return 'pressed'; })()"
      $end = (Get-Date).AddSeconds(90)
      do { Start-Sleep -Seconds 3; $status = Evaluate $tab "(() => { $dialog return d ? String(d.importStatus_) : 'no dialog'; })()" } while ($status -notmatch 'succeeded|failed' -and (Get-Date) -lt $end)
      $one.status = $status
      $one.pages_after = @(Tabs).Count
    }
    $r.imports[$s.name] = $one
    Save
  }

  Mark 'extensions'
  Start-Sleep -Seconds 60
  $tab = Tabs | Where-Object { $_.url -like 'chrome://settings*' } | Select-Object -First 1
  if ($tab) {
    [void](Cdp $tab 'Page.navigate' @{ url = 'chrome://extensions/' })
    Start-Sleep -Seconds 6
    $ext = Tabs | Where-Object { $_.url -like 'chrome://extensions*' } | Select-Object -First 1
    if ($ext) {
      $r.extensions = Evaluate $ext "chrome.developerPrivate.getExtensionsInfo({includeDisabled: true}).then(list => JSON.stringify(list.map(e => ({id: e.id, state: e.state, location: e.location, reasons: e.disableReasons}))))"
    }
  }

  Mark 'exit'
  # a normal exit of the whole browser through DevTools, as from its menu: every window stays in its session
  try { $browser = Invoke-RestMethod "http://127.0.0.1:$port/json/version" -TimeoutSec 10; [void](Cdp $browser 'Browser.close' @{}) } catch {}
  $end = (Get-Date).AddSeconds(60); while ((Get-Process thoron -ErrorAction SilentlyContinue) -and (Get-Date) -lt $end) { Start-Sleep -Seconds 1 }
  $r.thoron_left_running = [bool](Get-Process thoron -ErrorAction SilentlyContinue)
  Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
  Start-Sleep -Seconds 3
  Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue

  Mark 'the tabs'
  $t = Tool @('read', '--profile', ('"' + (Join-Path $thoron 'Default') + '"'))
  $r.session_exit = $t.exit
  $r.session = $t.text
  $r.session_errors = $t.errors
  $r.report = "$(Get-Content (Join-Path $thoron 'Default\Thoron import report.json') -Raw -ErrorAction SilentlyContinue)"
} catch {
  $r.error = "$_"
}
$r.done = $true
Save
Start-Sleep -Seconds 2
shutdown.exe /s /t 0
"#;
