// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/adblock_menulists_check.py: native ad blocking, the filter lists in the blocker's menu, checked end
//! to end and offline (ROADMAP P5.71). The menu of the shield, opened as a tab, switches EasyPrivacy off and on,
//! asks for every list again, and adds a list by its address and removes it, against a local list server. The
//! steps and the command line: [`crate::texts::MENULISTS_DOC`].

use std::io::Write;
use std::path::Path;

use serde_json::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::{bench, py};
use thoron_qa_checks::adblock_update_check::{split_lists, ListServer};

use crate::common::{self, get, items, Steps};
use crate::texts::{MENULISTS_CALL as CALL, MENULISTS_READ as READ};

pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const SETTLE_S: f64 = 2.5;
pub const EXTRA: &str = "extra-menu";
pub const EXTRA_TEXT: &str = "! Title: Thoron menu lists check\n||extra-menu-list.test^\n";

/// The "shown" step: the menu's lists section as READ gives it.
pub fn shown_problems(seen: &Value) -> Vec<String> {
    let rows = items(get(seen, "rows"));
    let mut out = Vec::new();
    if rows.len() < 2 {
        out.push(format!("shown: the menu lists {} lists", rows.len()));
    }
    if rows.iter().any(|r| !py::truthy_of(get(r, "box"))) {
        out.push("shown: a built-in list has no switch".into());
    }
    if rows.iter().any(|r| !py::truthy_of(get(r, "n"))) {
        out.push("shown: a list has no rule count".into());
    }
    let count = get(seen, "count").map(py::str).unwrap_or_default();
    if !count.starts_with('(') {
        out.push(format!(
            "shown: the section says {} about how many are on",
            py::repr_of(get(seen, "count"))
        ));
    }
    out
}

/// The row of the list named `name` ({} when there is none).
pub fn row(seen: &Value, name: &str) -> Value {
    items(get(seen, "rows"))
        .into_iter()
        .find(|r| py::eq_of(get(r, "name"), &json!(name)))
        .unwrap_or_else(|| Value::Object(Map::new()))
}

/// `_eval()`: the value of `expression`; [`Error::Runtime`] with what the page threw.
pub fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    if let Some(details) = get(&reply, "exceptionDetails") {
        let description = get(details, "exception").and_then(|e| get(e, "description"));
        let text = if py::truthy_of(description) {
            description.map(py::str).unwrap_or_default()
        } else {
            get(details, "text")
                .map(py::str)
                .unwrap_or_else(|| "the page threw".into())
        };
        return Err(Error::Runtime(text));
    }
    Ok(common::result_value(&reply))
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
fn enabled_now(menu: &mut WebSocket, id: &str) -> Result<Value> {
    let answer = common::loads_or(&eval(menu, CALL)?, "{}")?;
    let mut found = Value::Null;
    for entry in items(get(&answer, "lists")) {
        if py::eq_of(get(&entry, "id"), &json!(id)) {
            // a later entry of the same id wins, as in a dict
            found = get(&entry, "enabled").cloned().unwrap_or(Value::Null);
        }
    }
    Ok(found)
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
    let shown = json!({"count": get(&seen, "count").cloned().unwrap_or(Value::Null),
                       "rows": items(get(&seen, "rows")).len()});
    steps.report("shown", shown_problems(&seen), &py::repr(&shown));

    let mut found = Vec::new();
    let has_row = py::truthy(&row(&seen, "EasyPrivacy"));
    let mut off_state_line = Value::Null;
    if !has_row {
        found.push("off: EasyPrivacy is not in the menu".to_string());
    } else {
        eval(menu, CLICK)?;
        py::sleep(SETTLE_S + 2.0);
        let off = read(menu)?;
        let off_state = enabled_now(menu, "easyprivacy")?;
        let mine = row(&off, "EasyPrivacy");
        // `is not False`: only False itself passes
        if get(&mine, "on") != Some(&Value::Bool(false)) || off_state != Value::Bool(false) {
            found.push(format!(
                "off: EasyPrivacy is {} in the menu, {} for the blocker",
                py::repr(&mine),
                py::str(&off_state)
            ));
        }
        if !py::eq_of(get(&off, "state"), &json!("EasyPrivacy is switched off.")) {
            found.push(format!("off: the menu says {}", py::repr_of(get(&off, "state"))));
        }
        eval(menu, CLICK)?;
        py::sleep(SETTLE_S + 2.0);
        let on_state = enabled_now(menu, "easyprivacy")?;
        if on_state == Value::Bool(false) {
            found.push("off: EasyPrivacy did not come back on".into());
        }
        off_state_line = get(&off, "state").cloned().unwrap_or(Value::Null);
    }
    steps.report("off", found, &py::repr(&json!([off_state_line])));

    let before = server.list_requests();
    eval(menu, "document.getElementById('lists-update').click(); 1")?;
    let mut state = String::new();
    for _ in 0..40 {
        py::sleep(0.5);
        let value = eval(menu, "document.getElementById('lists-state').textContent")?;
        state = if py::truthy(&value) {
            py::str(&value)
        } else {
            String::new()
        };
        if !state.is_empty() && state != "Updating the lists..." {
            break;
        }
    }
    let asked = server.list_requests() as i64 - before as i64;
    let found = if asked > 0 && state == "Looked for newer lists." {
        Vec::new()
    } else {
        vec![format!(
            "update: {asked} lists were asked for, and the menu says {}",
            thoron_common::python::repr(&state)
        )]
    };
    steps.report("update", found, &py::repr(&json!({"asked": asked, "state": state})));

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
    let mine = row(&added, "Thoron menu lists check");
    let mut found = Vec::new();
    if !py::truthy(&mine) || !py::truthy_of(get(&mine, "remove")) {
        found.push(format!(
            "add: the added list shows as {} (the menu says {})",
            py::repr(&mine),
            py::repr_of(get(&added, "state"))
        ));
    }
    if !py::eq_of(get(&added, "state"), &json!("The list was added and is in use.")) {
        found.push(format!("add: the menu says {}", py::repr_of(get(&added, "state"))));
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
        if py::truthy(&row(&gone, "Thoron menu lists check")) {
            found.push("add: the list is still there after it was removed".into());
        }
    }
    let seen = json!({"added": py::truthy(&mine), "state": get(&added, "state").cloned().unwrap_or(Value::Null)});
    steps.report("add", found, &py::repr(&seen));
    Ok(())
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, lists_file: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("menulists-", work)?;
    let mut report = Steps::new(out);
    let mut lists = split_lists(&common::read_text(lists_file)?);
    match lists.iter_mut().find(|(id, _)| id == EXTRA) {
        Some(slot) => slot.1 = EXTRA_TEXT.to_string(),
        None => lists.push((EXTRA.to_string(), EXTRA_TEXT.to_string())),
    }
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
