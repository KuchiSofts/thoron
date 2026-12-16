// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-resources-check`: signed updates of Thoron adblock's scriptlets and stand-ins,
//! checked end to end and offline (ROADMAP P5.23). A local server stands in for the list servers and the place updates
//! come from, and a key made for this run for Thoron's; the update adds a scriptlet that marks a test page. Forged
//! and older copies must be refused, a signed newer one used at once and after a restart, another key or none
//! must leave the shipped copy in use. The steps and the command line: [`crate::texts::RESOURCES_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use regex::Regex;
use thoron_adblock_resources as ar;
use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::adblock_update_check::{split_lists, Lists};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http;
use thoron_qa::process::Process;
use thoron_qa::{bench, py};

use crate::common::{self, eval, Steps};

pub const PAGE_HOST: &str = "resources-check.test";
pub const RESOURCES_PATH: &str = "/lists/thoron_adblock_resources.signed";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MY_FILTERS: &str = "resources-check.test##+js(thoron-resources-mark)\n";
pub const MARK: &str = "document.documentElement.getAttribute('data-thoron-resources')";
pub const OLD: &str = "2026120100";
pub const NEW: &str = "2026120200";

/// The shipped resources and one more scriptlet, which marks the page with `mark`.
pub fn with_mark(shipped_json: &str, mark: &str) -> Result<String> {
    let mut items = py::loads(shipped_json)?;
    let code = format!(
        "function thoronResourcesMark() {{ document.documentElement.setAttribute('data-thoron-resources', \
         '{mark}'); }}"
    );
    let list = items
        .as_array_mut()
        .ok_or_else(|| Error::Attribute("'dict' object has no attribute 'append'".into()))?;
    list.push(
        json!({"name": "thoron-resources-mark.js", "aliases": [], "kind": {"mime": "application/javascript"},
                     "content": STANDARD.encode(code.as_bytes())}),
    );
    Ok(py::dumps(&items))
}

/// The same file with its scriptlet changed after it was signed.
pub fn forge(signed: &str) -> Result<String> {
    let (head, body) = signed
        .split_once("\n\n")
        .ok_or_else(|| Error::Value("not enough values to unpack (expected 2, got 1)".into()))?;
    let mut items = py::loads(body)?;
    let content = STANDARD.encode(b"function thoronResourcesMark() { document.title = 'forged'; }");
    match items.as_array_mut().and_then(|list| list.last_mut()) {
        Some(Value::Map(last)) => {
            last.insert("content".into(), Value::from(content));
        }
        _ => return Err(Error::Index("list index out of range".into())),
    }
    Ok(format!("{head}\n\n{}", py::dumps(&items)))
}

/// What the local server does and has seen.
#[derive(Default)]
pub struct Shared {
    pub resources: Mutex<Option<String>>,
    pub resource_requests: AtomicUsize,
}

/// The local server: the lists, the signed update (when there is one) and the test page.
pub struct Server {
    _server: http::Server,
    pub port: u16,
    pub shared: Arc<Shared>,
}

impl Server {
    pub fn start(lists: Lists) -> Result<Server> {
        let shared = Arc::new(Shared::default());
        let state = shared.clone();
        let server = common::start_server(http::Protocol::Http11, &["GET"], move |request, reply| {
            let (path, _) = match common::split_target(&request.path) {
                Ok(split) => split,
                // urlsplit's ValueError: Python's handler raised
                Err(text) => return reply.fail(format!("ValueError: {text}")),
            };
            let path = path.as_str();
            let mut send = |code: u16, kind: &str, body: &[u8]| {
                reply.send_response(code);
                reply.send_header("Content-Type", kind);
                reply.send_header("Content-Length", &body.len().to_string());
                reply.send_header("Cache-Control", "no-store");
                if reply.end_headers().is_ok() {
                    let _ = reply.write(body);
                }
            };
            if path == RESOURCES_PATH {
                state.resource_requests.fetch_add(1, Ordering::SeqCst);
                let resources = state.resources.lock().unwrap_or_else(|p| p.into_inner()).clone();
                match resources {
                    None => send(404, "text/plain", b"not found"),
                    Some(text) => send(200, "text/plain; charset=utf-8", text.as_bytes()),
                }
            } else if let Some(text) = path
                .strip_prefix("/lists/")
                .and_then(|rest| rest.strip_suffix(".txt"))
                .and_then(|id| lists.get(id))
                .cloned()
            {
                send(200, "text/plain; charset=utf-8", text.as_bytes());
            } else if path == "/page.html" {
                send(
                    200,
                    "text/html; charset=utf-8",
                    b"<!doctype html><title>resources</title><p>page",
                );
            } else {
                send(404, "text/plain", b"not found");
            }
        })?;
        let port = server.port();
        Ok(Server {
            _server: server,
            port,
            shared,
        })
    }

    /// `server.resources = ...`.
    pub fn set_resources(&self, resources: Option<&str>) {
        *self.shared.resources.lock().unwrap_or_else(|p| p.into_inner()) = resources.map(String::from);
    }

    /// `server.resource_requests`.
    pub fn resource_requests(&self) -> usize {
        self.shared.resource_requests.load(Ordering::SeqCst)
    }
}

/// The serial of the update the profile keeps, if any.
pub fn stored_serial(profile: &Path) -> Result<Option<String>> {
    let found = profile.join("Thoron Adblock").join("resources.signed");
    if !found.exists() {
        return Ok(None);
    }
    let text = common::read_text(&found)?;
    let lines: Vec<&str> = text.splitn(3, '\n').collect();
    Ok(lines
        .get(1)
        .map(|line| line.strip_prefix("serial: ").unwrap_or(line).to_string()))
}

/// The key the build holds for these updates (its args.gn next to the program), or None.
pub fn built_in_key(browser: &Path) -> Result<Option<String>> {
    let args = browser.parent().unwrap_or(Path::new("")).join("args.gn");
    if !args.is_file() {
        return Ok(None);
    }
    static KEY: OnceLock<Regex> = OnceLock::new();
    let key = KEY.get_or_init(|| {
        Regex::new(r#"(?m)^\s*thoron_adblock_resources_public_key\s*=\s*"([^"]*)""#).expect("a valid pattern")
    });
    let text = common::read_text(&args)?;
    Ok(key.captures(&text).map(|m| m[1].to_string()).filter(|k| !k.is_empty()))
}

fn repr_opt(text: Option<&str>) -> String {
    text.map(thoron_common::python::repr).unwrap_or_else(|| "None".into())
}

/// A step: the page's mark and the stored update's serial, against what they should be.
pub fn step_problems(
    step: &str,
    mark: &Value,
    want_mark: Option<&str>,
    stored: Option<&str>,
    want_stored: Option<&str>,
) -> Vec<String> {
    let mut out = Vec::new();
    let want = want_mark.map(|m| json!(m)).unwrap_or(Value::Null);
    if !py::eq(mark, &want) {
        out.push(format!(
            "{step}: the page is marked {}, not {}",
            py::repr(mark),
            repr_opt(want_mark)
        ));
    }
    if stored != want_stored {
        out.push(format!(
            "{step}: the stored update is {}, not {}",
            repr_opt(stored),
            repr_opt(want_stored)
        ));
    }
    out
}

/// The command line the browser starts with; `key` is the key it takes updates with (none: the switch is left
/// out).
pub fn launch_command(browser: &Path, profile: &Path, port: u16, key: Option<&[u8]>) -> Vec<String> {
    let mut args = vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        format!("--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        format!(
            "--disable-features={}",
            thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    if let Some(key) = key {
        let at = args.len() - 1;
        args.insert(
            at,
            format!("--thoron-adblock-resources-key-for-testing={}", STANDARD.encode(key)),
        );
    }
    args
}

/// One start of the browser on the profile, with chrome://adblock and the test page open.
pub struct Session {
    pub proc: Process,
    pub profile: PathBuf,
    pub port: u16,
    settings: Option<WebSocket>,
}

impl Session {
    pub fn start(browser: &Path, profile: &Path, port: u16, key: Option<&[u8]>) -> Result<Session> {
        // the port file of the run before would point at a browser that is gone
        match std::fs::remove_file(profile.join("DevToolsActivePort")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Error::from(e)),
            _ => {}
        }
        let mut proc = bench::spawn(&launch_command(browser, profile, port, key), false)?;
        let started = devtools_port(profile).and_then(|p| Ok((p, common::connect(p, SETTINGS_URL)?)));
        let (port, settings) = match started {
            Ok(started) => started,
            Err(e) => {
                // a start that fails must not leave its browser running
                if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_)) {
                    bench::stop(&mut proc, profile);
                }
                return Err(e);
            }
        };
        py::sleep(3.0);
        Ok(Session {
            proc,
            profile: profile.to_path_buf(),
            port,
            settings: Some(settings),
        })
    }

    /// The settings page's `sendWithPromise(name, ...args)`, its answer.
    pub fn call(&mut self, name: &str, args: &[&str]) -> Result<Value> {
        let mut parts = vec![py::dumps(&json!(name))];
        parts.extend(args.iter().map(|a| py::dumps(&json!(a))));
        let expression = format!(
            "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise({}))",
            parts.join(", ")
        );
        match self.settings.as_mut() {
            Some(ws) => eval(ws, &expression),
            None => Err(Error::Os("the settings page is closed".into())),
        }
    }

    /// How the test page is marked.
    pub fn mark(&self) -> Result<Value> {
        let mut page = common::connect(self.port, &format!("http://{PAGE_HOST}/page.html"))?;
        py::sleep(1.5);
        let mark = eval(&mut page, MARK);
        page.close();
        mark
    }

    /// The settings page's connection closed, and the browser.
    pub fn close(&mut self) -> Result<()> {
        if let Some(ws) = self.settings.take() {
            ws.close();
        }
        close_browser(self.port, &mut self.proc)
    }
}

fn steps(
    browser: &Path,
    profile: &Path,
    server: &Server,
    keys: (&[u8], &[u8]),
    signed: (&str, &str),
    session: &mut Option<Session>,
    report: &mut Steps,
) -> Result<()> {
    let (public, other_public) = keys;
    let (signed_new, signed_old) = signed;
    let detail = |mark: &Value| format!("mark {}", py::repr(mark));

    let s = session.insert(Session::start(browser, profile, server.port, Some(public))?);
    s.call("setMyFilters", &[MY_FILTERS])?;
    py::sleep(1.0);
    s.call("updateNow", &[])?;
    let mark = s.mark()?;
    let stored = stored_serial(profile)?;
    report.report(
        "shipped",
        step_problems("shipped", &mark, None, stored.as_deref(), None),
        &detail(&mark),
    );

    server.set_resources(Some(&forge(signed_new)?));
    s.call("updateNow", &[])?;
    let mark = s.mark()?;
    let mut found = step_problems("forged", &mark, None, stored_serial(profile)?.as_deref(), None);
    if server.resource_requests() == 0 {
        found.push("forged: the update was never asked for".into());
    }
    let line = format!("mark {}, asked {} time(s)", py::repr(&mark), server.resource_requests());
    report.report("forged", found, &line);

    server.set_resources(Some(signed_new));
    s.call("updateNow", &[])?;
    let mark = s.mark()?;
    let found = step_problems(
        "updated",
        &mark,
        Some("A"),
        stored_serial(profile)?.as_deref(),
        Some(NEW),
    );
    report.report("updated", found, &detail(&mark));

    server.set_resources(Some(signed_old));
    s.call("updateNow", &[])?;
    let mark = s.mark()?;
    let found = step_problems("older", &mark, Some("A"), stored_serial(profile)?.as_deref(), Some(NEW));
    report.report("older", found, &detail(&mark));
    s.close()?;

    server.set_resources(None);
    let s = session.insert(Session::start(browser, profile, server.port, Some(public))?);
    let mark = s.mark()?;
    let found = step_problems(
        "restart",
        &mark,
        Some("A"),
        stored_serial(profile)?.as_deref(),
        Some(NEW),
    );
    report.report("restart", found, &detail(&mark));
    s.close()?;

    let s = session.insert(Session::start(browser, profile, server.port, Some(other_public))?);
    let mark = s.mark()?;
    let found = step_problems("other-key", &mark, None, stored_serial(profile)?.as_deref(), Some(NEW));
    report.report("other-key", found, &detail(&mark));
    s.close()?;

    server.set_resources(Some(signed_new));
    let asked = server.resource_requests();
    let s = session.insert(Session::start(browser, profile, server.port, None)?);
    s.call("updateNow", &[])?;
    let mark = s.mark()?;
    let step = if built_in_key(browser)?.is_some() {
        "built-in"
    } else {
        "no-key"
    };
    let mut found = step_problems(step, &mark, None, stored_serial(profile)?.as_deref(), Some(NEW));
    if step == "no-key" && server.resource_requests() != asked {
        found.push("no-key: the update was asked for without a key".into());
    }
    if step == "built-in" && server.resource_requests() == asked {
        found.push("built-in: a build with a key did not ask for the update".into());
    }
    let line = format!(
        "mark {}, asked {} time(s)",
        py::repr(&mark),
        server.resource_requests() - asked
    );
    report.report(step, found, &line);
    s.close()?;
    *session = None;
    Ok(())
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let bundled_dir = browser.parent().unwrap_or(Path::new(""));
    let lists = split_lists(&common::read_text(&bundled_dir.join("thoron_adblock_lists.txt"))?);
    let shipped = common::read_text(&bundled_dir.join("thoron_adblock_resources.json"))?;
    let (private, public) = ar::keygen()?;
    let (_, other_public) = ar::keygen()?;
    // a refusal is a ValueError (or one of its kinds) in Python
    let refused = |e: ar::Error| Error::Value(e.text);
    let signed_new = ar::sign(&with_mark(&shipped, "A")?, NEW, &private).map_err(refused)?;
    let signed_old = ar::sign(&with_mark(&shipped, "B")?, OLD, &private).map_err(refused)?;
    let profile = common::mkdtemp("resources-", work)?;
    let mut report = Steps::new(out);
    let server = Server::start(lists)?;
    let mut session: Option<Session> = None;
    let result = steps(
        browser,
        &profile,
        &server,
        (&public, &other_public),
        (&signed_new, &signed_old),
        &mut session,
        &mut report,
    );
    if let Err(e) = &result {
        if common::caught(e) {
            report.problems.push(format!("the run failed: {e}"));
        }
    }
    if let Some(s) = session.as_mut() {
        match s.close() {
            Err(e) if e.is_os() || e.is_runtime() => bench::stop(&mut s.proc, &profile),
            Err(e) => {
                thoron_qa::files::rmtree(&profile);
                return Err(e);
            }
            Ok(()) => {}
        }
    }
    thoron_qa::files::rmtree(&profile);
    drop(server);
    match result {
        Err(e) if !common::caught(&e) => Err(e),
        _ => Ok(report.problems),
    }
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => common::finish(out, &problems, "RESOURCES CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
