// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser page-load`: page loads of real sites, recorded once and replayed from this PC, so the
//! network never decides the result (ROADMAP Q.11).

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use thoron_common::pyjson::{self, json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::{Pump, WebSocket};
use thoron_qa::error::{Error, Result};
use thoron_qa::setting::Setting;
use thoron_qa::{files, http, py};

use crate::online_bench::KEEP_RENDERING;
use crate::util;

/// The help of `thoron-qa-browser page-load`.
pub const DOC: &str = r#"Page loads of real sites (ROADMAP Q.11): first contentful paint, largest contentful paint and the load event,
in a real window, for every page of a fixed list, in each browser given.

    record    loads every page once and keeps every response the browser gets (bodies and headers) in an
              archive folder; the only step that uses the network. It says of each page what the site answered,
              its title and its largest paint, and ends with 1 when a page is not one to measure: the site did
              not answer 200, or answered something else first (a replay gives the first answer), nothing
              large was painted, or the title is a bot check's. A request the recording browser blocks is not
              in the archive, so a replay refuses it: record with --setting <file> to change that browser
              (Thoron adblock off, for one), or with another browser
    run       loads every page --runs times in each browser: a cold load (cache and cookies cleared first) and
              then a repeat visit; every request is answered from the archive and a request the archive does
              not hold is refused, so the network is never used. With --online the live sites are loaded instead
              (the browser's own cache then works for the repeat visit, and the network decides part of the time).
              A load whose page was hidden at any moment (the window minimised, the screen locked) is a failed
              load and is said so: a hidden page paints nothing.
              A load that did not report a paint is not counted as one of 0 ms: the page's median is of the loads
              that did, and a page without any is left out of the browser's median and shown as - in the report.
              A replayed page whose title is a bot check's, or not the title it had when recorded, is not
              measured either, and that is said.
              A setting under test (ROADMAP Q.12): --setting <label>=<file> starts the browser of that label
              with the switches of a file of tools/qa/settings and its preferences written into the new
              profile first. Give the same program twice, under two labels, to load the pages with and
              without it in one run; the result and the report name the setting of each browser, and the
              release gate refuses a run whose first browser has one
    compare   the release gate's rule for two runs of one's own: exit 1 when the new run's median largest
              contentful paint of cold loads is more than --limit percent slower than the previous run's, both
              taken over the pages the previous run measured, or when the new run did not measure one of them,
              or when the two browsers compared were not measured with the same setting under test. A
              release is held to it after it is out, by thoron-release follow-up record --page-load <run.json>,
              against the run of the release before in docs/perf/page-load-baseline.json. That run is read by
              its first browser, so give the release's own browser first

The answers are given through the browser's DevTools (the Fetch domain of the browser itself, so every frame
and worker is covered); they never pass through the HTTP cache, so a repeat visit in a replayed run measures
the browser's memory caches only. Every browser runs the same way, so the numbers compare.

An archive holds other sites' pages: keep it out of the repository. Run nothing else on the PC meanwhile.
    thoron-qa-browser page-load record --browser <exe> --sites tools/qa/page_load_sites.txt --archive <dir>
        --work <scratch dir>
    thoron-qa-browser page-load run --browser Thoron=<exe> --browser Chrome=<exe> --sites <file>
        --archive <dir> --work <scratch dir> [--runs 10] [--online] [--json <file>] [--report <file.md>]
        [--setting <label>=tools/qa/settings/<name>.json]
    thoron-qa-browser page-load compare --new <run.json> --previous <run.json> [--browser <label>] [--limit 5]
"#;

/// What the page keeps of its paints, set up before any of the page's own scripts runs.
pub const OBSERVER: &str = "(() => { const r = window.__thoronLoad = {fcp: 0, lcp: 0, hidden: \
document.visibilityState !== 'visible'}; document.addEventListener('visibilitychange', () => { if \
(document.visibilityState !== 'visible') r.hidden = true; }, true); try { new PerformanceObserver(\
(l) => { for (const e of l.getEntries()) { if (e.name === 'first-contentful-paint') r.fcp = e.startTime; } })\
.observe({type: 'paint', buffered: true}); new PerformanceObserver((l) => { const es = l.getEntries(); if (es.length) \
r.lcp = es[es.length - 1].startTime; }).observe({type: 'largest-contentful-paint', buffered: true}); } catch (e) {} })()";

/// What a recorded page says of itself, as JSON text: its title and the status of its document.
pub const PAGE: &str = "(() => { const n = performance.getEntriesByType('navigation')[0]; return JSON.stringify(\
{title: document.title, status: (n && n.responseStatus) || 0}); })()";

/// Words in the title of a page that asks whether the visitor is a person, lower case.
pub const BOT_CHECK_TITLES: [&str; 11] = [
    "just a moment",
    "attention required",
    "access denied",
    "prove your humanity",
    "are you a robot",
    "robot check",
    "captcha",
    "verify you are human",
    "confirm you are human",
    "are you human",
    "pardon our interruption",
];

/// The words of a bot check in a title, when it has some.
fn bot_check(title: &str) -> Option<&'static str> {
    let lower = title.to_lowercase();
    BOT_CHECK_TITLES.iter().find(|words| lower.contains(**words)).copied()
}

/// Why a recorded page is not the page a person gets, so its load says nothing about the browser: the site did
/// not answer 200, or answered the page's address with something else first (`first`: a challenge that the
/// browser passed while recording, and the answer a replay gives), the page painted nothing large, or its title
/// is a bot check's. Empty: nothing against it.
pub fn weak_page(first: Option<i64>, status: i64, lcp: f64, title: &str) -> Vec<String> {
    let mut why = Vec::new();
    if status != 200 {
        why.push(format!("the site answered {status}, not 200"));
    } else if let Some(first) = first.filter(|s| *s != 200 && !(300..400).contains(s)) {
        why.push(format!(
            "the site first answered {first} and then the page: a replay gives the first answer"
        ));
    }
    if lcp <= 0.0 {
        why.push("it reported no largest contentful paint".into());
    }
    if let Some(words) = bot_check(title) {
        why.push(format!("its title says \"{words}\""));
    }
    why
}

/// Why the page a replay shows is not the recorded one: its title is a bot check's, or not the title the page
/// had when it was recorded (`recorded`; None: the archive does not say). None: nothing against it.
pub fn other_page(recorded: Option<&str>, shown: &str) -> Option<String> {
    if let Some(words) = bot_check(shown) {
        return Some(format!("its title says \"{words}\""));
    }
    match recorded {
        Some(recorded) if recorded != shown => Some(format!(
            "its title is \"{shown}\", the recorded page's was \"{recorded}\""
        )),
        _ => None,
    }
}

/// What a load measured, as JSON text: the two paints and the end of the load event, in milliseconds.
pub const READ: &str = "(() => { const r = window.__thoronLoad || {}; const n = performance.getEntriesByType(\
'navigation')[0]; return JSON.stringify({fcp: r.fcp || 0, lcp: r.lcp || 0, load: n ? n.loadEventEnd : 0, hidden: (r.hidden || \
document.visibilityState !== 'visible') ? 1 : 0}); })()";

/// The metrics, in the order the reports give them.
pub const METRICS: [&str; 3] = ["fcp", "lcp", "load"];

/// The headers that describe the bytes on the wire: the archive keeps the decoded body, so they are left out.
const WIRE_HEADERS: [&str; 3] = ["content-encoding", "content-length", "transfer-encoding"];

/// The longest a load may take.
const LOAD_SECONDS: f64 = 60.0;

/// One response the browser got.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub method: String,
    pub url: String,
    pub status: i64,
    pub headers: Vec<(String, String)>,
    /// The file of its body in the archive (None: no body, such as a redirect).
    pub body: Option<String>,
}

/// The recorded responses of the pages: `index.json` and one file per body, and in `pages.json` the title
/// each page had.
pub struct Archive {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    /// The title of each recorded page, by its address: what a replay of it has to show.
    pub titles: BTreeMap<String, String>,
    /// The setting under test of the recording browser (`page-load record --setting`), kept in `pages.json`.
    pub setting: Option<Value>,
    by_key: HashMap<(String, String), usize>,
    by_plain: HashMap<(String, String), usize>,
}

/// An address without its fragment.
pub fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// An address without its query and fragment: what a page that adds a time or a random number to a request
/// (`?t=1734...`) is still matched by.
pub fn plain(url: &str) -> &str {
    without_fragment(url).split('?').next().unwrap_or(url)
}

/// The headers worth keeping: every one but those of the bytes on the wire.
pub fn kept_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(name, _)| !WIRE_HEADERS.contains(&name.to_ascii_lowercase().as_str()))
        .cloned()
        .collect()
}

impl Archive {
    /// A new archive for `page-load record`, which keeps the recording browser's setting under test.
    pub fn recorded_with(dir: &Path, setting: &Setting) -> Archive {
        Archive {
            setting: setting.record(),
            ..Archive::new(dir)
        }
    }

    pub fn new(dir: &Path) -> Archive {
        Archive {
            dir: dir.to_path_buf(),
            entries: Vec::new(),
            titles: BTreeMap::new(),
            setting: None,
            by_key: HashMap::new(),
            by_plain: HashMap::new(),
        }
    }

    /// The archive in `dir`; [`Error::Runtime`] when it has none.
    pub fn load(dir: &Path) -> Result<Archive> {
        let index = dir.join("index.json");
        let text = std::fs::read_to_string(&index)
            .map_err(|e| Error::Runtime(format!("{}: no archive here ({e})", index.display())))?;
        let value = pyjson::loads(&text).map_err(|e| Error::Runtime(format!("{}: {e}", index.display())))?;
        let mut archive = Archive::new(dir);
        for item in value.as_list().unwrap_or_default() {
            let text_of = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            let headers = item
                .get("headers")
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_list()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
                })
                .collect();
            archive.push(Entry {
                method: text_of("method"),
                url: text_of("url"),
                status: item.get("status").and_then(number).unwrap_or(0.0) as i64,
                headers,
                body: item.get("body").and_then(Value::as_str).map(str::to_string),
            });
        }
        // an archive made before titles were kept has no such file
        if let Ok(text) = std::fs::read_to_string(dir.join("pages.json")) {
            let pages = pyjson::loads(&text)
                .map_err(|e| Error::Runtime(format!("{}: {e}", dir.join("pages.json").display())))?;
            for (url, title) in pages.as_map().unwrap_or_default().iter() {
                if let Some(title) = title.as_str() {
                    archive.titles.insert(url.to_string(), title.to_string());
                }
            }
            archive.setting = pages.get("setting").filter(|s| s.is_object()).cloned();
        }
        Ok(archive)
    }

    fn push(&mut self, entry: Entry) {
        let at = self.entries.len();
        let key = (entry.method.clone(), without_fragment(&entry.url).to_string());
        self.by_key.entry(key).or_insert(at);
        self.by_plain
            .entry((entry.method.clone(), plain(&entry.url).to_string()))
            .or_insert(at);
        self.entries.push(entry);
    }

    /// Keeps a response; its body goes to a file of its own. The first response of an address is the one a
    /// replay gives.
    pub fn add(
        &mut self,
        method: &str,
        url: &str,
        status: i64,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<()> {
        let body = match body {
            Some(data) => {
                let name = format!("{}.bin", self.entries.len());
                std::fs::create_dir_all(self.dir.join("bodies"))?;
                std::fs::write(self.dir.join("bodies").join(&name), data)?;
                Some(name)
            }
            None => None,
        };
        self.push(Entry {
            method: method.to_string(),
            url: url.to_string(),
            status,
            headers: kept_headers(headers),
            body,
        });
        Ok(())
    }

    /// The response for a request: the same address, else the same address without its query.
    pub fn find(&self, method: &str, url: &str) -> Option<&Entry> {
        let exact = (method.to_string(), without_fragment(url).to_string());
        let loose = (method.to_string(), plain(url).to_string());
        self.by_key
            .get(&exact)
            .or_else(|| self.by_plain.get(&loose))
            .map(|at| &self.entries[*at])
    }

    /// What the site first answered a page's address with: the answer a replay gives.
    pub fn first_status(&self, url: &str) -> Option<i64> {
        self.find("GET", url).map(|entry| entry.status)
    }

    /// The body of a response.
    pub fn body(&self, entry: &Entry) -> Result<Vec<u8>> {
        match &entry.body {
            Some(name) => Ok(std::fs::read(self.dir.join("bodies").join(name))?),
            None => Ok(Vec::new()),
        }
    }

    /// Writes `index.json` and `pages.json`.
    pub fn save(&self) -> Result<()> {
        let items: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let headers: Vec<Value> = e.headers.iter().map(|(n, v)| json!([n, v])).collect();
                let mut item = Map::new();
                item.insert("method".into(), json!(e.method));
                item.insert("url".into(), json!(e.url));
                item.insert("status".into(), json!(e.status));
                item.insert("headers".into(), Value::List(headers));
                item.insert("body".into(), e.body.as_ref().map(|b| json!(b)).unwrap_or(Value::Null));
                Value::Map(item)
            })
            .collect();
        std::fs::create_dir_all(&self.dir)?;
        files::write_text(
            &self.dir.join("index.json"),
            &format!("{}\n", py::dumps_indent(&Value::List(items), 1)),
        )?;
        let mut pages = Map::new();
        for (url, title) in &self.titles {
            pages.insert(url.as_str().into(), json!(title));
        }
        if let Some(setting) = &self.setting {
            pages.insert("setting".into(), setting.clone());
        }
        files::write_text(
            &self.dir.join("pages.json"),
            &format!("{}\n", py::dumps_indent(&Value::Map(pages), 1)),
        )?;
        Ok(())
    }
}

/// A number of a JSON value.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(text) => text.parse().ok(),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// The pages of a list: one address per line; empty lines and lines that start with # are left out.
pub fn read_sites(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// The headers DevTools gives (`[{name, value}]`) as pairs.
fn header_pairs(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(|h| {
            Some((
                h.get("name")?.as_str()?.to_string(),
                h.get("value")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// Recording or replaying.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Record,
    Replay,
}

/// Answers every request the browser holds, until `stop` is set: a recording keeps the response and lets it
/// go on; a replay gives the archive's response or refuses the request (counted in `missing`).
fn serve(
    mut pump: Pump,
    mode: Mode,
    archive: Arc<Mutex<Archive>>,
    stop: Arc<AtomicBool>,
    missing: Arc<AtomicUsize>,
) -> Result<()> {
    let stage = if mode == Mode::Record { "Response" } else { "Request" };
    pump.call(
        "Fetch.enable",
        json!({"patterns": [{"urlPattern": "*", "requestStage": stage}]}),
        10.0,
    )?;
    while !stop.load(Ordering::SeqCst) {
        if !pump.pump_some(0.05)? {
            break;
        }
        let events: Vec<Value> = std::mem::take(&mut pump.events);
        for event in events {
            if event.get("method").and_then(Value::as_str) != Some("Fetch.requestPaused") {
                continue;
            }
            let params = event.get("params").cloned().unwrap_or(Value::Null);
            let id = params
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let request = params.get("request").cloned().unwrap_or(Value::Null);
            let url = request.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let method = request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_string();
            let answer = match mode {
                Mode::Record => record_one(&mut pump, &params, &id, &method, &url, &archive),
                Mode::Replay => replay_one(&mut pump, &id, &method, &url, &archive, &missing),
            };
            // a request the page gave up on meanwhile has no one to answer: that is no failure
            if let Err(Error::Runtime(text)) = &answer {
                if !text.contains("Invalid InterceptionId") && !text.contains("no answer") {
                    eprintln!("page-load: {url}: {text}");
                }
            }
        }
    }
    pump.close();
    Ok(())
}

fn record_one(
    pump: &mut Pump,
    params: &Value,
    id: &str,
    method: &str,
    url: &str,
    archive: &Mutex<Archive>,
) -> Result<()> {
    if let Some(status) = params.get("responseStatusCode").and_then(number) {
        let headers = header_pairs(params.get("responseHeaders"));
        let status = status as i64;
        let body = if (300..400).contains(&status) || status == 204 {
            None
        } else {
            let got = pump.call("Fetch.getResponseBody", json!({"requestId": id}), 30.0);
            Some(match got {
                Ok(reply) => {
                    let text = reply.get("body").and_then(Value::as_str).unwrap_or("");
                    if reply.get("base64Encoded") == Some(&Value::Bool(true)) {
                        base64::engine::general_purpose::STANDARD
                            .decode(text)
                            .unwrap_or_default()
                    } else {
                        text.as_bytes().to_vec()
                    }
                }
                Err(_) => Vec::new(),
            })
        };
        if url.starts_with("http") {
            archive
                .lock()
                .map_err(|_| Error::Runtime("the archive is broken".into()))?
                .add(method, url, status, &headers, body.as_deref())?;
        }
    }
    pump.call("Fetch.continueRequest", json!({"requestId": id}), 10.0)?;
    Ok(())
}

fn replay_one(
    pump: &mut Pump,
    id: &str,
    method: &str,
    url: &str,
    archive: &Mutex<Archive>,
    missing: &AtomicUsize,
) -> Result<()> {
    let found = {
        let archive = archive
            .lock()
            .map_err(|_| Error::Runtime("the archive is broken".into()))?;
        archive
            .find(method, url)
            .cloned()
            .map(|e| archive.body(&e).map(|body| (e, body)))
    };
    match found {
        Some(Ok((entry, body))) => {
            let headers: Vec<Value> = entry
                .headers
                .iter()
                .map(|(n, v)| json!({"name": n, "value": v}))
                .collect();
            let mut params = Map::new();
            params.insert("requestId".into(), json!(id));
            params.insert("responseCode".into(), json!(entry.status));
            params.insert("responseHeaders".into(), Value::List(headers));
            if !body.is_empty() {
                params.insert(
                    "body".into(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&body)),
                );
            }
            match pump.call("Fetch.fulfillRequest", Value::Map(params), 10.0) {
                // an answer the browser does not take (a status it does not know): the request is refused like
                // one the recording lacks, and not left waiting for ever
                Err(Error::Runtime(text)) if text.contains("Invalid http status") => refuse(pump, id, missing)?,
                other => {
                    other?;
                }
            }
        }
        Some(Err(e)) => return Err(e),
        None => refuse(pump, id, missing)?,
    }
    Ok(())
}

/// Refuses a request a replay has no answer for, and counts it.
fn refuse(pump: &mut Pump, id: &str, missing: &AtomicUsize) -> Result<()> {
    missing.fetch_add(1, Ordering::SeqCst);
    pump.call(
        "Fetch.failRequest",
        json!({"requestId": id, "errorReason": "ConnectionRefused"}),
        10.0,
    )?;
    Ok(())
}

/// What one load measured, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub fcp: f64,
    pub lcp: f64,
    pub load: f64,
    /// The page was not visible at some moment of the load (its window was minimised or the screen was locked):
    /// a hidden page paints nothing, so it reports no paint.
    pub hidden: bool,
}

impl Load {
    pub fn get(&self, metric: &str) -> f64 {
        match metric {
            "fcp" => self.fcp,
            "lcp" => self.lcp,
            _ => self.load,
        }
    }
}

/// The measurement a page gave (`READ`'s JSON text).
pub fn load_of(text: &str) -> Option<Load> {
    let value = pyjson::loads(text).ok()?;
    let get = |key: &str| value.get(key).and_then(number).unwrap_or(0.0);
    Some(Load {
        fcp: get("fcp"),
        lcp: get("lcp"),
        load: get("load"),
        hidden: get("hidden") > 0.0,
    })
}

/// The origin of an address (`https://example.com`), when it is one of the web's.
pub fn origin_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if host.is_empty() {
        return None;
    }
    Some(&url[..url.len() - rest.len() + host.len()])
}

/// Loads `url` in the tab and waits for its load event and two quiet seconds after it (a late largest paint is
/// still counted). `cold`: a first visit, so the cache, the cookies and what the site kept in the browser (its
/// local storage, databases and service workers) are cleared first. Without the last, a later load of a page
/// that keeps its scripts there asks for other things than the recording holds.
fn load_page(ws: &mut WebSocket, url: &str, cold: bool) -> Result<Load> {
    // the tab still shows the load before: for a later run, this page where its redirects ended
    let shown = util::evaluate(ws, "location.origin")
        .ok()
        .and_then(|v| util::result_value(&v).ok())
        .and_then(|v| v.as_str().map(str::to_string));
    ws.call("Page.navigate", json!({"url": "about:blank"}))?;
    if cold {
        ws.call("Network.clearBrowserCache", json!({}))?;
        ws.call("Network.clearBrowserCookies", json!({}))?;
        let mut origins = vec![origin_of(url)];
        origins.push(shown.as_deref().and_then(origin_of).filter(|o| Some(*o) != origins[0]));
        for origin in origins.into_iter().flatten() {
            ws.call(
                "Storage.clearDataForOrigin",
                json!({"origin": origin, "storageTypes": "all"}),
            )?;
        }
    }
    py::sleep(0.5);
    ws.call("Page.navigate", json!({"url": url}))?;
    let end = py::monotonic() + LOAD_SECONDS;
    let mut loaded_at = None;
    while py::monotonic() < end {
        py::sleep(0.25);
        let got = util::evaluate(ws, READ);
        let Some(load) = got
            .ok()
            .and_then(|v| util::result_value(&v).ok())
            .and_then(|v| v.as_str().and_then(load_of))
        else {
            continue;
        };
        if load.load > 0.0 {
            let at = *loaded_at.get_or_insert_with(py::monotonic);
            if py::monotonic() - at >= 2.0 {
                return match not_shown(url, &load) {
                    Some(why) => Err(Error::Runtime(why)),
                    None => Ok(load),
                };
            }
        }
    }
    Err(Error::Runtime(format!(
        "{url} did not finish loading in {LOAD_SECONDS} seconds"
    )))
}

/// Why a finished load is no measurement: the page was hidden while it loaded. Chromium paints nothing for a
/// hidden page, so its paints would be missing for a reason that has nothing to do with the browser's speed.
pub fn not_shown(url: &str, load: &Load) -> Option<String> {
    load.hidden.then(|| {
        format!(
            "{url} was hidden while it loaded (its window was minimised or the screen was locked): a hidden page \
             reports no paint, so this load is not counted"
        )
    })
}

/// The title of the page in the tab and the status its document came with (0: not said).
fn page_said(ws: &mut WebSocket) -> (String, i64) {
    let page = util::evaluate(ws, PAGE)
        .ok()
        .and_then(|v| util::result_value(&v).ok())
        .and_then(|v| v.as_str().and_then(|text| pyjson::loads(text).ok()));
    let title = page
        .as_ref()
        .and_then(|p| p.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status = page
        .as_ref()
        .and_then(|p| p.get("status"))
        .and_then(number)
        .unwrap_or(0.0) as i64;
    (title, status)
}

/// The browser's own DevTools connection (not a tab's): its Fetch domain sees every frame's and worker's requests.
fn browser_connection(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    WebSocket::of_value(version.get("webSocketDebuggerUrl").unwrap_or(&Value::Null), 30.0)
}

/// A browser started for the loads, with a throwaway profile, and what answers its requests.
/// The command line of a browser of a page-load run, before its setting.
fn browser_args(browser: &Path, profile: &Path) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-extensions".into(),
    ];
    args.extend(KEEP_RENDERING.iter().map(|s| s.to_string()));
    args.extend([
        "--window-position=40,40".into(),
        "--window-size=1280,900".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

/// What stops a browser of a run before anything starts: a flags file it would read
/// ([`thoron_qa::setting::refuse_flags_files`]), or a setting that would give it a switch twice.
pub fn check_browser(browser: &Path, setting: &Setting) -> Result<()> {
    thoron_qa::setting::refuse_flags_files(browser)?;
    setting.args(&browser_args(browser, Path::new("profile"))).map(|_| ())
}

fn with_browser<T>(
    browser: &Path,
    work: &Path,
    setting: &Setting,
    mode: Option<(Mode, Arc<Mutex<Archive>>)>,
    missing: Arc<AtomicUsize>,
    body: impl FnOnce(&mut WebSocket) -> Result<T>,
) -> Result<T> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("page-load-", work)?;
    let args = setting
        .write_prefs(&profile, "Default")
        .and_then(|()| setting.args(&browser_args(browser, &profile)));
    let args = match args {
        Ok(args) => args,
        Err(e) => {
            files::rmtree(&profile);
            return Err(e);
        }
    };
    let mut proc = util::start(&args)?;
    let mut port = None;
    let result = (|| -> Result<T> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let stop = Arc::new(AtomicBool::new(false));
        let server = match mode {
            Some((mode, archive)) => {
                let pump = browser_connection(found)?.into_pump()?;
                let (stop, missing) = (stop.clone(), missing.clone());
                Some(std::thread::spawn(move || serve(pump, mode, archive, stop, missing)))
            }
            None => None,
        };
        // the serving thread has to have asked for the requests before the first load
        py::sleep(1.0);
        let mut ws = util::first_page(found)?;
        ws.call("Page.enable", json!({}))?;
        ws.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": OBSERVER}))?;
        let out = body(&mut ws);
        ws.close();
        stop.store(true, Ordering::SeqCst);
        if let Some(server) = server {
            let _ = server.join();
        }
        out
    })();
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    result
}

/// The command line of `record`.
pub struct RecordOptions {
    pub browser: PathBuf,
    pub sites: Vec<String>,
    pub archive: PathBuf,
    pub work: PathBuf,
    /// A setting under test for the recording browser (Thoron adblock off keeps the trackers' answers too).
    pub setting: Setting,
}

/// `record`: every page loaded once, every response kept.
pub fn record(a: &RecordOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = check_browser(&a.browser, &a.setting) {
        return util::complain(err, &e);
    }
    let archive = Arc::new(Mutex::new(Archive::recorded_with(&a.archive, &a.setting)));
    let missing = Arc::new(AtomicUsize::new(0));
    let done = with_browser(
        &a.browser,
        &a.work,
        &a.setting,
        Some((Mode::Record, archive.clone())),
        missing,
        |ws| {
            let mut weak = 0;
            for url in &a.sites {
                match load_page(ws, url, true) {
                    Ok(load) => {
                        let (title, status) = page_said(ws);
                        let first = match archive.lock() {
                            Ok(mut kept) => {
                                kept.titles.insert(url.clone(), title.clone());
                                kept.first_status(url)
                            }
                            Err(_) => None,
                        };
                        let _ = writeln!(
                            out,
                            "recorded {url}: status {status}, largest contentful paint {:.0} ms, \"{title}\"",
                            load.lcp
                        );
                        let why = weak_page(first, status, load.lcp, &title);
                        if !why.is_empty() {
                            weak += 1;
                            let _ = writeln!(err, "not a page to measure: {url}: {}", why.join("; "));
                        }
                    }
                    Err(Error::Runtime(text)) => {
                        weak += 1;
                        let _ = writeln!(err, "{text}");
                    }
                    Err(e) => return Err(e),
                }
                let _ = out.flush();
            }
            Ok(weak)
        },
    );
    let weak = match done {
        Ok(weak) => weak,
        Err(e) => return util::complain(err, &e),
    };
    let archive = match archive.lock() {
        Ok(archive) => archive,
        Err(_) => return util::complain(err, &Error::Runtime("the archive is broken".into())),
    };
    if let Err(e) = archive.save() {
        return util::complain(err, &e);
    }
    let _ = writeln!(
        out,
        "page-load: {} responses of {} pages in {}",
        archive.entries.len(),
        a.sites.len(),
        a.archive.display()
    );
    if weak > 0 {
        let _ = writeln!(
            err,
            "page-load: {weak} page(s) are not pages to measure (above): take them out of the list or put others \
             in their place, and record again"
        );
        return 1;
    }
    0
}

/// The command line of `run`.
pub struct RunOptions {
    /// (label, program), in the order given.
    pub browsers: Vec<(String, PathBuf)>,
    pub sites: Vec<String>,
    pub archive: Option<PathBuf>,
    pub work: PathBuf,
    pub runs: usize,
    pub json: Option<PathBuf>,
    pub report: Option<PathBuf>,
    /// (label, setting under test) of the browsers that have one.
    pub settings: Vec<(String, Setting)>,
}

/// The medians of loads, by metric. A paint or a load event that a load did not report comes as 0: that is no
/// measurement, so it is left out, and a metric that no load reported is not in the result.
pub fn medians(loads: &[Load]) -> Map {
    let mut m = Map::new();
    for metric in METRICS {
        let values: Vec<f64> = loads.iter().map(|l| l.get(metric)).filter(|v| *v > 0.0).collect();
        if !values.is_empty() {
            m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
        }
    }
    m
}

/// The summary of a browser: for each kind of load and metric, the median over the pages of their medians. A
/// page that did not report the metric is not among them.
pub fn summary(sites: &Map) -> Map {
    let mut out = Map::new();
    for kind in ["cold", "warm"] {
        let mut m = Map::new();
        for metric in METRICS {
            let values: Vec<f64> = sites
                .iter()
                .filter_map(|(_, site)| site.get(kind)?.get(metric).and_then(number))
                .filter(|v| *v > 0.0)
                .collect();
            if !values.is_empty() {
                m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
            }
        }
        out.insert(kind.into(), Value::Map(m));
    }
    out
}

/// One browser of a run, as the result keeps it: the build that was measured, the summary of its pages, the
/// requests the recording lacked, and every page.
pub fn browser_entry(build: &str, sites: Map, missing: usize) -> Map {
    let mut b = Map::new();
    b.insert("version".into(), json!(build));
    b.insert("summary".into(), Value::Map(summary(&sites)));
    b.insert("missing_responses".into(), json!(missing));
    b.insert("sites".into(), Value::Map(sites));
    b
}

/// The result of a run: how it was made, and its browsers in the order they were given. The first one is the
/// browser a release's follow-up reads, so the release's own browser goes first.
pub fn results_of(replayed: bool, runs: usize, pages: usize, browsers: Map) -> Value {
    let mut results = Map::new();
    results.insert("mode".into(), json!(if replayed { "replay" } else { "online" }));
    results.insert("runs".into(), json!(runs));
    results.insert("pages".into(), json!(pages));
    results.insert("browsers".into(), Value::Map(browsers));
    Value::Map(results)
}

/// `run`: every page --runs times, cold and then again, in each browser.
pub fn run(a: &RunOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let base = Setting::default();
    let setting_of = |label: &str| a.settings.iter().find(|(l, _)| l == label).map_or(&base, |(_, s)| s);
    for (label, program) in &a.browsers {
        if let Err(e) = check_browser(program, setting_of(label)) {
            let _ = writeln!(err, "{label}:");
            return util::complain(err, &e);
        }
    }
    let archive = match &a.archive {
        Some(dir) => match Archive::load(dir) {
            Ok(archive) => {
                if let Some(record) = &archive.setting {
                    let _ = writeln!(
                        out,
                        "the archive was recorded with the setting under test {}",
                        Setting::of_record(record).said()
                    );
                }
                Some(Arc::new(Mutex::new(archive)))
            }
            Err(e) => return util::complain(err, &e),
        },
        None => None,
    };
    let mut browsers = Map::new();
    for (label, program) in &a.browsers {
        let missing = Arc::new(AtomicUsize::new(0));
        let mode = archive.as_ref().map(|archive| (Mode::Replay, archive.clone()));
        let setting = setting_of(label);
        let measured = with_browser(program, &a.work, setting, mode, missing.clone(), |ws| {
            let mut sites = Map::new();
            for url in &a.sites {
                let (mut cold, mut warm, mut failed) = (Vec::new(), Vec::new(), 0);
                // a replay has to show the recorded page: looked at once, after the first load
                let mut look = archive.is_some();
                let mut other = None;
                'loads: for _ in 0..a.runs {
                    for (is_cold, into) in [(true, &mut cold), (false, &mut warm)] {
                        match load_page(ws, url, is_cold) {
                            Ok(load) => {
                                if look {
                                    look = false;
                                    let recorded = archive
                                        .as_ref()
                                        .and_then(|kept| kept.lock().ok())
                                        .and_then(|kept| kept.titles.get(url).cloned());
                                    other = other_page(recorded.as_deref(), &page_said(ws).0);
                                    if other.is_some() {
                                        break 'loads;
                                    }
                                }
                                into.push(load)
                            }
                            Err(Error::Runtime(text)) => {
                                failed += 1;
                                let _ = writeln!(err, "{label}: {text}");
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                let mut site = Map::new();
                if let Some(why) = &other {
                    let _ = writeln!(err, "{label}: {url}: the replay shows another page: {why}");
                    site.insert("other_page".into(), json!(why));
                } else {
                    if !cold.is_empty() {
                        site.insert("cold".into(), Value::Map(medians(&cold)));
                    }
                    if !warm.is_empty() {
                        site.insert("warm".into(), Value::Map(medians(&warm)));
                    }
                }
                site.insert("failed".into(), json!(failed));
                match site.get("cold").and_then(|c| c.get("lcp")).and_then(number) {
                    Some(lcp) => {
                        let _ = writeln!(out, "{label}: {url}: cold LCP {lcp} ms");
                    }
                    None if other.is_some() => {
                        let _ = writeln!(out, "{label}: {url}: not measured, the replay shows another page");
                    }
                    None => {
                        let _ = writeln!(out, "{label}: {url}: no cold LCP reported");
                    }
                }
                let _ = out.flush();
                sites.insert(url.as_str().into(), Value::Map(site));
            }
            Ok(sites)
        });
        let sites = match measured {
            Ok(sites) => sites,
            Err(e) => return util::complain(err, &e),
        };
        // the build that was measured, read from the browser itself (as thoron-qa bench does): the follow-up of a
        // release takes a run only for the build it names
        let build = thoron_qa::bench::build_of(program);
        let mut entry = browser_entry(&build, sites, missing.load(Ordering::SeqCst));
        if let Some(record) = setting.record() {
            entry.insert("setting".into(), record);
        }
        browsers.insert(label.as_str().into(), Value::Map(entry));
    }
    let results = results_of(a.archive.is_some(), a.runs, a.sites.len(), browsers);
    if let Some(path) = &a.json {
        if let Err(e) = files::write_text(path, &format!("{}\n", py::dumps_indent(&results, 1))) {
            return util::complain(err, &e.into());
        }
    }
    let report = report_of(&results);
    if let Some(path) = &a.report {
        if let Err(e) = files::write_text(path, &report) {
            return util::complain(err, &e.into());
        }
    }
    let _ = write!(out, "{report}");
    0
}

/// The Markdown report of a run: one row per browser, then the cold largest contentful paint of every page.
pub fn report_of(results: &Value) -> String {
    let mode = results.get("mode").and_then(Value::as_str).unwrap_or("");
    let runs = results.get("runs").and_then(number).unwrap_or(0.0);
    let pages = results.get("pages").and_then(number).unwrap_or(0.0);
    let browsers = results.get("browsers").and_then(Value::as_map).unwrap_or_default();
    let mut text = format!(
        "Page loads ({mode}), {pages} pages, {runs} runs each; medians in milliseconds, lower is better. A page that \
         did not report a paint is not in that paint's median.\n\n\
         | Browser | Cold FCP | Cold LCP | Cold load | Repeat FCP | Repeat LCP | Repeat load | Pages with a cold LCP \
         | Missing responses |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|---:|\n"
    );
    let cold_lcp_of = |b: &Value, url: &str| {
        b.get("sites")
            .and_then(|sites| sites.get(url))
            .and_then(|site| site.get("cold"))
            .and_then(|cold| cold.get("lcp"))
            .and_then(number)
            .filter(|lcp| *lcp > 0.0)
    };
    // every page of the run, in the order of the first browser that has it
    let mut urls: Vec<String> = Vec::new();
    for (_, b) in browsers.iter() {
        for (url, _) in b.get("sites").and_then(Value::as_map).unwrap_or_default().iter() {
            let url = url.to_string_lossy();
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    for (label, b) in browsers.iter() {
        let cell = |kind: &str, metric: &str| {
            b.get("summary")
                .and_then(|s| s.get(kind))
                .and_then(|k| k.get(metric))
                .and_then(number)
                .map(|v| format!("{v:.0}"))
                .unwrap_or_else(|| "-".into())
        };
        let missing = b.get("missing_responses").and_then(number).unwrap_or(0.0);
        let measured = urls.iter().filter(|url| cold_lcp_of(b, url).is_some()).count();
        text.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {measured} of {} | {missing} |\n",
            label.to_string_lossy(),
            cell("cold", "fcp"),
            cell("cold", "lcp"),
            cell("cold", "load"),
            cell("warm", "fcp"),
            cell("warm", "lcp"),
            cell("warm", "load"),
            urls.len(),
        ));
    }
    for (label, b) in browsers.iter() {
        if let Some(setting) = b.get("setting") {
            let said = Setting::of_record(setting).said();
            text.push_str(&format!(
                "\n{} ran with the setting under test {said}.\n",
                label.to_string_lossy()
            ));
        }
    }
    if urls.is_empty() {
        return text;
    }
    text.push_str("\nCold largest contentful paint of each page, in milliseconds (-: none reported).\n\n| Page |");
    for (label, _) in browsers.iter() {
        text.push_str(&format!(" {} |", label.to_string_lossy()));
    }
    text.push_str("\n|---|");
    text.push_str(&"---:|".repeat(browsers.len()));
    text.push('\n');
    for url in &urls {
        text.push_str(&format!("| {url} |"));
        for (_, b) in browsers.iter() {
            match cold_lcp_of(b, url) {
                Some(lcp) => text.push_str(&format!(" {lcp:.0} |")),
                None => text.push_str(" - |"),
            }
        }
        text.push('\n');
    }
    text
}

// The 5 % rule itself is the release gate's (ROADMAP Q.11): `compare` here is its command line for two runs.
pub use thoron_release::page_load_gate::{cold_lcp, compare};
