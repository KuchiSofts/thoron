// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/sandbox_policy_netlog.py: what Thoron's policies switch off, measured in Windows Sandbox (ROADMAP
//! S.10). Its whole description is [`DOC`], the help of `thoron-qa-sandbox sandbox-policy-netlog`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::error::Result;
use thoron_qa::files;
use thoron_qa::netlog_hosts as nh;
use thoron_qa::py;
use thoron_qa::sandbox_install_check::{close_sandbox, escape, read_results, Results};

use crate::shared;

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
        [--seconds 240] [--md <report.md>]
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

/// The script that runs in the Sandbox at logon.
pub const RUN: &str = r#"$ErrorActionPreference = 'Continue'
$out = 'C:\ThoronTest\out'
$seconds = [int](Get-Content 'C:\ThoronTest\in\seconds.txt' -Raw)
function Trace($text) { Add-Content -Encoding utf8 -Path (Join-Path $out 'trace.txt') -Value "$(Get-Date -Format HH:mm:ss) $text" }
$r = [ordered]@{}
try {
  $shared = Get-ChildItem 'C:\ThoronTest\in' -Filter '*.exe' | Select-Object -First 1
  $installer = Join-Path $env:TEMP $shared.Name
  Copy-Item $shared.FullName $installer
  Trace 'install'
  $p = Start-Process $installer -ArgumentList '--silent', '--do-not-launch-chrome' -PassThru
  if (-not $p.WaitForExit(300000)) { Stop-Process -Id $p.Id -Force }
  $r.install_exit = $p.ExitCode
  $exe = Join-Path $env:LOCALAPPDATA 'Thoron\Application\thoron.exe'
  foreach ($run in @('without', 'with')) {
    if ($run -eq 'with') {
      New-Item -Path 'HKLM:\SOFTWARE\Policies\Chromium' -Force | Out-Null
      foreach ($line in Get-Content 'C:\ThoronTest\in\policies.txt') {
        $name, $value = $line.Split('=')
        New-ItemProperty -Path 'HKLM:\SOFTWARE\Policies\Chromium' -Name $name -Value ([int]$value) -PropertyType DWord -Force | Out-Null
      }
      $r.policies = @(Get-ItemProperty 'HKLM:\SOFTWARE\Policies\Chromium' | Get-Member -MemberType NoteProperty |
                      Where-Object { $_.Name -notmatch '^PS' } | ForEach-Object { $_.Name })
    }
    $profile = Join-Path $env:TEMP "profile-$run"
    $log = Join-Path $out "netlog-$run.json"
    Trace "run $run"
    $r["launched_$run"] = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() / 1000
    $b = Start-Process $exe -ArgumentList '--headless=new', "--user-data-dir=$profile", '--no-first-run',
      '--no-default-browser-check', "--log-net-log=$log", '--net-log-capture-mode=Default', 'about:blank' -PassThru
    Start-Sleep -Seconds $seconds
    Get-Process thoron -ErrorAction SilentlyContinue | Stop-Process -Force
    Start-Sleep -Seconds 5
  }
} catch {
  $r.error = "$_"
}
$r.done = $true
$r | ConvertTo-Json -Depth 4 | Set-Content -Encoding utf8 (Join-Path $out 'results.json')
Trace 'done'
Stop-Computer -Force
"#;

/// The hosts a run asked, each with how many requests.
pub type Hosts = BTreeMap<String, i64>;

/// The Sandbox: networking on (an online measurement), no GPU, the two shared folders, the script at logon.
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
         <MappedFolders>{folders}</MappedFolders><LogonCommand><Command>powershell.exe -NoProfile \
         -ExecutionPolicy Bypass -File {INSIDE}\\in\\run.ps1</Command></LogonCommand></Configuration>"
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

/// The Sandbox run: the installer, the run's length and the policies put in, the Sandbox started, its findings
/// read until it is done or `timeout` seconds have passed, then the Sandbox closed.
pub fn run(installer: &Path, work: &Path, seconds: f64, timeout: f64) -> Result<Results> {
    if work.exists() {
        fs::remove_dir_all(work)?;
    }
    fs::create_dir_all(work.join("in"))?;
    fs::create_dir(work.join("out"))?;
    files::copy2(
        installer,
        &work.join("in").join(installer.file_name().unwrap_or_default()),
    )?;
    fs::write(
        work.join("in").join("seconds.txt"),
        (seconds.trunc() as i64).to_string(),
    )?;
    let policies: Vec<String> = POLICIES.iter().map(|(n, v, _, _)| format!("{n}={v}")).collect();
    files::write_text(&work.join("in").join("policies.txt"), &policies.join("\n"))?;
    shared::write_script(&work.join("in").join("run.ps1"), RUN)?;
    let config = work.join("thoron-policies.wsb");
    fs::write(&config, wsb(work))?;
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
    };
    let resolve = thoron_common::paths::resolve;
    let done = run(
        &resolve(&options.installer),
        &resolve(&options.work),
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
