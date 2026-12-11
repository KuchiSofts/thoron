// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-cosmetic-check`: native ad blocking, scriptlets and hide rules, checked end to end
//! and offline (ROADMAP P5.20): a site of the bundled lists with a simple scriptlet rule and a simple hide rule, and
//! two class names of generic rules, in four modes (control, native, frame, site-off). The whole text is
//! [`crate::texts::COSMETIC_DOC`]. What other checks share of it (the warm-up page, the words that keep a host
//! out of a report, the two https-first features) is in thoron-qa.

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Text, Value};
use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, full, get, get_text, Stop};
use crate::Options;

pub const MODES: [&str; 4] = ["control", "native", "frame", "site-off"];
pub const MARKER: &str = "! thoron-list: ";
static SCRIPTLET_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"([a-z0-9.-]+)##\+js\((?:set|set-constant), ([A-Za-z_][A-Za-z0-9_]*), (true|false)\)"));
static HIDE_RE: LazyLock<Regex> = LazyLock::new(|| full(r"([a-z0-9.-]+)##([.#][A-Za-z][A-Za-z0-9_-]*)"));
static GENERIC_RE: LazyLock<Regex> = LazyLock::new(|| full(r"##\.([a-z][a-z0-9-]{5,40})"));
pub const RESULT_TIMEOUT_S: f64 = 60.0;
/// The page adds its second generic element this long after it has loaded.
pub const LATE_ELEMENT_MS: u32 = 1000;
/// And reports this long after: the browser looks again 1 s and 3 s after the load.
pub const REPORT_AFTER_MS: u32 = 6000;
pub const MAX_CANDIDATES: usize = 5;

/// `generic_classes()`: the first two class names with a plain generic hide rule (`##.name`).
pub fn generic_classes(lists_text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for line in common::lines(lists_text) {
        if let Some(m) = GENERIC_RE.captures(line) {
            if !names.iter().any(|n| n == &m[1]) {
                names.push(m[1].to_string());
                if names.len() == 2 {
                    break;
                }
            }
        }
    }
    names
}

/// `candidates()`: sites with a simple scriptlet rule and a simple hide rule, by name, each with the two class
/// names for the generic part of the check. Nothing without two generic class rules.
pub fn candidates(lists_text: &str) -> Vec<Value> {
    let generic = generic_classes(lists_text);
    if generic.len() < 2 {
        return Vec::new();
    }
    let mut scriptlets: Map = Map::new();
    let mut hides: Map = Map::new();
    for line in common::lines(lists_text) {
        if let Some(m) = SCRIPTLET_RE.captures(line) {
            if !scriptlets.contains_key(&m[1]) {
                scriptlets.insert(m[1].to_string().into(), json!([&m[2], &m[3]]));
            }
        } else if let Some(m) = HIDE_RE.captures(line) {
            if !hides.contains_key(&m[1]) {
                hides.insert(m[1].to_string().into(), json!(&m[2]));
            }
        }
    }
    let mut both: Vec<&Text> = scriptlets.keys().filter(|host| hides.contains_key(*host)).collect();
    both.sort();
    let mut out = Vec::new();
    for host in both {
        if NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
            continue;
        }
        out.push(
            json!({"host": host, "property": scriptlets[host][0], "value": scriptlets[host][1],
                        "selector": hides[host], "generic": generic[0], "late": generic[1]}),
        );
    }
    out
}

/// `page_html()`: the page that reads the scriptlet's property first, holds the site's element and the first
/// generic one, adds the second a second after it has loaded, and reports to /result.
pub fn page_html(c: &Value) -> String {
    let selector = get_text(c, "selector");
    let prop = common::quoted(&get_text(c, "property"));
    let sel = common::quoted(&selector);
    let attr = match selector.strip_prefix('#') {
        Some(id) => format!("id=\"{id}\""),
        None => format!("class=\"{}\"", selector.get(1..).unwrap_or("")),
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron cosmetic check</title>\
         <script>window.__early = String(window[{prop}]);</script></head><body>\
         <div {attr} style=\"height:40px;width:200px\">ad</div>\
         <div class=\"{}\" id=\"thoron-generic\" style=\"height:40px;width:200px\">ad</div>\
         <script>const gone = (e) => !!e && getComputedStyle(e).display === 'none';\
         addEventListener('load', () => {{\
         setTimeout(() => {{ const late = document.createElement('div'); late.id = 'thoron-late';\
         late.className = {}; late.style.height = '40px'; late.textContent = 'ad';\
         document.body.appendChild(late); }}, {LATE_ELEMENT_MS});\
         setTimeout(() => {{\
         const el = document.querySelector({sel});\
         fetch('/result', {{method: 'POST', body: JSON.stringify({{early: window.__early, \
         hidden: gone(el), height: el.offsetHeight, generic: gone(document.getElementById('thoron-generic')), \
         late: gone(document.getElementById('thoron-late'))}})}});\
         }}, {REPORT_AFTER_MS}); }});</script></body></html>",
        get_text(c, "generic"),
        common::quoted(&get_text(c, "late")),
    )
}

/// `parent_html()`: a page on 127.0.0.1 with the candidate's page in a frame.
pub fn parent_html(host: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron cosmetic check, frame</title></head>\
         <body><iframe src=\"http://{host}/check.html?frame=1\" width=\"400\" height=\"200\"></iframe></body></html>"
    )
}

/// `problems()`: what is wrong with the page's result in a mode; a ValueError for a mode that is not one.
pub fn problems(mode: &str, c: &Value, result: Option<&Value>) -> Result<Vec<String>> {
    let Some(result) = result.filter(|r| r.is_object()) else {
        return Ok(vec!["the page gave no result".into()]);
    };
    let early = get(result, "early");
    let hidden = py::truthy_of(get(result, "hidden"));
    let generic = py::truthy_of(get(result, "generic"));
    let late = py::truthy_of(get(result, "late"));
    let property = get_text(c, "property");
    let mut out = Vec::new();
    match mode {
        "native" | "frame" => {
            if !py::eq_of(early, get(c, "value").unwrap_or(&Value::Null)) {
                out.push(format!(
                    "the scriptlet did not run before the page's first script: {property} was {}, not {}",
                    py::repr_of(early),
                    py::repr_of(get(c, "value"))
                ));
            }
            if !hidden {
                out.push(format!("the element {} is not hidden", get_text(c, "selector")));
            }
            if !generic {
                out.push(format!(
                    "the element of the generic rule ##.{} is not hidden",
                    get_text(c, "generic")
                ));
            }
            if !late {
                out.push(format!(
                    "the element of the generic rule ##.{}, added later by the page, is not hidden",
                    get_text(c, "late")
                ));
            }
        }
        "control" | "site-off" => {
            if !py::eq_of(early, &json!("undefined")) {
                out.push(format!(
                    "a scriptlet ran though blocking is off here: {property} was {}",
                    py::repr_of(early)
                ));
            }
            if hidden {
                out.push(format!(
                    "the element {} is hidden though blocking is off here",
                    get_text(c, "selector")
                ));
            }
            if generic || late {
                out.push("an element of a generic rule is hidden though blocking is off here".into());
            }
        }
        other => return Err(Error::Value(other.to_string())),
    }
    Ok(out)
}

fn send(reply: &mut Responder, code: u16, ctype: &str, body: &[u8]) {
    reply.send_response(code);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

type Posted = Arc<Mutex<Option<Value>>>;

fn page_server(c: &Value) -> Result<(Server, Posted)> {
    let posted: Posted = Arc::new(Mutex::new(None));
    let (c, result) = (c.clone(), posted.clone());
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        if request.method == "POST" {
            let Some(length) = common::content_length(request) else {
                reply.abort();
                return;
            };
            if request.path != "/result" || length > 65536 {
                send(reply, 404, "text/plain", b"refused");
                return;
            }
            if let Some(data) = common::posted_json(request).filter(Value::is_object) {
                *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(data);
            }
            send(reply, 200, "text/plain", b"ok");
            return;
        }
        let (path, _) = match common::urlsplit(&request.path) {
            Ok(split) => split,
            // urlsplit's ValueError: Python's handler raised
            Err(text) => return reply.fail(format!("ValueError: {text}")),
        };
        let host = common::host_of(request);
        let html = "text/html; charset=utf-8";
        if path == "/check.html" && host == get_text(&c, "host") {
            send(reply, 200, html, page_html(&c).as_bytes());
        } else if path == "/parent.html" && host == "127.0.0.1" {
            send(reply, 200, html, parent_html(&get_text(&c, "host")).as_bytes());
        } else if path == "/warm.html" && host == "127.0.0.1" {
            send(reply, 200, html, WARM_HTML.as_bytes());
        } else {
            send(reply, 404, "text/plain", b"not found");
        }
    })?;
    Ok((server, posted))
}

/// `run_mode()`: the candidate's page loaded in one mode; what was found.
pub fn run_mode(browser: &Path, work: &Path, c: &Value, mode: &str, err: &mut dyn Write) -> Result<Value> {
    let profile = common::mkdtemp(&format!("cosmetic-{mode}-"), work)?;
    let (server, posted) = page_server(c)?;
    let server_port = server.port();
    let host = get_text(c, "host");
    let mut proc = launch(browser, &profile, server_port, &[&host], mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<Option<Value>> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, std::slice::from_ref(&host))?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        let url = if mode == "frame" {
            format!("http://127.0.0.1:{server_port}/parent.html")
        } else {
            format!("http://{host}/check.html")
        };
        open(devtools, &url)?;
        let deadline = py::monotonic() + RESULT_TIMEOUT_S;
        while posted.lock().unwrap_or_else(|e| e.into_inner()).is_none() && py::monotonic() < deadline {
            py::sleep(0.2);
        }
        Ok(posted.lock().unwrap_or_else(|e| e.into_inner()).clone())
    })();
    let result = match ran {
        Ok(result) => result,
        Err(e) if common::caught(&e) => {
            let _ = writeln!(err, "{mode}: {e}");
            None
        }
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let found = problems(mode, c, result.as_ref())?;
    Ok(json!({"mode": mode, "passed": found.is_empty(), "problems": found, "result": result}))
}

/// `run_all()`: the first candidate whose page loads with blocking off, in every mode.
pub fn run_all(
    browser: &Path,
    work: &Path,
    lists_file: &Path,
    err: &mut dyn Write,
) -> std::result::Result<Value, Stop> {
    let found = candidates(&common::read_text(lists_file)?);
    if found.is_empty() {
        return Err(Stop::Exit(format!(
            "{} has no site with both a simple scriptlet rule and a simple hide rule",
            common::py_path(lists_file)
        )));
    }
    std::fs::create_dir_all(work)?;
    for c in found.iter().take(MAX_CANDIDATES) {
        let control = run_mode(browser, work, c, "control", err)?;
        if control.get("result").is_none_or(Value::is_null) {
            // the name cannot be used (the browser forces https for it, say)
            continue;
        }
        let mut results = vec![control];
        for mode in MODES.iter().filter(|m| **m != "control") {
            results.push(run_mode(browser, work, c, mode, err)?);
        }
        return Ok(json!({"site": c, "results": results}));
    }
    Err(Stop::Exit(
        "no candidate site could be loaded at all, even with blocking off".into(),
    ))
}

/// `main()`: the run, its JSON, and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists = common::lists_file(a.lists.as_deref(), &a.browser);
    let result = match run_all(&a.browser, &a.work, &lists, err) {
        Ok(result) => result,
        Err(stop) => return common::ended(err, stop),
    };
    let _ = writeln!(out, "{}", py::dumps_indent(&result, 2));
    let ok = common::items(get(&result, "results").unwrap_or(&Value::Null))
        .iter()
        .all(|r| py::truthy_of(get(r, "passed")));
    let _ = writeln!(out, "COSMETIC CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}
