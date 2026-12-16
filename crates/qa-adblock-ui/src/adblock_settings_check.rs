// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-settings-check`: the settings page of native ad blocking, chrome://adblock, checked
//! end to end and offline (ROADMAP P5.30). Its whole description is [`DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use thoron_common::pyjson::{json, Map, Text, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::adblock_update_check::{split_lists, Lists};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Protocol;
use thoron_qa::process::Process;
use thoron_qa::{files, http, py};

use crate::shared::{self, verdict, Options};

pub const DOC: &str = r#"The settings page of native ad blocking, chrome://adblock, checked end to end and offline (ROADMAP P5.30).

It starts the browser headless on a throwaway profile (sandbox on, DevTools on 127.0.0.1 only) with the
ThoronNativeAdblock feature, opens chrome://adblock and works it the way a person does: it types into the
boxes and clicks the buttons of the page. After every step it loads a local test page that asks three
test hosts for a script, and looks which ones were blocked. Host-resolver rules send the test hosts to a
local server and make every other host fail; the built-in lists come from that server too.

    default                the first update is in: the built-in easylist blocks its test host, its 9 default lists shown
    my filters             a rule of one's own is saved: its host is blocked
    refused rule           a rule that allows every request is refused; nothing changes; the box keeps the text
    add a list             a list is added by its address: its host is blocked, its title is shown, and its
                           rule that asks for trust (a trusted scriptlet) is not carried out
    refused list           a web page instead of a list is refused
    not https              an address that is not secure is refused
    list off               easylist is switched off: its host is no longer blocked, the others still are
    after a restart        the browser is closed and started again: every choice is still there and in force
    list on                easylist is switched on again: its host is blocked again, by the updated copy
    after an update        the state on disk is from another browser version, as after an update of the
                           browser: the added list and the own rules are in force from the start, and the
                           built-in lists are fetched again
    remove the list        the added list is removed: its host is no longer blocked
    after an interruption  the state says the browser stopped while it read these settings: at the next start
                           they are not read again, the engine saved before is used, and the page says so
    change after it        the next change is read and used, and the notice is gone
    no filters             the own rules are emptied: their host is no longer blocked

    thoron-qa-adblock-ui adblock-settings-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The probe hosts by their key, in HOSTS' order.
pub const HOSTS: [(&str, &str); 3] = [
    ("easy", "easy-host.test"),
    ("list", "list-host.test"),
    ("mine", "mine-host.test"),
];
pub const PAGE_HOST: &str = "page.test";
pub const STORE_DIR: &str = "Thoron Adblock";
pub const MINE: &str = "||mine-host.test^\n";
/// A list a person adds: a title, a rule, and a rule that only a trusted list may use.
pub const EXTRA_LIST: &str =
    "! Title: Extra test list\n||list-host.test^\npage.test##+js(trusted-set-cookie, thoron_trusted, yes)\n";
pub const BAD_LIST: &str = "<!doctype html>\n<html><body><h1>Sign in</h1></body></html>\n";
pub const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron settings check</title>
<script>
window.results = {};
for (const host of %(hosts)s) {
  const s = document.createElement("script");
  s.onload = () => { window.results[host] = "loaded"; };
  s.onerror = () => { window.results[host] = "blocked"; };
  s.src = "http://" + host + ":%(port)d/probe.js?t=" + Date.now();
  document.head.appendChild(s);
}
</script>
"#;
pub const READ_PAGE: &str = r#"JSON.stringify((() => {
  const rows = [...document.querySelectorAll('#lists .list')];
  const checked = {};
  for (const r of rows) { const box = r.querySelector('input'); if (box) checked[r.dataset.id] = box.checked; }
  const message = document.getElementById('message');
  return {rows: rows.length, custom: rows.filter(r => r.querySelector('button:not(.view)')).length, checked,
          titles: rows.map(r => r.querySelector('.title').textContent),
          message: message.textContent, bad: message.classList.contains('bad'),
          busy: document.body.classList.contains('busy'),
          filters: document.getElementById('my-filters').value,
          not_applied: !document.getElementById('not-applied').hidden};
})())"#;
/// Thoron adblock's default lists (the phishing list is the ninth, S.14).
pub const DEFAULT_LISTS: i64 = 9;

/// HOSTS[key].
pub fn host(key: &str) -> &'static str {
    HOSTS.iter().find(|(k, _)| *k == key).map(|(_, h)| *h).unwrap_or("")
}

/// What a step does.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    None,
    Filters(String),
    Add(&'static str),
    AddUrl(&'static str),
    Toggle(&'static str),
    Remove,
    Restart,
    Version,
    Interrupt,
}

/// A step: what is done, and what must be true afterwards (blocked hosts are named by their key in HOSTS).
#[derive(Clone, Debug)]
pub struct Step {
    pub name: &'static str,
    pub act: Act,
    pub want: Value,
}

/// STEPS.
pub fn steps() -> Vec<Step> {
    let all = json!({"easy": true, "list": true, "mine": true});
    let step = |name: &'static str, act: Act, want: Value| Step { name, act, want };
    vec![
        step(
            "default",
            Act::None,
            json!({"blocked": {"easy": true, "list": false, "mine": false}, "rows": DEFAULT_LISTS, "custom": 0,
                   "checked": {"easylist": true}, "not_applied": false}),
        ),
        step(
            "my filters",
            Act::Filters(MINE.into()),
            json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "saved", "bad": false}),
        ),
        step(
            "refused rule",
            Act::Filters(format!("{MINE}@@*\n")),
            json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "allows every request",
                   "bad": true, "filters": format!("{MINE}@@*\n")}),
        ),
        step(
            "add a list",
            Act::Add("/extra.txt"),
            json!({"blocked": all, "message": "added", "bad": false, "rows": DEFAULT_LISTS + 1, "custom": 1,
                   "title": "Extra test list", "no_cookie": "thoron_trusted"}),
        ),
        step(
            "refused list",
            Act::Add("/bad.txt"),
            json!({"blocked": all, "message": "not a usable filter list", "bad": true, "rows": DEFAULT_LISTS + 1}),
        ),
        step(
            "not https",
            Act::AddUrl("http://lists.example/filters.txt"),
            json!({"blocked": all, "message": "https://", "bad": true, "rows": DEFAULT_LISTS + 1}),
        ),
        step(
            "list off",
            Act::Toggle("easylist"),
            json!({"blocked": {"easy": false, "list": true, "mine": true}, "message": "switched off", "bad": false,
                   "checked": {"easylist": false}}),
        ),
        step(
            "after a restart",
            Act::Restart,
            json!({"blocked": {"easy": false, "list": true, "mine": true}, "rows": DEFAULT_LISTS + 1, "custom": 1,
                   "checked": {"easylist": false}, "filters": MINE, "not_applied": false}),
        ),
        step(
            "list on",
            Act::Toggle("easylist"),
            json!({"blocked": all, "message": "in use", "bad": false, "checked": {"easylist": true}}),
        ),
        step(
            "after an update",
            Act::Version,
            json!({"blocked": all, "rows": DEFAULT_LISTS + 1, "custom": 1, "filters": MINE, "not_applied": false,
                   "first": {"list": true, "mine": true}}),
        ),
        step(
            "remove the list",
            Act::Remove,
            json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "removed", "bad": false,
                   "rows": DEFAULT_LISTS, "custom": 0}),
        ),
        step(
            "after an interruption",
            Act::Interrupt,
            json!({"blocked": {"easy": true, "list": false, "mine": true}, "not_applied": true,
                   "still_marked": true, "filters": MINE}),
        ),
        step(
            "change after it",
            Act::Toggle("easyprivacy"),
            json!({"blocked": {"easy": true, "list": false, "mine": true}, "message": "switched off", "bad": false,
                   "not_applied": false, "still_marked": false}),
        ),
        step(
            "no filters",
            Act::Filters(String::new()),
            json!({"blocked": {"easy": true, "list": false, "mine": false}, "message": "saved", "bad": false}),
        ),
    ]
}

/// The browser's own lists, with one more rule in easylist: the update brings it.
pub fn served_lists(bundled: &Lists) -> Lists {
    let mut served = bundled.clone();
    let easylist = format!(
        "{}||{}^\n",
        bundled.get("easylist").map(String::as_str).unwrap_or(""),
        host("easy")
    );
    served.insert("easylist".into(), easylist);
    served
}

pub fn page_html(port: u16) -> String {
    let mut hosts: Vec<&str> = HOSTS.iter().map(|(_, h)| *h).collect();
    hosts.sort();
    PAGE.replace("%(hosts)s", &py::dumps(&json!(hosts)))
        .replace("%(port)d", &port.to_string())
}

/// Per probe host: True blocked, False loaded, None when the page has no answer for it.
pub fn blocked(results: &Value) -> Result<Value> {
    let mut out = Map::new();
    // `{"blocked": True, "loaded": False}.get(results.get(host))`: the page's answer must hash
    for (key, host) in HOSTS {
        let answer = match shared::pget(results, host)? {
            Some(given) => match py::hashable(given)? {
                given if py::eq(given, &json!("blocked")) => json!(true),
                given if py::eq(given, &json!("loaded")) => json!(false),
                _ => Value::Null,
            },
            None => Value::Null,
        };
        out.insert(key.into(), answer);
    }
    Ok(Value::Map(out))
}

/// The state file as it is while the lists for the present settings are being read.
pub fn interrupted(state: &Value) -> Result<Value> {
    // `state.get("settings", "")` first: what is no dict has no get
    let building = shared::pget(state, "settings")?.cloned().unwrap_or(json!(""));
    let mut faked = state.as_object().cloned().unwrap_or_default();
    faked.insert("building".into(), building);
    faked.insert("settings".into(), json!("the settings before"));
    Ok(Value::Map(faked))
}

/// The state file as another version of the browser would have left it.
pub fn other_version(state: &Value) -> Result<Value> {
    // `changed["version"] = ...`: Python's TypeError for what takes no key
    let mut changed = match state {
        Value::Map(map) => map.clone(),
        Value::List(_) => return Err(Error::Type("list indices must be integers or slices, not str".into())),
        other => {
            return Err(Error::Type(format!(
                "'{}' object does not support item assignment",
                other.type_name()
            )))
        }
    };
    changed.insert("version".into(), json!("0.0.0.1"));
    Ok(Value::Map(changed))
}

fn blocked_text(value: bool) -> &'static str {
    if value {
        "blocked"
    } else {
        "not blocked"
    }
}

pub fn step_problems(name: &str, want: &Value, got: &Value) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let empty = json!({});
    let want_get = |key: &str| shared::get(want, key);
    let got_get = |key: &str| shared::get(got, key);
    let items = |value: Option<&Value>| value.and_then(Value::as_object).cloned().unwrap_or_default();
    for (key, expected) in items(want_get("first")) {
        let key = key.to_string_lossy();
        let actual = shared::get(got_get("first").unwrap_or(&empty), &key);
        if !py::eq_of(actual, &expected) {
            found.push(format!("right after the start {} is not blocked", host(&key)));
        }
    }
    for (key, expected) in items(want_get("blocked")) {
        let key = key.to_string_lossy();
        let actual = shared::get(got_get("blocked").unwrap_or(&empty), &key);
        match actual {
            None | Some(Value::Null) => found.push(format!("the test page has no answer for {}", host(&key))),
            Some(actual) if !py::eq(actual, &expected) => found.push(format!(
                "{} is {}, expected {}",
                host(&key),
                blocked_text(py::truthy(actual)),
                blocked_text(py::truthy(&expected))
            )),
            Some(_) => {}
        }
    }
    if let Some(message) = want_get("message") {
        let got_message = got_get("message").cloned().unwrap_or(json!(""));
        // Python's `in` on the message the page gave
        if !py::in_of(&py::str(message), &got_message)? {
            found.push(format!(
                "message is {}, expected one with {}",
                py::repr(&got_message),
                py::repr(message)
            ));
        }
    }
    if let Some(bad) = want_get("bad") {
        if !py::eq_of(got_get("bad"), bad) {
            found.push(format!(
                "the page shows {}",
                if py::truthy(bad) {
                    "no error where one is due"
                } else {
                    "an error"
                }
            ));
        }
    }
    if let Some(rows) = want_get("rows") {
        if !py::eq_of(got_get("rows"), rows) {
            found.push(format!(
                "rows: {} lists are shown, expected {}",
                py::str_of(got_get("rows")),
                py::str(rows)
            ));
        }
    }
    if let Some(custom) = want_get("custom") {
        if !py::eq_of(got_get("custom"), custom) {
            found.push(format!(
                "added lists shown: {}, expected {}",
                py::str_of(got_get("custom")),
                py::str(custom)
            ));
        }
    }
    if let Some(title) = want_get("title") {
        let titles = got_get("titles").cloned().unwrap_or(json!([]));
        if !py::in_of(&py::str(title), &titles)? {
            found.push(format!("no list is shown as {}", py::repr(title)));
        }
    }
    if let Some(no_cookie) = want_get("no_cookie") {
        let cookie = got_get("cookie").cloned().unwrap_or(json!(""));
        if shared::is_in(&py::str(no_cookie), &cookie)? {
            found.push(format!(
                "a cookie was set by a rule that needs trust: {}",
                py::repr_of(got_get("cookie"))
            ));
        }
    }
    for (list_id, expected) in items(want_get("checked")) {
        let list_id = list_id.to_string_lossy();
        // `got.get("checked", {}).get(list_id)`: Python's get on what the page gave
        let actual = shared::pget(got_get("checked").unwrap_or(&empty), &list_id)?;
        if !py::eq_of(actual, &expected) {
            let shown = match actual {
                None | Some(Value::Null) => "not shown",
                Some(a) if py::truthy(a) => "shown on",
                Some(_) => "shown off",
            };
            found.push(format!(
                "{list_id} is {shown}, expected {}",
                if py::truthy(&expected) { "on" } else { "off" }
            ));
        }
    }
    if let Some(not_applied) = want_get("not_applied") {
        if !py::eq_of(got_get("not_applied"), not_applied) {
            found.push(format!(
                "the notice that the settings are not in use is {}",
                if py::truthy(not_applied) { "missing" } else { "shown" }
            ));
        }
    }
    if let Some(filters) = want_get("filters") {
        if !py::eq_of(got_get("filters"), filters) {
            found.push(format!(
                "the box of own rules holds {}, expected {}",
                py::repr_of(got_get("filters")),
                py::repr(filters)
            ));
        }
    }
    if let Some(still_marked) = want_get("still_marked") {
        if !py::eq_of(got_get("still_marked"), still_marked) {
            found.push(format!(
                "the state file {} that these settings were being read",
                if py::truthy(still_marked) {
                    "no longer says"
                } else {
                    "still says"
                }
            ));
        }
    }
    Ok(found.into_iter().map(|p| format!("{name}: {p}")).collect())
}

/// The test page, the probe script, the built-in lists and the lists a person could add.
pub struct Server {
    inner: http::Server,
    pub port: u16,
}

impl Server {
    pub fn new(lists: Lists) -> Result<Server> {
        let port_cell = std::sync::Arc::new(std::sync::OnceLock::<u16>::new());
        let port_seen = port_cell.clone();
        let inner = http::Server::start_methods(Protocol::Http10, &["GET"], move |request, reply| {
            // urllib.parse.urlsplit(path).path; its ValueError: Python's handler raised, the connection closed
            let split = match thoron_common::urllib::urlsplit(&request.path) {
                Ok(split) => split,
                Err(text) => return reply.fail(format!("ValueError: {text}")),
            };
            let path = split.path.as_str();
            let mut send = |status: u16, kind: &str, body: &[u8]| shared::send(reply, status, kind, body, true, &[]);
            if path == "/page.html" {
                let port = port_seen.get().copied().unwrap_or(0);
                send(200, "text/html; charset=utf-8", page_html(port).as_bytes());
            } else if path == "/probe.js" {
                send(200, "text/javascript", b"window.__probe = 1;");
            } else if path == "/extra.txt" {
                send(200, "text/plain; charset=utf-8", EXTRA_LIST.as_bytes());
            } else if path == "/bad.txt" {
                send(200, "text/html; charset=utf-8", BAD_LIST.as_bytes());
            } else if path.starts_with("/lists/") && path.ends_with(".txt") {
                let name = &path["/lists/".len()..path.len() - ".txt".len()];
                match lists.get(name) {
                    None => send(404, "text/plain", b"not found"),
                    Some(text) => send(200, "text/plain; charset=utf-8", text.as_bytes()),
                }
            } else {
                send(404, "text/plain", b"not found");
            }
        })?;
        let port = inner.port();
        let _ = port_cell.set(port);
        Ok(Server { inner, port })
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// The command line [`Browser::new`] starts.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    vec![
        shared::py_path(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        "--host-resolver-rules=MAP *.test 127.0.0.1, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        format!(
            "--disable-features={}",
            thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `Browser._wait()`: until `done` says yes, `seconds` at most; what it says meanwhile with a RuntimeError,
/// OSError, ValueError or KeyError is taken as no.
pub fn wait(mut done: impl FnMut() -> Result<bool>, seconds: f64) -> Result<bool> {
    let deadline = py::monotonic() + seconds;
    while py::monotonic() < deadline {
        match done() {
            Ok(true) => return Ok(true),
            Ok(false) => {}
            Err(e) if shared::caught_key(&e) => {}
            Err(e) => return Err(e),
        }
        py::sleep(0.25);
    }
    Ok(false)
}

/// One run of the browser on the profile, with the settings page and the test page open.
pub struct Browser {
    profile: PathBuf,
    port: u16,
    proc: Process,
    devtools: u16,
    settings: Option<WebSocket>,
    page: Option<WebSocket>,
}

impl Browser {
    pub fn new(browser: &Path, profile: &Path, port: u16) -> Result<Browser> {
        let port_file = profile.join("DevToolsActivePort");
        if port_file.exists() {
            std::fs::remove_file(&port_file).map_err(|e| shared::file_error(&e, &port_file))?;
        }
        let args = launch_command(browser, profile, port);
        let mut command = Command::new(&args[0]);
        command
            .args(&args[1..])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let proc = Process::spawn(&mut command)?;
        let devtools = devtools_port(profile)?;
        let mut b = Browser {
            profile: profile.to_path_buf(),
            port,
            proc,
            devtools,
            settings: None,
            page: None,
        };
        b.settings = Some(b.open("chrome://adblock/")?);
        b.page = Some(b.open("about:blank")?);
        wait(
            || {
                Ok(py::truthy(&Browser::eval(
                    b.settings(),
                    "!!document.getElementById('lists')",
                )?))
            },
            30.0,
        )?;
        b.wait_idle()?;
        Ok(b)
    }

    fn open(&self, url: &str) -> Result<WebSocket> {
        let target = http::put_json(
            &format!("http://127.0.0.1:{}/json/new?{}", self.devtools, py::quote(url, ":/")),
            20.0,
        )?;
        shared::connect(&target)
    }

    fn settings(&mut self) -> &mut WebSocket {
        self.settings
            .as_mut()
            .expect("the settings page is open while the browser runs")
    }

    fn page(&mut self) -> &mut WebSocket {
        self.page
            .as_mut()
            .expect("the test page is open while the browser runs")
    }

    /// `_eval()`: `tab.call("Runtime.evaluate", ...)["result"].get("value")`.
    pub fn eval(tab: &mut WebSocket, expression: &str) -> Result<Value> {
        let reply = shared::evaluate(tab, expression, false)?;
        Ok(shared::pget(shared::item(&reply, "result")?, "value")?
            .cloned()
            .unwrap_or(Value::Null))
    }

    pub fn read(&mut self) -> Result<Value> {
        shared::loads(&Browser::eval(self.settings(), READ_PAGE)?)
    }

    /// Until the page has the answer to what was asked last.
    pub fn wait_idle(&mut self) -> Result<()> {
        py::sleep(0.4);
        wait(
            || {
                let s = self.read()?;
                let busy =
                    py::truthy(shared::item(&s, "busy")?) || py::eq(shared::item(&s, "message")?, &json!("Working..."));
                Ok(!busy)
            },
            90.0,
        )?;
        Ok(())
    }

    fn act(&mut self, script: &str) -> Result<()> {
        Browser::eval(self.settings(), &format!("(() => {{ {script} }})()"))?;
        self.wait_idle()
    }

    pub fn set_filters(&mut self, text: &str) -> Result<()> {
        self.act(&format!(
            "const b = document.getElementById('my-filters'); b.value = {}; \
             b.dispatchEvent(new Event('input')); document.getElementById('save-filters').click();",
            py::dumps(&json!(text))
        ))
    }

    pub fn undo_filters(&mut self) -> Result<()> {
        self.act("document.getElementById('revert-filters').click();")
    }

    pub fn add(&mut self, url: &str) -> Result<()> {
        self.act(&format!(
            "document.getElementById('add-url').value = {}; \
             document.getElementById('add-form').requestSubmit();",
            py::dumps(&json!(url))
        ))
    }

    pub fn toggle(&mut self, list_id: &str) -> Result<()> {
        self.act(&format!(
            "document.querySelector('#lists .list[data-id={}] input').click();",
            py::dumps(&json!(list_id))
        ))
    }

    pub fn remove(&mut self) -> Result<()> {
        // the list's "Remove" (every list in use also has "View", P5.55)
        self.act("document.querySelector('#lists .list button:not(.view)').click();")
    }

    /// Loads the test page anew and says what it saw: per host loaded or blocked, and its cookies.
    pub fn probe(&mut self) -> Result<(Value, Value)> {
        let url = format!(
            "http://{PAGE_HOST}:{}/page.html?t={}",
            self.port,
            (py::monotonic() * 1e9) as u128
        );
        self.page().call("Page.navigate", json!({"url": url}))?;
        let results_js = "JSON.stringify(window.results || {})";
        wait(
            || {
                let results = shared::loads(&Browser::eval(self.page(), results_js)?)?;
                let n = match &results {
                    Value::Map(map) => map.len(),
                    Value::List(items) => items.len(),
                    Value::Str(text) => text.len(),
                    other => {
                        return Err(Error::Type(format!(
                            "object of type '{}' has no len()",
                            shared::type_name(other)
                        )))
                    }
                };
                Ok(n == HOSTS.len())
            },
            10.0,
        )?;
        let results = shared::loads(&Browser::eval(self.page(), results_js)?)?;
        let mut cookie = Browser::eval(self.page(), "document.cookie")?;
        if !py::truthy(&cookie) {
            cookie = json!("");
        }
        Ok((results, cookie))
    }

    pub fn state(&self) -> Value {
        let path = self.profile.join(STORE_DIR).join("state.json");
        match files::read_text(&path) {
            Ok(text) => py::loads(&text).unwrap_or_else(|_| json!({})),
            Err(_) => json!({}),
        }
    }

    /// The own rules as the browser saved them.
    pub fn saved_filters(&self) -> Result<String> {
        let path = self.profile.join(STORE_DIR).join("my-filters.txt");
        match std::fs::read(&path) {
            Ok(bytes) => String::from_utf8(bytes).map_err(|e| {
                let at = e.utf8_error().valid_up_to();
                Error::Value(format!(
                    "'utf-8' codec can't decode byte 0x{:02x} in position {at}: invalid start byte",
                    e.as_bytes()[at]
                ))
            }),
            Err(_) => Ok(String::new()),
        }
    }

    pub fn close(&mut self) -> Result<()> {
        shared::close(self.settings.take());
        shared::close(self.page.take());
        close_browser(self.devtools, &mut self.proc)
    }
}

/// `"easylist: updated" in b.state().get("result", "")`.
fn updated(b: &Browser) -> Result<bool> {
    let state = b.state();
    shared::is_in(
        "easylist: updated",
        shared::pget(&state, "result")?.unwrap_or(&json!("")),
    )
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, lists_file: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let bundled = split_lists(&shared::read_text(lists_file)?);
    if !bundled.contains_key("easylist") {
        return Ok(vec![format!("{} holds no easylist", shared::py_path(lists_file))]);
    }
    std::fs::create_dir_all(work).map_err(|e| shared::file_error(&e, work))?;
    let profile = shared::mkdtemp("settings-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new(served_lists(&bundled))?;
    let mut b = Browser::new(browser, &profile, server.port)?;
    let done = (|| -> Result<()> {
        for step in steps() {
            match &step.act {
                // the first update, a second after the engine started
                Act::None => {
                    wait(|| updated(&b), 120.0)?;
                }
                Act::Filters(text) => b.set_filters(text)?,
                Act::Add(path) => b.add(&format!("http://127.0.0.1:{}{path}", server.port))?,
                Act::AddUrl(url) => b.add(url)?,
                Act::Toggle(list_id) => b.toggle(list_id)?,
                Act::Remove => b.remove()?,
                Act::Restart | Act::Version | Act::Interrupt => {}
            }
            let mut first = json!({});
            if matches!(step.act, Act::Restart | Act::Interrupt | Act::Version) {
                b.close()?;
                if step.act != Act::Restart {
                    let path = profile.join(STORE_DIR).join("state.json");
                    let state = py::loads(&shared::read_text(&path)?)?;
                    let changed = if step.act == Act::Interrupt {
                        interrupted(&state)?
                    } else {
                        other_version(&state)?
                    };
                    files::write_text(&path, &py::dumps(&changed)).map_err(|e| files::open_error(&e, &path))?;
                }
                b = Browser::new(browser, &profile, server.port)?;
                if step.act == Act::Version {
                    // what holds before the lists are fetched again, then what holds after
                    first = blocked(&b.probe()?.0)?;
                    wait(|| updated(&b), 120.0)?;
                }
            }
            let mut got = shared::dict(b.read()?)?;
            let (results, cookie) = b.probe()?;
            got.insert("blocked".into(), blocked(&results)?);
            got.insert("cookie".into(), cookie);
            got.insert("still_marked".into(), json!(shared::is_in("building", &b.state())?));
            got.insert("first".into(), first);
            let got = Value::Map(got);
            let found = step_problems(step.name, &step.want, &got)?;
            let mut pairs: Vec<(&Text, &Value)> = results
                .as_object()
                .map(|m| m.iter().map(|(k, v)| (k, v)).collect())
                .unwrap_or_default();
            pairs.sort_by(|a, b| a.0.cmp(b.0));
            let shown: Vec<String> = pairs.iter().map(|(k, v)| format!("{k} {}", py::str(v))).collect();
            let _ = writeln!(
                out,
                "{}  {}: {}; {}",
                verdict(&found),
                step.name,
                shown.join(", "),
                py::repr(shared::item(&got, "message")?)
            );
            problems.extend(found);
            if !py::eq(shared::item(&got, "filters")?, &json!(b.saved_filters()?)) {
                b.undo_filters()?; // a refused rule stays in the box; start the next step clean
            }
        }
        Ok(())
    })();
    let closed = b.close();
    server.shutdown();
    closed?;
    done?;
    files::rmtree(&profile);
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-settings-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    match run(&a.browser, &a.work, &a.lists_file(), out) {
        Ok(problems) => shared::finish(out, "SETTINGS", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
