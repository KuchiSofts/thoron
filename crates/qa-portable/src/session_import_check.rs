// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/session_import_check.txt")]

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use thoron_common::pyjson::{self as spyjson, Style};
use thoron_common::sha256;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};
use thoron_sessions::{self as sessions, ImportError};

use crate::session_golden as golden;
use crate::util;

pub const RESTORE_WAIT_S: f64 = 60.0;
/// Restored background tabs load one after another.
pub const SETTLE_S: f64 = 8.0;

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

fn tab(t: &Value, group_ids: &[Value]) -> Value {
    let group = &t["group"];
    let group = if group.is_null() {
        Value::Null
    } else {
        group_ids
            .iter()
            .position(|id| py::eq(id, group))
            .map_or(Value::Null, |i| json!(i))
    };
    let navigations = list(&t["navigations"]);
    json!({"pinned": t["pinned"], "group": group, "current": t["current"],
           "urls": navigations.iter().map(|n| n["url"].clone()).collect::<Vec<_>>(),
           "titles": navigations.iter().map(|n| n["title"].clone()).collect::<Vec<_>>()})
}

/// The windows of a session reading without what a restore renews: ids, group ids (a group gets a new one when
/// it is restored), bounds and the raw navigation indexes (a restored tab numbers its pages from 0).
pub fn plain(reading: &Value) -> Vec<Value> {
    list(&reading["windows"])
        .iter()
        .map(|w| {
            let groups = list(&w["groups"]);
            let ids: Vec<Value> = groups.iter().map(|g| g["id"].clone()).collect();
            json!({"type": w["type"], "show_state": w["show_state"], "selected_tab": w["selected_tab"],
                   "groups": groups.iter().map(|g| json!({"title": g["title"], "color": g["color"],
                                                          "collapsed": g["collapsed"]})).collect::<Vec<_>>(),
                   "tabs": list(&w["tabs"]).iter().map(|t| tab(t, &ids)).collect::<Vec<_>>()})
        })
        .collect()
}

/// A Python tuple's parts, for `repr()` of `_closed_key`.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Value(Value),
    Tuple(Vec<Part>),
}

impl Part {
    pub fn repr(&self) -> String {
        match self {
            Part::Value(v) => py::repr(v),
            Part::Tuple(items) if items.len() == 1 => format!("({},)", items[0].repr()),
            Part::Tuple(items) => format!("({})", items.iter().map(Part::repr).collect::<Vec<_>>().join(", ")),
        }
    }

    fn eq(&self, other: &Part) -> bool {
        match (self, other) {
            (Part::Value(a), Part::Value(b)) => py::eq(a, b),
            (Part::Tuple(a), Part::Tuple(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.eq(y)),
            _ => false,
        }
    }
}

/// `(kind, ((current, (url, ...)), ...))` of a recently closed entry.
pub fn closed_key(entry: &Value) -> Part {
    let tabs = match entry.get("tabs") {
        Some(tabs) => list(tabs),
        None => vec![entry.clone()],
    };
    Part::Tuple(vec![
        Part::Value(entry["kind"].clone()),
        Part::Tuple(
            tabs.iter()
                .map(|t| {
                    Part::Tuple(vec![
                        Part::Value(t["current"].clone()),
                        Part::Tuple(
                            list(&t["navigations"])
                                .iter()
                                .map(|n| Part::Value(n["url"].clone()))
                                .collect(),
                        ),
                    ])
                })
                .collect(),
        ),
    ])
}

fn parts_repr(parts: &[Part]) -> String {
    format!("[{}]", parts.iter().map(Part::repr).collect::<Vec<_>>().join(", "))
}

/// A minimized window that opened as a normal one: Thoron's own restore does that (see the module notes). A
/// minimized window that was the active one (Brave writes that) stays minimized; never shown, it has no place in
/// Thoron's own file yet, which reads as "default".
pub fn reopened_normal(before: &str, after: &str) -> bool {
    before == "minimized" && (after == "normal" || after == "default")
}

/// A normal window that Windows shows normal while Thoron's own file has its show state as "default" (not saved
/// yet; "default" opens a normal window): seen with Vivaldi's and Opera's sessions, whose windows Thoron restores
/// without a change of place or size that would make it save one.
pub fn saved_as_default(before: &str, after: &str, live: Option<&str>) -> bool {
    before == "normal" && after == "default" && live == Some("normal")
}

fn text(v: &Value) -> String {
    v.as_str().map(String::from).unwrap_or_else(|| py::str(v))
}

/// Where Thoron's session `result` differs from the imported `source` (both readings of `read_session`).
/// `page_title(url)` is the title the page at `url` has, for a title the source left empty; `live` is the state
/// Windows shows each window in (live_show_states), when known.
pub fn compare(
    source: &Value,
    result: &Value,
    page_title: &dyn Fn(&str) -> Option<String>,
    source_closed: Option<&Value>,
    result_closed: Option<&Value>,
    live: Option<&[Option<String>]>,
) -> Vec<String> {
    let mut problems = Vec::new();
    let (want, got) = (plain(source), plain(result));
    if want.len() != got.len() {
        return vec![format!("{} window(s) came back, not {}", got.len(), want.len())];
    }
    for (i, (w, g)) in want.iter().zip(&got).enumerate() {
        for key in ["type", "selected_tab", "groups"] {
            if !py::eq(&w[key], &g[key]) {
                problems.push(format!(
                    "window {i}: {key} is {}, not {}",
                    py::repr(&g[key]),
                    py::repr(&w[key])
                ));
            }
        }
        let live_state = live
            .filter(|l| !l.is_empty())
            .and_then(|l| l.get(i))
            .and_then(|s| s.as_deref());
        let (ws, gs) = (text(&w["show_state"]), text(&g["show_state"]));
        if !py::eq(&w["show_state"], &g["show_state"])
            && !reopened_normal(&ws, &gs)
            && !saved_as_default(&ws, &gs, live_state)
        {
            problems.push(format!(
                "window {i}: show_state is {}, not {}",
                py::repr(&g["show_state"]),
                py::repr(&w["show_state"])
            ));
        }
        let (wt, gt) = (list(&w["tabs"]), list(&g["tabs"]));
        if wt.len() != gt.len() {
            problems.push(format!("window {i}: {} tab(s), not {}", gt.len(), wt.len()));
            continue;
        }
        for (j, (a, b)) in wt.iter().zip(&gt).enumerate() {
            let place = format!("window {i} tab {j}");
            for key in ["pinned", "group", "current", "urls"] {
                if !py::eq(&a[key], &b[key]) {
                    problems.push(format!(
                        "{place}: {key} is {}, not {}",
                        py::repr(&b[key]),
                        py::repr(&a[key])
                    ));
                }
            }
            if !py::eq(&a["urls"], &b["urls"]) {
                continue;
            }
            for ((url, before), after) in list(&a["urls"]).iter().zip(list(&a["titles"])).zip(list(&b["titles"])) {
                let url = text(url);
                let from_page = page_title(&url).is_some_and(|t| py::eq(&after, &json!(t)));
                if !py::eq(&before, &after) && !(py::eq(&before, &json!("")) && from_page) {
                    problems.push(format!(
                        "{place}: the title of {url} is {}, not {}",
                        py::repr(&after),
                        py::repr(&before)
                    ));
                }
            }
        }
    }
    if !py::eq(&source["active_window"], &result["active_window"]) {
        problems.push(format!(
            "the active window is {}, not {}",
            py::repr(&result["active_window"]),
            py::repr(&source["active_window"])
        ));
    }
    if let Some(source_closed) = source_closed {
        let before: Vec<Part> = list(&source_closed["entries"]).iter().map(closed_key).collect();
        let after: Vec<Part> = result_closed
            .map(|c| list(&c["entries"]))
            .unwrap_or_default()
            .iter()
            .map(closed_key)
            .collect();
        let cut = after.len().saturating_sub(before.len());
        let (added, kept) = after.split_at(cut);
        let same = kept.len() == before.len() && kept.iter().zip(&before).all(|(a, b)| a.eq(b));
        let only_windows = added.iter().all(|key| match key {
            Part::Tuple(parts) => matches!(parts.first(), Some(Part::Value(Value::String(kind))) if kind == "window"),
            Part::Value(_) => false,
        });
        if !same || !only_windows {
            problems.push(format!(
                "the recently closed list is {}, not {} after the windows closed at the exit",
                parts_repr(&after),
                parts_repr(&before)
            ));
        }
    }
    problems
}

fn hashes(folder: &Path) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for name in util::listdir(folder)? {
        let path = folder.join(&name);
        if path.is_file() {
            out.insert(name, sha256::hex(&sha256::digest(&fs::read(&path)?)));
        }
    }
    Ok(out)
}

/// `urllib.parse.urlsplit(url)`: (scheme, hostname, port, path); Err for a port that is not one.
pub fn urlsplit(url: &str) -> std::result::Result<(String, Option<String>, Option<u32>, String), String> {
    let (scheme, rest) = match url.find(':') {
        Some(i)
            if i > 0
                && url[..i].starts_with(|c: char| c.is_ascii_alphabetic())
                && url[..i].chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) =>
        {
            (url[..i].to_ascii_lowercase(), &url[i + 1..])
        }
        _ => (String::new(), url),
    };
    let (netloc, rest) = match rest.strip_prefix("//") {
        Some(after) => {
            let end = after.find(['/', '?', '#']).unwrap_or(after.len());
            (Some(&after[..end]), &after[end..])
        }
        None => (None, rest),
    };
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let Some(netloc) = netloc else {
        return Ok((scheme, None, None, path.to_string()));
    };
    let host_port = netloc.rsplit_once('@').map_or(netloc, |(_, h)| h);
    let (host, port) = if let Some(after) = host_port.strip_prefix('[') {
        match after.split_once(']') {
            Some((h, p)) => (h, p.strip_prefix(':')),
            None => (after, None),
        }
    } else {
        match host_port.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (host_port, None),
        }
    };
    let port = match port {
        None | Some("") => None,
        Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
            let n: u64 = p.parse().map_err(|_| "Port out of range 0-65535".to_string())?;
            if n > 65535 {
                return Err("Port out of range 0-65535".into());
            }
            Some(n as u32)
        }
        Some(p) => {
            return Err(format!(
                "Port could not be cast to integer value as {}",
                thoron_common::python::repr(p)
            ))
        }
    };
    let host = (!host.is_empty()).then(|| host.to_lowercase());
    Ok((scheme, host, port, path.to_string()))
}

/// The port of the local test pages, when every page of the session is one of them.
pub fn port_of(reading: &Value) -> Option<u16> {
    let mut ports: Vec<Option<u32>> = Vec::new();
    for w in list(&reading["windows"]) {
        for t in list(&w["tabs"]) {
            for n in list(&t["navigations"]) {
                let Ok((scheme, host, port, path)) = urlsplit(&text(&n["url"])) else {
                    return None;
                };
                if scheme != "http" || host.as_deref() != Some("127.0.0.1") || !path.starts_with("/p/") {
                    return None;
                }
                if !ports.contains(&port) {
                    ports.push(port);
                }
            }
        }
    }
    match ports.as_slice() {
        [Some(port)] => u16::try_from(*port).ok(),
        _ => None,
    }
}

/// For each page Thoron shows, the state of its window as Windows has it now (normal, minimized, ...).
pub fn window_states(port: u16) -> Result<BTreeMap<String, String>> {
    let mut states = BTreeMap::new();
    let mut ws = golden::browser_socket(port)?;
    let walked = (|| -> Result<()> {
        for target in golden::targets(port)? {
            if target.get("type").map(py::str).as_deref() != Some("page") {
                continue;
            }
            let id = target.get("id").cloned().ok_or_else(|| Error::key("id"))?;
            let found = match ws.call("Browser.getWindowForTarget", json!({"targetId": id})) {
                Ok(found) => found,
                Err(e) if e.is_runtime() => continue,
                Err(e) => return Err(e),
            };
            let state = found
                .get("bounds")
                .and_then(|b| b.get("windowState"))
                .map(py::str)
                .unwrap_or_default();
            states.insert(target.get("url").map(py::str).unwrap_or_default(), state);
        }
        Ok(())
    })();
    ws.close();
    walked?;
    Ok(states)
}

/// `items[index]` with Python's negative indexes.
fn at(items: &[Value], index: &Value) -> Option<Value> {
    let i = index.as_i64()?;
    let i = if i < 0 { items.len() as i64 + i } else { i };
    usize::try_from(i).ok().and_then(|i| items.get(i)).cloned()
}

/// The state of Thoron's window for each window of the source, found by the page of its chosen tab.
pub fn live_show_states(source: &Value, states: &BTreeMap<String, String>) -> Vec<Option<String>> {
    list(&source["windows"])
        .iter()
        .map(|w| {
            let tabs = list(&w["tabs"]);
            let chosen = if tabs.is_empty() {
                None
            } else {
                at(&tabs, &w["selected_tab"])
            };
            let url = chosen.and_then(|t| {
                let navigations = list(&t["navigations"]);
                if navigations.is_empty() {
                    None
                } else {
                    at(&navigations, &t["current"]).map(|n| text(&n["url"]))
                }
            });
            url.and_then(|u| states.get(&u).cloned())
        })
        .collect()
}

/// `repr()` of a list of window states: `['normal', None]`.
pub fn states_repr(states: &[Option<String>]) -> String {
    let items: Vec<Value> = states
        .iter()
        .map(|s| s.as_ref().map_or(Value::Null, |s| json!(s)))
        .collect();
    py::repr(&Value::Array(items))
}

/// A Firefox session file with its windows moved off the screen and none maximized (so none shows).
pub fn offscreen_firefox(data: &[u8]) -> Result<Vec<u8>> {
    let decoded = thoron_firefox_sessions::decode_mozlz4(data).map_err(|e| Error::Value(e.0))?;
    let text = String::from_utf8(decoded).map_err(|e| Error::Value(e.to_string()))?;
    let mut state = spyjson::loads(&text).map_err(|e| Error::Value(e.to_string()))?;
    let Some(windows) = state.get_mut("windows") else {
        return Err(Error::key("windows"));
    };
    if let spyjson::Value::List(windows) = windows {
        for w in windows {
            let b = golden::BOUNDS;
            w.set("screenX", spyjson::Value::int(i64::from(b[0])));
            w.set("screenY", spyjson::Value::int(i64::from(b[1])));
            w.set("width", spyjson::Value::int(i64::from(b[2])));
            w.set("height", spyjson::Value::int(i64::from(b[3])));
            let mode = w
                .get("sizemode")
                .and_then(|m| m.as_text().map(|t| t.as_bytes().to_vec()));
            if matches!(mode.as_deref(), Some(b"maximized") | Some(b"fullscreen")) {
                w.set("sizemode", spyjson::Value::str("normal"));
            }
        }
    }
    let encoded = spyjson::dumps_bytes(&state, Style::default().ensure_ascii(false));
    Ok(thoron_firefox_sessions::encode_mozlz4(&encoded))
}

fn session_error(e: sessions::SessionError) -> Error {
    Error::Value(e.0)
}

/// Import one golden source into a fresh Thoron profile, restore it, and compare; the problems found.
pub fn check_source(browser: &Path, work: &Path, source: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let firefox = source.join("sessionstore.jsonlz4").is_file();
    let session_files = if firefox {
        Vec::new()
    } else {
        sessions::session_files(source, "Session")
    };
    if !firefox && session_files.is_empty() {
        return Ok(vec![format!("{} holds no Session_ file", source.display())]);
    }
    let firefox_data = if firefox {
        offscreen_firefox(&sessions::read_bytes(&source.join("sessionstore.jsonlz4")).map_err(session_error)?)?
    } else {
        Vec::new()
    };
    let source_session = if firefox {
        golden::to_json(
            &thoron_firefox_sessions::read_firefox_session(&firefox_data)
                .map_err(session_error)?
                .to_value(),
        )?
    } else {
        let data = sessions::read_bytes(&session_files[0]).map_err(session_error)?;
        golden::to_json(&sessions::read_session(&data).map_err(session_error)?.to_value())?
    };
    let tabs_files = if firefox {
        Vec::new()
    } else {
        sessions::session_files(source, "Tabs")
    };
    let source_closed = match tabs_files.first() {
        Some(file) => {
            let data = sessions::read_bytes(file).map_err(session_error)?;
            Some(golden::to_json(
                &sessions::read_closed(&data).map_err(session_error)?.to_value(),
            )?)
        }
        None => None,
    };
    let Some(port) = port_of(&source_session) else {
        return Ok(vec![format!(
            "{}: the session has pages other than the local test pages, which this check serves",
            source.display()
        )]);
    };
    let before = hashes(source)?;
    let root = files::mkdtemp("session-import-", work)?;
    let (src_profile, user_data) = (root.join("source").join("Default"), root.join("thoron"));
    fs::create_dir_all(src_profile.join("Sessions"))?;
    // the copies are dated an hour back, as files of a browser closed a while ago (the import waits otherwise; a
    // fresh checkout or copy dates them now)
    let an_hour_ago = util::now() - 3600.0;
    for f in session_files.iter().take(1).chain(tabs_files.iter().take(1)) {
        let to = src_profile.join("Sessions").join(f.file_name().unwrap_or_default());
        files::copy2(f, &to)?;
        util::utime(&to, an_hour_ago)?;
    }
    if firefox {
        let written = src_profile.join("sessionstore.jsonlz4");
        fs::write(&written, &firefox_data)?;
        util::utime(&written, an_hour_ago)?;
    }
    let mut problems = Vec::new();
    // 1. a Thoron profile that has started once
    let mut proc = golden::launch(&golden::browser_args(
        browser,
        &user_data,
        None,
        &["about:blank".to_string()],
    ))?;
    let mut dt_port = None;
    match golden::devtools_port(&user_data, 60.0) {
        Ok(port) => {
            dt_port = Some(port);
            py::sleep(3.0);
        }
        Err(e) if e.is_runtime() => problems.push(format!("Thoron did not start: {e}")),
        Err(e) => {
            golden::close_browser(dt_port, &mut proc);
            return Err(e);
        }
    }
    if !golden::close_browser(dt_port, &mut proc) {
        problems.push("Thoron did not close by itself the first time".into());
    }
    if !problems.is_empty() {
        return Ok(problems);
    }
    // 2. the import, as a person would run it
    let imported = (|| -> std::result::Result<(Vec<String>, u64), ImportError> {
        let done = if firefox {
            let hooks = sessions::Hooks::standard();
            let done =
                thoron_firefox_sessions::import_session(&src_profile, &user_data.join("Default"), true, None, &hooks)?;
            (vec![done.written], 0)
        } else {
            let done = sessions::import_sessions(&src_profile, &user_data.join("Default"), true)?;
            (done.files, done.unlinked_groups)
        };
        sessions::restore_on_next_start(&user_data)?;
        Ok(done)
    })();
    let (imported, unlinked_groups) = match imported {
        Ok(done) => done,
        Err(e) => return Ok(vec![format!("the import was refused: {e}")]),
    };
    // 3. Thoron starts on it and restores the windows (the port file of the first start would mislead the wait)
    let _ = fs::remove_file(user_data.join("DevToolsActivePort"));
    let mut live: Vec<Option<String>> = Vec::new();
    let server = golden::PageServer::start(port)?;
    let mut proc = match golden::launch(&golden::browser_args(browser, &user_data, None, &[])) {
        Ok(proc) => proc,
        Err(e) => {
            drop(server);
            return Err(e);
        }
    };
    let mut dt_port = None;
    let watched = (|| -> Result<()> {
        let port = golden::devtools_port(&user_data, 60.0)?;
        dt_port = Some(port);
        let want: usize = list(&source_session["windows"])
            .iter()
            .map(|w| list(&w["tabs"]).len())
            .sum();
        let end = py::monotonic() + RESTORE_WAIT_S;
        while py::monotonic() < end {
            let pages = golden::targets(port)?
                .into_iter()
                .filter(|t| {
                    t.get("type").map(py::str).as_deref() == Some("page")
                        && t.get("url")
                            .map(py::str)
                            .unwrap_or_default()
                            .starts_with("http://127.0.0.1:")
                })
                .count();
            if pages >= want {
                break;
            }
            py::sleep(0.5);
        }
        py::sleep(SETTLE_S);
        live = live_show_states(&source_session, &window_states(port)?);
        py::sleep(golden::SAVE_WAIT_S);
        Ok(())
    })();
    let fatal = match watched {
        Ok(()) => None,
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_)) => {
            problems.push(format!("the restored Thoron could not be watched: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if !golden::close_browser(dt_port, &mut proc) {
        problems.push("Thoron did not close by itself, so its session may not be saved".into());
    }
    drop(server);
    if let Some(e) = fatal {
        return Err(e);
    }
    // 4. what Thoron wrote
    let profile = user_data.join("Default");
    let newest = sessions::newest_session(&profile);
    let closed = sessions::newest_closed(&profile);
    let (Some(path), Some(result)) = (newest.path, newest.reading) else {
        problems.push(format!("Thoron wrote no session ({})", util::list(&newest.notes)));
        return Ok(problems);
    };
    let name = path
        .file_name()
        .map_or(String::new(), |n| n.to_string_lossy().into_owned());
    if imported.contains(&name) {
        problems.push("Thoron did not write a session of its own: the imported file is still the newest".into());
        return Ok(problems);
    }
    let counts = sessions::counts(&result.windows);
    let result_json = golden::to_json(&result.to_value())?;
    let result_closed = match &closed.reading {
        Some(reading) => Some(golden::to_json(&reading.to_value())?),
        None => None,
    };
    let title = |url: &str| Some(format!("{}{}", golden::TITLE, url.rsplit('/').next().unwrap_or(url)));
    problems.extend(compare(
        &source_session,
        &result_json,
        &title,
        source_closed.as_ref(),
        result_closed.as_ref(),
        Some(&live),
    ));
    if hashes(source)? != before {
        problems.push("the source files changed".into());
    }
    let reopened: Vec<String> = list(&source_session["windows"])
        .iter()
        .zip(list(&result_json["windows"]))
        .enumerate()
        .filter(|(_, (w, g))| reopened_normal(&text(&w["show_state"]), &text(&g["show_state"])))
        .map(|(i, _)| i.to_string())
        .collect();
    let pages: usize = list(&result_json["windows"])
        .iter()
        .flat_map(|w| list(&w["tabs"]))
        .map(|t| list(&t["navigations"]).len())
        .sum();
    let closed_count = result_closed.as_ref().map_or(0, |c| list(&c["entries"]).len());
    let _ = writeln!(
        out,
        "{}  {}: {} windows, {} tabs, {} groups, {} pinned, {pages} pages of history and {closed_count} recently \
         closed in Thoron's own session after the restore; {unlinked_groups} group(s) unlinked from the source's \
         saved groups",
        if problems.is_empty() { "PASS" } else { "FAIL" },
        source
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
        counts.windows,
        counts.tabs,
        counts.groups,
        counts.pinned
    );
    if !problems.is_empty() {
        let _ = writeln!(out, "      live window states: {}", states_repr(&live));
    }
    if !reopened.is_empty() {
        let _ = writeln!(
            out,
            "      window(s) [{}]: minimized in the source; opened as a normal window, or kept minimized when it was \
             the active one (Thoron's own restore does both; live states {})",
            reopened.join(", "),
            states_repr(&live)
        );
    }
    if problems.is_empty() {
        files::rmtree(&root);
    }
    Ok(problems)
}

pub const PROG: &str = "thoron-qa-portable session-import-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text).required().help("thoron.exe"),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profiles"),
        Opt::new("--source", Kind::List)
            .required()
            .help("a folder of golden session files"),
    ];
    let a = match crate::parse(PROG, crate::texts::SESSION_IMPORT_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    if !cfg!(windows) {
        let _ = writeln!(out, "SESSION IMPORT CHECK: not on Windows, nothing to check");
        return 0;
    }
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let (browser, work) = (
        crate::resolve(a.get("--browser").unwrap_or_default()),
        crate::resolve(&work.to_string_lossy()),
    );
    let mut problems = Vec::new();
    for source in a.list("--source") {
        let source = crate::resolve(&source);
        let found = match check_source(&browser, &work, &source, out) {
            Ok(found) => found,
            Err(e) => return crate::crashed(&e, err),
        };
        let name = source
            .file_name()
            .map_or(String::new(), |n| n.to_string_lossy().into_owned());
        problems.extend(found.into_iter().map(|p| format!("{name}: {p}")));
    }
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "SESSION IMPORT CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "SESSION IMPORT CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
