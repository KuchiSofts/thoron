// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-redirect-check`: native ad blocking, redirects, checked end to end and offline
//! (ROADMAP P5.25): a page whose requests all meet a redirect first (to the ad host, to an address with a parameter the
//! lists take out, within the site), a landing page and a site that insists on its parameter, in three modes
//! (control, native, site-off). The whole text is [`crate::texts::REDIRECT_DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::{launch, navigate, GIF};
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, get, Stop};
use crate::{syntax, Options};

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
/// A site no list names.
pub const PAGE_HOST: &str = "redirect-check.test";
/// EasyList blocks every request to it.
pub use thoron_browser_checks::mv2_check::AD_HOST;
pub const AD_PATHS: [&str; 5] = ["/ad.js", "/ad.gif", "/data.json", "/frame.html", "/ad2.js"];
pub const CLEANED_PATHS: [&str; 3] = ["/data.json", "/inner.html", "/landing.html"];
pub const RESULTS: [&str; 3] = ["page", "landing", "insist"];
pub const RESULT_TIMEOUT_S: f64 = 60.0;
pub const REPORT_AFTER_MS: u32 = 2500;

/// Where each hop sends the browser; {dirty} is the query with the parameter. The names say nothing about ads,
/// so no list rule matches the hop itself.
pub const HOPS: [(&str, &str); 11] = [
    ("far-script", "http://pagead2.googlesyndication.com/ad.js"),
    ("far-image", "http://pagead2.googlesyndication.com/ad.gif"),
    ("far-data", "http://pagead2.googlesyndication.com/data.json"),
    ("far-frame", "http://pagead2.googlesyndication.com/frame.html"),
    ("chain", "/hop?to=far-chain"),
    ("far-chain", "http://pagead2.googlesyndication.com/ad2.js"),
    ("clean-data", "/data.json?{dirty}"),
    ("clean-frame", "/inner.html?{dirty}"),
    ("landing", "/landing.html?{dirty}"),
    ("ok-script", "/ok.js"),
    ("ok-image", "/shape.gif"),
];

/// `dirty()`: the query with the parameter.
pub fn dirty(name: &str) -> String {
    format!("{name}=abc&keep=1")
}

/// `hop_target()`: the Location a hop answers with; a KeyError for a hop that is not one.
pub fn hop_target(to: &str, name: &str) -> Result<String> {
    HOPS.iter()
        .find(|(hop, _)| *hop == to)
        .map(|(_, target)| target.replace("{dirty}", &dirty(name)))
        .ok_or_else(|| Error::key(to))
}

/// `page_html()`: the page whose requests all meet a redirect first. It reports to /result/page.
pub fn page_html() -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron redirect check</title></head><body>\
         <script src=\"/hop?to=ok-script\"></script>\
         <script src=\"/hop?to=far-script\"></script>\
         <script src=\"/hop?to=chain\"></script>\
         <img id=\"ok-image\" src=\"/hop?to=ok-image\" width=\"1\" height=\"1\" alt=\"\">\
         <img src=\"/hop?to=far-image\" width=\"1\" height=\"1\" alt=\"\">\
         <iframe src=\"/hop?to=far-frame\" width=\"100\" height=\"50\"></iframe>\
         <iframe src=\"/hop?to=clean-frame\" width=\"100\" height=\"50\"></iframe>\
         <script>fetch('/hop?to=far-data').catch(() => {{}});\
         fetch('/hop?to=clean-data').catch(() => {{}});\
         addEventListener('load', () => setTimeout(() => fetch('/result/page', {{method: 'POST', \
         body: JSON.stringify({{okScript: window.okScript === true, \
         okImage: document.getElementById('ok-image').naturalWidth > 0, \
         adScript: window.adScript === true}})}}), {REPORT_AFTER_MS}));\
         </script></body></html>"
    )
}

/// `report_html()`: a page that reports the address it was loaded with to /result/<name>.
pub fn report_html(name: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <title>Thoron redirect check, {name}</title></head><body><p>{name}</p>\
         <script>fetch('/result/{name}', {{method: 'POST', \
         body: JSON.stringify({{search: location.search}})}});</script></body></html>"
    )
}

/// `problems()`: what is wrong with the results and with what the server saw (`seen`: "ad", the paths asked of
/// the ad host; "page", each path of the site with the queries it was asked with); a ValueError for a mode that is
/// not one.
pub fn problems(mode: &str, name: &str, results: &Value, seen: &Value) -> Result<Vec<String>> {
    if !MODES.contains(&mode) {
        return Err(Error::Value(mode.to_string()));
    }
    let Some(page) = get(results, "page").filter(|p| p.is_object()) else {
        return Ok(vec!["the page gave no result".into()]);
    };
    let on = mode == "native";
    let off = "though blocking is off here";
    let (with_parameter, clean) = (dirty(name), "keep=1".to_string());
    let mut out = Vec::new();
    let site = get(seen, "page").cloned().unwrap_or(json!({}));
    let ad = get(seen, "ad").cloned().unwrap_or(json!([]));
    // A request that was blocked before its redirect would look like a redirect that was blocked.
    let asked = get(&site, "/hop").cloned().unwrap_or(json!([]));
    for (to, _) in HOPS {
        if !common::contains_value(&asked, &json!(format!("to={to}"))) {
            out.push(format!(
                "the hop {to} was never asked for, so its redirect was not judged"
            ));
        }
    }
    for (flag, what) in [("okScript", "script"), ("okImage", "image")] {
        if !py::truthy_of(get(page, flag)) {
            out.push(format!(
                "a harmless redirect was broken: the {what} redirected within the site did not load"
            ));
        }
    }
    let reached: Vec<&str> = AD_PATHS
        .iter()
        .copied()
        .filter(|path| common::contains_value(&ad, &json!(path)))
        .collect();
    if on {
        out.extend(
            reached
                .iter()
                .map(|path| format!("a redirect reached the ad host: {path}")),
        );
        if py::truthy_of(get(page, "adScript")) {
            out.push("the ad host's script ran".into());
        }
    } else {
        out.extend(
            AD_PATHS
                .iter()
                .filter(|path| !reached.contains(path))
                .map(|path| format!("a redirect to the ad host was not followed {off}: {path}")),
        );
        if !py::truthy_of(get(page, "adScript")) {
            out.push(format!("the ad host's script did not run {off}"));
        }
    }
    let want = if on { clean.clone() } else { with_parameter.clone() };
    for path in CLEANED_PATHS {
        let asked = get(&site, path);
        let wrong = match asked {
            Some(queries) if py::truthy(queries) => {
                common::items(queries).iter().any(|query| !py::eq(query, &json!(want)))
            }
            _ => true,
        };
        if wrong {
            out.push(format!(
                "after a redirect the server was asked for {path} with {}, not {}",
                py::repr_of(asked),
                common::repr(&want)
            ));
        }
    }
    // `(results.get("landing") or {}).get("search")`: Python's get on what the page posted
    let landing = common::pget(&common::get_object(results, "landing"), "search")?.cloned();
    let wanted = format!("?{want}");
    if !py::eq_of(landing.as_ref(), &json!(wanted)) {
        out.push(format!(
            "after a redirect the page sees the address ending {}, not {}",
            py::repr_of(landing.as_ref()),
            common::repr(&wanted)
        ));
    }
    // `(results.get("insist") or {}).get("search")`: Python's get on what the page posted
    let insist = common::pget(&common::get_object(results, "insist"), "search")?.cloned();
    let insisted = get(&site, "/insist.html").cloned().unwrap_or(json!([]));
    if !py::eq_of(insist.as_ref(), &json!(format!("?{with_parameter}"))) {
        out.push(format!(
            "the site that insists on its parameter did not load as it wants: {}",
            py::repr_of(insist.as_ref())
        ));
    } else if on && !common::contains_value(&insisted, &json!(clean)) {
        out.push("the site that insists on its parameter was never asked for the clean address".into());
    }
    Ok(out)
}

#[derive(Default)]
struct State {
    results: Map,
    ad: BTreeSet<String>,
    page: Map,
}

impl State {
    fn seen(&self) -> Value {
        json!({"ad": self.ad.iter().collect::<Vec<_>>(), "page": self.page})
    }
}

fn send(reply: &mut Responder, code: u16, ctype: &str, body: &[u8], location: Option<&str>) {
    reply.send_response(code);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    reply.send_header("Access-Control-Allow-Origin", "*");
    if let Some(location) = location.filter(|l| !l.is_empty()) {
        reply.send_header("Location", location);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

fn page_server(name: &str) -> Result<(Server, Arc<Mutex<State>>)> {
    let state = Arc::new(Mutex::new(State::default()));
    let (name, shared) = (name.to_string(), state.clone());
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
        if request.method == "POST" {
            let Some(length) = common::content_length(request) else {
                reply.abort();
                return;
            };
            let kind = request.path.strip_prefix("/result/");
            let Some(kind) = kind.filter(|k| RESULTS.contains(k) && length <= 65536) else {
                send(reply, 404, "text/plain", b"refused", None);
                return;
            };
            if let Some(data) = common::posted_json(request).filter(Value::is_object) {
                lock().results.insert(kind.to_string().into(), data);
            }
            send(reply, 200, "text/plain", b"ok", None);
            return;
        }
        let (path, query) = match common::urlsplit(&request.path) {
            Ok(split) => split,
            // urlsplit's ValueError: Python's handler raised
            Err(text) => return reply.fail(format!("ValueError: {text}")),
        };
        let host = common::host_of(request);
        let html = "text/html; charset=utf-8";
        if host == AD_HOST {
            lock().ad.insert(path.clone());
            if path.ends_with(".js") {
                send(reply, 200, "text/javascript", b"window.adScript = true;", None);
            } else if path.ends_with(".gif") {
                send(reply, 200, "image/gif", GIF, None);
            } else if path.ends_with(".json") {
                send(reply, 200, "application/json", b"{}", None);
            } else {
                send(reply, 200, html, b"<!doctype html><title>ad</title><p>ad</p>", None);
            }
        } else if host == PAGE_HOST {
            {
                let mut state = lock();
                let queries = state.page.entry(path.clone()).or_insert_with(|| json!([]));
                if let Value::List(list) = queries {
                    list.push(json!(query));
                }
            }
            let to = common::query_value(&query, "to").unwrap_or_default();
            match path.as_str() {
                "/hop" if HOPS.iter().any(|(hop, _)| *hop == to) => {
                    let target = hop_target(&to, &name).unwrap_or_default();
                    send(reply, 302, "text/plain", b"redirect", Some(&target));
                }
                "/page.html" => send(reply, 200, html, page_html().as_bytes(), None),
                "/landing.html" => send(reply, 200, html, report_html("landing").as_bytes(), None),
                "/insist.html" => {
                    if query.contains(&format!("{name}=")) {
                        send(reply, 200, html, report_html("insist").as_bytes(), None);
                    } else {
                        // this site wants its parameter back
                        let back = format!("/insist.html?{}", dirty(&name));
                        send(reply, 302, "text/plain", b"redirect", Some(&back));
                    }
                }
                "/inner.html" => send(
                    reply,
                    200,
                    html,
                    b"<!doctype html><title>inner</title><p>inner</p>",
                    None,
                ),
                "/data.json" => send(reply, 200, "application/json", b"{}", None),
                "/ok.js" => send(reply, 200, "text/javascript", b"window.okScript = true;", None),
                "/shape.gif" => send(reply, 200, "image/gif", GIF, None),
                _ => send(reply, 404, "text/plain", b"not found", None),
            }
        } else if path == "/warm.html" && host == "127.0.0.1" {
            send(reply, 200, html, WARM_HTML.as_bytes(), None);
        } else {
            send(reply, 404, "text/plain", b"not found", None);
        }
    })?;
    Ok((server, state))
}

/// `run_mode()`: the page and the two addresses opened in one mode; what was found.
pub fn run_mode(browser: &Path, work: &Path, name: &str, mode: &str, err: &mut dyn Write) -> Result<Value> {
    let profile = common::mkdtemp(&format!("redirect-{mode}-"), work)?;
    let (server, state) = page_server(name)?;
    let server_port = server.port();
    let mut proc = launch(
        browser,
        &profile,
        server_port,
        &[PAGE_HOST, AD_HOST],
        mode != "control",
        &[],
    )?;
    let mut port = None;
    let ran = (|| -> Result<(Value, Value)> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &[PAGE_HOST.to_string()])?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        for path in [
            "/page.html".to_string(),
            "/hop?to=landing".to_string(),
            format!("/insist.html?{}", dirty(name)),
        ] {
            navigate(devtools, &format!("http://{PAGE_HOST}{path}"))?;
        }
        let deadline = py::monotonic() + RESULT_TIMEOUT_S;
        while state.lock().unwrap_or_else(|e| e.into_inner()).results.len() < RESULTS.len()
            && py::monotonic() < deadline
        {
            py::sleep(0.2);
        }
        py::sleep(1.0); // the last requests of the page
        let state = state.lock().unwrap_or_else(|e| e.into_inner());
        Ok((Value::Map(state.results.clone()), state.seen()))
    })();
    let (results, seen) = match ran {
        Ok(found) => found,
        Err(e) if common::caught(&e) => {
            let _ = writeln!(err, "{mode}: {e}");
            (json!({}), json!({"ad": [], "page": {}}))
        }
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let found = problems(mode, name, &results, &seen)?;
    Ok(json!({"mode": mode, "passed": found.is_empty(), "problems": found, "results": results, "seen": seen}))
}

/// `run_all()`: the parameter of the lists' first `$removeparam` rule for every site, in every mode.
pub fn run_all(
    browser: &Path,
    work: &Path,
    lists_file: &Path,
    err: &mut dyn Write,
) -> std::result::Result<Value, Stop> {
    let found = syntax::cases(&common::read_text(lists_file)?);
    let Some(case) = found.get("removeparam").filter(|c| py::truthy(c)) else {
        return Err(Stop::Exit(format!(
            "{} has no `$removeparam=name` rule for every site",
            common::py_path(lists_file)
        )));
    };
    let name = case.get("name").map(py::str).ok_or_else(|| Error::key("name"))?;
    std::fs::create_dir_all(work)?;
    let mut results = Vec::new();
    for mode in MODES {
        results.push(run_mode(browser, work, &name, mode, err)?);
    }
    Ok(json!({"parameter": name, "ad_host": AD_HOST, "results": results}))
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
    let _ = writeln!(out, "REDIRECT CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}
