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

/// `e.get("name", "")`.
fn name_of(e: &Value) -> Result<Value> {
    Ok(py::get_of(e, "name")?.cloned().unwrap_or_else(|| json!("")))
}

/// The names of the extensions that are part of the Gemini plumbing:
/// `[e.get("name", "") for e in extensions if any(w in e.get("name", "").lower() for w in WORDS)]`.
pub fn named(extensions: &Value) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for e in py::iter_of(extensions)? {
        let lower = py::text_for(&name_of(&e)?, "lower")?.to_lowercase();
        if WORDS.iter().any(|w| lower.contains(w)) {
            out.push(name_of(&e)?);
        }
    }
    Ok(out)
}

pub fn component_problems(extensions: &Value) -> Result<Vec<String>> {
    if !py::truthy(extensions) {
        return Ok(vec![
            "component: the browser's list of extensions could not be read".into()
        ]);
    }
    let found = named(extensions)?;
    Ok(if found.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "component: a new profile holds {}",
            py::str(&Value::List(found))
        )]
    })
}

/// `[m for m in menu if m.get("shown")]`.
fn shown_of(menu: &Value) -> Result<Vec<Value>> {
    let mut shown = Vec::new();
    for m in py::iter_of(menu)? {
        if py::truthy_of(py::get_of(&m, "shown")?) {
            shown.push(m);
        }
    }
    Ok(shown)
}

pub fn settings_problems(menu: &Value) -> Result<Vec<String>> {
    let shown = shown_of(menu)?;
    let mut out = Vec::new();
    if shown.len() < 5 {
        out.push(format!(
            "settings: the side menu could not be read ({} entries)",
            shown.len()
        ));
    }
    // `[m["id"] for m in shown if m.get("id") == "ai" or m.get("href") == "/ai"]`
    let mut ai = Vec::new();
    for m in &shown {
        if py::eq_of(py::get_of(m, "id")?, &json!("ai")) || py::eq_of(py::get_of(m, "href")?, &json!("/ai")) {
            ai.push(py::index_of(m, "id")?.clone());
        }
    }
    if !ai.is_empty() {
        out.push("settings: the side menu offers a Google AI page".into());
    }
    if !shown.is_empty() {
        let mut any = false;
        for m in &shown {
            if py::eq_of(py::get_of(m, "id")?, &json!("thoronAdblockLink")) {
                any = true;
                break;
            }
        }
        if !any {
            out.push("settings: Thoron adblock's entry is gone from the side menu".into());
        }
    }
    Ok(out)
}

pub fn switch_problems(extensions: &Value) -> Result<Vec<String>> {
    Ok(if named(extensions)?.is_empty() {
        vec!["switch: with the main switch on the component is not there, so the first step proves nothing".into()]
    } else {
        Vec::new()
    })
}

/// A new profile's extensions (from chrome://extensions-internals) and, with `menu`, the entries of Settings' side
/// menu.
fn look(browser: &Path, work: &Path, switches: &[&str], menu: bool) -> Result<(Value, Value)> {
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
    let looked = (|| -> Result<(Value, Value)> {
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
                    py::loads(&s[s.find('[').unwrap_or(0)..])?
                }
                Value::List(items) => {
                    let at = items
                        .iter()
                        .position(|i| py::eq(i, &Value::Str("[".into())))
                        .unwrap_or(0);
                    py::loads_of(&Value::List(items[at..].to_vec()))?
                }
                other => {
                    return Err(thoron_qa::error::Error::Attribute(format!(
                        "'{}' object has no attribute 'index'",
                        other.type_name()
                    )))
                }
            }
        } else {
            json!([])
        };
        let mut entries = json!([]);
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
            entries = read?;
        }
        Ok((extensions, entries))
    })();
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    looked
}

/// `[e.get("name") for e in extensions]`.
fn names_text(extensions: &Value) -> Result<String> {
    let mut names = Vec::new();
    for e in py::iter_of(extensions)? {
        names.push(py::get_of(&e, "name")?.cloned().unwrap_or(Value::Null));
    }
    Ok(py::str(&Value::List(names)))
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
        let found = component_problems(&extensions)?;
        step("component", found, names_text(&extensions)?);
        let found = settings_problems(&menu)?;
        // `[m["id"] for m in menu if m.get("shown")]`
        let mut shown = Vec::new();
        for m in shown_of(&menu)? {
            shown.push(py::index_of(&m, "id")?.clone());
        }
        step("settings", found, py::str(&Value::List(shown)));
        let (extensions, _) = look(browser, work, &["--enable-features=Glic"], false)?;
        let found = switch_problems(&extensions)?;
        step("switch", found, names_text(&extensions)?);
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
