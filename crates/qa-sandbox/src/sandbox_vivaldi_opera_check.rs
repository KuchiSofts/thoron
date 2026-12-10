// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-vivaldi-opera-check`: Vivaldi and Opera, installed on a clean Windows, found and read by
//! Thoron's import tools (ROADMAP P3.13, P3.15). Its description is [`DOC`], its help.
//!
//! The Python check copied Python and the repository's tools into the Sandbox for the page server and the golden
//! files; this one copies thoron-qa-sandbox-inside.exe (`serve-pages`) and thoron-qa-portable.exe
//! (`session-golden`) from `--tools` instead. The Sandbox with networking on ([`wsb`]) and the reading of the
//! session reader ([`tab_urls`]) are thoron-qa's, which other checks share.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `vivaldi-opera-logon` of
//! thoron-qa-sandbox-inside. On purpose unlike the script: Vivaldi's feed is read as UTF-8 through WinHTTP and its
//! XML by [`crate::xml`] (a feed that is not XML is named in that reader's words), and the downloads use
//! URLDownloadToFileW, so a failed one throws Windows' words, not Invoke-WebRequest's.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use thoron_common::powershell::Ps;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_qa::files;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::Results;
pub use thoron_qa::sandbox_vivaldi_opera_check::tab_urls;
use thoron_qa::sandbox_vivaldi_opera_check::wsb as networking_wsb;

use crate::logon::{self, Start, System};
use crate::sandbox_import_chrome_firefox_check::{tool_run, Tool, TOOL_FILES};
use crate::sandbox_import_guide_check::{need, os_error};
use crate::shared::{self, Inside, SystemExit};
use crate::xml::{self, Element};

/// The two browsers, by the names thoron-detect gives them.
pub const BROWSERS: [&str; 2] = ["Vivaldi", "Opera"];
/// The names of the two local pages each browser is opened with.
pub const MARKS: [&str; 2] = ["thoron-tab-one", "thoron-tab-two"];
/// What runs in the Sandbox besides the two programs handed in: the page server, and the golden files
/// (thoron-qa-portable, QA group 7's program).
pub const PROGRAMS: [(&str, &str); 2] = [
    ("thoron-qa-sandbox-inside", "thoron-qa-sandbox"),
    ("thoron-qa-portable", "thoron-qa-portable"),
];

/// `[x for x in ...]` of texts as Python prints a list of them.
fn list_repr(items: &[String]) -> String {
    py::repr(&Value::List(items.iter().cloned().map(Value::from).collect()))
}

/// The browsers thoron-detect listed (`--json`), by name; none when the reading is not a JSON list.
fn detected_names(found: &Results) -> Vec<String> {
    let text = match found.get("detect") {
        Some(Value::Str(text)) if !text.is_empty() => text.clone(),
        _ => "null".into(),
    };
    match py::loads_text(&text).ok().and_then(|v| v.try_list().ok()) {
        Some(items) => items
            .iter()
            .filter_map(Value::as_object)
            .map(|b| b.get("browser").map(py::str).unwrap_or_default())
            .collect(),
        None => Vec::new(),
    }
}

/// What each browser's steps found wrong, by browser (Vivaldi first).
pub fn problems(found: &Results) -> thoron_qa::error::Result<Vec<(String, Vec<String>)>> {
    let names = detected_names(found);
    let mut out = Vec::new();
    for browser in BROWSERS {
        let key = browser.to_lowercase();
        let mut steps = Vec::new();
        if !py::truthy_of(found.get(&format!("{key}_installed"))) {
            steps.push(format!("{browser}: not installed in the Sandbox"));
        }
        if !names.iter().any(|name| name == browser) {
            steps.push(format!("detect: {browser} not listed ({})", list_repr(&names)));
        }
        // `tab_urls(found.get(f"{key}_tabs") or "")`
        let reading = py::or_else(
            found.get(&format!("{key}_tabs")).cloned().unwrap_or(Value::Null),
            json!(""),
        );
        let urls = tab_urls(&reading)?;
        let missing: Vec<String> = MARKS
            .iter()
            .filter(|m| !urls.iter().any(|u| u.contains(*m)))
            .map(|m| m.to_string())
            .collect();
        if !missing.is_empty() {
            steps.push(format!(
                "tabs: {browser}'s open tabs lack {} (files: {})",
                list_repr(&missing),
                py::str_of(found.get(&format!("{key}_session_files")))
            ));
        }
        out.push((browser.to_string(), steps));
    }
    Ok(out)
}

/// The Sandbox run: the two programs and the ones of `tools` handed in, the Sandbox started, its findings read
/// until it is done or `timeout` seconds have passed.
pub fn run(detect: &Path, sessions: &Path, tools: &Path, work: &Path, timeout: f64) -> Result<Results, SystemExit> {
    if !detect.is_file() {
        return Err(SystemExit(format!(
            "--detect {} is not there (cargo build --release -p thoron-detect builds it)",
            detect.display()
        )));
    }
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
    std::fs::create_dir_all(work.join("out")).map_err(os_error)?;
    std::fs::create_dir_all(work.join("in")).map_err(os_error)?;
    files::copy2(detect, &work.join("in/thoron-detect.exe")).map_err(os_error)?;
    files::copy2(sessions, &work.join("in/thoron-sessions.exe")).map_err(os_error)?;
    shared::copy_tools(tools, &PROGRAMS, &work.join("in/tools"))?;
    let config = work.join("thoron-vivaldi-opera.wsb");
    files::write_text(&config, &wsb(work)).map_err(os_error)?;
    shared::start(&config).map_err(os_error)?;
    Ok(shared::wait(&work.join("out/results.json"), timeout))
}

/// The report of a run: each browser's verdict and problems; the exit status.
/// A reading of another shape ends it with Python's error, written to `err`.
pub fn report(found: &Results, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if py::truthy_of(found.get("error")) {
        let _ = writeln!(
            out,
            "VIVALDI AND OPERA: NOT CHECKED ({})",
            py::str_of(found.get("error"))
        );
        return 1;
    }
    let found_problems = match problems(found) {
        Ok(found) => found,
        Err(e) => return SystemExit(e.line()).exit(err),
    };
    for (browser, steps) in &found_problems {
        let version = if browser == "Vivaldi" {
            format!(" {}", found.get("vivaldi_version").map(py::str).unwrap_or_default())
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "{}  {browser}{version}",
            if steps.is_empty() { "PASS" } else { "FAIL" }
        );
        for step in steps {
            let _ = writeln!(out, "    {step}");
        }
    }
    let failed = found_problems.iter().any(|(_, steps)| !steps.is_empty());
    let _ = writeln!(
        out,
        "{}",
        if failed {
            "VIVALDI AND OPERA: FAILED"
        } else {
            "VIVALDI AND OPERA: PASSED"
        }
    );
    u8::from(failed)
}

/// The command line of `thoron-qa-sandbox sandbox-vivaldi-opera-check`; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--detect", Kind::Text)
            .required()
            .help("thoron-detect.exe as built (target/release)"),
        Opt::new("--sessions", Kind::Text)
            .required()
            .help("thoron-sessions.exe as built (target/release)"),
        Opt::new("--work", Kind::Text).required(),
        shared::tools_option(),
        Opt::new("--timeout", Kind::Float),
    ];
    let description = DOC;
    let a = match shared::parse("sandbox-vivaldi-opera-check", description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let path = |name: &str| thoron_common::paths::resolve(&PathBuf::from(a.get(name).unwrap_or_default()));
    match run(
        &path("--detect"),
        &path("--sessions"),
        &shared::tools_folder(&a),
        &path("--work"),
        a.float("--timeout").unwrap_or(1800.0),
    ) {
        Ok(found) => report(&found, out, err),
        Err(stop) => stop.exit(err),
    }
}

/// The docstring: the help of the command.
pub const DOC: &str = r#"Vivaldi and Opera, installed on a clean Windows, found and read by Thoron's import tools (ROADMAP P3.13, P3.15).

Neither browser is on the build PC, so they are installed inside Windows Sandbox, which is gone when it closes:
this one run has networking on to download their current installers from the makers' own addresses. Inside, each
browser is installed for the user without questions, started once with two local pages, and closed the way a
person closes it, so that it writes its session. Then, with Thoron's own programs (thoron-qa-sandbox-inside.exe
for the page server, thoron-qa-portable.exe for the golden files: `--tools`, the folder cargo builds them into),
thoron-detect.exe and thoron-sessions.exe handed in from the PC (the tools need nothing else):

    detect    thoron-detect.exe lists Vivaldi and Opera with their profiles (P3.13)
    tabs      thoron-sessions.exe read finds both local pages among each browser's open tabs (P3.15)

    thoron-qa-sandbox sandbox-vivaldi-opera-check --detect <thoron-detect.exe> --sessions <thoron-sessions.exe>
        --work <scratch> [--tools <folder>] [--timeout 1800]
Exit status 0 only when both steps pass for both browsers. Nothing is installed on the PC itself.
"#;

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "vivaldi-opera-logon";

/// The Sandbox's configuration: thoron-qa's with networking on, with [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    networking_wsb(work, &logon::logon_command(LOGON))
}
/// The program's commands inside the Sandbox.
pub const INSIDE: &[Inside] = &[(LOGON, logon_main)];
/// The port of the page server in the Sandbox.
pub const PAGES_PORT: u16 = 47640;
/// The two pages written to %USERPROFILE%\pages: their files and their text.
pub const PAGES: [(&str, &str); 2] = [
    ("thoron-tab-one.html", "<title>thoron-tab-one</title>one"),
    ("thoron-tab-two.html", "<title>thoron-tab-two</title>two"),
];
/// The name looked up until the Sandbox's network answers.
pub const NETWORK_HOST: &str = "update.vivaldi.com";
/// Vivaldi's feed of its newest version for Windows x64.
pub const VIVALDI_FEED: &str = "https://update.vivaldi.com/update/1.0/public/appcast.x64.xml";
/// Opera's newest installer for Windows.
pub const OPERA_URL: &str = "https://net.geo.opera.com/opera/stable/windows";
/// Invoke-WebRequest's own time limit, with no -TimeoutSec.
pub const WEB_SECONDS: f64 = 100.0;
/// What Invoke-WebRequest threw for an address that was $null or "" (measured).
pub const NO_URI: &str = "Cannot validate argument on parameter 'Uri'. The argument is null or empty. Provide an \
                          argument that is not null or empty, and then try the command again.";
/// What it threw for more than one address (measured).
pub const URIS: &str = "Cannot convert 'System.Object[]' to the type 'System.Uri' required by parameter 'Uri'. \
                        Specified method is not supported.";
/// The files the script's `Program` sends a program's output and errors to, in %TEMP%.
pub const PROGRAM_FILES: [&str; 2] = ["program-out.txt", "program-err.txt"];

/// `[xml]$content`. None: the content was "" (an empty document). Err: .NET's words, as the cast threw them.
pub fn read_feed(content: &str) -> std::result::Result<Option<Element>, String> {
    if content.is_empty() {
        return Ok(None);
    }
    xml::parse(content)
        .map(Some)
        .map_err(|e| format!("Cannot convert value \"{content}\" to type \"System.Xml.XmlDocument\". Error: \"{e}\""))
}

/// `($feed.rss.channel.item | Select-Object -First 1).enclosure`: the enclosures of the feed's first item.
pub fn first_enclosures(feed: &Element) -> Vec<&Element> {
    if !xml::local(&feed.name).eq_ignore_ascii_case("rss") {
        return Vec::new();
    }
    feed.named("channel")
        .flat_map(|channel| channel.named("item"))
        .next()
        .map(|item| item.named("enclosure").collect())
        .unwrap_or_default()
}

/// `$enclosure.<name>`: each enclosure's attribute (`version` is `sparkle:version`), those without one left out.
pub fn attribute_of(enclosures: &[&Element], name: &str) -> Vec<String> {
    enclosures
        .iter()
        .filter_map(|e| e.attribute(name).map(str::to_string))
        .collect()
}

/// The values as PowerShell holds what member enumeration gave: $null, one, or a list.
fn one_value(values: Vec<String>) -> Ps {
    match values.len() {
        0 => Ps::Null,
        1 => Ps::Str(values.into_iter().next().unwrap_or_default()),
        _ => Ps::List(values.into_iter().map(Ps::Str).collect()),
    }
}

/// The address `Invoke-WebRequest -Uri` was given. Err: what it threw for none or for more than one.
pub fn the_uri(values: &[String]) -> std::result::Result<String, String> {
    match values {
        [one] if !one.is_empty() => Ok(one.clone()),
        [] | [_] => Err(NO_URI.into()),
        _ => Err(URIS.into()),
    }
}

/// `vivaldi-opera-logon`, what the Sandbox runs at logon (run.ps1 was): the page server started; Vivaldi and Opera
/// downloaded, installed, opened on the two pages and closed; each one's session made into golden files
/// (thoron-qa-portable session-golden); thoron-detect and thoron-sessions run. Each step is written to
/// out\results.json as it is reached; a step that threw ends the steps with its message as `error`; then the PC
/// is shut down. Under any other account than the Sandbox's it stops at once.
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

/// The script's `Program`: one of the programs handed in (C:\ThoronTest\in\<name>), its output and errors read
/// back as UTF-8; "timeout" when it had not ended after five minutes (then ended). Err: Start-Process threw.
fn program(system: &dyn System, name: &str, args: &[String]) -> std::result::Result<Tool, String> {
    tool_run(
        system,
        &logon::inside_path(&["in", name]),
        args,
        None,
        PROGRAM_FILES,
        true,
    )
}

/// The script's `CloseAll`: each window of the browser closed as a person closes it, up to 40 s for it to end,
/// whether it was still running written down as `<name>_left_running`, whatever still runs ended.
fn close_all(system: &dyn System, r: &mut Ps, name: &str) {
    for window in system.main_windows(name) {
        system.close_window(window);
    }
    let end = system.now_ms() + 40_000;
    while system.running(name) && system.now_ms() < end {
        system.sleep(1000);
    }
    r.set(format!("{name}_left_running"), Ps::Bool(system.running(name)));
    system.kill_named(name);
}

/// The two browsers' profiles: Vivaldi's Default; Opera's Default, or its folder itself when there is none.
fn profiles(system: &dyn System) -> [(&'static str, String); 2] {
    let vivaldi = logon::join(&system.env("LOCALAPPDATA"), r"Vivaldi\User Data\Default");
    let mut opera = logon::join(&system.env("APPDATA"), r"Opera Software\Opera Stable\Default");
    if !system.exists(&opera) {
        opera = logon::join(&system.env("APPDATA"), r"Opera Software\Opera Stable");
    }
    [("vivaldi", vivaldi), ("opera", opera)]
}

/// A browser started on the two pages: `@('--no-first-run', '--no-default-browser-check') + $urls`.
fn opened(system: &dyn System, browser: &str, urls: &[String]) -> std::result::Result<(), String> {
    let mut args = vec!["--no-first-run".to_string(), "--no-default-browser-check".to_string()];
    args.extend(urls.iter().cloned());
    system
        .start(browser, &args, &Start::default())
        .map(|_| ())
        .map_err(|e| logon::start_failed(&e))
}

/// The script's steps, in its order. Err: what threw.
fn steps(system: &dyn System, r: &mut Ps) -> std::result::Result<(), String> {
    let home = system.env("USERPROFILE");
    let local = system.env("LOCALAPPDATA");
    let pages = logon::join(&home, "pages");
    if let Err(e) = system.make_dirs(&pages) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }
    for (file, text) in PAGES {
        if let Err(e) = logon::set_content_ascii(system, &logon::join(&pages, file), text) {
            eprintln!("Set-Content : {}", logon::system_message(&e));
        }
    }
    // the pages of session_golden's server (thoron-qa-sandbox-inside serve-pages), which thoron-qa-portable
    // session-import-check serves again on the host
    let how = Start {
        hidden: true,
        ..Start::default()
    };
    let args = ["serve-pages".to_string(), PAGES_PORT.to_string()];
    let server = system
        .start(&logon::inside_program(), &args, &how)
        .map_err(|e| logon::start_failed(&e))?;
    system.sleep(3000);
    let urls: Vec<String> = MARKS
        .iter()
        .map(|mark| format!("http://127.0.0.1:{PAGES_PORT}/p/{mark}"))
        .collect();
    let downloads = logon::join(&home, "Downloads");
    if let Err(e) = system.make_dirs(&downloads) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }

    mark(system, r, "network");
    // the Sandbox's network may come up a little after logon
    for _ in 0..90 {
        if system.resolves(NETWORK_HOST) {
            break;
        }
        system.sleep(2000);
    }
    mark(system, r, "vivaldi download");
    let content = system.web_text(VIVALDI_FEED, WEB_SECONDS)?;
    let feed = read_feed(&content)?;
    let enclosures = feed.as_ref().map(first_enclosures).unwrap_or_default();
    let url = attribute_of(&enclosures, "url");
    r.set("vivaldi_version", one_value(attribute_of(&enclosures, "version")));
    let vivaldi_setup = logon::join(&downloads, "Vivaldi.x64.exe");
    system.download(&the_uri(&url)?, &vivaldi_setup)?;
    mark(system, r, "vivaldi install");
    let args = ["--vivaldi-silent", "--do-not-launch-chrome"].map(String::from);
    let p = system
        .start(&vivaldi_setup, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(600_000));
    let vivaldi = logon::join(&local, r"Vivaldi\Application\vivaldi.exe");
    let installed = system.exists(&vivaldi);
    r.set("vivaldi_installed", Ps::Bool(installed));
    if installed {
        mark(system, r, "vivaldi start");
        opened(system, &vivaldi, &urls)?;
        system.sleep(30_000);
        close_all(system, r, "vivaldi");
    }

    mark(system, r, "opera download");
    let opera_setup = logon::join(&downloads, "OperaSetup.exe");
    system.download(OPERA_URL, &opera_setup)?;
    mark(system, r, "opera install");
    let args = [
        "--silent",
        "--allusers=0",
        "--launchopera=0",
        "--setdefaultbrowser=0",
        "--import-browser-data=0",
        "--enable-stats=0",
    ]
    .map(String::from);
    let p = system
        .start(&opera_setup, &args, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    system.wait(p, Some(900_000));
    // Get-ChildItem -Filter 'opera.exe' -Recurse | Select-Object -First 1
    let opera = logon::walk(system, &logon::join(&local, r"Programs\Opera"))
        .into_iter()
        .find(|(_, item)| item.name.eq_ignore_ascii_case("opera.exe"))
        .map(|(path, _)| path);
    r.set("opera_installed", Ps::Bool(opera.is_some()));
    if let Some(opera) = opera {
        mark(system, r, "opera start");
        opened(system, &opera, &urls)?;
        system.sleep(40_000);
        close_all(system, r, "opera");
    }

    mark(system, r, "golden");
    // each browser's own session (the two pages it was opened with) as golden files, with what describes the
    // machine taken out (thoron-qa-portable session-golden --from-profile): the host restores them in Thoron
    // (thoron-qa-portable session-import-check)
    let tools = logon::inside_path(&["in", "tools"]);
    let portable = logon::join(&tools, "thoron-qa-portable.exe");
    for (name, profile) in profiles(system) {
        let args: Vec<String> = vec![
            "session-golden".into(),
            "--browser".into(),
            "unused".into(),
            "--work".into(),
            system.env("TEMP"),
            "--out".into(),
            format!("\"{}\"", logon::inside_path(&["out", "golden", name])),
            "--from-profile".into(),
            format!("\"{profile}\""),
        ];
        let g = tool_run(system, &portable, &args, Some(tools.clone()), TOOL_FILES, false)?;
        r.set(format!("{name}_golden_exit"), g.exit);
        r.set(format!("{name}_golden"), Ps::Str(g.text + &g.errors));
    }
    system.kill(server);
    mark(system, r, "detect");
    let d = program(system, "thoron-detect.exe", &["--json".to_string()])?;
    r.set("detect_exit", d.exit);
    r.set("detect", Ps::Str(d.text));
    mark(system, r, "tabs");
    for (name, profile) in profiles(system) {
        // Start-Process joins the arguments with spaces: a path with a space is quoted
        let args = ["read".to_string(), "--profile".to_string(), format!("\"{profile}\"")];
        let t = program(system, "thoron-sessions.exe", &args)?;
        // the script's answer for a run that timed out had no errors at all
        let errors = if t.exit == Ps::from("timeout") {
            Ps::Null
        } else {
            Ps::Str(t.errors)
        };
        r.set(format!("{name}_tabs_exit"), t.exit);
        r.set(format!("{name}_tabs"), Ps::Str(t.text));
        r.set(format!("{name}_tabs_errors"), errors);
        // @(Get-ChildItem <profile>\Sessions -ErrorAction SilentlyContinue | ForEach-Object { $_.Name })
        let files = system
            .list(&logon::join(&profile, "Sessions"))
            .map(|items| {
                items
                    .into_iter()
                    .filter(|item| !item.hidden)
                    .map(|item| Ps::Str(item.name))
                    .collect()
            })
            .unwrap_or_default();
        r.set(format!("{name}_session_files"), Ps::List(files));
    }
    Ok(())
}
