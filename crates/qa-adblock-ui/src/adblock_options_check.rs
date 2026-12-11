// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-options-check`: native ad blocking, the Settings section of chrome://adblock, checked
//! end to end and offline (ROADMAP P5.38). Its whole description is [`DOC`].

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::adblock_menu_check::generic_class;
use crate::shared::{self, caught, eval, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, the Settings section of chrome://adblock, checked end to end and offline (ROADMAP P5.38).

The Settings are uBlock Origin's: the badge, the privacy options, the default behavior for every site and
"ignore generic cosmetic filters". The check clicks them on chrome://adblock as a person would. A local server
serves a test page under a name of its own (host-resolver rules; every other name fails, so nothing leaves the
PC): an element a generic EasyList hide rule hides, a web font, an image its security policy forbids, which
makes the browser send a CSP report, and a script that sets the title. Steps:

    defaults   the badge is on and every other setting off; the element is hidden, the font and the report
               are asked for, the script runs
    on         every setting on reads as on; the report is not sent, the element is shown (generic rules
               ignored), the font is not asked for (remote fonts blocked for every site)
    site       the menu's "remote fonts" switch off for the page's site (it was on from the default): the
               font is asked for there again, and chrome://adblock lists the site as an exception
    script     "Disable JavaScript": the page's script does not run
    off        every setting off again reads as off

    thoron-qa-adblock-ui adblock-options-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "options-check.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 3.0;
pub const OPTIONS: [&str; 12] = [
    "badge",
    "prefetch",
    "hyperlink-auditing",
    "webrtc",
    "block-csp-reports",
    "default-cosmetic",
    "default-media",
    "default-fonts",
    "javascript",
    "ignore-generic",
    "default-3p-script",
    "default-3p-frame",
];
/// The ones the steps turn on and check by what the page does; the rest are checked as read back.
pub const TURNED_ON: [&str; 6] = [
    "prefetch",
    "hyperlink-auditing",
    "webrtc",
    "block-csp-reports",
    "ignore-generic",
    "default-fonts",
];
pub const POLICY: &str = "img-src 'none'; report-uri /csp-report";

pub fn page_html(generic: &str) -> String {
    format!(
        "<!doctype html><title>no script</title>\
         <style>@font-face{{font-family:Check;src:url(/check.woff2) format('woff2');}}\
         #text{{font-family:Check,serif;}}</style>\
         <div class=\"{generic}\" id=\"generic\">an ad</div><p id=\"text\">text</p>\
         <img src=\"/forbidden.png\" alt=\"\">\
         <script>document.title = 'script ran';</script>"
    )
}

pub const READ_PAGE: &str = r#"JSON.stringify({generic: (() => { const e = document.getElementById('generic');
  return !e ? 'gone' : getComputedStyle(e).display === 'none' ? 'hidden' : 'shown'; })()})"#;
pub const READ_SETTINGS: &str = r#"JSON.stringify(Object.fromEntries(Array.from(document.querySelectorAll('[data-setting]'))
  .map((box) => [box.dataset.setting, box.checked])))"#;

pub fn settings_problems(step: &str, got: &Value, want_on: &[&str]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for name in OPTIONS {
        // `name not in got`, then `got[name]`: Python's `in` and indexing on what the page gave
        if !py::in_of(name, got)? {
            out.push(format!("{step}: the setting {name} is not on the page"));
            continue;
        }
        let value = py::index_of(got, name)?;
        if !py::eq(value, &json!(want_on.contains(&name))) {
            out.push(format!(
                "{step}: {name} reads {}",
                if py::truthy(value) { "on" } else { "off" }
            ));
        }
    }
    Ok(out)
}

pub fn page_problems(step: &str, seen: &Value, hidden: bool, font: bool, report: bool) -> Result<Vec<String>> {
    // Python's first `seen.get("generic")` raises its AttributeError for what is not a dict; past it every get is a dict's
    shared::pget(seen, "generic")?;
    let mut out = Vec::new();
    let get = |key: &str| shared::get(seen, key);
    let wanted = if hidden { "hidden" } else { "shown" };
    if !py::eq_of(get("generic"), &json!(wanted)) {
        out.push(format!(
            "{step}: the element of the generic rule is {}, not {wanted}",
            py::str_of(get("generic"))
        ));
    }
    if !py::eq_of(get("font"), &json!(font)) {
        out.push(format!(
            "{step}: the font was {}",
            if py::truthy_of(get("font")) {
                "asked for"
            } else {
                "not asked for"
            }
        ));
    }
    if !py::eq_of(get("report"), &json!(report)) {
        out.push(format!(
            "{step}: the CSP report was {}",
            if py::truthy_of(get("report")) {
                "sent"
            } else {
                "not sent"
            }
        ));
    }
    Ok(out)
}

/// The warm-up page, the test page with its policy, and the paths the page asked for on its own host.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub asked: Arc<Mutex<HashSet<String>>>,
}

impl Server {
    pub fn new(generic: &str) -> Result<Server> {
        let asked: Arc<Mutex<HashSet<String>>> = Arc::default();
        let record = asked.clone();
        let generic = generic.to_string();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET", "POST"], move |request, reply| {
            let name = shared::host_name(request);
            let keep = |path: &str| {
                record
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(path.to_string());
            };
            match request.method.as_str() {
                "GET" => {
                    if name == "127.0.0.1" && request.path == "/warm.html" {
                        shared::send(reply, 200, "text/html; charset=utf-8", WARM_HTML.as_bytes(), true, &[]);
                    } else if name == PAGE_HOST && request.path == "/page.html" {
                        let html = page_html(&generic);
                        shared::send(
                            reply,
                            200,
                            "text/html; charset=utf-8",
                            html.as_bytes(),
                            true,
                            &[("Content-Security-Policy", POLICY)],
                        );
                    } else {
                        if name == PAGE_HOST {
                            keep(&request.path);
                        }
                        shared::send(reply, 200, "application/octet-stream", &[0u8; 64], true, &[]);
                    }
                }
                "POST" => {
                    if name == PAGE_HOST {
                        keep(&request.path);
                    }
                    shared::send(reply, 200, "text/plain", b"ok", true, &[]);
                }
                _ => {}
            }
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    fn has(&self, path: &str) -> bool {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
    }

    fn clear(&self) {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// `_title()`: the title DevTools lists for the target `target_id` ("" when it lists none).
fn title(port: u16, target_id: &Value) -> Result<Value> {
    for target in shared::targets(port)? {
        if py::eq_of(py::get_of(&target, "id")?, target_id) {
            return Ok(py::get_of(&target, "title")?.cloned().unwrap_or(json!("")));
        }
    }
    Ok(json!(""))
}

struct Run<'a> {
    server: &'a Server,
    profile: PathBuf,
    proc: Process,
    port: u16,
    settings: Option<WebSocket>,
    page_target: Value,
    page: Option<WebSocket>,
}

impl<'a> Run<'a> {
    fn new(browser: &Path, work: &Path, server: &'a Server) -> Result<Run<'a>> {
        let profile = shared::mkdtemp("options-", work)?;
        let proc = launch(browser, &profile, server.port, &[PAGE_HOST], true, &[])?;
        let port = devtools_port(&profile)?;
        open(port, &format!("http://127.0.0.1:{}/warm.html", server.port))?;
        py::sleep(4.0);
        let settings = shared::open_ws(port, SETTINGS_URL)?;
        py::sleep(2.0);
        let page_target = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
        let page = shared::connect(&page_target)?;
        py::sleep(SETTLE_S);
        Ok(Run {
            server,
            profile,
            proc,
            port,
            settings: Some(settings),
            page_target,
            page: Some(page),
        })
    }

    fn settings(&mut self) -> &mut WebSocket {
        self.settings
            .as_mut()
            .expect("the settings page is open while the run lasts")
    }

    fn page(&mut self) -> &mut WebSocket {
        self.page.as_mut().expect("the page is open while the run lasts")
    }

    fn read_settings(&mut self) -> Result<Value> {
        shared::loads_or(&eval(self.settings(), READ_SETTINGS)?, "{}")
    }

    fn click(&mut self, names: &[&str]) -> Result<()> {
        for name in names {
            let script = format!(
                "document.querySelector('[data-setting={}]').click(); 1",
                py::dumps(&json!(name))
            );
            eval(self.settings(), &script)?;
            py::sleep(0.6);
        }
        py::sleep(1.0);
        Ok(())
    }

    fn load_page(&mut self) -> Result<Value> {
        self.server.clear();
        self.page().call("Page.reload", json!({"ignoreCache": true}))?;
        py::sleep(SETTLE_S);
        let mut seen = shared::dict(shared::loads_or(&eval(self.page(), READ_PAGE)?, "{}")?)?;
        seen.insert("font".into(), json!(self.server.has("/check.woff2")));
        seen.insert("report".into(), json!(self.server.has("/csp-report")));
        let id = shared::item(&self.page_target, "id")?.clone();
        seen.insert("title".into(), title(self.port, &id)?);
        Ok(Value::Map(seen))
    }

    fn fonts_switch_off_for_the_site(&mut self) -> Result<()> {
        let mut menu = shared::open_ws(self.port, MENU_URL)?;
        let result = (|| -> Result<()> {
            py::sleep(2.0);
            shared::activate(self.port, &self.page_target)?;
            py::sleep(1.5);
            eval(&mut menu, "document.querySelector('[data-switch=fonts]').click(); 1")?;
            py::sleep(SETTLE_S);
            Ok(())
        })();
        menu.close();
        result
    }

    fn listed_exception(&mut self) -> Result<bool> {
        eval(self.settings(), "location.reload(); 1")?;
        py::sleep(3.0);
        let mut text = eval(self.settings(), "document.getElementById('switches').innerText")?;
        if !py::truthy(&text) {
            text = json!("");
        }
        Ok(shared::is_in(PAGE_HOST, &text)? && shared::is_in("remote fonts allowed", &text)?)
    }

    fn close(mut self) -> Result<()> {
        shared::close(self.settings.take());
        shared::close(self.page.take());
        close_browser(self.port, &mut self.proc)?;
        files::rmtree(&self.profile);
        Ok(())
    }
}

fn title_is(seen: &Value, title: &str) -> bool {
    py::eq_of(shared::get(seen, "title"), &json!(title))
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, generic: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let mut server = Server::new(generic)?;
    let mut r: Option<Run> = None;
    let done = (|| -> Result<()> {
        let run = r.insert(Run::new(browser, work, &server)?);
        let got = run.read_settings()?;
        let seen = run.load_page()?;
        let mut found = settings_problems("defaults", &got, &["badge"])?;
        found.extend(page_problems("defaults", &seen, true, true, true)?);
        if !title_is(&seen, "script ran") {
            found.push("defaults: the script did not run".into());
        }
        steps.report("defaults", found, &py::repr(&seen));
        let mut names = vec!["badge"];
        names.extend(TURNED_ON);
        run.click(&names)?;
        let got = run.read_settings()?;
        let seen = run.load_page()?;
        let mut found = settings_problems("on", &got, &TURNED_ON)?;
        found.extend(page_problems("on", &seen, false, false, false)?);
        steps.report("on", found, &py::repr(&seen));
        run.fonts_switch_off_for_the_site()?;
        let seen = run.load_page()?;
        let mut found = page_problems("site", &seen, false, true, false)?;
        if !run.listed_exception()? {
            found.push("site: chrome://adblock does not list the site's exception".into());
        }
        steps.report("site", found, &py::repr(&seen));
        run.click(&["javascript"])?;
        let seen = run.load_page()?;
        let found = if title_is(&seen, "no script") {
            Vec::new()
        } else {
            vec![format!(
                "script: the page's script ran with JavaScript off (title {})",
                py::repr_of(shared::get(&seen, "title"))
            )]
        };
        steps.report("script", found, &py::repr(&seen));
        let mut names = vec!["badge", "javascript"];
        names.extend(TURNED_ON);
        run.click(&names)?;
        let got = run.read_settings()?;
        steps.report("off", settings_problems("off", &got, &["badge"])?, &py::repr(&got));
        Ok(())
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            steps.problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    let closed = r.map_or(Ok(()), Run::close);
    server.shutdown();
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-options-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let generic = match a.read_lists() {
        Ok(text) => generic_class(&text),
        Err(e) => return shared::crashed(err, &e),
    };
    let Some(generic) = generic else {
        let _ = writeln!(out, "OPTIONS CHECK: FAILED (EasyList holds no generic hide rule)");
        return 1;
    };
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, &generic, out) {
        Ok(problems) => shared::finish(out, "OPTIONS", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
