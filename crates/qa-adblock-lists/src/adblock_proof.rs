// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-proof`: native ad blocking, proof measurements (ROADMAP P5.17; design section 9),
//! the offline part. Three ad-heavy local test pages loaded in four configurations (no blocker, uBlock Origin, the
//! native engine, both) on throwaway profiles: ads and trackers that got through, needed resources blocked,
//! stand-ins served, load time, CPU and memory, compared with uBlock Origin alone. The whole text and the command
//! line: [`crate::texts::PROOF_DOC`]. Waiting for a quiet browser (`settle`) is thoron-qa's.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_proof::settle;
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::GIF;
use thoron_qa::bench::{self, Proc};
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{http, py};

use crate::common::{self, float, get, number_of, query_values, split_target};
use crate::texts::{PROOF_PROBE as PROBE, PROOF_PROBE_WS as PROBE_WS};

pub const MODES: [&str; 4] = ["control", "ubo", "native", "native+ubo"];
pub const READY_TIMEOUT_S: f64 = 120.0;
pub const LOAD_TIMEOUT_S: f64 = 60.0;
/// At least 10 % faster than uBlock Origin alone.
pub const LOAD_TARGET: f64 = 0.90;
pub const FIRST_PARTY_IMAGES: usize = 6;

/// A resource the test pages ask for (`_r(...)`).
#[derive(Debug, PartialEq)]
pub struct Resource {
    pub id: &'static str,
    /// "ad", "tracker" or "needed".
    pub group: &'static str,
    /// "script", "css", "img", "iframe" or "xhr".
    pub kind: &'static str,
    pub host: &'static str,
    pub path: &'static str,
    /// What the script asks for once it runs.
    pub children: &'static [&'static str],
    /// Loaded in the page's head, not async.
    pub sync: bool,
}

const fn r(
    id: &'static str,
    group: &'static str,
    kind: &'static str,
    host: &'static str,
    path: &'static str,
    children: &'static [&'static str],
    sync: bool,
) -> Resource {
    Resource {
        id,
        group,
        kind,
        host,
        path,
        children,
        sync,
    }
}

/// Host names on Chromium's HSTS preload list cannot be used: the browser turns their http:// requests into
/// https://, which the plain local server cannot answer. The control run proves every request arrives.
pub const RESOURCES: [Resource; 30] = [
    // ads
    r(
        "adsbygoogle",
        "ad",
        "script",
        "pagead2.googlesyndication.com",
        "/pagead/js/adsbygoogle.js",
        &["gads-frame", "simgad"],
        false,
    ),
    r(
        "gpt",
        "ad",
        "script",
        "securepubads.g.doubleclick.net",
        "/tag/js/gpt.js",
        &["dc-pixel", "dc-frame"],
        false,
    ),
    r(
        "apstag",
        "ad",
        "script",
        "c.amazon-adsystem.com",
        "/aax2/apstag.js",
        &[],
        false,
    ),
    r(
        "criteo",
        "ad",
        "script",
        "static.criteo.net",
        "/js/ld/publishertag.js",
        &["criteo-bid"],
        false,
    ),
    r(
        "taboola",
        "ad",
        "script",
        "cdn.taboola.com",
        "/libtrc/site/loader.js",
        &[],
        true,
    ),
    r(
        "outbrain",
        "ad",
        "script",
        "widgets.outbrain.com",
        "/outbrain.js",
        &[],
        false,
    ),
    r("adnxs", "ad", "iframe", "ib.adnxs.com", "/ttj?id=1", &[], false),
    r(
        "gads-frame",
        "ad",
        "iframe",
        "googleads.g.doubleclick.net",
        "/pagead/ads?client=ca-pub-1",
        &[],
        false,
    ),
    r(
        "dc-frame",
        "ad",
        "iframe",
        "ad.doubleclick.net",
        "/ddm/adi/x",
        &[],
        false,
    ),
    r(
        "dc-pixel",
        "ad",
        "img",
        "ad.doubleclick.net",
        "/ddm/ad/x.gif",
        &[],
        false,
    ),
    r(
        "simgad",
        "ad",
        "img",
        "tpc.googlesyndication.com",
        "/simgad/123",
        &[],
        false,
    ),
    r("criteo-bid", "ad", "xhr", "bidder.criteo.com", "/cdb?ptv=1", &[], false),
    // trackers
    r(
        "gtm",
        "tracker",
        "script",
        "www.googletagmanager.com",
        "/gtm.js?id=GTM-X",
        &["quant", "quant-pixel"],
        false,
    ),
    r(
        "quant",
        "tracker",
        "script",
        "secure.quantserve.com",
        "/quant.js",
        &[],
        false,
    ),
    r(
        "quant-pixel",
        "tracker",
        "img",
        "pixel.quantserve.com",
        "/pixel",
        &[],
        false,
    ),
    r(
        "linkedin",
        "tracker",
        "script",
        "snap.licdn.com",
        "/li.lms-analytics/insight.min.js",
        &["li-collect"],
        false,
    ),
    r(
        "li-collect",
        "tracker",
        "img",
        "px.ads.linkedin.com",
        "/collect?pid=1",
        &[],
        false,
    ),
    r(
        "scorecard",
        "tracker",
        "script",
        "sb.scorecardresearch.com",
        "/beacon.js",
        &[],
        true,
    ),
    r(
        "chartbeat",
        "tracker",
        "script",
        "static.chartbeat.com",
        "/js/chartbeat.js",
        &[],
        false,
    ),
    r(
        "hotjar",
        "tracker",
        "script",
        "static.hotjar.com",
        "/c/hotjar-1.js",
        &[],
        false,
    ),
    r("clarity", "tracker", "script", "www.clarity.ms", "/tag/abc", &[], false),
    r(
        "tiktok",
        "tracker",
        "script",
        "analytics.tiktok.com",
        "/i18n/pixel/events.js",
        &[],
        false,
    ),
    r(
        "segment",
        "tracker",
        "script",
        "cdn.segment.com",
        "/analytics.js/v1/x/analytics.min.js",
        &[],
        false,
    ),
    r(
        "yahoo",
        "tracker",
        "xhr",
        "sp.analytics.yahoo.com",
        "/spp.pl?a=1",
        &[],
        false,
    ),
    // third-party resources the page needs: blocking one is breakage
    r(
        "jsdelivr",
        "needed",
        "script",
        "cdn.jsdelivr.net",
        "/npm/lib@1/lib.min.js",
        &[],
        true,
    ),
    r(
        "jqueryui",
        "needed",
        "script",
        "code.jquery.com",
        "/ui/1.13.2/jquery-ui.min.js",
        &[],
        false,
    ),
    r(
        "jquery",
        "needed",
        "script",
        "ajax.googleapis.com",
        "/ajax/libs/jquery/3.7.1/jquery.min.js",
        &[],
        true,
    ),
    r(
        "fonts",
        "needed",
        "css",
        "fonts.googleapis.com",
        "/css?family=Roboto",
        &[],
        false,
    ),
    r(
        "ytimg",
        "needed",
        "img",
        "i.ytimg.com",
        "/vi/abc/hqdefault.jpg",
        &[],
        false,
    ),
    r(
        "bootstrap",
        "needed",
        "script",
        "stackpath.bootstrapcdn.com",
        "/bootstrap/4.5.2/js/bootstrap.min.js",
        &[],
        false,
    ),
];

/// The test pages and the resources each asks for itself.
pub const PAGES: [(&str, &[&str]); 3] = [
    (
        "news",
        &[
            "jquery",
            "fonts",
            "jsdelivr",
            "ytimg",
            "taboola",
            "scorecard",
            "gpt",
            "adsbygoogle",
            "apstag",
            "criteo",
            "outbrain",
            "adnxs",
            "gtm",
            "linkedin",
            "chartbeat",
            "clarity",
            "yahoo",
        ],
    ),
    (
        "recipe",
        &[
            "jquery",
            "fonts",
            "jqueryui",
            "ytimg",
            "adsbygoogle",
            "gpt",
            "criteo",
            "taboola",
            "gtm",
            "linkedin",
            "hotjar",
            "tiktok",
            "segment",
        ],
    ),
    (
        "blog",
        &[
            "fonts",
            "bootstrap",
            "jsdelivr",
            "adsbygoogle",
            "gtm",
            "linkedin",
            "segment",
            "hotjar",
        ],
    ),
];

/// `BY_ID[id]`.
pub fn by_id(id: &str) -> Option<&'static Resource> {
    RESOURCES.iter().find(|r| r.id == id)
}

/// `BY_REQUEST[(host, path without its query)]`.
pub fn by_request(host: &str, path: &str) -> Option<&'static Resource> {
    RESOURCES
        .iter()
        .rev()
        .find(|r| r.host == host && r.path.split('?').next() == Some(path))
}

fn page_ids(page: &str) -> &'static [&'static str] {
    PAGES
        .iter()
        .find(|(name, _)| *name == page)
        .map(|(_, ids)| *ids)
        .unwrap_or(&[])
}

/// Every resource a page can ask for with no blocker: its own and the ones its scripts add.
pub fn expected(page: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    let mut todo: std::collections::VecDeque<&'static str> = page_ids(page).iter().copied().collect();
    while let Some(id) = todo.pop_front() {
        if !out.contains(&id) {
            out.push(id);
            if let Some(r) = by_id(id) {
                todo.extend(r.children.iter().copied());
            }
        }
    }
    out
}

/// The address of resource `rid` in run `run`.
pub fn url(rid: &str, run: &str) -> String {
    let r = by_id(rid).expect("a resource of the list");
    let joiner = if r.path.contains('?') { '&' } else { '?' };
    format!("http://{}{}{joiner}r={run}", r.host, r.path)
}

fn tag(rid: &str, run: &str) -> String {
    let (r, u) = (by_id(rid).expect("a resource of the list"), url(rid, run));
    match r.kind {
        // the page notes whether it loaded or failed (stand_ins())
        "script" => format!(
            "<script src=\"{u}\"{} onload=\"__ok('{rid}')\" onerror=\"__er('{rid}')\"></script>",
            if r.sync { "" } else { " async" }
        ),
        "css" => format!("<link rel=\"stylesheet\" href=\"{u}\">"),
        "img" => format!("<img src=\"{u}\" alt=\"\" width=\"1\" height=\"1\">"),
        "iframe" => format!("<iframe src=\"{u}\" width=\"300\" height=\"250\"></iframe>"),
        _ => format!(
            "<script>fetch({}, {{mode: 'no-cors'}}).catch(() => {{}});</script>",
            py::dumps(&json!(u))
        ),
    }
}

/// A test page in run `run` (`port` is not used, as in the Python check).
pub fn page_html(page: &str, run: &str, _port: u16) -> String {
    let own = page_ids(page);
    let head: String = own
        .iter()
        .filter(|i| by_id(i).is_some_and(|r| r.kind == "css" || r.sync))
        .map(|i| tag(i, run))
        .collect();
    let body: String = own
        .iter()
        .filter(|i| by_id(i).is_some_and(|r| r.kind != "css" && !r.sync))
        .map(|i| tag(i, run))
        .collect();
    let text: String = (0..FIRST_PARTY_IMAGES)
        .map(|n| {
            format!(
                "<p>Paragraph {n} of the {page} page, with enough words to lay out as text.</p>\
                 <img src=\"/static/photo{n}.gif?r={run}\" alt=\"\" width=\"320\" height=\"180\">"
            )
        })
        .collect();
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{page}</title>\
         <script>window.__okl = []; window.__erl = []; window.__real = [];\
         window.__ok = (i) => __okl.push(i); window.__er = (i) => __erl.push(i);</script>\
         <link rel=\"stylesheet\" href=\"/static/site.css?r={run}\">{head}\
         <script src=\"/static/app.js?r={run}\"></script></head><body><h1>{page}</h1>{text}{body}\
         <script>addEventListener('load', () => setTimeout(() => {{\
         const n = performance.getEntriesByType('navigation')[0];\
         fetch('/result', {{method: 'POST', keepalive: true, body: JSON.stringify({{run: {}, \
         load: n.loadEventStart, dcl: n.domContentLoadedEventStart, \
         ok: window.__okl, er: window.__erl, real: window.__real}})}});}}, 0));</script></body></html>",
        py::dumps(&json!(run))
    )
}

/// Every test host sent to the local server on `port`, every other name unresolved.
pub fn resolver_rules(port: u16) -> String {
    let hosts: BTreeSet<&str> = RESOURCES.iter().map(|r| r.host).collect();
    let mut rules: Vec<String> = hosts.iter().map(|h| format!("MAP {h} 127.0.0.1:{port}")).collect();
    rules.push("MAP * ~NOTFOUND".into());
    rules.push("EXCLUDE 127.0.0.1".into());
    rules.join(", ")
}

/// What the local server has seen, behind one lock as in the Python check.
#[derive(Default)]
pub struct Seen {
    /// The resources each run asked for.
    pub hits: BTreeMap<String, BTreeSet<String>>,
    /// Each run's page result.
    pub results: Map,
    ws_seen: BTreeSet<String>,
    ws_blocked: i64,
}

/// `threading.Event`.
#[derive(Default)]
pub struct Event {
    flag: Mutex<bool>,
    changed: Condvar,
}

impl Event {
    pub fn set(&self) {
        *self.flag.lock().unwrap_or_else(|p| p.into_inner()) = true;
        self.changed.notify_all();
    }

    pub fn clear(&self) {
        *self.flag.lock().unwrap_or_else(|p| p.into_inner()) = false;
    }

    pub fn is_set(&self) -> bool {
        *self.flag.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Whether it was set within `seconds`.
    pub fn wait(&self, seconds: f64) -> bool {
        let flag = self.flag.lock().unwrap_or_else(|p| p.into_inner());
        let (flag, _) = self
            .changed
            .wait_timeout_while(flag, Duration::from_secs_f64(seconds), |set| !*set)
            .unwrap_or_else(|p| p.into_inner());
        *flag
    }
}

/// The local web: the test pages on 127.0.0.1 and every mapped ad, tracker and library host (HTTP/1.1).
pub struct ProofServer {
    _server: http::Server,
    pub port: u16,
    pub seen: Arc<Mutex<Seen>>,
    pub ready: Arc<Event>,
}

fn host_name(request: &http::Request) -> String {
    request
        .header("Host")
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_string()
}

fn send(reply: &mut http::Responder, code: u16, kind: &str, body: &[u8]) {
    reply.send_response(code);
    reply.send_header("Content-Type", kind);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    reply.send_header("Access-Control-Allow-Origin", "*");
    if reply.end_headers().is_err() {
        // a tab closed mid-request
        reply.abort();
        return;
    }
    // except OSError: pass
    if reply.write(body).is_err() {
        reply.caught();
    }
}

/// The script an ad or tracker host answers with: it marks itself, and asks for its children.
pub fn script_for(r: &Resource, run: &str) -> String {
    let mut js = format!(
        "(window.__real = window.__real || []).push({});window.__ad = 1;",
        py::dumps(&json!(r.id))
    );
    for child in r.children {
        let (c, cu) = (
            by_id(child).expect("a resource of the list"),
            py::dumps(&json!(url(child, run))),
        );
        match c.kind {
            "img" => js.push_str(&format!("new Image().src = {cu};")),
            "xhr" => js.push_str(&format!("fetch({cu}, {{mode: 'no-cors'}}).catch(() => {{}});")),
            kind => {
                let tag = if kind == "iframe" { "iframe" } else { "script" };
                js.push_str(&format!(
                    "(() => {{ const e = document.createElement('{tag}'); e.src = {cu}; \
                     (document.body || document.head).appendChild(e); }})();"
                ));
            }
        }
    }
    js
}

impl ProofServer {
    /// Serving from now on; every answer of a mapped host is held back `remote_delay_ms`.
    pub fn start(remote_delay_ms: i64) -> Result<ProofServer> {
        let seen = Arc::new(Mutex::new(Seen::default()));
        let ready = Arc::new(Event::default());
        let delay = remote_delay_ms as f64 / 1000.0;
        let (state, flag) = (seen.clone(), ready.clone());
        // a ThreadingHTTPServer whose handle_error() is silent (a tab closed mid-request)
        let server =
            common::start_server_quietly(http::Protocol::Http11, &["GET", "POST"], true, move |request, reply| {
                let lock = || state.lock().unwrap_or_else(|p| p.into_inner());
                let local = host_name(request) == "127.0.0.1";
                if request.method == "POST" {
                    let length = match request.header("Content-Length").filter(|v| !v.is_empty()) {
                        None => 0,
                        Some(text) => match py::int(text) {
                            Some(n) => n,
                            None => {
                                // int() of it fails: the handler ends, the connection with it
                                reply.abort();
                                return;
                            }
                        },
                    };
                    let path = request.path.split('?').next().unwrap_or("");
                    if !local || length > 65536 || !["/result", "/ready", "/tick"].contains(&path) {
                        send(reply, 404, "text/plain", b"refused");
                        return;
                    }
                    let body = reply.read_body(if length < 0 { usize::MAX } else { length as usize });
                    let body = body.unwrap_or_default();
                    if path == "/ready" {
                        flag.set();
                    } else if path == "/tick" {
                        // one WebSocket attempt of the uBlock Origin probe is over
                        let mut seen = lock();
                        let n = request.path.rsplit("n=").next().unwrap_or("").to_string();
                        let arrived = seen.ws_seen.contains(&n);
                        seen.ws_blocked = if arrived { 0 } else { seen.ws_blocked + 1 };
                        if seen.ws_blocked >= 3 {
                            flag.set();
                        }
                    } else {
                        let data = String::from_utf8(body)
                            .ok()
                            .and_then(|text| py::loads(&text).ok())
                            .filter(|data| get(data, "run").is_some());
                        let Some(data) = data else {
                            send(reply, 400, "text/plain", b"bad result");
                            return;
                        };
                        let run = py::str(get(&data, "run").expect("checked above"));
                        lock().results.insert(run.into(), data);
                    }
                    send(reply, 200, "text/plain", b"ok");
                    return;
                }
                let (path, query) = match split_target(&request.path) {
                    Ok(split) => split,
                    // urlsplit's ValueError: Python's handler raised
                    Err(text) => return reply.fail(format!("ValueError: {text}")),
                };
                let (path, query) = (path.as_str(), query.as_str());
                let run = query_values(query, "r").into_iter().next().unwrap_or_default();
                if local {
                    match path {
                        p if p.starts_with("/page/") && PAGES.iter().any(|(name, _)| *name == &p[6..]) => {
                            let html = page_html(&p[6..], &run, 0);
                            send(reply, 200, "text/html; charset=utf-8", html.as_bytes());
                        }
                        "/probe.html" => send(reply, 200, "text/html; charset=utf-8", PROBE.as_bytes()),
                        "/probe-ws.html" => send(reply, 200, "text/html; charset=utf-8", PROBE_WS.as_bytes()),
                        "/static/site.css" => send(
                            reply,
                            200,
                            "text/css",
                            b"body{font:16px sans-serif;max-width:60em}img{display:block}",
                        ),
                        "/static/app.js" => send(reply, 200, "text/javascript", b"window.__app = 1;"),
                        p if p.starts_with("/static/photo") => send(reply, 200, "image/gif", GIF),
                        _ => send(reply, 404, "text/plain", b"not found"),
                    }
                    return;
                }
                if path == "/ws" {
                    // the uBlock Origin probe's socket got through
                    let n = query_values(query, "n").into_iter().next().unwrap_or_default();
                    lock().ws_seen.insert(n);
                    send(reply, 404, "text/plain", b"no socket here");
                    return;
                }
                let Some(r) = by_request(&host_name(request), path) else {
                    send(reply, 404, "text/plain", b"not found");
                    return;
                };
                if run != "probe" {
                    lock().hits.entry(run.clone()).or_default().insert(r.id.to_string());
                }
                if delay != 0.0 {
                    py::sleep(delay);
                }
                match r.kind {
                    "script" => send(reply, 200, "text/javascript", script_for(r, &run).as_bytes()),
                    "css" => send(reply, 200, "text/css", b"h1{font-weight:500}"),
                    "img" => send(reply, 200, "image/gif", GIF),
                    "iframe" => send(
                        reply,
                        200,
                        "text/html; charset=utf-8",
                        b"<!doctype html><title>ad</title><p>ad</p>",
                    ),
                    _ => send(reply, 200, "text/plain", b"ok"),
                }
            })?;
        let port = server.port();
        Ok(ProofServer {
            _server: server,
            port,
            seen,
            ready,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// `server.hits.get(run, set())`.
    pub fn hits(&self, run: &str) -> BTreeSet<String> {
        self.lock().hits.get(run).cloned().unwrap_or_default()
    }

    /// `server.results.get(run)`.
    pub fn result(&self, run: &str) -> Option<Value> {
        self.lock().results.get(run).cloned()
    }

    /// `server.ready.clear()` and `server._ws_blocked = 0`.
    pub fn arm(&self) {
        self.ready.clear();
        self.lock().ws_blocked = 0;
    }
}

/// The counts of one page: ads and trackers possible and reached, and the needed resources that did not arrive.
pub fn count(page: &str, hits: &BTreeSet<String>) -> Map {
    let want = expected(page);
    let ads: Vec<&str> = want
        .iter()
        .copied()
        .filter(|i| by_id(i).is_some_and(|r| r.group != "needed"))
        .collect();
    let mut reached: Vec<&str> = ads.iter().copied().filter(|i| hits.contains(*i)).collect();
    reached.sort();
    let mut missing: Vec<&str> = want
        .iter()
        .copied()
        .filter(|i| by_id(i).is_some_and(|r| r.group == "needed") && !hits.contains(*i))
        .collect();
    missing.sort();
    let mut out = Map::new();
    out.insert("possible".into(), json!(ads.len()));
    out.insert("reached".into(), json!(reached.len()));
    out.insert("reached_ids".into(), json!(reached));
    out.insert("needed_missing".into(), json!(missing));
    out
}

/// `set(value or [])`: Python's iteration, and each item must hash.
fn set_of(value: Option<&Value>) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for item in py::iter_of(&py::or_else(value.cloned().unwrap_or(Value::Null), json!([])))? {
        py::hashable(&item)?;
        if !out.iter().any(|v| py::eq(v, &item)) {
            out.push(item);
        }
    }
    Ok(out)
}

/// The scripts of one page load that a blocker answered with a harmless stand-in: the page saw them load, but
/// they never reached the server and did not run the real script.
pub fn stand_ins(result: &Value, hits: &BTreeSet<String>) -> Result<Vec<String>> {
    let real = set_of(common::pget(result, "real")?)?;
    let mut out: Vec<String> = set_of(common::pget(result, "ok")?)?
        .into_iter()
        .filter(|i| !real.iter().any(|r| py::eq(r, i)))
        // only a text can be a resource's id: anything else is no script of BY_ID
        .filter_map(|i| i.as_str().map(String::from))
        .filter(|i| !hits.contains(i) && by_id(i).is_some_and(|r| r.kind == "script"))
        .collect();
    out.sort();
    Ok(out)
}

/// The command line of a browser in `mode`.
pub fn launch_command(browser: &Path, profile: &Path, port: u16, mode: &str, extension: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        // str(Path): the separators as pathlib writes them
        thoron_qa::files::py_path(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", thoron_qa::files::py_path(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--host-resolver-rules={}", resolver_rules(port)),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    // the browser reads only the last --disable-features: one switch for all; the native engine is on by
    // default (P5.24), so a configuration without it turns it off
    // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
    let mut disable: Vec<&str> = thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST.split(',').collect();
    if mode.contains("ubo") {
        let extension = extension
            .map(thoron_qa::files::py_path)
            .unwrap_or_else(|| "None".into());
        args.push(format!("--load-extension={extension}"));
        disable.push("DisableLoadExtensionCommandLineSwitch");
    }
    if mode.contains("native") {
        args.push("--enable-features=ThoronNativeAdblock".into());
    } else {
        disable.push("ThoronNativeAdblock");
    }
    if !disable.is_empty() {
        args.push(format!("--disable-features={}", disable.join(",")));
    }
    args.push("about:blank".into());
    args
}

fn close_tab(port: u16, target: &Value) -> Result<()> {
    let id = common::target_id(target)?;
    match http::get(&format!("http://127.0.0.1:{port}/json/close/{id}"), 10.0) {
        Err(e) if e.is_os() => Ok(()),
        other => other.map(|_| ()),
    }
}

/// A browser started for the measurements: its process, profile and DevTools port.
pub struct Browser {
    pub proc: Process,
    pub profile: PathBuf,
    pub port: u16,
}

/// `_start()`: a browser in `mode` on a new profile, with its blocker (if any) proven to block.
fn start(browser: &Path, work: &Path, server: &ProofServer, mode: &str, extension: Option<&Path>) -> Result<Browser> {
    let profile = common::mkdtemp("proof-", work)?;
    let mut proc = bench::spawn(
        &launch_command(browser, &profile, server.port, mode, extension),
        !cfg!(windows),
    )?;
    let started = (|| -> Result<u16> {
        let port = devtools_port(&profile)?;
        if mode != "control" {
            server.arm();
            let page = if mode.contains("ubo") { "probe-ws" } else { "probe" };
            let probe = open(port, &format!("http://127.0.0.1:{}/{page}.html", server.port))?;
            if !server.ready.wait(READY_TIMEOUT_S) {
                return Err(Error::Bench(format!(
                    "{mode}: the blocker did not start blocking within {} s",
                    py::num(READY_TIMEOUT_S)
                )));
            }
            close_tab(port, &probe)?;
        }
        settle(&proc, 90.0)?;
        Ok(port)
    })();
    match started {
        Ok(port) => Ok(Browser { proc, profile, port }),
        Err(e) => {
            bench::stop(&mut proc, &profile);
            Err(e)
        }
    }
}

/// `float(x)` of a page's load time.
fn to_float(value: &Value) -> Result<f64> {
    match value {
        Value::Str(text) => thoron_common::python::float(&text.to_string_lossy())
            .ok_or_else(|| Error::Value(format!("could not convert string to float: {}", py::repr(value)))),
        other => number_of(other).ok_or_else(|| {
            Error::Type(format!(
                "float() argument must be a string or a real number, not '{}'",
                common::type_name(other)
            ))
        }),
    }
}

/// `_load()`: a page loaded in a new tab, its load time (ms).
fn load(server: &ProofServer, port: u16, page: &str, run: &str, keep: bool) -> Result<f64> {
    let target = open(port, &format!("http://127.0.0.1:{}/page/{page}?r={run}", server.port))?;
    let deadline = py::monotonic() + LOAD_TIMEOUT_S;
    while server.result(run).is_none() {
        if py::monotonic() > deadline {
            return Err(Error::Bench(format!(
                "{run}: the page did not finish loading in {} s",
                py::num(LOAD_TIMEOUT_S)
            )));
        }
        py::sleep(0.05);
    }
    // beacons sent after the load event
    py::sleep(0.6);
    if !keep {
        close_tab(port, &target)?;
    }
    // `float(server.results[run]["load"])`
    let result = server.result(run).ok_or_else(|| Error::key(run))?;
    to_float(common::item(&result, "load")?)
}

/// How many of the `runs` measured rounds each of the `turns` gets (the first ones one more).
pub fn turn_sizes(runs: i64, turns: i64) -> Result<Vec<i64>> {
    if turns < 1 || turns > runs {
        return Err(Error::Value(format!("{turns} turns cannot be made of {runs} runs")));
    }
    Ok((0..turns).map(|t| runs / turns + i64::from(t < runs % turns)).collect())
}

/// The configurations in the order of one turn: each turn starts with another one.
pub fn turn_order(modes: &[String], turn: usize) -> Vec<String> {
    if modes.is_empty() {
        return Vec::new();
    }
    let k = turn % modes.len();
    modes[k..].iter().chain(&modes[..k]).cloned().collect()
}

/// CPU seconds the browser `root` (its whole process tree) used between two looks at the processes.
pub fn cpu_between(before: &[Proc], after: &[Proc], root: u64) -> Result<f64> {
    Ok(bench::total(after, root, "cpu")? - bench::total(before, root, "cpu")?)
}

/// Run ids go into URLs, where a plus means a space.
fn run_id(name: &str) -> String {
    name.replace('+', "-")
}

fn warm(server: &ProofServer, port: u16, mode: &str, rounds: i64) -> Result<()> {
    // unmeasured rounds first: caches and the blocker's own warm-up
    for w in 0..rounds {
        for (page, _) in PAGES {
            load(server, port, page, &format!("{mode}-{page}-warm{w}"), false)?;
        }
    }
    Ok(())
}

/// Private memory with 1 and with 20 tabs (MB), each time in a browser started for it.
fn memory(
    browser: &Path,
    work: &Path,
    server: &ProofServer,
    name: &str,
    extension: Option<&Path>,
    memory_runs: i64,
) -> Result<(Vec<f64>, Vec<f64>)> {
    let mode = run_id(name);
    let (mut one, mut twenty) = (Vec::new(), Vec::new());
    for n in 0..memory_runs {
        let mut b = start(browser, work, server, name, extension)?;
        let measured = (|| -> Result<()> {
            let names: Vec<&str> = PAGES.iter().map(|(name, _)| *name).collect();
            load(server, b.port, names[0], &format!("{mode}-mem{n}-0"), true)?;
            py::sleep(15.0);
            one.push(bench::total(&bench::processes()?, u64::from(b.proc.pid()), "ws")? / 1048576.0);
            for t in 1..20 {
                load(
                    server,
                    b.port,
                    names[t % names.len()],
                    &format!("{mode}-mem{n}-{t}"),
                    true,
                )?;
            }
            py::sleep(20.0);
            twenty.push(bench::total(&bench::processes()?, u64::from(b.proc.pid()), "ws")? / 1048576.0);
            Ok(())
        })();
        bench::stop(&mut b.proc, &b.profile);
        measured?;
    }
    Ok((one, twenty))
}

fn number(value: Option<&Value>) -> f64 {
    value.and_then(number_of).unwrap_or(0.0)
}

/// What one configuration's measured loads come to.
pub fn result(
    server: &ProofServer,
    name: &str,
    runs: i64,
    loads: &BTreeMap<&str, Vec<f64>>,
    cpu_s: f64,
    memory: &(Vec<f64>, Vec<f64>),
) -> Result<Value> {
    let mode = run_id(name);
    let mut pages = Map::new();
    for (page, _) in PAGES {
        let per_run: Vec<BTreeSet<String>> = (0..runs).map(|i| server.hits(&format!("{mode}-{page}-{i}"))).collect();
        let hits: BTreeSet<String> = per_run.iter().flatten().cloned().collect();
        let mut stood_in = BTreeSet::new();
        for (i, run_hits) in per_run.iter().enumerate() {
            let result = server.result(&format!("{mode}-{page}-{i}")).unwrap_or(json!({}));
            stood_in.extend(stand_ins(&result, run_hits)?);
        }
        let mut entry = count(page, &hits);
        entry.insert("stand_ins".into(), json!(stood_in.into_iter().collect::<Vec<_>>()));
        let values = loads.get(page).cloned().unwrap_or_default();
        entry.insert("load_ms".into(), Value::Map(bench::summarise(&values, 0.0)?));
        pages.insert(page.to_string().into(), Value::Map(entry));
    }
    let list: Vec<&Value> = pages.values().collect();
    let sum_int = |key: &str| {
        list.iter()
            .map(|p| get(p, key).and_then(Value::as_i64).unwrap_or(0))
            .sum::<i64>()
    };
    let sum_len = |key: &str| list.iter().map(|p| common::items(get(p, key)).len()).sum::<usize>();
    let load_ms = py::sum(
        list.iter()
            .map(|p| number(get(p, "load_ms").and_then(|l| get(l, "median")))),
    );
    let spreads: Vec<f64> = list
        .iter()
        .map(|p| number(get(p, "load_ms").and_then(|l| get(l, "spread_pct"))))
        .collect();
    let spread = thoron_common::python::max(&spreads).unwrap_or(f64::NEG_INFINITY);
    let (possible, reached) = (sum_int("possible"), sum_int("reached"));
    let (needed, stand_ins_count) = (sum_len("needed_missing"), sum_len("stand_ins"));
    let (one, twenty) = memory;
    let memory_mb_1 = bench::summarise(one, 0.0)?
        .get("median")
        .cloned()
        .unwrap_or(Value::Null);
    let memory_mb_20 = bench::summarise(twenty, 0.0)?
        .get("median")
        .cloned()
        .unwrap_or(Value::Null);
    let rounded = |values: &[f64]| Value::List(values.iter().map(|v| float(py::round(*v, 1))).collect());
    let mut out = Map::new();
    out.insert("valid".into(), json!(true));
    out.insert("pages".into(), Value::Map(pages));
    out.insert("possible".into(), json!(possible));
    out.insert("reached".into(), json!(reached));
    out.insert("needed_missing".into(), json!(needed));
    out.insert("stand_ins".into(), json!(stand_ins_count));
    out.insert("load_ms".into(), float(py::round(load_ms, 1)));
    out.insert("load_spread_pct".into(), float(spread));
    out.insert(
        "cpu_s_per_load".into(),
        float(py::round(cpu_s / (runs * PAGES.len() as i64) as f64, 3)),
    );
    out.insert("memory_mb_1".into(), memory_mb_1);
    out.insert("memory_mb_20".into(), memory_mb_20);
    out.insert(
        "memory_values".into(),
        json!({"1": rounded(one), "20": rounded(twenty)}),
    );
    if name == "control" && (reached != possible || needed != 0) {
        let mut missing: Vec<&str> = Vec::new();
        for (page, _) in PAGES {
            let hits = server.hits(&format!("{mode}-{page}-0"));
            missing.extend(expected(page).into_iter().filter(|i| !hits.contains(*i)));
        }
        missing.sort();
        out.insert("valid".into(), json!(false));
        out.insert(
            "error".into(),
            json!(format!(
                "without a blocker these requests did not arrive: {}",
                missing.join(", ")
            )),
        );
    }
    Ok(Value::Map(out))
}

/// The measurement's settings.
pub struct Plan<'a> {
    pub browser: &'a Path,
    pub work: &'a Path,
    pub extension: Option<&'a Path>,
    pub runs: i64,
    pub memory_runs: i64,
    pub remote_delay_ms: i64,
    pub warm: i64,
}

/// One configuration measured from start to end.
pub fn measure_mode(plan: &Plan, mode: &str) -> Result<Value> {
    let (name, mode) = (mode, run_id(mode));
    let server = ProofServer::start(plan.remote_delay_ms)?;
    let mut b = start(plan.browser, plan.work, &server, name, plan.extension)?;
    let mut loads: BTreeMap<&str, Vec<f64>> = PAGES.iter().map(|(p, _)| (*p, Vec::new())).collect();
    let measured = (|| -> Result<f64> {
        warm(&server, b.port, &mode, plan.warm)?;
        settle(&b.proc, 90.0)?;
        let before = bench::processes()?;
        // page after page in turn, so a slow moment does not fall on one page only
        for i in 0..plan.runs {
            for (page, _) in PAGES {
                let ms = load(&server, b.port, page, &format!("{mode}-{page}-{i}"), false)?;
                loads.get_mut(page).expect("every page").push(ms);
            }
        }
        cpu_between(&before, &bench::processes()?, u64::from(b.proc.pid()))
    })();
    bench::stop(&mut b.proc, &b.profile);
    let cpu_s = measured?;
    let mem = memory(plan.browser, plan.work, &server, name, plan.extension, plan.memory_runs)?;
    result(&server, name, plan.runs, &loads, cpu_s, &mem)
}

/// The errors a measurement is given up for: `bench.BenchError, OSError, RuntimeError, ValueError`.
fn given_up(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Bench(_) | Error::Value(_))
}

fn invalid(error: &str) -> Value {
    json!({"valid": false, "error": error})
}

/// Every configuration of `names`, with the measured loads taken in turns. One that could not be measured is
/// {"valid": False, "error": ...}, and if a browser fails during the turns, all are.
pub fn measure_in_turns(plan: &Plan, names: &[String], turns: i64) -> Result<Map> {
    let sizes = turn_sizes(plan.runs, turns)?;
    let mut out = Map::new();
    let server = ProofServer::start(plan.remote_delay_ms)?;
    let mut browsers: Vec<(String, Browser)> = Vec::new();
    let mut loads: BTreeMap<String, BTreeMap<&str, Vec<f64>>> = BTreeMap::new();
    let mut cpu_s: BTreeMap<String, f64> = BTreeMap::new();
    let turned = (|| -> Result<()> {
        for name in names {
            match start(plan.browser, plan.work, &server, name, plan.extension) {
                Ok(b) => {
                    let port = b.port;
                    browsers.push((name.clone(), b));
                    if let Err(e) = warm(&server, port, &run_id(name), plan.warm) {
                        if !given_up(&e) {
                            return Err(e);
                        }
                        out.insert(name.clone().into(), invalid(&e.to_string()));
                    }
                }
                Err(e) if given_up(&e) => {
                    out.insert(name.clone().into(), invalid(&e.to_string()));
                }
                Err(e) => return Err(e),
            }
        }
        let measured: Vec<String> = names
            .iter()
            .filter(|n| browsers.iter().any(|(b, _)| b == *n))
            .cloned()
            .collect();
        let find = |browsers: &Vec<(String, Browser)>, name: &str| browsers.iter().position(|(b, _)| b == name);
        for name in &measured {
            let at = find(&browsers, name).expect("measured");
            settle(&browsers[at].1.proc, 90.0)?;
        }
        for name in &measured {
            loads.insert(name.clone(), PAGES.iter().map(|(p, _)| (*p, Vec::new())).collect());
            cpu_s.insert(name.clone(), 0.0);
        }
        let mut done: BTreeMap<String, i64> = measured.iter().map(|n| (n.clone(), 0)).collect();
        let mut look = bench::processes()?;
        for (turn, size) in sizes.iter().enumerate() {
            if measured.is_empty() {
                return Err(Error::Value("integer modulo by zero".into()));
            }
            for name in turn_order(&measured, turn) {
                let at = find(&browsers, &name).expect("measured");
                let (port, pid) = (browsers[at].1.port, browsers[at].1.proc.pid());
                let from = done[&name];
                for i in from..from + size {
                    for (page, _) in PAGES {
                        let ms = load(&server, port, page, &format!("{}-{page}-{i}", run_id(&name)), false)?;
                        loads
                            .get_mut(&name)
                            .and_then(|l| l.get_mut(page))
                            .expect("every page")
                            .push(ms);
                    }
                }
                *done.get_mut(&name).expect("measured") += size;
                // one look at the processes ends this configuration's turn and starts the next one's
                let before = std::mem::replace(&mut look, bench::processes()?);
                *cpu_s.get_mut(&name).expect("measured") += cpu_between(&before, &look, u64::from(pid))?;
            }
        }
        Ok(())
    })();
    for (_, b) in browsers.iter_mut() {
        bench::stop(&mut b.proc, &b.profile);
    }
    match turned {
        Err(e) if given_up(&e) => {
            for name in names {
                if !out.contains_key(name) {
                    out.insert(
                        name.clone().into(),
                        invalid(&format!("the turns were not finished: {e}")),
                    );
                }
            }
            return Ok(out);
        }
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    let measured: Vec<String> = names
        .iter()
        .filter(|n| browsers.iter().any(|(b, _)| b == *n))
        .cloned()
        .collect();
    for name in measured {
        let done = memory(
            plan.browser,
            plan.work,
            &server,
            &name,
            plan.extension,
            plan.memory_runs,
        )
        .and_then(|mem| result(&server, &name, plan.runs, &loads[&name], cpu_s[&name], &mem));
        match done {
            Ok(value) => {
                out.insert(name.into(), value);
            }
            Err(e) if given_up(&e) => {
                out.insert(name.into(), invalid(&e.to_string()));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn key<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    get(value, name).ok_or_else(|| Error::key(name))
}

fn num(value: &Value) -> f64 {
    number_of(value).unwrap_or(f64::NAN)
}

/// The design's targets (section 9) for one configuration, compared with uBlock Origin alone.
pub fn verdict(candidate: &Value, ubo: &Value) -> Result<Vec<Value>> {
    let ok = py::truthy_of(get(candidate, "valid")) && py::truthy_of(get(ubo, "valid"));
    let row = |target: &str, rule: &str, a: &Value, b: &Value, met: bool| json!({"target": target, "rule": rule, "value": a, "ubo": b, "met": ok && met});
    let (c, u) = (candidate, ubo);
    let pair = |name: &str| -> Result<(Value, Value)> { Ok((key(c, name)?.clone(), key(u, name)?.clone())) };
    let mut rows = Vec::new();
    let (a, b) = pair("reached")?;
    rows.push(row(
        "blocking",
        "no more ad and tracker requests get through",
        &a,
        &b,
        num(&a) <= num(&b),
    ));
    let (a, b) = pair("load_ms")?;
    rows.push(row(
        "load time",
        "at least 10 % faster",
        &a,
        &b,
        num(&a) <= num(&b) * LOAD_TARGET,
    ));
    let (a, b) = pair("cpu_s_per_load")?;
    rows.push(row("cpu", "lower", &a, &b, num(&a) < num(&b)));
    let (a, b) = pair("memory_mb_1")?;
    rows.push(row("memory, 1 tab", "not more", &a, &b, num(&a) <= num(&b)));
    let (a, b) = pair("memory_mb_20")?;
    rows.push(row("memory, 20 tabs", "not more", &a, &b, num(&a) <= num(&b)));
    let (a, b) = pair("needed_missing")?;
    rows.push(row(
        "breakage (test pages)",
        "no needed resource newly blocked",
        &a,
        &b,
        num(&a) <= num(&b),
    ));
    let a = get(c, "stand_ins").cloned().unwrap_or(json!(0));
    let b = get(u, "stand_ins").cloned().unwrap_or(json!(0));
    rows.push(row(
        "stand-ins",
        "no fewer blocked scripts answered with a harmless stand-in",
        &a,
        &b,
        num(&a) >= num(&b),
    ));
    Ok(rows)
}

/// The report as Markdown.
pub fn to_markdown(results: &Value) -> Result<String> {
    let s = |v: &Value| py::str(v);
    let version = get(results, "browser_version")
        .map(py::str)
        .unwrap_or_else(|| "unknown version".into());
    let mut lines = vec![
        format!("# Native ad blocking: proof measurements ({version})"),
        String::new(),
        "Generated by `thoron-qa-adblock-lists adblock-proof`: three ad-heavy local test pages, fully offline, throwaway".into(),
        format!(
            "profiles. Load time is the median of {} loads per page, summed over the pages; every",
            s(key(results, "runs")?)
        ),
        format!(
            "answer from a mapped host is held back {} ms to stand in for the network.",
            s(key(results, "remote_delay_ms")?)
        ),
    ];
    let turns = get(results, "turns").cloned().unwrap_or(json!(1));
    if num(&turns) > 1.0 {
        lines.push(format!(
            "The configurations were measured in {} turns, one after the other in each turn, so a machine that",
            s(&turns)
        ));
        lines.push("gets busier or calmer during the run touches all of them alike.".into());
    }
    lines.push(String::new());
    lines.push(
        "| Configuration | Ads and trackers through | Needed resources blocked | Stand-ins served | Load, ms (worst \
         spread) | CPU, s per load | Memory 1 tab, MB | Memory 20 tabs, MB |"
            .into(),
    );
    lines.push("|---|---|---|---|---|---|---|---|".into());
    let modes = key(results, "modes")?.as_object().cloned().unwrap_or_default();
    for (name, m) in &modes {
        if !py::truthy_of(get(m, "valid")) {
            let error = get(m, "error").map(py::str).unwrap_or_else(|| "no result".into());
            lines.push(format!("| {name} | invalid: {error} | | | | | | |"));
            continue;
        }
        lines.push(format!(
            "| {name} | {} of {} | {} | {} | {} ({} %) | {} | {} | {} |",
            s(key(m, "reached")?),
            s(key(m, "possible")?),
            s(key(m, "needed_missing")?),
            get(m, "stand_ins").map(py::str).unwrap_or_else(|| "0".into()),
            s(key(m, "load_ms")?),
            s(key(m, "load_spread_pct")?),
            s(key(m, "cpu_s_per_load")?),
            s(key(m, "memory_mb_1")?),
            s(key(m, "memory_mb_20")?)
        ));
    }
    let verdicts = key(results, "verdicts")?.as_object().cloned().unwrap_or_default();
    for (name, rows) in &verdicts {
        lines.extend([
            String::new(),
            format!("## {name} against uBlock Origin alone"),
            String::new(),
            "| Target | Rule | Value | uBlock Origin | Met |".into(),
            "|---|---|---|---|---|".into(),
        ]);
        for t in common::items(Some(rows)) {
            lines.push(format!(
                "| {} | {} | {} | {} | {} |",
                s(key(&t, "target")?),
                s(key(&t, "rule")?),
                s(key(&t, "value")?),
                s(key(&t, "ubo")?),
                if py::truthy_of(get(&t, "met")) { "yes" } else { "no" }
            ));
        }
    }
    Ok(lines.join("\n") + "\n")
}

/// The command line of the check.
pub struct Options {
    pub browser: PathBuf,
    pub extension: PathBuf,
    pub work: PathBuf,
    pub runs: i64,
    pub warm: i64,
    pub memory_runs: i64,
    pub turns: i64,
    pub remote_delay: i64,
    pub modes: String,
    pub out: PathBuf,
    pub md: Option<PathBuf>,
}

/// `main()` after its command line: the exit status.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run(a, out) {
        Ok(code) => code,
        Err(e) => common::crashed(&e, err),
    }
}

fn run(a: &Options, out: &mut dyn Write) -> Result<u8> {
    common::make_work(&a.work)?;
    let asked: Vec<&str> = a.modes.split(',').collect();
    let wanted: Vec<String> = MODES
        .iter()
        .filter(|m| asked.contains(m))
        .map(|m| m.to_string())
        .collect();
    let plan = Plan {
        browser: &a.browser,
        work: &a.work,
        extension: Some(&a.extension),
        runs: a.runs,
        memory_runs: a.memory_runs,
        remote_delay_ms: a.remote_delay,
        warm: a.warm,
    };
    let mut modes = Map::new();
    if a.turns > 1 {
        let measured = measure_in_turns(&plan, &wanted, a.turns)?;
        for mode in &wanted {
            let value = measured.get(mode).cloned().ok_or_else(|| Error::key(mode))?;
            modes.insert(mode.clone().into(), value);
        }
    }
    for mode in &wanted {
        if a.turns <= 1 {
            let value = match measure_mode(&plan, mode) {
                Ok(value) => value,
                Err(e) if given_up(&e) => invalid(&e.to_string()),
                Err(e) => return Err(e),
            };
            modes.insert(mode.clone().into(), value);
        }
        let shown: Map = modes[mode]
            .as_object()
            .map(|m| {
                m.iter()
                    .filter(|(k, _)| *k != "pages")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let _ = writeln!(out, "{mode} {}", py::dumps(&Value::Map(shown)));
        let _ = out.flush();
    }
    let version = common::browser_version(&a.browser);
    if modes.get("control").is_some_and(|m| !py::truthy_of(get(m, "valid"))) {
        // the test pages themselves are not trustworthy
        for m in modes.values_mut() {
            if let Some(m) = m.as_object_mut() {
                if !m.contains_key("error") {
                    m.insert("error".into(), json!("the control run is invalid"));
                }
                m.insert("valid".into(), json!(false));
            }
        }
    }
    let ubo = modes.get("ubo").cloned().unwrap_or(json!({"valid": false}));
    let mut verdicts = Map::new();
    for k in ["native", "native+ubo"] {
        if modes.get(k).is_some_and(|m| py::truthy_of(get(m, "valid"))) && py::truthy_of(get(&ubo, "valid")) {
            verdicts.insert(k.to_string().into(), Value::List(verdict(&modes[k], &ubo)?));
        }
    }
    let ok = modes.values().all(|m| py::truthy_of(get(m, "valid")));
    let results = json!({"browser_version": version, "runs": a.runs, "warm_rounds": a.warm,
                         "turns": a.turns.max(1), "remote_delay_ms": a.remote_delay, "modes": modes,
                         "verdicts": verdicts});
    common::make_parent(&a.out)?;
    common::write_lf(&a.out, &(py::dumps_indent(&results, 2) + "\n"))?;
    if let Some(md) = &a.md {
        common::write_lf(md, &to_markdown(&results)?)?;
    }
    let _ = writeln!(out, "ADBLOCK PROOF: {}", if ok { "MEASURED" } else { "INVALID" });
    Ok(if ok { 0 } else { 1 })
}
