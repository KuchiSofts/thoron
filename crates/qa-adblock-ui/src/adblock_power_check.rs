// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-power-check`: native ad blocking, its own switch for every site, checked end to end
//! and offline (ROADMAP P5.70). Its whole description is [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval_checked, text_of, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, its own switch for every site, checked end to end and offline (ROADMAP P5.70).

The blocker is switched off and on while the browser runs, as uBlock Origin is: from chrome://adblock, from
the menu of the shield and with a keyboard shortcut, off for good or for a while. A local server serves a page
with an element a rule hides and an image from a host a rule blocks (host-resolver rules; every other name
fails, so nothing leaves the PC). Steps:

    on        the rules work: the image is never asked for, the element is hidden
    off       switched off on chrome://adblock: on a reload the image is asked for and the element shows; the
              page says so, and so does the menu
    back      switched on again: blocked and hidden again, with no restart
    menu      the menu's switch asks for how long; "Until I turn it on" turns it off and reloads the tab; the
              big button turns it on again
    shortcut  the shortcut "Blocking off or on for every site" switches it off and on
    while     off for a minute: the page says until when, and blocking is back on by itself after it
    kept      off for good stays off when the browser starts again; off until the browser closes does not

    thoron-qa-adblock-ui adblock-power-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "power-page.test";
pub const AD_HOST: &str = "ads.power-page.test";
pub const PAGE_URL: &str = "http://power-page.test/page.html";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 2.5;
pub const FILTERS: &str = "||ads.power-page.test^\npower-page.test##.banner";
pub const PAGE: &str = "<!doctype html><title>Thoron power check</title><div class=\"banner\" id=\"b\">an ad</div>\
                        <img id=\"ad\" src=\"http://ads.power-page.test/ad.png\" width=\"20\" height=\"20\"><p>after</p>";
/// A 1x1 transparent PNG.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49,
    0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xf8, 0xff, 0xff, 0x3f, 0x00, 0x05, 0xfe, 0x02, 0xfe, 0xa7, 0xd6, 0xa5, 0xff,
    0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];
pub const READ_PAGE: &str = "JSON.stringify({banner: getComputedStyle(document.getElementById('b')).display})";
pub const READ_MENU: &str = r#"JSON.stringify({pill: document.getElementById('everywhere').textContent,
  pressed: document.getElementById('everywhere').getAttribute('aria-pressed'),
  pause: document.getElementById('pause').hidden, state: document.getElementById('state').textContent,
  power: document.getElementById('power').getAttribute('aria-pressed')})"#;
/// CDP modifiers: Alt 1, Ctrl 2.
pub const CTRL_ALT: i64 = 3;

/// `seen`: the element's display and how often the image was asked for on the last load.
pub fn page_problems(step: &str, seen: &Value, blocking: bool) -> Result<Vec<String>> {
    // Python's first `seen.get("asked")` raises its AttributeError for what is not a dict; past it every get is a dict's
    shared::pget(seen, "asked")?;
    let mut out = Vec::new();
    let asked = py::truthy_of(shared::get(seen, "asked"));
    let hidden = py::eq_of(shared::get(seen, "banner"), &json!("none"));
    let shown = py::repr(seen);
    if blocking && asked {
        out.push(format!("{step}: the image of the blocked host was asked for ({shown})"));
    }
    if !blocking && !asked {
        out.push(format!(
            "{step}: the image was not asked for, blocking is still on ({shown})"
        ));
    }
    if blocking && !hidden {
        out.push(format!("{step}: the element the rule hides shows ({shown})"));
    }
    if !blocking && hidden {
        out.push(format!("{step}: the element is still hidden ({shown})"));
    }
    Ok(out)
}

pub fn settings_problems(step: &str, settings: &Value, on: bool, state: &str) -> Result<Vec<String>> {
    // Python's first `settings.get("blocking")` raises its AttributeError for what is not a dict; past it every get is a dict's
    shared::pget(settings, "blocking")?;
    let mut out = Vec::new();
    // `is not on`: only the very boolean passes (1 is not True)
    if !matches!(shared::get(settings, "blocking"), Some(Value::Bool(b)) if *b == on) {
        out.push(format!(
            "{step}: chrome://adblock has blocking {}, not {}",
            py::repr_of(shared::get(settings, "blocking")),
            shared::py_bool(on)
        ));
    }
    if !state.is_empty() && !text_of(settings, "state").starts_with(state) {
        out.push(format!(
            "{step}: chrome://adblock says {}",
            py::repr_of(shared::get(settings, "state"))
        ));
    }
    Ok(out)
}

pub fn menu_problems(step: &str, seen: &Value, on: bool, pause: bool) -> Result<Vec<String>> {
    // Python's first `seen.get("pressed")` raises its AttributeError for what is not a dict; past it every get is a dict's
    shared::pget(seen, "pressed")?;
    let get = |key: &str| shared::get(seen, key);
    let mut out = Vec::new();
    if !py::eq_of(get("pressed"), &json!(if on { "true" } else { "false" }))
        || !py::eq_of(get("pill"), &json!(if on { "On" } else { "Off" }))
    {
        out.push(format!(
            "{step}: the menu's switch shows {} ({})",
            py::repr_of(get("pill")),
            py::str_of(get("pressed"))
        ));
    }
    if !matches!(get("pause"), Some(Value::Bool(b)) if *b == !pause) {
        out.push(format!(
            "{step}: the menu's choices of how long are {}",
            if py::truthy_of(get("pause")) { "hidden" } else { "shown" }
        ));
    }
    if !on && !text_of(seen, "state").starts_with("Thoron adblock is off for every site") {
        out.push(format!("{step}: the menu says {}", py::repr_of(get("state"))));
    }
    Ok(out)
}

/// Off for one minute: back on about a minute from `now_ms`.
pub fn while_problems(back_at: Option<&Value>, now_ms: f64) -> Vec<String> {
    let fine = shared::number(back_at).is_some_and(|at| now_ms + 40_000.0 <= at && at <= now_ms + 80_000.0);
    if fine {
        Vec::new()
    } else {
        vec![format!(
            "while: it comes back on at {}, not about a minute from now",
            py::repr_of(back_at)
        )]
    }
}

/// The page, and the blocked image, counted as it is asked for.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub asked: Arc<AtomicI64>,
}

impl Server {
    pub fn new() -> Result<Server> {
        let asked = Arc::new(AtomicI64::new(0));
        let count = asked.clone();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let (body, kind): (&[u8], &str) = if request.path.starts_with("/ad.png") {
                count.fetch_add(1, Ordering::SeqCst);
                (PNG, "image/png")
            } else {
                (PAGE.as_bytes(), "text/html; charset=utf-8")
            };
            shared::send(reply, 200, kind, body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    fn asked(&self) -> i64 {
        self.asked.load(Ordering::SeqCst)
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// `_call()`: a message of chrome://adblock, as its own script sends it; its answer.
pub fn call_script(name: &str, args: &Value) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js'); \
         return JSON.stringify(await sendWithPromise({}, ...{})); }})()",
        py::dumps(&json!(name)),
        py::dumps(args)
    )
}

fn call(ws: &mut WebSocket, name: &str, args: Value) -> Result<Value> {
    shared::loads_or(&eval_checked(ws, &call_script(name, &args))?, "null")
}

fn time_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
        * 1000.0
}

/// The browser of the run, started again for the step "kept".
struct Browser<'a> {
    browser: &'a Path,
    profile: PathBuf,
    server_port: u16,
    proc: Option<Process>,
    port: Option<u16>,
}

impl Browser<'_> {
    fn start(&mut self) -> Result<WebSocket> {
        // it names the port of the run before
        let _ = std::fs::remove_file(self.profile.join("DevToolsActivePort"));
        self.proc = Some(launch(
            self.browser,
            &self.profile,
            self.server_port,
            &[PAGE_HOST, AD_HOST],
            true,
            &[],
        )?);
        let port = *self.port.insert(devtools_port(&self.profile)?);
        let settings = shared::open_ws(port, SETTINGS_URL)?;
        py::sleep(SETTLE_S);
        Ok(settings)
    }

    fn stop(&mut self) -> Result<()> {
        if let (Some(port), Some(proc)) = (self.port, self.proc.as_mut()) {
            close_browser(port, proc)?;
        }
        self.port = None;
        Ok(())
    }
}

/// What the browser says, and what the page shows once it is looked at (a tab in the background gets its timers
/// late; looked at again, it shows the switch at once).
fn settings_now(settings: &mut WebSocket) -> Result<Value> {
    settings.call("Page.bringToFront", Value::Null)?;
    let mut got = Value::Map(Default::default());
    for _ in 0..20 {
        let answer = call(settings, "getSettings", json!([]))?;
        // `got = ... or {}`, then `got["state"] = _eval(...)`: the page is asked first, then the assignment
        // refuses what is not a dict
        let answer = py::or_else(answer, json!({}));
        let state = eval_checked(settings, "document.getElementById('blocking-state').textContent")?;
        let mut map = shared::dict(answer)?;
        map.insert("state".into(), state);
        map.insert(
            "box".into(),
            eval_checked(settings, "document.getElementById('blocking').checked")?,
        );
        got = Value::Map(map);
        let blocking = shared::get(&got, "blocking");
        let state = py::str_of(shared::get(&got, "state"));
        let want = if py::truthy_of(blocking) {
            "Thoron adblock is on"
        } else {
            "Thoron adblock is off"
        };
        if shared::is_same(shared::get(&got, "box"), blocking) && state.starts_with(want) {
            break;
        }
        py::sleep(0.5);
    }
    Ok(got)
}

fn load(page: &mut WebSocket, server: &Server) -> Result<Value> {
    let before = server.asked();
    page.call("Page.reload", json!({"ignoreCache": true}))?;
    py::sleep(SETTLE_S);
    let mut seen = shared::dict(shared::loads_or(&eval_checked(page, READ_PAGE)?, "{}")?)?;
    seen.insert("asked".into(), json!(server.asked() - before));
    Ok(Value::Map(seen))
}

fn listed(items: &[Value]) -> String {
    py::repr(&Value::List(items.to_vec()))
}

fn get_or_none(value: &Value, key: &str) -> Value {
    shared::get(value, key).cloned().unwrap_or(Value::Null)
}

fn steps_on(b: &mut Browser, server: &Server, steps: &mut Steps) -> Result<()> {
    let mut settings = b.start()?;
    let answer = call(&mut settings, "setMyFilters", json!([FILTERS]))?;
    if py::truthy(&answer) {
        return Err(Error::Runtime(format!(
            "the filters were not taken: {}",
            py::repr(&answer)
        )));
    }
    let port = b.port.unwrap_or(0);
    let mut page = shared::open_ws(port, PAGE_URL)?;
    py::sleep(SETTLE_S);

    let seen = load(&mut page, server)?;
    steps.report("on", page_problems("on", &seen, true)?, &py::repr(&seen));

    // the box on chrome://adblock, as a person clicks it
    eval_checked(&mut settings, "document.getElementById('blocking').click(); 1")?;
    py::sleep(1.5);
    let now = settings_now(&mut settings)?;
    let seen = load(&mut page, server)?;
    let mut found = page_problems("off", &seen, false)?;
    found.extend(settings_problems(
        "off",
        &now,
        false,
        "Thoron adblock is off for every site.",
    )?);
    steps.report(
        "off",
        found,
        &listed(&[seen, get_or_none(&now, "blocking"), get_or_none(&now, "state")]),
    );

    eval_checked(&mut settings, "document.getElementById('blocking').click(); 1")?;
    py::sleep(1.5);
    let now = settings_now(&mut settings)?;
    let seen = load(&mut page, server)?;
    let mut found = page_problems("back", &seen, true)?;
    found.extend(settings_problems(
        "back",
        &now,
        true,
        "Thoron adblock is on for every site.",
    )?);
    steps.report(
        "back",
        found,
        &listed(&[seen, get_or_none(&now, "blocking"), get_or_none(&now, "state")]),
    );

    // the menu, opened as a tab: it acts on the tab before it, the page
    page.call("Page.bringToFront", Value::Null)?;
    let mut menu = shared::open_ws(port, MENU_URL)?;
    let menu_step = (|| -> Result<()> {
        py::sleep(SETTLE_S);
        let read = |menu: &mut WebSocket| shared::loads_or(&eval_checked(menu, READ_MENU)?, "{}");
        let first = read(&mut menu)?;
        let mut found = menu_problems("menu", &first, true, false)?;
        eval_checked(&mut menu, "document.getElementById('everywhere').click(); 1")?;
        py::sleep(0.5);
        let asking = read(&mut menu)?;
        found.extend(menu_problems("menu", &asking, true, true)?);
        let before = server.asked();
        eval_checked(
            &mut menu,
            "document.querySelector('#pause [data-minutes=\"0\"]').click(); 1",
        )?;
        py::sleep(SETTLE_S + 1.0);
        let off = read(&mut menu)?;
        found.extend(menu_problems("menu", &off, false, false)?);
        if server.asked() == before {
            found.push("menu: the tab was not loaded again, or the image is still blocked".into());
        }
        eval_checked(&mut menu, "document.getElementById('power').click(); 1")?;
        py::sleep(SETTLE_S);
        let back = read(&mut menu)?;
        found.extend(menu_problems("menu", &back, true, false)?);
        steps.report(
            "menu",
            found,
            &listed(&[
                get_or_none(&asking, "pause"),
                get_or_none(&off, "pill"),
                get_or_none(&off, "state"),
                get_or_none(&back, "pill"),
            ]),
        );
        Ok(())
    })();
    menu.close();
    menu_step?;

    // the shortcut, on the page
    call(&mut settings, "setShortcut", json!(["blocking", "Ctrl+Alt+Q"]))?;
    page.call("Page.bringToFront", Value::Null)?;
    let press = |page: &mut WebSocket| -> Result<()> {
        for kind in ["rawKeyDown", "keyUp"] {
            page.call(
                "Input.dispatchKeyEvent",
                json!({"type": kind, "modifiers": CTRL_ALT, "code": "KeyQ", "key": "q",
                       "windowsVirtualKeyCode": 81, "nativeVirtualKeyCode": 81}),
            )?;
            py::sleep(0.1);
        }
        py::sleep(SETTLE_S);
        Ok(())
    };
    let blocking_now = |settings: &mut WebSocket| -> Result<Value> {
        let answer = call(settings, "getSettings", json!([]))?;
        // `(_call(...) or {}).get("blocking")`
        let answer = py::or_else(answer, json!({}));
        Ok(shared::pget(&answer, "blocking")?.cloned().unwrap_or(Value::Null))
    };
    press(&mut page)?;
    let first = blocking_now(&mut settings)?;
    press(&mut page)?;
    let second = blocking_now(&mut settings)?;
    let found = if py::eq(&first, &json!(false)) && py::eq(&second, &json!(true)) {
        Vec::new()
    } else {
        vec![format!(
            "shortcut: blocking went {}, {}",
            py::repr(&first),
            py::repr(&second)
        )]
    };
    steps.report("shortcut", found, &listed(&[first, second]));

    // off for a minute
    let now_ms = time_ms();
    let answer = call(&mut settings, "setBlocking", json!([false, 1]))?;
    py::sleep(6.0); // the page shows the switch again every five seconds
    let now = settings_now(&mut settings)?;
    if !py::eq(&answer, &json!("")) {
        steps
            .problems
            .push(format!("while: the page answered {}", py::repr(&answer)));
    }
    let mut found = settings_problems("while", &now, false, "Thoron adblock is off for every site until ")?;
    found.extend(while_problems(shared::get(&now, "blocking-back"), now_ms));
    let back_at = shared::number(shared::get(&now, "blocking-back")).unwrap_or(now_ms);
    py::sleep(((back_at - time_ms()) / 1000.0).max(0.0) + 6.0);
    let later = settings_now(&mut settings)?;
    found.extend(settings_problems(
        "while",
        &later,
        true,
        "Thoron adblock is on for every site.",
    )?);
    let seen = load(&mut page, server)?;
    found.extend(page_problems("while", &seen, true)?);
    steps.report(
        "while",
        found,
        &listed(&[get_or_none(&now, "state"), get_or_none(&later, "blocking"), seen]),
    );
    page.close();

    // kept: off for good, then off until the browser closes
    let before = settings_now(&mut settings)?;
    if !matches!(shared::get(&before, "box"), Some(Value::Bool(true))) {
        steps
            .problems
            .push("kept: the page does not show blocking as on before it is switched off".into());
    }
    eval_checked(&mut settings, "document.getElementById('blocking').click(); 1")?;
    py::sleep(1.5);
    settings.close();
    b.stop()?;
    let mut settings = b.start()?;
    let first = settings_now(&mut settings)?;
    // "Until the browser closes", as a person clicks it
    eval_checked(
        &mut settings,
        "document.querySelector('#power-section [data-minutes=\"-1\"]').click(); 1",
    )?;
    py::sleep(1.5);
    let closing = settings_now(&mut settings)?;
    settings.close();
    b.stop()?;
    let mut settings = b.start()?;
    let second = settings_now(&mut settings)?;
    let mut found = settings_problems("kept", &first, false, "")?;
    found.extend(settings_problems(
        "kept",
        &closing,
        false,
        "Thoron adblock is off for every site until the browser closes.",
    )?);
    found.extend(settings_problems("kept", &second, true, "")?);
    steps.report(
        "kept",
        found,
        &listed(&[
            get_or_none(&first, "blocking"),
            get_or_none(&closing, "state"),
            get_or_none(&second, "blocking"),
        ]),
    );
    settings.close();
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let profile = shared::mkdtemp("power-", work)?;
    let mut server = Server::new()?;
    let mut b = Browser {
        browser,
        profile: profile.clone(),
        server_port: server.port,
        proc: None,
        port: None,
    };
    let outcome = match steps_on(&mut b, &server, &mut steps) {
        Err(e) if caught(&e) => {
            steps.problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    let closed = match (b.port, b.proc.as_mut()) {
        (Some(port), Some(proc)) => close_browser(port, proc),
        (None, Some(proc)) => {
            if proc.poll().is_none() {
                bench::stop(proc, &profile);
            }
            Ok(())
        }
        _ => Ok(()),
    };
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    server.shutdown();
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-power-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "POWER", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
