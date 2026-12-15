// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser page-load`: page loads of real sites, recorded once and replayed from this PC, so the
//! network never decides the result (ROADMAP Q.11).

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use thoron_common::pyjson::{self, json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::{Pump, WebSocket};
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, http, py};

use crate::online_bench::KEEP_RENDERING;
use crate::util;

/// The help of `thoron-qa-browser page-load`.
pub const DOC: &str = r#"Page loads of real sites (ROADMAP Q.11): first contentful paint, largest contentful paint and the load event,
in a real window, for every page of a fixed list, in each browser given.

    record    loads every page once and keeps every response the browser gets (bodies and headers) in an
              archive folder; the only step that uses the network
    run       loads every page --runs times in each browser: a cold load (cache and cookies cleared first) and
              then a repeat visit; every request is answered from the archive and a request the archive does
              not hold is refused, so the network is never used. With --online the live sites are loaded instead
              (the browser's own cache then works for the repeat visit, and the network decides part of the time)
    compare   the release gate: exit 1 when the new run's median largest contentful paint of cold loads is more
              than --limit percent slower than the previous run's

The answers are given through the browser's DevTools (the Fetch domain of the browser itself, so every frame
and worker is covered); they never pass through the HTTP cache, so a repeat visit in a replayed run measures
the browser's memory caches only. Every browser runs the same way, so the numbers compare.

An archive holds other sites' pages: keep it out of the repository. Run nothing else on the PC meanwhile.
    thoron-qa-browser page-load record --browser <exe> --sites tools/qa/page_load_sites.txt --archive <dir>
        --work <scratch dir>
    thoron-qa-browser page-load run --browser Thoron=<exe> --browser Chrome=<exe> --sites <file>
        --archive <dir> --work <scratch dir> [--runs 10] [--online] [--json <file>] [--report <file.md>]
    thoron-qa-browser page-load compare --new <run.json> --previous <run.json> [--browser <label>] [--limit 5]
"#;

/// What the page keeps of its paints, set up before any of the page's own scripts runs.
pub const OBSERVER: &str = "(() => { const r = window.__thoronLoad = {fcp: 0, lcp: 0}; try { new PerformanceObserver(\
(l) => { for (const e of l.getEntries()) { if (e.name === 'first-contentful-paint') r.fcp = e.startTime; } })\
.observe({type: 'paint', buffered: true}); new PerformanceObserver((l) => { const es = l.getEntries(); if (es.length) \
r.lcp = es[es.length - 1].startTime; }).observe({type: 'largest-contentful-paint', buffered: true}); } catch (e) {} })()";

/// What a load measured, as JSON text: the two paints and the end of the load event, in milliseconds.
pub const READ: &str = "(() => { const r = window.__thoronLoad || {}; const n = performance.getEntriesByType(\
'navigation')[0]; return JSON.stringify({fcp: r.fcp || 0, lcp: r.lcp || 0, load: n ? n.loadEventEnd : 0}); })()";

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

/// The recorded responses of the pages: `index.json` and one file per body.
pub struct Archive {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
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
    pub fn new(dir: &Path) -> Archive {
        Archive {
            dir: dir.to_path_buf(),
            entries: Vec::new(),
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

    /// The body of a response.
    pub fn body(&self, entry: &Entry) -> Result<Vec<u8>> {
        match &entry.body {
            Some(name) => Ok(std::fs::read(self.dir.join("bodies").join(name))?),
            None => Ok(Vec::new()),
        }
    }

    /// Writes `index.json`.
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
            pump.call("Fetch.fulfillRequest", Value::Map(params), 10.0)?;
        }
        Some(Err(e)) => return Err(e),
        None => {
            missing.fetch_add(1, Ordering::SeqCst);
            pump.call(
                "Fetch.failRequest",
                json!({"requestId": id, "errorReason": "ConnectionRefused"}),
                10.0,
            )?;
        }
    }
    Ok(())
}

/// What one load measured, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub fcp: f64,
    pub lcp: f64,
    pub load: f64,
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
    })
}

/// Loads `url` in the tab and waits for its load event and two quiet seconds after it (a late largest paint is
/// still counted). `cold`: the cache and cookies are cleared first.
fn load_page(ws: &mut WebSocket, url: &str, cold: bool) -> Result<Load> {
    ws.call("Page.navigate", json!({"url": "about:blank"}))?;
    if cold {
        ws.call("Network.clearBrowserCache", json!({}))?;
        ws.call("Network.clearBrowserCookies", json!({}))?;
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
                return Ok(load);
            }
        }
    }
    Err(Error::Runtime(format!(
        "{url} did not finish loading in {LOAD_SECONDS} seconds"
    )))
}

/// The browser's own DevTools connection (not a tab's): its Fetch domain sees every frame's and worker's requests.
fn browser_connection(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    WebSocket::of_value(version.get("webSocketDebuggerUrl").unwrap_or(&Value::Null), 30.0)
}

/// A browser started for the loads, with a throwaway profile, and what answers its requests.
fn with_browser<T>(
    browser: &Path,
    work: &Path,
    mode: Option<(Mode, Arc<Mutex<Archive>>)>,
    missing: Arc<AtomicUsize>,
    body: impl FnOnce(&mut WebSocket) -> Result<T>,
) -> Result<T> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("page-load-", work)?;
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(&profile)),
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
}

/// `record`: every page loaded once, every response kept.
pub fn record(a: &RecordOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let archive = Arc::new(Mutex::new(Archive::new(&a.archive)));
    let missing = Arc::new(AtomicUsize::new(0));
    let done = with_browser(
        &a.browser,
        &a.work,
        Some((Mode::Record, archive.clone())),
        missing,
        |ws| {
            for url in &a.sites {
                match load_page(ws, url, true) {
                    Ok(_) => {
                        let _ = writeln!(out, "recorded {url}");
                    }
                    Err(Error::Runtime(text)) => {
                        let _ = writeln!(err, "{text}");
                    }
                    Err(e) => return Err(e),
                }
                let _ = out.flush();
            }
            Ok(())
        },
    );
    if let Err(e) = done {
        return util::complain(err, &e);
    }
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
}

/// The medians of loads, by metric.
pub fn medians(loads: &[Load]) -> Map {
    let mut m = Map::new();
    for metric in METRICS {
        let values: Vec<f64> = loads.iter().map(|l| l.get(metric)).collect();
        m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
    }
    m
}

/// The summary of a browser: for each kind of load and metric, the median over the pages of their medians.
pub fn summary(sites: &Map) -> Map {
    let mut out = Map::new();
    for kind in ["cold", "warm"] {
        let mut m = Map::new();
        for metric in METRICS {
            let values: Vec<f64> = sites
                .iter()
                .filter_map(|(_, site)| site.get(kind)?.get(metric).and_then(number))
                .collect();
            if !values.is_empty() {
                m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
            }
        }
        out.insert(kind.into(), Value::Map(m));
    }
    out
}

/// `run`: every page --runs times, cold and then again, in each browser.
pub fn run(a: &RunOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let archive = match &a.archive {
        Some(dir) => match Archive::load(dir) {
            Ok(archive) => Some(Arc::new(Mutex::new(archive))),
            Err(e) => return util::complain(err, &e),
        },
        None => None,
    };
    let mut browsers = Map::new();
    for (label, program) in &a.browsers {
        let missing = Arc::new(AtomicUsize::new(0));
        let mode = archive.as_ref().map(|archive| (Mode::Replay, archive.clone()));
        let measured = with_browser(program, &a.work, mode, missing.clone(), |ws| {
            let mut sites = Map::new();
            for url in &a.sites {
                let (mut cold, mut warm, mut failed) = (Vec::new(), Vec::new(), 0);
                for _ in 0..a.runs {
                    for (is_cold, into) in [(true, &mut cold), (false, &mut warm)] {
                        match load_page(ws, url, is_cold) {
                            Ok(load) => into.push(load),
                            Err(Error::Runtime(text)) => {
                                failed += 1;
                                let _ = writeln!(err, "{label}: {text}");
                            }
                            Err(e) => return Err(e),
                        }
                    }
                }
                let mut site = Map::new();
                if !cold.is_empty() {
                    site.insert("cold".into(), Value::Map(medians(&cold)));
                }
                if !warm.is_empty() {
                    site.insert("warm".into(), Value::Map(medians(&warm)));
                }
                site.insert("failed".into(), json!(failed));
                let lcp = site
                    .get("cold")
                    .and_then(|c| c.get("lcp"))
                    .and_then(number)
                    .unwrap_or(0.0);
                let _ = writeln!(out, "{label}: {url}: cold LCP {lcp} ms");
                let _ = out.flush();
                sites.insert(url.as_str().into(), Value::Map(site));
            }
            Ok(sites)
        });
        let sites = match measured {
            Ok(sites) => sites,
            Err(e) => return util::complain(err, &e),
        };
        let mut b = Map::new();
        b.insert("summary".into(), Value::Map(summary(&sites)));
        b.insert("missing_responses".into(), json!(missing.load(Ordering::SeqCst)));
        b.insert("sites".into(), Value::Map(sites));
        browsers.insert(label.as_str().into(), Value::Map(b));
    }
    let mut results = Map::new();
    results.insert(
        "mode".into(),
        json!(if a.archive.is_some() { "replay" } else { "online" }),
    );
    results.insert("runs".into(), json!(a.runs));
    results.insert("pages".into(), json!(a.sites.len()));
    results.insert("browsers".into(), Value::Map(browsers));
    let results = Value::Map(results);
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

/// The Markdown table of a run's summaries: one row per browser.
pub fn report_of(results: &Value) -> String {
    let mode = results.get("mode").and_then(Value::as_str).unwrap_or("");
    let runs = results.get("runs").and_then(number).unwrap_or(0.0);
    let pages = results.get("pages").and_then(number).unwrap_or(0.0);
    let mut text = format!(
        "Page loads ({mode}), {pages} pages, {runs} runs each; medians in milliseconds, lower is better.\n\n\
         | Browser | Cold FCP | Cold LCP | Cold load | Repeat FCP | Repeat LCP | Repeat load | Missing responses |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|\n"
    );
    for (label, b) in results.get("browsers").and_then(Value::as_map).unwrap_or_default() {
        let cell = |kind: &str, metric: &str| {
            b.get("summary")
                .and_then(|s| s.get(kind))
                .and_then(|k| k.get(metric))
                .and_then(number)
                .map(|v| format!("{v:.0}"))
                .unwrap_or_else(|| "-".into())
        };
        let missing = b.get("missing_responses").and_then(number).unwrap_or(0.0);
        text.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {missing} |\n",
            label.to_string_lossy(),
            cell("cold", "fcp"),
            cell("cold", "lcp"),
            cell("cold", "load"),
            cell("warm", "fcp"),
            cell("warm", "lcp"),
            cell("warm", "load"),
        ));
    }
    text
}

/// The median cold largest contentful paint of a browser in a run: the named one, else the first.
pub fn cold_lcp(results: &Value, label: Option<&str>) -> Option<f64> {
    let browsers = results.get("browsers")?.as_map()?;
    let (_, b) = match label {
        Some(label) => browsers.iter().find(|(l, _)| l.to_string_lossy() == label)?,
        None => browsers.first()?,
    };
    b.get("summary")?.get("cold")?.get("lcp").and_then(number)
}

/// Why the new run may not ship against the previous one (empty: it may).
pub fn compare(new: &Value, previous: &Value, label: Option<&str>, limit_pct: f64) -> Vec<String> {
    let (Some(now), Some(before)) = (cold_lcp(new, label), cold_lcp(previous, label)) else {
        return vec!["a run has no median largest contentful paint of cold loads to compare".into()];
    };
    if before > 0.0 && now > before * (1.0 + limit_pct / 100.0) {
        return vec![format!(
            "the median largest contentful paint of cold loads is {now:.0} ms, {:.1} % slower than the previous \
             {before:.0} ms (the limit is {limit_pct} %)",
            100.0 * (now - before) / before
        )];
    }
    Vec::new()
}
