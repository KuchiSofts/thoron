// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-grid-check`: native ad blocking, the menu's grid of rules (uBlock Origin's dynamic
//! filtering pane), checked end to end and offline (ROADMAP P5.45). Its whole description is [`DOC`].

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Protocol};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval, verdict, Options};
pub use thoron_qa::adblock_earlyhints_check::ad_host;

pub const DOC: &str = r#"Native ad blocking, the menu's grid of rules (uBlock Origin's dynamic filtering pane), checked end to end and
offline (ROADMAP P5.45).

The menu (chrome://adblock-menu.top-chrome), opened as a tab, works on the active tab before it, as the menu
check drives it. A local server serves a test page under a name of its own (host-resolver rules; every other
name fails, so nothing leaves the PC): an image from an ad host EasyList blocks and a script from a plain host
of another site. Steps:

    rows      the grid has the seven type rows and a row for the page's host, the other host and the ad host,
              with what each was asked and blocked
    block     "Block" for the other host on this site: in force at once (after a reload its script is not
              asked for) but only for now: the grid says "not saved" and My rules on disk do not have it
    save      Save (uBlock Origin's padlock): My rules on disk have `<page> <other host> * block`
    allow     "Allow" for the ad host on this site: after a reload the ad image is asked for (the rule beats
              EasyList), not saved
    revert    Revert (the eraser): the allow is gone, the ad image is blocked again, the saved block stays
    inherit   "Block" for the other host on every site, and the saved rule for this site taken out: the
              cell for this site shows the block light (from the broader rule); Revert, Save: My rules
              on disk have no rule for the other host, and its script is asked for again
    for-now   (P5.63) a block not saved shows on chrome://adblock under "Changed in the menu for now";
              "Save them" saves it, and the section goes

    thoron-qa-adblock-ui adblock-grid-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE_HOST: &str = "grid-check.test";
pub const OTHER_HOST: &str = "other-grid.test";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 3.0;
pub const TYPE_ROWS: usize = 7;

pub fn page_html(host: &str) -> String {
    format!(
        "<!doctype html><title>Thoron grid check</title>\
         <img src=\"http://{host}/ad.png\" alt=\"\">\
         <script src=\"http://{OTHER_HOST}/lib.js\"></script>"
    )
}

pub fn saved_rule(source: &str, destination: &str, action: &str) -> String {
    format!("{source} {destination} * {action}")
}

pub const READ_GRID: &str = r#"JSON.stringify({open: document.getElementById('grid-box').open,
  hidden: document.getElementById('grid-box').hidden,
  changed: !document.getElementById('grid-changed').hidden,
  rows: Array.from(document.querySelectorAll('#grid .grid-row')).map((row) => {
    const cell = (i) => { const b = row.querySelectorAll('.cell')[i].querySelector('.set, .inherited');
                          return b ? b.className : ''; };
    return {name: row.querySelector('.name').textContent, n: row.querySelector('.n').textContent,
            type: row.classList.contains('type'), global: cell(0), local: cell(1)};
  })})"#;

/// `grid.get("rows", [])` iterated as Python iterates it.
fn rows_of(grid: &Value) -> Result<Vec<Value>> {
    py::iter_of(shared::pget(grid, "rows")?.unwrap_or(&json!([])))
}

/// `r["type"]`, truthy.
fn is_type(row: &Value) -> Result<bool> {
    Ok(py::truthy(py::index_of(row, "type")?))
}

/// `next((r for r in grid.get("rows", []) if r["name"] == name and not r["type"]), None)`.
pub fn row_of(grid: &Value, name: &str) -> Result<Option<Value>> {
    for r in rows_of(grid)? {
        if py::eq(py::index_of(&r, "name")?, &json!(name)) && !is_type(&r)? {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

pub fn rows_problems(grid: &Value, host: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy_of(shared::pget(grid, "hidden")?) {
        return Ok(vec!["rows: the grid is not shown".into()]);
    }
    let mut types = 0;
    for r in rows_of(grid)? {
        if is_type(&r)? {
            types += 1;
        }
    }
    if types != TYPE_ROWS {
        out.push(format!("rows: {types} type rows, not {TYPE_ROWS}"));
    }
    // `[r["name"] for r in grid.get("rows", []) if not r["type"]]`
    let mut hosts = Vec::new();
    for r in rows_of(grid)? {
        if !is_type(&r)? {
            hosts.push(py::index_of(&r, "name")?.clone());
        }
    }
    if hosts.is_empty() || !py::eq(&hosts[0], &json!(PAGE_HOST)) {
        out.push(format!(
            "rows: the page's own host is not the first ({})",
            py::str(&Value::List(hosts.iter().take(3).cloned().collect()))
        ));
    }
    let (other, ad) = (row_of(grid, OTHER_HOST)?, row_of(grid, host)?);
    let shown = |row: &Option<Value>| row.as_ref().map(py::str).unwrap_or_else(|| "None".into());
    let other_n = match other.as_ref().filter(|o| py::truthy(o)) {
        Some(o) => py::truthy(py::index_of(o, "n")?),
        None => false,
    };
    if !other_n {
        out.push(format!(
            "rows: no row with requests for the other host ({})",
            shown(&other)
        ));
    }
    // `not ad or "/" not in ad["n"]`
    let ad_blocked = match ad.as_ref().filter(|a| py::truthy(a)) {
        Some(a) => py::in_of("/", py::index_of(a, "n")?)?,
        None => false,
    };
    if !ad_blocked {
        out.push(format!(
            "rows: the ad host's row does not show it blocked ({})",
            shown(&ad)
        ));
    }
    if py::truthy_of(shared::pget(grid, "changed")?) {
        out.push("rows: the grid says something is not saved before anything was changed".into());
    }
    Ok(out)
}

pub fn for_now_problems(before: &Value, saved: &str, after: &Value) -> Result<Vec<String>> {
    let rule = saved_rule(PAGE_HOST, OTHER_HOST, "block");
    let want = format!("+ {rule}");
    let mut out = Vec::new();
    // `not before.get("shown") or want not in before.get("lines", "").splitlines()`
    let missing = !py::truthy_of(shared::pget(before, "shown")?) || {
        let lines = py::text_for(shared::pget(before, "lines")?.unwrap_or(&json!("")), "splitlines")?;
        !py::splitlines(&lines).contains(&want.as_str())
    };
    if missing {
        out.push(format!(
            "for-now: the settings page shows {}, not {}",
            py::str(before),
            thoron_common::python::repr(&want)
        ));
    }
    if !py::splitlines(saved).contains(&rule.as_str()) {
        out.push(format!(
            "for-now: after 'Save them' My rules on disk are {}",
            thoron_common::python::repr(saved)
        ));
    }
    if py::truthy_of(shared::pget(after, "shown")?) {
        out.push("for-now: the section is still there after 'Save them'".into());
    }
    Ok(out)
}

pub const READ_FOR_NOW: &str = "JSON.stringify({shown: !document.getElementById('for-now').hidden, \
                                lines: document.getElementById('for-now-lines').textContent})";

/// What a step wants (`want[step]`).
struct Want {
    flags: Vec<(&'static str, bool)>,
    cells: Vec<(&'static str, &'static str)>,
    saved_has: Vec<String>,
    saved_not: Vec<String>,
}

/// `seen`: other, ad (asked for after a reload), changed, saved (My rules on disk), local and global (the
/// class of the marked button of the other host's cells; for allow and revert, the ad host's).
pub fn step_problems(step: &str, seen: &Value, host: &str) -> Result<Vec<String>> {
    let block = saved_rule(PAGE_HOST, OTHER_HOST, "block");
    let allow = saved_rule(PAGE_HOST, host, "allow");
    let want = match step {
        "block" => Want {
            flags: vec![("other", false), ("ad", false), ("changed", true)],
            cells: vec![("local", "block set")],
            saved_has: vec![],
            saved_not: vec![block],
        },
        "save" => Want {
            flags: vec![("changed", false)],
            cells: vec![("local", "block set")],
            saved_has: vec![block],
            saved_not: vec![],
        },
        "allow" => Want {
            flags: vec![("other", false), ("ad", true), ("changed", true)],
            cells: vec![("local", "allow set")],
            saved_has: vec![block],
            saved_not: vec![allow],
        },
        "revert" => Want {
            flags: vec![("other", false), ("ad", false), ("changed", false)],
            cells: vec![("local", "")],
            saved_has: vec![block],
            saved_not: vec![allow],
        },
        "inherit" => Want {
            flags: vec![("changed", true)],
            cells: vec![("local", "block inherited"), ("global", "block set")],
            saved_has: vec![],
            saved_not: vec![],
        },
        "cleared" => Want {
            flags: vec![("other", true), ("changed", false)],
            cells: vec![("local", "")],
            saved_has: vec![],
            saved_not: vec![OTHER_HOST.to_string()],
        },
        other => return Err(Error::key(other)),
    };
    let mut out = Vec::new();
    for (key, wanted) in &want.flags {
        if !py::eq_of(shared::get(seen, key), &json!(wanted)) {
            out.push(format!(
                "{step}: {key} is {}, not {}",
                py::repr_of(shared::get(seen, key)),
                shared::py_bool(*wanted)
            ));
        }
    }
    for (key, wanted) in &want.cells {
        if !py::eq_of(shared::get(seen, key), &json!(wanted)) {
            out.push(format!(
                "{step}: the {key} cell shows {}, not {}",
                py::repr_of(shared::get(seen, key)),
                thoron_common::python::repr(wanted)
            ));
        }
    }
    let saved = shared::get(seen, "saved").cloned().unwrap_or(json!(""));
    for line in &want.saved_has {
        if !shared::is_in(line, &saved)? {
            out.push(format!(
                "{step}: My rules on disk do not have {}",
                thoron_common::python::repr(line)
            ));
        }
    }
    for text in &want.saved_not {
        if shared::is_in(text, &saved)? {
            out.push(format!(
                "{step}: My rules on disk have {}",
                thoron_common::python::repr(text)
            ));
        }
    }
    Ok(out)
}

/// The warm-up page, the test page and what the other hosts were asked for.
pub struct Server {
    inner: http::Server,
    pub port: u16,
    pub asked: Arc<Mutex<HashSet<(String, String)>>>,
}

impl Server {
    pub fn new(host: &str) -> Result<Server> {
        let asked: Arc<Mutex<HashSet<(String, String)>>> = Arc::default();
        let record = asked.clone();
        let host = host.to_string();
        let inner = http::Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
            let name = shared::host_name(request);
            let path = shared::path_only(request).to_string();
            let page;
            let (body, kind): (&[u8], &str) = if name == "127.0.0.1" && path == "/warm.html" {
                (WARM_HTML.as_bytes(), "text/html; charset=utf-8")
            } else if name == PAGE_HOST && path == "/page.html" {
                page = page_html(&host);
                (page.as_bytes(), "text/html; charset=utf-8")
            } else {
                let script = path.ends_with(".js");
                record.lock().unwrap_or_else(|e| e.into_inner()).insert((name, path));
                if script {
                    (b"window.other = 'ran';", "text/javascript")
                } else {
                    (b"\x89PNG\r\n", "image/png")
                }
            };
            shared::send(reply, 200, kind, body, true, &[]);
        })?;
        let port = inner.port();
        Ok(Server { inner, port, asked })
    }

    fn asked(&self) -> HashSet<(String, String)> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn clear(&self) {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn shutdown(&mut self) {
        self.inner.shutdown();
    }
}

/// A click of a step: a cell's button, or a button of the menu.
#[derive(Clone, Copy)]
enum Click<'a> {
    Cell(&'a str, &'a str, &'a str, u8),
    Button(&'a str),
}

struct Run<'a> {
    server: &'a Server,
    host: String,
    profile: PathBuf,
    proc: Process,
    port: Option<u16>,
    menu: Option<WebSocket>,
    page: Option<WebSocket>,
}

impl<'a> Run<'a> {
    fn new(browser: &Path, work: &Path, server: &'a Server, host: &str) -> Result<Run<'a>> {
        let profile = shared::mkdtemp("grid-", work)?;
        let proc = launch(
            browser,
            &profile,
            server.port,
            &[PAGE_HOST, OTHER_HOST, host],
            true,
            &[],
        )?;
        let port = devtools_port(&profile)?;
        open(port, &format!("http://127.0.0.1:{}/warm.html", server.port))?;
        py::sleep(4.0);
        let page = open(port, &format!("http://{PAGE_HOST}/page.html"))?;
        let page_ws = shared::connect(&page)?;
        py::sleep(SETTLE_S);
        let mut menu = shared::open_ws(port, MENU_URL)?;
        py::sleep(2.0);
        // the menu works on the active tab, as from the toolbar
        shared::activate(port, &page)?;
        py::sleep(1.0);
        eval(&mut menu, "document.getElementById('grid-box').open = true; 1")?;
        Ok(Run {
            server,
            host: host.to_string(),
            profile,
            proc,
            port: Some(port),
            menu: Some(menu),
            page: Some(page_ws),
        })
    }

    fn menu(&mut self) -> &mut WebSocket {
        self.menu.as_mut().expect("the menu is open while the run lasts")
    }

    fn grid(&mut self) -> Result<Value> {
        shared::loads_or(&eval(self.menu(), READ_GRID)?, "{}")
    }

    fn click(&mut self, selector: &str) -> Result<bool> {
        let script = format!(
            "(() => {{ const b = document.querySelector({}); if (!b || b.disabled) return false; b.click(); return true; }})()",
            py::dumps(&json!(selector))
        );
        Ok(py::truthy(&eval(self.menu(), &script)?))
    }

    fn cell(&mut self, destination: &str, kind: &str, scope: &str, action: u8) -> Result<bool> {
        self.click(&format!(
            ".cell button[data-key=\"{destination} {kind} {scope} {action}\"]"
        ))
    }

    fn press(&mut self, click: Click) -> Result<bool> {
        match click {
            Click::Cell(destination, kind, scope, action) => self.cell(destination, kind, scope, action),
            Click::Button(selector) => self.click(selector),
        }
    }

    fn saved(&self) -> Result<String> {
        let path = self.profile.join("Thoron Adblock").join("my-rules.txt");
        match files::read_text(&path) {
            Ok(text) => Ok(text),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => Err(shared::file_error(&e, &path)),
            Err(_) => Ok(String::new()),
        }
    }

    fn reload_and_see(&mut self, row: &str) -> Result<Map> {
        self.server.clear();
        self.click("#grid-reload")?;
        py::sleep(SETTLE_S + 1.0);
        self.see(row)
    }

    fn see(&mut self, row: &str) -> Result<Map> {
        py::sleep(1.5);
        let grid = self.grid()?;
        // `cells = row_of(grid, row) or {}`
        let cells = py::or_else(row_of(&grid, row)?.unwrap_or(Value::Null), json!({}));
        let asked = self.server.asked();
        let mut seen = Map::new();
        seen.insert(
            "other".into(),
            json!(asked.contains(&(OTHER_HOST.to_string(), "/lib.js".to_string()))),
        );
        seen.insert("ad".into(), json!(asked.iter().any(|(name, _)| *name == self.host)));
        seen.insert(
            "changed".into(),
            shared::pget(&grid, "changed")?.cloned().unwrap_or(Value::Null),
        );
        seen.insert("saved".into(), json!(self.saved()?));
        seen.insert(
            "local".into(),
            shared::pget(&cells, "local")?.cloned().unwrap_or(json!("")),
        );
        seen.insert(
            "global".into(),
            shared::pget(&cells, "global")?.cloned().unwrap_or(json!("")),
        );
        Ok(seen)
    }

    fn close(mut self) -> Result<()> {
        shared::close(self.menu.take());
        shared::close(self.page.take());
        match self.port {
            Some(port) => close_browser(port, &mut self.proc)?,
            None => bench::stop(&mut self.proc, &self.profile),
        }
        files::rmtree(&self.profile);
        Ok(())
    }
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, host: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::new(host)?;
    let mut r: Option<Run> = None;
    let done = (|| -> Result<()> {
        let run = r.insert(Run::new(browser, work, &server, host)?);
        let grid = run.grid()?;
        let found = rows_problems(&grid, host)?;
        // `[(x['name'], x['n']) for x in grid.get('rows', []) if not x['type']]`
        let mut pairs: Vec<String> = Vec::new();
        for x in rows_of(&grid)? {
            if !is_type(&x)? {
                pairs.push(shared::tuple(&[py::index_of(&x, "name")?, py::index_of(&x, "n")?]));
            }
        }
        let _ = writeln!(out, "{}  rows: {}", verdict(&found), shared::list(&pairs));
        problems.extend(found);

        let mut step = |run: &mut Run, name: &str, clicks: &[Click], row: &str, reload: bool| -> Result<()> {
            let mut missing = 0;
            for click in clicks {
                if !run.press(*click)? {
                    missing += 1;
                }
                // the menu shows the new state before the next click (a click acts on what is shown)
                py::sleep(1.5);
            }
            let seen = if reload {
                run.reload_and_see(row)?
            } else {
                run.see(row)?
            };
            let seen = Value::Map(seen);
            let mut found = step_problems(name, &seen, host)?;
            if missing > 0 {
                found.push(format!("{name}: {missing} button(s) not found or not enabled"));
            }
            let shown: Map = seen
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter(|(k, _)| *k != "saved")
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let _ = writeln!(out, "{}  {name}: {}", verdict(&found), py::repr(&Value::Map(shown)));
            problems.extend(found);
            Ok(())
        };

        step(
            run,
            "block",
            &[Click::Cell(OTHER_HOST, "*", "local", 1)],
            OTHER_HOST,
            true,
        )?;
        step(run, "save", &[Click::Button("#grid-save")], OTHER_HOST, false)?;
        step(run, "allow", &[Click::Cell(host, "*", "local", 2)], host, true)?;
        step(run, "revert", &[Click::Button("#grid-revert")], host, true)?;
        step(
            run,
            "inherit",
            &[
                Click::Cell(OTHER_HOST, "*", "global", 1),
                Click::Cell(OTHER_HOST, "*", "local", 1),
            ],
            OTHER_HOST,
            false,
        )?;
        step(
            run,
            "cleared",
            &[
                Click::Button("#grid-revert"),
                Click::Cell(OTHER_HOST, "*", "local", 1),
                Click::Button("#grid-save"),
            ],
            OTHER_HOST,
            true,
        )?;

        // a block for now, seen and saved from the settings page
        run.cell(OTHER_HOST, "*", "local", 1)?;
        py::sleep(1.5);
        let devtools = run.port.unwrap_or(0);
        let mut settings = shared::open_ws(devtools, "chrome://adblock/#rules")?;
        let read = (|| -> Result<(Value, Value)> {
            py::sleep(3.0);
            let before = shared::loads_or(&eval(&mut settings, READ_FOR_NOW)?, "{}")?;
            eval(&mut settings, "document.getElementById('save-for-now').click(); 1")?;
            py::sleep(2.0);
            let after = shared::loads_or(&eval(&mut settings, READ_FOR_NOW)?, "{}")?;
            Ok((before, after))
        })();
        settings.close();
        let (before, after) = read?;
        let found = for_now_problems(&before, &run.saved()?, &after)?;
        let _ = writeln!(
            out,
            "{}  for-now: {} then {}",
            verdict(&found),
            py::repr(&before),
            py::repr(&after)
        );
        problems.extend(found);
        Ok(())
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    let closed = r.map_or(Ok(()), Run::close);
    server.shutdown();
    closed?;
    outcome?;
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-grid-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let host = match a.read_lists() {
        Ok(text) => ad_host(&text),
        Err(e) => return shared::crashed(err, &e),
    };
    let Some(host) = host else {
        let _ = writeln!(out, "GRID CHECK: FAILED (EasyList holds no plain host rule)");
        return 1;
    };
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, &host, out) {
        Ok(problems) => shared::finish(out, "GRID", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
