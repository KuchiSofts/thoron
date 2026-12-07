// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser glic-check`: Chromium's Gemini plumbing is not loaded or shown, checked offline (ROADMAP S.16).

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::error::{Error, Result};
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser glic-check`.
pub const DOC: &str = r#"Chromium's Gemini plumbing is not loaded or shown, checked offline (ROADMAP S.16).

Chromium 158 puts its internal "Gemini in Chrome" component extension into every profile it opens and shows a
Google AI page in Settings. Thoron does not offer that feature, so its main switch is off: nothing of it is
loaded or shown, and that one switch brings it back for whoever wants it. No outside name can be resolved here,
so nothing leaves the PC. Steps:

    component  a new profile's extensions (the browser's own included) hold no Gemini component
    settings   the side menu of Settings has no AI entry, and Thoron's own entries are still there
    switch     with the feature's main switch on (`--enable-features=Glic`) the component is back: the switch
               is what was checked

    thoron-qa-browser glic-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const WORDS: [&str; 2] = ["gemini", "glic"];
pub const READ_MENU: &str = r#"(() => {
  const find = (root, sel) => { const hit = root.querySelector(sel); if (hit) return hit;
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) { const deep = find(el.shadowRoot, sel); if (deep) return deep; } }
    return null; };
  const menu = find(document, 'settings-menu');
  if (!menu || !menu.shadowRoot) return '[]';
  return JSON.stringify(Array.from(menu.shadowRoot.querySelectorAll('a'), (a) => ({id: a.id,
    href: a.getAttribute('href') || '', shown: !a.hidden && getComputedStyle(a).display !== 'none'}))); })()"#;

fn name_of(e: &Value) -> String {
    e.get("name").map_or(String::new(), py::str)
}

/// The names of the extensions that are part of the Gemini plumbing.
pub fn named(extensions: &[Value]) -> Vec<String> {
    extensions
        .iter()
        .map(name_of)
        .filter(|name| {
            let lower = name.to_lowercase();
            WORDS.iter().any(|w| lower.contains(w))
        })
        .collect()
}

fn texts(items: &[String]) -> String {
    thoron_common::python::list(items)
}

pub fn component_problems(extensions: &[Value]) -> Vec<String> {
    if extensions.is_empty() {
        return vec!["component: the browser's list of extensions could not be read".into()];
    }
    let found = named(extensions);
    if found.is_empty() {
        Vec::new()
    } else {
        vec![format!("component: a new profile holds {}", texts(&found))]
    }
}

pub fn settings_problems(menu: &[Value]) -> Result<Vec<String>> {
    let shown: Vec<&Value> = menu.iter().filter(|m| py::truthy_of(m.get("shown"))).collect();
    let mut out = Vec::new();
    if shown.len() < 5 {
        out.push(format!(
            "settings: the side menu could not be read ({} entries)",
            shown.len()
        ));
    }
    let mut ai = Vec::new();
    for m in &shown {
        if py::eq_of(m.get("id"), &json!("ai")) || py::eq_of(m.get("href"), &json!("/ai")) {
            ai.push(m.get("id").cloned().ok_or_else(|| Error::key("id"))?);
        }
    }
    if !ai.is_empty() {
        out.push("settings: the side menu offers a Google AI page".into());
    }
    if !shown.is_empty()
        && !shown
            .iter()
            .any(|m| py::eq_of(m.get("id"), &json!("thoronAdblockLink")))
    {
        out.push("settings: Thoron adblock's entry is gone from the side menu".into());
    }
    Ok(out)
}

pub fn switch_problems(extensions: &[Value]) -> Vec<String> {
    if named(extensions).is_empty() {
        vec!["switch: with the main switch on the component is not there, so the first step proves nothing".into()]
    } else {
        Vec::new()
    }
}

fn list_of(value: Value) -> Result<Vec<Value>> {
    value
        .try_list()
        .map_err(|other| Error::Value(format!("not a list: {}", py::repr(&other))))
}

/// A new profile's extensions (from chrome://extensions-internals) and, with `menu`, the entries of Settings' side
/// menu.
fn look(browser: &Path, work: &Path, switches: &[&str], menu: bool) -> Result<(Vec<Value>, Vec<Value>)> {
    let profile = files::mkdtemp("glic-", work)?;
    let mut args = vec![
        util::text(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", util::text(&profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
    ];
    args.extend(switches.iter().map(|s| s.to_string()));
    args.extend([
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    let mut proc = util::start(&args)?;
    let mut port = None;
    let looked = (|| -> Result<(Vec<Value>, Vec<Value>)> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let mut ws = util::open_tab(found, "chrome://extensions-internals/")?;
        let read = (|| -> Result<Value> {
            py::sleep(4.0);
            let reply = util::evaluate(&mut ws, "document.body.innerText")?;
            util::value_or_empty(&reply)
        })();
        ws.close();
        // `json.loads(text[text.index("["):]) if "[" in text else []`, on what the page gave
        let text = read?;
        let extensions = if py::in_of("[", &text)? {
            match &text {
                Value::Str(s) => {
                    let s = s.to_string_lossy();
                    list_of(py::loads(&s[s.find('[').unwrap_or(0)..])?)?
                }
                Value::List(items) => {
                    let at = items
                        .iter()
                        .position(|i| py::eq(i, &Value::Str("[".into())))
                        .unwrap_or(0);
                    list_of(py::loads_of(&Value::List(items[at..].to_vec()))?)?
                }
                other => {
                    return Err(thoron_qa::error::Error::Attribute(format!(
                        "'{}' object has no attribute 'index'",
                        other.type_name()
                    )))
                }
            }
        } else {
            Vec::new()
        };
        let mut entries = Vec::new();
        if menu {
            let mut ws = util::open_tab(found, "chrome://settings/")?;
            let read = (|| -> Result<Value> {
                py::sleep(5.0);
                let reply = util::evaluate(&mut ws, READ_MENU)?;
                // `json.loads(ws.call(...)["result"].get("value") or "[]")`
                let result = py::index_of(&reply, "result")?;
                util::loads_or(py::get_of(result, "value")?.unwrap_or(&Value::Null), "[]")
            })();
            ws.close();
            entries = list_of(read?)?;
        }
        Ok((extensions, entries))
    })();
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    looked
}

fn names_repr(extensions: &[Value]) -> String {
    let names: Vec<Value> = extensions
        .iter()
        .map(|e| e.get("name").cloned().unwrap_or(Value::Null))
        .collect();
    py::repr(&Value::List(names))
}

/// The check; its problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut step = |name: &str, found: Vec<String>, detail: String| {
        let _ = writeln!(
            out,
            "{}  {name}: {detail}",
            if found.is_empty() { "PASS" } else { "FAIL" }
        );
        problems.extend(found);
    };
    let ran = (|| -> Result<()> {
        let (extensions, menu) = look(browser, work, &[], true)?;
        step("component", component_problems(&extensions), names_repr(&extensions));
        let mut shown = Vec::new();
        for m in menu.iter().filter(|m| py::truthy_of(m.get("shown"))) {
            shown.push(m.get("id").cloned().ok_or_else(|| Error::key("id"))?);
        }
        step("settings", settings_problems(&menu)?, py::repr(&Value::List(shown)));
        let (extensions, _) = look(browser, work, &["--enable-features=Glic"], false)?;
        step("switch", switch_problems(&extensions), names_repr(&extensions));
        Ok(())
    })();
    match ran {
        Err(e) if util::caught(&e) => problems.push(format!("the run failed: {e}")),
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    Ok(problems)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let problems = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&thoron_common::paths::resolve(&a.browser), &a.work, out))
    {
        Ok(problems) => problems,
        Err(e) => return util::complain(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "GEMINI CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "GEMINI CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
