// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-import-extensions-check`: extensions in Settings' import from another browser, on a clean
//! Windows (ROADMAP P3.14; I5 of docs/security/THREAT_MODEL.md). Its description is [`DOC`], its help.
//!
//! The Python check copied Python into the Sandbox to write the Thorium profile's extension entry and to look
//! into both profiles afterwards (its data script); that is `thoron-qa-sandbox-inside extensions-data write|read
//! <user data folder>` now ([`extensions_data`]), handed in from `--tools`.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `import-extensions-logon`
//! of the same program. On purpose unlike the script: it waits for Settings' import dialog to come before it
//! uses it, a DevTools answer that has not come after 20 s is an error (the script waited for ever), the
//! programs' error lines are kept as written ([`inside`]), and the store's address is asked through WinHTTP.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson;
use thoron_common::pyjson::{json, Value};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{wsb as sandbox_wsb, Results};
use thoron_qa::uia::{Condition, Desktop, Element, Failure, Scope};

use crate::logon::{self, Start, System};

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
pub const INSIDE: &[Inside] = &[("extensions-data", extensions_data), (LOGON, logon_main)];

/// `extensions-data write|read <user data folder>`: the data script of the Python check, on stdout and stderr.
pub fn extensions_data(argv: &[String]) -> u8 {
    let (mut out, mut err) = (std::io::stdout(), std::io::stderr());
    extensions_data_to(argv, &mut out, &mut err)
}

fn failed(err: &mut dyn Write, e: impl std::fmt::Display) -> u8 {
    let _ = writeln!(err, "{e}");
    1
}

/// A JSON file read as the data script read it (`json.loads(path.read_text(encoding="utf-8"))`), or the last line of
/// the traceback Python printed.
fn read_json(path: &Path) -> Result<pyjson::Value, String> {
    let text = files::read_text_py(path).map_err(|e| match e {
        thoron_qa::Error::Value(text) => format!("UnicodeDecodeError: {text}"),
        other => other.line(),
    })?;
    pyjson::loads(&text).map_err(|e| format!("{}: {e}", e.qualified_name()))
}

/// `value.setdefault(key, {})` of the data script: the value there (or a new object), or Python's AttributeError.
fn setdefault<'a>(value: &'a mut pyjson::Value, key: &str) -> Result<&'a mut pyjson::Value, String> {
    let name = value.type_name();
    let pyjson::Value::Map(pairs) = value else {
        return Err(format!("AttributeError: '{name}' object has no attribute 'setdefault'"));
    };
    let at = match pairs.iter().position(|(k, _)| *k == key) {
        Some(at) => at,
        None => {
            pairs.push((key.into(), pyjson::Value::Map(Default::default())));
            pairs.len() - 1
        }
    };
    Ok(&mut pairs[at].1)
}

/// `value.get(key)` of the data script (`default` when it is not there), or Python's AttributeError for a value that is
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
/// the data script stopped with a traceback, the last line of it is on stderr and the exit status is 1.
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

/// What the data script printed, or the last line of its traceback.
fn extensions_data_text(mode: &str, folder: &Path) -> Result<String, String> {
    let profile = folder.join("Default");
    let prefs = profile.join("Preferences");
    let mut data = if prefs.is_file() {
        read_json(&prefs)?
    } else {
        pyjson::Value::Map(Default::default())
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
    let empty = pyjson::Value::Map(Default::default());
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
        Some(Value::Str(text)) => vec![Value::Str(text.clone())],
        Some(Value::List(items)) => items.clone(),
        Some(Value::Map(map)) => map.keys().map(|k| Value::Str(k.clone())).collect(),
        _ => Vec::new(),
    }
}

/// `part in s` of Python for what `_names()` gives: a part of a text, an item of a list, a key of a dict.
fn within(part: &str, s: &Value) -> bool {
    match s {
        Value::Str(text) => text.contains(part),
        Value::List(items) => items.iter().any(|item| item.as_str() == Some(part)),
        Value::Map(map) => map.contains_key(part),
        _ => false,
    }
}

/// `d.get(key)` of a JSON object (None for anything else).
fn get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    value.as_object().and_then(|o| o.get(key))
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Result<Steps, SystemExit> {
    judged(r).map_err(|e| SystemExit(e.line()))
}

/// `name in s` as Python runs it for a name of any type.
fn has(name: &Value, s: &Value) -> thoron_qa::error::Result<bool> {
    match (name, s) {
        (Value::Str(name), Value::Str(_)) => py::in_of(&name.to_string_lossy(), s),
        (other, Value::Str(_)) => Err(thoron_qa::Error::Type(format!(
            "'in <string>' requires string as left operand, not {}",
            other.type_name()
        ))),
        (name, Value::List(items)) => Ok(py::contains(items, name)),
        (name, Value::Map(map)) => Ok(match py::hashable(name)? {
            Value::Str(key) => map.get(key).is_some(),
            _ => false,
        }),
        (_, other) => Err(thoron_qa::Error::Type(format!(
            "argument of type '{}' is not iterable",
            other.type_name()
        ))),
    }
}

/// [`problems`], with Python's errors for what the report, the page and the probes gave.
fn judged(r: &Results) -> thoron_qa::error::Result<Steps> {
    let mut out = Steps::new();
    if py::truthy_of(r.get("error")) {
        let error = py::str_of(r.get("error"));
        check(&mut out, "script", false, || format!("it stopped: {error}"));
    }
    let before = json_of(r.get("thorium_before"), json!({}));
    check(
        &mut out,
        "setup",
        py::truthy_of(r.get("installed")) && matches!(py::get_of(&before, "listed")?, Some(Value::Bool(true))),
        || {
            format!(
                "Thoron was not installed, or the Thorium profile does not list the extension: {}",
                py::repr_of(r.get("thorium_before"))
            )
        },
    );
    let found_report = json_of(r.get("report"), json!({}));
    let imported = py::or_else(
        py::get_of(&found_report, "imported")?.cloned().unwrap_or(Value::Null),
        json!({}),
    );
    check(
        &mut out,
        "import",
        py::str_of(r.get("status")).contains("succeeded"),
        || format!("the import ended with {}", py::repr_of(r.get("status"))),
    );
    let count = py::get_of(&imported, "extensions_to_install_from_the_store")?
        .cloned()
        .unwrap_or(json!(0));
    check(&mut out, "import", at_least(&count, 1)?, || {
        format!(
            "the import report counts no extension: {}",
            repr(&head(&py::str_of(r.get("report")), 200))
        )
    });
    let found = json_of(r.get("extension"), json!([])).into_list().unwrap_or_default();
    // `len(found) == 1 and bool(found[0].get("name"))`
    let installed = found.len() == 1 && py::truthy_of(py::get_of(&found[0], "name")?);
    check(&mut out, "installed", installed, || {
        format!(
            "the extension did not come from the store into Thoron (store answered {}): {}",
            py::repr_of(r.get("store_reachable")),
            py::repr_of(r.get("extension"))
        )
    });
    let after = json_of(r.get("thoron_after"), json!({}));
    let reasons: Vec<Value> = match get(&after, "disable_reasons") {
        Some(Value::List(items)) => items.clone(),
        Some(n @ Value::Int(_)) => vec![n.clone()],
        Some(Value::Bool(b)) => vec![Value::Bool(*b)],
        _ => Vec::new(),
    };
    let mut bits = 0i64;
    for reason in &reasons {
        bits |= match reason {
            n @ Value::Int(_) => n.as_i64().unwrap_or(0),
            Value::Bool(b) => i64::from(*b),
            _ => 0,
        };
    }
    let off = !found.is_empty() && py::eq_of(py::get_of(&found[0], "state")?, &json!("DISABLED"));
    check(&mut out, "off", off, || {
        format!(
            "the extension is not off in Thoron: {}",
            py::repr_of(r.get("extension"))
        )
    });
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
    // `found[0].get("name", "") if found else ""`, then `name in s` for each entry seen
    let name = match found.first() {
        Some(first) => py::get_of(first, "name")?.cloned().unwrap_or_else(|| json!("")),
        None => json!(""),
    };
    let mut seen = names(r.get("menu"));
    seen.extend(names(r.get("bubble")));
    let mut named = false;
    if py::truthy(&name) {
        for s in &seen {
            if has(&name, s)? && within("added remotely", s) {
                named = true;
                break;
            }
        }
    }
    check(&mut out, "named", named, || {
        format!(
            "no menu entry names {} as added remotely: {}",
            py::repr(&name),
            py::repr(&Value::List(seen.clone()))
        )
    });
    let source = json_of(r.get("thorium_after"), json!({}));
    check(
        &mut out,
        "the source",
        matches!(py::get_of(&source, "listed")?, Some(Value::Bool(true))),
        || {
            format!(
                "Thorium's profile no longer lists the extension: {}",
                py::repr_of(r.get("thorium_after"))
            )
        },
    );
    Ok(out)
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
    let config = work.join("thoron-import-extensions.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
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
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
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
    match problems(&found) {
        Ok(steps) => report(&steps, "IMPORT EXTENSIONS CHECK", out),
        Err(stop) => stop.exit(err),
    }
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

    thoron-qa-sandbox sandbox-import-extensions-check --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
        [--tools <folder>]
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "import-extensions-logon";

/// The Sandbox's configuration: thoron-qa's with [`LOGON`] at logon, and the network on: the extension comes
/// from the Chrome Web Store (the one check with the Sandbox's network on).
pub fn wsb(work: &Path) -> String {
    sandbox_wsb(work, &logon::logon_command(LOGON))
        .replace("<Networking>Disable</Networking>", "<Networking>Enable</Networking>")
}
/// Thoron's DevTools port for the import.
pub const PORT: u16 = 9334;
/// The store's update address, asked once to see whether the Sandbox reaches it.
pub const STORE_URL: &str = "https://clients2.google.com/service/update2/crx";
/// The script's `$dialog`: Settings' import dialog found through every shadow root of the page, as `d`.
pub const DIALOG: &str = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e \
                          of root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if \
                          (g) return g; } return null; }; const d = deep(document, 'settings-import-data-dialog');";
/// Settings' import dialog opened in the first tab.
pub const GO: &str = "location.href = 'chrome://settings/importData'; 'going'";
/// The words of the menu's entry for an extension added remotely.
pub const ADDED: &str = "added remotely";
/// How long the import dialog may take to come before it is used, in milliseconds.
pub const DIALOG_LIMIT: i64 = 30_000;
/// The buffer the script's ClientWebSocket read an answer into, and how long it waited for one.
pub const CDP_BUFFER: usize = 1_048_576;
pub const CDP_SECONDS: f64 = 20.0;

/// Whether the dialog is there (not in the script).
pub fn dialog_there() -> String {
    format!("(() => {{ {DIALOG} return !!d; }})()")
}

/// Thorium chosen in the dialog's list: its index, -1 when it is not listed, -2 with no dialog.
pub fn choose() -> String {
    choose_browser("Thorium")
}

/// The browser whose name Settings lists starting with `name` chosen in the dialog's list: its index, -1 when it
/// is not listed, -2 with no dialog.
pub fn choose_browser(name: &str) -> String {
    format!(
        "(() => {{ {DIALOG} if (!d) return -2; const s = d.shadowRoot.getElementById('browserSelect'); const i = \
         Array.from(s.options).findIndex(o => o.textContent.trim().startsWith('{name}')); if (i < 0) return -1; \
         s.selectedIndex = i; s.dispatchEvent(new Event('change')); return i; }})()"
    )
}

/// Every box of the dialog that shows ticked; their ids.
pub fn tick_boxes() -> String {
    format!(
        "(() => {{ {DIALOG} const boxes = Array.from(d.shadowRoot.querySelectorAll('settings-checkbox')).filter(c \
         => !c.hidden); boxes.forEach(c => c.checked = true); return JSON.stringify(boxes.map(c => c.id)); }})()"
    )
}

/// The dialog's Import button pressed.
pub fn press_import() -> String {
    format!("(() => {{ {DIALOG} d.shadowRoot.getElementById('import').click(); return 'pressed'; }})()")
}

/// The import's state as the dialog holds it.
pub fn import_status() -> String {
    format!("(() => {{ {DIALOG} return String(d.importStatus_); }})()")
}

/// What chrome://extensions knows of the extension: its name, state and where it came from.
pub fn extension_info() -> String {
    format!(
        "chrome.developerPrivate.getExtensionsInfo({{includeDisabled: true, includeTerminated: true}}).then(l => \
         JSON.stringify(l.filter(e => e.id === '{EXTENSION}').map(e => ({{name: e.name, state: e.state, location: \
         e.location}}))))"
    )
}

/// `import-extensions-logon`, what the Sandbox runs at logon (run.ps1 was): Thoron installed; a Thorium profile
/// made and given the store extension (`extensions-data write`); Settings' import used through DevTools; the
/// extension waited for; Thoron's menu read through UI Automation; both profiles read back. Each step is written
/// to out\results.json as it is reached (its time to out\trace.txt); a step that threw ends the steps with its
/// message as `error`; then the PC is shut down. Under any other account than the Sandbox's it stops at once.
pub fn logon<D: Desktop>(system: &dyn System, desktop: &D, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = steps(system, desktop, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    save(system, &r);
    logon::trace(system, &logon::inside_path(&["out"]), "done");
    system.stop_computer();
    0
}

#[cfg(windows)]
fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &logon::screen(), &mut io::stdout())
}

/// UI Automation is Windows' own, and so is the Sandbox.
#[cfg(not(windows))]
fn logon_main(_args: &[String]) -> u8 {
    let _ = writeln!(io::stdout(), "only inside Windows Sandbox");
    2
}

/// The script's `Save`: the findings so far, ConvertTo-Json -Depth 5.
fn save(system: &dyn System, r: &Ps) {
    logon::save(system, &logon::inside_path(&["out", "results.json"]), r, 5);
}

/// The script's `Mark`: the step reached, saved and traced.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
    logon::trace(system, &logon::inside_path(&["out"]), &format!("step: {step}"));
}

/// The script's `Evaluate`: Runtime.evaluate in a tab (a promise waited for), and the value of the answer as
/// ConvertFrom-Json gives it; the answer's text when it is not JSON. Err: what threw.
pub fn evaluate(system: &dyn System, tab: &Value, expression: &str) -> std::result::Result<Ps, String> {
    logon::evaluate(system, tab, expression, CDP_BUFFER, CDP_SECONDS)
}

/// The script's `Inside` ([`logon::run_inside`]).
fn inside(system: &dyn System, args: &[&str]) -> std::result::Result<Ps, String> {
    logon::run_inside(system, args)
}

/// The script's `Ours`: the ids of the browser's processes started on the import's profile.
fn ours(system: &dyn System) -> Vec<u32> {
    logon::command_pids(system, "thoron.exe", "Import test")
}

fn uia_failed(failure: Failure) -> String {
    failure.to_string()
}

/// The script's `Named`: the names of every element of the browser's windows (its menus are windows of their
/// own) that hold these words (case ignored), each once (case kept), in the order found. Err: what threw.
fn named<D: Desktop>(system: &dyn System, desktop: &D, words: &str) -> std::result::Result<Ps, String> {
    let ids = ours(system);
    let root = desktop.root().map_err(uia_failed)?;
    let mut tops = Vec::new();
    for top in root.find_all(Scope::Children, Condition::True).map_err(uia_failed)? {
        if ids.contains(&top.process_id().map_err(uia_failed)?) {
            tops.push(top);
        }
    }
    let words = words.to_lowercase();
    let mut found: Vec<String> = Vec::new();
    for top in tops {
        // TreeScope.Subtree: the window itself, then all that is in it
        let mut names = vec![top.name().map_err(uia_failed)?];
        for element in top.find_all(Scope::Descendants, Condition::True).map_err(uia_failed)? {
            names.push(element.name().map_err(uia_failed)?);
        }
        for name in names {
            // Select-Object -Unique: the same text once, case kept apart
            if !name.is_empty() && name.to_lowercase().contains(&words) && !found.contains(&name) {
                found.push(name);
            }
        }
    }
    Ok(Ps::List(found.into_iter().map(Ps::Str).collect()))
}

/// The script's `CloseAll`: each browser window closed as a person closes it, up to 30 s for the browser to end,
/// whatever still runs ended, then 3 s.
fn close_all(system: &dyn System) {
    for window in system.main_windows("thoron") {
        system.close_window(window);
    }
    let end = system.now_ms() + 30_000;
    while system.running("thoron") && system.now_ms() < end {
        system.sleep(1000);
    }
    system.kill_named("thoron");
    system.sleep(3000);
}

/// `try { (Invoke-WebRequest <store> -UseBasicParsing -TimeoutSec 20).StatusCode } catch {
/// "$($_.Exception.Message)" }`: the store's status, or why it could not be had.
pub fn store_reachable(system: &dyn System) -> Ps {
    match system.https_status(STORE_URL, 20.0) {
        Ok(status) if status < 400 => Ps::Int(status.into()),
        // WebException's words for a status that is an error
        Ok(status) => Ps::Str(format!(
            "The remote server returned an error: ({status}) {}.",
            thoron_qa::http::reason(status)
        )),
        Err(words) => Ps::Str(words),
    }
}

/// `"`"<path>`""`.
fn quoted(path: &str) -> String {
    format!("\"{path}\"")
}

/// The script's steps, in its order. Err: what threw.
fn steps<D: Desktop>(system: &dyn System, desktop: &D, r: &mut Ps) -> std::result::Result<(), String> {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let browser = logon::join(&app, "thoron.exe");
    let thorium = format!(r"{local}\Thorium\User Data");
    let thoron = logon::join(&local, r"Thoron\Import test");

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
    r.set("installed", Ps::Bool(system.exists(&browser)));
    r.set("store_reachable", store_reachable(system));

    mark(system, r, "a Thorium profile with a store extension");
    let args = [
        format!("--user-data-dir=\"{thorium}\""),
        "--no-first-run".into(),
        "--lang=en-US".into(),
        "about:blank".into(),
    ];
    system
        .start(&browser, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(20_000);
    close_all(system);
    r.set(
        "written",
        inside(system, &["extensions-data", "write", &quoted(&thorium)])?,
    );
    r.set(
        "thorium_before",
        inside(system, &["extensions-data", "read", &quoted(&thorium)])?,
    );

    mark(system, r, "Settings import");
    let args = [
        format!("--user-data-dir=\"{thoron}\""),
        "--no-first-run".into(),
        "--lang=en-US".into(),
        format!("--remote-debugging-port={PORT}"),
    ];
    system
        .start(&browser, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    if let Some(first) = logon::page_tabs(system, PORT).first() {
        evaluate(system, first, GO)?;
    }
    system.sleep(8000);
    let tabs = logon::page_tabs(system, PORT);
    if let Some(tab) = logon::tab_like(&tabs, "chrome://settings") {
        // unlike the script: the dialog may take its time to come (then the steps go on as before)
        let end = system.now_ms() + DIALOG_LIMIT;
        while evaluate(system, tab, &dialog_there())? != Ps::Bool(true) && system.now_ms() < end {
            system.sleep(500);
        }
        r.set("chosen", evaluate(system, tab, &choose())?);
        system.sleep(2000);
        r.set("boxes", evaluate(system, tab, &tick_boxes())?);
        r.set("import_pressed", evaluate(system, tab, &press_import())?);
        let end = system.now_ms() + 120_000;
        let status = loop {
            system.sleep(3000);
            let status = evaluate(system, tab, &import_status())?;
            let text = status.text().to_lowercase();
            if text.contains("succeeded") || text.contains("failed") || system.now_ms() >= end {
                break status;
            }
        };
        r.set("status", status);
    }

    mark(system, r, "the extension from the store");
    let _ = system.http_put(&format!("http://127.0.0.1:{PORT}/json/new?chrome://extensions/"), 10.0);
    system.sleep(5000);
    let tabs = logon::page_tabs(system, PORT);
    let page = logon::tab_like(&tabs, "chrome://extensions");
    let end = system.now_ms() + 240_000;
    let info = loop {
        system.sleep(5000);
        let info = match page {
            Some(page) => evaluate(system, page, &extension_info())?,
            None => Ps::from(""),
        };
        if info.text().to_lowercase().contains("\"name\"") || system.now_ms() >= end {
            break info;
        }
    };
    r.set("extension", info);

    mark(system, r, "the menu");
    let root = desktop.root().map_err(uia_failed)?;
    let mut window = None;
    for top in root.find_all(Scope::Children, Condition::True).map_err(uia_failed)? {
        // `(Ours)` is asked again for each window, as the script's Where-Object asked it
        if ours(system).contains(&top.process_id().map_err(uia_failed)?) {
            window = Some(top);
            break;
        }
    }
    if let Some(window) = window {
        let _ = window.set_focus();
    }
    system.sleep(1000);
    r.set("bubble", named(system, desktop, ADDED)?);
    system.send_keys("%f")?;
    system.sleep(3000);
    r.set("menu", named(system, desktop, ADDED)?);
    system.send_keys("{ESC}")?;
    system.sleep(1000);

    mark(system, r, "the profiles");
    let report = logon::join(&thoron, r"Default\Thoron import report.json");
    r.set(
        "report",
        Ps::Str(logon::read_text_default(system, &report).unwrap_or_default()),
    );
    close_all(system);
    r.set(
        "thoron_after",
        inside(system, &["extensions-data", "read", &quoted(&thoron)])?,
    );
    r.set(
        "thorium_after",
        inside(system, &["extensions-data", "read", &quoted(&thorium)])?,
    );
    Ok(())
}
