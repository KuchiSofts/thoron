// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/adblock_menu_check.py: native ad blocking, the toolbar menu, its switches, the element picker and
//! the zapper, checked end to end and offline (ROADMAP P5.31). Its whole description is [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use regex::Regex;
use serde_json::{json, Map, Value};

use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::server::{self, Protocol};
pub use crate::shared::ad_host;
use crate::shared::{self, caught, eval, verdict, Options};

pub const DOC: &str = r#"Native ad blocking, the toolbar menu, its switches, the element picker and the zapper, checked end to end and
offline (ROADMAP P5.31).

The menu (chrome://adblock-menu.top-chrome) normally opens from the shield in the toolbar; opened as a tab, it
works on the tab before it, which is how this check drives it. A local server serves a test page under a name
of its own (host-resolver rules; every other name fails, so nothing leaves the PC). The page has an image from
an ad host EasyList blocks, an element a generic EasyList hide rule hides, a web font, a WAV sound larger than
the large-media limit, an element to pick and one to zap. Steps:

    menu      the menu names the page's site, counts the blocked image, lists the ad host, shows the share
              blocked and the domains connected out of all
    collapse  a blocked 300x250 ad image and ad frame take up no space on the page
    fonts     with "Remote fonts" on, the font is never asked for; off again, it is
    3p        with "3rd-party scripts" or "3rd-party frames" on, the script or frame of another site is never
              asked for; off again, it is
    media     with "Large media" on, the sound fails to load; off again, it loads
    cosmetic  with "No hiding" on, the generic hide rule hides nothing; off again, it hides
    power     with the big switch off, the ad host is asked for; on again, it is not
    picker    "Block element", a click on the element and Enter: a rule for the site is in My filters and
              the element is hidden after a reload
    zapper    "Zapper" and a click on an element: it is gone, the rest of the page stays, and a page that
              was locked (no scrolling, as under a cookie wall) can scroll again

    py -3 -I tools/qa/adblock_menu_check.py --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "menu-check.test";
/// A plain host of another site: its script and frame for the third-party switches.
pub const THIRD_HOST: &str = "third-menu.test";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const MEDIA_LIMIT: usize = 50 * 1024;
pub const SETTLE_S: f64 = 3.0;

fn generic_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^##\.([A-Za-z][A-Za-z0-9_-]{2,40})$").expect("the generic rule pattern"))
}

/// The class of the first plain generic hide rule of EasyList (`##.name`).
pub fn generic_class(lists_text: &str) -> Option<String> {
    let mut current = String::new();
    for line in py::splitlines(lists_text).into_iter().map(py::strip) {
        if let Some(rest) = line.strip_prefix(shared::MARKER) {
            current = py::strip(rest).to_string();
        } else if current == "easylist" {
            if let Some(m) = generic_re().captures(line) {
                let class = &m[1];
                let lower = class.to_lowercase();
                if !NOT_FOR_REPORTS.iter().any(|word| lower.contains(word)) {
                    return Some(class.to_string());
                }
            }
        }
    }
    None
}

/// A real, silent, mono 16-bit WAV file, larger than the large-media limit (`wav_bytes(seconds, rate)`).
pub fn wav_bytes_with(seconds: f64, rate: u32) -> Vec<u8> {
    let frames = (seconds * rate as f64) as usize;
    let data_len = (2 * frames) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.resize(out.len() + data_len as usize, 0);
    out
}

/// `wav_bytes()`: 2 seconds at 22050 frames a second.
pub fn wav_bytes() -> Vec<u8> {
    wav_bytes_with(2.0, 22050)
}

pub const FONT_CSS: &[u8] =
    b"@font-face{font-family:Check;src:url(/check.woff2) format('woff2');}#text{font-family:Check,serif;}";

pub fn page_html(host: &str, generic: &str) -> String {
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron menu check</title>\
         <link rel=\"stylesheet\" href=\"/font.css\">\
         <style>#pick-target{{width:300px;height:80px;background:#fd0;margin:20px}}\
         #zap-me{{width:300px;height:60px;background:#0cf;margin:20px}}</style></head><body>\
         <p id=\"text\">Text in a web font</p>\
         <div id=\"pick-target\" class=\"thoron-offer\">Special offer</div>\
         <div id=\"zap-me\">Zap me</div><p id=\"keep\">Stays</p>\
         <div class=\"{generic}\" id=\"generic\">generic ad</div>\
         <img id=\"ad\" src=\"http://{host}/banner.gif\" width=\"1\" height=\"1\" alt=\"\">\
         <img id=\"ad-box\" src=\"http://{host}/box.gif\" width=\"300\" height=\"250\" alt=\"\">\
         <iframe id=\"ad-frame\" src=\"http://{host}/frame.html\" width=\"300\" height=\"250\"></iframe>\
         <audio id=\"sound\" src=\"/sound.wav\" preload=\"auto\"></audio>\
         <script>window.report = {{sound: \"waiting\"}};\
         const s = document.getElementById('sound');\
         s.addEventListener('loadeddata', () => {{ window.report.sound = 'loaded'; }});\
         s.addEventListener('error', () => {{ window.report.sound = 'error'; }});\
         </script><script src=\"http://{THIRD_HOST}/lib.js\"></script>\
         <iframe id=\"third-frame\" src=\"http://{THIRD_HOST}/frame3.html\" width=\"20\" height=\"20\"></iframe>\
         </body></html>"
    )
}

fn digits(text: &str) -> Option<u128> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

pub fn menu_problems(menu: &Value, host: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !py::eq_of(shared::get(menu, "site"), &json!(PAGE_HOST)) {
        out.push(format!(
            "the menu names {}, not {PAGE_HOST}",
            py::repr_of(shared::get(menu, "site"))
        ));
    }
    if !py::truthy_of(shared::get(menu, "pageCount")) {
        out.push("the menu counts nothing blocked on the page".into());
    }
    let sites = shared::get(menu, "sites").and_then(Value::as_array);
    let listed = sites.is_some_and(|sites| {
        sites.iter().any(|pair| {
            pair.as_array()
                .is_some_and(|p| p.len() == 2 && py::eq(&p[0], &json!(host)))
        })
    });
    if !listed {
        out.push(format!("the menu does not list {host}"));
    }
    // as uBlock Origin's: the share blocked, and domains reached out of all the page asked (the page's own
    // domain is reached, the ad's is not)
    if !shared::text_of(menu, "share").ends_with("%)") {
        out.push(format!(
            "the menu shows no share blocked ({})",
            py::repr_of(shared::get(menu, "share"))
        ));
    }
    let domains = shared::text_of(menu, "domains");
    let (connected, all) = domains.split_once(" of ").unwrap_or((&domains, ""));
    let fine = match (digits(connected), digits(all)) {
        (Some(connected), Some(all)) => 1 <= connected && connected < all,
        _ => false,
    };
    if !fine {
        out.push(format!(
            "the menu's domains connected read {}",
            py::repr_of(shared::get(menu, "domains"))
        ));
    }
    out
}

pub fn collapse_problems(seen: &Value) -> Vec<String> {
    [("ad image", "box"), ("ad frame", "frame")]
        .iter()
        .filter(|(_, key)| !py::eq_of(shared::get(seen, key), &json!(0)))
        .map(|(what, key)| {
            format!(
                "the blocked {what} still takes {} px",
                py::str_of(shared::get(seen, key))
            )
        })
        .collect()
}

pub fn switch_problems(name: &str, on: bool, seen: &Value) -> Vec<String> {
    let state = if on { "on" } else { "off" };
    let get = |key: &str| shared::get(seen, key);
    if name == "fonts" && py::eq_of(get("font"), &json!(on)) {
        return vec![format!(
            "with Remote fonts {state}, the font was {}",
            if on { "asked for" } else { "not asked for" }
        )];
    }
    if name == "media" && !py::eq_of(get("sound"), &json!(if on { "error" } else { "loaded" })) {
        return vec![format!(
            "with Large media {state}, the sound is {}",
            py::repr_of(get("sound"))
        )];
    }
    if (name == "3p-script" || name == "3p-frame") && py::eq_of(get(name), &json!(on)) {
        let what = if name == "3p-script" { "script" } else { "frame" };
        return vec![format!(
            "with third-party {what}s {state}, the {what} of the other site was {}",
            if on { "asked for" } else { "not asked for" }
        )];
    }
    if name == "cosmetic" && !py::eq_of(get("generic"), &json!(if on { "shown" } else { "hidden" })) {
        return vec![format!(
            "with No hiding {state}, the generic ad is {}",
            py::repr_of(get("generic"))
        )];
    }
    if name == "power" && !py::eq_of(get("ad"), &json!(on)) {
        return vec![format!(
            "with blocking {} for the site, the ad host was {}",
            if on { "off" } else { "on" },
            if on { "not asked for" } else { "asked for" }
        )];
    }
    Vec::new()
}

pub fn picker_problems(my_filters: &str, element: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let start = format!("{PAGE_HOST}##");
    if !py::splitlines(my_filters).iter().any(|line| line.starts_with(&start)) {
        out.push("the picker added no rule for the site to My filters".into());
    }
    if !py::eq(element, &json!("hidden")) {
        out.push(format!("after a reload the picked element is {}", py::repr(element)));
    }
    out
}

pub fn zapper_problems(result: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !py::truthy_of(shared::get(result, "zapped")) {
        out.push("the zapped element is still in the page".into());
    }
    if !py::truthy_of(shared::get(result, "kept")) {
        out.push("the zapper took more than the element".into());
    }
    if shared::get(result, "locked") != Some(&Value::Bool(false)) {
        out.push("the page cannot scroll after the zapper took out what had locked it".into());
    }
    out
}

/// The test page, its font, sound and the ad host's answers; every request is kept as (name, path).
pub struct Server {
    inner: server::Server,
    pub port: u16,
    pub asked: Arc<Mutex<Vec<(String, String)>>>,
}

impl Server {
    pub fn new(host: &str, generic: &str) -> Result<Server> {
        let asked: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let record = asked.clone();
        let (host, generic) = (host.to_string(), generic.to_string());
        let inner = server::Server::start(Protocol::Http10, move |request, reply| {
            if request.method != "GET" {
                return reply.unsupported(&request.method);
            }
            let name = server::host_name(request);
            let path = server::path_only(request).to_string();
            record
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((name.clone(), path.clone()));
            let wav;
            let (kind, body): (&str, &[u8]) = if name == "127.0.0.1" && path == "/warm.html" {
                ("text/html; charset=utf-8", WARM_HTML.as_bytes())
            } else if name == PAGE_HOST && path == "/page.html" {
                let html = page_html(&host, &generic);
                return server::send(reply, 200, "text/html; charset=utf-8", html.as_bytes(), true, &[]);
            } else if name == PAGE_HOST && path == "/font.css" {
                ("text/css", FONT_CSS)
            } else if name == PAGE_HOST && path == "/check.woff2" {
                let mut font = b"wOF2".to_vec();
                font.resize(64, 0);
                return server::send(reply, 200, "font/woff2", &font, true, &[]);
            } else if name == PAGE_HOST && path == "/sound.wav" {
                wav = wav_bytes();
                ("audio/wav", &wav)
            } else {
                ("image/gif", b"GIF89a")
            };
            server::send(reply, 200, kind, body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    fn asked(&self) -> Vec<(String, String)> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn clear(&self) {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

pub const READ_MENU: &str = r#"JSON.stringify({site: document.getElementById('site').textContent,
  power: document.getElementById('power').getAttribute('aria-pressed'),
  pageCount: Number(document.getElementById('page-count').textContent.replace(/\D/g, '')),
  share: document.getElementById('page-share').textContent,
  domains: document.getElementById('domains').textContent,
  sites: Array.from(document.querySelectorAll('#sites li')).map((li) =>
    [li.querySelector('.host').textContent, Number(li.querySelector('.n').textContent.replace(/\D/g, ''))])})"#;
pub const READ_PAGE: &str = r#"JSON.stringify({sound: window.report && window.report.sound,
  generic: (() => { const e = document.getElementById('generic');
    return !e ? 'gone' : getComputedStyle(e).display === 'none' ? 'hidden' : 'shown'; })(),
  promo: (() => { const e = document.getElementById('pick-target');
    return !e ? 'gone' : getComputedStyle(e).display === 'none' ? 'hidden' : 'shown'; })(),
  zapped: !document.getElementById('zap-me'), kept: !!document.getElementById('keep'),
  locked: getComputedStyle(document.documentElement).overflowY === 'hidden',
  box: Math.round(document.getElementById('ad-box').getBoundingClientRect().width),
  frame: Math.round(document.getElementById('ad-frame').getBoundingClientRect().width)})"#;

/// The browser with the test page and the menu open.
struct Run<'a> {
    server: &'a Server,
    host: String,
    profile: PathBuf,
    proc: Process,
    port: u16,
    page: Option<WebSocket>,
    menu: Option<WebSocket>,
}

impl<'a> Run<'a> {
    fn new(browser: &Path, work: &Path, server: &'a Server, host: &str) -> Result<Run<'a>> {
        let profile = shared::mkdtemp("menu-", work)?;
        let proc = launch(
            browser,
            &profile,
            server.port,
            &[PAGE_HOST, THIRD_HOST, host],
            true,
            &[],
        )?;
        let port = devtools_port(&profile)?;
        open(port, &format!("http://127.0.0.1:{}/warm.html", server.port))?;
        py::sleep(4.0);
        let page = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
        let page_ws = shared::connect(&page)?;
        py::sleep(SETTLE_S);
        let menu = shared::open_ws(port, MENU_URL)?;
        py::sleep(2.0);
        // The page stays in front: a tab behind another gets no mouse input and loads no media. The menu,
        // a tab of its own here, then works on the active tab, as it does from the toolbar.
        shared::activate(port, &page)?;
        py::sleep(1.0);
        Ok(Run {
            server,
            host: host.to_string(),
            profile,
            proc,
            port,
            page: Some(page_ws),
            menu: Some(menu),
        })
    }

    fn page(&mut self) -> &mut WebSocket {
        self.page.as_mut().expect("the page is open while the run lasts")
    }

    fn menu(&mut self) -> &mut WebSocket {
        self.menu.as_mut().expect("the menu is open while the run lasts")
    }

    fn read_menu(&mut self) -> Result<Value> {
        shared::loads_or(&eval(self.menu(), READ_MENU)?, "{}")
    }

    fn read_page(&mut self) -> Result<Value> {
        shared::loads_or(&eval(self.page(), READ_PAGE)?, "{}")
    }

    fn click_menu(&mut self, selector: &str) -> Result<()> {
        let script = format!("document.querySelector({}).click(); 1", py::dumps(&json!(selector)));
        eval(self.menu(), &script).map(|_| ())
    }

    /// What the page and the server saw after the menu reloaded the page.
    fn after_reload(&mut self) -> Result<Map<String, Value>> {
        self.server.clear();
        py::sleep(SETTLE_S + 1.0);
        let mut seen = shared::dict(self.read_page()?)?;
        let asked = self.server.asked();
        let has = |name: &str, path: &str| asked.iter().any(|(n, p)| n == name && p == path);
        seen.insert("font".into(), json!(has(PAGE_HOST, "/check.woff2")));
        seen.insert("ad".into(), json!(asked.iter().any(|(name, _)| *name == self.host)));
        seen.insert("3p-script".into(), json!(has(THIRD_HOST, "/lib.js")));
        seen.insert("3p-frame".into(), json!(has(THIRD_HOST, "/frame3.html")));
        Ok(seen)
    }

    fn click_page(&mut self, element_id: &str) -> Result<()> {
        let script = format!(
            "JSON.stringify(document.getElementById({}).getBoundingClientRect())",
            py::dumps(&json!(element_id))
        );
        let rect = shared::loads(&eval(self.page(), &script)?)?;
        let (x, y) = shared::middle(&rect, None)?;
        shared::click_at(self.page(), x, y, 0.2)
    }

    fn press_enter(&mut self) -> Result<()> {
        for kind in ["keyDown", "keyUp"] {
            let text = if kind == "keyDown" { "\r" } else { "" };
            self.page().call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": text}),
            )?;
        }
        Ok(())
    }

    fn my_filters(&self) -> Result<String> {
        let path = self.profile.join("Thoron Adblock").join("my-filters.txt");
        match files::read_text(&path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(shared::file_error(&e, &path)),
            Err(_) => Ok(String::new()),
        }
    }

    fn close(mut self) -> Result<()> {
        shared::close(self.menu.take());
        shared::close(self.page.take());
        close_browser(self.port, &mut self.proc)?;
        files::rmtree(&self.profile);
        Ok(())
    }
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, host: &str, generic: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new(host, generic)?;
    let mut r: Option<Run> = None;
    let steps = (|| -> Result<()> {
        let run = r.insert(Run::new(browser, work, &server, host)?);
        let menu = run.read_menu()?;
        let found = menu_problems(&menu, host);
        let _ = writeln!(out, "{}  menu: {}", verdict(&found), py::repr(&menu));
        problems.extend(found.iter().map(|p| format!("menu: {p}")));
        let seen = run.read_page()?;
        let found = collapse_problems(&seen);
        let _ = writeln!(
            out,
            "{}  collapse: image {} px, frame {} px",
            verdict(&found),
            py::str_of(shared::get(&seen, "box")),
            py::str_of(shared::get(&seen, "frame"))
        );
        problems.extend(found.iter().map(|p| format!("collapse: {p}")));
        for (name, selector) in [
            ("fonts", "[data-switch=fonts]"),
            ("media", "[data-switch=media]"),
            ("cosmetic", "[data-switch=cosmetic]"),
            ("3p-script", "[data-switch=\"3p-script\"]"),
            ("3p-frame", "[data-switch=\"3p-frame\"]"),
            ("power", "#power"),
        ] {
            for on in [true, false] {
                run.click_menu(selector)?;
                let seen = Value::Object(run.after_reload()?);
                let found = switch_problems(name, on, &seen);
                let _ = writeln!(
                    out,
                    "{}  {name} {}: {}",
                    verdict(&found),
                    if on { "on" } else { "off" },
                    py::repr(&seen)
                );
                problems.extend(found.iter().map(|p| format!("{name}: {p}")));
            }
        }
        // the picker: the menu starts it in the page; a click picks; Enter creates the rule
        run.click_menu("#picker")?;
        py::sleep(1.0);
        run.click_page("pick-target")?;
        py::sleep(0.5);
        run.press_enter()?;
        py::sleep(2.0);
        run.page().call("Page.reload", Value::Null)?;
        py::sleep(SETTLE_S);
        let mine = run.my_filters()?;
        let promo = run.read_page()?;
        let found = picker_problems(&mine, shared::get(&promo, "promo").unwrap_or(&Value::Null));
        let _ = writeln!(
            out,
            "{}  picker: My filters {}",
            verdict(&found),
            thoron_common::python::repr(py::strip(&mine))
        );
        problems.extend(found.iter().map(|p| format!("picker: {p}")));
        // the zapper; the page is locked as a cookie wall locks it (the zapper unlocks it, as uBlock
        // Origin's does)
        run.page().call(
            "Runtime.evaluate",
            json!({"expression": "document.documentElement.style.overflow = 'hidden'; 1"}),
        )?;
        run.click_menu("#zapper")?;
        py::sleep(1.0);
        run.click_page("zap-me")?;
        py::sleep(0.5);
        run.page().call(
            "Input.dispatchKeyEvent",
            json!({"type": "keyDown", "key": "Escape", "code": "Escape", "windowsVirtualKeyCode": 27}),
        )?;
        let result = run.read_page()?;
        let found = zapper_problems(&result);
        let _ = writeln!(out, "{}  zapper: {}", verdict(&found), py::repr(&result));
        problems.extend(found.iter().map(|p| format!("zapper: {p}")));
        Ok(())
    })();
    let outcome = match steps {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    let closed = match r {
        Some(run) => run.close(),
        None => Ok(()),
    };
    server.shutdown();
    closed?;
    outcome?;
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-menu-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let text = match a.read_lists() {
        Ok(text) => text,
        Err(e) => return shared::crashed(err, &e),
    };
    let (host, generic) = match (ad_host(&text), generic_class(&text)) {
        (Some(host), Some(generic)) => (host, generic),
        _ => {
            let _ = writeln!(
                out,
                "MENU CHECK: FAILED (EasyList holds no plain host rule or generic hide rule)"
            );
            return 1;
        }
    };
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, &host, &generic, out) {
        Ok(problems) => shared::finish(out, "MENU", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
