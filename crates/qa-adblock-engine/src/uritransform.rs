// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-uritransform-check`: native ad blocking, `$uritransform`, checked end to end and
//! offline (ROADMAP P5.26): two real rules of the lists (a page's own address, a script of a page), the server writing
//! down every address it is asked for, in three modes (control, native, site-off). The whole text is
//! [`crate::texts::URITRANSFORM_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::{launch, navigate};
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::{http, py};

use crate::common::{self, full, get_text};
use crate::Options;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const PAGE_HOST: &str = "uri-check.test";
pub const SETTLE_S: f64 = 3.0;
const PLAIN: &str = r"([A-Za-z0-9%=._-]+)";
// ||host/*TEXT$doc,uritransform=/TEXT/NEW/   and   ||host/path$script,uritransform=/TEXT/NEW/
static PAGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    full(&format!(
        r"\|\|([a-z0-9.-]+)/\*{PLAIN}\$doc,uritransform=/{PLAIN}/{PLAIN}/"
    ))
});
static SCRIPT_RE: LazyLock<Regex> = LazyLock::new(|| {
    full(&format!(
        r"\|\|([a-z0-9.-]+)((?:/[A-Za-z0-9_.-]+)+)\$script,uritransform=/{PLAIN}/{PLAIN}/"
    ))
});

/// `cases()`: the first rule of each kind whose address pattern ends with the plain text it replaces.
pub fn cases(lists_text: &str) -> Map {
    let mut out = Map::new();
    for line in common::lines(lists_text) {
        let page = PAGE_RE
            .captures(line)
            .filter(|m| !out.contains_key("page") && m[2] == m[3]);
        if let Some(m) = page {
            out.insert(
                "page".into(),
                json!({"host": &m[1], "path": "/check", "from": &m[3], "to": &m[4]}),
            );
        } else if let Some(m) = SCRIPT_RE.captures(line).filter(|_| !out.contains_key("script")) {
            out.insert(
                "script".into(),
                json!({"host": &m[1], "path": &m[2], "from": &m[3], "to": &m[4]}),
            );
        }
    }
    out
}

/// `address()`: a case's address with the text as it was ("from") or as the rule makes it ("to").
pub fn address(case: &Value, which: &str) -> String {
    let path = get_text(case, "path");
    let query = if path == "/check" {
        format!("q={}", get_text(case, which))
    } else {
        get_text(case, which)
    };
    format!("http://{}{path}?{query}", get_text(case, "host"))
}

/// `hosts()`: the rules' site names and the page's, sorted.
pub fn hosts(found: &Map) -> Vec<String> {
    let mut names: Vec<String> = found.values().map(|case| get_text(case, "host")).collect();
    names.push(PAGE_HOST.into());
    names.sort();
    names.dedup();
    names
}

/// `page_html()`: the page that loads the script case's address as it was, and reports whether it ran.
pub fn page_html(found: &Map) -> String {
    let src = common::quoted(&found.get("script").map(|c| address(c, "from")).unwrap_or_default());
    format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Thoron uritransform check</title><script>\
         const s = document.createElement('script'); s.src = {src};\
         s.onload = () => fetch('/result', {{method: 'POST', body: 'loaded'}});\
         s.onerror = () => fetch('/result', {{method: 'POST', body: 'blocked'}});\
         document.head.appendChild(s);</script>"
    )
}

/// `problems()`: `seen` is what the server was asked for (host, path with query); `outcome` for a page the
/// address it shows at the end, for a script "loaded" or "blocked".
pub fn problems(
    kind: &str,
    case: &Value,
    native: bool,
    seen: &[(String, String)],
    outcome: Option<&Value>,
) -> Result<Vec<String>> {
    let (want, other) = if native { ("to", "from") } else { ("from", "to") };
    let (want_text, other_text) = (get_text(case, want), get_text(case, other));
    let host = get_text(case, "host");
    let asked: Vec<&str> = seen
        .iter()
        .filter(|(h, _)| *h == host)
        .map(|(_, path)| path.as_str())
        .collect();
    let mut out = Vec::new();
    if asked.iter().any(|path| path.contains(&other_text)) {
        out.push(if native {
            "the address was asked for as it was".to_string()
        } else {
            "the address was changed though blocking is off here".to_string()
        });
    }
    if !asked.iter().any(|path| path.contains(&want_text)) {
        out.push(format!(
            "the server was never asked for the address with {}",
            common::repr(&want_text)
        ));
    }
    // `outcome is None or case[want] not in outcome`: Python's `in` on what the tab's address is
    let missing = match outcome {
        None => true,
        Some(o) => !py::in_of(&want_text, o)?,
    };
    if kind == "page" && missing {
        let shown = outcome.map(py::repr).unwrap_or_else(|| "None".into());
        out.push(format!(
            "the page shows {shown}, not the address with {}",
            common::repr(&want_text)
        ));
    }
    if kind == "script" && !outcome.is_some_and(|o| py::eq(o, &json!("loaded"))) {
        out.push("the script did not run".into());
    }
    Ok(out)
}

#[derive(Default)]
struct State {
    seen: Vec<(String, String)>,
    outcome: Option<String>,
}

fn send(reply: &mut Responder, ctype: &str, body: &[u8]) {
    reply.send_response(200);
    reply.send_header("Content-Type", ctype);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

fn uri_server(found: &Map) -> Result<(Server, Arc<Mutex<State>>)> {
    let state = Arc::new(Mutex::new(State::default()));
    let (found, shared) = (found.clone(), state.clone());
    let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
        let lock = || shared.lock().unwrap_or_else(|e| e.into_inner());
        if request.method == "POST" {
            let Some(length) = common::content_length(request) else {
                reply.abort();
                return;
            };
            let length = length.max(0) as usize;
            let body = &request.body[..length.min(64).min(request.body.len())];
            if request.path == "/result" {
                lock().outcome = Some(String::from_utf8_lossy(body).into_owned());
            }
            send(reply, "text/plain", b"ok");
            return;
        }
        let host = common::host_of(request);
        lock().seen.push((host.clone(), request.path.clone()));
        let (path, _) = match common::urlsplit(&request.path) {
            Ok(split) => split,
            // urlsplit's ValueError: Python's handler raised
            Err(text) => return reply.fail(format!("ValueError: {text}")),
        };
        let html = "text/html; charset=utf-8";
        let script = found.get("script");
        if host == "127.0.0.1" && path == "/warm.html" {
            send(reply, html, WARM_HTML.as_bytes());
        } else if host == PAGE_HOST && path == "/page.html" {
            send(reply, html, page_html(&found).as_bytes());
        } else if script.is_some_and(|s| host == get_text(s, "host") && path == get_text(s, "path")) {
            send(reply, "text/javascript", b"// the player\n");
        } else {
            send(reply, html, b"<!doctype html><title>page</title><p>page</p>");
        }
    })?;
    Ok((server, state))
}

/// `_location()`: the address of the tab that was opened last.
fn location(port: u16) -> Result<Option<Value>> {
    let targets = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 20.0)?;
    // `for target in ...: if target.get("type") == "page": return target.get("url")`, as Python reads them
    for target in py::iter_of(&targets)? {
        if py::eq_of(py::get_of(&target, "type")?, &json!("page")) {
            return Ok(py::get_of(&target, "url")?.filter(|u| !u.is_null()).cloned());
        }
    }
    Ok(None)
}

/// `run_mode()`: every case in one mode; a line for each, and the problems, each named with the mode.
pub fn run_mode(browser: &Path, work: &Path, found: &Map, mode: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp(&format!("uritransform-{mode}-"), work)?;
    let mut found_problems: Vec<String> = Vec::new();
    let (server, state) = uri_server(found)?;
    let server_port = server.port();
    let names = hosts(found);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut proc = launch(browser, &profile, server_port, &refs, mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &names)?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        let native = mode == "native";
        for (kind, case) in found {
            let kind = &kind.to_string_lossy();
            {
                let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                s.seen.clear();
                s.outcome = None;
            }
            let outcome = if kind == "page" {
                navigate(devtools, &address(case, "from"))?;
                py::sleep(SETTLE_S);
                location(devtools)?
            } else {
                navigate(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
                let deadline = py::monotonic() + 20.0;
                while state.lock().unwrap_or_else(|e| e.into_inner()).outcome.is_none() && py::monotonic() < deadline {
                    py::sleep(0.2);
                }
                state
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .outcome
                    .clone()
                    .map(|o| json!(o))
            };
            let seen = state.lock().unwrap_or_else(|e| e.into_inner()).seen.clone();
            let found_here = problems(kind, case, native, &seen, outcome.as_ref())?;
            let detail = if found_here.is_empty() {
                format!("the address {}", if native { "changed" } else { "as it was" })
            } else {
                found_here.join("; ")
            };
            let _ = writeln!(out, "{}  {mode} {kind}: {detail}", common::verdict(&found_here));
            found_problems.extend(found_here.iter().map(|p| format!("{mode} {kind}: {p}")));
        }
        Ok(())
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught(&e) => found_problems.push(format!("{mode}: {e}")),
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    Ok(found_problems)
}

/// `main()`: the cases of the lists, every mode, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let found = match common::read_text(&lists_file) {
        Ok(text) => cases(&text),
        Err(e) => return common::ended(err, e.into()),
    };
    let missing: Vec<&str> = ["page", "script"]
        .into_iter()
        .filter(|kind| !found.contains_key(*kind))
        .collect();
    if !missing.is_empty() {
        let _ = writeln!(
            out,
            "URITRANSFORM CHECK: FAILED (the lists hold no plain rule of the kind: {})",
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
        match run_mode(&browser, &a.work, &found, mode, out) {
            Ok(problems) => found_problems.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found_problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("URITRANSFORM", &found_problems));
    if found_problems.is_empty() {
        0
    } else {
        1
    }
}
