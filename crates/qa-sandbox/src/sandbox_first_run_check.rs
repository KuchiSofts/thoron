// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_first_run_check.py: Thoron's first start on a clean Windows, in Windows Sandbox. Its whole
//! description is [`DOC`], the help of `thoron-qa-sandbox sandbox-first-run-check`.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `first-run-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools`. On purpose unlike the script: it waits
//! for the welcome page to load before it reads the page's buttons ([`LOADED`]), and a DevTools answer that has
//! not come after 10 s is an error (the script waited for it for ever).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, read_results, wsb, Results};

use crate::logon::{self, Start, System};
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"Thoron's first start on a clean Windows (ROADMAP P3.21): the offer shows once, each choice does what it
says, and declining changes nothing. Windows only.

In Windows Sandbox (a clean Windows, gone when it closes; networking off) Thoron is installed for the user and
started on a new profile with its DevTools port open on 127.0.0.1 (Chromium opens that port only for a
profile folder that is not the default one, so the check uses one of its own; for the browser it is a first
start all the same). Through the port the script reads the open tabs and presses the page's buttons, so
nothing depends on the words on the screen:

    first start      after Chromium's own first-run screens (the sign-in offer, declined; a default-browser
                     step, skipped, when Windows allows it), the first tab is chrome://thoron-welcome/
    import           its Import button opens chrome://settings/importData, Settings' own import dialog
    default          its button opens Windows' own settings page for the default browser (the Settings app
                     starts); nothing is confirmed there, and the browser for web links stays as it was
    declined         the browser closed with the tab, started again: no welcome page, and the browser for
                     web links (http, https) and .html is still the one Windows had before Thoron

    py -3 -I tools/qa/sandbox_first_run_check.py --installer <thoron_AVX2_mini_installer.exe> --work <scratch>
        [--tools <target>\release]
"#;

/// Thoron's welcome page.
pub const WELCOME: &str = r#"chrome://thoron-welcome/"#;
/// Settings' import dialog.
pub const IMPORT: &str = r#"chrome://settings/importData"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "first-run-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The program copied into the Sandbox from `--tools`, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];
/// The DevTools port the browser is started with.
pub const PORT: u16 = 9333;
/// How long the installer may take, in milliseconds.
pub const INSTALL_LIMIT: u64 = 300_000;
/// How long the welcome page may take to load before its buttons are read, in milliseconds.
pub const LOAD_LIMIT: i64 = 30_000;
/// The script's `$deep`: an element found through every shadow root of the page.
pub const DEEP: &str = "const deep = (root, s) => { const f = root.querySelector(s); if (f) return f; for (const e of \
                        root.querySelectorAll('*')) if (e.shadowRoot) { const g = deep(e.shadowRoot, s); if (g) \
                        return g; } return null; };";
/// What the welcome page says of its default-browser offer.
pub const DEFAULT_STATE: &str = "JSON.stringify({button: !document.getElementById('make-default').hidden, already: \
                                 !document.getElementById('already').hidden})";
/// The welcome page's default-browser button pressed.
pub const DEFAULT_CLICK: &str = "document.getElementById('make-default').click(); 'clicked'";
/// The welcome page's Import button pressed.
pub const IMPORT_CLICK: &str = "document.getElementById('import').click(); 'clicked'";
/// Whether a page has loaded (not in the script).
pub const LOADED: &str = "document.readyState === 'complete'";

/// The sign-in offer of Chromium's first-run screens declined, or its default-browser step skipped.
pub fn intro_press() -> String {
    format!(
        "(() => {{ {DEEP} const b = deep(document, '#declineSignInButton') || deep(document, '#skip-button'); if \
         (b) {{ b.click(); return 'pressed'; }} return 'none'; }})()"
    )
}

/// `first-run-logon`, what the Sandbox runs at logon (run.ps1 was): Thoron installed for the user and started
/// on a profile of its own with DevTools on [`PORT`]; Chromium's first-run screens passed, the welcome page's two
/// buttons pressed, the browser closed and started again, and the browser Windows opens for links read before
/// and after. Each step is written to out\results.json as it is reached (its time to out\trace.txt); a step
/// that threw ends the steps with its message as `error`; then the PC is shut down. Under any other account
/// than the Sandbox's it stops at once.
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
    logon::trace(system, &logon::inside_path(&["out"]), "done");
    system.stop_computer();
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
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

/// The script's `Tabs`: DevTools' targets of type page (case ignored, as -eq compares), none when the list
/// could not be read.
pub fn tabs(system: &dyn System) -> Vec<Value> {
    let listed = match system.rest_json(&format!("http://127.0.0.1:{PORT}/json/list"), 10.0) {
        Ok(Value::Array(targets)) => targets,
        Ok(Value::Null) | Err(_) => Vec::new(),
        Ok(one) => vec![one],
    };
    listed
        .into_iter()
        .filter(|t| {
            t.get("type")
                .and_then(Value::as_str)
                .is_some_and(|kind| kind.eq_ignore_ascii_case("page"))
        })
        .collect()
}

/// `@($tabs | ForEach-Object { $_.url })`: each tab's address as ConvertFrom-Json gave it (measured: a missing
/// one is kept as $null).
pub fn urls(tabs: &[Value]) -> Ps {
    Ps::List(
        tabs.iter()
            .map(|t| logon::ps_of_json(t.get("url").unwrap_or(&Value::Null)))
            .collect(),
    )
}

/// The first tab whose address is like `<start>*` (case ignored).
fn tab_like<'a>(tabs: &'a [Value], start: &str) -> Option<&'a Value> {
    tabs.iter().find(|t| url_text(t).to_lowercase().starts_with(start))
}

/// `"$($tab.url)"`.
fn url_text(tab: &Value) -> String {
    logon::ps_of_json(tab.get("url").unwrap_or(&Value::Null)).text()
}

/// The script's `Evaluate`: Runtime.evaluate in a tab through its DevTools socket; the answer as DevTools sent
/// it (its JSON text). Err: what threw.
pub fn evaluate(system: &dyn System, tab: &Value, expression: &str) -> std::result::Result<String, String> {
    let socket = match tab.get("webSocketDebuggerUrl") {
        None | Some(Value::Null) => return Err(logon::NO_SOCKET.into()),
        Some(url) => logon::ps_of_json(url).text(),
    };
    let message = json!({"id": 1, "method": "Runtime.evaluate",
                         "params": {"expression": expression, "returnByValue": true}});
    // ConvertTo-Json -Compress: no spaces
    system.devtools_message(&socket, &message.to_string())
}

/// The value an answer of [`evaluate`] carries.
fn value_of(answer: &str) -> Option<Value> {
    let reply: Value = serde_json::from_str(answer).ok()?;
    reply.get("result")?.get("result")?.get("value").cloned()
}

/// Unlike the script: the page is asked whether it has loaded before it is read, for up to [`LOAD_LIMIT`]
/// (DevTools lists a page before its scripts have run; then the page goes on as before).
fn wait_loaded(system: &dyn System, tab: &Value) -> std::result::Result<(), String> {
    let end = system.now_ms() + LOAD_LIMIT;
    while value_of(&evaluate(system, tab, LOADED)?) != Some(json!(true)) && system.now_ms() < end {
        system.sleep(500);
    }
    Ok(())
}

/// The script's `Choice`: the program Windows opens for links (`http`, `https`) or a file type (`.html`), as
/// the person chose it; "" when none was chosen.
fn choice(system: &dyn System, what: &str) -> String {
    let key = if what.starts_with('.') {
        format!(r"HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\{what}\UserChoice")
    } else {
        format!(r"HKCU:\Software\Microsoft\Windows\Shell\Associations\UrlAssociations\{what}\UserChoice")
    };
    system.registry_text(&key, "ProgId")
}

/// The script's `Choices`.
pub fn choices(system: &dyn System) -> Ps {
    Ps::ordered([
        ("http", Ps::Str(choice(system, "http"))),
        ("https", Ps::Str(choice(system, "https"))),
        ("html", Ps::Str(choice(system, ".html"))),
    ])
}

/// The script's `Close`: each browser window closed as a person closes it, up to 30 s for the browser to end,
/// whatever still runs ended, then 3 s.
fn close(system: &dyn System) {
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

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps) -> std::result::Result<(), String> {
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application");
    let test_data = logon::join(&local, r"Thoron\First run test");
    let browser = logon::join(&app, "thoron.exe");
    let browser_args = [
        format!("--user-data-dir=\"{test_data}\""),
        format!("--remote-debugging-port={PORT}"),
    ];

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
    system.wait(p, Some(INSTALL_LIMIT));
    r.set("installed", Ps::Bool(system.exists(&browser)));
    r.set("choices_before", choices(system));

    mark(system, r, "first start");
    system
        .start(&browser, &browser_args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(20_000);
    // Chromium's own first-run screens come first (chrome://intro): the sign-in offer, where the person says
    // no (Google sign-in does not work in Thoron), and, when Windows allows it, a default-browser step,
    // skipped here so that the welcome page's own offer is tried
    let mut intro_seen = Vec::new();
    r.set("intro", Ps::List(Vec::new()));
    let end = system.now_ms() + 90_000;
    loop {
        let tabs = tabs(system);
        let intro = tab_like(&tabs, "chrome://intro");
        if let Some(intro) = intro {
            intro_seen.push(Ps::Str(url_text(intro)));
            r.set("intro", Ps::List(intro_seen.clone()));
            evaluate(system, intro, &intro_press())?;
            system.sleep(5000);
        }
        if intro.is_none() || system.now_ms() >= end {
            break;
        }
    }
    system.sleep(5000);
    let tabs = tabs(system);
    r.set("first_tabs", urls(&tabs));

    if let Some(welcome) = tab_like(&tabs, "chrome://thoron-welcome") {
        mark(system, r, "default");
        wait_loaded(system, welcome)?;
        r.set("default_state", Ps::Str(evaluate(system, welcome, DEFAULT_STATE)?));
        let before = system.pids("SystemSettings").len();
        r.set("default_click", Ps::Str(evaluate(system, welcome, DEFAULT_CLICK)?));
        let end = system.now_ms() + 30_000;
        while system.pids("SystemSettings").len() <= before && system.now_ms() < end {
            system.sleep(1000);
        }
        r.set(
            "default_settings_opened",
            Ps::Bool(system.pids("SystemSettings").len() > before),
        );
        system.sleep(5000);
        system.kill_named("SystemSettings");
        r.set("choices_after_default", choices(system));

        mark(system, r, "import");
        r.set("import_click", Ps::Str(evaluate(system, welcome, IMPORT_CLICK)?));
        system.sleep(5000);
        r.set("import_tabs", urls(&self::tabs(system)));
    }

    mark(system, r, "declined: closed and started again");
    close(system);
    system
        .start(&browser, &browser_args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(20_000);
    r.set("second_tabs", urls(&self::tabs(system)));
    close(system);
    r.set("choices_after", choices(system));
    Ok(())
}

/// What each step found wrong, by step, in the order the steps were checked.
pub type Problems = Vec<(String, Vec<String>)>;

/// `_list()`: a list of tabs as the script saved it (PowerShell can turn a list of one into a string).
fn list(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::String(s)) => vec![Value::String(s.clone())],
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(map)) => map.keys().map(|k| Value::String(k.clone())).collect(),
        _ => Vec::new(),
    }
}

fn starts(tab: &Value, start: &str) -> bool {
    tab.as_str().is_some_and(|t| t.starts_with(start))
}

fn same(a: Option<&Value>, b: Option<&Value>) -> bool {
    py::eq(a.unwrap_or(&Value::Null), b.unwrap_or(&Value::Null))
}

/// What each step found wrong, by step.
pub fn problems(r: &Results) -> Problems {
    let mut out: Problems = Vec::new();
    let mut check = |step: &str, ok: bool, text: String| {
        let at = match out.iter().position(|(s, _)| s == step) {
            Some(at) => at,
            None => {
                out.push((step.to_string(), Vec::new()));
                out.len() - 1
            }
        };
        if !ok {
            out[at].1.push(text);
        }
    };
    if py::truthy_of(r.get("error")) {
        check("script", false, format!("it stopped: {}", py::str_of(r.get("error"))));
    }
    check(
        "install",
        py::truthy_of(r.get("installed")),
        "Thoron was not installed".into(),
    );
    let first = list(r.get("first_tabs"));
    check(
        "first start",
        !first.is_empty() && starts(&first[0], WELCOME),
        format!(
            "the first tab is not the welcome page: {}",
            py::repr(&Value::Array(first.clone()))
        ),
    );
    let state = r.get("default_state").map(py::str).unwrap_or_default();
    check(
        "default",
        state.replace(' ', "").replace("\\\"", "\"").contains("\"button\":true"),
        format!(
            "the page does not offer to make Thoron the default: {}",
            py::repr_of(r.get("default_state"))
        ),
    );
    check(
        "default",
        py::truthy_of(r.get("default_settings_opened")),
        "Windows' settings page did not open".into(),
    );
    check(
        "default",
        same(r.get("choices_after_default"), r.get("choices_before")),
        format!(
            "the browser for links changed without the person: {} -> {}",
            py::str_of(r.get("choices_before")),
            py::str_of(r.get("choices_after_default"))
        ),
    );
    let tabs = list(r.get("import_tabs"));
    check(
        "import",
        tabs.iter().any(|t| starts(t, IMPORT)),
        format!(
            "Settings' import dialog did not open: {}",
            py::repr(&Value::Array(tabs.clone()))
        ),
    );
    let second = list(r.get("second_tabs"));
    check(
        "declined",
        !second.is_empty() && !second.iter().any(|t| starts(t, WELCOME)),
        format!(
            "the welcome page came again, or the browser did not start: {}",
            py::repr(&Value::Array(second.clone()))
        ),
    );
    check(
        "declined",
        same(r.get("choices_after"), r.get("choices_before")),
        format!(
            "the browser for links or .html changed: {} -> {}",
            py::str_of(r.get("choices_before")),
            py::str_of(r.get("choices_after"))
        ),
    );
    out
}

/// The Sandbox run: the installer put in, the Sandbox started, its findings read until it is done or `timeout`
/// seconds have passed, then the Sandbox closed.
pub fn run(installer: &Path, work: &Path, tools: &Path, timeout: f64) -> Result<Results> {
    if work.exists() {
        files::rmtree(work);
    }
    for name in ["in/install", "out"] {
        fs::create_dir_all(work.join(name))?;
    }
    files::copy2(
        installer,
        &work.join("in/install").join(installer.file_name().unwrap_or_default()),
    )?;
    fs::create_dir_all(work.join("in").join("tools"))?;
    for (name, _) in PROGRAMS {
        let file = format!("{name}.exe");
        files::copy2(&tools.join(&file), &work.join("in").join("tools").join(&file))?;
    }
    let config = work.join("thoron-first-run.wsb");
    fs::write(&config, logon::with_logon(&wsb(work), LOGON))?;
    shared::start(&config)?;
    let results = work.join("out/results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    Ok(found)
}

/// What the run found, printed, and the exit status.
pub fn report(found: &Results, out: &mut dyn Write) -> u8 {
    if !py::truthy_of(found.get("done")) {
        let error = found.get("error").map(py::str).unwrap_or_default();
        let _ = writeln!(
            out,
            "FIRST RUN CHECK: NOT FINISHED (reached {}; {error})",
            py::str_of(found.get("reached"))
        );
        return 1;
    }
    let by_step = problems(found);
    for (step, issues) in &by_step {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in issues {
            let _ = writeln!(out, "      {issue}");
        }
    }
    let count: usize = by_step.iter().map(|(_, v)| v.len()).sum();
    let verdict = if count == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({count} problem(s))")
    };
    let _ = writeln!(out, "FIRST RUN CHECK: {verdict}");
    if count == 0 {
        0
    } else {
        1
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let command = "sandbox-first-run-check";
    let help = shared::doc(DOC, "sandbox_first_run_check.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    let tools = shared::tools_folder(&a);
    if let Err(stop) = shared::check_tools(&tools, &PROGRAMS) {
        return stop.exit(err);
    }
    match run(
        &path("--installer"),
        &path("--work"),
        &tools,
        a.float("--timeout").unwrap_or(1200.0),
    ) {
        Ok(found) => report(&found, out),
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
