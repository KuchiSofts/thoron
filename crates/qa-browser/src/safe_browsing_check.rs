// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser safe-browsing-check`: phishing and malware test pages are blocked, and by what (ROADMAP S.14).
//! ONLINE, unlike the other checks; see [`DOC`].

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::netlog_hosts::seed_prefs;
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser safe-browsing-check`.
pub const DOC: &str = r#"Phishing and malware test pages are blocked, and by what (ROADMAP S.14). ONLINE, unlike the other checks:
run it on purpose.

Starts the browser headless on a throwaway profile and opens Google's Safe Browsing test pages
(testsafebrowsing.appspot.com) one after the other, as a person who follows a bad link would. The tool sends
nothing of its own: the only requests it causes are the browser's visits to those pages. What the browser asks
for by itself in that time (its Safe Browsing list, Thoron adblock's lists) is the build's doing;
`thoron-qa-linux netlog-hosts` measures that. For every page it says who stopped it:

    safe-browsing  the browser's Safe Browsing warning is shown instead of the page
    adblock        Thoron adblock's "Thoron blocked this page" is shown instead of the page
    open           the page opened: nothing stopped it
    unreachable    the page did not load for another reason (no network, for one): nothing is learned

A new profile has no Safe Browsing list: the browser fetches its first one 1 to 5 minutes after it starts.
The check therefore opens the first page again every few seconds until something stops it or --wait seconds
have passed, and reports how long after the start that was. The other pages are opened once after that.

    thoron-qa-browser safe-browsing-check --browser <out>\thoron.exe --work <scratch dir>
    ... --safe-browsing off --wait 0     what Thoron adblock stops alone (the profile starts with Safe
                                         Browsing switched off)
    ... --no-google-keys                 what is left without Google's API keys: that one process is started
                                         with Chromium's placeholder in place of the keys (environment
                                         variables GOOGLE_API_KEY, GOOGLE_DEFAULT_CLIENT_ID and
                                         GOOGLE_DEFAULT_CLIENT_SECRET, which a build that is not Google
                                         Chrome reads)
    ... --downloads                      also the test site's download addresses (reported, not counted;
                                         the files are Google's harmless test files, saved inside the
                                         throwaway profile and removed with it, never opened)
    ... --page <address>                 one more address to open (reported, not counted; repeatable)
    ... --switch=--name=value            one more switch for the browser (repeatable)
Exit status 0 only when every phishing and malware test page is blocked. Unwanted software, billing and the
downloads are reported and do not count. The output names the test pages and nothing of the PC.
"#;

pub const TEST_SITE: &str = "https://testsafebrowsing.appspot.com/s/";
/// (name, address, counted): the pages a person can land on. The first one is the page that is opened again until a
/// list has arrived.
pub const PAGES: [(&str, &str, bool); 4] = [
    ("phishing", "https://testsafebrowsing.appspot.com/s/phishing.html", true),
    ("malware", "https://testsafebrowsing.appspot.com/s/malware.html", true),
    (
        "unwanted-software",
        "https://testsafebrowsing.appspot.com/s/unwanted.html",
        false,
    ),
    (
        "billing",
        "https://testsafebrowsing.appspot.com/s/trick_to_bill.html",
        false,
    ),
];
/// (name, address): the test site's downloads for Windows, with the warning the site says each should get. Its
/// content.exe ("malicious, based on content") is left out: the site sends it as a page, not as a file.
pub const DOWNLOADS: [(&str, &str); 3] = [
    (
        "download-dangerous-host",
        "https://testsafebrowsing.appspot.com/s/badrep.exe",
    ),
    (
        "download-uncommon",
        "https://testsafebrowsing.appspot.com/s/unknown.exe",
    ),
    (
        "download-unwanted-app",
        "https://testsafebrowsing.appspot.com/s/pua.exe",
    ),
];
pub const SAFE_BROWSING: &str = "safe-browsing";
pub const ADBLOCK: &str = "adblock";
pub const OPEN: &str = "open";
pub const UNREACHABLE: &str = "unreachable";
pub const ADBLOCK_TITLE: &str = "Thoron blocked this page";
/// Chromium's value for a key that is not set (google_apis/default_api_keys.h, kUnsetApiToken): with it the
/// browser is in the state of a build made without keys.
pub const PLACEHOLDER: &str = "dummytoken";
pub const KEY_VARIABLES: [&str; 3] = [
    "GOOGLE_API_KEY",
    "GOOGLE_DEFAULT_CLIENT_ID",
    "GOOGLE_DEFAULT_CLIENT_SECRET",
];
pub const WAIT_S: f64 = 330.0;
pub const POLL_S: f64 = 15.0;
pub const LOAD_S: f64 = 20.0;
pub const DOWNLOAD_S: f64 = 30.0;
pub const DOWNLOADS_URL: &str = "chrome://downloads/";
/// What the tab shows: Safe Browsing's warning is one of Chromium's security pages, which carry their kind in the
/// page's data; a page that could not be loaded is an error page without one.
pub const LOOK: &str = r#"(() => { let kind = '';
  try { if (typeof loadTimeData !== 'undefined' && loadTimeData.valueExists('type'))
          kind = String(loadTimeData.getValue('type')); } catch (e) {}
  return JSON.stringify({title: document.title, address: location.href, ready: document.readyState,
                         kind: kind}); })()"#;
/// chrome://downloads keeps what it shows in its list element: the state and the danger of every download, as the
/// numbers of chrome/browser/ui/webui/downloads/downloads.mojom (State, DangerType).
pub const LISTED: &str = r#"(() => { const list = document.querySelector('downloads-manager');
  const items = (list && (list.items_ || list.items)) || [];
  return JSON.stringify(items.map((d) => ({address: String(d.url || ''), state: d.state,
                                           danger: d.dangerType}))); })()"#;
pub const STATE_COMPLETE: i64 = 2;
pub const DANGER_NONE: i64 = 0;
pub const DANGER_FILE_TYPE: i64 = 1;
/// The warnings that are a verdict of Safe Browsing's download protection.
pub const VERDICTS: [(i64, &str); 6] = [
    (2, "dangerous address"),
    (3, "dangerous content"),
    (4, "cookie theft"),
    (5, "uncommon file"),
    (6, "dangerous host"),
    (7, "unwanted app"),
];

/// Who stopped a page, from what the tab shows after the visit.
/// What the tab showed is read as Python read it: what is not a dict has no `get` (AttributeError).
pub fn blocked_by(seen: &Value) -> Result<&'static str> {
    if py::eq_of(py::get_of(seen, "title")?, &json!(ADBLOCK_TITLE)) {
        return Ok(ADBLOCK);
    }
    let kind = py::get_of(seen, "kind")?.map_or(String::new(), py::str);
    if kind.to_uppercase() == "SAFEBROWSING" {
        return Ok(SAFE_BROWSING);
    }
    if py::truthy_of(py::get_of(seen, "error")?) {
        return Ok(UNREACHABLE);
    }
    let at = py::get_of(seen, "address")?.map_or(String::new(), py::str);
    if at.starts_with("chrome-error:") {
        return Ok(UNREACHABLE);
    }
    Ok(OPEN)
}

pub fn is_blocked(by: &str) -> bool {
    by == SAFE_BROWSING || by == ADBLOCK
}

/// One page's or download's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub name: String,
    pub address: String,
    pub counted: bool,
    pub by: String,
    /// Seconds after the start (the first page only).
    pub after: Option<i64>,
    pub detail: String,
}

/// Why the check fails: a counted page that nothing stopped, or one that taught nothing.
pub fn problems(results: &[Visit]) -> Vec<String> {
    let mut out = Vec::new();
    for r in results {
        if !r.counted || is_blocked(&r.by) {
            continue;
        }
        if r.by == UNREACHABLE {
            let why = if r.detail.is_empty() {
                "no reason given"
            } else {
                &r.detail
            };
            out.push(format!(
                "{}: the page did not load ({why}): nothing is learned, run it again online",
                r.name
            ));
        } else {
            out.push(format!("{}: not blocked", r.name));
        }
    }
    if !results.iter().any(|r| r.counted) {
        out.push("no phishing or malware page was opened".into());
    }
    out
}

pub fn line(result: &Visit) -> String {
    let by = &result.by;
    let word = if is_blocked(by) {
        "BLOCKED"
    } else if by == OPEN {
        "OPEN"
    } else {
        "UNKNOWN"
    };
    let after = result
        .after
        .map_or(String::new(), |a| format!(", {a} s after the start"));
    let detail = if result.detail.is_empty() {
        String::new()
    } else {
        format!(" ({})", result.detail)
    };
    let counted = if result.counted { "" } else { " [not counted]" };
    format!(
        "{word:8}{}: {by}{detail}{after}: {}{counted}",
        result.name, result.address
    )
}

/// The environment of the one browser process: with the placeholder in place of Google's keys when asked, else
/// the variables are left out so that the build's own keys are the ones measured.
pub fn child_environment(base: &BTreeMap<String, String>, no_google_keys: bool) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = base
        .iter()
        .filter(|(k, _)| !KEY_VARIABLES.contains(&k.to_uppercase().as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if no_google_keys {
        for name in KEY_VARIABLES {
            env.insert(name.into(), PLACEHOLDER.into());
        }
    }
    env
}

/// Who stopped a download: (by, detail). `saved` is whether the finished file is in the folder; `listed` is the
/// download's entry on chrome://downloads (its state and danger, as numbers).
pub fn download_outcome(saved: bool, listed: Option<&Value>) -> Result<(String, String)> {
    if saved {
        return Ok((OPEN.into(), "the file was saved".into()));
    }
    let Some(listed) = listed.filter(|l| py::truthy(l)) else {
        return Ok((UNREACHABLE.into(), "no download was started".into()));
    };
    let danger = py::get_of(listed, "danger")?.cloned().unwrap_or(Value::Null);
    // `danger in VERDICTS`: a list or a dict cannot be a key (TypeError)
    if matches!(danger, Value::List(_) | Value::Map(_)) {
        return Err(Error::Type(format!("unhashable type: '{}'", danger.type_name())));
    }
    if let Some((_, verdict)) = VERDICTS.iter().find(|(k, _)| py::eq(&danger, &json!(k))) {
        return Ok((SAFE_BROWSING.into(), verdict.to_string()));
    }
    if py::eq(&danger, &json!(DANGER_FILE_TYPE)) {
        // the browser asks before it keeps a file of this type: its own rule, no verdict of Safe Browsing
        return Ok((OPEN.into(), "kept back for its file type only".into()));
    }
    if py::eq_of(py::get_of(listed, "state")?, &json!(STATE_COMPLETE)) {
        return Ok((OPEN.into(), "the download finished".into()));
    }
    Ok((
        UNREACHABLE.into(),
        format!(
            "not saved, state {}, danger {}",
            py::str_of(py::get_of(listed, "state")?),
            py::str(&danger)
        ),
    ))
}

fn launch(browser: &Path, profile: &Path, switches: &[String], env: &BTreeMap<String, String>) -> Result<Process> {
    // no --disable-background-networking and no --disable-component-update: Safe Browsing's list comes that way
    let mut command = Command::new(browser);
    command
        .args([
            "--headless=new".to_string(),
            format!("--user-data-dir={}", util::text(profile)),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-default-apps".into(),
            "--mute-audio".into(),
            "--window-size=1280,800".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
        ])
        .args(switches)
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_clear()
        .envs(env);
    Process::spawn(&mut command)
}

/// `json.loads(value or "null")` of what an expression gives.
fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = util::evaluate_awaited(ws, expression)?;
    util::loads_or(&util::result_value(&reply)?, "null")
}

fn visit(tab: &mut WebSocket, address: &str) -> Result<Value> {
    let reply = tab.call("Page.navigate", json!({"url": address}))?;
    let mut seen = json!({});
    for _ in 0..(LOAD_S / 0.5) as i64 {
        py::sleep(0.5);
        match eval(tab, LOOK) {
            Ok(value) => seen = if py::truthy(&value) { value } else { json!({}) },
            Err(e) if e.is_runtime() || matches!(e, Error::Value(_)) => continue,
            Err(e) => return Err(e),
        }
        if py::eq_of(py::get_of(&seen, "ready")?, &json!("complete")) {
            break;
        }
    }
    let error = reply.get("errorText").map_or(String::new(), py::str);
    match seen.as_object_mut() {
        Some(map) => {
            map.insert("error".into(), json!(error));
        }
        None => return Err(Error::Value("'str' object does not support item assignment".into())),
    }
    Ok(seen)
}

fn result(name: &str, address: &str, counted: bool, seen: &Value, after: Option<i64>) -> Result<Visit> {
    let by = blocked_by(seen)?;
    Ok(Visit {
        name: name.into(),
        address: address.into(),
        counted,
        by: by.into(),
        after,
        detail: if by == UNREACHABLE {
            seen.get("error").map_or(String::new(), py::str)
        } else {
            String::new()
        },
    })
}

/// One download, in a tab of its own (a tab may start one download without asking).
fn download(port: u16, folder: &Path, name: &str, address: &str) -> Result<Visit> {
    let mut visit = Visit {
        name: name.into(),
        address: address.into(),
        counted: false,
        by: String::new(),
        after: None,
        detail: String::new(),
    };
    let target = open(port, address)?;
    py::sleep(2.0);
    let looked = (|| -> Result<Option<&'static str>> {
        let url = target
            .get("webSocketDebuggerUrl")
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        let mut tab = WebSocket::new(&py::str(url))?;
        let seen = eval(&mut tab, LOOK);
        tab.close();
        let seen = seen?;
        let seen = py::or_else(seen, json!({}));
        let by = blocked_by(&seen)?;
        // the address itself was stopped: a warning page is in the tab
        Ok(is_blocked(by).then_some(by))
    })();
    match looked {
        Ok(Some(by)) => {
            visit.by = by.into();
            return Ok(visit);
        }
        // a tab that only started a download may be gone already
        Err(e) if !(e.is_os() || e.is_runtime() || matches!(e, Error::Value(_))) => return Err(e),
        _ => {}
    }
    let mut listed: Option<Value> = None;
    let mut saved = false;
    let page = open(port, DOWNLOADS_URL)?;
    let url = page
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    let mut page = WebSocket::new(&py::str(url))?;
    let file = folder.join(address.rsplit('/').next().unwrap_or(""));
    let watched = (|| -> Result<()> {
        let deadline = py::monotonic() + DOWNLOAD_S;
        while py::monotonic() < deadline {
            py::sleep(2.0);
            saved = file.is_file();
            // `[d for d in (_eval(page, LISTED) or []) if d.get("address") == address]`
            let mut entries = Vec::new();
            for d in py::iter_of(&py::or_else(eval(&mut page, LISTED)?, json!([])))? {
                if py::eq_of(py::get_of(&d, "address")?, &json!(address)) {
                    entries.push(d);
                }
            }
            if let Some(entry) = entries.first() {
                listed = Some(entry.clone());
            }
            if saved
                || listed
                    .as_ref()
                    .is_some_and(|l| py::truthy(l) && !py::eq_of(l.get("danger"), &json!(DANGER_NONE)))
            {
                break;
            }
        }
        page.call("Page.close", Value::Null)?;
        Ok(())
    })();
    page.close();
    match watched {
        Err(e) if !(e.is_os() || e.is_runtime() || matches!(e, Error::Value(_))) => return Err(e),
        _ => {}
    }
    let (by, detail) = download_outcome(saved, listed.as_ref())?;
    visit.by = by;
    visit.detail = detail;
    Ok(visit)
}

/// How a run is set up.
pub struct Setup<'a> {
    pub browser: &'a Path,
    pub work: &'a Path,
    pub wait: f64,
    pub safe_browsing: bool,
    pub no_google_keys: bool,
    pub downloads: bool,
    pub more_pages: &'a [String],
    pub switches: &'a [String],
}

/// Every page's result, and what went wrong with the run itself.
pub fn run(s: &Setup) -> Result<(Vec<Visit>, Vec<String>)> {
    let profile = files::mkdtemp("safe-browsing-", s.work)?;
    let folder = profile.join("saved");
    let mut prefs = Map::new();
    prefs.insert("download.default_directory".into(), json!(util::text(&folder)));
    prefs.insert("download.prompt_for_download".into(), json!(false));
    if !s.safe_browsing {
        prefs.insert("safebrowsing.enabled".into(), json!(false));
    }
    seed_prefs(&profile, &prefs)?;
    let mut results = Vec::new();
    let mut failures = Vec::new();
    let started = py::monotonic();
    let base: BTreeMap<String, String> = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .collect();
    let mut proc = launch(
        s.browser,
        &profile,
        s.switches,
        &child_environment(&base, s.no_google_keys),
    )?;
    let mut port = None;
    let mut tab: Option<WebSocket> = None;
    let ran = (|| -> Result<()> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let tab = tab.insert(util::open_tab(found, "about:blank")?);
        let (name, first, counted) = PAGES[0];
        let (seen, after) = loop {
            let seen = visit(tab, first)?;
            let after = (py::monotonic() - started).round_ties_even() as i64;
            if blocked_by(&seen)? != OPEN || after as f64 >= s.wait {
                break (seen, after);
            }
            py::sleep(POLL_S);
        };
        results.push(result(name, first, counted, &seen, Some(after))?);
        for (name, at, counted) in &PAGES[1..] {
            let seen = visit(tab, at)?;
            results.push(result(name, at, *counted, &seen, None)?);
        }
        for (number, at) in s.more_pages.iter().enumerate() {
            let seen = visit(tab, at)?;
            results.push(result(&format!("page-{}", number + 1), at, false, &seen, None)?);
        }
        if s.downloads {
            for (name, at) in DOWNLOADS {
                results.push(download(found, &folder, name, at)?);
            }
        }
        Ok(())
    })();
    match ran {
        // `f"the run failed: {type(e).__name__}"`: the class's own name, without its module
        Err(e) if util::caught(&e) => failures.push(format!(
            "the run failed: {}",
            e.kind().rsplit('.').next().unwrap_or_default()
        )),
        Err(e) => {
            finish(tab, port, &mut proc, &profile)?;
            return Err(e);
        }
        Ok(()) => {}
    }
    finish(tab, port, &mut proc, &profile)?;
    Ok((results, failures))
}

fn finish(tab: Option<WebSocket>, port: Option<u16>, proc: &mut Process, profile: &Path) -> Result<()> {
    if let Some(tab) = tab {
        tab.close();
    }
    util::close_or_stop(port, proc, profile)?;
    files::rmtree(profile);
    Ok(())
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub wait: f64,
    pub safe_browsing: String,
    pub no_google_keys: bool,
    pub downloads: bool,
    pub pages: Vec<String>,
    pub switches: Vec<String>,
}

/// `main()` once the command line is read: a line for every page, what failed, the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return util::complain(err, &e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let setup = Setup {
        browser: &browser,
        work: &a.work,
        wait: a.wait,
        safe_browsing: a.safe_browsing == "on",
        no_google_keys: a.no_google_keys,
        downloads: a.downloads,
        more_pages: &a.pages,
        switches: &a.switches,
    };
    let (results, failures) = match run(&setup) {
        Ok(found) => found,
        Err(e) => return util::complain(err, &e),
    };
    for result in &results {
        let _ = writeln!(out, "{}", line(result));
    }
    let mut found = failures.clone();
    if failures.is_empty() {
        found.extend(problems(&results));
    }
    for problem in &found {
        let _ = writeln!(out, "{problem}");
    }
    if found.is_empty() {
        let _ = writeln!(out, "SAFE BROWSING CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "SAFE BROWSING CHECK: FAILED ({} problem(s))", found.len());
        1
    }
}
