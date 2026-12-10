// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-import-chrome-firefox-check`: the Import guide's sections for Chrome and Firefox,
//! followed on a clean Windows (ROADMAP D.2). Its description is [`DOC`], its help.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server; this one
//! hands in thoron-qa-sandbox-inside.exe (`serve-pages`) from `--tools` with the guide's two programs.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command
//! `import-chrome-firefox-logon` of the same program, copied into `in\tools` too. On purpose unlike the
//! script: a download that fails throws Windows' words for its error, not Invoke-WebRequest's.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
use thoron_qa::sandbox_vivaldi_opera_check::wsb as networking_wsb;

use crate::logon::{self, Start, System};
use crate::sandbox_import_guide_check::{os_error, report, tail, Steps};
use crate::sandbox_vivaldi_opera_check::tab_urls;
use crate::shared::{self, Inside, SystemExit, INSIDE_PROGRAM};

/// The names of the two local pages each browser is opened with.
pub const MARKS: [&str; 2] = ["thoron-guide-one", "thoron-guide-two"];
/// The guide's two programs, and the page server, handed in from `--tools`.
pub const PROGRAMS: [&str; 3] = [
    "thoron-sessions.exe",
    "thoron-firefox-sessions.exe",
    "thoron-qa-sandbox-inside.exe",
];

/// `_all_urls()`: every address in a reading of either program: thoron-sessions' (a session's windows), or
/// thoron-firefox-sessions' own (its windows, or a session's).
pub fn all_urls(reading: &Value) -> thoron_qa::error::Result<Vec<String>> {
    let urls = tab_urls(reading)?;
    if !urls.is_empty() {
        return Ok(urls);
    }
    let Some(data) = thoron_qa::sandbox_vivaldi_opera_check::reading_of(reading)? else {
        return Ok(Vec::new());
    };
    let get_or = |data: &Value, key: &str, default: Value| -> thoron_qa::error::Result<Value> {
        Ok(py::get_of(data, key)?.cloned().unwrap_or(default))
    };
    // `data.get("windows") or data.get("session", {}).get("windows") or []`
    let first = get_or(&data, "windows", Value::Null)?;
    let windows = if py::truthy(&first) {
        first
    } else {
        let session = get_or(&data, "session", json!({}))?;
        py::or_else(get_or(&session, "windows", Value::Null)?, json!([]))
    };
    let mut found = Vec::new();
    for window in py::iter_of(&windows)? {
        for tab in py::iter_of(&get_or(&window, "tabs", json!([]))?)? {
            // `tab.get("navigations", tab.get("entries", []))`: the default is read first
            let entries = get_or(&tab, "entries", json!([]))?;
            for n in py::iter_of(&get_or(&tab, "navigations", entries)?)? {
                found.push(py::str(&get_or(&n, "url", json!(""))?));
            }
        }
    }
    Ok(found)
}

/// The addresses Thoron's next start opened, as the script saved them (a list of one may be a text, whose
/// characters Python then went through).
fn opened(value: Option<&Value>) -> (Vec<String>, String) {
    match value.filter(|v| py::truthy(v)) {
        None => (Vec::new(), "[]".into()),
        Some(Value::Str(text)) => (
            text.chars().map(|c| c.to_string_lossy()).collect(),
            text.to_string_lossy(),
        ),
        Some(Value::List(items)) => (items.iter().map(py::str).collect(), py::str(&json!(items))),
        Some(other) => (Vec::new(), py::str(other)),
    }
}

/// What each step found wrong: the first start, Chrome's and Firefox's.
pub fn problems(found: &Results) -> Result<Steps, SystemExit> {
    judged(found).map_err(|e| SystemExit(e.line()))
}

fn judged(found: &Results) -> thoron_qa::error::Result<Steps> {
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
        // `_all_urls(found.get(f"{browser}_read") or "")`
        let reading = py::or_else(
            found.get(&format!("{browser}_read")).cloned().unwrap_or(Value::Null),
            json!(""),
        );
        let read = all_urls(&reading)?;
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
    Ok(out)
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
    // the steps' own program, where the Sandbox starts it at logon
    let inside = format!("{INSIDE_PROGRAM}.exe");
    std::fs::create_dir_all(work.join("in/tools")).map_err(os_error)?;
    files::copy2(&tools.join(&inside), &work.join("in/tools").join(&inside)).map_err(os_error)?;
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
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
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
        Ok(found) => match problems(&found) {
            Ok(steps) => report(&steps, "IMPORT GUIDE, CHROME AND FIREFOX", out),
            Err(stop) => stop.exit(err),
        },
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

    thoron-qa-sandbox sandbox-import-chrome-firefox-check --installer <thoron_AVX2_mini_installer.exe>
        --tools <folder with thoron-sessions.exe, thoron-firefox-sessions.exe and thoron-qa-sandbox-inside.exe,
        such as target\release>
        --work <scratch> [--timeout 2400]
Exit status 0 only when every step passes. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "import-chrome-firefox-logon";

/// The Sandbox's configuration: thoron-qa's with networking on, with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    networking_wsb(work, &logon::logon_command(LOGON))
}
/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The port of the local pages each browser is opened with (`serve-pages`).
pub const PAGES_PORT: u16 = 47640;
/// Thoron's DevTools port for the starts that read its open pages.
pub const DEVTOOLS_PORT: u16 = 9336;
/// Chrome's installer, from Google.
pub const CHROME_MSI_URL: &str = "https://dl.google.com/dl/chrome/install/googlechromestandaloneenterprise64.msi";
/// Firefox's installer, from Mozilla.
pub const FIREFOX_URL: &str = "https://download.mozilla.org/?product=firefox-latest-ssl&os=win64&lang=en-US";
/// The host whose name is waited for before the downloads (the Sandbox's network comes up after logon).
pub const NETWORK_HOST: &str = "dl.google.com";
/// How long each of the guide's commands may take, in milliseconds.
pub const TOOL_LIMIT: u64 = 300_000;
/// How long Thoron's installer may take, in milliseconds.
pub const INSTALL_LIMIT: u64 = 300_000;
/// How long Chrome's and Firefox's installers may take, in milliseconds.
pub const SETUP_LIMIT: u64 = 900_000;

/// `import-chrome-firefox-logon`, what the Sandbox runs at logon (run.ps1 was): the page server started, Thoron,
/// Chrome and Firefox installed, each browser opened with the two pages and closed, then the guide's section 3
/// followed with its two programs; each step written to out\results.json as it is reached. A step that threw
/// ends the steps with its message as `error`; then the PC is shut down. Under any other account than the
/// Sandbox's it stops at once.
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

/// The script's `Mark`: the step reached, saved.
fn mark(system: &dyn System, r: &mut Ps, step: &str) {
    r.set("reached", Ps::from(step));
    save(system, r);
}

/// What one of the guide's commands gave: its exit code (or "timeout"), what it printed and its errors.
pub struct Tool {
    pub exit: Ps,
    pub text: String,
    pub errors: String,
}

/// The script's `Tool`: one of the guide's commands started in the folder that holds the programs, its output
/// and errors to files in %TEMP%, read back as UTF-8; "timeout" when it had not ended after five minutes (then
/// ended). Err: Start-Process threw.
pub fn tool(system: &dyn System, programs: &str, program: &str, args: &[String]) -> Result<Tool, String> {
    tool_in(
        system,
        &logon::join(programs, program),
        args,
        Some(programs.to_string()),
    )
}

/// `Tool` for a program by its path, started in `cwd` (None: where this program started, as Start-Process without
/// -WorkingDirectory starts it).
pub fn tool_in(system: &dyn System, program: &str, args: &[String], cwd: Option<String>) -> Result<Tool, String> {
    tool_run(system, program, args, cwd, TOOL_FILES, true)
}

/// The files a script's `Tool` sends a program's output and errors to, in %TEMP%.
pub const TOOL_FILES: [&str; 2] = ["tool-out.txt", "tool-err.txt"];

/// A script's `Tool` (or `Program`) in full: its output and errors sent to these files in %TEMP% and read back as
/// UTF-8 (`-Encoding utf8`), or else as Get-Content reads a file without it ([`logon::read_text_default`]).
pub fn tool_run(
    system: &dyn System,
    program: &str,
    args: &[String],
    cwd: Option<String>,
    files: [&str; 2],
    utf8: bool,
) -> Result<Tool, String> {
    let temp = system.env("TEMP");
    let out = logon::join(&temp, files[0]);
    let err = logon::join(&temp, files[1]);
    let how = Start {
        no_new_window: true,
        stdout: Some(out.clone()),
        stderr: Some(err.clone()),
        cwd,
        hidden: false,
    };
    let p = system.start(program, args, &how).map_err(|e| logon::start_failed(&e))?;
    if !system.wait(p, Some(TOOL_LIMIT)) {
        system.kill(p);
        return Ok(Tool {
            exit: Ps::from("timeout"),
            text: String::new(),
            errors: String::new(),
        });
    }
    // Get-Content -Raw of a file that is not there is $null, and "$()" of it ""
    let read = |file: &str| {
        if utf8 {
            logon::read_text(system, file).unwrap_or_default()
        } else {
            logon::read_text_default(system, file).unwrap_or_default()
        }
    };
    Ok(Tool {
        exit: system.exit_code(p).map_or(Ps::Null, Ps::Int),
        text: read(&out),
        errors: read(&err),
    })
}

/// The script's `CloseAll`: each window of the browser closed as a person closes it, up to 45 s for it to end,
/// whether it was still running written down as `<name>_left_running`, whatever still runs ended, then 2 s.
fn close_all(system: &dyn System, r: &mut Ps, name: &str) {
    for window in system.main_windows(name) {
        system.close_window(window);
    }
    let end = system.now_ms() + 45_000;
    while system.running(name) && system.now_ms() < end {
        system.sleep(1000);
    }
    r.set(format!("{name}_left_running"), Ps::Bool(system.running(name)));
    system.kill_named(name);
    system.sleep(2000);
}

/// The script's `ThoronOpens`: Thoron's next start with DevTools on [`DEVTOOLS_PORT`]; the addresses of its open
/// pages as `<label>_opened`; then Thoron closed.
fn thoron_opens(system: &dyn System, r: &mut Ps, app: &str, label: &str) -> Result<(), String> {
    let args = [
        "--no-first-run".to_string(),
        "--no-default-browser-check".to_string(),
        format!("--remote-debugging-port={DEVTOOLS_PORT}"),
    ];
    system
        .start(app, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(25_000);
    let pages = logon::page_tabs(system, DEVTOOLS_PORT);
    r.set(format!("{label}_opened"), logon::tab_urls(&pages));
    close_all(system, r, "thoron");
    Ok(())
}

/// `('"' + <path> + '"')`.
fn quoted(path: &str) -> String {
    format!("\"{path}\"")
}

/// The page server started as the script started it: hidden, from the folder of the guide's programs.
fn serve_pages(system: &dyn System, programs: &str) -> Result<usize, String> {
    let how = Start {
        hidden: true,
        ..Start::default()
    };
    let args = ["serve-pages".to_string(), PAGES_PORT.to_string()];
    system
        .start(&logon::join(programs, &format!("{INSIDE_PROGRAM}.exe")), &args, &how)
        .map_err(|e| logon::start_failed(&e))
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps) -> Result<(), String> {
    let programs = logon::inside_path(&["in", "programs"]);
    let local = system.env("LOCALAPPDATA");
    let app = logon::join(&local, r"Thoron\Application\thoron.exe");
    let thoron_profile = logon::join(&local, r"Thoron\User Data\Default");

    let server = serve_pages(system, &programs)?;
    system.sleep(3000);
    let urls: Vec<String> = MARKS
        .iter()
        .map(|mark| format!("http://127.0.0.1:{PAGES_PORT}/p/{mark}"))
        .collect();
    let home = system.env("USERPROFILE");
    if home.is_empty() {
        return Err(logon::EMPTY_PATH.into());
    }
    let downloads = logon::join(&home, "Downloads");
    if let Err(e) = system.make_dirs(&downloads) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }

    mark(system, r, "install Thoron");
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
    r.set("thoron_installed", Ps::Bool(system.exists(&app)));

    mark(system, r, "network");
    for _ in 0..90 {
        if system.resolves(NETWORK_HOST) {
            break;
        }
        system.sleep(2000);
    }

    mark(system, r, "chrome");
    let chrome_msi = logon::join(&downloads, "googlechromestandaloneenterprise64.msi");
    system.download(CHROME_MSI_URL, &chrome_msi)?;
    let args = ["/i".to_string(), quoted(&chrome_msi), "/qn".into(), "/norestart".into()];
    let p = system
        .start("msiexec.exe", &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(SETUP_LIMIT));
    let chrome = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
        logon::join(&local, r"Google\Chrome\Application\chrome.exe"),
    ]
    .into_iter()
    .find(|path| system.exists(path));
    r.set("chrome_installed", Ps::Bool(chrome.is_some()));
    if let Some(chrome) = chrome {
        let mut args = vec!["--no-first-run".to_string(), "--no-default-browser-check".to_string()];
        args.extend(urls.iter().cloned());
        system
            .start(&chrome, &args, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        system.sleep(30_000);
        close_all(system, r, "chrome");
    }

    mark(system, r, "firefox");
    let firefox_setup = logon::join(&downloads, "FirefoxSetup.exe");
    system.download(FIREFOX_URL, &firefox_setup)?;
    let p = system
        .start(&firefox_setup, &["/S".to_string()], &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(SETUP_LIMIT));
    let firefox = r"C:\Program Files\Mozilla Firefox\firefox.exe";
    let firefox_installed = system.exists(firefox);
    r.set("firefox_installed", Ps::Bool(firefox_installed));
    if firefox_installed {
        system
            .start(firefox, &urls, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        system.sleep(40_000);
        close_all(system, r, "firefox");
    }
    system.kill(server);
    let server = serve_pages(system, &programs)?;

    mark(system, r, "first start");
    let args = ["--no-first-run", "--no-default-browser-check"].map(String::from);
    system
        .start(&app, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(20_000);
    close_all(system, r, "thoron");
    r.set(
        "thoron_profile",
        Ps::Bool(system.exists(&logon::join(&thoron_profile, "Preferences"))),
    );

    mark(system, r, "chrome tabs");
    let chrome_profile = logon::join(&local, r"Google\Chrome\User Data\Default");
    let read = ["read".to_string(), "--profile".into(), quoted(&chrome_profile)];
    let t = tool(system, &programs, "thoron-sessions.exe", &read)?;
    r.set("chrome_read_exit", t.exit);
    r.set("chrome_read", Ps::Str(t.text));
    let import = [
        "import".to_string(),
        "--from".into(),
        quoted(&chrome_profile),
        "--to".into(),
        quoted(&thoron_profile),
        "--set-aside".into(),
        "--restore-on-next-start".into(),
    ];
    let t = tool(system, &programs, "thoron-sessions.exe", &import)?;
    r.set("chrome_import_exit", t.exit);
    r.set("chrome_import", Ps::Str(t.text + &t.errors));
    thoron_opens(system, r, &app, "chrome")?;

    mark(system, r, "firefox tabs");
    let profiles = logon::join(&system.env("APPDATA"), r"Mozilla\Firefox\Profiles");
    let ff_profile = system
        .list(&profiles)
        .unwrap_or_default()
        .into_iter()
        .filter(|item| item.folder && !item.hidden)
        .map(|item| logon::join(&profiles, &item.name))
        .find(|folder| system.exists(&logon::join(folder, "sessionstore.jsonlz4")));
    r.set("firefox_session_found", Ps::Bool(ff_profile.is_some()));
    if let Some(ff_profile) = ff_profile {
        let read = [
            "read".to_string(),
            "--file".into(),
            quoted(&logon::join(&ff_profile, "sessionstore.jsonlz4")),
        ];
        let t = tool(system, &programs, "thoron-firefox-sessions.exe", &read)?;
        r.set("firefox_read_exit", t.exit);
        r.set("firefox_read", Ps::Str(t.text));
        let import = [
            "import".to_string(),
            "--from".into(),
            quoted(&ff_profile),
            "--to".into(),
            quoted(&thoron_profile),
            "--set-aside".into(),
            "--restore-on-next-start".into(),
        ];
        let t = tool(system, &programs, "thoron-firefox-sessions.exe", &import)?;
        r.set("firefox_import_exit", t.exit);
        r.set("firefox_import", Ps::Str(t.text + &t.errors));
        thoron_opens(system, r, &app, "firefox")?;
    }
    system.kill(server);
    Ok(())
}
