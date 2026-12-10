// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-strings-check`: Thoron adblock's words in the browser's own pages, in the languages
//! Thoron is translated into, checked offline (ROADMAP P5.16). Its whole description is [`DOC`].
//!
//! The pages' words are printed as UTF-8, whatever the console (Python escaped what the console's code page
//! could not show).

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::error::Result;
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, verdict, Options};

pub const DOC: &str = r#"Thoron adblock's words in the browser's own pages, in the languages Thoron is translated into, checked
offline (ROADMAP P5.16).

While the built-in blocker is on, the browser's setting for ads is its switch: Settings call it "Ads and
trackers" and say what it does. These strings are translated into es, fr, de, pt-BR, pt-PT and ru; a
translation whose id does not match its text is silently left out and the English shows. For each language
the browser is started in that language and Settings' page of the setting is read. Steps, one per language:

    <lang>    the page's heading and its description are the translations, not the English

    thoron-qa-adblock-ui adblock-strings-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const PAGE: &str = "chrome://settings/content/ads";
pub const ENGLISH: [&str; 2] = ["Ads and trackers", "Ads and many trackers are blocked before they load"];
/// Per language: the start of the heading and of the description, as translated.
pub const WANT: [(&str, [&str; 2]); 6] = [
    (
        "es",
        [
            "Anuncios y rastreadores",
            "Los anuncios y muchos rastreadores se bloquean",
        ],
    ),
    (
        "fr",
        [
            "Annonces et traqueurs",
            "Les annonces et de nombreux traqueurs sont bloqués",
        ],
    ),
    (
        "de",
        ["Werbung und Tracker", "Werbung und viele Tracker werden blockiert"],
    ),
    (
        "pt-BR",
        [
            "Anúncios e rastreadores",
            "Anúncios e muitos rastreadores são bloqueados",
        ],
    ),
    (
        "pt-PT",
        [
            "Anúncios e rastreadores",
            "Os anúncios e muitos rastreadores são bloqueados",
        ],
    ),
    ("ru", ["Реклама и трекеры", "Реклама и многие трекеры блокируются"]),
];
/// Every text of the page, through its shadow roots.
pub const TEXT: &str = r#"(() => {
  const parts = [];
  const walk = (root) => {
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) walk(el.shadowRoot);
      for (const node of el.childNodes) {
        if (node.nodeType === Node.TEXT_NODE && node.textContent.trim()) parts.push(node.textContent.trim());
      }
    }
  };
  walk(document);
  return parts.join('\n');
})()"#;

pub fn language_problems(lang: &str, text: &Value) -> Result<Vec<String>> {
    let want = WANT
        .iter()
        .find(|(l, _)| *l == lang)
        .map(|(_, words)| words.to_vec())
        .unwrap_or_default();
    // `want not in text`, `english in text`: Python's in on what the page gave
    let mut out = Vec::new();
    for words in &want {
        if !py::in_of(words, text)? {
            out.push(format!(
                "{lang}: {} is not on the page",
                thoron_common::python::repr(words)
            ));
        }
    }
    for english in ENGLISH {
        if py::in_of(english, text)? {
            out.push(format!(
                "{lang}: the English {} is shown",
                thoron_common::python::repr(english)
            ));
        }
    }
    Ok(out)
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, lang: &str) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--lang={lang}"),
        format!("--accept-lang={lang}"),
        "--window-size=1400,900".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser in `lang`.
pub fn launch(browser: &Path, profile: &Path, lang: &str) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, lang), false)
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    for (lang, _) in WANT {
        let profile = shared::mkdtemp(&format!("strings-{lang}-"), work)?;
        let mut proc = launch(browser, &profile, lang)?;
        let mut port: Option<u16> = None;
        let done = (|| -> Result<Vec<String>> {
            let devtools = *port.insert(devtools_port(&profile)?);
            let mut ws = shared::open_ws(devtools, PAGE)?;
            py::sleep(3.0);
            let reply = ws.call("Runtime.evaluate", json!({"expression": TEXT, "returnByValue": true}))?;
            ws.close();
            let value = shared::value_of(&reply)?;
            // `text = ... or ""`: `in` and `splitlines()` on it as Python runs them
            let text = py::or_else(value, json!(""));
            let found = language_problems(lang, &text)?;
            let text = py::text_for(&text, "splitlines")?;
            let first: Vec<String> = py::splitlines(&text).iter().take(1).map(|l| l.to_string()).collect();
            let _ = writeln!(out, "{}  {lang}: {}", verdict(&found), shared::str_list(&first));
            Ok(found)
        })();
        let outcome = match done {
            Ok(found) => {
                problems.extend(found);
                Ok(())
            }
            Err(e) if caught(&e) => {
                problems.push(format!("{lang}: the run failed: {e}"));
                Ok(())
            }
            Err(e) => Err(e),
        };
        let closed = match port {
            Some(port) => close_browser(port, &mut proc),
            None => {
                bench::stop(&mut proc, &profile);
                Ok(())
            }
        };
        if closed.is_ok() {
            files::rmtree(&profile);
        }
        closed?;
        outcome?;
    }
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-strings-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "STRINGS", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
