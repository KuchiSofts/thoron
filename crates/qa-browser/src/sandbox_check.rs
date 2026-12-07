// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser sandbox-check`: sandbox verification for a release (ROADMAP S.5), is the sandbox of the running
//! browser really on? Three witnesses (the command lines, Windows itself, the browser's own pages) and a negative
//! control with --no-sandbox; see [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use regex::Regex;
use thoron_browser_checks::smoke::{level_name, MEDIUM_INTEGRITY};
use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::bench::{Pages, PingServer};
use thoron_qa::cdp::TEXT_JS;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::{soak, util};

/// The module's docstring: the help of `thoron-qa-browser sandbox-check`.
pub const DOC: &str = r#"Sandbox verification for a release (ROADMAP S.5): is the sandbox of the running browser really on? Windows.

The browser is started headless on a throwaway profile in --work, offline but for 127.0.0.1, with a local web
page, chrome://gpu and chrome://sandbox open. Three witnesses are then heard, and they must agree:

    switch   no process of the browser's tree carries --no-sandbox on its command line
    system   what Windows itself says about each child process, read with the Windows API and not from the
             browser: every renderer runs below Medium integrity (the build smoke test's proof,
             thoron-browser-checks smoke) on a restricted token, with fewer privileges than the browser, inside a
             job object and with win32k system calls shut off; the GPU process and every utility process that
             declares a sandbox run below Medium integrity on a restricted token (or in an AppContainer)
    pages    what the browser says: chrome://sandbox lists the renderers and the GPU process as sandboxed, the
             integrity level it shows for a process is the one Windows reports, and chrome://gpu says
             "Sandboxed: true"

A utility process that the browser starts without a sandbox on purpose (--service-sandbox-type=none, today the
network service) is not a failure; it is named in the output, so that a release sees the list.

Negative control: the same browser is then started with --no-sandbox, and each of the three witnesses must
report it: the system for every renderer, the pages for at least one. A witness that stays silent there could
not have caught a real failure, so the check fails.

The evidence file holds what chrome://sandbox showed and what Windows reported, for the release checklist.

    thoron-qa-browser sandbox-check --browser <out>\thoron.exe --work <scratch dir> [--evidence <file>]
        [--switch=--disable-gpu-sandbox]
Exit status 0 only when the sandbox is on and the negative control is caught; 2 on a system that is not
checked yet. --switch starts the checked browser with one more switch, to watch the check fail on a browser
weakened in one place.

Linux is not checked yet (there is no Linux package to check). Its half is a second entry in SYSTEMS, in this
same shape (facts from the system, the browser's pages, the negative control). It needs: from /proc/<pid>/status
of every renderer "Seccomp: 2" and "NoNewPrivs: 1"; its user, PID and network namespaces differing from the
browser's (thoron-browser-checks smoke already reads the first and the PID namespace); the AppArmor label of the
processes of the installed package (/proc/<pid>/attr/current) and the profile the package installs, because
where unprivileged user namespaces are restricted the sandbox depends on that profile or on a setuid helper; and
the status list of chrome://sandbox on Linux, which differs from the table read here.
"#;

pub const NOT_SANDBOXED: &str = "Not Sandboxed";
/// GetProcessMitigationPolicy: policy number -> (bit, what it means when set).
pub const MITIGATIONS: [(u32, &[(u32, &str)]); 8] = [
    (2, &[(0, "no dynamic code")]),
    (3, &[(0, "strict handle checks")]),
    (4, &[(0, "win32k lockdown")]),
    (6, &[(0, "no extension points")]),
    (8, &[(0, "Microsoft-signed images only")]),
    (9, &[(0, "system fonts only")]),
    (10, &[(0, "no remote images"), (1, "no low-integrity images")]),
    (13, &[(0, "no child processes")]),
];
pub const RENDERER_MUST_HAVE: [&str; 1] = ["win32k lockdown"];
pub const WITNESSES: [&str; 3] = ["switch", "system", "pages"];
pub const ROWS_JS: &str = "JSON.stringify([...document.querySelectorAll('#sandbox-status tr')].map((tr) => \
                           [...tr.cells].map((td) => (td.querySelector('.mitigations') || td).textContent.trim())))";
pub const RAW_JS: &str = "(document.getElementById('raw-info') || {textContent: ''}).textContent";

fn regex(cell: &'static std::sync::OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("the pattern is valid"))
}

/// What Windows says about one process's sandbox.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The integrity level's RID (None: not read).
    pub integrity: Option<u32>,
    pub restricted: bool,
    pub appcontainer: bool,
    pub privileges: u32,
    pub in_job: bool,
    pub mitigations: Vec<String>,
}

/// One process of the browser's tree: its number, its type, its command line, and the facts (None when its
/// token could not be read).
#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u64,
    pub kind: String,
    pub cmd: String,
    pub facts: Option<Facts>,
}

/// One row of chrome://sandbox.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub pid: u64,
    pub kind: String,
    pub name: String,
    pub sandbox: String,
    pub lockdown: String,
    pub integrity: String,
    pub rid: Option<u32>,
}

/// One observed browser: its processes, what chrome://sandbox and chrome://gpu showed, its version.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    pub procs: Vec<Proc>,
    pub rows: Vec<Row>,
    pub features: Vec<String>,
    pub gpu: Option<bool>,
    pub browser: String,
}

/// What each witness reports, in the order of [`WITNESSES`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub switch: Vec<String>,
    pub system: Vec<String>,
    pub pages: Vec<String>,
}

impl Found {
    /// The reports of one witness by its name.
    pub fn get(&self, name: &str) -> &[String] {
        match name {
            "switch" => &self.switch,
            "system" => &self.system,
            _ => &self.pages,
        }
    }

    /// The same, with one witness's reports replaced.
    pub fn with(&self, name: &str, reports: Vec<String>) -> Found {
        let mut out = self.clone();
        match name {
            "switch" => out.switch = reports,
            "system" => out.system = reports,
            _ => out.pages = reports,
        }
        out
    }
}

// --- the decision: pure functions -------------------------------------------------------------------------------

/// The name of an integrity level, "unknown" when it was not read.
pub fn level(rid: Option<u32>) -> String {
    rid.map_or_else(|| "unknown".to_string(), level_name)
}

/// The sandbox a utility process says it was started with ("" when its command line does not say).
pub fn declared(cmd: &str) -> String {
    static TYPE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    regex(&TYPE, r"--service-sandbox-type=([\w-]+)")
        .captures(cmd)
        .map(|m| m[1].to_string())
        .unwrap_or_default()
}

/// A utility process the browser starts without a sandbox on purpose.
pub fn by_design(kind: &str, cmd: &str) -> bool {
    kind == "utility" && declared(cmd).starts_with("none")
}

/// How a process is named in a report: its type and number, and the service it runs.
pub fn who(pid: u64, kind: &str, cmd: &str) -> String {
    static SERVICE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let service = regex(&SERVICE, r"--utility-sub-type=([\w.]+)").captures(cmd);
    match service {
        Some(m) => format!("{kind} {pid} ({})", &m[1]),
        None => format!("{kind} {pid}"),
    }
}

fn who_p(p: &Proc) -> String {
    who(p.pid, &p.kind, &p.cmd)
}

fn by_design_p(p: &Proc) -> bool {
    by_design(&p.kind, &p.cmd)
}

pub fn privileges(count: u32) -> String {
    format!("{count} privilege{}", if count == 1 { "" } else { "s" })
}

/// The mitigations that are on, from the flag words Windows returned for each policy.
pub fn mitigation_names(flags: &[(u32, u32)]) -> Vec<String> {
    let mut out = Vec::new();
    for (policy, bits) in MITIGATIONS {
        let word = flags.iter().find(|(p, _)| *p == policy).map_or(0, |(_, w)| *w);
        for (bit, name) in bits {
            if word >> bit & 1 == 1 {
                out.push(name.to_string());
            }
        }
    }
    out
}

pub fn switch_problems(procs: &[Proc]) -> Vec<String> {
    procs
        .iter()
        .filter(|p| no_sandbox(&p.cmd))
        .map(|p| format!("{} runs with --no-sandbox", who_p(p)))
        .collect()
}

/// `re.search(r"--no-sandbox(?![\w-])", cmd)`: the switch, not followed by a word character or a dash.
fn no_sandbox(cmd: &str) -> bool {
    const SWITCH: &str = "--no-sandbox";
    cmd.match_indices(SWITCH).any(|(i, _)| {
        cmd[i + SWITCH.len()..]
            .chars()
            .next()
            .is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '-'))
    })
}

fn browser_facts(procs: &[Proc]) -> Option<&Facts> {
    procs
        .iter()
        .filter(|p| p.kind == "browser")
        .find_map(|p| p.facts.as_ref())
}

/// What Windows reports against the sandbox.
pub fn windows_problems(procs: &[Proc]) -> Vec<String> {
    let mut out = Vec::new();
    if !procs.iter().any(|p| p.kind == "renderer") {
        out.push("no renderer process found, so the sandbox could not be checked".to_string());
    }
    let browser = browser_facts(procs);
    for p in procs {
        if !matches!(p.kind.as_str(), "renderer" | "gpu" | "utility") || by_design_p(p) {
            continue;
        }
        let Some(facts) = &p.facts else {
            out.push(format!("{}: its security token could not be read", who_p(p)));
            continue;
        };
        if facts.integrity.is_none_or(|i| i >= MEDIUM_INTEGRITY) {
            out.push(format!(
                "{} runs at {} integrity (not sandboxed)",
                who_p(p),
                level(facts.integrity)
            ));
        }
        if !(facts.restricted || facts.appcontainer) {
            out.push(format!("{}: its token is not restricted", who_p(p)));
        }
        if p.kind != "renderer" {
            continue;
        }
        if let Some(browser) = browser {
            if facts.privileges >= browser.privileges {
                out.push(format!(
                    "{} holds {}, no fewer than the browser itself",
                    who_p(p),
                    privileges(facts.privileges)
                ));
            }
        }
        if !facts.in_job {
            out.push(format!("{} is in no job object", who_p(p)));
        }
        for must in RENDERER_MUST_HAVE {
            if !facts.mitigations.iter().any(|m| m == must) {
                out.push(format!("{}: {must} is off", who_p(p)));
            }
        }
    }
    out
}

/// The table of chrome://sandbox (first row: the column names) as pid, type, sandbox, integrity and rid.
pub fn parse_rows(table: &[Vec<String>]) -> Vec<Row> {
    static RID: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let Some(head) = table.first() else {
        return Vec::new();
    };
    let names = |name: &str| head.iter().rposition(|n| n == name);
    let mut out = Vec::new();
    for cells in &table[1..] {
        let cell = |name: &str| -> String { names(name).and_then(|i| cells.get(i)).cloned().unwrap_or_default() };
        let process = cell("Process");
        if process.is_empty() || !process.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(pid) = process.parse::<u64>() else {
            continue;
        };
        let integrity = cell("Integrity");
        let rid = regex(&RID, r"S-1-16-(\d+)")
            .captures(&integrity)
            .and_then(|m| m[1].parse().ok());
        out.push(Row {
            pid,
            kind: cell("Type"),
            name: cell("Name"),
            sandbox: cell("Sandbox"),
            lockdown: cell("Lockdown"),
            integrity,
            rid,
        });
    }
    out
}

/// `parse_rows(table)` of what chrome://sandbox's script gave, as Python ran it on it: the column names are the
/// first row's items (the last of a name counts), each later row is read through `cell(name)` (`cells[i]` when
/// `i < len(cells)`), a Process cell `isdigit()` (any Unicode digit) gives its pid, and the Integrity cell is
/// searched for its RID. What a real page never gives ends as Python ended (TypeError, AttributeError, KeyError).
pub fn parse_table(table: &Value) -> Result<Vec<Row>> {
    if !py::truthy(table) {
        return Ok(Vec::new());
    }
    let head = py::iter_of(&item_at(table, 0)?)?;
    let mut names: Vec<(Value, usize)> = Vec::new();
    for (i, name) in head.into_iter().enumerate() {
        if matches!(name, Value::List(_) | Value::Map(_)) {
            return Err(Error::Type(format!("unhashable type: '{}'", name.type_name())));
        }
        match names.iter_mut().find(|(n, _)| py::eq(n, &name)) {
            Some(entry) => entry.1 = i,
            None => names.push((name, i)),
        }
    }
    let rows = match table {
        Value::List(items) => items[1..].to_vec(),
        Value::Str(_) => py::iter_of(table)?.into_iter().skip(1).collect(),
        other => {
            return Err(Error::Type(format!(
                "'{}' object is not subscriptable",
                other.type_name()
            )))
        }
    };
    let mut out = Vec::new();
    for cells in rows {
        let cell = |name: &str| -> Result<Value> {
            let Some((_, i)) = names.iter().find(|(n, _)| py::eq(n, &json!(name))) else {
                return Ok(json!(""));
            };
            if *i < len_of(&cells)? {
                item_at(&cells, *i)
            } else {
                Ok(json!(""))
            }
        };
        let process = py::text_for(&cell("Process")?, "isdigit")?;
        if process.is_empty() || !process.chars().all(is_decimal) {
            continue;
        }
        let integrity = cell("Integrity")?;
        let text = py::text_for_re(&integrity)?;
        static RID: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
        let rid = regex(&RID, r"S-1-16-(\d+)")
            .captures(&text)
            .and_then(|m| decimal(&m[1]));
        out.push(Row {
            pid: decimal(&process).unwrap_or_default(),
            kind: py::str(&cell("Type")?),
            name: py::str(&cell("Name")?),
            sandbox: py::str(&cell("Sandbox")?),
            lockdown: py::str(&cell("Lockdown")?),
            integrity: text,
            rid: rid.map(|r| r as u32),
        });
    }
    Ok(out)
}

/// Whether a character is a decimal digit as Python's `str.isdigit` and `int()` take it (ASCII and the other
/// scripts' digits, Unicode category Nd).
fn is_decimal(c: char) -> bool {
    unicode_digit(c).is_some()
}

/// The value of a Unicode decimal digit (Nd): its offset from the zero of its block of ten.
fn unicode_digit(c: char) -> Option<u32> {
    // the zeros of every block of ten decimal digits Unicode 15 has in the BMP
    const ZEROS: &[u32] = &[
        0x30, 0x660, 0x6F0, 0x7C0, 0x966, 0x9E6, 0xA66, 0xAE6, 0xB66, 0xBE6, 0xC66, 0xCE6, 0xD66, 0xDE6, 0xE50, 0xED0,
        0xF20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620,
        0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    ];
    let v = u32::from(c);
    ZEROS.iter().find(|z| (**z..*z + 10).contains(&v)).map(|z| v - z)
}

/// `int(text)` of a text of decimal digits.
fn decimal(text: &str) -> Option<u64> {
    let mut n: u64 = 0;
    for c in text.chars() {
        n = n.checked_mul(10)?.checked_add(u64::from(unicode_digit(c)?))?;
    }
    Some(n)
}

/// `len(value)`, with Python's TypeError for what has no length.
fn len_of(value: &Value) -> Result<usize> {
    match value {
        Value::List(items) => Ok(items.len()),
        Value::Map(map) => Ok(map.len()),
        Value::Str(text) => Ok(text.code_points().count()),
        other => Err(Error::Type(format!(
            "object of type '{}' has no len()",
            other.type_name()
        ))),
    }
}

/// `value[i]` with an int index: a list's or a text's item, a dict's key `i` (KeyError), else not subscriptable.
fn item_at(value: &Value, i: usize) -> Result<Value> {
    match value {
        Value::List(items) => items
            .get(i)
            .cloned()
            .ok_or_else(|| Error::Index("list index out of range".into())),
        Value::Str(_) => py::iter_of(value)?
            .into_iter()
            .nth(i)
            .ok_or_else(|| Error::Index("string index out of range".into())),
        Value::Map(_) => Err(Error::Key(i.to_string())),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// The sandbox features of chrome://sandbox's raw information, as "name: on" or "name: off".
pub fn parse_features(raw: &str) -> Vec<String> {
    static FEATURES: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    let Some(m) = regex(&FEATURES, r"(?s)features:\s*(\[.*?\])\s*(?:policies:|$)").captures(raw) else {
        return Vec::new();
    };
    let Some(items) = py::loads(&m[1]).ok().and_then(Value::into_list) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for f in &items {
        let (Some(name), Some(enabled)) = (f.get("name"), f.get("enabled")) else {
            return Vec::new();
        };
        out.push(format!(
            "{}: {}",
            py::str(name),
            if py::truthy(enabled) { "on" } else { "off" }
        ));
    }
    out
}

/// What chrome://gpu says of the GPU process's sandbox (None: it does not say).
pub fn gpu_sandboxed(text: &str) -> Option<bool> {
    static SAID: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    regex(&SAID, r"\bSandboxed\s*:?\s*(true|false)\b")
        .captures(text)
        .map(|m| &m[1] == "true")
}

/// What the browser's own pages report against the sandbox, and where they differ from Windows.
pub fn page_problems(procs: &[Proc], rows: &[Row], gpu: Option<bool>) -> Vec<String> {
    let mut out = Vec::new();
    // {pid: row}: a later row of the same process counts
    let listed = |pid: u64| rows.iter().rev().find(|r| r.pid == pid);
    if rows.is_empty() {
        out.push("chrome://sandbox lists no process".to_string());
    }
    let mut renderers = 0;
    for p in procs {
        let Some(row) = listed(p.pid) else {
            continue;
        };
        if !matches!(p.kind.as_str(), "renderer" | "gpu" | "utility") {
            continue;
        }
        renderers += usize::from(p.kind == "renderer");
        if row.sandbox == NOT_SANDBOXED {
            if !by_design_p(p) {
                out.push(format!("chrome://sandbox: {} is not sandboxed", who_p(p)));
            }
            continue;
        }
        let seen = p.facts.as_ref().and_then(|f| f.integrity);
        if let (Some(rid), Some(seen)) = (row.rid, seen) {
            if rid != seen {
                out.push(format!(
                    "{}: chrome://sandbox says {}, Windows says {} integrity",
                    who_p(p),
                    row.integrity,
                    level(Some(seen))
                ));
            }
        }
    }
    if !rows.is_empty() && renderers == 0 {
        out.push("no renderer is both in chrome://sandbox and in the process tree: nothing was compared".into());
    }
    if gpu != Some(true) {
        out.push(match gpu {
            Some(false) => "chrome://gpu says the GPU process is not sandboxed".to_string(),
            _ => "chrome://gpu does not say whether the GPU process is sandboxed".to_string(),
        });
    }
    out
}

/// The rules of the system the facts come from.
pub type Rules = fn(&[Proc]) -> Vec<String>;

/// The problems each witness reports for one observed browser (all empty: the sandbox is on).
pub fn judge(seen: &Seen, system_problems: Rules) -> Found {
    Found {
        switch: switch_problems(&seen.procs),
        system: system_problems(&seen.procs),
        pages: page_problems(&seen.procs, &seen.rows, seen.gpu),
    }
}

/// The negative control: every witness must have reported the browser started with --no-sandbox, and for the
/// right reason: the system must name every renderer it saw, and the pages at least one of them (a renderer may
/// have started after chrome://sandbox was read). Any other report, such as a browser that did not start, is not
/// the control being caught.
pub fn control_problems(seen: &Seen, found: &Found) -> Vec<String> {
    let renderers: Vec<String> = seen.procs.iter().filter(|p| p.kind == "renderer").map(who_p).collect();
    let named = |reports: &[String]| -> Vec<String> {
        renderers
            .iter()
            .filter(|r| {
                let pattern = Regex::new(&format!(r"\b{}\b", regex::escape(r))).expect("an escaped name is valid");
                reports.iter().any(|report| pattern.is_match(report))
            })
            .cloned()
            .collect()
    };
    let noticed = [
        ("switch", !found.switch.is_empty()),
        ("system", !renderers.is_empty() && named(&found.system) == renderers),
        ("pages", !named(&found.pages).is_empty()),
    ];
    noticed
        .iter()
        .filter(|(_, yes)| !yes)
        .map(|(name, _)| {
            format!("negative control: the {name} witness did not notice a browser started with --no-sandbox")
        })
        .collect()
}

pub fn notes(seen: &Seen) -> Vec<String> {
    let mut out: Vec<String> = seen
        .procs
        .iter()
        .filter(|p| by_design_p(p))
        .map(|p| {
            format!(
                "{} is not sandboxed by design (--service-sandbox-type={})",
                who_p(p),
                declared(&p.cmd)
            )
        })
        .collect();
    if let Some(browser) = browser_facts(&seen.procs) {
        if browser.integrity.is_some_and(|i| i > MEDIUM_INTEGRITY) {
            out.push(format!(
                "the browser itself runs at {} integrity: it was started from an elevated shell",
                level(browser.integrity)
            ));
        }
    }
    out
}

/// One observed browser as text: what Windows reported for each process and what the pages showed.
pub fn describe(title: &str, seen: &Seen) -> String {
    let version = if seen.browser.is_empty() {
        "version unknown"
    } else {
        &seen.browser
    };
    let mut lines = vec![format!("{title} ({version})"), "  Windows reports:".to_string()];
    for p in &seen.procs {
        let said = match &p.facts {
            None => "token could not be read".to_string(),
            Some(f) => {
                let mitigations = if f.mitigations.is_empty() {
                    "none".to_string()
                } else {
                    f.mitigations.join(", ")
                };
                format!(
                    "{} integrity, token {}{}, {}, {}; sandbox mitigations: {mitigations}",
                    level(f.integrity),
                    if f.restricted { "restricted" } else { "not restricted" },
                    if f.appcontainer { ", AppContainer" } else { "" },
                    privileges(f.privileges),
                    if f.in_job { "in a job" } else { "in no job" }
                )
            }
        };
        lines.push(format!("    {}: {said}", who_p(p)));
    }
    lines.push("  chrome://sandbox shows:".into());
    if seen.rows.is_empty() {
        lines.push("    nothing".into());
    }
    for r in &seen.rows {
        let pid = r.pid.to_string();
        let parts: Vec<&str> = [pid.as_str(), r.kind.as_str(), r.name.as_str()]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect();
        let mut line = format!("    {}: {}", parts.join(" "), r.sandbox);
        if r.sandbox != NOT_SANDBOXED {
            line.push_str(&format!(", {}, {}", r.lockdown, r.integrity));
        }
        lines.push(line);
    }
    if !seen.features.is_empty() {
        lines.push(format!("    features: {}", seen.features.join(", ")));
    }
    lines.push(format!(
        "  chrome://gpu shows: Sandboxed: {}",
        match seen.gpu {
            None => "not said",
            Some(true) => "true",
            Some(false) => "false",
        }
    ));
    lines.extend(notes(seen).into_iter().map(|n| format!("  note: {n}")));
    lines.join("\n")
}

// --- what Windows says about one process -------------------------------------------------------------------------

/// Integrity level, token restrictions, job and mitigation policies of a process, or None.
#[cfg(windows)]
pub fn windows_facts(pid: u64) -> Option<Facts> {
    use std::ffi::c_void;
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
        fn CloseHandle(handle: Handle) -> i32;
        fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
        fn GetProcessMitigationPolicy(process: Handle, policy: i32, buffer: *mut c_void, length: usize) -> i32;
    }
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: u32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
        fn IsTokenRestricted(token: Handle) -> i32;
    }
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_PRIVILEGES: u32 = 3;
    const TOKEN_IS_APP_CONTAINER: u32 = 29;

    let pid32 = u32::try_from(pid).ok()?;
    // SAFETY: plain numbers in; a null handle is checked before use.
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid32) };
    if process.is_null() {
        return None;
    }
    let read = || -> Option<Facts> {
        let mut token: Handle = std::ptr::null_mut();
        // SAFETY: `process` is open; `token` lives through the call.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let from_token = || -> Option<(bool, u32, bool)> {
            let (mut word, mut size) = (0u32, 0u32);
            // SAFETY: `word` holds the 4 bytes asked for; both live through the call.
            let read = unsafe {
                GetTokenInformation(
                    token,
                    TOKEN_IS_APP_CONTAINER,
                    (&mut word as *mut u32).cast(),
                    4,
                    &mut size,
                )
            };
            if read == 0 {
                return None;
            }
            let appcontainer = word != 0;
            // SAFETY: with no buffer and a length of 0 the call only writes the size it needs into `size`.
            unsafe { GetTokenInformation(token, TOKEN_PRIVILEGES, std::ptr::null_mut(), 0, &mut size) };
            let mut room = vec![0u64; (size.max(4) as usize).div_ceil(8)];
            // SAFETY: `room` holds at least `size` bytes and lives through the call.
            if unsafe { GetTokenInformation(token, TOKEN_PRIVILEGES, room.as_mut_ptr().cast(), size, &mut size) } == 0 {
                return None;
            }
            // TOKEN_PRIVILEGES starts with the count of privileges
            let held = (room[0] & 0xFFFF_FFFF) as u32;
            // SAFETY: `token` is open.
            let restricted = unsafe { IsTokenRestricted(token) } != 0;
            Some((appcontainer, held, restricted))
        };
        let found = from_token();
        // SAFETY: the token opened above, closed once.
        unsafe { CloseHandle(token) };
        let (appcontainer, held, restricted) = found?;
        let mut in_job = 0i32;
        // SAFETY: `process` is open; a null job asks about any job; `in_job` lives through the call.
        if unsafe { IsProcessInJob(process, std::ptr::null_mut(), &mut in_job) } == 0 {
            return None;
        }
        let mut flags = Vec::new();
        for (policy, _) in MITIGATIONS {
            let mut word = 0u32;
            // SAFETY: `word` holds the 4 bytes asked for and lives through the call.
            let got = unsafe { GetProcessMitigationPolicy(process, policy as i32, (&mut word as *mut u32).cast(), 4) };
            if got != 0 {
                flags.push((policy, word));
            }
        }
        Some(Facts {
            integrity: None,
            restricted,
            appcontainer,
            privileges: held,
            in_job: in_job != 0,
            mitigations: mitigation_names(&flags),
        })
    };
    let found = read();
    // SAFETY: the process opened above, closed once.
    unsafe { CloseHandle(process) };
    found.map(|facts| Facts {
        integrity: thoron_browser_checks::smoke::integrity_rid(pid as i64),
        ..facts
    })
}

/// How the facts of one process are read, and the rules they must meet.
#[derive(Clone, Copy)]
pub struct System {
    pub facts: fn(u64) -> Option<Facts>,
    pub rules: Rules,
}

/// The system this program checks: Windows only, so far.
pub fn system() -> Option<System> {
    #[cfg(windows)]
    {
        Some(System {
            facts: windows_facts,
            rules: windows_problems,
        })
    }
    #[cfg(not(windows))]
    {
        None
    }
}

// --- one observed browser ----------------------------------------------------------------------------------------

/// Open a page in a new tab and return what `expression` gives once `ready` accepts it.
/// The page's value goes to `ready` (and the caller) as it came: what is not a text fails in the regular
/// expression that reads it (Python's TypeError).
fn read_page(port: u16, url: &str, expression: &str, ready: impl Fn(&str) -> bool, wait: f64) -> Result<String> {
    let mut ws = util::open_tab(port, url)?;
    let read = (|| -> Result<String> {
        let deadline = py::monotonic() + wait;
        loop {
            py::sleep(1.0);
            let reply = util::evaluate(&mut ws, expression)?;
            let value = py::text_for_re(&util::value_or_empty(&reply)?)?;
            if ready(&value) || py::monotonic() > deadline {
                return Ok(value);
            }
        }
    })();
    ws.close();
    read
}

/// Start the browser, open a local page and the two pages, and collect what the system and the pages say.
pub fn observe(browser: &Path, work: &Path, facts: fn(u64) -> Option<Facts>, extra: &[String]) -> Result<Seen> {
    let profile = files::mkdtemp("sandbox-", work)?;
    let mut server = PingServer::new()?;
    let mut proc = soak::launch(browser, &profile, extra)?;
    let mut port = None;
    let seen = (|| -> Result<Seen> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        open(found, &server.url("page"))?;
        if !server.wait(60.0) {
            return Err(Error::Runtime("the local test page did not load".into()));
        }
        let gpu = gpu_sandboxed(&read_page(
            found,
            "chrome://gpu",
            TEXT_JS,
            |text| gpu_sandboxed(text).is_some(),
            30.0,
        )?);
        let mut ws = util::open_tab(found, "chrome://sandbox")?;
        // `while len(table) < 2 ...: table = json.loads(...["result"].get("value") or "[]")`, then the raw text
        let read = (|| -> Result<(Value, Value)> {
            let deadline = py::monotonic() + 30.0;
            let mut table = json!([]);
            while len_of(&table)? < 2 && py::monotonic() < deadline {
                py::sleep(1.0);
                let reply = util::evaluate(&mut ws, ROWS_JS)?;
                let result = py::index_of(&reply, "result")?;
                table = util::loads_or(py::get_of(result, "value")?.unwrap_or(&Value::Null), "[]")?;
            }
            let reply = util::evaluate(&mut ws, RAW_JS)?;
            Ok((table, util::value_or_empty(&reply)?))
        })();
        ws.close();
        let (table, raw) = read?;
        let root = u64::from(proc.pid());
        let procs = soak::process_tree(root)?
            .into_iter()
            .map(|p| Proc {
                pid: p.pid,
                facts: facts(p.pid),
                kind: if p.pid == root {
                    "browser".to_string()
                } else {
                    soak::process_type(&p.cmd).to_string()
                },
                cmd: p.cmd,
            })
            .collect();
        let version = soak::get(found, "version")?;
        Ok(Seen {
            procs,
            rows: parse_table(&table)?,
            features: parse_features(&py::text_for_re(&raw)?),
            gpu,
            browser: version.get("Browser").map(py::str).unwrap_or_default(),
        })
    })();
    soak::stop(&mut proc, port, &profile, &soak::HOOKS)?;
    server.shutdown();
    seen
}

/// The check: the browser as it starts (plus `switches`, to try the check on a weakened browser), then the
/// negative control. `observe` starts a browser with the extra switches it is given. Returns (problems, evidence
/// text).
pub fn run(
    observe: &mut dyn FnMut(&[String]) -> Result<Seen>,
    rules: Rules,
    switches: &[String],
    say: &mut dyn FnMut(&str),
) -> Result<(Vec<String>, String)> {
    let seen = observe(switches)?;
    let found = judge(&seen, rules);
    let mut problems: Vec<String> = WITNESSES.iter().flat_map(|name| found.get(name).to_vec()).collect();
    let title = if switches.is_empty() {
        "Sandbox on".to_string()
    } else {
        format!("Started with {}", switches.join(" "))
    };
    let mut text = vec![describe(&title, &seen)];
    say(&text[0]);
    say(&format!(
        "{}  the browser's sandbox: {}",
        if problems.is_empty() { "PASS" } else { "FAIL" },
        if problems.is_empty() {
            "no witness reports a problem".to_string()
        } else {
            format!("{} problem(s)", problems.len())
        }
    ));
    let control = observe(&["--no-sandbox".to_string()])?;
    let caught = judge(&control, rules);
    let missed = control_problems(&control, &caught);
    text.push(describe("Negative control, started with --no-sandbox", &control));
    say(&text[1]);
    let counts: Vec<String> = WITNESSES
        .iter()
        .map(|name| format!("{name} {} report(s)", caught.get(name).len()))
        .collect();
    say(&format!(
        "{}  negative control: {}",
        if missed.is_empty() { "PASS" } else { "FAIL" },
        counts.join(", ")
    ));
    problems.extend(missed);
    text.push(if problems.is_empty() {
        "No witness reports a problem with the sandbox on, and every witness reported the browser started with \
         --no-sandbox."
            .to_string()
    } else {
        problems.join("\n")
    });
    Ok((problems, text.join("\n\n")))
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub evidence: Option<PathBuf>,
    pub switches: Vec<String>,
}

/// `main()` once the command line is read, on `system` (None: a system that is not checked yet); the exit code.
pub fn main(system: Option<System>, a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let Some(system) = system else {
        let _ = writeln!(
            out,
            "SANDBOX CHECK: NOT RUN (only Windows is checked so far; see the top of this file for Linux)"
        );
        return 2;
    };
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return util::complain(err, &e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut say = |line: &str| {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    };
    let mut look = |extra: &[String]| observe(&browser, &a.work, system.facts, extra);
    let (problems, text) = match run(&mut look, system.rules, &a.switches, &mut say) {
        Ok(found) => found,
        Err(e) if util::caught(&e) || matches!(e, Error::Index(_)) => {
            (vec![format!("the run failed: {e}")], String::new())
        }
        Err(e) => return util::complain(err, &e),
    };
    let verdict = if problems.is_empty() {
        "SANDBOX CHECK: PASSED".to_string()
    } else {
        format!("SANDBOX CHECK: FAILED ({} problem(s))", problems.len())
    };
    let path = a.evidence.clone().unwrap_or_else(|| a.work.join("sandbox.txt"));
    if let Err(e) = files::write_text_newline(&path, &format!("{text}\n\n{verdict}\n"), "\n") {
        return util::complain(err, &e.into());
    }
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{verdict}");
    let _ = out.flush();
    if problems.is_empty() {
        0
    } else {
        1
    }
}
