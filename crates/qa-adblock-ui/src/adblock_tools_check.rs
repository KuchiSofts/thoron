// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-tools-check`: native ad blocking, the tools of chrome://adblock that uBlock Origin has
//! too, checked end to end and offline (ROADMAP P5.54). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::Protocol;
use thoron_qa::{bench, files, http, py};

use crate::shared::{self, caught, eval_checked, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, the tools of chrome://adblock that uBlock Origin has too, checked end to end and offline
(ROADMAP P5.54).

A local server serves a test page under a name of its own (host-resolver rules; every other name fails, so
nothing leaves the PC) with an image of a host My filters block, an image and a script of a plain host. Files
the page saves go to a folder of the run. Steps:

    filters     saving My filters with a line that is no filter names that line, and only that line
    types       the logger's type filter offers the page's types; "script" shows only the script
    hidden      (P5.61) the logger lists the site's and the generic hide rule that hid an element of the
                page, as "hidden", and not the one that hid nothing; (P5.65) the procedural rule that hid
                something too, and the scriptlet the page got, as "injected" (and it ran)
    pause       while paused, a new request of the page is not shown; after "Resume" it is
    clear       after "Clear" nothing is shown, and a request made after it is
    export      the logger's "Export" saves what it shows, one request a line
    sites       "Import" of allowed sites adds a site, a pattern and an address; "Export" saves all three
    rules       "Import and append" of My rules adds the file's lines below; "Export" saves the box
    colorblind  "Color-blind friendly" colours the menu's grid blue and orange; off, the menu is as before
    look        (P5.69) a custom accent colour on both pages; "Disable tooltips" takes every tooltip off them;
                "Storage used" is shown; the logger's "Reload" reloads the tab shown
    info        "Copy troubleshooting info" gives the version, the lists and the changed settings, and no
                address of a page visited or a site allowed

    thoron-qa-adblock-ui adblock-tools-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "tools-check.test";
pub const BLOCKED_HOST: &str = "blocked-tools.test";
pub const PLAIN_HOST: &str = "plain-tools.test";
pub const TITLE: &str = "Thoron tools check";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 3.0;
pub const GOOD_FILTER: &str = "||blocked-tools.test^";
pub const BAD_FILTER: &str = "||bad-tools.test^$nosuchoption";
/// Hide rules of the site and for every site, and one that hides nothing on the page.
pub const HIDE_RULES: &str =
    "tools-check.test##.thoron-promo\n##.thoron-generic-ad\ntools-check.test##.not-on-the-page\n\
                              tools-check.test##p:has-text(thoron-sponsored)\n\
                              tools-check.test##+js(set-constant, thoronToolsCheck, 1)\n";
pub const HIDDEN: [&str; 3] = [
    "##.thoron-promo",
    "##.thoron-generic-ad",
    "##p:has-text(thoron-sponsored)",
];
pub const INJECTED: [&str; 1] = ["##+js(set-constant, thoronToolsCheck, 1)"];
pub const IMPORTED_SITES: &str =
    "imported-one.test\n[*.]imported-two.test\n# a note\nhttps://imported-three.test/page\n";
pub const WANTED_SITES: [&str; 3] = [
    "[*.]imported-one.test",
    "[*.]imported-two.test",
    "[*.]imported-three.test",
];
pub const IMPORTED_RULES: &str = "* imported-rule.test * block\n";
/// The colours of the menu's grid with "Color-blind friendly" on: light, dark.
pub const COLORBLIND_ALLOW: [&str; 2] = ["#1a73e8", "#8ab4f8"];

pub fn page_html() -> String {
    format!(
        "<!doctype html><title>{TITLE}</title>\
         <img src=\"http://{BLOCKED_HOST}/ad.png\" alt=\"\"><img src=\"http://{PLAIN_HOST}/pic.png\" alt=\"\">\
         <script src=\"http://{PLAIN_HOST}/plain.js\"></script>\
         <div class=\"thoron-promo\">promo</div><div class=\"thoron-generic-ad\">ad</div>\
         <p>thoron-sponsored</p>"
    )
}

pub const READ_ROWS: &str = r#"JSON.stringify(Array.from(document.querySelectorAll('#log-rows tr')).map((tr) =>
  ({kind: tr.className, type: tr.querySelector('td.type').textContent,
    shown: tr.querySelector('td.kind').textContent,
    url: tr.querySelector('td.url').firstChild.textContent})))"#;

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

pub const READ_TYPES: &str =
    "JSON.stringify(Array.from(document.getElementById('log-type').options).map((o) => o.value).filter((v) => v))";
pub const MESSAGE: &str = "document.getElementById('message').textContent";
pub const READ_COLORS: &str = "JSON.stringify({class: document.body.classList.contains('colorblind'), \
                               allow: getComputedStyle(document.body).getPropertyValue('--allow').trim()})";

pub fn choose_type(value: &str) -> String {
    format!(
        "(() => {{ const s = document.getElementById('log-type'); s.value = {}; \
         s.dispatchEvent(new Event('change')); return s.value; }})()",
        py::dumps(&json!(value))
    )
}

/// A script for the test page: one more request of the plain host, as an image.
pub fn request(name: &str) -> String {
    format!("new Image().src = 'http://{PLAIN_HOST}/{name}.png'; 1")
}

pub fn filters_problems(message: &str) -> Vec<String> {
    let head = "These lines are not filters this blocker can use: ";
    let Some(named) = message.strip_prefix(head) else {
        return vec![format!(
            "filters: the page says {}",
            thoron_common::python::repr(message)
        )];
    };
    let mut out = Vec::new();
    if !named.contains(&format!("{BAD_FILTER} (")) {
        out.push(format!(
            "filters: the line that is no filter is not named: {}",
            thoron_common::python::repr(named)
        ));
    }
    if named.replace(BAD_FILTER, "").contains(GOOD_FILTER) {
        out.push(format!(
            "filters: a good filter is named as a problem: {}",
            thoron_common::python::repr(named)
        ));
    }
    out
}

/// `r[key]`: Python's indexing of a row the page listed.
fn field(row: &Value, key: &str) -> Result<Value> {
    Ok(py::index_of(row, key)?.clone())
}

/// `r[key] == text`.
fn is(row: &Value, key: &str, text: &str) -> Result<bool> {
    Ok(py::eq(&field(row, key)?, &json!(text)))
}

/// `part in r["url"]`: Python's `in` on the address a row gives.
fn url_has(row: &Value, part: &str) -> Result<bool> {
    py::in_of(part, &field(row, "url")?)
}

/// `{r["url"] for r in rows} == want`: the set of the rows' addresses, each of them hashed as Python does.
fn urls_are(rows: &[Value], want: &[&str]) -> Result<bool> {
    let mut urls: Vec<Value> = Vec::new();
    for r in rows {
        let url = field(r, "url")?;
        py::hashable(&url)?;
        if !py::contains(&urls, &url) {
            urls.push(url);
        }
    }
    let mut wanted: Vec<Value> = Vec::new();
    for w in want {
        if !py::contains(&wanted, &json!(*w)) {
            wanted.push(json!(*w));
        }
    }
    Ok(urls.len() == wanted.len() && wanted.iter().all(|w| py::contains(&urls, w)))
}

pub fn types_problems(options: &Value, rows: &Value, script_rows: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let ad = format!("//{BLOCKED_HOST}/ad.png");
    let mut blocked = false;
    for r in py::iter_of(rows)? {
        if is(&r, "kind", "blocked")? && url_has(&r, &ad)? {
            blocked = true;
            break;
        }
    }
    if !blocked {
        out.push("types: the image My filters block is not listed as blocked".into());
    }
    for kind in ["image", "script"] {
        if !py::in_of(kind, options)? {
            out.push(format!(
                "types: the type filter does not offer {kind} ({})",
                py::str(options)
            ));
        }
    }
    let script = format!("//{PLAIN_HOST}/plain.js");
    let mut other = !py::truthy(script_rows);
    if !other {
        for r in py::iter_of(script_rows)? {
            if !is(&r, "type", "script")? {
                other = true;
                break;
            }
        }
    }
    if other {
        let types = py::iter_of(script_rows)?
            .iter()
            .map(|r| field(r, "type"))
            .collect::<Result<Vec<_>>>()?;
        out.push(format!("types: 'script' shows {}", py::str(&Value::List(types))));
    } else {
        let mut shown = false;
        for r in py::iter_of(script_rows)? {
            if url_has(&r, &script)? {
                shown = true;
                break;
            }
        }
        if !shown {
            out.push("types: 'script' does not show the page's script".into());
        }
    }
    Ok(out)
}

/// `sorted({...})`: a set of the values, each hashed, then sorted as Python sorts.
fn sorted_set(values: Vec<Value>) -> Result<Vec<Value>> {
    let mut set: Vec<Value> = Vec::new();
    for value in values {
        py::hashable(&value)?;
        if !py::contains(&set, &value) {
            set.push(value);
        }
    }
    py::sorted(&Value::List(set))
}

/// `[r for r in rows if r["type"] == kind]`.
fn of_type(rows: &Value, kind: &str) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for r in py::iter_of(rows)? {
        if is(&r, "type", kind)? {
            out.push(r);
        }
    }
    Ok(out)
}

pub fn hidden_problems(rows: &Value, ran: &Value) -> Result<Vec<String>> {
    let cosmetic = of_type(rows, "cosmetic")?;
    let injected = of_type(rows, "scriptlet")?;
    // a row past `r["type"]` is a dict: its get is a dict's
    let shown = |r: &Value| shared::get(r, "shown").cloned().unwrap_or(Value::Null);
    let mut out = Vec::new();
    if !urls_are(&injected, &INJECTED)? || injected.iter().any(|r| !py::eq(&shown(r), &json!("injected"))) {
        let mut pairs = Vec::new();
        for r in &injected {
            pairs.push(shared::tuple(&[&field(r, "url")?, &shown(r)]));
        }
        out.push(format!("hidden: the scriptlets listed are {}", shared::list(&pairs)));
    }
    if !py::eq(ran, &json!(1)) {
        out.push(format!(
            "hidden: the scriptlet did not run on the page ({})",
            py::repr(ran)
        ));
    }
    if !urls_are(&cosmetic, &HIDDEN)? {
        let listed = cosmetic.iter().map(|r| field(r, "url")).collect::<Result<Vec<_>>>()?;
        let listed = py::sorted(&Value::List(listed))?;
        let mut hidden: Vec<String> = HIDDEN.iter().map(|s| s.to_string()).collect();
        hidden.sort();
        out.push(format!(
            "hidden: the hide rules listed are {}, not {}",
            py::str(&Value::List(listed)),
            shared::str_list(&hidden)
        ));
    }
    if cosmetic.iter().any(|r| !py::eq(&shown(r), &json!("hidden"))) {
        let kinds = sorted_set(cosmetic.iter().map(shown).collect())?;
        out.push(format!("hidden: they are shown as {}", py::str(&Value::List(kinds))));
    }
    Ok(out)
}

/// `_has(rows, name)`.
fn has(rows: &Value, name: &str) -> Result<bool> {
    let part = format!("//{PLAIN_HOST}/{name}.png");
    for r in py::iter_of(rows)? {
        if url_has(&r, &part)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn pause_problems(paused: &Value, resumed: &Value, label: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(label, &json!("Resume")) {
        out.push(format!("pause: the button says {} while paused", py::repr(label)));
    }
    if has(paused, "while-paused")? {
        out.push("pause: a request made while paused is shown".into());
    }
    if !has(resumed, "while-paused")? {
        out.push("pause: after 'Resume' the request made while paused is not shown".into());
    }
    Ok(out)
}

pub fn clear_problems(cleared: &Value, after: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy(cleared) {
        out.push(format!("clear: {} requests are still shown", py::len_of(cleared)?));
    }
    if !has(after, "after-clear")? {
        out.push("clear: a request made after 'Clear' is not shown".into());
    }
    if has(after, "while-paused")? {
        out.push("clear: a request from before 'Clear' is shown again".into());
    }
    Ok(out)
}

pub fn export_problems(text: &str, rows: &Value) -> Result<Vec<String>> {
    let lines: Vec<Vec<&str>> = py::splitlines(text)
        .into_iter()
        .filter(|line| !line.is_empty())
        .map(|line| line.split('\t').collect())
        .collect();
    let mut out = Vec::new();
    let count = py::len_of(rows)?;
    if lines.len() != count {
        out.push(format!("export: {} lines for {count} requests shown", lines.len()));
    }
    if lines.iter().any(|fields| fields.len() != 5) {
        out.push("export: a line is not time, blocked or let through, type, party and address".into());
    }
    let mut addresses: Vec<String> = lines
        .iter()
        .map(|fields| fields.last().copied().unwrap_or("").to_string())
        .collect();
    addresses.sort();
    let addresses: Vec<Value> = addresses.into_iter().map(|a| json!(a)).collect();
    let shown = py::iter_of(rows)?
        .iter()
        .map(|r| field(r, "url"))
        .collect::<Result<Vec<_>>>()?;
    let shown = py::sorted(&Value::List(shown))?;
    if !py::eq(&Value::List(addresses), &Value::List(shown)) {
        out.push("export: the addresses are not the ones shown".into());
    }
    Ok(out)
}

pub fn sites_problems(message: &Value, allowed: &Value, exported: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `message != f"..."`: what the page said, of whatever type
    if !py::eq(message, &json!(format!("{} sites were allowed.", WANTED_SITES.len()))) {
        out.push(format!("sites: the page says {}", py::repr(message)));
    }
    let lines = py::splitlines(exported);
    for pattern in WANTED_SITES {
        if !py::in_of(pattern, allowed)? {
            out.push(format!("sites: {pattern} is not allowed ({})", py::str(allowed)));
        }
        if !lines.contains(&pattern) {
            out.push(format!("sites: {pattern} is not in the exported file"));
        }
    }
    Ok(out)
}

pub fn rules_problems(rule_box: &str, exported: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !py::splitlines(rule_box).contains(&py::strip(IMPORTED_RULES)) {
        out.push(format!(
            "rules: the imported rule is not in the box ({})",
            thoron_common::python::repr(rule_box)
        ));
    }
    if exported != rule_box {
        out.push("rules: the exported file is not what the box holds".into());
    }
    out
}

/// The grid's "allow" colour is the colour-blind friendly blue: one of its two shades, or both where the page
/// names its light and its dark shade at once ("light-dark(#1a73e8, #8ab4f8)").
pub fn is_colorblind_allow(colour: &str) -> bool {
    let lower = colour.to_lowercase();
    COLORBLIND_ALLOW.iter().any(|shade| lower.contains(shade))
}

pub fn colorblind_problems(on: bool, seen: &Value) -> Result<Vec<String>> {
    let class = shared::pget(seen, "class")?;
    // `is_colorblind_allow(seen.get("allow", ""))`, asked only past `is True` / `is False`: its lower() of the value
    let allow = || -> Result<bool> {
        let colour = shared::get(seen, "allow").cloned().unwrap_or_else(|| json!(""));
        Ok(is_colorblind_allow(&py::text_for(&colour, "lower")?))
    };
    let ok = if on {
        matches!(class, Some(Value::Bool(true))) && allow()?
    } else {
        matches!(class, Some(Value::Bool(false))) && !allow()?
    };
    if ok {
        Ok(Vec::new())
    } else {
        Ok(vec![format!(
            "colorblind: with the setting {} the menu has {}",
            if on { "on" } else { "off" },
            py::repr(seen)
        )])
    }
}

pub fn look_problems(seen: &Value) -> Vec<String> {
    let mut out = Vec::new();
    for page in ["settings", "menu"] {
        let accent = shared::get(seen, &format!("{page}-accent"));
        if !py::eq_of(accent, &json!("#ff0000")) {
            out.push(format!("look: the {page}'s accent is {}", py::repr_of(accent)));
        }
        let titles = shared::get(seen, &format!("{page}-titles"));
        if !py::eq_of(titles, &json!(0)) {
            out.push(format!("look: the {page} still has {} tooltips", py::str_of(titles)));
        }
    }
    let storage = shared::text_of(seen, "storage");
    if !storage.starts_with("Storage used: ") || !(storage.ends_with("kB") || storage.ends_with("MB")) {
        out.push(format!(
            "look: the storage used says {}",
            py::repr_of(shared::get(seen, "storage"))
        ));
    }
    if !py::truthy_of(shared::get(seen, "reloaded")) {
        out.push("look: the logger's Reload did not reload the tab".into());
    }
    out
}

pub const LOOK: &str =
    "JSON.stringify({accent: getComputedStyle(document.documentElement).getPropertyValue('--accent').trim(), \
                        titles: document.querySelectorAll('[title]').length})";

fn version_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^Thoron \d+\.\d+\.\d+\.\d+$").expect("the version pattern"))
}

pub fn info_problems(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let lines = py::splitlines(text);
    // the build number (four parts), whatever Chromium the build is on
    if lines.is_empty() || !version_re().is_match(lines[0]) {
        let first: Vec<String> = lines.iter().take(1).map(|l| l.to_string()).collect();
        out.push(format!("info: the first line is {}", shared::str_list(&first)));
    }
    let allowed = format!("Allowed sites: {},", WANTED_SITES.len());
    for part in [
        "Lists in use:",
        "My filters: ",
        allowed.as_str(),
        "Settings changed: ",
        "colorblind: true",
        "Last looked for updates: ",
    ] {
        if !text.contains(part) {
            out.push(format!("info: no {}", thoron_common::python::repr(part)));
        }
    }
    // nothing about the pages visited, the sites allowed, or what My filters and My rules say
    for private in [PAGE_HOST, BLOCKED_HOST, PLAIN_HOST, "imported-", "bad-tools"] {
        if text.contains(private) {
            out.push(format!("info: it names {private}"));
        }
    }
    out
}

/// The test page, the plain script and the images.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new() -> Result<Server> {
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], |request, reply| {
            let page;
            let (body, kind): (&[u8], &str) = if shared::host_name(request) == PAGE_HOST {
                page = page_html();
                (page.as_bytes(), "text/html; charset=utf-8")
            } else if request.path.ends_with(".js") {
                (b"window.plainScript = 1;", "text/javascript")
            } else {
                (b"\x89PNG\r\n", "image/png")
            };
            shared::send(reply, 200, kind, body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port })
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// `_wait_message()`: the page's message once it has `words`, or the last one after `seconds`.
fn wait_message(ws: &mut WebSocket, words: &str, seconds: f64) -> Result<Value> {
    let deadline = py::monotonic() + seconds;
    let mut text = json!("");
    while py::monotonic() < deadline {
        // `text = _eval(ws, ...) or ""`, then `words in text` on what the page gave (TypeError for a number)
        text = py::or_else(eval_checked(ws, MESSAGE)?, json!(""));
        if py::in_of(words, &text)? {
            break;
        }
        py::sleep(0.5);
    }
    // what the page gave, as it is: the caller reads it as Python's text
    Ok(text)
}

/// `_wait_file()`: the text of the file the page saved as `pattern`, once it is complete; "" when none came.
pub fn wait_file(folder: &Path, pattern: &str, seconds: f64) -> Result<String> {
    let deadline = py::monotonic() + seconds;
    while py::monotonic() < deadline {
        let found = shared::saved_files(folder, pattern);
        if let Some(first) = found.first() {
            py::sleep(0.5);
            return shared::read_text(first);
        }
        py::sleep(0.5);
    }
    Ok(String::new())
}

/// `_pick_file()`: `path` chosen in the file box `selector`, as a person picks it.
fn pick_file(ws: &mut WebSocket, selector: &str, path: &Path) -> Result<()> {
    ws.call("DOM.enable", Value::Null)?;
    let document = ws.call("DOM.getDocument", Value::Null)?;
    let root = shared::item(shared::item(&document, "root")?, "nodeId")?.clone();
    let found = ws.call("DOM.querySelector", json!({"nodeId": root, "selector": selector}))?;
    let node = shared::item(&found, "nodeId")?.clone();
    ws.call(
        "DOM.setFileInputFiles",
        json!({"files": [path.display().to_string()], "nodeId": node}),
    )?;
    Ok(())
}

/// `answer.get(key)`: Python's get on what the page gave.
fn look_value(answer: &Value, key: &str) -> Result<Value> {
    Ok(shared::pget(answer, key)?.cloned().unwrap_or(Value::Null))
}

/// `json.loads(_eval(settings, READ_ROWS) or "[]")`: the rows as the page gave them.
fn rows(ws: &mut WebSocket) -> Result<Value> {
    shared::loads_or(&eval_checked(ws, READ_ROWS)?, "[]")
}

fn steps_on(
    settings: &mut WebSocket,
    page: &mut WebSocket,
    port: u16,
    downloads: &Path,
    picked: &Path,
    steps: &mut Steps,
) -> Result<()> {
    py::sleep(SETTLE_S);

    // filters: the line that is no filter is named after saving
    let filters = format!("{GOOD_FILTER}\n{BAD_FILTER}\n{HIDE_RULES}");
    eval_checked(
        settings,
        &format!(
            "(() => {{ const box = document.getElementById('my-filters'); box.value = {}; \
             box.dispatchEvent(new Event('input')); document.getElementById('save-filters').click(); return 1; }})()",
            py::dumps(&json!(filters))
        ),
    )?;
    let message = py::text_for(&wait_message(settings, "not filters", 30.0)?, "startswith")?;
    steps.report("filters", filters_problems(&message), &message);
    py::sleep(SETTLE_S); // the rules are built in

    // types: the page's requests, and only its script
    page.call("Page.navigate", json!({"url": format!("http://{PAGE_HOST}/page.html")}))?;
    py::sleep(SETTLE_S + 2.0); // the logger asks every two seconds
    eval_checked(settings, &choose_tab())?;
    let all = rows(settings)?;
    let options = shared::loads_or(&eval_checked(settings, READ_TYPES)?, "[]")?;
    eval_checked(settings, &choose_type("script"))?;
    let script_rows = rows(settings)?;
    eval_checked(settings, &choose_type(""))?;
    steps.report(
        "types",
        types_problems(&options, &all, &script_rows)?,
        &py::str(&options),
    );
    let ran = eval_checked(page, "window.thoronToolsCheck")?;
    let found = hidden_problems(&all, &ran)?;
    // `sorted(r["url"] for r in rows if r["type"] in ("cosmetic", "scriptlet"))`
    let mut listed = Vec::new();
    for r in py::iter_of(&all)? {
        if is(&r, "type", "cosmetic")? || is(&r, "type", "scriptlet")? {
            listed.push(field(&r, "url")?);
        }
    }
    let listed = py::sorted(&Value::List(listed))?;
    steps.report("hidden", found, &py::str(&Value::List(listed)));

    // pause: what is shown stays as it is until "Resume"
    eval_checked(settings, "document.getElementById('log-pause').click(); 1")?;
    let label = eval_checked(settings, "document.getElementById('log-pause').textContent")?;
    eval_checked(page, &request("while-paused"))?;
    py::sleep(SETTLE_S + 2.0);
    let paused = rows(settings)?;
    eval_checked(settings, "document.getElementById('log-pause').click(); 1")?;
    py::sleep(SETTLE_S);
    eval_checked(settings, &choose_tab())?;
    let resumed = rows(settings)?;
    let found = pause_problems(&paused, &resumed, &label)?;
    steps.report(
        "pause",
        found,
        &format!("{} then {} shown", py::len_of(&paused)?, py::len_of(&resumed)?),
    );

    // clear: only what comes after it is shown
    eval_checked(settings, "document.getElementById('log-clear').click(); 1")?;
    let cleared = rows(settings)?;
    py::sleep(0.5);
    eval_checked(page, &request("after-clear"))?;
    py::sleep(SETTLE_S + 2.0);
    eval_checked(settings, &choose_tab())?;
    let after = rows(settings)?;
    let found = clear_problems(&cleared, &after)?;
    let urls = py::iter_of(&after)?
        .iter()
        .map(|r| field(r, "url"))
        .collect::<Result<Vec<_>>>()?;
    steps.report(
        "clear",
        found,
        &format!("{} then {}", py::len_of(&cleared)?, py::str(&Value::List(urls))),
    );

    // export: what is shown, one request a line
    eval_checked(settings, "document.getElementById('log-export').click(); 1")?;
    let text = wait_file(downloads, "thoron-logger-*.txt", 20.0)?;
    steps.report("export", export_problems(&text, &after)?, py::strip(&text));

    // sites: import a site, a pattern and an address, then export them
    let sites = picked.join("sites.txt");
    files::write_text(&sites, IMPORTED_SITES).map_err(|e| files::open_error(&e, &sites))?;
    pick_file(settings, "#import-sites-file", &sites)?;
    let message = wait_message(settings, "sites were allowed", 30.0)?;
    let mut allowed = eval_checked(
        settings,
        "(async () => (await (await import('chrome://resources/js/cr.js')).sendWithPromise('getSites')).allowed)()",
    )?;
    if !py::truthy(&allowed) {
        allowed = json!([]);
    }
    eval_checked(settings, "document.getElementById('export-sites').click(); 1")?;
    let exported = wait_file(downloads, "allowed-sites-*.txt", 20.0)?;
    steps.report(
        "sites",
        sites_problems(&message, &allowed, &exported)?,
        &py::str(&allowed),
    );

    // rules: import and append, then export the box
    let rules_file = picked.join("rules.txt");
    files::write_text(&rules_file, IMPORTED_RULES).map_err(|e| files::open_error(&e, &rules_file))?;
    pick_file(settings, "#import-rules-file", &rules_file)?;
    wait_message(settings, "added below your rules", 30.0)?;
    let rule_box = py::or_else(
        eval_checked(settings, "document.getElementById('my-rules').value")?,
        json!(""),
    );
    eval_checked(settings, "document.getElementById('export-rules').click(); 1")?;
    let exported = wait_file(downloads, "my-rules-*.txt", 20.0)?;
    // `box.splitlines()` is the first thing done with it
    let rule_box = py::text_for(&rule_box, "splitlines")?;
    steps.report("rules", rules_problems(&rule_box, &exported), py::strip(&rule_box));

    // colorblind: the menu's colours follow the setting (on, off, then on again for the troubleshooting info,
    // which names the settings changed)
    for on in [true, false, true] {
        eval_checked(
            settings,
            "document.querySelector('[data-setting=\"colorblind\"]').click(); 1",
        )?;
        py::sleep(1.0);
        let mut menu = shared::open_ws(port, MENU_URL)?;
        let seen = (|| -> Result<Value> {
            py::sleep(SETTLE_S);
            shared::loads_or(&eval_checked(&mut menu, READ_COLORS)?, "{}")
        })();
        menu.close();
        let seen = seen?;
        steps.report("colorblind", colorblind_problems(on, &seen)?, &py::repr(&seen));
    }

    // look: the accent colour and tooltips on both pages, storage used, the logger's reload
    eval_checked(
        settings,
        "(() => { const a = document.getElementById('accent'); a.value = '#ff0000'; \
         a.dispatchEvent(new Event('change')); return 1; })()",
    )?;
    py::sleep(1.0);
    eval_checked(
        settings,
        "document.querySelector('[data-setting=\"no-tooltips\"]').click(); 1",
    )?;
    py::sleep(1.5);
    let mut seen = Map::new();
    let mine = shared::loads_or(&eval_checked(settings, LOOK)?, "{}")?;
    seen.insert("settings-accent".into(), look_value(&mine, "accent")?);
    seen.insert("settings-titles".into(), look_value(&mine, "titles")?);
    let mut menu = shared::open_ws(port, MENU_URL)?;
    let theirs = (|| -> Result<Value> {
        py::sleep(SETTLE_S);
        shared::loads_or(&eval_checked(&mut menu, LOOK)?, "{}")
    })();
    menu.close();
    let theirs = theirs?;
    seen.insert("menu-accent".into(), look_value(&theirs, "accent")?);
    seen.insert("menu-titles".into(), look_value(&theirs, "titles")?);
    seen.insert(
        "storage".into(),
        eval_checked(settings, "document.getElementById('storage-used').textContent")?,
    );
    let before = eval_checked(page, "performance.timeOrigin")?;
    eval_checked(settings, &choose_tab())?;
    eval_checked(settings, "document.getElementById('log-reload').click(); 1")?;
    py::sleep(SETTLE_S);
    let now = eval_checked(page, "performance.timeOrigin")?;
    seen.insert("reloaded".into(), json!(!py::eq(&now, &before)));
    let seen = Value::Map(seen);
    steps.report("look", look_problems(&seen), &py::repr(&seen));
    // back as they were, for the troubleshooting info
    eval_checked(settings, "document.getElementById('accent-default').click(); 1")?;
    eval_checked(
        settings,
        "document.querySelector('[data-setting=\"no-tooltips\"]').click(); 1",
    )?;
    py::sleep(1.0);

    // info: what was copied, read where the page puts it
    eval_checked(
        settings,
        "navigator.clipboard.writeText = async (text) => { window.copiedInfo = text; }; 1",
    )?;
    eval_checked(settings, "document.getElementById('copy-info').click(); 1")?;
    wait_message(settings, "troubleshooting info was", 30.0)?;
    let text = py::or_else(eval_checked(settings, "window.copiedInfo || ''")?, json!(""));
    let text = py::text_for(&text, "splitlines")?;
    steps.report("info", info_problems(&text), py::strip(&text));
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let profile = shared::mkdtemp("tools-", work)?;
    let downloads = shared::mkdtemp("tools-saved-", work)?;
    let picked = shared::mkdtemp("tools-picked-", work)?;
    let mut server = Server::new()?;
    let mut proc = launch(
        browser,
        &profile,
        server.port,
        &[PAGE_HOST, BLOCKED_HOST, PLAIN_HOST],
        true,
        &[],
    )?;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let version = http::get_json(&format!("http://127.0.0.1:{devtools}/json/version"), 10.0)?;
        let mut browser_ws = shared::connect(&version)?;
        // where saved files go holds only while this connection is open: it stays open for the run
        browser_ws.call(
            "Browser.setDownloadBehavior",
            json!({"behavior": "allow", "downloadPath": downloads.display().to_string(), "eventsEnabled": true}),
        )?;
        let mut settings = shared::open_ws(devtools, SETTINGS_URL)?;
        let mut page = shared::open_ws(devtools, "about:blank")?;
        let result = steps_on(&mut settings, &mut page, devtools, &downloads, &picked, &mut steps);
        settings.close();
        page.close();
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
        for folder in [&profile, &downloads, &picked] {
            files::rmtree(folder);
        }
    }
    server.shutdown();
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-tools-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "TOOLS", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
