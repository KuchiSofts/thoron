// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-advanced-check`: native ad blocking, the settings uBlock Origin has that came last
//! ("Auto-update filter lists", "I am an advanced user", "Block media elements larger than N kB"), checked end to
//! end and offline (ROADMAP P5.46). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::adblock_menu_check::wav_bytes;
use crate::shared::{self, caught, eval, verdict, Options};

pub const DOC: &str = r#"Native ad blocking, the settings uBlock Origin has that came last: "Auto-update filter lists", "I am an
advanced user" and "Block media elements larger than N kB", checked end to end and offline (ROADMAP P5.46).
("Make use of the context menu" is checked by thoron-qa-adblock-lists adblock-context-check, which needs a window.)

A local server serves the filter lists (the updater is pointed at it, as in thoron-adblock-update-check) and a test
page under a name of its own with a WAV sound of about 88 kB (host-resolver rules; every other name fails, so
nothing leaves the PC). The profile starts with "Auto-update filter lists" off. Steps:

    autoupdate  no list is downloaded on its own; the setting reads off; "Update now" downloads them
    grid        the menu shows the grid of rules; with "I am an advanced user" off it does not; on, it does
    media       with "Block media elements larger than" on: at 50 kB the sound fails to load, at 200 kB it loads
    saved       options.json on disk has the size and auto-update off

    thoron-qa-adblock-ui adblock-advanced-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "advanced-check.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const QUIET_S: f64 = 8.0;
pub const SETTLE_S: f64 = 3.0;
pub const LIST_TEXT: &str = "! Title: Thoron advanced check\n||never-used.test^\n";

/// SOUND_KB: the size of the test sound in kB.
pub fn sound_kb() -> usize {
    wav_bytes(2.0, 22050).len() / 1024
}

pub fn page_html() -> String {
    "<!doctype html><title>Thoron advanced check</title>\
     <audio id=\"sound\" src=\"/sound.wav\" preload=\"auto\"></audio>\
     <script>window.report = {sound: 'waiting'};\
     const s = document.getElementById('sound');\
     s.addEventListener('loadeddata', () => { window.report.sound = 'loaded'; });\
     s.addEventListener('error', () => { window.report.sound = 'error'; });</script>"
        .to_string()
}

pub fn autoupdate_problems(before: i64, setting: &Value, after: i64) -> Vec<String> {
    let mut out = Vec::new();
    if before != 0 {
        out.push(format!(
            "autoupdate: {before} list(s) downloaded on their own with auto-update off"
        ));
    }
    if !matches!(setting, Value::Bool(false)) {
        out.push(format!("autoupdate: the setting reads {}, not off", py::repr(setting)));
    }
    if after == 0 {
        out.push("autoupdate: \"Update now\" downloaded nothing".into());
    }
    out
}

pub fn grid_problems(shown: &[Value]) -> Vec<String> {
    let want = json!([true, false, true]);
    let shown = Value::List(shown.to_vec());
    if py::eq(&shown, &want) {
        Vec::new()
    } else {
        vec![format!(
            "grid: the menu's grid was shown {}, not {}",
            py::repr(&shown),
            py::repr(&want)
        )]
    }
}

pub fn media_problems(small: &Value, large: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let kb = sound_kb();
    if !py::eq(small, &json!("error")) {
        out.push(format!(
            "media: at 50 kB the {kb} kB sound is {}, not blocked",
            py::repr(small)
        ));
    }
    if !py::eq(large, &json!("loaded")) {
        out.push(format!(
            "media: at 200 kB the {kb} kB sound is {}, not loaded",
            py::repr(large)
        ));
    }
    out
}

pub fn saved_problems(options: &Value) -> Result<Vec<String>> {
    // `options.get(...)`: Python's AttributeError for an options.json that holds no object
    shared::pget(options, "media-kb")?;
    let mut out = Vec::new();
    if !py::eq_of(shared::get(options, "media-kb"), &json!(200)) {
        out.push(format!(
            "saved: options.json has media-kb {}, not 200",
            py::repr_of(shared::get(options, "media-kb"))
        ));
    }
    if !matches!(shared::get(options, "auto-update"), Some(Value::Bool(false))) {
        out.push(format!(
            "saved: options.json has auto-update {}, not false",
            py::repr_of(shared::get(options, "auto-update"))
        ));
    }
    Ok(out)
}

/// The filter lists, counted as they are asked for, the sound and the test page.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub lists_asked: Arc<AtomicI64>,
}

impl Server {
    pub fn new() -> Result<Server> {
        let lists_asked = Arc::new(AtomicI64::new(0));
        let count = lists_asked.clone();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let path = shared::path_only(request);
            let (body, kind) = if path.starts_with("/lists/") {
                count.fetch_add(1, Ordering::SeqCst);
                (LIST_TEXT.as_bytes().to_vec(), "text/plain; charset=utf-8")
            } else if path == "/sound.wav" {
                (wav_bytes(2.0, 22050), "audio/wav")
            } else {
                (page_html().into_bytes(), "text/html; charset=utf-8")
            };
            shared::send(reply, 200, kind, &body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server {
            inner,
            port,
            lists_asked,
        })
    }

    fn asked(&self) -> i64 {
        self.lists_asked.load(Ordering::SeqCst)
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        format!("--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser with the updater pointed at the local server.
pub fn launch(browser: &Path, profile: &Path, port: u16) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, port), !cfg!(windows))
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("advanced-", work)?;
    let store = profile.join("Thoron Adblock");
    std::fs::create_dir(&store).map_err(|e| shared::file_error(&e, &store))?;
    let options_file = store.join("options.json");
    files::write_text(&options_file, &py::dumps(&json!({"auto-update": false})))
        .map_err(|e| files::open_error(&e, &options_file))?;
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new()?;
    let mut proc = launch(browser, &profile, server.port)?;
    let mut port: Option<u16> = None;
    let (mut settings, mut menu, mut page): (Option<WebSocket>, Option<WebSocket>, Option<WebSocket>) =
        (None, None, None);
    let steps = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        // autoupdate: nothing on its own (in testing the first check is a second after start)
        py::sleep(QUIET_S);
        let before = server.asked();
        let settings = settings.insert(shared::open_ws(devtools, SETTINGS_URL)?);
        py::sleep(1.5);
        let setting = eval(
            settings,
            "document.querySelector('[data-setting=\"auto-update\"]').checked",
        )?;
        eval(settings, "document.getElementById('update-now').click(); 1")?;
        for _ in 0..30 {
            py::sleep(0.5);
            if server.asked() > before {
                break;
            }
        }
        let found = autoupdate_problems(before, &setting, server.asked() - before);
        let _ = writeln!(
            out,
            "{}  autoupdate: on their own {before}, setting {}, after Update now {}",
            verdict(&found),
            py::str(&setting),
            server.asked() - before
        );
        problems.extend(found);

        // media first: the page, then the menu works on it
        let page_target = open(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        let page = page.insert(shared::connect(&page_target)?);
        eval(
            settings,
            "document.querySelector('[data-setting=\"default-media\"]').click(); 1",
        )?;
        let mut sounds = Vec::new();
        for kb in [50, 200] {
            eval(
                settings,
                &format!(
                    "(() => {{ const m = document.getElementById('media-kb'); m.value = '{kb}';\
                     m.dispatchEvent(new Event('change')); return 1; }})()"
                ),
            )?;
            py::sleep(1.0);
            page.call("Page.reload", json!({"ignoreCache": true}))?;
            py::sleep(SETTLE_S);
            sounds.push(eval(page, "window.report && window.report.sound")?);
        }
        let found = media_problems(&sounds[0], &sounds[1]);
        let _ = writeln!(
            out,
            "{}  media: at 50 kB {}, at 200 kB {}",
            verdict(&found),
            py::str(&sounds[0]),
            py::str(&sounds[1])
        );
        problems.extend(found);

        // grid: the menu, opened as a tab, works on the active tab
        let menu = menu.insert(shared::open_ws(devtools, MENU_URL)?);
        shared::activate(devtools, &page_target)?;
        let mut shown = Vec::new();
        for (click, want) in [(false, true), (true, false), (true, true)] {
            if click {
                eval(
                    settings,
                    "document.querySelector('[data-setting=\"advanced\"]').click(); 1",
                )?;
            }
            // the open menu asks for its state every few seconds: wait for it, a while at most
            let mut seen = Value::Null;
            for _ in 0..16 {
                py::sleep(0.5);
                seen = eval(menu, "!document.getElementById('grid-box').hidden")?;
                if py::eq(&seen, &json!(want)) {
                    break;
                }
            }
            shown.push(seen);
        }
        let found = grid_problems(&shown);
        let _ = writeln!(
            out,
            "{}  grid: shown {}",
            verdict(&found),
            py::repr(&Value::List(shown))
        );
        problems.extend(found);

        py::sleep(1.0);
        let options = match files::read_text(&options_file) {
            Ok(text) => py::loads(&text).unwrap_or_else(|_| json!({})),
            Err(_) => json!({}),
        };
        let found = saved_problems(&options)?;
        let _ = writeln!(out, "{}  saved: {}", verdict(&found), py::repr(&options));
        problems.extend(found);
        Ok(())
    })();
    let outcome = match steps {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    for ws in [settings, menu, page] {
        shared::close(ws);
    }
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
    outcome?;
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-advanced-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "ADVANCED", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
