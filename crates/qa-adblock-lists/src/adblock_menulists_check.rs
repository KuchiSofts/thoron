// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-menulists-check`: native ad blocking, the filter lists in the blocker's menu,
//! checked end to end and offline (ROADMAP P5.71). The menu of the shield, opened as a tab, switches EasyPrivacy off
//! and on, asks for every list again, and adds a list by its address and removes it, against a local list server. The
//! steps and the command line: [`crate::texts::MENULISTS_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_update_check::{split_lists, ListServer};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{bench, py};

use crate::common::{self, Steps};
use crate::texts::{MENULISTS_CALL as CALL, MENULISTS_READ as READ};

pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 2.5;
pub const EXTRA: &str = "extra-menu";
pub const EXTRA_TEXT: &str = "! Title: Thoron menu lists check\n||extra-menu-list.test^\n";

/// The "shown" step: the menu's lists section as READ gives it.
/// `seen.get("rows") or []`, iterated as Python iterates it.
fn rows_of(seen: &Value) -> Result<Value> {
    Ok(py::or_else(
        common::pget(seen, "rows")?.cloned().unwrap_or(Value::Null),
        json!([]),
    ))
}

/// `any(not r.get(key) for r in rows)`: AttributeError for a row that is not a dict, up to the first that answers.
fn any_without(rows: &[Value], key: &str) -> Result<bool> {
    for r in rows {
        if !py::truthy_of(common::pget(r, key)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub fn shown_problems(seen: &Value) -> Result<Vec<String>> {
    let rows = rows_of(seen)?;
    let mut out = Vec::new();
    let n = py::len_of(&rows)?;
    if n < 2 {
        out.push(format!("shown: the menu lists {n} lists"));
    }
    let rows = py::iter_of(&rows)?;
    if any_without(&rows, "box")? {
        out.push("shown: a built-in list has no switch".into());
    }
    if any_without(&rows, "n")? {
        out.push("shown: a list has no rule count".into());
    }
    // `str(seen.get("count", "")).startswith("(")`
    let count = common::pget(seen, "count")?;
    if !count.map_or(String::new(), py::str).starts_with('(') {
        out.push(format!(
            "shown: the section says {} about how many are on",
            py::repr_of(count)
        ));
    }
    Ok(out)
}

/// The row of the list named `name` ({} when there is none):
/// `next((r for r in seen.get("rows") or [] if r.get("name") == name), {})`.
pub fn row(seen: &Value, name: &str) -> Result<Value> {
    for r in py::iter_of(&rows_of(seen)?)? {
        if py::eq_of(common::pget(&r, "name")?, &json!(name)) {
            return Ok(r);
        }
    }
    Ok(Value::Map(Map::new()))
}

/// `_eval()`: the value of `expression`; [`Error::Runtime`] with what the page threw.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    if py::in_of("exceptionDetails", &reply)? {
        let details = common::item(&reply, "exceptionDetails")?;
        // `details.get("exception", {}).get("description") or details.get("text", "the page threw")`
        let empty = Value::Map(Map::new());
        let exception = common::pget(details, "exception")?.unwrap_or(&empty);
        let description = common::pget(exception, "description")?;
        let text = if py::truthy_of(description) {
            description.map(py::str).unwrap_or_default()
        } else {
            common::pget(details, "text")?
                .map(py::str)
                .unwrap_or_else(|| "the page threw".into())
        };
        return Err(Error::Runtime(text));
    }
    common::result_value(&reply)
}

/// The command line the browser starts with, its lists from the local server on `port`.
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
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

fn read(menu: &mut WebSocket) -> Result<Value> {
    common::loads_or(&eval(menu, READ)?, "{}")
}

/// `lists_now().get(id, {}).get("enabled")`: whether the blocker has list `id` on.
/// `lists_now()` is `{e.get("id"): e for e in (json.loads(_eval(menu, CALL) or "{}").get("lists") or [])}`.
fn enabled_now(menu: &mut WebSocket, id: &str) -> Result<Value> {
    let answer = common::loads_or(&eval(menu, CALL)?, "{}")?;
    let lists = py::or_else(
        common::pget(&answer, "lists")?.cloned().unwrap_or(Value::Null),
        json!([]),
    );
    let mut found: Option<Value> = None;
    for entry in py::iter_of(&lists)? {
        let key = py::hashable(common::pget(&entry, "id")?.unwrap_or(&Value::Null))?.clone();
        if py::eq(&key, &json!(id)) {
            // a later entry of the same id wins, as in a dict
            found = Some(entry);
        }
    }
    match found {
        Some(entry) => Ok(common::pget(&entry, "enabled")?.cloned().unwrap_or(Value::Null)),
        None => Ok(Value::Null),
    }
}

const CLICK: &str = "(() => { const r = Array.from(document.querySelectorAll('#lists .list')).find((r) => \
                     r.querySelector('label span').textContent === 'EasyPrivacy'); \
                     r.querySelector('input').click(); return 1; })()";

fn menu_steps(menu: &mut WebSocket, server: &ListServer, steps: &mut Steps) -> Result<()> {
    py::sleep(SETTLE_S);
    eval(
        menu,
        "(() => { const box = document.getElementById('lists-box'); box.open = true; return 1; })()",
    )?;
    py::sleep(SETTLE_S);
    let seen = read(menu)?;
    let found = shown_problems(&seen)?;
    let shown = json!({"count": common::pget(&seen, "count")?.cloned().unwrap_or(Value::Null),
                       "rows": py::len_of(&rows_of(&seen)?)?});
    steps.report("shown", found, &py::str(&shown));

    let mut found = Vec::new();
    let has_row = py::truthy(&row(&seen, "EasyPrivacy")?);
    let mut off_state_line = Value::Null;
    if !has_row {
        found.push("off: EasyPrivacy is not in the menu".to_string());
    } else {
        eval(menu, CLICK)?;
        py::sleep(SETTLE_S + 2.0);
        let off = read(menu)?;
        let off_state = enabled_now(menu, "easyprivacy")?;
        // `is not False`: only False itself passes
        if !matches!(
            common::pget(&row(&off, "EasyPrivacy")?, "on")?,
            Some(Value::Bool(false))
        ) || !matches!(off_state, Value::Bool(false))
        {
            found.push(format!(
                "off: EasyPrivacy is {} in the menu, {} for the blocker",
                py::str(&row(&off, "EasyPrivacy")?),
                py::str(&off_state)
            ));
        }
        if !py::eq_of(common::pget(&off, "state")?, &json!("EasyPrivacy is switched off.")) {
            found.push(format!(
                "off: the menu says {}",
                py::repr_of(common::pget(&off, "state")?)
            ));
        }
        eval(menu, CLICK)?;
        py::sleep(SETTLE_S + 2.0);
        let on_state = enabled_now(menu, "easyprivacy")?;
        if matches!(on_state, Value::Bool(false)) {
            found.push("off: EasyPrivacy did not come back on".into());
        }
        off_state_line = common::pget(&off, "state")?.cloned().unwrap_or(Value::Null);
    }
    // `[off.get("state") if row(seen, "EasyPrivacy") else None]`
    if !py::truthy(&row(&seen, "EasyPrivacy")?) {
        off_state_line = Value::Null;
    }
    steps.report("off", found, &py::str(&json!([off_state_line])));

    let before = server.state().list_requests;
    eval(menu, "document.getElementById('lists-update').click(); 1")?;
    // `state = _eval(...) or ""`: what the page gave, as it gave it
    let mut state = json!("");
    for _ in 0..40 {
        py::sleep(0.5);
        state = py::or_else(
            eval(menu, "document.getElementById('lists-state').textContent")?,
            json!(""),
        );
        if py::truthy(&state) && !py::eq(&state, &json!("Updating the lists...")) {
            break;
        }
    }
    let asked = server.state().list_requests as i64 - before as i64;
    let found = if asked > 0 && py::eq(&state, &json!("Looked for newer lists.")) {
        Vec::new()
    } else {
        vec![format!(
            "update: {asked} lists were asked for, and the menu says {}",
            py::repr(&state)
        )]
    };
    steps.report("update", found, &py::str(&json!({"asked": asked, "state": state})));

    let url = format!("http://127.0.0.1:{}/lists/{EXTRA}.txt", server.port);
    eval(
        menu,
        &format!(
            "(() => {{ document.getElementById('list-url').value = {}; document.querySelector('#list-add \
             button').click(); return 1; }})()",
            py::dumps(&json!(url))
        ),
    )?;
    py::sleep(SETTLE_S + 3.0);
    let added = read(menu)?;
    let mine = row(&added, "Thoron menu lists check")?;
    let mut found = Vec::new();
    if !py::truthy(&mine) || !py::truthy_of(common::pget(&mine, "remove")?) {
        found.push(format!(
            "add: the added list shows as {} (the menu says {})",
            py::str(&mine),
            py::repr_of(common::pget(&added, "state")?)
        ));
    }
    if !py::eq_of(
        common::pget(&added, "state")?,
        &json!("The list was added and is in use."),
    ) {
        found.push(format!(
            "add: the menu says {}",
            py::repr_of(common::pget(&added, "state")?)
        ));
    }
    if py::truthy(&mine) {
        eval(
            menu,
            "(() => { const r = Array.from(document.querySelectorAll('#lists .list')).find((r) => \
             r.querySelector('label span').textContent === 'Thoron menu lists check'); \
             r.querySelector('.remove').click(); return 1; })()",
        )?;
        py::sleep(SETTLE_S + 2.0);
        let gone = read(menu)?;
        if py::truthy(&row(&gone, "Thoron menu lists check")?) {
            found.push("add: the list is still there after it was removed".into());
        }
    }
    let seen =
        json!({"added": py::truthy(&mine), "state": common::pget(&added, "state")?.cloned().unwrap_or(Value::Null)});
    steps.report("add", found, &py::str(&seen));
    Ok(())
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, lists_file: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("menulists-", work)?;
    let mut report = Steps::new(out);
    let mut lists = split_lists(&common::read_text(lists_file)?);
    lists.insert(EXTRA.to_string(), EXTRA_TEXT.to_string());
    let server = ListServer::start(lists)?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, server.port), false)?;
    let mut port = None;
    let result = (|| -> Result<()> {
        let p = devtools_port(&profile)?;
        port = Some(p);
        let page = common::connect(p, &format!("http://127.0.0.1:{}/test.html", server.port))?;
        py::sleep(SETTLE_S);
        let mut menu = match common::connect(p, MENU_URL) {
            Ok(menu) => menu,
            Err(e) => {
                page.close();
                return Err(e);
            }
        };
        let result = menu_steps(&mut menu, &server, &mut report);
        menu.close();
        page.close();
        result
    })();
    match result {
        Err(e) if common::caught(&e) => report.problems.push(format!("the run failed: {e}")),
        Err(e) => {
            common::close_run(port, &mut proc, &profile)?;
            return Err(e);
        }
        Ok(()) => {}
    }
    common::close_run(port, &mut proc, &profile)?;
    drop(server);
    Ok(report.problems)
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, lists: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    let lists = match lists {
        Some(lists) => lists.to_path_buf(),
        None => browser
            .parent()
            .unwrap_or(Path::new(""))
            .join("thoron_adblock_lists.txt"),
    };
    match run(&thoron_common::paths::resolve(browser), work, &lists, out) {
        Ok(problems) => common::finish(out, &problems, "MENU LISTS CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
