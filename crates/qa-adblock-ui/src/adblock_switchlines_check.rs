// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-switchlines-check`: native ad blocking, uBlock Origin's switch lines in My rules,
//! checked end to end and offline (ROADMAP P5.58). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::Protocol;
use thoron_qa::{bench, files, http, py};

use crate::shared::{self, caught, eval_checked, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, uBlock Origin's switch lines in My rules, checked end to end and offline (ROADMAP P5.58).

My rules as uBlock Origin exports them hold switch lines too ("no-large-media: example.com true"). Saved here,
each is applied to the switches of its site or to the setting for every site, as uBlock Origin has it, and the
export of My rules writes them again. A local server serves a page with a script under names of its own
(host-resolver rules; every other name fails, so nothing leaves the PC). Steps:

    apply     saving uBlock Origin's text applies its switch lines and keeps only the rules in the box
    sites     the sites' switches and settings are as the lines say
    unknown   a line that has no meaning here ("no-popups: * true") is named and not used
    script    "no-scripting: js-site.test true" stops the scripts of http://js-site.test and of a host under it
    export    the export of My rules has the rules and every switch line
    menu      the menu's JavaScript switch, off on that site, lets its scripts run again

    thoron-qa-adblock-ui adblock-switchlines-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const JS_HOST: &str = "js-site.test";
pub const SUB_HOST: &str = "www.js-site.test";
pub const SETTLE_S: f64 = 3.0;
pub const RULES: &str = "* ads-rule.test * block\nbehind-the-scene * * noop\nbehind-the-scene * 3p noop\n";
/// As uBlock Origin writes them: its defaults, and a switch of each kind.
pub const SWITCHES: &str = "no-csp-reports: * true\nno-large-media: behind-the-scene false\n\
                            no-scripting: behind-the-scene false\n\
                            no-popups: popup-site.test true\nno-remote-fonts: font-site.test true\n\
                            no-large-media: media-site.test true\nno-cosmetic-filtering: * true\n\
                            no-cosmetic-filtering: hide-site.test false\nno-strict-blocking: strict-site.test true\n\
                            no-scripting: js-site.test true\n";
pub const UNKNOWN: &str = "no-popups: * true\nno-csp-reports: csp-site.test true\n";
pub const WANT_SWITCHES: [(&str, &[&str]); 5] = [
    ("popup-site.test", &["popups"]),
    ("font-site.test", &["fonts"]),
    ("media-site.test", &["media"]),
    ("hide-site.test", &["-cosmetic"]),
    ("strict-site.test", &["no-strict"]),
];
pub const WANT_EXPORT: [&str; 8] = [
    "no-csp-reports: * true",
    "no-cosmetic-filtering: * true",
    "no-popups: popup-site.test true",
    "no-remote-fonts: font-site.test true",
    "no-large-media: media-site.test true",
    "no-cosmetic-filtering: hide-site.test false",
    "no-strict-blocking: strict-site.test true",
    "no-scripting: js-site.test true",
];
pub const PAGE: &str = "<!doctype html><title>still</title><script>document.title = 'ran';</script>";

pub fn apply_problems(message: &str, rule_box: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !message.starts_with("Your rules are saved and in use. ") || !message.contains("switch lines were applied") {
        out.push(format!("apply: the page says {}", thoron_common::python::repr(message)));
    }
    if py::strip(rule_box) != py::strip(RULES) {
        out.push(format!(
            "apply: the box holds {}",
            thoron_common::python::repr(rule_box)
        ));
    }
    out
}

pub fn sites_problems(sites: &Value, settings: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `{s["host"]: sorted(s["names"]) for s in sites.get("switches", [])}`: the key, then the value, then its hash
    let switches = shared::pget(sites, "switches")?.cloned().unwrap_or_else(|| json!([]));
    let mut got: Vec<(Value, Value)> = Vec::new();
    for s in py::iter_of(&switches)? {
        let host = py::index_of(&s, "host")?.clone();
        let names = Value::List(py::sorted(py::index_of(&s, "names")?)?);
        py::hashable(&host)?;
        match got.iter_mut().find(|(k, _)| py::eq(k, &host)) {
            Some(slot) => slot.1 = names,
            None => got.push((host, names)),
        }
    }
    let got_of = |host: &str| got.iter().find(|(k, _)| py::eq(k, &json!(host))).map(|(_, v)| v);
    for (host, names) in WANT_SWITCHES {
        let want = json!(names);
        if !py::eq_of(got_of(host), &want) {
            out.push(format!(
                "sites: {host} has {}, not {}",
                py::str_of(got_of(host)),
                py::repr(&want)
            ));
        }
    }
    let javascript = shared::get(sites, "javascript").cloned().unwrap_or_else(|| json!([]));
    if !py::in_of(JS_HOST, &javascript)? {
        out.push(format!(
            "sites: JavaScript is not off on {JS_HOST}: {}",
            py::str_of(shared::get(sites, "javascript"))
        ));
    }
    for name in ["block-csp-reports", "default-cosmetic"] {
        // `is not True`: only the very boolean passes
        if !matches!(shared::pget(settings, name)?, Some(Value::Bool(true))) {
            out.push(format!("sites: the setting {name} is not on"));
        }
    }
    if got_of("behind-the-scene").is_some() {
        out.push("sites: behind-the-scene got switches".into());
    }
    Ok(out)
}

pub fn unknown_problems(message: &str) -> Vec<String> {
    if !message.starts_with("These lines are not rules and are not used: ") {
        return vec![format!(
            "unknown: the page says {}",
            thoron_common::python::repr(message)
        )];
    }
    py::splitlines(UNKNOWN)
        .into_iter()
        .filter(|line| !message.contains(line))
        .map(|line| format!("unknown: {line} is not named"))
        .collect()
}

pub fn script_problems(titles: &Map) -> Vec<String> {
    titles
        .iter()
        .filter(|(_, title)| !py::eq(title, &json!("still")))
        .map(|(host, _)| format!("script: on {host} the script ran"))
        .collect()
}

pub fn export_problems(text: &str) -> Vec<String> {
    let lines = py::splitlines(text);
    let mut out: Vec<String> = py::splitlines(RULES)
        .into_iter()
        .chain(WANT_EXPORT)
        .filter(|line| !lines.contains(line))
        .map(|line| format!("export: no {}", thoron_common::python::repr(line)))
        .collect();
    if lines
        .iter()
        .any(|line| line.starts_with("no-") && line.contains("behind-the-scene"))
    {
        out.push("export: it has a behind-the-scene switch".into());
    }
    out
}

pub fn menu_problems(title: &Value) -> Vec<String> {
    if py::eq(title, &json!("ran")) {
        Vec::new()
    } else {
        vec![format!(
            "menu: with JavaScript on again the page's title is {}",
            py::repr(title)
        )]
    }
}

/// The test page, for every request.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new() -> Result<Server> {
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], |_, reply| {
            shared::send(reply, 200, "text/html; charset=utf-8", PAGE.as_bytes(), true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port })
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

fn wait_message(ws: &mut WebSocket, words: &str, seconds: f64) -> Result<Value> {
    let deadline = py::monotonic() + seconds;
    let mut text = json!("");
    while py::monotonic() < deadline {
        // `text = _eval(ws, ...) or ""`, then `words in text` on what the page gave (TypeError for a number)
        text = py::or_else(
            eval_checked(ws, "document.getElementById('message').textContent")?,
            json!(""),
        );
        if py::in_of(words, &text)? {
            break;
        }
        py::sleep(0.5);
    }
    // what the page gave, as it is: the caller reads it as Python's text
    Ok(text)
}

/// ASK: a message of chrome://adblock, as its own script sends it; its answer as JSON text.
pub fn ask(what: &str) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');\n  \
         return JSON.stringify(await sendWithPromise({what})); }})()"
    )
}

pub fn save_script(text: &str) -> String {
    format!(
        "(() => {{ const box = document.getElementById('my-rules'); box.value = {}; \
         document.getElementById('message').textContent = ''; document.getElementById('save-rules').click(); \
         return 1; }})()",
        py::dumps(&json!(text))
    )
}

fn steps_on(settings: &mut WebSocket, port: u16, downloads: &Path, steps: &mut Steps) -> Result<()> {
    py::sleep(SETTLE_S);
    eval_checked(settings, &save_script(&format!("{RULES}{SWITCHES}")))?;
    let message = wait_message(settings, "Your rules are saved", 30.0)?;
    let rule_box = py::or_else(
        eval_checked(settings, "document.getElementById('my-rules').value")?,
        json!(""),
    );
    // `message.startswith(...)`, then `box.strip()`: Python's AttributeError for what is no text
    let message = py::text_for(&message, "startswith")?;
    let rule_box = py::text_for(&rule_box, "strip")?;
    steps.report("apply", apply_problems(&message, &rule_box), &message);

    let sites = shared::loads_or(&eval_checked(settings, &ask("'getSites'"))?, "{}")?;
    let values = shared::loads_or(&eval_checked(settings, &ask("'getSettings'"))?, "{}")?;
    steps.report(
        "sites",
        sites_problems(&sites, &values)?,
        &py::str_of(shared::get(&sites, "switches")),
    );

    eval_checked(settings, &save_script(&format!("{RULES}{UNKNOWN}")))?;
    let message = py::text_for(&wait_message(settings, "These lines", 30.0)?, "startswith")?;
    steps.report("unknown", unknown_problems(&message), &message);

    let mut titles = Map::new();
    for host in [JS_HOST, SUB_HOST] {
        let mut page = shared::open_ws(port, &format!("http://{host}/page.html"))?;
        py::sleep(SETTLE_S);
        titles.insert(host.into(), eval_checked(&mut page, "document.title")?);
        page.close();
    }
    steps.report(
        "script",
        script_problems(&titles),
        &py::repr(&Value::Map(titles.clone())),
    );

    eval_checked(settings, "document.getElementById('export-rules').click(); 1")?;
    let mut text = String::new();
    for _ in 0..40 {
        let found = shared::saved_files(downloads, "my-rules-*.txt");
        if let Some(first) = found.first() {
            py::sleep(0.5);
            text = shared::read_text(first)?;
            break;
        }
        py::sleep(0.5);
    }
    let lines: Vec<String> = py::splitlines(py::strip(&text)).iter().map(|l| l.to_string()).collect();
    steps.report("export", export_problems(&text), &shared::str_list(&lines));

    // the menu, a tab of its own, works on the active tab: the page in front
    let target = open(port, &format!("http://{JS_HOST}/page.html"))?;
    let mut page = shared::connect(&target)?;
    py::sleep(SETTLE_S);
    let mut menu = shared::open_ws(port, MENU_URL)?;
    py::sleep(2.0);
    shared::activate(port, &target)?;
    py::sleep(1.0);
    eval_checked(
        &mut menu,
        "document.querySelector('[data-switch=javascript]').click(); 1",
    )?;
    py::sleep(SETTLE_S); // the menu reloads the page
    page.call("Page.reload", json!({"ignoreCache": true}))?;
    py::sleep(SETTLE_S);
    let title = eval_checked(&mut page, "document.title")?;
    steps.report("menu", menu_problems(&title), &py::str(&title));
    menu.close();
    page.close();
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let profile = shared::mkdtemp("switchlines-", work)?;
    let downloads = shared::mkdtemp("switchlines-saved-", work)?;
    let mut server = Server::new()?;
    let mut proc = launch(browser, &profile, server.port, &[JS_HOST, SUB_HOST], true, &[])?;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let version = http::get_json(&format!("http://127.0.0.1:{devtools}/json/version"), 10.0)?;
        let mut browser_ws = shared::connect(&version)?;
        browser_ws.call(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads.display().to_string(), "eventsEnabled": true}),
        )?;
        let mut settings = shared::open_ws(devtools, SETTINGS_URL)?;
        let result = steps_on(&mut settings, devtools, &downloads, &mut steps);
        settings.close();
        browser_ws.close();
        result
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            steps.problems.push(format!("the run failed: {e}"));
            Ok(())
        }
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
        files::rmtree(&downloads);
    }
    server.shutdown();
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-switchlines-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "SWITCH LINES", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
