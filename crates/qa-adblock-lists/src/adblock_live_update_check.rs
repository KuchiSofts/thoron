// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-live-update-check`: native ad blocking, filter list updates from the real list
//! servers (ROADMAP P5.70). ONLINE, unlike the other checks: run it on purpose. A throwaway profile asks for "Update
//! now" on chrome://adblock, as a person does; then, in the menu of the shield, EasyPrivacy is switched off and on, and
//! a real list of the catalog is added by its address and removed again. The steps and the command line:
//! [`crate::texts::LIVE_UPDATE_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::{bench, py};

use crate::common::{self, get, items, Steps};
use crate::texts::LIVE_UPDATE_MENU_ROWS as MENU_ROWS;

pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
/// A list of the settings page's catalog ("More lists"), small and from uBlock Origin's own site.
pub const ADDED_LIST: &str = "https://ublockorigin.github.io/uAssets/filters/lan-block.txt";
pub const SETTLE_S: f64 = 3.0;
pub const TAKEN: [&str; 2] = ["updated", "unchanged"];
pub const MIN_RULES_EACH: i64 = 100;
pub const MIN_RULES_ALL: i64 = 100_000;

fn used(lists: &[Value]) -> Vec<&Value> {
    lists.iter().filter(|e| py::truthy_of(get(e, "enabled"))).collect()
}

/// The "update" step: "Update now" answered `answer` ("" when all went well), the lists as the page has them.
pub fn update_problems(answer: &Value, lists: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    if !matches!(answer, Value::Str(s) if s.is_empty()) {
        out.push(format!("update: \"Update now\" answered {}", py::repr(answer)));
    }
    let used = used(lists);
    if used.is_empty() {
        out.push("update: no list is in use".into());
    }
    for entry in used {
        let note = get(entry, "note");
        if !note.is_some_and(|n| TAKEN.iter().any(|t| py::eq(n, &json!(t)))) {
            out.push(format!(
                "update: {} was not taken in: {}",
                py::str_of(get(entry, "id")),
                py::repr_of(note)
            ));
        }
    }
    out
}

/// The "rules" step: each list in use holds a plausible number of rules, all together more than 100,000.
pub fn rules_problems(lists: &[Value]) -> Vec<String> {
    let used = used(lists);
    let mut out = Vec::new();
    let mut total = 0;
    for e in &used {
        match get(e, "rules").and_then(common::int_of) {
            Some(n) if n >= MIN_RULES_EACH => total += n,
            Some(n) => {
                total += n;
                out.push(format!(
                    "rules: {} holds only {} rules",
                    py::str_of(get(e, "id")),
                    py::str_of(get(e, "rules"))
                ));
            }
            None => out.push(format!(
                "rules: {} holds only {} rules",
                py::str_of(get(e, "id")),
                py::str_of(get(e, "rules"))
            )),
        }
    }
    if total < MIN_RULES_ALL {
        out.push(format!("rules: the lists hold {total} rules together"));
    }
    out
}

/// The "switch" step: the menu's state line once EasyPrivacy was switched off there, and whether the blocker had
/// it on then (`off`) and once switched on again (`on`).
pub fn switch_problems(menu: &Value, off: &Value, on: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let state = get(menu, "state");
    if !py::eq_of(state, &json!("EasyPrivacy is switched off.")) {
        out.push(format!("switch: the menu says {}", py::repr_of(state)));
    }
    if !matches!(off, Value::Bool(false)) {
        out.push(format!(
            "switch: switched off in the menu, EasyPrivacy is {} for the blocker",
            py::repr(off)
        ));
    }
    if !matches!(on, Value::Bool(true)) {
        out.push(format!(
            "switch: switched on again, EasyPrivacy is {} for the blocker",
            py::repr(on)
        ));
    }
    out
}

/// The "add" step: the menu's state line once the list was added, the rows that came with it, and whether it was
/// gone once removed (None: it was never removed).
pub fn add_problems(state: &Value, new: &[Value], gone: Option<bool>) -> Vec<String> {
    let mut out = Vec::new();
    if !py::eq(state, &json!("The list was added and is in use.")) {
        out.push(format!("add: the menu says {}", py::repr(state)));
    }
    if new.len() != 1 || !py::truthy_of(get(&new[0], "remove")) {
        out.push(format!(
            "add: the menu shows {} as the new list",
            py::repr(&Value::List(new.to_vec()))
        ));
    }
    if gone != Some(true) {
        out.push("add: the list is still there after it was removed".into());
    }
    out
}

fn eval_await(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"awaitPromise": true, "returnByValue": true, "expression": expression}),
    )?;
    Ok(common::result_value(&reply))
}

/// The settings page's `sendWithPromise(name)`, its answer read as JSON.
fn call(ws: &mut WebSocket, name: &str) -> Result<Value> {
    let expression = format!(
        "(async () => {{ const {{sendWithPromise}} = await import('chrome://resources/js/cr.js'); return \
         JSON.stringify(await sendWithPromise({})); }})()",
        py::dumps(&json!(name))
    );
    common::loads_or(&eval_await(ws, &expression)?, "null")
}

/// `(call("getState") or {}).get("lists", [])`.
fn state_lists(ws: &mut WebSocket) -> Result<Vec<Value>> {
    let state = call(ws, "getState")?;
    Ok(if py::truthy(&state) {
        items(get(&state, "lists"))
    } else {
        Vec::new()
    })
}

fn rows(menu: &mut WebSocket) -> Result<Value> {
    common::loads_or(&eval_await(menu, MENU_ROWS)?, "{}")
}

fn enabled(ws: &mut WebSocket, list_id: &str) -> Result<Value> {
    Ok(state_lists(ws)?
        .iter()
        .find(|e| py::eq_of(get(e, "id"), &json!(list_id)))
        .map(|e| get(e, "enabled").cloned().unwrap_or(Value::Null))
        .unwrap_or(Value::Null))
}

const TOGGLE: &str = "(() => { const r = Array.from(document.querySelectorAll('#lists .list')).find((r) => \
                      r.querySelector('label span').textContent === 'EasyPrivacy'); \
                      r.querySelector('input').click(); return 1; })()";

fn steps(port: u16, steps: &mut Steps) -> Result<()> {
    let mut ws = common::connect(port, SETTINGS_URL)?;
    let result = (|| -> Result<()> {
        py::sleep(SETTLE_S);
        let start = now();
        let answer = call(&mut ws, "updateNow")?;
        let took = (now() - start).round_ties_even() as i64;
        let lists = state_lists(&mut ws)?;
        let mut used = Map::new();
        let mut rules = Map::new();
        for e in lists.iter().filter(|e| py::truthy_of(get(e, "enabled"))) {
            let id = get(e, "id").cloned().unwrap_or(Value::Null);
            common::insert(&mut used, &id, get(e, "note").cloned().unwrap_or(Value::Null));
            common::insert(&mut rules, &id, get(e, "rules").cloned().unwrap_or(Value::Null));
        }
        let seen = json!({"seconds": took, "lists": used});
        steps.report("update", update_problems(&answer, &lists), &py::repr(&seen));
        steps.report("rules", rules_problems(&lists), &py::repr(&Value::Map(rules)));

        // the menu, opened as a tab (it works on the tab before it), with its lists shown
        let mut menu = common::connect(port, MENU_URL)?;
        let result = menu_steps(&mut ws, &mut menu, steps);
        menu.close();
        result
    })();
    ws.close();
    result
}

fn menu_steps(ws: &mut WebSocket, menu: &mut WebSocket, steps: &mut Steps) -> Result<()> {
    py::sleep(SETTLE_S);
    eval_await(
        menu,
        "(() => { document.getElementById('lists-box').open = true; return 1; })()",
    )?;
    py::sleep(SETTLE_S);
    eval_await(menu, TOGGLE)?;
    py::sleep(SETTLE_S + 3.0);
    let off = rows(menu)?;
    let off_state = enabled(ws, "easyprivacy")?;
    eval_await(menu, TOGGLE)?;
    py::sleep(SETTLE_S + 3.0);
    let on_state = enabled(ws, "easyprivacy")?;
    let seen = json!({"menu": get(&off, "state").cloned().unwrap_or(Value::Null), "off": off_state,
                      "on again": on_state});
    steps.report("switch", switch_problems(&off, &off_state, &on_state), &py::repr(&seen));

    let before: Vec<Value> = items(get(&rows(menu)?, "rows"))
        .iter()
        .map(|r| get(r, "name").cloned().unwrap_or(Value::Null))
        .collect();
    eval_await(
        menu,
        &format!(
            "(() => {{ document.getElementById('list-url').value = {}; document.querySelector('#list-add \
             button').click(); return 1; }})()",
            py::dumps(&json!(ADDED_LIST))
        ),
    )?;
    for _ in 0..60 {
        py::sleep(0.5);
        let added = rows(menu)?;
        let state = get(&added, "state");
        if py::truthy_of(state) && !py::eq_of(state, &json!("Updating the lists...")) {
            break;
        }
    }
    py::sleep(1.0);
    let added = rows(menu)?;
    let new: Vec<Value> = items(get(&added, "rows"))
        .into_iter()
        .filter(|r| !py::contains(&before, get(r, "name").unwrap_or(&Value::Null)))
        .collect();
    let mut gone = None;
    if !new.is_empty() && py::truthy_of(get(&new[0], "remove")) {
        let name = get(&new[0], "name")
            .cloned()
            .ok_or_else(|| thoron_qa::Error::key("name"))?;
        eval_await(
            menu,
            &format!(
                "(() => {{ const r = Array.from(document.querySelectorAll('#lists .list')).find((r) => \
                 r.querySelector('label span').textContent === {}); r.querySelector('.remove').click(); return \
                 1; }})()",
                py::dumps(&name)
            ),
        )?;
        py::sleep(SETTLE_S + 2.0);
        gone = Some(
            !items(get(&rows(menu)?, "rows"))
                .iter()
                .any(|r| py::eq_of(get(r, "name"), &name)),
        );
    }
    let state = get(&added, "state").cloned().unwrap_or(Value::Null);
    let names: Vec<Value> = new
        .iter()
        .map(|r| get(r, "name").cloned().unwrap_or(Value::Null))
        .collect();
    let seen = json!({"state": state, "added": names, "removed": gone});
    steps.report("add", add_problems(&state, &new, gone), &py::repr(&seen));
    Ok(())
}

/// `time.time()`.
fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// The command line the browser starts with.
pub fn launch_command(browser: &Path, profile: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-sync".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("live-update-", work)?;
    let mut report = Steps::new(out);
    let mut proc = bench::spawn(&launch_command(browser, &profile), false)?;
    let mut port = None;
    let result = (|| -> Result<()> {
        let p = devtools_port(&profile)?;
        port = Some(p);
        steps(p, &mut report)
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
    Ok(report.problems)
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => common::finish(out, &problems, "LIVE UPDATE CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
