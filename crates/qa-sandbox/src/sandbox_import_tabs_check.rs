// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-import-tabs-check`: open tabs and extensions in Settings' import from the Chromium
//! family, on a clean Windows (ROADMAP P3.22, P3.14). Its description is [`DOC`], its help.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server; this one
//! hands in thoron-qa-sandbox-inside.exe (`serve-pages 47615 47640`) from `--tools`. The golden session files are
//! read from the repository (tools/migrate/tests/data/sessions), found from the current folder or this program's.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `import-tabs-logon` of the
//! same program. On purpose unlike the script: it waits for Settings' import dialog to come before it uses it, and
//! for chrome://extensions to be ready before it asks it; a DevTools answer that has not come after 30 s is an
//! error (the script waited for ever).

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::{self, Ps};
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::{Error, Result as QaResult};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::sandbox_vivaldi_opera_check::wsb as networking_wsb;

use crate::logon::{self, Start, System};
use crate::sandbox_import_chrome_firefox_check::tool_in;
use crate::sandbox_import_extensions_check::{choose_browser, dialog_there, press_import, DIALOG, DIALOG_LIMIT};
use crate::sandbox_import_guide_check::{head, json_of, need, os_error, report, repr, Steps};
use crate::shared::{self, Inside, SystemExit};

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
        Some(Value::List(items)) => items,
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

fn object_of(value: &Value) -> Map {
    match value {
        Value::Map(map) => map.clone(),
        _ => Map::new(),
    }
}

/// `(d.get(key) or {})` of an object.
fn object_at(map: &Map, key: &str) -> Map {
    map.get(key)
        .filter(|v| py::truthy(v))
        .map(object_of)
        .unwrap_or_default()
}

/// `any((store.get("reasons") or {}).values())`: Python's AttributeError for reasons that are not a dict.
fn reasons_given(reasons: Option<&Value>) -> QaResult<bool> {
    match &py::or_else(reasons.cloned().unwrap_or(Value::Null), json!({})) {
        Value::Map(map) => Ok(map.values().any(py::truthy)),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'values'",
            other.type_name()
        ))),
    }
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
        Some(Value::Str(text)) => text.to_string_lossy(),
        Some(other) => py::str(other),
        None => String::new(),
    };
    tabs.extend(compare_tabs(&expected_windows()?, &session));
    // Python's errors on what the browser gave end the check as its uncaught exception did: its last line, exit 1
    let raised = |e: Error| SystemExit(e.line());
    // `{e.get("id"): e for e in listed if isinstance(e, dict)}`: Python's iteration, a key that must hash
    let listed = json_of(found.get("extensions"), json!([]));
    let mut by_id: Vec<(Value, Map)> = Vec::new();
    for e in py::iter_of(&listed).map_err(raised)? {
        if let Value::Map(e) = &e {
            let id = py::hashable(&value(e.get("id"))).map_err(raised)?.clone();
            match by_id.iter_mut().find(|(k, _)| py::eq(k, &id)) {
                Some(slot) => slot.1 = e.clone(),
                None => by_id.push((id, e.clone())),
            }
        }
    }
    let store = by_id.iter().find(|(k, _)| k == STORE_EXTENSION).map(|(_, e)| e);
    match store.filter(|e| !e.is_empty()) {
        None => {
            // `sorted(by_id)`: keys of mixed types are Python's TypeError
            let ids = Value::List(by_id.iter().map(|(k, _)| k.clone()).collect());
            let ids = py::sorted(&ids).map_err(raised)?;
            extensions.push(format!(
                "the store extension is not installed ({})",
                py::repr(&Value::List(ids))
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
            } else if state.is_some_and(|s| s == "DISABLED") && reasons_given(store.get("reasons")).map_err(raised)? {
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
    // `report.get("imported") or {}`, `report.get("left_out") or {}` and their gets: Python's AttributeError for
    // what is not a dict
    let report_found = json_of(found.get("report"), json!({}));
    let counted = py::or_else(
        py::get_of(&report_found, "imported")
            .map_err(raised)?
            .cloned()
            .unwrap_or(Value::Null),
        json!({}),
    );
    let left_out = py::or_else(
        py::get_of(&report_found, "left_out")
            .map_err(raised)?
            .cloned()
            .unwrap_or(Value::Null),
        json!({}),
    );
    let count = |of: &Value, key: &str| py::get_of(of, key).map(|v| v.cloned()).map_err(raised);
    let open_tabs = count(&counted, "open_tabs")?;
    let to_install = count(&counted, "extensions_to_install_from_the_store")?;
    let not_from_store = count(&left_out, "extensions_not_from_the_store")?;
    let chrome = read_golden("chrome")?;
    let want_tabs: usize = list(chrome.get("session").and_then(|s| s.get("windows")))
        .iter()
        .map(|w| list(w.get("tabs")).len())
        .sum();
    if !py::eq_of(open_tabs.as_ref(), &json!(want_tabs)) {
        the_report.push(format!(
            "open tabs counted {}, not {want_tabs}",
            py::repr_of(open_tabs.as_ref())
        ));
    }
    if !py::eq_of(to_install.as_ref(), &json!(1)) {
        the_report.push(format!(
            "extensions to install counted {}",
            py::repr_of(to_install.as_ref())
        ));
    }
    if !py::eq_of(not_from_store.as_ref(), &json!(1)) {
        the_report.push(format!(
            "extensions left out counted {}",
            py::repr_of(not_from_store.as_ref())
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
    files::write_text(&work.join("in/sources.json"), &py::dumps(&Value::List(listed))).map_err(os_error)?;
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
    let description = DOC;
    let a = match shared::parse("sandbox-import-tabs-check", description, &opts, argv, out, err) {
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

    thoron-qa-sandbox sandbox-import-tabs-check --installer <thoron_AVX2_mini_installer.exe>
        --sessions <thoron-sessions.exe> --work <scratch> [--tools <folder>]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "import-tabs-logon";

/// The Sandbox's configuration: thoron-qa's with networking on, with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    networking_wsb(work, &logon::logon_command(LOGON))
}
/// The program's commands inside the Sandbox.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// Thoron's DevTools port for the imports.
pub const PORT: u16 = 9334;
/// The name looked up until the Sandbox's network answers (the store extension comes from it).
pub const STORE_HOST: &str = "clients2.google.com";
/// The buffer the script's ClientWebSocket read an answer into, and how long it waited for one.
pub const CDP_BUFFER: usize = 4_194_304;
pub const CDP_SECONDS: f64 = 30.0;
/// What the script's `$r.made` threw when sources.json could not be read: `$null | ForEach-Object` runs once.
pub const EXPAND_NULL: &str =
    "Exception calling \"ExpandEnvironmentVariables\" with \"1\" argument(s): \"Value cannot be null.\r\nParameter \
     name: name\"";
/// What chrome://extensions knows of every extension: its id, state, where it came from and why it is off.
pub const EXTENSIONS_INFO: &str = "chrome.developerPrivate.getExtensionsInfo({includeDisabled: true}).then(list => \
                                   JSON.stringify(list.map(e => ({id: e.id, state: e.state, location: e.location, \
                                   reasons: e.disableReasons}))))";
/// chrome://extensions ready to be asked (not in the script).
pub const EXTENSIONS_READY: &str =
    "document.readyState === 'complete' && typeof chrome !== 'undefined' && !!chrome.developerPrivate";
/// How long chrome://extensions may take to be ready, in milliseconds.
pub const READY_LIMIT: i64 = 30_000;

/// The boxes ticked for a browser (`$s.name -eq 'Chrome'`, case ignored): open tabs, and Chrome's extensions.
pub fn wanted(name: &str) -> &'static str {
    if name.to_lowercase() == "chrome" {
        "['importDialogOpenTabs', 'importDialogExtensions']"
    } else {
        "['importDialogOpenTabs']"
    }
}

/// The boxes of the dialog that show, ticked when wanted and else not; the ids of those ticked.
pub fn tick_boxes(name: &str) -> String {
    format!(
        "(() => {{ {DIALOG} const want = {}; const boxes = \
         Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c => !c.hidden); boxes.forEach(c => \
         c.checked = want.includes(c.id)); return JSON.stringify(boxes.filter(c => c.checked).map(c => c.id)); \
         }})()",
        wanted(name)
    )
}

/// The import's state as the dialog holds it, 'no dialog' without one.
pub fn import_status() -> String {
    format!("(() => {{ {DIALOG} return d ? String(d.importStatus_) : 'no dialog'; }})()")
}

/// `import-tabs-logon`, what the Sandbox runs at logon (run.ps1 was): Thoron installed; the page server started;
/// each browser's folder made; Settings' import used through DevTools for each browser; the extensions read; Thoron
/// ended through DevTools and its session read by thoron-sessions.exe. Each step is written to out\results.json as
/// it is reached (its time to out\trace.txt); a step that threw ends the steps with its message as `error`; then
/// the PC is shut down. Under any other account than the Sandbox's it stops at once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    system.sleep(2000);
    if let Err(e) = system.run_quiet("shutdown.exe", &["/s", "/t", "0"]) {
        eprintln!("{}", logon::not_run("shutdown.exe", &e));
    }
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 6.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 6);
}

/// The script's `Mark`: the step reached, saved and traced.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), &format!("step: {step}"));
}

/// The script's `Evaluate`, with its socket's buffer and wait.
fn evaluate(system: &dyn System, tab: &Value, expression: &str) -> std::result::Result<Ps, String> {
    logon::evaluate(system, tab, expression, CDP_BUFFER, CDP_SECONDS)
}

/// `[void](Cdp $tab 'Page.navigate' @{ url = <url> })`.
fn navigate(system: &dyn System, tab: &Value, url: &str) -> std::result::Result<(), String> {
    logon::cdp(
        system,
        tab,
        "Page.navigate",
        json!({ "url": url }),
        CDP_BUFFER,
        CDP_SECONDS,
    )
    .map(|_| ())
}

/// `Get-Content C:\ThoronTest\in\sources.json -Raw | ConvertFrom-Json`: the browsers (one that is not in a list
/// is still one). None: the file could not be read, so nothing came down the pipe. Err: it is not JSON (the PC
/// side writes it, so this is not met).
pub(crate) fn read_sources(system: &dyn System) -> std::result::Result<Option<Vec<Ps>>, String> {
    let path = logon::inside_path(&["in", "sources.json"]);
    let Some(text) = logon::read_text_default(system, &path) else {
        eprintln!("Get-Content : Cannot find path '{path}' because it does not exist.");
        return Ok(None);
    };
    match powershell::convert_from_json(&text)? {
        Ps::List(sources) => Ok(Some(sources)),
        Ps::Null => Ok(Some(Vec::new())),
        one => Ok(Some(vec![one])),
    }
}

/// `"$($s.<key>)"`.
fn field(source: &Ps, key: &str) -> String {
    source.get(key).map(Ps::text).unwrap_or_default()
}

/// `[Environment]::ExpandEnvironmentVariables($s.user_data)`. Err: it was $null.
fn user_data(system: &dyn System, source: &Ps) -> std::result::Result<String, String> {
    match source.get("user_data") {
        None | Some(Ps::Null) => Err(EXPAND_NULL.into()),
        Some(value) => Ok(logon::expand_variables(&value.text(), &|name| {
            let value = system.env(name);
            (!value.is_empty()).then_some(value)
        })),
    }
}

/// `Copy-Item -Recurse -Force (Join-Path <from> '*') <to>`: each item of `from` copied into `to`, a folder that is
/// there already taken into (its files replaced, the others kept, measured). What failed is written and passed by.
fn copy_into(system: &dyn System, from: &str, to: &str) {
    let items = match system.list(from) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("Copy-Item : {}", logon::system_message(&e));
            return;
        }
    };
    for item in items {
        let source = logon::join(from, &item.name);
        let copied = if item.folder {
            system.copy_tree(&source, to)
        } else {
            system.copy(&source, &logon::join(to, &item.name))
        };
        if let Err(e) = copied {
            eprintln!("Copy-Item : {}", logon::system_message(&e));
        }
    }
}

/// `@(Get-ChildItem -Recurse -File <root> -Filter 'Session_*' -ErrorAction SilentlyContinue | ForEach-Object {
/// $_.FullName.Substring($root.Length) })`, in the order PowerShell walks them ([`logon::walk`]).
fn session_files(system: &dyn System, root: &str) -> Ps {
    Ps::List(
        logon::walk(system, root)
            .into_iter()
            .filter(|(_, item)| !item.folder && item.name.to_lowercase().starts_with("session_"))
            .map(|(path, _)| Ps::Str(path.get(root.len()..).unwrap_or_default().to_string()))
            .collect(),
    )
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps) -> std::result::Result<(), String> {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let thoron = logon::join(&local, r"Thoron\Import tabs test");

    mark(system, r, "install");
    let copy = logon::join(&system.env("TEMP"), "installer.exe");
    let installer =
        logon::first_named(system, &logon::inside_path(&["in", "install"]), ".exe").ok_or(logon::NULL_PATH)?;
    if let Err(e) = system.copy(&installer, &copy) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    let args = ["--silent", "--do-not-launch-chrome"].map(String::from);
    let p = system
        .start(&copy, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(300_000));
    r.set("installed", Ps::Bool(system.exists(&logon::join(&app, "thoron.exe"))));

    mark(system, r, "the pages");
    let how = Start {
        hidden: true,
        ..Start::default()
    };
    let mut args = vec!["serve-pages".to_string()];
    args.extend(PORTS.iter().map(u16::to_string));
    let server = system
        .start(&logon::inside_program(), &args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(3000);

    mark(system, r, "the browsers");
    let sources = read_sources(system)?;
    for s in sources.iter().flatten() {
        let root = user_data(system, s)?;
        // into the folder itself, which may be there already (Windows comes with Edge, which makes its own)
        if let Err(e) = system.make_dirs(&root) {
            eprintln!("New-Item : {}", logon::system_message(&e));
        }
        copy_into(
            system,
            &logon::inside_path(&["in", "sources", &field(s, "folder")]),
            &root,
        );
        r.set(format!("made_{}", field(s, "folder")), session_files(system, &root));
    }
    let Some(listed) = &sources else {
        return Err(EXPAND_NULL.into());
    };
    let mut made = Vec::new();
    for s in listed {
        made.push(Ps::Bool(system.exists(&user_data(system, s)?)));
    }
    r.set("made", Ps::List(made));
    for _ in 0..60 {
        if system.resolves(STORE_HOST) {
            break;
        }
        system.sleep(2000);
    }

    mark(system, r, "Settings import");
    let args = [
        format!("--user-data-dir=\"{thoron}\""),
        "--no-first-run".into(),
        format!("--remote-debugging-port={PORT}"),
    ];
    system
        .start(&logon::join(&app, "thoron.exe"), &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    let mut imports = Ps::Ordered(Vec::new());
    r.set("imports", imports.clone());
    for s in listed {
        let name = field(s, "name");
        let tabs = logon::page_tabs(system, PORT);
        let first = match logon::tab_like(&tabs, "chrome://settings") {
            Some(tab) => tab.clone(),
            None => logon::page_tabs(system, PORT).into_iter().next().unwrap_or(Value::Null),
        };
        navigate(system, &first, "chrome://settings/importData")?;
        system.sleep(6000);
        let tabs = logon::page_tabs(system, PORT);
        let mut one = Ps::Ordered(Vec::new());
        if let Some(tab) = logon::tab_like(&tabs, "chrome://settings") {
            // unlike the script: the dialog may take its time to come (then the steps go on as before)
            let end = system.now_ms() + DIALOG_LIMIT;
            while evaluate(system, tab, &dialog_there())? != Ps::Bool(true) && system.now_ms() < end {
                system.sleep(500);
            }
            one.set("chosen", evaluate(system, tab, &choose_browser(&name))?);
            system.sleep(2000);
            one.set("boxes", evaluate(system, tab, &tick_boxes(&name))?);
            one.set("pressed", evaluate(system, tab, &press_import())?);
            let end = system.now_ms() + 90_000;
            let status = loop {
                system.sleep(3000);
                let status = evaluate(system, tab, &import_status())?;
                let text = status.text().to_lowercase();
                if text.contains("succeeded") || text.contains("failed") || system.now_ms() >= end {
                    break status;
                }
            };
            one.set("status", status);
            one.set("pages_after", Ps::Int(logon::page_tabs(system, PORT).len() as i64));
        }
        imports.set(name, one);
        r.set("imports", imports.clone());
        save(system, r);
    }

    mark(system, r, "extensions");
    system.sleep(60_000);
    let tabs = logon::page_tabs(system, PORT);
    if let Some(tab) = logon::tab_like(&tabs, "chrome://settings") {
        navigate(system, tab, "chrome://extensions/")?;
        system.sleep(6000);
        let tabs = logon::page_tabs(system, PORT);
        if let Some(page) = logon::tab_like(&tabs, "chrome://extensions") {
            // unlike the script: the page may take its time to be ready (then it is asked as before)
            let end = system.now_ms() + READY_LIMIT;
            while evaluate(system, page, EXTENSIONS_READY)? != Ps::Bool(true) && system.now_ms() < end {
                system.sleep(500);
            }
            r.set("extensions", evaluate(system, page, EXTENSIONS_INFO)?);
        }
    }

    mark(system, r, "exit");
    // a normal exit of the whole browser through DevTools, as from its menu: every window stays in its session
    if let Ok(browser) = system.rest_json(&format!("http://127.0.0.1:{PORT}/json/version"), 10.0) {
        let _ = logon::cdp(system, &browser, "Browser.close", json!({}), CDP_BUFFER, CDP_SECONDS);
    }
    let end = system.now_ms() + 60_000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    r.set("thoron_left_running", Ps::Bool(system.running("thoron")));
    system.kill_named("thoron");
    system.sleep(3000);
    system.kill(server);

    mark(system, r, "the tabs");
    let program = logon::inside_path(&["in", "thoron-sessions.exe"]);
    let args = [
        "read".to_string(),
        "--profile".to_string(),
        format!("\"{}\"", logon::join(&thoron, "Default")),
    ];
    let t = tool_in(system, &program, &args, None)?;
    // the script's answer for a run that timed out had no errors at all
    let errors = if t.exit == Ps::from("timeout") {
        Ps::Null
    } else {
        Ps::Str(t.errors)
    };
    r.set("session_exit", t.exit);
    r.set("session", Ps::Str(t.text));
    r.set("session_errors", errors);
    let report = logon::join(&thoron, r"Default\Thoron import report.json");
    r.set(
        "report",
        Ps::Str(logon::read_text_default(system, &report).unwrap_or_default()),
    );
    Ok(())
}
