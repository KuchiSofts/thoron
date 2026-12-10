// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-logger-check`: native ad blocking, the logger on chrome://adblock, checked end to end
//! and offline (ROADMAP P5.42). Its whole description is [`DOC`].

use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::{self, Protocol};
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, Options, Steps};
pub use thoron_qa::adblock_earlyhints_check::ad_host;

pub const DOC: &str = r#"Native ad blocking, the logger on chrome://adblock, checked end to end and offline (ROADMAP P5.42).

As uBlock Origin's logger: while it is open it shows the requests of the open tabs, blocked and let through, and
makes rules from them. A local server serves a test page under a name of its own (host-resolver rules; every
other name fails, so nothing leaves the PC) with an image from an ad host EasyList blocks and one from a plain
host. Steps:

    rows     the page's tab lists the ad image as blocked and the plain image as let through
    filter   "Let through" shows only the plain image
    allow    "Allow" on the ad image adds @@||<ad host>^$domain=<page site>, and the ad host is asked again
    block    "Block" on the plain image adds ||<plain host>^, and the plain host is not asked any more
    why      (P5.47) "Why?" on the blocked ad image names the rule of the lists that blocked it and its list;
             after "Allow", on the ad image let through, the exception of My filters that lets it through
    party    (P5.57) "Third party" shows the ad and the plain image, marked "3p"; "First party" shows the
             page's own image and neither of them
    words    (P5.57) the filter "png -plain" shows the ad image and the page's own, not the plain one; the
             filter "/first\.png$/" (a regular expression) only the page's own

    thoron-qa-adblock-ui adblock-logger-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "logger-check.test";
pub const PLAIN_HOST: &str = "plain-logger.test";
pub const TITLE: &str = "Thoron logger check";
pub const SETTLE_S: f64 = 3.0;
pub const FIRST: &str = "http://logger-check.test/first.png";

pub fn page_html(host: &str) -> String {
    format!(
        "<!doctype html><title>{TITLE}</title>\
         <img src=\"http://{host}/ad.png\" alt=\"\"><img src=\"http://{PLAIN_HOST}/pic.png\" alt=\"\">\
         <img src=\"/first.png\" alt=\"\">"
    )
}

pub const READ_ROWS: &str = r#"JSON.stringify(Array.from(document.querySelectorAll('#log-rows tr')).map((tr) =>
  ({kind: tr.className, url: tr.querySelector('td.url').textContent,
    party: (tr.querySelector('td.party') || {}).textContent || '',
    button: (tr.querySelector('td.act button') || {}).textContent || ''})))"#;

/// A script that sets one of the logger's choices (a select or the filter box) as a person would.
pub fn show(select: &str, value: &str) -> String {
    let event = if select == "log-filter" { "input" } else { "change" };
    format!(
        "(() => {{ const e = document.getElementById({}); e.value = {}; e.dispatchEvent(new Event({})); return 1; }})()",
        py::dumps(&json!(select)),
        py::dumps(&json!(value)),
        py::dumps(&json!(event))
    )
}

/// `r[key]` of a row the logger gave: KeyError when it is missing, TypeError for a row that is not a dict.
fn field(row: &Value, key: &str) -> Result<Value> {
    Ok(py::index_of(row, key)?.clone())
}

/// `r[key]` that a text method or `in` then runs on: what is not a text has no `method` (AttributeError).
fn text_field(row: &Value, key: &str, method: &str) -> Result<String> {
    py::text_for(py::index_of(row, key)?, method)
}

/// `[(r['url'], r['party']) for r in rows]`.
fn url_party(rows: &[Value]) -> Result<String> {
    let mut pairs = Vec::new();
    for r in rows {
        pairs.push(shared::tuple(&[&field(r, "url")?, &field(r, "party")?]));
    }
    Ok(shared::list(&pairs))
}

/// `[r[key] for r in rows]`.
fn column(rows: &[Value], key: &str) -> Result<String> {
    let mut values = Vec::new();
    for r in rows {
        values.push(field(r, key)?);
    }
    Ok(py::repr(&Value::List(values)))
}

/// `part in r[key]` of a row: Python's `in` on what the logger gave.
fn has(row: &Value, key: &str, part: &str) -> Result<bool> {
    py::in_of(part, py::index_of(row, key)?)
}

pub fn party_problems(third: &Value, first: &Value, host: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `not third`, then `for r in third`; `first` is iterated only where Python reaches it
    let empty = !py::truthy(third);
    let third = &py::iter_of(third)?;
    // `not third or any(r["party"] != "3p" for r in third)`
    let mut wrong = empty;
    for r in third {
        if wrong {
            break;
        }
        wrong = !py::eq(&field(r, "party")?, &json!("3p"));
    }
    if wrong {
        out.push(format!("party: 'Third party' shows {}", url_party(third)?));
    }
    for part in [format!("//{host}/ad.png"), format!("//{PLAIN_HOST}/pic.png")] {
        let mut shown = false;
        for r in third {
            if has(r, "url", &part)? {
                shown = true;
                break;
            }
        }
        if !shown {
            out.push(format!("party: 'Third party' does not show {part}"));
        }
    }
    // `not any(r["url"].startswith(FIRST) for r in first) or any(r["party"] for r in first)`
    let first = &py::iter_of(first)?;
    let mut own = false;
    for r in first {
        if text_field(r, "url", "startswith")?.starts_with(FIRST) {
            own = true;
            break;
        }
    }
    let mut marked = false;
    if own {
        for r in first {
            if py::truthy(&field(r, "party")?) {
                marked = true;
                break;
            }
        }
    }
    if !own || marked {
        out.push(format!("party: 'First party' shows {}", url_party(first)?));
    }
    Ok(out)
}

pub fn words_problems(words: &Value, regex: &Value, host: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `urls = [r["url"] for r in words]`
    let mut urls = Vec::new();
    for r in &py::iter_of(words)? {
        urls.push(field(r, "url")?);
    }
    let ad = format!("//{host}/ad.png");
    let mut with_ad = false;
    for u in &urls {
        if py::in_of(&ad, u)? {
            with_ad = true;
            break;
        }
    }
    let mut own = false;
    if with_ad {
        for u in &urls {
            if py::text_for(u, "startswith")?.starts_with(FIRST) {
                own = true;
                break;
            }
        }
    }
    if !with_ad || !own {
        out.push(format!(
            "words: 'png -plain' does not show the ad image and the page's own: {}",
            py::str(&Value::List(urls.clone()))
        ));
    }
    let mut plain = false;
    for u in &urls {
        if py::in_of(PLAIN_HOST, u)? {
            plain = true;
            break;
        }
    }
    if plain {
        out.push("words: 'png -plain' shows the plain image".into());
    }
    // `not regex or any(not r["url"].startswith(FIRST) for r in regex)`
    let mut wrong = !py::truthy(regex);
    let regex = &py::iter_of(regex)?;
    for r in regex {
        if wrong {
            break;
        }
        wrong = !text_field(r, "url", "startswith")?.starts_with(FIRST);
    }
    if wrong {
        out.push(format!("words: the regular expression shows {}", column(regex, "url")?));
    }
    Ok(out)
}

/// CHOOSE_TAB: the logger shows the test page's tab.
pub fn choose_tab() -> String {
    format!(
        "(() => {{ const select = document.getElementById('log-tab');\n  \
         const option = Array.from(select.options).find((o) => o.textContent.includes({}));\n  \
         if (!option) return false;\n  \
         select.value = option.value; select.dispatchEvent(new Event('change')); return true; }})()",
        py::dumps(&json!(TITLE))
    )
}

pub fn rows_problems(rows: &[Value], host: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `any(r["kind"] == kind and part in r["url"] for r in rows)`: the `in` runs only where the kind matches
    let listed = |kind: &str, part: &str| -> Result<bool> {
        for r in rows {
            if py::eq(&field(r, "kind")?, &json!(kind)) && has(r, "url", part)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if !listed("blocked", &format!("//{host}/ad.png"))? {
        out.push("rows: the ad image is not listed as blocked".into());
    }
    if !listed("allowed", &format!("//{PLAIN_HOST}/pic.png"))? {
        out.push("rows: the plain image is not listed as let through".into());
    }
    Ok(out)
}

/// What "Why?" said: for the blocked ad image a rule of a list; for it let through, the exception the
/// "Allow" button made, from My filters.
pub fn why_problems(step: &str, text: &str, host: &str) -> Vec<String> {
    let ok = if step == "blocked" {
        text.starts_with("Blocked by ") && text.contains('(') && !text.contains("not in the lists")
    } else {
        // and which rule of the lists it wins over
        text.starts_with(&format!("Let through by @@||{host}^$domain={PAGE_HOST} (My filters)"))
    };
    if ok {
        Vec::new()
    } else {
        vec![format!(
            "why: for the {step} ad image it says {}",
            thoron_common::python::repr(text)
        )]
    }
}

/// WHY_ROW: `action` on the row of that kind whose address has `part`.
pub fn why_row(kind: &str, part: &str, action: &str) -> String {
    format!(
        "(() => {{ const tr = Array.from(document.querySelectorAll('#log-rows tr')).find((t) =>\n  \
         t.className === {} && t.querySelector('td.url').firstChild.textContent.includes({}));\n  \
         if (!tr) return null;\n  {action} }})()",
        py::dumps(&json!(kind)),
        py::dumps(&json!(part))
    )
}

pub fn filter_problems(rows: &[Value]) -> Result<Vec<String>> {
    // `rows and all(r["kind"] == "allowed" for r in rows)`
    let mut all = !rows.is_empty();
    for r in rows {
        if !all {
            break;
        }
        all = py::eq(&field(r, "kind")?, &json!("allowed"));
    }
    if all {
        return Ok(Vec::new());
    }
    Ok(vec![format!("filter: 'Let through' shows {}", column(rows, "kind")?)])
}

/// The warm-up page, the test page and the images; the names the images were asked from.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub asked: Arc<Mutex<HashSet<String>>>,
}

impl Server {
    pub fn new(host: &str) -> Result<Server> {
        let asked: Arc<Mutex<HashSet<String>>> = Arc::default();
        let record = asked.clone();
        let host = host.to_string();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let name = shared::host_name(request);
            let page;
            let (body, kind): (&[u8], &str) = if name == "127.0.0.1" && request.path == "/warm.html" {
                (WARM_HTML.as_bytes(), "text/html; charset=utf-8")
            } else if name == PAGE_HOST && !request.path.ends_with(".png") {
                page = page_html(&host);
                (page.as_bytes(), "text/html; charset=utf-8")
            } else {
                record.lock().unwrap_or_else(|e| e.into_inner()).insert(name);
                (b"\x89PNG\r\n", "image/png")
            };
            shared::send(reply, 200, kind, body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    fn has(&self, name: &str) -> bool {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).contains(name)
    }

    fn clear(&self) {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// `_eval()`: the value the page gives (promises not awaited).
fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    shared::value_of(&shared::evaluate(ws, expression, false)?)
}

/// `json.loads(_eval(logger, READ_ROWS) or "[]")`, as the page gave it (shown as it is; `for r in rows` iterates
/// it with [`py::iter_of`]).
fn read_rows(logger: &mut WebSocket) -> Result<Value> {
    shared::loads_or(&eval(logger, READ_ROWS)?, "[]")
}

fn steps_on(
    logger: &mut WebSocket,
    page: &mut WebSocket,
    server: &Server,
    host: &str,
    profile: &Path,
    steps: &mut Steps,
) -> Result<()> {
    let my_filters = || -> Result<String> {
        let path = profile.join("Thoron Adblock").join("my-filters.txt");
        match files::read_text(&path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(shared::file_error(&e, &path)),
            Err(_) => Ok(String::new()),
        }
    };
    py::sleep(3.0); // the logger has asked once: requests let through are kept from now on
    page.call("Page.navigate", json!({"url": format!("http://{PAGE_HOST}/page.html")}))?;
    py::sleep(SETTLE_S + 2.0); // the logger asks every two seconds
    eval(logger, &choose_tab())?;
    let shown = read_rows(logger)?;
    let found = rows_problems(&py::iter_of(&shown)?, host)?;
    steps.report("rows", found, &py::str(&shown));

    eval(
        logger,
        "document.getElementById('log-kind').value = 'allowed';\
         document.getElementById('log-kind').dispatchEvent(new Event('change')); 1",
    )?;
    let rows = py::iter_of(&read_rows(logger)?)?;
    let found = filter_problems(&rows)?;
    steps.report("filter", found, &column(&rows, "kind")?);
    eval(
        logger,
        "document.getElementById('log-kind').value = '';\
         document.getElementById('log-kind').dispatchEvent(new Event('change')); 1",
    )?;

    eval(logger, &show("log-party", "third"))?;
    let third = read_rows(logger)?;
    eval(logger, &show("log-party", "first"))?;
    let first = read_rows(logger)?;
    eval(logger, &show("log-party", ""))?;
    let found = party_problems(&third, &first, host)?;
    // `[(r["url"], r["party"]) for r in third + first]`: Python's + of the two answers
    steps.report("party", found, &url_party(&py::iter_of(&py::plus(&third, &first)?)?)?);

    eval(logger, &show("log-filter", "png -plain"))?;
    let words = read_rows(logger)?;
    eval(logger, &show("log-filter", "/first\\.png$/"))?;
    let regex = read_rows(logger)?;
    eval(logger, &show("log-filter", ""))?;
    let found = words_problems(&words, &regex, host)?;
    steps.report(
        "words",
        found,
        &column(&py::iter_of(&py::plus(&words, &regex)?)?, "url")?,
    );

    let press = |logger: &mut WebSocket, kind: &str, url_part: &str| -> Result<()> {
        eval(
            logger,
            &format!(
                "(() => {{ const tr = Array.from(document.querySelectorAll('#log-rows tr'))\
                 .find((t) => t.className === {} && \
                 t.querySelector('td.url').textContent.includes({})); \
                 if (tr) tr.querySelector('td.act button').click(); return !!tr; }})()",
                py::dumps(&json!(kind)),
                py::dumps(&json!(url_part))
            ),
        )?;
        py::sleep(4.0); // the rule is built in
        Ok(())
    };
    let why = |logger: &mut WebSocket, kind: &str, url_part: &str| -> Result<String> {
        eval(
            logger,
            &why_row(
                kind,
                url_part,
                "tr.querySelector('td.act .why-button').click(); return true;",
            ),
        )?;
        let mut text = String::new();
        for _ in 0..60 {
            py::sleep(0.5);
            let value = py::or_else(
                eval(
                    logger,
                    &why_row(
                        kind,
                        url_part,
                        "const w = tr.querySelector('.why'); return w ? w.textContent : '';",
                    ),
                )?,
                json!(""),
            );
            // `if text and not text.startswith("Looking")`: an empty answer is "", what is no text has no startswith
            text = if py::truthy(&value) {
                py::text_for(&value, "startswith")?
            } else {
                String::new()
            };
            if !text.is_empty() && !text.starts_with("Looking") {
                break;
            }
        }
        Ok(text)
    };

    let ad = format!("//{host}/ad.png");
    let text = why(logger, "blocked", &ad)?;
    steps.report("why", why_problems("blocked", &text, host), &text);

    press(logger, "blocked", &ad)?;
    server.clear();
    page.call("Page.reload", json!({"ignoreCache": true}))?;
    py::sleep(SETTLE_S);
    let mine = my_filters()?;
    let mut found = if mine.contains(&format!("@@||{host}^$domain={PAGE_HOST}")) {
        Vec::new()
    } else {
        vec![format!("allow: My filters {}", thoron_common::python::repr(&mine))]
    };
    if !server.has(host) {
        found.push("allow: the ad host was not asked after it was allowed".into());
    }
    steps.report("allow", found, py::strip(&mine));
    py::sleep(SETTLE_S);
    eval(logger, &choose_tab())?;
    let text = why(logger, "allowed", &ad)?;
    steps.report("why", why_problems("allowed", &text, host), &text);

    py::sleep(SETTLE_S);
    eval(logger, &choose_tab())?;
    press(logger, "allowed", &format!("//{PLAIN_HOST}/pic.png"))?;
    server.clear();
    page.call("Page.reload", json!({"ignoreCache": true}))?;
    py::sleep(SETTLE_S);
    let mine = my_filters()?;
    let rule = format!("||{PLAIN_HOST}^");
    let mut found = if py::splitlines(&mine).contains(&rule.as_str()) {
        Vec::new()
    } else {
        vec![format!("block: My filters {}", thoron_common::python::repr(&mine))]
    };
    if server.has(PLAIN_HOST) {
        found.push("block: the plain host was still asked after it was blocked".into());
    }
    steps.report("block", found, py::strip(&mine));
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, host: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("logger-", work)?;
    let mut steps = Steps::new(out);
    let mut server = Server::new(host)?;
    let mut proc = launch(
        browser,
        &profile,
        server.port,
        &[PAGE_HOST, PLAIN_HOST, host],
        true,
        &[],
    )?;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        open(devtools, &format!("http://127.0.0.1:{}/warm.html", server.port))?;
        py::sleep(4.0);
        let mut logger = shared::open_ws(devtools, "chrome://adblock/#logger")?;
        let mut page = shared::open_ws(devtools, "about:blank")?;
        let result = steps_on(&mut logger, &mut page, &server, host, &profile, &mut steps);
        logger.close();
        page.close();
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
    }
    server.shutdown();
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-logger-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let host = match a.read_lists() {
        Ok(text) => ad_host(&text),
        Err(e) => return shared::crashed(err, &e),
    };
    let Some(host) = host else {
        let _ = writeln!(out, "LOGGER CHECK: FAILED (EasyList holds no plain host rule)");
        return 1;
    };
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, &host, out) {
        Ok(problems) => shared::finish(out, "LOGGER", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
