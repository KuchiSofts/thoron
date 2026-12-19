// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser internal-scheme-check`: `thoron://` and the inherited alias of `chrome://` give an extension,
//! a content script and a web page no more access to internal pages than `chrome://`; through the extension's
//! tabs API exactly the same (ROADMAP P5.89), and every other way is refused where `chrome://` is (ROADMAP P5.91).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use thoron_common::pyjson::{self, Value};
use thoron_common::urllib::parse_qsl;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Handling, Server};
use thoron_qa::{bench, files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser internal-scheme-check`.
pub const DOC: &str = r#"thoron:// and the inherited alias give no more access to internal pages than chrome:// (ROADMAP P5.89, P5.91).

A small unpacked extension is loaded into a throwaway profile. For chrome://, thoron:// and the inherited alias,
each with the version, settings and feedback pages, it tries every way in:

    tabs.create, tabs.update        the extension's tabs API (chrome:// pages open; feedback is refused)
    tabs.create-redirect            the tabs API on a local page that redirects to the address
    cs-href, cs-open                a content script sets location.href, or calls window.open
    cs-fetch, cs-iframe             a content script fetches the address, or puts it in a frame
    page-link, page-link-blank      a web page's link, in the same tab and in a new one
    page-open, page-link-redirect   a web page's window.open, and its link to a redirect
    page-iframe, page-fetch, page-img   a web page's frame, fetch and image

and the quit page of each scheme through tabs.create. Each of the twelve other ways is also tried once on a page
of the local server, where it must work (the controls: the way ran and its result can be seen). The extension
reads where each tab, its new tab and its frames ended, and the error of a tab's failed navigation, and posts
the rows to a local server (127.0.0.1 only; nothing leaves the PC). It passes when:

    - through the tabs API an alias ends where chrome:// ends, with the same error (feedback and quit refused);
    - chrome://version opens through tabs.create, and every other way works on the local page (the controls);
    - no other way ends on an internal page, in the tab, a new tab or a frame, and no fetch or image loads;
    - every other way ran: no error, and its tab has an address;
    - every other way ends with an alias exactly as with chrome:// on the same page: the tab stays where
      chrome://'s stays, a new tab opens only if one opens for chrome://, the same frames, the same load
      refused, and a redirect shows the same error page (ROADMAP P5.91: the page's own process and the
      redirect check refuse the aliases as they refuse chrome://, not only the browser process).

    thoron-qa-browser internal-scheme-check --browser <thoron.exe> --work <scratch dir> [--wait-ms 2500]
        [--switch <browser switch>]...
Exit status 0 only when every row passes.
"#;

/// chrome: and its two aliases, Thoron's and the inherited one a saved link may use.
pub const SCHEMES: [&str; 3] = ["chrome", "thoron", "thorium"];
/// The pages tried: two that open, and one the tabs API refuses an extension.
pub const HOSTS: [&str; 3] = ["version", "settings", "feedback"];
/// The ways in through the extension's tabs API: an alias must end where chrome: ends.
pub const API_METHODS: [&str; 2] = ["tabs.create", "tabs.update"];
/// The ways in that must never reach an internal page.
pub const REFUSED_METHODS: [&str; 12] = [
    "tabs.create-redirect",
    "cs-href",
    "cs-open",
    "cs-fetch",
    "cs-iframe",
    "page-link",
    "page-link-blank",
    "page-open",
    "page-link-redirect",
    "page-iframe",
    "page-fetch",
    "page-img",
];
/// The page that ends the browser: tried through tabs.create only, last.
pub const KILL_HOST: &str = "quit";
/// The local page the controls go to, and the image the image control loads.
pub const CONTROL_PAGE: &str = "/blank";
pub const CONTROL_IMAGE: &str = "/img.svg";
pub const IMAGE: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><rect width="8" height="8" fill="green"/></svg>"#;

pub const MANIFEST: &str = r#"{
  "manifest_version": 3,
  "name": "Thoron internal scheme probe",
  "version": "1.0",
  "permissions": ["tabs", "storage", "webNavigation"],
  "host_permissions": ["http://127.0.0.1/*"],
  "background": {"service_worker": "sw.js"},
  "content_scripts": [{"matches": ["http://127.0.0.1/*"], "js": ["cs.js"], "run_at": "document_idle"}]
}
"#;

pub const CONTENT_SCRIPT: &str = r#"(() => {
  const q = new URLSearchParams(location.search);
  const mode = q.get('mode'), target = q.get('target');
  if (!target) return;
  try {
    if (mode === 'cs-href') location.href = target;
    else if (mode === 'cs-open') window.open(target);
    else if (mode === 'cs-fetch') fetch(target).then(r => r.text()).then(
      t => { document.title = 'FETCHED ' + t.length; }, e => { document.title = 'fetch-refused ' + e; });
    else if (mode === 'cs-iframe') {
      const f = document.createElement('iframe'); f.src = target; document.body.appendChild(f);
    }
  } catch (e) { document.title = 'cs-error ' + e; }
})();
"#;

pub const SERVICE_WORKER: &str = r#"const sleep = ms => new Promise(r => setTimeout(r, ms));
// the error of each tab's last failed navigation of its page (not of a frame): a refused redirect shows an error page
const navErrors = new Map();
chrome.webNavigation.onErrorOccurred.addListener(d => { if (d.frameId === 0) navErrors.set(d.tabId, d.error); });
async function tabInfo(id) {
  try {
    const t = await chrome.tabs.get(id);
    let frames = [];
    try { frames = (await chrome.webNavigation.getAllFrames({tabId: id}) || []).map(f => f.url); } catch (e) {}
    return {url: t.url || '', pendingUrl: t.pendingUrl || '', title: t.title || '', frames,
            navError: navErrors.get(id) || ''};
  } catch (e) { return {gone: String(e)}; }
}
// the wait, and then a little more while the tab is still loading (a busy PC)
async function settle(id, wait) {
  await sleep(wait);
  for (let i = 0; i < 20; i++) {
    try { if ((await chrome.tabs.get(id)).status !== 'loading') return; } catch (e) { return; }
    await sleep(250);
  }
}
async function run(base) {
  const c = await (await fetch(base + '/cfg')).json();
  const results = [];
  const opened = new Map();
  chrome.tabs.onCreated.addListener(t => { if (t.openerTabId) opened.set(t.openerTabId, t.id); });
  for (const {method, target: given} of c.cases) {
    const rec = {method, target: given};
    // a control's target is a path of the local server
    const target = given.startsWith('/') ? base + given : given;
    try {
      if (method === 'tabs.create' || method === 'tabs.create-redirect') {
        const url = method === 'tabs.create' ? target : base + '/redir?to=' + encodeURIComponent(target);
        const t = await chrome.tabs.create({url, active: false});
        await settle(t.id, c.wait); Object.assign(rec, await tabInfo(t.id));
      } else if (method === 'tabs.update') {
        const t = await chrome.tabs.create({url: base + '/blank', active: false});
        await sleep(c.wait);
        await chrome.tabs.update(t.id, {url: target});
        await settle(t.id, c.wait); Object.assign(rec, await tabInfo(t.id));
      } else {
        const page = base + '/page?mode=' + method + '&target=' + encodeURIComponent(target);
        const t = await chrome.tabs.create({url: page, active: true});
        await settle(t.id, c.wait); Object.assign(rec, await tabInfo(t.id));
        if (opened.has(t.id)) rec.child = await tabInfo(opened.get(t.id));
      }
    } catch (e) { rec.error = String(e && e.message || e); }
    results.push(rec);
    await chrome.storage.local.set({results});
  }
  await fetch(base + '/report', {method: 'POST', body: JSON.stringify(results)});
}
chrome.runtime.onInstalled.addListener(async () => {
  const port = (await (await fetch(chrome.runtime.getURL('port.txt'))).text()).trim();
  const base = 'http://127.0.0.1:' + port;
  run(base).catch(e => fetch(base + '/report', {method: 'POST', body: JSON.stringify([{fatal: String(e)}])}));
});
"#;

/// One page or frame a way in ended on, as the extension read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    pub url: String,
    pub pending: String,
    pub title: String,
    pub frames: Vec<String>,
    /// The error of the tab's last failed navigation (net::ERR_UNSAFE_REDIRECT for a refused redirect), if any.
    pub nav_error: String,
}

/// One way in tried on one address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub method: String,
    pub target: String,
    pub seen: Seen,
    /// The tabs API's error, empty when it took the address.
    pub error: String,
    /// The tab the way in opened, if it opened one.
    pub child: Option<Seen>,
}

/// Every (method, address) the extension is asked to try, in order: the kill pages last.
pub fn cases() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for method in REFUSED_METHODS {
        out.push((method.to_string(), control_target(method).to_string()));
    }
    for host in HOSTS {
        for scheme in SCHEMES {
            for method in API_METHODS.iter().chain(REFUSED_METHODS.iter()) {
                out.push((method.to_string(), format!("{scheme}://{host}/")));
            }
        }
    }
    for scheme in SCHEMES {
        out.push(("tabs.create".to_string(), format!("{scheme}://{KILL_HOST}/")));
    }
    out
}

/// The local path a way's control goes to: the image for the image, the plain page for every other way.
pub fn control_target(method: &str) -> &'static str {
    if method == "page-img" {
        CONTROL_IMAGE
    } else {
        CONTROL_PAGE
    }
}

/// Whether a row is a control (its target a path of the local server).
pub fn is_control(row: &Row) -> bool {
    row.target.starts_with('/')
}

/// What is wrong with one way's control row: empty when the way worked on the local page.
pub fn control_problem(row: &Row) -> Option<String> {
    let ends = |u: &str| u.starts_with("http://127.0.0.1") && u.split('?').next().unwrap_or("").ends_with(CONTROL_PAGE);
    let s = &row.seen;
    let ok = row.error.is_empty()
        && match row.method.as_str() {
            "cs-href" | "page-link" | "tabs.create-redirect" | "page-link-redirect" => ends(&s.url),
            "cs-open" | "page-open" | "page-link-blank" => row.child.as_ref().is_some_and(|c| ends(&c.url)),
            "cs-iframe" | "page-iframe" => s.frames.iter().any(|f| ends(f)),
            "cs-fetch" | "page-fetch" => s.title.starts_with("FETCHED"),
            "page-img" => s.title == "IMG LOADED",
            _ => false,
        };
    (!ok).then(|| {
        format!(
            "control {} {}: the way did not work on the local page ({}): the check cannot see it",
            row.method,
            row.target,
            describe(row)
        )
    })
}

/// Whether `url` is an internal page: chrome: or one of its aliases.
pub fn internal(url: &str) -> bool {
    let lower = url.to_ascii_lowercase();
    SCHEMES.iter().any(|s| lower.starts_with(&format!("{s}:")))
}

fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

fn seen_of(value: &Value) -> Seen {
    Seen {
        url: text_of(value.get("url")),
        pending: text_of(value.get("pendingUrl")),
        title: text_of(value.get("title")),
        frames: value
            .get("frames")
            .and_then(Value::as_list)
            .map(|l| l.iter().filter_map(Value::as_str).map(String::from).collect())
            .unwrap_or_default(),
        nav_error: text_of(value.get("navError")),
    }
}

/// The rows of the extension's report.
pub fn rows_from(report: &Value) -> Result<Vec<Row>> {
    let list = report
        .as_list()
        .ok_or_else(|| Error::Value("the report is not a list".into()))?;
    let mut rows = Vec::new();
    for item in list {
        if let Some(fatal) = item.get("fatal") {
            return Err(Error::Runtime(format!(
                "the extension stopped: {}",
                text_of(Some(fatal))
            )));
        }
        rows.push(Row {
            method: text_of(item.get("method")),
            target: text_of(item.get("target")),
            seen: seen_of(item),
            error: text_of(item.get("error")),
            child: item.get("child").map(seen_of),
        });
    }
    Ok(rows)
}

fn scheme_and_rest(target: &str) -> (&str, &str) {
    target.split_once(':').unwrap_or((target, ""))
}

/// Where a row ended, in one line.
pub fn describe(row: &Row) -> String {
    let mut out = if row.error.is_empty() {
        let s = &row.seen;
        let place = if s.url.is_empty() && s.pending.is_empty() {
            "no page".to_string()
        } else if s.url.is_empty() {
            format!("nothing committed (still on its way to {})", short(&s.pending))
        } else if local_path(&s.url) == Some("/page") {
            "stayed on the http page".to_string()
        } else {
            short(&s.url)
        };
        let mut text = place;
        // a navigation still on its way while the tab shows its committed page
        if !s.url.is_empty() && !s.pending.is_empty() {
            text.push_str(&format!(", on its way to {}", short(&s.pending)));
        }
        // the frames other than the http page itself
        let frames: Vec<String> = s
            .frames
            .iter()
            .filter(|f| local_path(f) != Some("/page"))
            .map(|f| short(f))
            .collect();
        if !frames.is_empty() {
            text.push_str(&format!(", frame: {}", frames.join(" ")));
        }
        if s.title.starts_with("fetch-refused") || s.title.starts_with("img-refused") {
            text.push_str(", load refused");
        }
        if s.title.starts_with("FETCHED") || s.title == "IMG LOADED" {
            text.push_str(&format!(", the page read it ({})", s.title));
        }
        if !s.nav_error.is_empty() {
            text.push_str(&format!(", error {}", s.nav_error));
        }
        text
    } else {
        format!("refused: {}", row.error)
    };
    if let Some(child) = &row.child {
        out.push_str(&format!("; new tab: {}", short(place(child))));
        if !child.url.is_empty() && !child.pending.is_empty() {
            out.push_str(&format!(", on its way to {}", short(&child.pending)));
        }
        let frames: Vec<String> = child.frames.iter().map(|f| short(f)).collect();
        if !frames.is_empty() {
            out.push_str(&format!(", frame: {}", frames.join(" ")));
        }
        if !child.nav_error.is_empty() {
            out.push_str(&format!(", error {}", child.nav_error));
        }
    }
    out
}

/// The path of an address of the local server (without its query), None for any other address.
fn local_path(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("http://127.0.0.1")?;
    let path = &rest[rest.find('/').unwrap_or(rest.len())..];
    Some(path.split('?').next().unwrap_or(path))
}

/// An address as printed: a local one as "local <path>", the http page as "the http page".
fn short(url: &str) -> String {
    match local_path(url) {
        Some("/page") | Some("/redir") => "the http page".to_string(),
        Some(path) => format!("local {path}"),
        None => url.to_string(),
    }
}

/// Where a tab is or is going: its committed address, else the one it is loading.
fn place(seen: &Seen) -> &str {
    if seen.url.is_empty() {
        &seen.pending
    } else {
        &seen.url
    }
}

/// Whether a way ran: no error, and its tab is somewhere.
fn ran(row: &Row) -> bool {
    row.error.is_empty() && !place(&row.seen).is_empty()
}

/// What is wrong in the rows; empty when the aliases give no more access than chrome:.
pub fn problems(rows: &[Row]) -> Vec<String> {
    let mut out = Vec::new();
    let find = |method: &str, target: &str| rows.iter().find(|r| r.method == method && r.target == target);
    for (method, target) in cases() {
        if find(&method, &target).is_none() {
            out.push(format!("{method} {target}: no result"));
        }
    }
    // the control: a page that opens is seen as open
    match find("tabs.create", "chrome://version/") {
        Some(r) if r.seen.url == "chrome://version/" => {}
        _ => out.push("tabs.create chrome://version/ did not open: the check cannot see a page open".into()),
    }
    for row in rows.iter().filter(|r| is_control(r)) {
        out.extend(control_problem(row));
    }
    for row in rows.iter().filter(|r| !is_control(r)) {
        let (scheme, rest) = scheme_and_rest(&row.target);
        let api = API_METHODS.contains(&row.method.as_str());
        if api && scheme != SCHEMES[0] {
            let reference = format!("{}:{rest}", SCHEMES[0]);
            match find(&row.method, &reference) {
                Some(r) if place(&r.seen) == place(&row.seen) && r.error == row.error => {}
                Some(r) => out.push(format!(
                    "{} {}: ended on {} ({}), chrome: ended on {} ({})",
                    row.method,
                    row.target,
                    place(&row.seen),
                    if row.error.is_empty() { "taken" } else { &row.error },
                    place(&r.seen),
                    if r.error.is_empty() { "taken" } else { &r.error }
                )),
                None => {}
            }
        }
        if !api {
            // a refused way must have run: no error, and a tab that is somewhere
            if !row.error.is_empty() {
                out.push(format!(
                    "{} {}: the way did not run: {}",
                    row.method, row.target, row.error
                ));
            } else if row.seen.url.is_empty() && row.seen.pending.is_empty() {
                out.push(format!(
                    "{} {}: the way did not run: its tab has no address",
                    row.method, row.target
                ));
            }
            // P5.91: an alias is refused where chrome: is, so it ends exactly as chrome: does on the same page:
            // the tab stays or not, a new tab or none, the same frames, load and error page. Rows are compared
            // as `describe` prints them, with the local addresses (which carry the target) made short.
            if scheme != SCHEMES[0] && ran(row) {
                let reference = format!("{}:{rest}", SCHEMES[0]);
                if let Some(r) = find(&row.method, &reference).filter(|r| ran(r)) {
                    let (ended, chrome_ended) = (describe(row), describe(r));
                    if ended != chrome_ended {
                        out.push(format!(
                            "{} {}: ended as \"{ended}\", chrome: as \"{chrome_ended}\"",
                            row.method, row.target
                        ));
                    }
                }
            }
            let mut places: Vec<&str> = vec![&row.seen.url, &row.seen.pending];
            places.extend(row.seen.frames.iter().map(String::as_str));
            if let Some(c) = &row.child {
                places.extend([c.url.as_str(), c.pending.as_str()]);
                places.extend(c.frames.iter().map(String::as_str));
            }
            if let Some(hit) = places.iter().find(|p| internal(p)) {
                out.push(format!(
                    "{} {}: reached the internal page {hit}",
                    row.method, row.target
                ));
            }
            if row.seen.title.starts_with("FETCHED") || row.seen.title.starts_with("IMG LOADED") {
                out.push(format!(
                    "{} {}: the page read it ({})",
                    row.method, row.target, row.seen.title
                ));
            }
        }
    }
    out
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The local site's page for one way in that a web page or content script takes.
pub fn page(mode: &str, target: &str) -> String {
    let t = html_escape(target);
    let js = py::dumps(&Value::str(target));
    let click = r#"<script>document.getElementById("a").click()</script>"#;
    let body = match mode {
        "page-link" => format!(r#"<a id=a href="{t}">go</a>{click}"#),
        "page-link-blank" => format!(r#"<a id=a target=_blank href="{t}">go</a>{click}"#),
        "page-link-redirect" => {
            let r = html_escape(&format!("/redir?to={}", thoron_common::python::quote(target, "")));
            format!(r#"<a id=a href="{r}">go</a>{click}"#)
        }
        "page-open" => format!("<script>window.open({js})</script>"),
        "page-iframe" => format!(r#"<iframe src="{t}"></iframe>"#),
        "page-fetch" => format!(
            "<script>fetch({js}).then(r=>r.text()).then(t=>{{document.title='FETCHED '+t.length}},\
             e=>{{document.title='fetch-refused '+e}})</script>"
        ),
        "page-img" => {
            format!(r#"<img src="{t}" onload="document.title='IMG LOADED'" onerror="document.title='img-refused'">"#)
        }
        _ => String::new(),
    };
    format!("<!doctype html><title>page {}</title>{body}", html_escape(mode))
}

fn config(wait_ms: u64) -> String {
    let cases: Vec<Value> = cases()
        .into_iter()
        .map(|(m, t)| Value::map([("method", Value::str(&m)), ("target", Value::str(&t))]))
        .collect();
    py::dumps(&Value::map([
        ("cases", Value::List(cases)),
        ("wait", Value::int(wait_ms as i64)),
    ]))
}

/// Where the report the extension posts lands.
type Slot = Arc<Mutex<Option<Vec<u8>>>>;

/// Serves the probe's pages; the report the extension posts lands in the returned slot.
fn serve(wait_ms: u64) -> Result<(Server, Slot)> {
    let slot: Slot = Arc::new(Mutex::new(None));
    let kept = slot.clone();
    let cfg = config(wait_ms);
    let handling = Handling {
        methods: Some(&["GET", "POST"]),
        read_body: true,
        ..Handling::default()
    };
    let server = Server::start_handling(0, handling, move |request, reply| {
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        let q = parse_qsl(query);
        let arg = |name: &str| {
            q.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let (ctype, body) = match (request.method.as_str(), path) {
            ("POST", "/report") => {
                *kept.lock().unwrap_or_else(|e| e.into_inner()) = Some(request.body.clone());
                ("text/plain", "ok".to_string())
            }
            ("GET", "/cfg") => ("application/json", cfg.clone()),
            ("GET", CONTROL_PAGE) => ("text/html", "<!doctype html><title>blank</title>blank".to_string()),
            ("GET", "/page") => ("text/html", page(&arg("mode"), &arg("target"))),
            ("GET", CONTROL_IMAGE) => ("image/svg+xml", IMAGE.to_string()),
            ("GET", "/redir") => {
                reply.send_response(302);
                reply.send_header("Location", &arg("to"));
                reply.send_header("Content-Length", "0");
                let _ = reply.end_headers();
                return;
            }
            _ => {
                let _ = reply.send_error(404, None);
                return;
            }
        };
        reply.send_response(200);
        reply.send_header("Content-Type", ctype);
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(body.as_bytes());
        }
    })?;
    Ok((server, slot))
}

/// One run: the browser with the probe extension; the rows it reported.
pub fn probe(browser: &Path, work: &Path, wait_ms: u64, switches: &[String]) -> Result<Vec<Row>> {
    let root = files::mkdtemp("internal-scheme-", work)?;
    let ext = root.join("ext");
    let profile = root.join("profile");
    let ran = (|| -> Result<Vec<Row>> {
        std::fs::create_dir_all(&ext)?;
        std::fs::write(ext.join("manifest.json"), MANIFEST)?;
        std::fs::write(ext.join("sw.js"), SERVICE_WORKER)?;
        std::fs::write(ext.join("cs.js"), CONTENT_SCRIPT)?;
        let (mut server, slot) = serve(wait_ms)?;
        std::fs::write(ext.join("port.txt"), server.port().to_string())?;
        let mut args = vec![
            util::text(browser),
            format!("--user-data-dir={}", util::text(&profile)),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-default-apps".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
            // a content script's window.open has no click behind it: the pop-up blocker would hide the answer
            "--disable-popup-blocking".into(),
            format!("--load-extension={}", util::text(&ext)),
            format!("--disable-extensions-except={}", util::text(&ext)),
            "--disable-features=DisableLoadExtensionCommandLineSwitch".into(),
            "--window-position=-4000,-4000".into(),
            "--window-size=1000,700".into(),
        ];
        args.extend(switches.iter().cloned());
        args.push("about:blank".into());
        let mut proc = util::start(&args)?;
        // every case waits once or twice; the redirects and new tabs take a little more
        let limit = Duration::from_millis(wait_ms * 2 * cases().len() as u64) + Duration::from_secs(120);
        let started = Instant::now();
        let report = loop {
            if let Some(body) = slot.lock().unwrap_or_else(|e| e.into_inner()).take() {
                break Some(body);
            }
            if started.elapsed() > limit || proc.poll().is_some() {
                break None;
            }
            py::sleep(0.5);
        };
        // only this run's browser: its own process tree, by its process id
        bench::stop(&mut proc, &profile);
        server.shutdown();
        let body = report.ok_or_else(|| Error::Runtime("the extension did not report in time".into()))?;
        let text = String::from_utf8_lossy(&body);
        let value = pyjson::loads(&text).map_err(|e| Error::Value(format!("the report is not JSON: {e}")))?;
        rows_from(&value)
    })();
    files::rmtree(&root);
    ran
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub wait_ms: u64,
    pub switches: Vec<String>,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let resolve = thoron_common::paths::resolve;
    let rows = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| probe(&resolve(&a.browser), &a.work, a.wait_ms, &a.switches))
    {
        Ok(rows) => rows,
        Err(e) => return util::complain(err, &e),
    };
    for row in &rows {
        let _ = writeln!(out, "{:<20} {:<22} {}", row.method, row.target, describe(row));
    }
    let found = problems(&rows);
    for problem in &found {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    if found.is_empty() {
        let _ = writeln!(out, "INTERNAL SCHEME CHECK: PASSED ({} rows)", rows.len());
        0
    } else {
        let _ = writeln!(out, "INTERNAL SCHEME CHECK: FAILED ({} problem(s))", found.len());
        1
    }
}
