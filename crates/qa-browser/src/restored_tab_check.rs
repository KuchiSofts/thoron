// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser restored-tab-check`: a discarded tab comes back as it was, scroll position and form input
//! kept, checked end to end and offline (ROADMAP Q.13).

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{self, json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Server};
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser restored-tab-check`.
pub const DOC: &str = r#"A discarded tab comes back as it was (ROADMAP Q.13): Chromium frees a background tab's
memory and loads the page again when the person returns to it, so the scroll position and form input must come
back.

Two tabs of a local site (127.0.0.1 only; every other host name is unreachable, so nothing leaves the PC) run
in a real window on a throwaway profile, whose Local State turns chrome://discards on (Chromium keeps its internal
debug pages off by default). Each tab's form has a text field, a checkbox, a choice and a multi-line text.
The /restored tab has its form filled by script and is scrolled, then is discarded through chrome://discards and
restored by making it active: it must come back with document.wasDiscarded true, the same form and the same
scroll position, and chrome://discards must count one discard of it. The /typed tab has text typed into its field
as a person types it, which makes Chromium keep the tab: chrome://discards must list it with a form-input reason
and count no discard of it, and it must still show the same form and scroll position. The reasons the report
lists are chrome://discards' reasons against a proactive discard; the urgent discard asked for ignores some.

    /restored   fill the form and scroll to 2400, discard the tab, restore it
    /typed      type into the field, fill the rest and scroll to 1200, try to discard it, activate it

    thoron-qa-browser restored-tab-check --browser <thoron.exe> --work <scratch dir> [--report <file.md>]
Exit status 0 only when both tabs pass.
"#;

/// The address path of the tab that script sets up and that must be discarded and restored.
pub const RESTORED_PATH: &str = "/restored";
/// The address path of the tab that a person types into and that Chromium must keep.
pub const TYPED_PATH: &str = "/typed";
/// The text put into the /restored tab's field by script.
pub const RESTORED_TEXT: &str = "set-by-script";
/// The text typed into the /typed tab's field with DevTools input.
pub const TYPED_TEXT: &str = "typed-by-person";
/// The scroll position of the /restored tab before its discard.
pub const RESTORED_Y: i64 = 2400;
/// The scroll position of the /typed tab before the discard attempt.
pub const TYPED_Y: i64 = 1200;
/// Whether the set-up checks the checkbox in both tabs.
pub const CHECKED: bool = true;
/// The choice selected in both tabs' select control during set-up.
pub const CHOICE: &str = "third";
/// The text left in both tabs' textarea during set-up.
pub const NOTES: &str = "line one\nline two";
/// Chromium's reasons for keeping a tab that a person typed into.
pub const TYPED_REASONS: [&str; 2] = ["Tab has form interactions", "The user has edited the tab's content"];
/// The page served for every GET: a small form near the top and a tall block below for scrolling.
pub const PAGE: &str = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Restored tab check</title></head>
<body style="margin:0">
<form style="padding:8px">
<input id="note" name="note">
<input type="checkbox" id="agree">
<select id="choice"><option>first</option><option>second</option><option>third</option></select>
<textarea id="notes"></textarea>
</form>
<div style="height:6000px">tall block</div>
</body>
</html>
"#;

/// What the page is asked of itself, as JSON text: its scroll position, its form controls, whether it was loaded
/// again after a discard, and whether it finished loading.
pub const STATE: &str = "JSON.stringify({y: Math.round(scrollY), value: document.getElementById('note') ? \
                         document.getElementById('note').value : null, checked: document.getElementById('agree') ? \
                         document.getElementById('agree').checked : false, choice: document.getElementById('choice') \
                         ? document.getElementById('choice').value : '', notes: document.getElementById('notes') ? \
                         document.getElementById('notes').value : '', path: location.pathname, discarded: \
                         document.wasDiscarded === true, ready: document.readyState})";

/// What the chrome://discards page is asked, as JSON text: the discard state of both tabs before and after it
/// asks for an urgent discard of each.
pub const DISCARD: &str = r#"(async () => {
  if (location.host !== 'discards') {
    throw new Error('the page shown is not chrome://discards (host ' + location.host + ')');
  }
  const {DetailsProvider} = await import('chrome://discards/discards.mojom-webui.js');
  const p = DetailsProvider.getRemote();
  const pick = (info) => info ? {
    tabUrl: info.tabUrl,
    state: info.state,
    discardCount: info.discardCount,
    canDiscard: info.canDiscard,
    cannotDiscardReasons: info.cannotDiscardReasons,
    visibility: info.visibility,
  } : null;
  const find = (infos, path) => infos.find((info) => (info.tabUrl || '').endsWith(path)) || null;
  const first = (await p.getTabDiscardsInfo()).infos;
  const before = {
    '/restored': pick(find(first, '/restored')),
    '/typed': pick(find(first, '/typed')),
  };
  for (const info of first) {
    const url = info.tabUrl || '';
    if (url.endsWith('/restored') || url.endsWith('/typed')) {
      const id = info.id;
      await p.discardById(id, 1);
    }
  }
  let infos = first;
  const end = Date.now() + 10000;
  while (Date.now() < end) {
    await new Promise((resolve) => setTimeout(resolve, 250));
    infos = (await p.getTabDiscardsInfo()).infos;
    const restored = find(infos, '/restored');
    if (restored && restored.state === 5) break;
  }
  return JSON.stringify({
    '/restored': {before: before['/restored'], after: pick(find(infos, '/restored'))},
    '/typed': {before: before['/typed'], after: pick(find(infos, '/typed'))},
  });
})()"#;

/// What one tab's STATE script said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    pub y: i64,
    pub value: Option<String>,
    pub checked: bool,
    pub choice: String,
    pub notes: String,
    pub path: String,
    pub discarded: bool,
    pub ready: String,
}

/// The state STATE returned as JSON text; None when the text is not such a state.
pub fn state_of(text: &str) -> Option<State> {
    let state = pyjson::loads(text).ok()?;
    let y = state.get("y")?.as_int()?;
    let value = match state.get("value")? {
        Value::Null => None,
        other => Some(other.as_str()?.to_string()),
    };
    let checked = match state.get("checked")? {
        Value::Bool(checked) => *checked,
        _ => return None,
    };
    let choice = state.get("choice")?.as_str()?.to_string();
    let notes = state.get("notes")?.as_str()?.to_string();
    let path = state.get("path")?.as_str()?.to_string();
    let discarded = match state.get("discarded")? {
        Value::Bool(discarded) => *discarded,
        _ => return None,
    };
    let ready = state.get("ready")?.as_str()?.to_string();
    Some(State {
        y,
        value,
        checked,
        choice,
        notes,
        path,
        discarded,
        ready,
    })
}

/// Whether the state is of a finished page, and of `path` when one is given.
pub fn ready(state: &State, path: Option<&str>) -> bool {
    state.ready == "complete" && path.is_none_or(|path| state.path == path)
}

/// What both tabs showed before and after the discard attempt, and what chrome://discards said of them.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    pub restored_before: Option<State>,
    pub restored_after: Option<State>,
    pub typed_before: Option<State>,
    pub typed_after: Option<State>,
    pub discard: Option<Value>,
    pub discard_error: Option<String>,
}

/// The local site of the check: serves the page for every GET, on 127.0.0.1 only.
pub struct Site {
    server: Server,
    pub port: u16,
}

impl Site {
    /// Starts the site on a free local port.
    pub fn new() -> Result<Site> {
        let server = Server::start(|request, reply| {
            if request.method != "GET" {
                let _ = reply.send_error(501, Some(&format!("Unsupported method ('{}')", request.method)));
                return;
            }
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html");
            reply.send_header("Content-Length", &PAGE.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(PAGE.as_bytes());
            }
        })?;
        let port = server.port();
        Ok(Site { server, port })
    }

    /// The address of `path` on the site.
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Stops the site.
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

/// Writes the profile's Local State that turns chrome://discards back on.
pub fn seed_local_state(profile: &Path) -> Result<()> {
    let state = json!({"internal_only_uis_enabled": true});
    files::write_text(&profile.join("Local State"), &format!("{}\n", py::dumps(&state)))?;
    Ok(())
}

/// The command line of a real browser window for the check, with the first page instead of about:blank.
pub fn browser_args(browser: &Path, profile: &Path, first_url: &str) -> Vec<String> {
    vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-extensions".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--window-position=40,40".into(),
        "--window-size=1280,900".into(),
        "--remote-debugging-port=0".into(),
        first_url.to_string(),
    ]
}

/// The script that sets the checkbox, the select and the textarea as both tabs are set up.
fn set_controls() -> String {
    format!(
        "document.getElementById('agree').checked = {CHECKED}; \
         document.getElementById('choice').value = {}; \
         document.getElementById('notes').value = {}",
        py::dumps(&json!(CHOICE)),
        py::dumps(&json!(NOTES))
    )
}

/// The browser's own DevTools connection (not a tab's), from `/json/version`.
fn browser_connection(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    WebSocket::of_value(version.get("webSocketDebuggerUrl").unwrap_or(&Value::Null), 30.0)
}

/// The tab's state, read through the tab's connection; None when it could not be read.
fn read_state(ws: &mut WebSocket) -> Option<State> {
    let reply = util::evaluate(ws, STATE).ok()?;
    let value = util::result_value(&reply).ok()?;
    let text = value.as_text()?.to_string_lossy();
    state_of(&text)
}

/// Polls STATE every 250 ms until the page is ready (and is `path` when one is given), up to `seconds`.
fn wait_ready(ws: &mut WebSocket, seconds: f64, path: Option<&str>) -> Option<State> {
    let end = py::monotonic() + seconds;
    loop {
        if let Some(state) = read_state(ws) {
            if ready(&state, path) {
                return Some(state);
            }
        }
        if py::monotonic() >= end {
            return None;
        }
        py::sleep(0.25);
    }
}

/// The target id of the page whose address ends with `path`.
fn target_id(browser: &mut WebSocket, path: &str) -> Result<Option<String>> {
    let reply = browser.call("Target.getTargets", json!({}))?;
    let infos = reply.get("targetInfos").and_then(Value::as_list).unwrap_or_default();
    for info in infos {
        if info.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        let url = info.get("url").and_then(Value::as_str).unwrap_or("");
        if !url.ends_with(path) {
            continue;
        }
        if let Some(id) = info.get("targetId").and_then(Value::as_str) {
            return Ok(Some(id.to_string()));
        }
    }
    Ok(None)
}

/// Makes the tab active as a person does and reads its state after the restore.
fn restore(browser: &mut WebSocket, port: u16, path: &str) -> Result<Option<State>> {
    let mut activated = false;
    let end = py::monotonic() + 30.0;
    while py::monotonic() < end {
        if let Some(id) = target_id(browser, path)? {
            browser.call("Target.activateTarget", json!({"targetId": id}))?;
            activated = true;
            break;
        }
        py::sleep(0.25);
    }
    if !activated {
        return Ok(None);
    }
    // give the activation a moment to start the load, so the old page is not read as the restored one
    py::sleep(0.25);
    let end = py::monotonic() + 30.0;
    let mut connected = None;
    while py::monotonic() < end {
        if let Some(id) = target_id(browser, path)? {
            if let Ok(mut ws) = WebSocket::new(&format!("ws://127.0.0.1:{port}/devtools/page/{id}")) {
                let complete = read_state(&mut ws).is_some_and(|state| ready(&state, Some(path)));
                if complete {
                    connected = Some(ws);
                    break;
                }
                ws.close();
            }
        }
        py::sleep(0.25);
    }
    let Some(mut ws) = connected else {
        return Ok(None);
    };
    // the scroll position is put back after the load
    py::sleep(1.0);
    let after = read_state(&mut ws);
    ws.close();
    Ok(after)
}

/// The steps: one browser start, both tabs, their discard and restore, and what was read.
pub fn run(browser: &Path, work: &Path) -> Result<Outcome> {
    std::fs::create_dir_all(work)?;
    let mut site = Site::new()?;
    let result = (|| -> Result<Outcome> {
        let profile = files::mkdtemp("restored-tab-", work)?;
        if let Err(e) = seed_local_state(&profile) {
            files::rmtree(&profile);
            return Err(e);
        }
        let first_url = site.url(RESTORED_PATH);
        let args = browser_args(browser, &profile, &first_url);
        let mut proc = match util::start(&args) {
            Ok(proc) => proc,
            Err(e) => {
                files::rmtree(&profile);
                return Err(e);
            }
        };
        let mut port = None;
        let outcome = (|| -> Result<Outcome> {
            let found = devtools_port(&profile)?;
            port = Some(found);
            let mut outcome = Outcome::default();

            // /restored: script sets the form controls and scrolls
            let mut ws = util::first_page(found)?;
            wait_ready(&mut ws, 30.0, Some(RESTORED_PATH));
            let set = format!(
                "document.getElementById('note').value = {}; {}; scrollTo(0, {RESTORED_Y}); true",
                py::dumps(&json!(RESTORED_TEXT)),
                set_controls()
            );
            // a set-up that did not take is reported by problems
            let _ = util::evaluate(&mut ws, &set);
            py::sleep(0.5);
            outcome.restored_before = read_state(&mut ws);
            ws.close();

            // /typed: a person focuses the field and types into it
            let mut ws = util::open_tab(found, &site.url(TYPED_PATH))?;
            wait_ready(&mut ws, 30.0, Some(TYPED_PATH));
            let _ = util::evaluate(&mut ws, "document.getElementById('note').focus(); true");
            // a set-up that did not take is reported by problems
            let _ = ws.call("Input.insertText", json!({"text": TYPED_TEXT}));
            let _ = util::evaluate(&mut ws, &format!("{}; scrollTo(0, {TYPED_Y}); true", set_controls()));
            py::sleep(0.5);
            outcome.typed_before = read_state(&mut ws);
            ws.close();

            // chrome://discards asks for an urgent discard of both tabs
            let mut ws = util::open_tab(found, "chrome://discards")?;
            wait_ready(&mut ws, 30.0, None);
            // a hidden tab sends its page state to the browser 5 s after a change, so wait past that
            py::sleep(6.0);
            let mut discard = None;
            let mut discard_error = None;
            match util::evaluate_awaited(&mut ws, DISCARD) {
                Ok(reply) => match thoron_qa::cdp::evaluate_reply(reply) {
                    Ok(value) => match value.as_text() {
                        Some(text) => match pyjson::loads(&text.to_string_lossy()) {
                            Ok(parsed) => discard = Some(parsed),
                            Err(e) => discard_error = Some(format!("the page gave no JSON answer: {e}")),
                        },
                        None => discard_error = Some("the page gave no answer".into()),
                    },
                    Err(e) => discard_error = Some(e.to_string()),
                },
                Err(e) => discard_error = Some(e.to_string()),
            }
            outcome.discard = discard;
            outcome.discard_error = discard_error;
            ws.close();

            // restore each tab as a person does, /restored first
            let mut browser = browser_connection(found)?;
            let after = (|| -> Result<(Option<State>, Option<State>)> {
                let restored = restore(&mut browser, found, RESTORED_PATH)?;
                let typed = restore(&mut browser, found, TYPED_PATH)?;
                Ok((restored, typed))
            })();
            browser.close();
            let (restored_after, typed_after) = after?;
            outcome.restored_after = restored_after;
            outcome.typed_after = typed_after;
            Ok(outcome)
        })();
        let closed = util::close_or_stop(port, &mut proc, &profile);
        files::rmtree(&profile);
        closed?;
        outcome
    })();
    site.shutdown();
    result
}

/// A field value as a short readable text.
fn value_text(value: Option<&str>) -> String {
    match value {
        Some(text) => thoron_common::python::repr(text),
        None => "no field".into(),
    }
}

/// The info chrome://discards gave of `tab`, before the discard or after it.
fn discard_info<'a>(discard: Option<&'a Value>, tab: &str, when: &str) -> Option<&'a Value> {
    discard?.get(tab)?.get(when)
}

/// How many times chrome://discards says it discarded `tab`, from its after info.
fn discard_count(discard: Option<&Value>, tab: &str) -> Option<i64> {
    discard_info(discard, tab, "after")?.get("discardCount")?.as_int()
}

/// Why Chromium would not discard `tab`, as the discard JSON says.
fn reasons_of(discard: Option<&Value>, tab: &str) -> Vec<String> {
    for when in ["before", "after"] {
        let Some(info) = discard_info(discard, tab, when) else {
            continue;
        };
        let reasons: Vec<String> = info
            .get("cannotDiscardReasons")
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        if !reasons.is_empty() {
            return reasons;
        }
    }
    Vec::new()
}

/// The /typed tab's missing form-input reason, when chrome://discards did not give one.
fn typed_reasons_problem(discard: &Value) -> Option<String> {
    let mut present = false;
    let mut accepted = false;
    let mut reasons: Vec<String> = Vec::new();
    for when in ["before", "after"] {
        let Some(info) = discard_info(Some(discard), TYPED_PATH, when) else {
            continue;
        };
        if info.is_null() {
            continue;
        }
        present = true;
        for reason in info
            .get("cannotDiscardReasons")
            .and_then(Value::as_list)
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_str)
        {
            if TYPED_REASONS.contains(&reason) {
                accepted = true;
            }
            if !reasons.iter().any(|had| had.as_str() == reason) {
                reasons.push(reason.to_string());
            }
        }
    }
    if present && accepted {
        return None;
    }
    let had = if reasons.is_empty() {
        "no reasons".into()
    } else {
        format!("the reasons {}", reasons.join("; "))
    };
    Some(format!(
        "the {TYPED_PATH} tab was not seen as typed into: its discard info had {had}"
    ))
}

/// All four form controls of a tab as one short readable text.
fn form_text(state: Option<&State>) -> String {
    match state {
        None => "-".into(),
        Some(state) => format!(
            "note {}, checked {}, choice {}, notes {}",
            value_text(state.value.as_deref()),
            state.checked,
            value_text(Some(state.choice.as_str())),
            value_text(Some(state.notes.as_str()))
        ),
    }
}

/// What is wrong with the run: one sentence each, naming the tab; empty when both tabs came back as they were.
pub fn problems(outcome: &Outcome) -> Vec<String> {
    let mut out = Vec::new();
    let tabs = [
        (
            RESTORED_PATH,
            &outcome.restored_before,
            &outcome.restored_after,
            RESTORED_TEXT,
            RESTORED_Y,
        ),
        (
            TYPED_PATH,
            &outcome.typed_before,
            &outcome.typed_after,
            TYPED_TEXT,
            TYPED_Y,
        ),
    ];
    for (path, before, after, wanted_value, wanted_y) in tabs {
        let Some(before) = before.as_ref() else {
            out.push(format!("the {path} tab's before state could not be read"));
            if after.is_none() {
                out.push(format!("the {path} tab's after state could not be read"));
            }
            continue;
        };
        if before.value.as_deref() != Some(wanted_value)
            || before.checked != CHECKED
            || before.choice != CHOICE
            || before.notes != NOTES
            || (before.y - wanted_y).abs() > 1
        {
            out.push(format!(
                "the {path} tab was not set up: it showed field {}, checked {}, choice {}, notes {} and scroll {} \
                 before the discard, wanted {}, checked {CHECKED}, choice {} and notes {} at scroll {wanted_y}",
                value_text(before.value.as_deref()),
                before.checked,
                value_text(Some(before.choice.as_str())),
                value_text(Some(before.notes.as_str())),
                before.y,
                thoron_common::python::repr(wanted_value),
                thoron_common::python::repr(CHOICE),
                thoron_common::python::repr(NOTES)
            ));
            continue;
        }
        let Some(after) = after.as_ref() else {
            out.push(format!("the {path} tab's after state could not be read"));
            continue;
        };
        if path == RESTORED_PATH {
            let not_discarded = !after.discarded;
            if not_discarded {
                let reasons = reasons_of(outcome.discard.as_ref(), RESTORED_PATH);
                let mut message = format!(
                    "the {RESTORED_PATH} tab was not discarded: document.wasDiscarded is false after the restore"
                );
                if !reasons.is_empty() {
                    message.push_str(&format!(
                        " (chrome://discards' proactive-discard reasons: {})",
                        reasons.join("; ")
                    ));
                }
                out.push(message);
            }
            if let Some(info) =
                discard_info(outcome.discard.as_ref(), RESTORED_PATH, "after").filter(|info| !info.is_null())
            {
                let state = info.get("state").and_then(Value::as_int);
                let count = info.get("discardCount").and_then(Value::as_int);
                let message = match (count, state) {
                    (Some(1), Some(5)) => None,
                    (Some(n), Some(5)) => Some(format!(
                        "chrome://discards counted {n} discard(s) of the {RESTORED_PATH} tab, wanted 1"
                    )),
                    (Some(_), Some(state)) => Some(format!(
                        "chrome://discards shows the {RESTORED_PATH} tab in state {state} after the discard, \
                         wanted 5 (discarded)"
                    )),
                    _ => Some(format!(
                        "chrome://discards gave no discard info for the {RESTORED_PATH} tab, wanted 1"
                    )),
                };
                out.extend(message);
            } else if outcome.discard.is_some() && !not_discarded {
                out.push(format!(
                    "chrome://discards gave no discard info for the {RESTORED_PATH} tab, wanted 1"
                ));
            }
        } else {
            if after.discarded {
                out.push(format!(
                    "the {TYPED_PATH} tab was discarded: Chromium keeps a tab a person typed into, but \
                     document.wasDiscarded is true after the restore"
                ));
            }
            if let Some(problem) = outcome.discard.as_ref().and_then(typed_reasons_problem) {
                out.push(problem);
            }
            if let Some(count) = discard_count(outcome.discard.as_ref(), TYPED_PATH).filter(|count| *count != 0) {
                out.push(format!(
                    "chrome://discards counted {count} discard(s) of the {TYPED_PATH} tab, wanted 0"
                ));
            }
        }
        if before.value != after.value {
            out.push(format!(
                "the {path} tab's field value changed: {} before, {} after",
                value_text(before.value.as_deref()),
                value_text(after.value.as_deref())
            ));
        }
        if before.checked != after.checked {
            out.push(format!(
                "the {path} tab's checkbox changed: {} before, {} after",
                before.checked, after.checked
            ));
        }
        if before.choice != after.choice {
            out.push(format!(
                "the {path} tab's choice changed: {} before, {} after",
                value_text(Some(before.choice.as_str())),
                value_text(Some(after.choice.as_str()))
            ));
        }
        if before.notes != after.notes {
            out.push(format!(
                "the {path} tab's textarea changed: {} before, {} after",
                value_text(Some(before.notes.as_str())),
                value_text(Some(after.notes.as_str()))
            ));
        }
        if (after.y - before.y).abs() > 1 {
            out.push(format!(
                "the {path} tab's scroll position changed: {} before, {} after",
                before.y, after.y
            ));
        }
    }
    if outcome.discard.is_none() {
        let message = match &outcome.discard_error {
            Some(error) => format!("chrome://discards did not answer: {error}"),
            None => "chrome://discards did not answer: the tabs were not asked to be discarded".into(),
        };
        out.push(message);
    }
    out
}

/// The Markdown report of a run: a table of both tabs, then its problems, then the PASSED or FAILED line.
pub fn report(outcome: &Outcome) -> String {
    let mut text = String::new();
    text.push_str("# Restored tab check\n\n");
    text.push_str(
        "| Tab | Discarded | Discards | Scroll before | Scroll after | Form before | Form after | \
         Proactive-discard reasons |\n",
    );
    text.push_str("|---|---|---:|---:|---:|---|---|---|\n");
    let tabs = [
        (
            RESTORED_PATH,
            outcome.restored_before.as_ref(),
            outcome.restored_after.as_ref(),
        ),
        (TYPED_PATH, outcome.typed_before.as_ref(), outcome.typed_after.as_ref()),
    ];
    for (path, before, after) in tabs {
        let discarded = match after {
            Some(state) if state.discarded => "yes",
            Some(_) => "no",
            None => "-",
        };
        let discards = discard_count(outcome.discard.as_ref(), path)
            .map(|n| n.to_string())
            .unwrap_or_else(|| "-".into());
        let scroll_before = before.map(|s| s.y.to_string()).unwrap_or_else(|| "-".into());
        let scroll_after = after.map(|s| s.y.to_string()).unwrap_or_else(|| "-".into());
        let form_before = form_text(before);
        let form_after = form_text(after);
        let reasons = reasons_of(outcome.discard.as_ref(), path);
        let why = if reasons.is_empty() {
            "-".into()
        } else {
            reasons.join("; ")
        };
        text.push_str(&format!(
            "| {path} | {discarded} | {discards} | {scroll_before} | {scroll_after} | {form_before} | \
             {form_after} | {why} |\n"
        ));
    }
    let problems = problems(outcome);
    if !problems.is_empty() {
        text.push_str("\nProblems:\n\n");
        for problem in &problems {
            text.push_str(&format!("- {problem}\n"));
        }
    }
    text.push('\n');
    if problems.is_empty() {
        text.push_str("RESTORED TAB CHECK: PASSED");
    } else {
        text.push_str(&format!("RESTORED TAB CHECK: FAILED ({} problem(s))", problems.len()));
    }
    text
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub report: Option<PathBuf>,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let resolve = thoron_common::paths::resolve;
    let outcome = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&resolve(&a.browser), &a.work))
    {
        Ok(outcome) => outcome,
        Err(e) => return util::complain(err, &e),
    };
    let text = report(&outcome);
    if let Some(path) = &a.report {
        if let Err(e) = files::write_text(path, &text) {
            return util::complain(err, &e.into());
        }
    }
    let _ = writeln!(out, "{text}");
    if problems(&outcome).is_empty() {
        0
    } else {
        1
    }
}
