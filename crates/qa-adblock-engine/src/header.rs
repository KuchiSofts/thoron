// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-header-check`: native ad blocking, `$header` rules, checked end to end and offline
//! (ROADMAP P5.26): real rules of the lists (a header by name, a header with a text, a redirect, a frame), each
//! with an answer that carries what the rule names and one that does not, in three modes (control, native,
//! site-off). The whole text is [`crate::texts::HEADER_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::{launch, navigate};
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Server};
use thoron_qa::py;

use crate::common::{self, full, get, get_text};
use crate::Options;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const KINDS: [&str; 4] = ["name", "value", "redirect", "frame"];
pub const SIDES: [&str; 2] = ["with", "without"];
pub const RESULT_TIMEOUT_S: f64 = 60.0;
/// The page reports this long after it has loaded.
pub const REPORT_AFTER_MS: u32 = 3500;
// ||host/*.min.js|$script,xhr,3p,header=name  and the same with  header=name:*text*
static NAME_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\|\|([a-z0-9.-]+)/\*\.min\.js\|\$script,xhr,3p,header=([a-z0-9-]+)"));
static VALUE_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\|\|([a-z0-9.-]+)/\*\.min\.js\|\$script,xhr,3p,header=([a-z0-9-]+):\*([a-z0-9.-]+)\*"));
/// A script of any ".com" site that is sent on to an address starting as the rule says.
static REDIRECT_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\|\|com/script/\*\.js\|\$script,3p,header=location:(https://[a-z]+\.)\*"));
/// A frame of a ".com" site with a long path of letters and digits, in a page of the sites the rule names.
static FRAME_RE: LazyLock<Regex> = LazyLock::new(|| {
    full(concat!(
        r"/\^https\?:\\/\\/\[a-z\]\{7,\}\\\.com\\/\[\+\\/0-9a-zA-Z\]\{19,\}\$/",
        r"\$frame,3p,match-case,header=([a-z0-9-]+),to=com,from=([a-z0-9.|~-]+)"
    ))
});
static SITE_RE: LazyLock<Regex> = LazyLock::new(|| full(r"[a-z]+"));
pub const FRAME_PATH: &str = "/A1b2C3d4E5f6G7h8I9j0";

fn sides(kind: &str, site: &str, path: &str, headers: Value, other_headers: Value) -> (Value, Value) {
    (
        json!({"host": format!("with-{kind}.{site}"), "path": path, "headers": headers}),
        json!({"host": format!("without-{kind}.{site}"), "path": path, "headers": other_headers}),
    )
}

fn header_map(name: &str, value: &str) -> Value {
    let mut map = Map::new();
    map.insert(name.to_string().into(), json!(value));
    Value::Map(map)
}

/// `cases()`: the first usable rule of each kind in the lists, as the two requests to make for it.
pub fn cases(lists_text: &str) -> Map {
    let mut out = Map::new();
    for line in common::lines(lists_text) {
        if let Some(m) = NAME_RE.captures(line).filter(|_| !out.contains_key("name")) {
            let (with, without) = sides("name", &m[1], "/lib.min.js", header_map(&m[2], "1"), json!({}));
            out.insert(
                "name".into(),
                json!({"type": "script", "with": with, "without": without}),
            );
        } else if let Some(m) = VALUE_RE.captures(line).filter(|_| !out.contains_key("value")) {
            let (name, text) = (&m[2], &m[3]);
            let link = name == "link";
            let with_value = if link {
                format!("<https://{text}/>;rel=preconnect")
            } else {
                text.to_string()
            };
            let without_value = if link {
                "<https://fonts.example/>;rel=preconnect"
            } else {
                "another value"
            };
            let (with, without) = sides(
                "value",
                &m[1],
                "/lib.min.js",
                header_map(name, &with_value),
                header_map(name, without_value),
            );
            out.insert(
                "value".into(),
                json!({"type": "script", "with": with, "without": without}),
            );
        } else if let Some(m) = REDIRECT_RE.captures(line).filter(|_| !out.contains_key("redirect")) {
            let (mut with, mut without) = sides("hop", "com", "/script/lib.js", json!({}), json!({}));
            // the address the browser is sent on to is one the local server answers; the rule looks for its text
            // anywhere in the header
            let with_host = get_text(&with, "host");
            let without_host = get_text(&without, "host");
            with["redirect"] = json!(format!("http://{with_host}/landed.js?from={}example", &m[1]));
            without["redirect"] = json!(format!("http://{without_host}/landed.js"));
            out.insert(
                "redirect".into(),
                json!({"type": "script", "with": with, "without": without}),
            );
        } else if let Some(m) = FRAME_RE.captures(line).filter(|_| !out.contains_key("frame")) {
            let sites: Vec<&str> = m[2].split('|').filter(|site| SITE_RE.is_match(site)).collect();
            if let Some(site) = sites.first() {
                out.insert(
                    "frame".into(),
                    json!({"type": "frame", "site": site,
                           "with": {"host": "withframe.com", "path": FRAME_PATH,
                                    "headers": header_map(&m[1], "FRA56-P1")},
                           "without": {"host": "plainframe.com", "path": FRAME_PATH, "headers": {}}}),
                );
            }
        }
    }
    KINDS
        .iter()
        .filter_map(|kind| out.get(*kind).map(|case| (kind.to_string(), case.clone())))
        .collect()
}

/// `page_host()`: the site of the page that asks: one the frame rule is for.
pub fn page_host(found: &Map) -> String {
    let site = found
        .get("frame")
        .and_then(|frame| get(frame, "site"))
        .map(py::str)
        .unwrap_or_else(|| "info".into());
    format!("hdr-check.{site}")
}

/// `hosts()`: the page's site and both sides' names of every case.
pub fn hosts(found: &Map) -> Vec<String> {
    let mut out = vec![page_host(found)];
    for case in found.values() {
        for side in SIDES {
            out.push(get_text(&case[side], "host"));
        }
    }
    out
}

/// `page_html()`: the page on another site that asks for both sides of every case and reports what became of
/// them.
pub fn page_html(found: &Map) -> String {
    let mut asks = String::new();
    for (kind, case) in found {
        for side in SIDES {
            let address = format!(
                "http://{}{}",
                get_text(&case[side], "host"),
                get_text(&case[side], "path")
            );
            asks += &format!(
                "{}({}, {});",
                get_text(case, "type"),
                common::quoted(&format!("{kind}:{side}")),
                common::quoted(&address)
            );
        }
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron header check</title></head><body>\
         <script>const results = {{}};\
         addEventListener('message', (e) => {{ if (typeof e.data === 'string') results[e.data] = 'loaded'; }});\
         function script(key, src) {{ const s = document.createElement('script'); s.src = src; \
         s.onload = () => {{ results[key] = 'loaded'; }}; s.onerror = () => {{ results[key] = 'blocked'; }}; \
         document.head.appendChild(s); }}\
         function frame(key, src) {{ results[key] = 'blocked'; const f = document.createElement('iframe'); \
         f.src = src; document.body.appendChild(f); }}\
         {asks}\
         addEventListener('load', () => setTimeout(() => \
         fetch('/result', {{method: 'POST', body: JSON.stringify(results)}}), {REPORT_AFTER_MS}));\
         </script></body></html>"
    )
}

/// Headers in order, a later one with the same name taking the place of the earlier (`{**a, **b}`).
pub type Headers = Vec<(String, String)>;

fn merge(headers: &mut Headers, more: &Value) {
    for (name, value) in more.as_object().into_iter().flatten() {
        let value = py::str(value);
        let name = name.to_string_lossy();
        match headers.iter_mut().find(|(k, _)| *k == name) {
            Some(slot) => slot.1 = value,
            None => headers.push((name, value)),
        }
    }
}

fn of(pairs: &[(&str, &str)]) -> Headers {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

/// `answer()`: what the local server answers a request with: the status, the headers and the body; Err with the
/// ValueError's words for a target (or a redirect it is compared with) urlsplit refuses.
pub fn answer(found: &Map, host: &str, target: &str) -> std::result::Result<(u16, Headers, Vec<u8>), String> {
    let (path, _) = common::urlsplit(target)?;
    let html = [("Content-Type", "text/html; charset=utf-8")];
    let script = [("Content-Type", "text/javascript")];
    if host == page_host(found) && path == "/page.html" {
        return Ok((200, of(&html), page_html(found).into_bytes()));
    }
    for (kind, case) in found {
        for side in SIDES {
            let asked = &case[side];
            if host != get_text(asked, "host") {
                continue;
            }
            let headers = get(asked, "headers").cloned().unwrap_or(json!({}));
            if target == get_text(asked, "path") {
                if let Some(redirect) = get(asked, "redirect") {
                    let mut out = Headers::new();
                    merge(&mut out, &headers);
                    merge(&mut out, &json!({"Location": redirect}));
                    return Ok((302, out, Vec::new()));
                }
                if get_text(case, "type") == "frame" {
                    let body = format!(
                        "<!doctype html><meta charset=\"utf-8\"><title>frame</title>\
                         <script>parent.postMessage(\"{kind}:{side}\", \"*\");</script>"
                    );
                    let mut out = of(&html);
                    merge(&mut out, &headers);
                    return Ok((200, out, body.into_bytes()));
                }
                let mut out = of(&script);
                merge(&mut out, &headers);
                return Ok((200, out, b"// loaded\n".to_vec()));
            }
            if let Some(redirect) = get(asked, "redirect") {
                if path == common::urlsplit(&py::str(redirect))?.0 {
                    return Ok((200, of(&script), b"// landed\n".to_vec()));
                }
            }
        }
    }
    Ok((404, of(&[("Content-Type", "text/plain")]), b"not found".to_vec()))
}

/// `problems()`: the cases whose two sides did not end as the mode wants; a ValueError for a mode that is not
/// one.
pub fn problems(mode: &str, found: &Map, results: Option<&Value>) -> Result<Vec<String>> {
    if !MODES.contains(&mode) {
        return Err(Error::Value(mode.to_string()));
    }
    let on = mode == "native";
    let results = results.filter(|r| py::truthy(r)).cloned().unwrap_or(json!({}));
    let mut out = Vec::new();
    for kind in found.keys() {
        let with_header = get(&results, &format!("{kind}:with"));
        let without = get(&results, &format!("{kind}:without"));
        let (Some(with_header), Some(without)) =
            (with_header.filter(|v| !v.is_null()), without.filter(|v| !v.is_null()))
        else {
            out.push(format!("{kind}: the page did not say what became of it"));
            continue;
        };
        if !py::eq(without, &json!("loaded")) {
            out.push(format!("{kind}: the answer without the header was stopped"));
        } else if on && !py::eq(with_header, &json!("blocked")) {
            out.push(format!("{kind}: the answer with the header was let through"));
        } else if !on && !py::eq(with_header, &json!("loaded")) {
            out.push(format!(
                "{kind}: the answer with the header was stopped though blocking is off here"
            ));
        }
    }
    Ok(out)
}

fn send(reply: &mut thoron_qa::http::Responder, status: u16, headers: &Headers, body: &[u8]) {
    let mut all = headers.clone();
    merge(
        &mut all,
        &json!({"Cache-Control": "no-store", "Content-Length": body.len().to_string()}),
    );
    reply.send_response(status);
    for (name, value) in &all {
        reply.send_header(name, value);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

type Posted = Arc<Mutex<Option<Value>>>;

fn header_server(found: &Map) -> Result<(Server, Posted)> {
    let posted: Posted = Arc::new(Mutex::new(None));
    let (found, results) = (found.clone(), posted.clone());
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        let plain = of(&[("Content-Type", "text/plain")]);
        if request.method == "POST" {
            let Some(length) = common::content_length(request) else {
                reply.abort();
                return;
            };
            if request.path != "/result" || length > 65536 {
                send(reply, 404, &plain, b"refused");
                return;
            }
            if let Some(data) = common::posted_json(request).filter(Value::is_object) {
                *results.lock().unwrap_or_else(|e| e.into_inner()) = Some(data);
            }
            send(reply, 200, &plain, b"ok");
            return;
        }
        let host = common::host_of(request);
        if host == "127.0.0.1" && request.path == "/warm.html" {
            send(
                reply,
                200,
                &of(&[("Content-Type", "text/html; charset=utf-8")]),
                WARM_HTML.as_bytes(),
            );
        } else {
            let Ok((status, headers, body)) = answer(&found, &host, &request.path) else {
                return;
            };
            send(reply, status, &headers, &body);
        }
    })?;
    Ok((server, posted))
}

/// `run_mode()`: the page loaded in one mode; a line for each case, and the problems, each named with the mode.
pub fn run_mode(
    browser: &Path,
    work: &Path,
    found: &Map,
    mode: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<Vec<String>> {
    let profile = common::mkdtemp(&format!("header-{mode}-"), work)?;
    let (server, posted) = header_server(found)?;
    let server_port = server.port();
    let names = hosts(found);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut proc = launch(browser, &profile, server_port, &refs, mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<Option<Value>> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &[page_host(found)])?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        navigate(devtools, &format!("http://{}/page.html", page_host(found)))?;
        let deadline = py::monotonic() + RESULT_TIMEOUT_S;
        while posted.lock().unwrap_or_else(|e| e.into_inner()).is_none() && py::monotonic() < deadline {
            py::sleep(0.2);
        }
        Ok(posted.lock().unwrap_or_else(|e| e.into_inner()).clone())
    })();
    let results = match ran {
        Ok(results) => results,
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
    let found_problems = problems(mode, found, results.as_ref())?;
    let shown = results.clone().filter(py::truthy).unwrap_or(json!({}));
    for kind in found.keys() {
        let mine: Vec<String> = found_problems
            .iter()
            .filter(|p| p.starts_with(&format!("{kind}: ")))
            .cloned()
            .collect();
        let sides: Vec<String> = SIDES
            .iter()
            .map(|side| {
                let state = get(&shown, &format!("{kind}:{side}"))
                    .map(py::str)
                    .unwrap_or_else(|| "no word".into());
                format!("{side} the header {state}")
            })
            .collect();
        let _ = writeln!(out, "{}  {mode} {kind}: {}", common::verdict(&mine), sides.join(", "));
    }
    Ok(found_problems.into_iter().map(|p| format!("{mode} {p}")).collect())
}

/// `main()`: the cases of the lists, every mode, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let found = match common::read_text(&lists_file) {
        Ok(text) => cases(&text),
        Err(e) => return common::ended(err, e.into()),
    };
    let missing: Vec<&str> = KINDS
        .iter()
        .copied()
        .filter(|kind| !found.contains_key(*kind))
        .collect();
    if !missing.is_empty() {
        let _ = writeln!(
            out,
            "HEADER CHECK: FAILED (the lists hold no rule the check can use of the kind: {})",
            missing.join(", ")
        );
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut found_problems = Vec::new();
    for mode in MODES {
        match run_mode(&browser, &a.work, &found, mode, out, err) {
            Ok(problems) => found_problems.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found_problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("HEADER", &found_problems));
    if found_problems.is_empty() {
        0
    } else {
        1
    }
}
