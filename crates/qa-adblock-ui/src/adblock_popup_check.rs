// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-popup-check`: native ad blocking, pop-ups: the lists' `$popup` rules and the menu's
//! "no pop-ups" switch, checked end to end and offline (ROADMAP P5.36). Its whole description is [`DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::{bench, files, py};

use crate::shared::{self, verdict, Options};

pub const DOC: &str = r#"Native ad blocking, pop-ups: the lists' `$popup` rules and the menu's "no pop-ups" switch, checked end to end and
offline (ROADMAP P5.36).

A local server serves a test page under a name of its own (host-resolver rules; every other name fails, so nothing
leaves the PC). The page opens windows the way pop-up ads do, each from a click (a user gesture), so Chromium's own
pop-up blocker lets them through and only the ad blocker decides. The ad address is on the first host EasyList
blocks with a plain `||host^$popup` rule.

    control    native blocking off: window.open() of the ad address opens it
    native     window.open() of the ad address returns null and the ad host is never asked; a link with a target
               to it opens nothing; a blank window sent to it afterwards is closed; a window to a plain host opens;
               the menu counts the three on the page; with "no pop-ups" on for the site, neither a window nor a
               link to the plain host opens
    site-off   ads allowed on the page's site: the ad window opens

    thoron-qa-adblock-ui adblock-popup-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every mode passes.
"#;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub const PAGE_HOST: &str = "popup-check.test";
pub const PLAIN_HOST: &str = "plain-popup.test";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 2.5;

pub const PAGE_HTML: &str = r#"<!doctype html><title>Thoron pop-up check</title>
<a id="ad-link" href="AD/link" target="_blank">a link to the ad</a>
<a id="plain-link" href="PLAIN/link.html" target="_blank">a plain link</a>
<script>
window.openAd = () => (window.open('AD/window') ? 'opened' : 'null');
window.openPlain = () => (window.open('PLAIN/window.html') ? 'opened' : 'null');
window.openBlank = () => {
  const w = window.open('about:blank');
  if (!w) return 'null';
  w.location.href = 'AD/later';
  return 'opened';
};
</script>
"#;

fn popup_rule() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^\$popup$").expect("the pop-up rule pattern"))
}

/// The first rule of EasyList that blocks pop-ups to a whole host and nothing more.
pub fn popup_host(lists_text: &str) -> Option<String> {
    let mut current = String::new();
    for line in py::splitlines(lists_text).into_iter().map(py::strip) {
        if let Some(rest) = line.strip_prefix(thoron_qa::adblock_update_check::MARKER) {
            current = py::strip(rest).to_string();
        } else if current == "easylist" {
            if let Some(m) = popup_rule().captures(line) {
                let host = &m[1];
                if !NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
                    return Some(host.to_string());
                }
            }
        }
    }
    None
}

pub fn page_html(host: &str) -> String {
    PAGE_HTML
        .replace("AD/", &format!("http://{host}/"))
        .replace("PLAIN/", &format!("http://{PLAIN_HOST}/"))
}

/// `(name, path) in {tuple(item) for item in seen.get("asked", [])}`.
fn asked(seen: &Value, name: &str, path: &str) -> bool {
    shared::get(seen, "asked")
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| py::eq(item, &json!([name, path]))))
}

/// control and site-off: the blocker lets the ad window open.
pub fn opened_problems(seen: &Value, host: &str) -> Vec<String> {
    if py::eq_of(shared::get(seen, "ad"), &json!("opened")) && asked(seen, host, "/window") {
        return Vec::new();
    }
    vec![format!(
        "the ad window did not open (window.open: {}), though the blocker should let it",
        py::str_of(shared::get(seen, "ad"))
    )]
}

pub fn native_problems(seen: &Value, host: &str) -> Vec<String> {
    let get = |key: &str| shared::get(seen, key);
    let mut out = Vec::new();
    if !py::eq_of(get("ad"), &json!("null")) {
        out.push(format!(
            "window.open() of the ad address gave {}, not null",
            py::repr_of(get("ad"))
        ));
    }
    for (path, what) in [
        ("/window", "the ad window"),
        ("/link", "the link to the ad"),
        ("/later", "the blank window sent to the ad"),
    ] {
        if asked(seen, host, path) {
            out.push(format!("{what} reached the ad host"));
        }
    }
    if py::truthy_of(get("leftover")) {
        out.push(format!("windows left open: {}", py::str_of(get("leftover"))));
    }
    let count = if py::truthy_of(get("count")) {
        shared::number(get("count")).unwrap_or(0.0)
    } else {
        0.0
    };
    if count < 3.0 {
        out.push(format!(
            "the menu counts {} blocked on the page, not 3",
            py::str_of(get("count"))
        ));
    }
    if !py::eq_of(get("plain"), &json!("opened")) || !asked(seen, PLAIN_HOST, "/window.html") {
        out.push("the plain window did not open".into());
    }
    if !py::eq_of(get("switch_plain"), &json!("null")) {
        out.push(format!(
            "with no pop-ups on, window.open() of the plain address gave {}",
            py::repr_of(get("switch_plain"))
        ));
    }
    if asked(seen, PLAIN_HOST, "/link.html") {
        out.push("with no pop-ups on, the plain link opened a window".into());
    }
    out
}

/// The warm-up page, the test page and the windows; what the ad host and the plain host were asked for.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub asked: Arc<Mutex<BTreeSet<(String, String)>>>,
}

impl Server {
    pub fn new(host: &str) -> Result<Server> {
        let asked: Arc<Mutex<BTreeSet<(String, String)>>> = Arc::default();
        let record = asked.clone();
        let host = host.to_string();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let name = shared::host_name(request);
            if name == "127.0.0.1" && request.path == "/warm.html" {
                return shared::send(reply, 200, "text/html; charset=utf-8", WARM_HTML.as_bytes(), true, &[]);
            }
            if name == PAGE_HOST && request.path == "/page.html" {
                let html = page_html(&host);
                return shared::send(reply, 200, "text/html; charset=utf-8", html.as_bytes(), true, &[]);
            }
            if name == host || name == PLAIN_HOST {
                record
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert((name.clone(), shared::path_only(request).to_string()));
            }
            shared::send(
                reply,
                200,
                "text/html; charset=utf-8",
                b"<!doctype html><title>window</title><p>a window</p>",
                true,
                &[],
            );
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    /// `sorted(server.asked)`, as JSON pairs.
    fn sorted(&self) -> Value {
        let asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        Value::List(asked.iter().map(|(name, path)| json!([name, path])).collect())
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// `_click()`: runs `expression` in the page as a click would: with a user gesture, so Chromium's own pop-up
/// blocker lets a window open.
fn click(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "userGesture": true}),
    )?;
    shared::value_of(&reply)
}

/// `_pages()`: the targets that are pages.
fn pages(port: u16) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for t in shared::targets(port)? {
        if py::eq_of(py::get_of(&t, "type")?, &json!("page")) {
            out.push(t);
        }
    }
    Ok(out)
}

/// `_activate()`: the target brought to the front, a second given to it.
fn activate(port: u16, target: &Value) -> Result<()> {
    shared::activate(port, target)?;
    py::sleep(1.0);
    Ok(())
}

fn allow_ads_on_page_site(port: u16) -> Result<()> {
    let mut ws = shared::open_ws(port, "chrome://settings/content/ads")?;
    let result = (|| -> Result<()> {
        py::sleep(3.0);
        let allow = json!([PAGE_HOST, "", "ads", "allow", false]);
        ws.call(
            "Runtime.evaluate",
            json!({"expression": format!("chrome.send('setCategoryPermissionForPattern', {})", py::dumps(&allow))}),
        )?;
        py::sleep(1.0);
        Ok(())
    })();
    ws.close();
    result
}

fn digits_of(text: &str) -> Result<i64> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return Ok(0);
    }
    digits
        .parse()
        .map_err(|_| Error::Value(format!("invalid literal for int() with base 10: '{digits}'")))
}

fn native_steps(port: u16, page: &Value, ws: &mut WebSocket, host: &str, seen: &mut Map) -> Result<()> {
    let mut menu = shared::open_ws(port, MENU_URL)?;
    let result = (|| -> Result<()> {
        activate(port, page)?;
        // the browser's own first tab is blank too
        let before: Vec<Value> = pages(port)?
            .iter()
            .map(|t| shared::item(t, "id").cloned())
            .collect::<Result<_>>()?;
        click(ws, "document.getElementById('ad-link').click(); 1")?;
        seen.insert("blank".into(), click(ws, "window.openBlank()")?);
        py::sleep(SETTLE_S);
        let mut leftover = Vec::new();
        for t in pages(port)? {
            // `t["id"] not in before and (t["url"] == "about:blank" or t["url"].startswith(...))`
            let id = shared::item(&t, "id")?;
            if py::contains(&before, py::hashable(id)?) {
                continue;
            }
            let url = shared::item(&t, "url")?;
            if py::eq(url, &json!("about:blank"))
                || py::text_for(url, "startswith")?.starts_with(&format!("http://{host}/"))
            {
                leftover.push(url.clone());
            }
        }
        seen.insert("leftover".into(), Value::List(leftover));
        activate(port, page)?;
        py::sleep(1.5); // the menu reads the page's count every second
        let count = menu.call(
            "Runtime.evaluate",
            json!({"returnByValue": true, "expression": "document.getElementById('page-count').textContent"}),
        )?;
        let value = shared::value_of(&count)?;
        let text = match &value {
            Value::Str(s) => s.to_string_lossy(),
            other if !py::truthy(other) => String::new(),
            other => {
                return Err(Error::Type(format!(
                    "expected string or bytes-like object, got '{}'",
                    shared::type_name(other)
                )))
            }
        };
        seen.insert("count".into(), json!(digits_of(&text)?));
        seen.insert("plain".into(), click(ws, "window.openPlain()")?);
        py::sleep(SETTLE_S);
        // "no pop-ups" for the page's site: the menu reloads the page
        activate(port, page)?;
        menu.call(
            "Runtime.evaluate",
            json!({"expression": "document.querySelector('[data-switch=popups]').click(); 1"}),
        )?;
        py::sleep(SETTLE_S + 1.0);
        seen.insert("switch_plain".into(), click(ws, "window.openPlain()")?);
        click(ws, "document.getElementById('plain-link').click(); 1")?;
        py::sleep(SETTLE_S);
        Ok(())
    })();
    menu.close();
    result
}

/// One mode; its problems, each named with the mode.
pub fn run_mode(browser: &Path, work: &Path, host: &str, mode: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp(&format!("popup-{mode}-"), work)?;
    let mut seen = Map::new();
    let mut server = Server::new(host)?;
    let mut proc = launch(
        browser,
        &profile,
        server.port,
        &[PAGE_HOST, PLAIN_HOST, host],
        mode != "control",
        &[],
    )?;
    let mut port: Option<u16> = None;
    let found = (|| -> Result<Vec<String>> {
        let devtools = *port.insert(devtools_port(&profile)?);
        if mode == "site-off" {
            allow_ads_on_page_site(devtools)?;
        }
        if mode != "control" {
            open(devtools, &format!("http://127.0.0.1:{}/warm.html", server.port))?;
            py::sleep(4.0);
        }
        let page = open(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        let mut ws = shared::connect(&page)?;
        let steps = (|| -> Result<()> {
            py::sleep(SETTLE_S);
            seen.insert("ad".into(), click(&mut ws, "window.openAd()")?);
            py::sleep(SETTLE_S);
            if mode == "native" {
                native_steps(devtools, &page, &mut ws, host, &mut seen)?;
            }
            Ok(())
        })();
        ws.close();
        steps?;
        seen.insert("asked".into(), server.sorted());
        let seen = Value::Map(seen.clone());
        Ok(if mode == "native" {
            native_problems(&seen, host)
        } else {
            opened_problems(&seen, host)
        })
    })();
    let found = match found {
        // except (OSError, RuntimeError, ValueError, KeyError): a TypeError is not caught
        Err(e) if shared::caught_key(&e) => Ok(vec![format!("the run failed: {e}")]),
        other => other,
    };
    let closed = match port {
        Some(port) => close_browser(port, &mut proc),
        None => {
            bench::stop(&mut proc, &profile);
            Ok(())
        }
    };
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    server.shutdown();
    closed?;
    let found = found?;
    let tail = if found.is_empty() {
        String::new()
    } else {
        format!("; {}", found.join("; "))
    };
    let _ = writeln!(
        out,
        "{}  {mode}: {}{tail}",
        verdict(&found),
        py::dumps(&Value::Map(seen))
    );
    Ok(found.into_iter().map(|p| format!("{mode}: {p}")).collect())
}

/// What `thoron-qa-adblock-ui adblock-popup-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let host = match a.read_lists() {
        Ok(text) => popup_host(&text),
        Err(e) => return shared::crashed(err, &e),
    };
    let Some(host) = host else {
        let _ = writeln!(out, "POPUP CHECK: FAILED (EasyList holds no plain pop-up host rule)");
        return 1;
    };
    let _ = writeln!(out, "    pop-up ad host: {host}");
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    let mut found = Vec::new();
    for mode in MODES {
        match run_mode(&a.browser_resolved(), &a.work, &host, mode, out) {
            Ok(problems) => found.extend(problems),
            Err(e) => return shared::crashed(err, &e),
        }
    }
    shared::finish(out, "POPUP", &found)
}
