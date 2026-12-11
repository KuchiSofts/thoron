// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-worker-check`: native ad blocking, the scripts workers start from, prefetches and
//! WebSockets, checked offline (ROADMAP P5.27, P5.29): a page on 127.0.0.1 that starts a worker and a shared
//! worker from a path the lists block, a service worker that imports from the ad host, a prefetch, and two
//! WebSockets, in three modes (control, native, site-off). The whole text is [`crate::texts::WORKER_DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine;
use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_common::sha1;
use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, full, get, Stop};
use crate::Options;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const SITE: &str = "127.0.0.1";
/// EasyList blocks every request to it.
pub use thoron_browser_checks::mv2_check::AD_HOST;
/// A rule that is nothing but a script's path.
static PLAIN_PATH_RE: LazyLock<Regex> = LazyLock::new(|| full(r"/[a-z0-9_/-]+\.js"));
pub const RESULT_TIMEOUT_S: f64 = 60.0;
pub const REPORT_AFTER_MS: u32 = 5000;

/// `websocket_accept()`: the Sec-WebSocket-Accept value that answers a handshake's Sec-WebSocket-Key (RFC 6455).
pub fn websocket_accept(key: &str) -> String {
    let digest = sha1::digest(format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes());
    base64::engine::general_purpose::STANDARD.encode(digest)
}

/// `blocked_path()`: the first rule that is only a script's path: the lists block it on every site.
pub fn blocked_path(lists_text: &str) -> Option<String> {
    common::lines(lists_text)
        .into_iter()
        .find(|line| PLAIN_PATH_RE.is_match(line))
        .map(str::to_string)
}

/// `service_worker_js()`: a service worker that imports a script from the ad host and goes on without it.
pub fn service_worker_js() -> String {
    format!(
        "try {{ importScripts('http://{AD_HOST}/sw-import.js'); }} catch (e) {{ self.importRefused = true; }}\n\
         self.addEventListener('install', () => self.skipWaiting());\n"
    )
}

/// `page_html()`: the page that starts every kind of worker and a prefetch. It reports to /result/page.
pub fn page_html(path: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron worker check</title>\
         <link rel=\"prefetch\" href=\"http://{AD_HOST}/prefetch.js\" as=\"script\"></head><body><p>workers</p>\
         <script>const out = {{plainWorker: false, moduleWorker: false, registered: false, \
         blockedWorker: 'silent', blockedShared: 'silent', plainSocket: 'silent', adSocket: 'silent'}};\
         const watch = (name, socket) => {{\
         socket.onopen = () => {{ out[name] = 'open'; socket.close(); }};\
         socket.onerror = () => {{ if (out[name] !== 'open') {{ out[name] = 'failed'; }} }}; }};\
         try {{ watch('plainSocket', new WebSocket('ws://' + location.host + '/plain-socket')); }} \
         catch (e) {{ out.plainSocket = 'failed'; }}\
         try {{ watch('adSocket', new WebSocket('ws://{AD_HOST}/ad-socket')); }} \
         catch (e) {{ out.adSocket = 'failed'; }}\
         const plain = new Worker('/plain-worker.js');\
         plain.onmessage = () => {{ out.plainWorker = true; }};\
         const module = new Worker('/module-worker.js', {{type: 'module'}});\
         module.onmessage = (e) => {{ out.moduleWorker = e.data === 'ran with its import'; }};\
         const worker = new Worker('{path}?kind=worker');\
         worker.onmessage = () => {{ out.blockedWorker = 'ran'; }};\
         worker.onerror = () => {{ out.blockedWorker = 'failed'; }};\
         try {{ const shared = new SharedWorker('{path}?kind=shared');\
         shared.port.onmessage = () => {{ out.blockedShared = 'ran'; }};\
         shared.onerror = () => {{ out.blockedShared = 'failed'; }};\
         shared.port.start(); }} catch (e) {{ out.blockedShared = 'failed'; }}\
         navigator.serviceWorker.register('/service.js').then(() => {{ out.registered = true; }}, () => {{}});\
         addEventListener('load', () => setTimeout(() => fetch('/result/page', {{method: 'POST', \
         body: JSON.stringify(out)}}), {REPORT_AFTER_MS}));\
         </script></body></html>"
    )
}

/// True or False, as Python writes a bool.
fn word(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// `problems()`: what is wrong with the page's result and with what the server saw (`seen`: "ad", the paths
/// asked of the ad host; "page", each path of the site with its queries); a ValueError for a mode that is not one.
pub fn problems(mode: &str, path: &str, result: Option<&Value>, seen: &Value) -> Result<Vec<String>> {
    if !MODES.contains(&mode) {
        return Err(Error::Value(mode.to_string()));
    }
    let Some(result) = result.filter(|r| r.is_object()) else {
        return Ok(vec!["the page gave no result".into()]);
    };
    let on = mode == "native";
    let off = "though blocking is off here";
    let ad = get(seen, "ad").cloned().unwrap_or(json!([]));
    let mut out = Vec::new();
    if !py::truthy_of(get(result, "plainWorker")) {
        out.push("the plain worker did not start".to_string());
    }
    if !py::truthy_of(get(result, "moduleWorker")) {
        out.push("the module worker did not start, or did not get the file it imports".into());
    }
    if !py::truthy_of(get(result, "registered")) {
        out.push("the site's own service worker was not registered".into());
    }
    if !py::eq_of(get(result, "plainSocket"), &json!("open")) {
        out.push(format!(
            "the plain WebSocket to the site itself did not open ({})",
            py::str_of(get(result, "plainSocket"))
        ));
    }
    let heard = common::contains_value(&ad, &json!("/ad-socket"));
    let state = get(result, "adSocket");
    let open = py::eq_of(state, &json!("open"));
    if on && (heard || open) {
        out.push(format!(
            "the WebSocket to the ad host was opened (the server heard of it: {}, socket: {})",
            word(heard),
            py::str_of(state)
        ));
    }
    if !on && (!heard || !open) {
        out.push(format!(
            "the WebSocket to the ad host did not open {off} (the server heard of it: {}, socket: {})",
            word(heard),
            py::str_of(state)
        ));
    }
    let asked = get(seen, "page")
        .and_then(|p| get(p, path))
        .cloned()
        .unwrap_or(json!([]));
    for (kind, flag, what) in [
        ("kind=worker", "blockedWorker", "worker"),
        ("kind=shared", "blockedShared", "shared worker"),
    ] {
        let fetched = common::contains_value(&asked, &json!(kind));
        let state = get(result, flag);
        let ran = py::eq_of(state, &json!("ran"));
        if on && (fetched || ran) {
            out.push(format!(
                "the {what}'s script {path} was fetched or ran (fetched: {}, worker: {})",
                word(fetched),
                py::str_of(state)
            ));
        }
        if !on && (!fetched || !ran) {
            out.push(format!(
                "the {what} did not start {off} (fetched: {}, worker: {})",
                word(fetched),
                py::str_of(state)
            ));
        }
    }
    for (ad_path, what) in [
        (
            "/sw-import.js",
            "the script the service worker imports from the ad host",
        ),
        ("/prefetch.js", "the prefetch of a script on the ad host"),
    ] {
        let fetched = common::contains_value(&ad, &json!(ad_path));
        if on && fetched {
            out.push(format!("{what} was fetched"));
        }
        if !on && !fetched {
            out.push(format!("{what} was not fetched {off}"));
        }
    }
    Ok(out)
}

#[derive(Default)]
struct State {
    result: Option<Value>,
    ad: BTreeSet<String>,
    page: Map,
}

impl State {
    fn seen(&self) -> Value {
        json!({"ad": self.ad.iter().collect::<Vec<_>>(), "page": self.page})
    }

    fn asked(&mut self, path: &str, query: &str) {
        if let Value::List(list) = self.page.entry(path.to_string()).or_insert_with(|| json!([])) {
            list.push(json!(query));
        }
    }
}

fn send(reply: &mut Responder, code: u16, ctype: &str, body: &[u8]) {
    reply.send_response(code);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    reply.send_header("Access-Control-Allow-Origin", "*");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

/// `_open_socket()`: answers a WebSocket handshake, then waits until the page closes the connection.
fn open_socket(reply: &mut Responder, key: &str) {
    reply.send_response_message(101, Some("Switching Protocols"));
    reply.send_header("Upgrade", "websocket");
    reply.send_header("Connection", "Upgrade");
    reply.send_header("Sec-WebSocket-Accept", &websocket_accept(key));
    if reply.end_headers().is_err() {
        return;
    }
    reply.close_connection();
    reply.drain(10.0);
}

fn page_server(path: &str) -> Result<(Server, Arc<Mutex<State>>)> {
    let state = Arc::new(Mutex::new(State::default()));
    let (path, shared) = (path.to_string(), state.clone());
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
        if request.method == "POST" {
            let Some(length) = common::content_length(request) else {
                reply.abort();
                return;
            };
            if request.path != "/result/page" || length > 65536 {
                send(reply, 404, "text/plain", b"refused");
                return;
            }
            if let Some(data) = common::posted_json(request).filter(Value::is_object) {
                lock().result = Some(data);
            }
            send(reply, 200, "text/plain", b"ok");
            return;
        }
        let (url_path, query) = match common::urlsplit(&request.path) {
            Ok(split) => split,
            // urlsplit's ValueError: Python's handler raised
            Err(text) => return reply.fail(format!("ValueError: {text}")),
        };
        let host = common::host_of(request);
        let (script, html) = ("text/javascript", "text/html; charset=utf-8");
        let socket = request.header("Upgrade").unwrap_or("").to_lowercase() == "websocket";
        let key = request.header("Sec-WebSocket-Key").unwrap_or("").to_string();
        if host == AD_HOST {
            lock().ad.insert(url_path.clone());
            if socket {
                open_socket(reply, &key);
            } else {
                send(reply, 200, script, b"self.adScript = true;");
            }
        } else if host == SITE && socket {
            lock().asked(&url_path, &query);
            open_socket(reply, &key);
        } else if host != SITE {
            send(reply, 404, "text/plain", b"not found");
        } else if url_path == "/warm.html" {
            send(reply, 200, html, WARM_HTML.as_bytes());
        } else {
            lock().asked(&url_path, &query);
            match url_path.as_str() {
                "/kinds.html" => send(reply, 200, html, page_html(&path).as_bytes()),
                "/plain-worker.js" => send(reply, 200, script, b"postMessage('ran');"),
                "/module-worker.js" => send(
                    reply,
                    200,
                    script,
                    b"import {said} from './module-part.js'; postMessage(said);",
                ),
                "/module-part.js" => send(reply, 200, script, b"export const said = 'ran with its import';"),
                "/service.js" => send(reply, 200, script, service_worker_js().as_bytes()),
                p if p == path && query == "kind=shared" => {
                    send(reply, 200, script, b"onconnect = (e) => e.ports[0].postMessage('ran');")
                }
                p if p == path => send(reply, 200, script, b"postMessage('ran');"),
                _ => send(reply, 404, "text/plain", b"not found"),
            }
        }
    })?;
    Ok((server, state))
}

/// `run_mode()`: the page opened in one mode; what was found.
pub fn run_mode(browser: &Path, work: &Path, path: &str, mode: &str, err: &mut dyn Write) -> Result<Value> {
    let profile = common::mkdtemp(&format!("worker-{mode}-"), work)?;
    let (server, state) = page_server(path)?;
    let server_port = server.port();
    let mut proc = launch(browser, &profile, server_port, &[AD_HOST], mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<(Option<Value>, Value)> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &[SITE.to_string()])?;
        }
        if mode != "control" {
            // the engine loads when the first page asks for it: let one page go by first
            open(devtools, &format!("http://{SITE}:{server_port}/warm.html"))?;
            py::sleep(4.0);
        }
        open(devtools, &format!("http://{SITE}:{server_port}/kinds.html"))?;
        let deadline = py::monotonic() + RESULT_TIMEOUT_S;
        while state.lock().unwrap_or_else(|e| e.into_inner()).result.is_none() && py::monotonic() < deadline {
            py::sleep(0.2);
        }
        py::sleep(1.0);
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        Ok((state.result.clone(), state.seen()))
    })();
    let (result, seen) = match ran {
        Ok(found) => found,
        Err(e) if common::caught(&e) => {
            let _ = writeln!(err, "{mode}: {e}");
            (None, json!({"ad": [], "page": {}}))
        }
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let found = problems(mode, path, result.as_ref(), &seen)?;
    Ok(json!({"mode": mode, "passed": found.is_empty(), "problems": found, "result": result, "seen": seen}))
}

/// `run_all()`: the lists' first plain rule for a script's path, in every mode.
pub fn run_all(
    browser: &Path,
    work: &Path,
    lists_file: &Path,
    err: &mut dyn Write,
) -> std::result::Result<Value, Stop> {
    let Some(path) = blocked_path(&common::read_text(lists_file)?) else {
        return Err(Stop::Exit(format!(
            "{} has no plain rule for a script's path",
            common::py_path(lists_file)
        )));
    };
    std::fs::create_dir_all(work)?;
    let mut results = Vec::new();
    for mode in MODES {
        results.push(run_mode(browser, work, &path, mode, err)?);
    }
    Ok(json!({"blocked_path": path, "ad_host": AD_HOST, "results": results}))
}

/// `main()`: the run, its JSON, and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let browser = thoron_common::paths::resolve(&a.browser);
    let lists = common::lists_file(a.lists.as_deref(), &browser);
    let result = match run_all(&browser, &a.work, &lists, err) {
        Ok(result) => result,
        Err(stop) => return common::ended(err, stop),
    };
    let _ = writeln!(out, "{}", py::dumps_indent(&result, 2));
    let ok = common::items(get(&result, "results").unwrap_or(&Value::Null))
        .iter()
        .all(|r| py::truthy_of(get(r, "passed")));
    let _ = writeln!(out, "WORKER CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}
