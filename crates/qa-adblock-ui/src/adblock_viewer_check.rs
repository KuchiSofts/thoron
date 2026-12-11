// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-viewer-check`: native ad blocking, the list viewer of chrome://adblock, checked end to
//! end and offline (ROADMAP P5.55). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval_checked, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, the list viewer of chrome://adblock, checked end to end and offline (ROADMAP P5.55).

As uBlock Origin shows a list when its name is clicked: "View" next to a list in use shows its rules as the
engine uses them, read only, with what the list says about itself and a box that shows only the lines with
some words. A local server serves one list to add (the updater is pointed at the server, which lets a list
at a local address be added; every other list it asks for is not found, so the shipped copies stay; every
other name fails, so nothing leaves the PC). Steps:

    builtin   "View" on EasyList shows its rules, all of its thousands of lines
    find      "Show only lines with" shows only the lines with the words, and how many of all
    added     a list added from the server shows exactly its text, its name and its "Expires" line
    next      (P5.56) after "Update now" the added list says when it is looked for again: as its "Expires"
              line says, 2 days on
    off       a built-in list switched off has no "View"
    refused   an id of no list in use, or something that is no id, gives nothing

    thoron-qa-adblock-ui adblock-viewer-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 3.0;
pub const LIST_NAME: &str = "viewer";
pub const LIST_TEXT: &str = "! Title: Viewer check\n! Expires: 2 days\n! Homepage: https://lists.example/\n\
                             ||viewer-check.test^\nexample.com##.viewer-check\n";
pub const FIND: &str = "doubleclick";
pub const LIST_OFF: &str = "easyprivacy";

pub fn list_url(port: u16) -> String {
    format!("http://127.0.0.1:{port}/lists/{LIST_NAME}.txt")
}

pub fn read_viewer(word: &str) -> String {
    format!(
        r#"JSON.stringify((() => {{
  const lines = document.getElementById('viewer-text').value.split('\n');
  const word = {};
  return {{open: document.getElementById('viewer').open,
          title: document.getElementById('viewer-title').textContent,
          about: document.getElementById('viewer-about').textContent,
          count: document.getElementById('viewer-count').textContent,
          more: !document.getElementById('viewer-more').hidden,
          lines: lines.length, rules: lines.filter((l) => l && !l.startsWith('!')).length,
          every: !!word && lines.every((l) => l.toLowerCase().includes(word)),
          text: lines.length < 50 ? lines.join('\n') : ''}};
}})())"#,
        py::dumps(&json!(word))
    )
}

pub fn view(list_id: &str) -> String {
    view_of(&json!(list_id))
}

/// `view(list_id)` of an id as the page gave it.
fn view_of(list_id: &Value) -> String {
    format!(
        "(() => {{ const b = document.querySelector('[data-id={}] button.view'); if (b) b.click(); return !!b; }})()",
        py::dumps(list_id)
    )
}

fn full(pattern: &'static str, cell: &'static OnceLock<Regex>) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("a viewer pattern"))
}

fn lines_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    full(r"^[\d,]+ lines$", &RE)
}

fn of_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    full(r"^([\d,]+) of ([\d,]+) lines$", &RE)
}

/// `seen.get(key, default)` compared as a number: `seen.get("rules", 0) < 1000`.
fn less(value: Option<&Value>, default: f64, than: f64) -> Result<bool> {
    match value {
        None => Ok(default < than),
        Some(v) => shared::number(Some(v)).map(|n| n < than).ok_or_else(|| {
            Error::Type(format!(
                "'<' not supported between instances of '{}' and 'int'",
                shared::type_name(v)
            ))
        }),
    }
}

pub fn builtin_problems(seen: &Value) -> Result<Vec<String>> {
    shared::pget(seen, "open")?;
    let get = |key: &str| shared::get(seen, key);
    let mut out = Vec::new();
    if !py::truthy_of(get("open")) {
        return Ok(vec!["builtin: the viewer did not open".into()]);
    }
    if !py::eq_of(get("title"), &json!("EasyList")) {
        out.push(format!("builtin: the viewer is titled {}", py::repr_of(get("title"))));
    }
    if less(get("rules"), 0.0, 1000.0)? {
        out.push(format!("builtin: only {} rules are shown", py::str_of(get("rules"))));
    }
    let count = match get("count") {
        None => String::new(),
        Some(Value::Str(text)) => text.to_string_lossy(),
        Some(other) => {
            return Err(Error::Type(format!(
                "expected string or bytes-like object, got '{}'",
                shared::type_name(other)
            )))
        }
    };
    if !lines_re().is_match(&count) {
        out.push(format!("builtin: the count says {}", py::repr_of(get("count"))));
    }
    if py::truthy_of(get("more")) {
        out.push("builtin: EasyList is said to have more lines than are shown".into());
    }
    let about = get("about").cloned().unwrap_or(json!(""));
    if matches!(about, Value::Null | Value::Bool(_) | Value::Int(_) | Value::Float(_)) {
        return Err(Error::Type(format!(
            "argument of type '{}' is not iterable",
            shared::type_name(&about)
        )));
    }
    if !shared::is_in("Expires: ", &about)? {
        out.push(format!(
            "builtin: what the list says of itself is {}",
            py::repr_of(get("about"))
        ));
    }
    Ok(out)
}

fn int_of(digits: &str) -> u128 {
    digits
        .chars()
        .filter_map(|c| c.to_digit(10))
        .fold(0u128, |n, d| n * 10 + d as u128)
}

pub fn find_problems(seen: &Value, total: &Value) -> Result<Vec<String>> {
    // `re.fullmatch(..., seen.get("count", ""))`: what is not a text is refused by the pattern
    let count = py::text_for_re(shared::pget(seen, "count")?.unwrap_or(&json!("")))?;
    let Some(m) = of_re().captures(&count) else {
        return Ok(vec![format!(
            "find: the count says {}",
            py::repr_of(shared::pget(seen, "count")?)
        )]);
    };
    let mut out = Vec::new();
    let shown = int_of(&m[1].replace(',', ""));
    let of = m[2].to_string();
    if !(0 < shown && shown < int_of(&of.replace(',', ""))) {
        out.push(format!("find: {shown} of {of} lines are shown"));
    }
    if !py::eq(&json!(format!("{of} lines")), total) {
        out.push(format!("find: of {of} lines, but the list has {}", py::str(total)));
    }
    if !py::truthy_of(shared::pget(seen, "every")?) {
        out.push(format!(
            "find: a line shown does not have {}",
            thoron_common::python::repr(FIND)
        ));
    }
    Ok(out)
}

pub fn added_problems(seen: &Value) -> Result<Vec<String>> {
    shared::pget(seen, "open")?;
    let get = |key: &str| shared::get(seen, key);
    let mut out = Vec::new();
    if !py::truthy_of(get("open")) {
        return Ok(vec!["added: the viewer did not open".into()]);
    }
    if !py::eq_of(get("title"), &json!("Viewer check")) {
        out.push(format!("added: the viewer is titled {}", py::repr_of(get("title"))));
    }
    if !py::eq_of(get("text"), &json!(LIST_TEXT.trim_end_matches('\n'))) {
        out.push(format!("added: it shows {}", py::repr_of(get("text"))));
    }
    // `"Expires: 2 days" not in seen.get("about", "")`: Python's `in` on what the page gave
    let about = get("about").cloned().unwrap_or(json!(""));
    if !shared::pin("Expires: 2 days", &about)? || !shared::pin("Homepage: ", &about)? {
        out.push(format!(
            "added: what the list says of itself is {}",
            py::repr_of(get("about"))
        ));
    }
    Ok(out)
}

/// The added list after "Update now": its time on record 2 days on, and the page says it.
pub fn next_problems(seen: &Value, now: f64) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let next = shared::pget(seen, "next")?;
    let due = now + 2.0 * 86400.0;
    let fine = shared::number(next).is_some_and(|n| (n - due).abs() <= 300.0);
    if !fine {
        out.push(format!(
            "next: the list is looked for again at {}, not 2 days on ({})",
            py::str_of(next),
            py::float_repr(due)
        ));
    }
    // `str(seen.get("shown", "")).startswith(...)`
    let shown = shared::pget(seen, "shown")?.map_or(String::new(), py::str);
    if !shown.starts_with("Next check: ") {
        out.push(format!(
            "next: the page says {}",
            py::repr_of(shared::pget(seen, "shown")?)
        ));
    }
    Ok(out)
}

pub fn refused_problems(answers: &[Value]) -> Vec<String> {
    if answers.len() == 3 && answers.iter().all(Value::is_null) {
        Vec::new()
    } else {
        vec![format!(
            "refused: the answers are {}",
            py::repr(&Value::List(answers.to_vec()))
        )]
    }
}

/// The list to add; 404 for every other list, so the shipped copies stay.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new() -> Result<Server> {
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], |request, reply| {
            let (body, status): (&[u8], u16) = if shared::path_only(request) == format!("/lists/{LIST_NAME}.txt") {
                (LIST_TEXT.as_bytes(), 200)
            } else {
                // the shipped lists stay
                (b"not found", 404)
            };
            shared::send(reply, status, "text/plain; charset=utf-8", body, false, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port })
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
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser with the updater pointed at the local server.
pub fn launch(browser: &Path, profile: &Path, port: u16) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, port), !cfg!(windows))
}

fn wait_message(ws: &mut WebSocket, words: &str, seconds: f64) -> Result<()> {
    let deadline = py::monotonic() + seconds;
    while py::monotonic() < deadline {
        let text = eval_checked(ws, "document.getElementById('message').textContent")?;
        // `words in (text or "")`
        if shared::is_in(words, &py::or_else(text, json!("")))? {
            return Ok(());
        }
        py::sleep(0.5);
    }
    Ok(())
}

fn wait_viewer(ws: &mut WebSocket, word: &str) -> Result<Value> {
    let mut seen = json!({});
    for _ in 0..60 {
        py::sleep(0.5);
        seen = shared::loads_or(&eval_checked(ws, &read_viewer(word))?, "{}")?;
        let count = shared::pget(&seen, "count")?;
        if py::truthy_of(count) && !py::eq_of(count, &json!("Loading...")) {
            break;
        }
    }
    Ok(seen)
}

/// ASK: a message of chrome://adblock, as its own script sends it.
pub fn ask(action: &str) -> String {
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js');\n  return {action}; }})()"
    )
}

/// `{k: seen.get(k) for k in keys}`.
/// `{k: seen.get(k) for k in keys}`.
fn pick(seen: &Value, keys: &[&str]) -> Result<Value> {
    let mut map = Map::new();
    for k in keys {
        map.insert(
            k.to_string().into(),
            shared::pget(seen, k)?.cloned().unwrap_or(Value::Null),
        );
    }
    Ok(Value::Map(map))
}

fn time_now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn steps_on(page: &mut WebSocket, server_port: u16, steps: &mut Steps) -> Result<()> {
    py::sleep(SETTLE_S);
    eval_checked(page, &view("easylist"))?;
    let seen = wait_viewer(page, "")?;
    let found = builtin_problems(&seen)?;
    steps.report("builtin", found, &py::str(&pick(&seen, &["title", "count", "rules"])?));
    // `total = seen.get("count", "")`, as the page gave it
    let total = shared::pget(&seen, "count")?.cloned().unwrap_or(json!(""));

    eval_checked(
        page,
        &format!(
            "(() => {{ const f = document.getElementById('viewer-find'); f.value = {}; \
             f.dispatchEvent(new Event('input')); return 1; }})()",
            py::dumps(&json!(FIND))
        ),
    )?;
    let seen = shared::loads_or(&eval_checked(page, &read_viewer(FIND))?, "{}")?;
    steps.report(
        "find",
        find_problems(&seen, &total)?,
        &py::str_of(shared::pget(&seen, "count")?),
    );
    eval_checked(page, "document.getElementById('viewer-close').click(); 1")?;

    let url = list_url(server_port);
    let error = eval_checked(
        page,
        &ask(&format!("sendWithPromise('addList', {})", py::dumps(&json!(url)))),
    )?;
    if py::truthy(&error) {
        steps.report(
            "added",
            vec![format!("added: the list was not added: {}", py::str(&error))],
            &py::str(&error),
        );
    } else {
        page.call("Page.reload", Value::Null)?;
        py::sleep(SETTLE_S);
        let list_id = eval_checked(
            page,
            &ask(&format!(
                "(await sendWithPromise('getState')).lists.find((l) => l.url === {}).id",
                py::dumps(&json!(url))
            )),
        )?;
        eval_checked(page, &view_of(&list_id))?;
        let seen = wait_viewer(page, "")?;
        steps.report(
            "added",
            added_problems(&seen)?,
            &py::str(&pick(&seen, &["title", "about", "count"])?),
        );
        eval_checked(page, "document.getElementById('viewer-close').click(); 1")?;

        let now = time_now();
        eval_checked(page, "document.getElementById('update-now').click(); 1")?;
        wait_message(page, "Looked for newer lists", 60.0)?;
        let id = py::dumps(&list_id);
        let seen = shared::loads_or(
            &eval_checked(
                page,
                &ask(&format!(
                    "JSON.stringify({{next: (await sendWithPromise('getState')).lists.find((l) => l.id === {id}).next, \
                     shown: (document.querySelector('[data-id={id}] .next') || {{}}).textContent || ''}})"
                )),
            )?,
            "{}",
        )?;
        steps.report("next", next_problems(&seen, now)?, &py::str(&seen));
    }

    let off = py::dumps(&json!(LIST_OFF));
    eval_checked(
        page,
        &format!("document.querySelector('[data-id={off}] input').click(); 1"),
    )?;
    py::sleep(SETTLE_S + 2.0); // the engine is built again
    let has = eval_checked(
        page,
        &format!("!!document.querySelector('[data-id={off}] button.view')"),
    )?;
    let found = if matches!(has, Value::Bool(false)) {
        Vec::new()
    } else {
        vec![format!("off: {LIST_OFF} switched off still has View")]
    };
    steps.report("off", found, &py::str(&has));

    let mut answers = Vec::new();
    for id in ["no-such-list", "../state", LIST_OFF] {
        answers.push(eval_checked(
            page,
            &ask(&format!("sendWithPromise('getListText', {})", py::dumps(&json!(id)))),
        )?);
    }
    steps.report(
        "refused",
        refused_problems(&answers),
        &py::repr(&Value::List(answers.clone())),
    );
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let profile = shared::mkdtemp("viewer-", work)?;
    let mut server = Server::new()?;
    let mut proc = launch(browser, &profile, server.port)?;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let mut page = shared::open_ws(devtools, SETTINGS_URL)?;
        let result = steps_on(&mut page, server.port, &mut steps);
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

/// What `thoron-qa-adblock-ui adblock-viewer-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "VIEWER", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
