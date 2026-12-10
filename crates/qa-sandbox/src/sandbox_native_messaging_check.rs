// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-sandbox sandbox-native-messaging-check`: native messaging in Thoron on a clean Windows, checked in
//! Windows Sandbox (ROADMAP P5.83). Its whole description is [`DOC`], its help.
//!
//! What ran inside the Sandbox with a copy of Python is now `thoron-qa-sandbox-inside`, copied in from `--tools`:
//! `native-messaging` registers the hosts, starts the browser and asks each host through the test extension (the Python
//! check's browser script), and `native-host <answer>` is the stand-in host itself (the Python check's host script),
//! started by a .bat file as before. The Sandbox starts `native-messaging-logon` at logon, which runs
//! `native-messaging` and shuts the PC down (PowerShell's run.ps1 was).
//!
//! On purpose unlike the Python browser script: the test page is first asked whether it can send a native message
//! ([`READY`]), since DevTools lists it before its scripts have chrome.runtime, and a question that threw is an error
//! with its words ([`answers`]), where that script read it as no answers at all.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson;
use thoron_common::pyjson::{json, Map, Value};
use thoron_common::rsa::KeyPair;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::sandbox_install_check::{self as sb, Results};
use thoron_qa::sandbox_portable_drive_check::sandbox_refusal;
use thoron_qa::{files, http, py};

use crate::logon;
use crate::shared::{self, Inside, SystemExit, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"Native messaging in Thoron on a clean Windows, checked in Windows Sandbox (ROADMAP P5.83).

A browser extension talks to a program on the PC (a password manager, a download manager) through native
messaging: the program registers a small "host" under a key of the
registry, and the browser finds it there and starts it when the extension asks. Programs register for the
browsers they know by name. Thoron looks under its own key first, then under the keys programs write for
Thorium and for Chromium, then under Chrome's, so a program that registered for any of those reaches Thoron.

Here a stand-in host (a small program that answers what it is sent) is registered under one key at a
time, and a test extension asks each one. Nothing of a real program is used and nothing leaves the Sandbox
(no network). The browser comes from a build's output folder, shared read-only. Steps:

    thoron     a host registered under Software\Thoron answers
    thorium    a host registered under Software\Thorium answers
    chromium   a host registered under Software\Chromium answers
    chrome     a host registered under Software\Google\Chrome answers
    edge       a host registered only under Software\Microsoft\Edge is not found: Thoron reads no other
               browser's key
    order      a host registered under both Thoron's and Chrome's key under one name: Thoron's answers

    thoron-qa-sandbox sandbox-native-messaging-check --browser-dir <out folder with thoron.exe> --work <new folder>
        [--tools <target>\release]
Exit status 0 only when every step passes.
"#;

/// What runs inside the Sandbox for this check.
pub const INSIDE: &[Inside] = &[
    ("native-messaging-logon", logon_main),
    ("native-messaging", inside_main),
    ("native-host", host_main),
];

pub const OWN: [&str; 2] = ["in", "out"];
/// Where the build's output folder is shared into the Sandbox (read-only).
pub const BROWSER_INSIDE: &str = r"C:\ThoronTest\browser";
/// Host name, the registry key (under HKCU) it is registered under, and what the step expects.
pub const HOSTS: [(&str, &str, &str); 5] = [
    ("dev.thoron.test.thoron", r"Software\Thoron", "thoron"),
    ("dev.thoron.test.thorium", r"Software\Thorium", "thorium"),
    ("dev.thoron.test.chromium", r"Software\Chromium", "chromium"),
    ("dev.thoron.test.chrome", r"Software\Google\Chrome", "chrome"),
    ("dev.thoron.test.edge", r"Software\Microsoft\Edge", "edge"),
];
/// Under Thoron's key (answers "thoron") and Chrome's ("chrome").
pub const BOTH: &str = "dev.thoron.test.both";

/// What the Sandbox starts at logon (the .wsb's LogonCommand).
pub const LOGON: &str = "native-messaging-logon";

/// `native-messaging-logon`, what the Sandbox runs at logon (run.ps1 was): `native-messaging` run with all it
/// writes kept in out\inside.txt, then the PC shut down. Anywhere but in Windows Sandbox it stops at once.
pub fn logon(system: &dyn logon::System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    logon::run_then_stop(
        system,
        &["native-messaging"],
        &logon::inside_path(&["out", "inside.txt"]),
    );
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// A test extension with a key of its own (so its id is known before it is loaded); its id.
pub fn extension(dest: &Path) -> io::Result<String> {
    extension_with_key(dest, &KeyPair::generate(2048)?.public_spki_der())
}

/// The test extension of the public key `public` (its SubjectPublicKeyInfo): its id.
pub fn extension_with_key(dest: &Path, public: &[u8]) -> io::Result<String> {
    let id = extension_id(public);
    if dest.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} exists", dest.display()),
        ));
    }
    fs::create_dir_all(dest)?;
    let manifest = json!({
        "manifest_version": 3, "name": "Thoron native messaging test", "version": "1.0",
        "key": base64_of(public), "permissions": ["nativeMessaging"]});
    files::write_text(&dest.join("manifest.json"), &py::dumps(&manifest))?;
    files::write_text(
        &dest.join("test.html"),
        "<!doctype html><title>native messaging test</title>",
    )?;
    Ok(id)
}

/// Chromium's id of an extension with the public key `public`: the first 32 hex digits of its SHA-256, each as a
/// letter from a to p.
pub fn extension_id(public: &[u8]) -> String {
    let hex = thoron_common::sha256::hex(&thoron_common::sha256::digest(public));
    hex.chars()
        .take(32)
        .map(|c| (b'a' + c.to_digit(16).unwrap_or(0) as u8) as char)
        .collect()
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// `(d.get(key) or {})` of what the page sent back: Python's AttributeError when `d` is not a dict.
fn object_at(d: &Value, key: &str) -> Result<Value> {
    Ok(py::or_else(
        py::get_of(d, key)?.cloned().unwrap_or(Value::Null),
        json!({}),
    ))
}

/// What each step found wrong, by step, in order. Err is the line of the error Python raised on an answer of
/// another shape (a `.get` or `.lower()` of what is not a dict or a text).
pub fn problems(found: &Results) -> Result<Vec<(String, Vec<String>)>> {
    let answers = py::or_else(found.get("answers").cloned().unwrap_or(Value::Null), json!({}));
    let answer = |name: &str| -> Result<Value> { Ok(py::get_of(&answers, name)?.cloned().unwrap_or(Value::Null)) };
    // `reply.get("host") if reply.get("echo") == {"ping": name} else None`
    let answered = |name: &str| -> Result<Option<Value>> {
        let reply = object_at(&py::or_else(answer(name)?, json!({})), "reply")?;
        if !py::eq_of(py::get_of(&reply, "echo")?, &json!({"ping": name})) {
            return Ok(None);
        }
        Ok(py::get_of(&reply, "host")?
            .filter(|h| !matches!(h, Value::Null))
            .cloned())
    };
    let shown = |got: &Option<Value>| got.as_ref().map(py::repr).unwrap_or_else(|| "None".into());
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for (name, key, step) in HOSTS {
        let got = answered(name)?;
        let issues = if step == "edge" {
            let error = py::get_of(&py::or_else(answer(name)?, json!({})), "error")?
                .cloned()
                .unwrap_or_else(|| json!(""));
            // `got is None and "not found" in error.lower()`: lower() only when got is None
            if got.is_none() && py::text_for(&error, "lower")?.to_lowercase().contains("not found") {
                Vec::new()
            } else {
                vec![format!(
                    "a host only under {key} should not be found; it answered {} ({})",
                    shown(&got),
                    py::repr(&error)
                )]
            }
        } else if got.as_ref().is_some_and(|g| g == step) {
            Vec::new()
        } else {
            vec![format!(
                "the host under {key} did not answer: {}",
                py::repr(&answer(name)?)
            )]
        };
        out.push((step.to_string(), issues));
    }
    let got = answered(BOTH)?;
    let order = if got.as_ref().is_some_and(|g| g == "thoron") {
        Vec::new()
    } else {
        vec![format!(
            "under both keys, {} answered, not Thoron's key's host",
            shown(&got)
        )]
    };
    out.push(("order".into(), order));
    if py::truthy_of(found.get("error")) {
        let stopped = format!("the run stopped: {}", py::str_of(found.get("error")));
        match out.iter_mut().find(|(step, _)| step == "thoron") {
            Some((_, issues)) => issues.insert(0, stopped),
            None => out.push(("thoron".into(), vec![stopped])),
        }
    }
    Ok(out)
}

/// The Sandbox's input in `work`: the program inside (from `tools`), the test extension, what it is to register,
/// and the configuration that shares the browser's folder and starts the program inside at logon.
pub fn prepare(browser_dir: &Path, work: &Path, tools: &Path) -> std::result::Result<(), SystemExit> {
    let os = |e: io::Error| SystemExit(format!("OSError: {}", thoron_qa::error::os_text(&e)));
    if work.exists() {
        fs::remove_dir_all(work).map_err(os)?;
    }
    for name in OWN {
        fs::create_dir_all(work.join(name)).map_err(os)?;
    }
    shared::copy_tools(
        tools,
        &[(INSIDE_PROGRAM, "thoron-qa-sandbox")],
        &work.join("in").join("tools"),
    )?;
    let ext_id = extension(&work.join("in").join("ext")).map_err(os)?;
    let hosts: Map = HOSTS
        .iter()
        .map(|(name, key, step)| (name.to_string(), json!([key, step])))
        .collect();
    let config = json!({"id": ext_id, "browser": BROWSER_INSIDE, "both": BOTH, "hosts": hosts});
    files::write_text(&work.join("in").join("config.json"), &py::dumps(&config)).map_err(os)?;
    files::write_text(&work.join("native-messaging.wsb"), &wsb(browser_dir, work)).map_err(os)?;
    Ok(())
}

/// The Sandbox's configuration: thoron-qa's, with the browser's folder shared read-only as well and [`LOGON`] at
/// logon.
pub fn wsb(browser_dir: &Path, work: &Path) -> String {
    let share = format!(
        "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>{BROWSER_INSIDE}</SandboxFolder>\
         <ReadOnly>true</ReadOnly></MappedFolder>",
        browser_dir.display()
    );
    sb::wsb(work, &logon::logon_command(LOGON)).replace("</MappedFolders>", &format!("{share}</MappedFolders>"))
}

/// `str(Path(text))`: a path as pathlib writes it (this system's separators, no empty or "." steps, no trailing
/// separator; "." for nothing).
fn path_text(text: &str) -> String {
    let sep = if cfg!(windows) { '\\' } else { '/' };
    let text = if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text.to_string()
    };
    let rooted = text.starts_with(sep);
    let parts: Vec<&str> = text.split(sep).filter(|p| !p.is_empty() && *p != ".").collect();
    let joined = parts.join(&sep.to_string());
    match (rooted, joined.is_empty()) {
        (true, _) => format!("{sep}{joined}"),
        (false, true) => ".".into(),
        (false, false) => joined,
    }
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let command = "sandbox-native-messaging-check";
    let opts = [
        Opt::new("--browser-dir", Kind::Text)
            .required()
            .help("a folder with thoron.exe and its files"),
        Opt::new("--work", Kind::Text).required().help("a new or empty folder"),
        Opt::new("--timeout", Kind::Float),
        shared::tools_option(),
    ];
    let description = DOC;
    let a = match shared::parse(command, description, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let work = thoron_common::paths::resolve(Path::new(a.get("--work").unwrap_or_default()));
    let browser_dir = PathBuf::from(a.get("--browser-dir").unwrap_or_default());
    let timeout = a.float("--timeout").unwrap_or(900.0);
    if work.exists() {
        let entries = match fs::read_dir(&work) {
            Ok(entries) => entries,
            Err(e) => {
                let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
                return 1;
            }
        };
        let others = entries.flatten().any(|x| {
            let name = x.file_name().to_string_lossy().into_owned();
            let suffix = match name.rfind('.') {
                Some(i) if i > 0 && i < name.len() - 1 => name[i..].to_lowercase(),
                _ => String::new(),
            };
            !OWN.contains(&name.as_str()) && suffix != ".wsb"
        });
        if others {
            let _ = writeln!(
                out,
                "refused: --work {} holds more than this check writes there",
                work.display()
            );
            return 2;
        }
    }
    if let Some(refused) = sandbox_refusal() {
        let _ = writeln!(out, "refused: {refused}");
        return 2;
    }
    if !browser_dir.join("thoron.exe").is_file() {
        let _ = writeln!(
            out,
            "refused: no thoron.exe in {}",
            path_text(a.get("--browser-dir").unwrap_or_default())
        );
        return 2;
    }
    if let Err(stop) = prepare(
        &thoron_common::paths::resolve(&browser_dir),
        &work,
        &shared::tools_folder(&a),
    ) {
        return stop.exit(err);
    }
    if let Err(e) = shared::start(&work.join("native-messaging.wsb")) {
        let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
        return 1;
    }
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = sb::read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = sb::read_results(&results);
    }
    sb::close_sandbox(60.0);
    if !py::truthy_of(found.get("done")) {
        let _ = writeln!(
            out,
            "NATIVE MESSAGING CHECK: NOT FINISHED ({})",
            py::repr(&Value::Map(found))
        );
        return 1;
    }
    report(&found, out, err)
}

/// Each step's verdict and problems, then the total; the exit status. An error Python raised while judging is its
/// last line on `err`, exit 1, before any step is written, as Python judged every step first.
pub fn report(found: &Results, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let steps = match problems(found) {
        Ok(steps) => steps,
        Err(e) => {
            let _ = writeln!(err, "{}", e.line());
            return 1;
        }
    };
    let mut count = 0;
    for (step, issues) in steps {
        let _ = writeln!(out, "{}  {step}", if issues.is_empty() { "PASS" } else { "FAIL" });
        for issue in &issues {
            let _ = writeln!(out, "      {issue}");
        }
        count += issues.len();
    }
    let verdict = if count == 0 {
        "PASSED".to_string()
    } else {
        format!("FAILED ({count} problem(s))")
    };
    let _ = writeln!(out, "NATIVE MESSAGING CHECK: {verdict}");
    if count == 0 {
        0
    } else {
        1
    }
}

// --- inside the Sandbox ---------------------------------------------------------------------------------------------

/// Where the check's input is inside the Sandbox.
pub const IN: &str = r"C:\ThoronTest\in";
/// Where the findings go inside the Sandbox.
pub const OUT: &str = r"C:\ThoronTest\out";
/// Where the hosts, their manifests and the browser's profile are made.
pub const NM: &str = r"C:\nm";

/// Why the program refuses to run here: anywhere but in Windows Sandbox (its account is WDAGUtilityAccount).
pub fn refusal(username: &str) -> Option<&'static str> {
    if username.to_lowercase() != "wdagutilityaccount" {
        Some("only inside Windows Sandbox")
    } else {
        None
    }
}

/// `native-messaging`: the hosts registered, the browser started with the test extension, and each host asked
/// through it; results.json in the output folder.
pub fn inside_main(_args: &[String]) -> u8 {
    let user = std::env::var("USERNAME").unwrap_or_default();
    if let Some(why) = refusal(&user) {
        println!("{why}");
        return 1;
    }
    match Run::new(Path::new(IN), Path::new(OUT), Path::new(NM)) {
        Ok(mut inside) => {
            inside.run();
            0
        }
        Err(e) => {
            eprintln!("{}: {e}", e.kind());
            1
        }
    }
}

/// The text of a host's .bat file: the program inside with the host command and its answer.
pub fn bat_text(program: &Path, answer: &str) -> String {
    format!("@\"{}\" native-host {answer}\r\n", program.display())
}

/// The manifest of a host (what its registry value names).
pub fn host_manifest(name: &str, bat: &Path, origin: &str) -> String {
    py::dumps(
        &json!({"name": name, "description": "Thoron test host", "path": bat.display().to_string(),
                      "type": "stdio", "allowed_origins": [origin]}),
    )
}

/// The run inside the Sandbox: its configuration and what it found so far.
struct Run {
    out: PathBuf,
    nm: PathBuf,
    input: PathBuf,
    config: Value,
    origin: String,
    program: PathBuf,
    results: Map,
}

impl Run {
    /// The configuration read and the hosts' folder made (outside the run's own error handling, as in Python).
    fn new(input: &Path, out: &Path, nm: &Path) -> Result<Run> {
        let mut results = Map::new();
        results.insert("done".into(), json!(false));
        let config = py::loads(&files::read_text(&input.join("config.json"))?)?;
        fs::create_dir_all(nm)?;
        let id = config.get("id").ok_or_else(|| Error::key("id"))?;
        let origin = format!("chrome-extension://{}/", py::str(id));
        let program =
            std::env::current_exe().unwrap_or_else(|_| input.join("tools").join(format!("{INSIDE_PROGRAM}.exe")));
        Ok(Run {
            out: out.to_path_buf(),
            nm: nm.to_path_buf(),
            input: input.to_path_buf(),
            config,
            origin,
            program,
            results,
        })
    }

    fn save(&self) {
        let text = py::dumps_indent(&Value::Map(self.results.clone()), 1);
        let _ = files::write_text(&self.out.join("results.json"), &text);
    }

    fn register(&self, name: &str, key: &str, answer: &str) -> Result<()> {
        let bat = self.nm.join(format!("{name}-{answer}.bat"));
        files::write_text(&bat, &bat_text(&self.program, answer))?;
        let manifest = self.nm.join(format!("{name}-{answer}.json"));
        files::write_text(&manifest, &host_manifest(name, &bat, &self.origin))?;
        registry::set_default(
            &format!("{key}\\NativeMessagingHosts\\{name}"),
            &manifest.display().to_string(),
        )?;
        Ok(())
    }

    fn run(&mut self) {
        if let Err(e) = self.steps() {
            self.results
                .insert("error".into(), json!(format!("{}: {e}", shared::type_name(&e))));
        }
        self.results.insert("done".into(), json!(true));
        self.save();
    }

    fn steps(&mut self) -> Result<()> {
        let hosts = self
            .config
            .get("hosts")
            .and_then(Value::as_object)
            .cloned()
            .ok_or_else(|| Error::key("hosts"))?;
        for (name, entry) in &hosts {
            let key = entry.get(0).map(py::str).unwrap_or_default();
            let answer = entry.get(1).map(py::str).unwrap_or_default();
            self.register(&name.to_string_lossy(), &key, &answer)?;
        }
        let both = self.config.get("both").map(py::str).ok_or_else(|| Error::key("both"))?;
        self.register(&both, r"Software\Thoron", "thoron")?;
        self.register(&both, r"Software\Google\Chrome", "chrome")?;
        self.results.insert("registered".into(), json!(true));
        self.save();
        let profile = self.nm.join("profile");
        let browser_dir = self
            .config
            .get("browser")
            .map(py::str)
            .ok_or_else(|| Error::key("browser"))?;
        let browser = PathBuf::from(browser_dir).join("thoron.exe");
        let mut proc = Process::spawn(Command::new(&browser).args([
            format!("--user-data-dir={}", profile.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-background-networking".into(),
            format!("--load-extension={}", self.input.join("ext").display()),
            "--disable-features=DisableLoadExtensionCommandLineSwitch".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
            "about:blank".into(),
        ]))?;
        let mut port = None;
        for _ in 0..240 {
            let text = fs::read_to_string(profile.join("DevToolsActivePort")).unwrap_or_default();
            if let Some(n) = text.split_whitespace().next().and_then(|w| w.parse::<u16>().ok()) {
                port = Some(n);
                break;
            }
            py::sleep(0.5);
        }
        self.results.insert("devtools".into(), json!(port.is_some()));
        let Some(port) = port else {
            // the address Python then asked for had no port
            return Err(Error::Value("nonnumeric port: 'None'".into()));
        };
        // an extension page is opened through DevTools: a browser drops such addresses from its command line
        let new = format!("http://127.0.0.1:{port}/json/new?{}test.html", self.origin);
        for _ in 0..60 {
            match http::open("PUT", &new, 10.0) {
                Ok(_) => break,
                Err(e) if e.is_os() => py::sleep(0.5),
                Err(e) => return Err(e),
            }
        }
        let mut page = None;
        for _ in 0..120 {
            let targets = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
            // `next((t for t in targets if t.get("url", "").startswith(origin)), None)`, as Python reads each
            page = None;
            for t in py::iter_of(&targets)? {
                let url = py::get_of(&t, "url")?.cloned().unwrap_or_else(|| json!(""));
                if py::text_for(&url, "startswith")?.starts_with(&self.origin) {
                    page = Some(t);
                    break;
                }
            }
            if page.is_some() {
                break;
            }
            py::sleep(0.5);
        }
        self.results.insert("extension_page".into(), json!(page.is_some()));
        let page = page.ok_or_else(|| Error::Type("'NoneType' object is not subscriptable".into()))?;
        let url = page
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        let mut ws = WebSocket::new(&url)?;
        // Unlike the Python browser script: the page is listed before its scripts can use chrome.runtime (measured in
        // the Sandbox: a question 100 ms after it was listed threw, and that script read that as no answers), so the
        // page is asked first whether it can send a native message, for up to READY_SECONDS.
        let mut ready = false;
        for _ in 0..(READY_SECONDS * 4) {
            let reply = ws.call("Runtime.evaluate", json!({"expression": READY, "returnByValue": true}))?;
            if matches!(
                reply.get("result").and_then(|r| r.get("value")),
                Some(Value::Bool(true))
            ) {
                ready = true;
                break;
            }
            py::sleep(0.25);
        }
        if !ready {
            return Err(Error::Value(format!(
                "the test page had no chrome.runtime.sendNativeMessage after {READY_SECONDS} s"
            )));
        }
        let mut names: Vec<Value> = hosts.keys().map(|k| json!(k)).collect();
        names.push(json!(both));
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": ask(&Value::List(names)), "awaitPromise": true, "returnByValue": true}),
        )?;
        self.results.insert("answers".into(), Value::Map(answers(&reply)?));
        ws.close();
        proc.kill();
        Ok(())
    }
}

/// What the test page is asked until it says true: its scripts can send a native message.
pub const READY: &str =
    "typeof chrome !== 'undefined' && !!chrome.runtime && typeof chrome.runtime.sendNativeMessage === 'function'";
/// How long the test page may take to say so.
pub const READY_SECONDS: u32 = 30;

/// The hosts' answers in the reply of [`ask`]'s Runtime.evaluate: by name, its reply and its error. Unlike the Python
/// browser script, a question that threw, or a value that is not a list, is an error with its words (that script read
/// both as no answers at all).
pub fn answers(reply: &Value) -> Result<Map> {
    if let Some(details) = reply.get("exceptionDetails") {
        let text = details.get("text").map(py::str).unwrap_or_default();
        let what = details
            .get("exception")
            .and_then(|e| e.get("description"))
            .map(py::str)
            .unwrap_or_default();
        return Err(Error::Value(
            format!("the page's question threw: {text} {what}")
                .trim_end()
                .to_string(),
        ));
    }
    let value = reply
        .get("result")
        .ok_or_else(|| Error::key("result"))?
        .get("value")
        .ok_or_else(|| Error::key("value"))?;
    let Some(items) = value.as_array() else {
        return Err(Error::Value(format!(
            "the page answered {} where a list of answers was asked for",
            py::dumps(value)
        )));
    };
    let mut answers = Map::new();
    for item in items {
        let (n, r, e) = match item.as_array().map(Vec::as_slice) {
            Some([n, r, e]) => (n.clone(), r.clone(), e.clone()),
            Some(more) if more.len() > 3 => return Err(Error::Value("too many values to unpack (expected 3)".into())),
            Some(fewer) => {
                return Err(Error::Value(format!(
                    "not enough values to unpack (expected 3, got {})",
                    fewer.len()
                )))
            }
            None => return Err(Error::Value("not enough values to unpack (expected 3)".into())),
        };
        answers.insert(py::str(&n).into(), json!({"reply": r, "error": e}));
    }
    Ok(answers)
}

/// The page's question to every host: each name, its reply (or null) and the error it got (or '').
pub fn ask(names: &Value) -> String {
    format!(
        "Promise.all({}.map((n) => new Promise((done) => chrome.runtime.sendNativeMessage(n, {{ping: n}}, \
         (reply) => done([n, reply || null, chrome.runtime.lastError ? chrome.runtime.lastError.message : \
         ''])))))",
        py::dumps(names)
    )
}

/// `native-host <answer>`: the stand-in host. It reads one message (its length, 4 bytes little-endian, then its
/// JSON) and answers with the message and its own name.
pub fn host_main(args: &[String]) -> u8 {
    let answer = args.first().cloned().unwrap_or_default();
    match host(&answer, &mut io::stdin().lock(), &mut io::stdout().lock()) {
        Ok(()) => 0,
        Err(line) => {
            eprintln!("{line}");
            1
        }
    }
}

/// One message read from `input` and answered on `output`: `{"echo": <message>, "host": <answer>}`, framed the
/// same way.
pub fn host(answer: &str, input: &mut dyn Read, output: &mut dyn Write) -> std::result::Result<(), String> {
    let mut size = [0u8; 4];
    input
        .read_exact(&mut size)
        .map_err(|_| "struct.error: unpack requires a buffer of 4 bytes".to_string())?;
    let mut message = Vec::new();
    let os = |e: io::Error| Error::from(e).line();
    input
        .take(u64::from(u32::from_le_bytes(size)))
        .read_to_end(&mut message)
        .map_err(os)?;
    // json.loads and json.dumps of the host: what the extension sent, kept as Python kept it
    let message = pyjson::loads_bytes(&message).map_err(|e| format!("{}: {e}", e.qualified_name()))?;
    let reply = pyjson::Value::map([("echo", message), ("host", pyjson::Value::str(answer))]);
    let reply = pyjson::dumps(&reply, pyjson::Style::default());
    let mut framed = (reply.len() as u32).to_le_bytes().to_vec();
    framed.extend_from_slice(reply.as_bytes());
    output.write_all(&framed).map_err(os)?;
    output.flush().map_err(os)?;
    Ok(())
}

/// The registry of the user (`winreg` of the Python script).
mod registry {
    use thoron_qa::error::{Error, Result};

    /// `winreg.CreateKey(HKEY_CURRENT_USER, key)` and its default value set to `value` (REG_SZ).
    #[cfg(windows)]
    pub fn set_default(key: &str, value: &str) -> Result<()> {
        use std::ffi::c_void;
        type Hkey = *mut c_void;
        const HKEY_CURRENT_USER: isize = 0x8000_0001_u32 as i32 as isize;
        const KEY_WRITE: u32 = 0x20006;
        const REG_SZ: u32 = 1;
        #[link(name = "advapi32")]
        extern "system" {
            fn RegCreateKeyExW(
                key: Hkey,
                sub_key: *const u16,
                reserved: u32,
                class: *const u16,
                options: u32,
                desired: u32,
                security: *const c_void,
                result: *mut Hkey,
                disposition: *mut u32,
            ) -> i32;
            fn RegSetValueExW(key: Hkey, name: *const u16, reserved: u32, kind: u32, data: *const u8, size: u32)
                -> i32;
            fn RegCloseKey(key: Hkey) -> i32;
        }
        let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
        let fail = |code: i32| Error::from(std::io::Error::from_raw_os_error(code));
        let sub_key = wide(key);
        let data = wide(value);
        let mut handle: Hkey = std::ptr::null_mut();
        // SAFETY: `sub_key` is NUL-terminated UTF-16 that outlives the call; `handle` is written by it.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER as Hkey,
                sub_key.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut handle,
                std::ptr::null_mut(),
            )
        };
        if status != 0 {
            return Err(fail(status));
        }
        // SAFETY: `handle` is the key just opened; `data` holds `data.len()` UTF-16 units, the NUL included.
        let status = unsafe {
            RegSetValueExW(
                handle,
                std::ptr::null(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            )
        };
        // SAFETY: `handle` is open and closed once, here.
        unsafe { RegCloseKey(handle) };
        if status != 0 {
            return Err(fail(status));
        }
        Ok(())
    }

    #[cfg(not(windows))]
    pub fn set_default(_key: &str, _value: &str) -> Result<()> {
        Err(Error::Os("the registry is Windows only".into()))
    }
}
