// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-theme-check`: native ad blocking, uBlock Origin's theme choice for its pages, checked
//! end to end and offline (ROADMAP P5.59). Its whole description is [`DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval_checked, Options, Steps};

pub const DOC: &str = r#"Native ad blocking, uBlock Origin's theme choice for its pages, checked end to end and offline (ROADMAP P5.59).

"Theme" on chrome://adblock: as the system, light or dark. The settings page and the menu are served with the
choice, so they open in its colours; "as the system" takes the browser theme's own colours (P5.78), so it is
light or dark as the browser is. A light page has dark text and a dark page light text: that is how they are
told apart, whatever the colours. For the two fixed choices the system's light or dark is emulated the other
way round (DevTools); nothing leaves the PC. Steps:

    auto      as the system: both pages are light or dark as the browser itself is
    dark      "Dark" with a light system: both pages are dark, also when opened again
    light     "Light" with a dark system: both pages are light
    kept      the choice is in the settings after the browser starts again

    thoron-qa-adblock-ui adblock-theme-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

/// The pages, in PAGES' order.
pub const PAGES: [(&str, &str); 2] = [
    ("settings", "chrome://adblock/"),
    ("menu", "chrome://adblock-menu.top-chrome/"),
];
pub const LIGHT: &str = "light";
pub const DARK: &str = "dark";
pub const SETTLE_S: f64 = 2.5;
/// The theme the page was served with, the colour of its text, and whether the browser itself is dark.
pub const READ: &str = "JSON.stringify({theme: document.documentElement.getAttribute('data-theme') || '', \
                        text: getComputedStyle(document.body).color, \
                        browserDark: matchMedia('(prefers-color-scheme: dark)').matches})";

fn numbers_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[0-9.]+").expect("the numbers pattern"))
}

/// "dark" for a page whose text has the colour `colour` ("rgb(230, 230, 234)": light text), else "light"; ""
/// when it has no colour to tell.
pub fn kind_of(colour: &str) -> Result<&'static str> {
    let mut numbers = Vec::new();
    for m in numbers_re().find_iter(colour).take(3) {
        let n = thoron_common::python::float(m.as_str())
            .ok_or_else(|| Error::Value(format!("could not convert string to float: '{}'", m.as_str())))?;
        numbers.push(n);
    }
    if numbers.len() < 3 {
        return Ok("");
    }
    if thoron_common::python::max(&numbers).unwrap_or(f64::NEG_INFINITY) <= 1.0 {
        // "color(srgb 0.9 0.9 0.92)"
        numbers = numbers.iter().map(|n| n * 255.0).collect();
    }
    let (red, green, blue) = (numbers[0], numbers[1], numbers[2]);
    Ok(if 0.2126 * red + 0.7152 * green + 0.0722 * blue > 127.0 {
        DARK
    } else {
        LIGHT
    })
}

pub fn colour_problems(step: &str, page: &str, seen: &Value, want: &str, theme: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `kind_of(seen.get("text", ""))`: re.findall refuses what is not a text
    let text = py::text_for_re(shared::pget(seen, "text")?.unwrap_or(&json!("")))?;
    let kind = kind_of(&text)?;
    if kind != want {
        out.push(format!(
            "{step}: the {page} is {}, not {want} ({})",
            if kind.is_empty() { "unknown" } else { kind },
            py::str(seen)
        ));
    }
    let served = shared::pget(seen, "theme")?;
    if !py::eq_of(served, &json!(theme)) {
        out.push(format!(
            "{step}: the {page} was served with the theme {}, not {}",
            py::repr_of(served),
            thoron_common::python::repr(theme)
        ));
    }
    Ok(out)
}

fn page_url(page: &str) -> &'static str {
    PAGES
        .iter()
        .find(|(name, _)| *name == page)
        .map(|(_, url)| *url)
        .unwrap_or("")
}

/// The page as it opens, with the system's `system` ("light" or "dark") emulated ("": as it is).
pub fn look(port: u16, page: &str, system: &str) -> Result<Value> {
    let mut ws = shared::open_ws(port, "about:blank")?;
    let result = (|| -> Result<Value> {
        if !system.is_empty() {
            ws.call(
                "Emulation.setEmulatedMedia",
                json!({"features": [{"name": "prefers-color-scheme", "value": system}]}),
            )?;
        }
        ws.call("Page.navigate", json!({"url": page_url(page)}))?;
        py::sleep(SETTLE_S);
        shared::loads_or(&eval_checked(&mut ws, READ)?, "{}")
    })();
    ws.close();
    result
}

pub fn choose(port: u16, theme: &str) -> Result<Value> {
    let mut ws = shared::open_ws(port, page_url("settings"))?;
    let result = (|| -> Result<Value> {
        py::sleep(SETTLE_S);
        eval_checked(
            &mut ws,
            &format!(
                "(() => {{ const s = document.getElementById('theme'); s.value = {}; \
                 s.dispatchEvent(new Event('change')); return 1; }})()",
                py::dumps(&json!(theme))
            ),
        )?;
        py::sleep(1.5);
        let message = eval_checked(&mut ws, "document.getElementById('message').textContent")?;
        Ok(if py::truthy(&message) { message } else { json!("") })
    })();
    ws.close();
    result
}

/// `{page: look(port, page, system) for page in PAGES}`.
fn look_all(port: u16, system: &str) -> Result<Map> {
    let mut seen = Map::new();
    for (page, _) in PAGES {
        seen.insert(page.into(), look(port, page, system)?);
    }
    Ok(seen)
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let profile = shared::mkdtemp("theme-", work)?;
    let mut proc: Option<Process> = None;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        for start in [1, 2] {
            // the port file of the run before names a port that is closed now
            let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
            let launched = proc.insert(launch(browser, &profile, 9, &["theme-check.test"], true, &[])?);
            let devtools = *port.insert(devtools_port(&profile)?);
            py::sleep(SETTLE_S);
            if start == 2 {
                let seen = look_all(devtools, "light")?;
                let mut found = Vec::new();
                for (page, _) in PAGES {
                    found.extend(colour_problems("kept", page, &seen[page], DARK, "dark")?);
                }
                steps.report("kept", found, &py::str(&Value::Map(seen)));
                break;
            }
            // as the system: the browser theme's own colours, so light or dark as the browser is
            let (mut found, mut seen) = (Vec::new(), Map::new());
            for (page, _) in PAGES {
                let looked = look(devtools, page, "")?;
                let want = if py::truthy_of(shared::pget(&looked, "browserDark")?) {
                    DARK
                } else {
                    LIGHT
                };
                found.extend(colour_problems("auto", page, &looked, want, "")?);
                seen.insert(page.into(), looked);
            }
            steps.report("auto", found, &py::str(&Value::Map(seen)));

            for (step, theme, system, want) in [("light", "light", "dark", LIGHT), ("dark", "dark", "light", DARK)] {
                let message = choose(devtools, theme)?;
                let mut found = if py::eq(&message, &json!("The theme was changed.")) {
                    Vec::new()
                } else {
                    vec![format!("{step}: the page says {}", py::repr(&message))]
                };
                let seen = look_all(devtools, system)?;
                for (page, _) in PAGES {
                    found.extend(colour_problems(step, page, &seen[page], want, theme)?);
                }
                steps.report(step, found, &py::str(&Value::Map(seen)));
            }
            close_browser(devtools, launched)?;
            port = None;
        }
        Ok(())
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            steps.problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    let closed = match (port, proc.as_mut()) {
        (Some(port), Some(proc)) => close_browser(port, proc),
        (None, Some(proc)) => {
            if proc.poll().is_none() {
                bench::stop(proc, &profile);
            }
            Ok(())
        }
        _ => Ok(()),
    };
    if closed.is_ok() {
        files::rmtree(&profile);
    }
    closed?;
    outcome?;
    Ok(steps.problems)
}

/// What `thoron-qa-adblock-ui adblock-theme-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "THEME", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
