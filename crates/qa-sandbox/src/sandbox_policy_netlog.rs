// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_policy_netlog.py: what Thoron's policies switch off, measured in Windows Sandbox (ROADMAP
//! S.10). Its whole description is [`DOC`], the help of `thoron-qa-sandbox sandbox-policy-netlog`.
//!
//! What the script run.ps1 did in the Sandbox at logon is now [`logon`], the command `policy-netlog-logon` of
//! `thoron-qa-sandbox-inside`, which the check copies in from `--tools`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::powershell::{self, Ps};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::netlog_hosts as nh;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, escape, read_results, Results};

use crate::logon::{self, Start, System};
use crate::shared::{self, Inside, INSIDE_PROGRAM};

/// The docstring: the help of the command.
pub const DOC: &str = r#"What Thoron's policies switch off, measured (ROADMAP S.10). Windows only.

docs/security/NETWORK.md names policies that switch a contact off. Setting a policy needs the machine's
registry, which a test must not touch on this PC, so this check runs in Windows Sandbox (a clean Windows, gone
when it closes). Unlike the installer check, its network is on: the measurement is online, as
`thoron-qa-linux netlog-hosts` is, and the browser really reaches the hosts it asks for.

In the Sandbox the build's installer installs Thoron for the user, then Thoron runs twice, each time on a new
profile, headless, with `about:blank` and Chromium's network log, for --seconds:

    without   no policy
    with      the policies below, set in HKLM\SOFTWARE\Policies\Chromium (where a Thoron build reads them)

The two logs are read here with `netlog_hosts.digest` and compared host by host: a host the policies are meant
to switch off must not be asked in the run with them, and one they are meant to reduce asked less; a host
the build does not ask even without the policies is named, as nothing could be shown for it.

    py -3 -I tools/qa/sandbox_policy_netlog.py --installer <out>\thoron_AVX2_mini_installer.exe --work <scratch>
        [--seconds 240] [--md <report.md>] [--tools <target>\release]
"#;

/// Where the shared folders are inside the Sandbox.
pub const INSIDE: &str = r"C:\ThoronTest";
/// Where a Thoron build reads its policies.
pub const POLICY_KEY: &str = r#"HKLM:\SOFTWARE\Policies\Chromium"#;

/// What a policy does to the hosts it acts on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    /// No request any more.
    Off,
    /// Fewer requests: Chromium keeps the components that matter for security up to date even with
    /// ComponentUpdatesEnabled off.
    Fewer,
}

/// name: (registry value, the hosts it acts on as docs/security/NETWORK.md names them, and what it does to them).
pub const POLICIES: [(&str, i64, &[&str], Effect); 5] = [
    ("AIModeSettings", 1, &["www.google.com"], Effect::Off),
    // clients2.google.com is shared with extensions
    ("BrowserNetworkTimeQueriesEnabled", 0, &[], Effect::Off),
    ("ComponentUpdatesEnabled", 0, &["update.googleapis.com"], Effect::Fewer),
    (
        "SafeBrowsingProtectionLevel",
        0,
        &["safebrowsing.googleapis.com"],
        Effect::Off,
    ),
    ("BlockExternalExtensions", 1, &[], Effect::Off),
];

/// What the Sandbox starts at logon (the .wsb's LogonCommand), a command of `thoron-qa-sandbox-inside`.
pub const LOGON: &str = "policy-netlog-logon";
/// What runs inside the Sandbox for this check.
pub const INSIDE_COMMANDS: &[Inside] = &[(LOGON, logon_main)];
/// The program the check copies into the Sandbox, with its cargo package.
pub const PROGRAMS: [(&str, &str); 1] = [(INSIDE_PROGRAM, "thoron-qa-sandbox")];

/// What `Copy-Item` threw for the installer when `in` had none.
pub const NO_INSTALLER: &str = "Cannot bind argument to parameter 'Path' because it is null.";
/// What `Start-Sleep -Seconds $seconds` threw when in\seconds.txt held no number.
pub const NO_SECONDS: &str = "Cannot validate argument on parameter 'Seconds'. The argument is null, empty, or an \
     element of the argument collection contains a null value. Supply a collection that does not contain any null \
     values and then try the command again.";
/// What `New-ItemProperty` threw for a line of policies.txt with no name.
pub const NO_NAME: &str = "Cannot bind argument to parameter 'Name' because it is an empty string.";
/// What `[int]$value` threw for a line of policies.txt with more than one `=` (its value then a list).
pub const LIST_VALUE: &str =
    "Cannot convert the \"System.Object[]\" value of type \"System.Object[]\" to type \"System.Int32\".";

/// `policy-netlog-logon`, what the Sandbox runs at logon (run.ps1 was). The installer found in `in` is installed,
/// then Thoron runs twice on a new profile, headless with Chromium's network log, for the seconds of
/// in\seconds.txt: without policies, then with those of in\policies.txt set in [`POLICY_KEY`]. What came of it
/// is written to out\results.json (the steps' times to out\trace.txt) and the PC is shut down. A step that threw
/// in the script ends the runs with its message as `error`. Anywhere but in Windows Sandbox it stops at once.
pub fn logon(system: &dyn System, out: &mut dyn Write) -> u8 {
    if let Some(code) = logon::outside_sandbox(system, out) {
        return code;
    }
    let folder = logon::inside_path(&["out"]);
    let seconds = seconds_to_run(system);
    let trace = |text: &str| {
        let line = format!("{} {text}", system.clock());
        if let Err(e) = system.add_line(&logon::join(&folder, "trace.txt"), &line) {
            eprintln!("Add-Content : {}", logon::system_message(&e));
        }
    };
    let mut r = Ps::Ordered(Vec::new());
    if let Err(error) = runs(system, seconds, &trace, &mut r) {
        r.set("error", Ps::Str(error));
    }
    r.set("done", Ps::Bool(true));
    let results = logon::join(&folder, "results.json");
    if let Err(e) = system.set_content(&results, &powershell::convert_to_json(&r, 4)) {
        eprintln!("Set-Content : {}", logon::system_message(&e));
    }
    trace("done");
    system.stop_computer();
    0
}

fn logon_main(_args: &[String]) -> u8 {
    logon(&logon::Real::default(), &mut io::stdout())
}

/// `$seconds = [int](Get-Content 'C:\ThoronTest\in\seconds.txt' -Raw)`: None when the conversion threw (the
/// variable then never set); a file that could not be read is 0, as `[int]$null` is.
fn seconds_to_run(system: &dyn System) -> Option<i32> {
    let text = logon::read_text(system, &logon::inside_path(&["in", "seconds.txt"])).unwrap_or_default();
    match logon::to_int(&text) {
        Ok(seconds) => Some(seconds),
        Err(error) => {
            eprintln!("{error}");
            None
        }
    }
}

/// `Start-Sleep -Seconds $seconds`; Err: what it threw.
fn sleep_for(system: &dyn System, seconds: Option<i32>) -> std::result::Result<(), String> {
    match seconds {
        None => Err(NO_SECONDS.to_string()),
        Some(n) if n < 0 => Err(format!(
            "Cannot validate argument on parameter 'Seconds'. The {n} argument is less than the minimum allowed \
             range of 0. Supply an argument that is greater than or equal to 0 and then try the command again."
        )),
        Some(n) => {
            system.sleep(n as u64 * 1000);
            Ok(())
        }
    }
}

/// `[DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() / 1000` as PowerShell divides an Int64: an integer when it
/// divides exactly, else a double.
pub fn unix_seconds(ms: i64) -> Ps {
    if ms % 1000 == 0 {
        Ps::Int(ms / 1000)
    } else {
        Ps::Double(ms as f64 / 1000.0)
    }
}

/// The script's `try` block: the install and the two runs, `r` filled as they go. Err: the message of what threw.
fn runs(
    system: &dyn System,
    seconds: Option<i32>,
    trace: &dyn Fn(&str),
    r: &mut Ps,
) -> std::result::Result<(), String> {
    let input = logon::inside_path(&["in"]);
    let out = logon::inside_path(&["out"]);
    // Get-ChildItem 'C:\ThoronTest\in' -Filter '*.exe' | Select-Object -First 1
    let shared = system
        .list(&input)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, _)| name)
        .find(|name| name.to_lowercase().ends_with(".exe"))
        .ok_or_else(|| NO_INSTALLER.to_string())?;
    let temp = system.env("TEMP");
    let installer = logon::join(&temp, &shared);
    if let Err(e) = system.copy(&logon::join(&input, &shared), &installer) {
        eprintln!("Copy-Item : {}", logon::system_message(&e));
    }
    trace("install");
    let quiet = ["--silent", "--do-not-launch-chrome"].map(String::from);
    let p = system
        .start(&installer, &quiet, &Start::default())
        .map_err(|e| logon::start_failed(&e))?;
    if !system.wait(p, Some(300_000)) {
        system.kill(p);
    }
    r.set("install_exit", system.exit_code(p).map_or(Ps::Null, Ps::Int));
    let exe = logon::join(&system.env("LOCALAPPDATA"), r"Thoron\Application\thoron.exe");
    for run in ["without", "with"] {
        if run == "with" {
            set_policies(system, r)?;
        }
        let profile = logon::join(&temp, &format!("profile-{run}"));
        let log = logon::join(&out, &format!("netlog-{run}.json"));
        trace(&format!("run {run}"));
        r.set(format!("launched_{run}"), unix_seconds(system.now_ms()));
        let flags = [
            "--headless=new".to_string(),
            format!("--user-data-dir={profile}"),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            format!("--log-net-log={log}"),
            "--net-log-capture-mode=Default".into(),
            "about:blank".into(),
        ];
        system
            .start(&exe, &flags, &Start::default())
            .map_err(|e| logon::start_failed(&e))?;
        sleep_for(system, seconds)?;
        system.kill_named("thoron");
        system.sleep(5000);
    }
    Ok(())
}

/// The policies of in\policies.txt (`name=value` lines) set in [`POLICY_KEY`], made anew; `policies` is then the
/// names the key holds, in Get-Member's order. Err: the message of what threw.
fn set_policies(system: &dyn System, r: &mut Ps) -> std::result::Result<(), String> {
    if let Err(e) = system.new_key(POLICY_KEY) {
        eprintln!("New-Item : {}", logon::system_message(&e));
    }
    let lines = logon::read_lines(system, &logon::inside_path(&["in", "policies.txt"])).unwrap_or_default();
    for line in lines {
        // $name, $value = $line.Split('='): $value is $null for no `=`, a list for more than one
        let parts: Vec<&str> = line.split('=').collect();
        let value = match parts.len() {
            1 => 0,
            2 => logon::to_int(parts[1])?,
            _ => return Err(LIST_VALUE.into()),
        };
        if parts[0].is_empty() {
            return Err(NO_NAME.into());
        }
        if let Err(e) = system.set_dword(POLICY_KEY, parts[0], value) {
            eprintln!("New-ItemProperty : {}", logon::system_message(&e));
        }
    }
    // Get-ItemProperty | Get-Member -MemberType NoteProperty, without the provider's own (PSPath and so on)
    let mut names: Vec<String> = system
        .value_names(POLICY_KEY)
        .unwrap_or_default()
        .into_iter()
        .filter(|name| !name.get(..2).is_some_and(|start| start.eq_ignore_ascii_case("ps")))
        .collect();
    names.sort_by(|a, b| logon::ordinal_ignore_case(a, b));
    r.set("policies", Ps::List(names.into_iter().map(Ps::Str).collect()));
    Ok(())
}

/// in\policies.txt as the check writes it: a `name=value` line a policy.
pub fn policies_text() -> String {
    let policies: Vec<String> = POLICIES.iter().map(|(n, v, _, _)| format!("{n}={v}")).collect();
    policies.join("\n")
}

/// The hosts a run asked, each with how many requests.
pub type Hosts = BTreeMap<String, i64>;

/// The Sandbox: networking on (an online measurement), no GPU, the two shared folders, [`LOGON`] at logon.
pub fn wsb(work: &Path) -> String {
    let folders: String = ["in", "out"]
        .iter()
        .map(|name| {
            format!(
                "<MappedFolder><HostFolder>{}</HostFolder><SandboxFolder>{INSIDE}\\{name}</SandboxFolder>\
                 <ReadOnly>{}</ReadOnly></MappedFolder>",
                escape(&work.join(name).display().to_string()),
                if *name == "in" { "true" } else { "false" }
            )
        })
        .collect();
    format!(
        "<Configuration><VGpu>Disable</VGpu><Networking>Default</Networking><MemoryInMB>4096</MemoryInMB>\
         <ClipboardRedirection>Disable</ClipboardRedirection><PrinterRedirection>Disable</PrinterRedirection>\
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>{}</Command></LogonCommand></Configuration>",
        escape(&logon::logon_command(LOGON))
    )
}

/// The hosts a run asked (requests), each with how many requests.
pub fn hosts_of(log_text: &str, launched: Option<f64>) -> Hosts {
    let mut found = Hosts::new();
    let digest = nh::digest(log_text, None, launched);
    for request in digest.get("requests").and_then(Value::as_array).into_iter().flatten() {
        let host = request.get("host").map(py::str).unwrap_or_else(|| "None".into());
        *found.entry(host).or_insert(0) += 1;
    }
    found
}

/// Where the policies did not do what they are meant to (problems), and what this run could not show (notes: a
/// host the build did not ask even without the policy).
pub fn compare(without: &Hosts, with: &Hosts) -> (Vec<String>, Vec<String>) {
    let mut problems = Vec::new();
    let mut notes = Vec::new();
    for (name, _, hosts, effect) in POLICIES {
        for host in hosts {
            let asked = with.get(*host).copied().unwrap_or(0);
            match without.get(*host) {
                None => notes.push(format!(
                    "{name}: {host} was not asked even without the policy; nothing to switch off here"
                )),
                Some(_) if effect == Effect::Off && with.contains_key(*host) => problems.push(format!(
                    "{name}: {host} was still asked with the policy ({asked} request(s))"
                )),
                Some(before) if effect == Effect::Fewer && asked >= *before => problems.push(format!(
                    "{name}: {host} was asked as often with the policy ({asked} against {before})"
                )),
                Some(_) => {}
            }
        }
    }
    (problems, notes)
}

/// The two runs side by side, host by host, in Markdown.
pub fn report(without: &Hosts, with: &Hosts, seconds: f64) -> String {
    let mut lines = vec![
        format!(
            "Two runs of {} s in Windows Sandbox, each on a new profile, headless with about:blank:",
            py::format_g(seconds)
        ),
        String::new(),
        "| Host | Without the policies | With them |".into(),
        "|---|---|---|".into(),
    ];
    let hosts: BTreeSet<&String> = without.keys().chain(with.keys()).collect();
    for host in hosts {
        lines.push(format!(
            "| `{host}` | {} | {} |",
            without.get(host).copied().unwrap_or(0),
            with.get(host).copied().unwrap_or(0)
        ));
    }
    let set: Vec<String> = POLICIES.iter().map(|(n, v, _, _)| format!("`{n}` = {v}")).collect();
    lines.push(String::new());
    lines.push(format!(
        "Policies (HKLM\\SOFTWARE\\Policies\\Chromium): {}.",
        set.join(", ")
    ));
    lines.join("\n") + "\n"
}

/// The Sandbox's input in `work`: the installer, the run's length, the policies, the program inside (from
/// `tools`, under in\tools so that it is not taken for the installer) and the configuration.
pub fn prepare(installer: &Path, work: &Path, tools: &Path, seconds: f64) -> Result<PathBuf> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("in").join("tools"))?;
    fs::create_dir(work.join("out"))?;
    files::copy2(
        installer,
        &work.join("in").join(installer.file_name().unwrap_or_default()),
    )?;
    fs::write(
        work.join("in").join("seconds.txt"),
        (seconds.trunc() as i64).to_string(),
    )?;
    files::write_text(&work.join("in").join("policies.txt"), &policies_text())?;
    for (name, _) in PROGRAMS {
        let file = format!("{name}.exe");
        files::copy2(&tools.join(&file), &work.join("in").join("tools").join(&file))?;
    }
    let config = work.join("thoron-policies.wsb");
    fs::write(&config, wsb(work))?;
    Ok(config)
}

/// The Sandbox run: its input prepared, the Sandbox started, its findings read until it is done or `timeout`
/// seconds have passed, then the Sandbox closed.
pub fn run(installer: &Path, work: &Path, tools: &Path, seconds: f64, timeout: f64) -> Result<Results> {
    let config = prepare(installer, work, tools, seconds)?;
    shared::start(&config)?;
    let results = work.join("out").join("results.json");
    let end = py::monotonic() + timeout;
    let mut found = read_results(&results);
    while py::monotonic() < end && !py::truthy_of(found.get("done")) {
        py::sleep(5.0);
        found = read_results(&results);
    }
    close_sandbox(60.0);
    if !py::truthy_of(found.get("done")) {
        found.insert(
            "error".into(),
            json!(format!("no end within {} s", py::format_g(timeout))),
        );
    }
    Ok(found)
}

/// The command line of `thoron-qa-sandbox sandbox-policy-netlog`.
pub struct Options {
    pub installer: PathBuf,
    pub work: PathBuf,
    pub seconds: f64,
    pub timeout: f64,
    pub md: Option<PathBuf>,
    pub tools: PathBuf,
}

/// What the run found: the report printed (and written to `md`), the policies the browser saw, the notes and the
/// problems; the exit status.
pub fn report_run(a: &Options, found: &Results, out: &mut dyn Write) -> Result<u8> {
    if py::truthy_of(found.get("error")) || !py::eq_of(found.get("install_exit"), &json!(0)) {
        let _ = writeln!(
            out,
            "SANDBOX POLICY CHECK: FAILED ({})",
            py::repr(&Value::Object(found.clone()))
        );
        return Ok(1);
    }
    let mut logs = Vec::new();
    for name in ["without", "with"] {
        let path = a.work.join("out").join(format!("netlog-{name}.json"));
        let text = if path.is_file() {
            files::read_text_lossy(&path)?
        } else {
            String::new()
        };
        let launched = found.get(&format!("launched_{name}")).and_then(Value::as_f64);
        logs.push(if text.is_empty() {
            Hosts::new()
        } else {
            hosts_of(&text, launched)
        });
    }
    let text = report(&logs[0], &logs[1], a.seconds);
    let _ = writeln!(out, "{text}");
    if let Some(md) = &a.md {
        fs::write(md, &text)?;
    }
    let _ = writeln!(
        out,
        "policies the browser saw set: {}",
        py::str_of(found.get("policies"))
    );
    let (problems, notes) = compare(&logs[0], &logs[1]);
    for note in &notes {
        let _ = writeln!(out, "note  {note}");
    }
    for problem in &problems {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    let verdict = if problems.is_empty() {
        "PASSED".to_string()
    } else {
        format!("FAILED ({} problem(s))", problems.len())
    };
    let _ = writeln!(out, "SANDBOX POLICY CHECK: {verdict}");
    Ok(if problems.is_empty() { 0 } else { 1 })
}

/// The command line of the check; the exit status.
pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--installer", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--seconds", Kind::Float),
        Opt::new("--timeout", Kind::Float),
        Opt::new("--md", Kind::Text),
        shared::tools_option(),
    ];
    let command = "sandbox-policy-netlog";
    let help = shared::doc(DOC, "sandbox_policy_netlog.py", command);
    let a = match shared::parse(command, &help, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = Options {
        installer: PathBuf::from(a.get("--installer").unwrap_or_default()),
        work: PathBuf::from(a.get("--work").unwrap_or_default()),
        seconds: a.float("--seconds").unwrap_or(240.0),
        timeout: a.float("--timeout").unwrap_or(1500.0),
        md: a.get("--md").map(PathBuf::from),
        tools: shared::tools_folder(&a),
    };
    if let Err(stop) = shared::check_tools(&options.tools, &PROGRAMS) {
        return stop.exit(err);
    }
    let resolve = thoron_common::paths::resolve;
    let done = run(
        &resolve(&options.installer),
        &resolve(&options.work),
        &options.tools,
        options.seconds,
        options.timeout,
    )
    .and_then(|found| report_run(&options, &found, out));
    match done {
        Ok(code) => code,
        Err(e) => {
            let _ = writeln!(err, "{}: {e}", e.kind());
            1
        }
    }
}
