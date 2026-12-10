// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-i18n-check`: native ad blocking, its pages in the browser's language, checked end
//! to end and offline (ROADMAP P5.51). chrome://adblock and the shield's menu are read with the browser in English,
//! then in each language: they must say which language they are in, and no text they show may still be one of the
//! English ones. The steps and the command line: [`crate::texts::I18N_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::{bench, py};

use crate::adblock_trust_check::{finish_run, Server};
use crate::common::{self, eval, Steps};
use crate::texts::I18N_READ as READ;

pub const PAGE_HOST: &str = "i18n-check.test";
pub const PAGES: [(&str, &str); 2] = [
    ("settings", "chrome://adblock/"),
    ("menu", "chrome://adblock-menu.top-chrome/"),
];
pub const LANGS: [&str; 5] = ["es", "fr", "de", "pt", "ru"];
pub const SETTLE_S: f64 = 3.0;
/// Words in Latin letters any page may show as they are: names of products and keys, units.
pub const NAMES: [&str; 16] = [
    "ublock",
    "origin",
    "thoron",
    "javascript",
    "webrtc",
    "csp",
    "ip",
    "ctrl",
    "alt",
    "shift",
    "kb",
    "mb",
    "https",
    "example",
    "com",
    "easylist",
];
/// Texts that are the same word in English and in a language of the table ("Thoron adblock": the name, in every
/// language).
pub const SAME: [&str; 8] = [
    "Sites",
    "Sections",
    "Images",
    "Tab",
    "Type",
    "Pause",
    "5 minutes",
    "Thoron adblock",
];

fn latin_word() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new("[A-Za-z]{2,}").expect("a valid pattern"))
}

/// Hosts, addresses and rules inside a text ("Allow: example.com on this site", "||ads^"): never translated.
fn code_like() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\S*[.|^#$@/:=*+]\S*").expect("a valid pattern"))
}

/// True when a text holds a word in Latin letters that is not a name, a host, an address or a rule.
pub fn has_words(text: &str) -> bool {
    let plain = code_like().replace_all(text, " ");
    latin_word()
        .find_iter(&plain)
        .any(|w| !NAMES.contains(&w.as_str().to_lowercase().as_str()))
}

/// `set(texts)` of what a page gave: its items once each (Python's == decides, so 1, 1.0 and True are one), with
/// Python's TypeError for what is not iterable or not hashable.
pub fn english_set(texts: &Value) -> Result<Vec<Value>> {
    let mut set: Vec<Value> = Vec::new();
    for t in py::iter_of(texts)? {
        py::hashable(&t)?;
        if !py::contains(&set, &t) {
            set.push(t);
        }
    }
    Ok(set)
}

/// `has_words(t)` of a value: re.sub refuses what is not a text (TypeError).
fn has_words_of(t: &Value) -> Result<bool> {
    Ok(has_words(&py::text_for_re(t)?))
}

/// The texts that are still one of the English texts of the page (and are words, not names):
/// `[t for t in texts if t in english and t not in SAME and has_words(t)]`.
pub fn english_left(texts: &Value, english: &[Value]) -> Result<Vec<Value>> {
    let mut left = Vec::new();
    for t in py::iter_of(texts)? {
        // `t in english`: a set refuses what is not hashable
        if !py::contains(english, py::hashable(&t)?) {
            continue;
        }
        if SAME.iter().any(|same| py::eq(&t, &Value::Str((*same).into()))) {
            continue;
        }
        if has_words_of(&t)? {
            left.push(t);
        }
    }
    Ok(left)
}

/// `seen.get(key, default)` of what the page gave: AttributeError for what is not a dict.
fn get_or<'a>(seen: &'a Value, key: &str, default: &'a Value) -> Result<&'a Value> {
    Ok(common::pget(seen, key)?.unwrap_or(default))
}

/// `seen.get('lang')!r` and `seen.get('dir')!r`.
fn lang_line(seen: &Value) -> Result<(String, String)> {
    Ok((
        py::repr_of(common::pget(seen, "lang")?),
        py::repr_of(common::pget(seen, "dir")?),
    ))
}

/// One language's step for one page.
pub fn lang_problems(lang: &str, page: &str, seen: &Value, english: &[Value]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `not str(seen.get("lang", "")).lower().startswith(lang) or seen.get("dir") != "ltr"`
    let page_lang = py::str(get_or(seen, "lang", &json!(""))?).to_lowercase();
    if !page_lang.starts_with(lang) || !py::eq_of(common::pget(seen, "dir")?, &json!("ltr")) {
        let (l, d) = lang_line(seen)?;
        out.push(format!("{lang}: {page}: the page is lang {l}, dir {d}"));
    }
    let left = english_left(get_or(seen, "texts", &json!([]))?, english)?;
    for t in left.iter().take(15) {
        out.push(format!("{lang}: {page}: not translated: {}", py::repr(t)));
    }
    if left.len() > 15 {
        out.push(format!("{lang}: {page}: and {} more", left.len() - 15));
    }
    Ok(out)
}

/// The English step for one page.
pub fn english_problems(page: &str, seen: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `not str(seen.get("lang", "")).startswith("en") or seen.get("dir") != "ltr"`
    let page_lang = py::str(get_or(seen, "lang", &json!(""))?);
    if !page_lang.starts_with("en") || !py::eq_of(common::pget(seen, "dir")?, &json!("ltr")) {
        let (l, d) = lang_line(seen)?;
        out.push(format!("english: {page}: the page is lang {l}, dir {d}"));
    }
    let n = py::len_of(get_or(seen, "texts", &json!([]))?)?;
    if n < 20 {
        out.push(format!("english: {page}: only {n} texts were read"));
    }
    Ok(out)
}

/// The command line the browser starts with, in language `lang`.
pub fn launch_command(browser: &Path, profile: &Path, port: u16, lang: &str) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--lang={lang}"),
        format!("--host-resolver-rules=MAP {PAGE_HOST} 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `read_pages()`: {page: what READ found}, with the browser in `lang`.
pub fn read_pages(browser: &Path, work: &Path, lang: &str) -> Result<Map> {
    let profile = common::mkdtemp(&format!("i18n-{lang}-"), work)?;
    let mut found = Map::new();
    let server = Server::start()?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, server.port, lang), !cfg!(windows))?;
    let mut port = None;
    let mut sockets: Vec<WebSocket> = Vec::new();
    let result = (|| -> Result<()> {
        let p = devtools_port(&profile)?;
        port = Some(p);
        let target = open(p, &format!("http://{PAGE_HOST}/page.html"))?;
        sockets.push(WebSocket::new(&common::ws_url(&target)?)?);
        py::sleep(SETTLE_S);
        for (name, url) in PAGES {
            sockets.push(common::connect(p, url)?);
            let ws = sockets.last_mut().expect("just added");
            if name == "menu" {
                // the menu works on the active tab: the test page
                common::activate(p, &common::target_id(&target)?)?;
            }
            py::sleep(SETTLE_S);
            if name == "menu" {
                eval(ws, "document.getElementById('grid-box').open = true; 1")?;
                py::sleep(1.5);
            }
            let seen = common::loads_or(&eval(ws, READ)?, "{}")?;
            found.insert(name.to_string().into(), seen);
        }
        Ok(())
    })();
    for ws in sockets {
        ws.close();
    }
    finish_run(port, &mut proc, &profile)?;
    drop(server);
    result.map(|_| found)
}

/// `run()`: every step; the problems found. An error only for what Python would not have caught.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut steps = Steps::new(out);
    let english_pages = match read_pages(browser, work, "en-US") {
        Ok(pages) => pages,
        Err(e) if common::caught(&e) => return Ok(vec![format!("the run failed (en): {e}")]),
        Err(e) => return Err(e),
    };
    let mut english_sets: Vec<(String, Vec<Value>)> = Vec::new();
    for (page, seen) in &english_pages {
        let page = &page.to_string_lossy();
        let found = english_problems(page, seen)?;
        let set = english_set(get_or(seen, "texts", &json!([]))?)?;
        steps.say(&format!(
            "{}  english: {page}: lang {}, {} texts",
            common::verdict(&found),
            py::repr_of(common::pget(seen, "lang")?),
            set.len()
        ));
        english_sets.push((page.clone(), set));
        steps.problems.extend(found);
    }
    for lang in LANGS {
        let pages = match read_pages(browser, work, lang) {
            Ok(pages) => pages,
            Err(e) if common::caught(&e) => {
                steps.problems.push(format!("the run failed ({lang}): {e}"));
                continue;
            }
            Err(e) => return Err(e),
        };
        for (page, seen) in &pages {
            let page = &page.to_string_lossy();
            let empty = Vec::new();
            let set = english_sets
                .iter()
                .find(|(p, _)| p == page)
                .map(|(_, s)| s)
                .unwrap_or(&empty);
            let found = lang_problems(lang, page, seen, set)?;
            steps.say(&format!(
                "{}  {lang}: {page}: lang {}, {} texts",
                common::verdict(&found),
                py::repr_of(common::pget(seen, "lang")?),
                py::len_of(get_or(seen, "texts", &json!([]))?)?
            ));
            steps.problems.extend(found);
        }
    }
    Ok(steps.problems)
}

/// `main()` after its command line: the exit status.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = common::make_work(work) {
        return common::crashed(&e, err);
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => common::finish(out, &problems, "I18N CHECK"),
        Err(e) => common::crashed(&e, err),
    }
}
