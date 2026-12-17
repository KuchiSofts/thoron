// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-ui adblock-catalog-check`: Thoron adblock, chrome://adblock's lists for regions and languages and
//! finding things there, checked offline (ROADMAP P5.73). Its whole description is [`DOC`].
//!
//! The countries' names are printed as UTF-8, whatever the console (Python escaped what the console's code page
//! could not show).

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};

use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};

use crate::shared::{self, caught, eval, verdict, Options};

pub const DOC: &str = r#"Thoron adblock, chrome://adblock's lists for regions and languages and finding things there, checked offline
(ROADMAP P5.73).

The catalog names the countries of its regional lists by flag emoji, which Windows has no pictures for; the page
draws each flag itself, names the countries in the page's language, suggests the lists for the browser's
languages, and finds a list, a country or a setting as it is typed. The browser runs without a window and in
German (`--lang=de`), so the lists for Germany are the ones to suggest. Steps:

    flags     every regional list shows a drawn flag for each of its countries, and no flag emoji is left
    suggest   "Suggested for your languages" holds the lists for Germany, and only lists for its countries
    find      typing a country's name keeps only its lists; typing nonsense says that no list matches
    setting   typing in "Find a setting" keeps only the settings that hold it, under their headings
    preview   the shield's preview follows where it is set: next to the menu, then back to the default

    thoron-qa-adblock-ui adblock-catalog-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 3.0;
pub const REGIONS: &str = "Regions and languages";
pub const SUGGESTED: &str = "Suggested for your languages";
/// What the page shows of the catalog: for each group, its lists' countries, flags drawn and the text shown.
pub const READ_CATALOG: &str = r#"(() => JSON.stringify(Array.from(document.querySelectorAll('#catalog details'), (d) => ({
  group: d.dataset.group,
  lists: Array.from(d.querySelectorAll('.entry'), (e) => ({
    flags: Array.from(e.querySelectorAll('svg.flag'), (f) => ({name: f.getAttribute('aria-label'),
                                                               shapes: f.querySelectorAll('rect, circle, polygon, path').length,
                                                               letters: f.querySelector('text') ? f.querySelector('text').textContent : ''})),
    text: e.textContent})),
})).concat([{none: !document.getElementById('catalog-none').hidden}])))()"#;

/// TYPE: `value` typed into the box `id`.
pub fn type_into(id: &str, value: &str) -> String {
    format!(
        "(() => {{ const box = document.getElementById('{id}'); box.value = {}; \
         box.dispatchEvent(new Event('input')); return box.value; }})()",
        py::dumps(&json!(value))
    )
}

/// What the Settings tab shows: a setting or a heading counts when neither it nor anything it is in is hidden
/// (the settings are in cards, and a card without a match is hidden as a whole).
pub const READ_SETTINGS: &str = r#"(() => { const shown = (e) => !e.hidden && !e.closest('[hidden]');
  return JSON.stringify({
  shown: Array.from(document.querySelectorAll('#settings .option')).filter(shown).map((o) => o.textContent.replace(/\s+/g, ' ').trim()),
  headings: Array.from(document.querySelectorAll('#settings h3')).filter(shown).map((h) => h.textContent),
  none: !document.getElementById('find-none').hidden}); })()"#;

/// SET_CHOICE: `value` chosen in the select `id`.
pub fn set_choice(id: &str, value: &str) -> String {
    format!(
        "(() => {{ const s = document.getElementById('{id}'); s.value = '{value}'; \
         s.dispatchEvent(new Event('change')); return s.value; }})()"
    )
}

pub const READ_PREVIEW: &str = r#"(() => { const bar = document.querySelector('#shield-preview .pv-bar');
  if (!bar) return '';
  return Array.from(bar.querySelectorAll(':scope > .pv-icon, :scope > .pv-field'), (e) =>
    e.classList.contains('pv-field') ? '[' + Array.from(e.querySelectorAll('.pv-icon'), (i) =>
      i.classList.contains('pv-shield') ? 'S' : 'i').join('') + ']' : (e.classList.contains('pv-shield') ? 'S'
      : e.classList.contains('pv-menu') ? 'M' : 'b')).join(''); })()"#;

/// `groups_of()`'s dict: group -> its lists, in the order the groups came (a key Python finds equal is replaced
/// in place, as a dict keeps the first key and takes the later value).
#[derive(Debug, Default)]
pub struct Groups(Vec<(Value, Value)>);

impl Groups {
    /// `groups.get(key)`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let key = json!(key);
        self.0.iter().find(|(k, _)| py::eq(k, &key)).map(|(_, v)| v)
    }

    /// `groups.values()`.
    pub fn values(&self) -> impl Iterator<Item = &Value> {
        self.0.iter().map(|(_, v)| v)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The page's catalog as read: group -> its lists, and whether it says that no list matches.
/// `{g["group"]: g["lists"] for g in seen if "group" in g}`, then `next((g["none"] for g in seen if "none" in g),
/// False)`.
pub fn groups_of(seen: &Value) -> Result<(Groups, Value)> {
    let all = py::iter_of(seen)?;
    let mut groups: Vec<(Value, Value)> = Vec::new();
    for g in &all {
        if py::in_of("group", g)? {
            let key = py::hashable(py::index_of(g, "group")?)?.clone();
            let lists = py::index_of(g, "lists")?.clone();
            match groups.iter_mut().find(|(k, _)| py::eq(k, &key)) {
                Some(slot) => slot.1 = lists,
                None => groups.push((key, lists)),
            }
        }
    }
    let mut none = json!(false);
    for g in &all {
        if py::in_of("none", g)? {
            none = py::index_of(g, "none")?.clone();
            break;
        }
    }
    Ok((Groups(groups), none))
}

/// `lst["text"][:n]` of a list in the catalog.
fn text_head(lst: &Value, n: usize) -> Result<Value> {
    py::slice_to(py::index_of(lst, "text")?, n)
}

/// `[lst["text"][:n] for lst in lists]`, shown as Python shows a list.
fn heads(lists: &[Value], n: usize) -> Result<String> {
    let mut out = Vec::new();
    for lst in lists {
        out.push(text_head(lst, n)?);
    }
    Ok(py::str(&Value::List(out)))
}

pub fn flags_problems(seen: &Value) -> Result<Vec<String>> {
    let (groups, _) = groups_of(seen)?;
    let regional = groups.get(REGIONS).cloned().unwrap_or(json!([]));
    let mut out = Vec::new();
    let count = py::len_of(&regional)?;
    if count < 30 {
        out.push(format!(
            "flags: {count} lists for regions and languages, not all of them"
        ));
    }
    let regional = py::iter_of(&regional)?;
    // `[lst["text"][:40] for lst in regional if not lst["flags"]]`
    let mut no_flag = Vec::new();
    for lst in &regional {
        if !py::truthy(py::index_of(lst, "flags")?) {
            no_flag.push(text_head(lst, 40)?);
        }
    }
    if !no_flag.is_empty() {
        no_flag.truncate(5);
        out.push(format!(
            "flags: lists without a flag: {}",
            py::str(&Value::List(no_flag))
        ));
    }
    // `sorted({f["letters"] for lst in regional for f in lst["flags"] if f["letters"] or f["shapes"] < 2})`
    let mut letters: Vec<Value> = Vec::new();
    for lst in &regional {
        for f in py::iter_of(py::index_of(lst, "flags")?)? {
            let shown = py::truthy(py::index_of(&f, "letters")?) || py::less(py::index_of(&f, "shapes")?, &json!(2))?;
            if shown {
                let letter = py::hashable(py::index_of(&f, "letters")?)?.clone();
                if !py::contains(&letters, &letter) {
                    letters.push(letter);
                }
            }
        }
    }
    let letters = py::sorted(&Value::List(letters))?;
    if !letters.is_empty() {
        out.push(format!(
            "flags: countries shown by their letters, not drawn: {}",
            py::str(&Value::List(letters))
        ));
    }
    // `[lst["text"][:40] for lst in regional if any(0x1F1E6 <= ord(c) <= 0x1F1FF for c in lst["text"])]`
    let mut emoji = Vec::new();
    for lst in &regional {
        let mut flag = false;
        for c in py::iter_of(py::index_of(lst, "text")?)? {
            if (0x1F1E6..=0x1F1FF).contains(&py::ord_of(&c)?) {
                flag = true;
                break;
            }
        }
        if flag {
            emoji.push(text_head(lst, 40)?);
        }
    }
    if !emoji.is_empty() {
        emoji.truncate(5);
        out.push(format!(
            "flags: flag emoji still shown in {}",
            py::str(&Value::List(emoji))
        ));
    }
    Ok(out)
}

pub fn suggest_problems(seen: &Value, country: &str) -> Result<Vec<String>> {
    let (groups, _) = groups_of(seen)?;
    let suggested = groups.get(SUGGESTED).cloned().unwrap_or(Value::Null);
    if !py::truthy(&suggested) {
        return Ok(vec!["suggest: no lists are suggested for the browser's language".into()]);
    }
    let suggested = py::iter_of(&suggested)?;
    let mut out = Vec::new();
    // `all(any(f["name"] == country for f in lst["flags"]) for lst in suggested)`
    let mut all = true;
    for lst in &suggested {
        let mut named = false;
        for f in py::iter_of(py::index_of(lst, "flags")?)? {
            if py::eq(py::index_of(&f, "name")?, &json!(country)) {
                named = true;
                break;
            }
        }
        if !named {
            all = false;
            break;
        }
    }
    if !all {
        out.push(format!(
            "suggest: a suggested list is not one for {country}: {}",
            heads(&suggested, 40)?
        ));
    }
    Ok(out)
}

/// `[lst for group in groups.values() for lst in group]`.
fn lists_of(groups: &Groups) -> Result<Vec<Value>> {
    let mut lists = Vec::new();
    for group in groups.values() {
        lists.extend(py::iter_of(group)?);
    }
    Ok(lists)
}

pub fn find_problems(found: &Value, nothing: &Value, country: &str) -> Result<Vec<String>> {
    let (groups, none) = groups_of(found)?;
    let mut out = Vec::new();
    let lists = lists_of(&groups)?;
    let lower = country.to_lowercase();
    // `country.lower() in lst["text"].lower()`
    let names = |lst: &Value| -> Result<bool> {
        Ok(py::text_for(py::index_of(lst, "text")?, "lower")?
            .to_lowercase()
            .contains(&lower))
    };
    if lists.is_empty() || py::truthy(&none) {
        out.push(format!(
            "find: typing {} found no list",
            thoron_common::python::repr(country)
        ));
    } else {
        let mut all = true;
        for lst in &lists {
            if !names(lst)? {
                all = false;
                break;
            }
        }
        if !all {
            let mut others = Vec::new();
            for lst in &lists {
                if !names(lst)? {
                    others.push(text_head(lst, 40)?);
                }
            }
            out.push(format!(
                "find: typing {} kept lists that do not name it: {}",
                thoron_common::python::repr(country),
                py::str(&Value::List(others))
            ));
        }
    }
    let (groups, none) = groups_of(nothing)?;
    if !groups.is_empty() || !py::truthy(&none) {
        out.push("find: typing nonsense kept lists, or did not say that no list matches".into());
    }
    Ok(out)
}

pub fn setting_problems(found: &Value, everything: &Value, nothing: &Value, word: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let lower = word.to_lowercase();
    let shown = py::index_of(found, "shown")?;
    // `not found["shown"] or not all(word.lower() in s.lower() for s in found["shown"])`
    let mut kept = !py::truthy(shown);
    if !kept {
        for s in py::iter_of(shown)? {
            if !py::text_for(&s, "lower")?.to_lowercase().contains(&lower) {
                kept = true;
                break;
            }
        }
    }
    if kept {
        out.push(format!(
            "setting: typing {} kept settings without it: {}",
            thoron_common::python::repr(word),
            py::str(&py::slice_to(shown, 5)?)
        ));
    }
    let found_headings = py::len_of(py::index_of(found, "headings")?)?;
    if found_headings >= py::len_of(py::index_of(everything, "headings")?)? {
        out.push("setting: the headings without a matching setting stayed".into());
    }
    let all_shown = py::len_of(py::index_of(everything, "shown")?)?;
    if all_shown <= py::len_of(py::index_of(found, "shown")?)? {
        out.push("setting: an empty search did not show every setting again".into());
    }
    if py::truthy(py::index_of(nothing, "shown")?) || !py::truthy(py::index_of(nothing, "none")?) {
        out.push("setting: typing nonsense kept settings, or did not say that none matches".into());
    }
    Ok(out)
}

/// `by_place`: the preview for each toolbar position, as `b`, `M`, `S` and the address bar's `[...]`.
pub fn preview_problems(by_place: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let menu = py::get_of(by_place, "menu")?.cloned().unwrap_or(json!(""));
    if !py::text_for(&menu, "endswith")?.ends_with("SM") {
        out.push(format!(
            "preview: 'next to the menu' shows {}, not the shield right before the menu",
            py::repr(&menu)
        ));
    }
    let default = py::get_of(by_place, "extensions")?.cloned().unwrap_or(json!(""));
    // one shield (the toolbar's alone is the default, P5.87), right of the address bar's `]`, not by the menu
    let in_toolbar = |text: &str| !text.ends_with("SM") && text.rsplit(']').next().is_some_and(|t| t.contains('S'));
    if py::count_of(&default, "S")? != 1 || !in_toolbar(&py::text_for(&default, "endswith")?) {
        out.push(format!(
            "preview: the default shows {}, not one shield, in the toolbar after the extensions",
            py::repr(&default)
        ));
    }
    Ok(out)
}

/// The command line the check starts.
pub fn launch_command(browser: &Path, profile: &Path) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        "--lang=de".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

fn steps_on(ws: &mut WebSocket, out: &mut dyn Write, problems: &mut Vec<String>) -> Result<()> {
    py::sleep(SETTLE_S);
    let seen = shared::loads_or(&eval(ws, READ_CATALOG)?, "[]")?;
    // the tuple is built first: both verdicts are found before either is shown
    let checks = [
        ("flags", flags_problems(&seen)?),
        ("suggest", suggest_problems(&seen, "Deutschland")?),
    ];
    for (step, found) in checks {
        let (groups, _) = groups_of(&seen)?;
        let detail = if step == "flags" {
            format!(
                "{} regional lists",
                py::len_of(groups.get(REGIONS).unwrap_or(&json!([])))?
            )
        } else {
            heads(&py::iter_of(groups.get(SUGGESTED).unwrap_or(&json!([])))?, 30)?
        };
        let _ = writeln!(out, "{}  {step}: {detail}", verdict(&found));
        problems.extend(found);
    }

    eval(ws, &type_into("catalog-find", "Österreich"))?;
    let found_lists = shared::loads_or(&eval(ws, READ_CATALOG)?, "[]")?;
    eval(ws, &type_into("catalog-find", "qqxqq"))?;
    let nothing = shared::loads_or(&eval(ws, READ_CATALOG)?, "[]")?;
    eval(ws, &type_into("catalog-find", ""))?;
    let found = find_problems(&found_lists, &nothing, "Österreich")?;
    let lists = lists_of(&groups_of(&found_lists)?.0)?;
    let _ = writeln!(out, "{}  find: {}", verdict(&found), heads(&lists, 30)?);
    problems.extend(found);

    // the page has tabs: the settings are looked at on theirs
    eval(ws, "location.hash = '#settings'; 1")?;
    py::sleep(0.8);
    let everything = shared::loads(&eval(ws, READ_SETTINGS)?)?;
    eval(ws, &type_into("find-setting", "Menü"))?;
    let found_settings = shared::loads(&eval(ws, READ_SETTINGS)?)?;
    eval(ws, &type_into("find-setting", "qqxqq"))?;
    let nothing_settings = shared::loads(&eval(ws, READ_SETTINGS)?)?;
    eval(ws, &type_into("find-setting", ""))?;
    let found = setting_problems(&found_settings, &everything, &nothing_settings, "Menü")?;
    let _ = writeln!(
        out,
        "{}  setting: {} of {} settings shown, under {}",
        verdict(&found),
        py::len_of(py::index_of(&found_settings, "shown")?)?,
        py::len_of(py::index_of(&everything, "shown")?)?,
        py::str(py::index_of(&found_settings, "headings")?)
    );
    problems.extend(found);

    let mut by_place = Map::new();
    for place in ["menu", "extensions"] {
        eval(ws, &set_choice("toolbar-position", place))?;
        py::sleep(1.5);
        let preview = eval(ws, READ_PREVIEW)?;
        by_place.insert(place.into(), if py::truthy(&preview) { preview } else { json!("") });
    }
    let by_place = Value::Map(by_place);
    let found = preview_problems(&by_place)?;
    let _ = writeln!(out, "{}  preview: {}", verdict(&found), py::str(&by_place));
    problems.extend(found);
    Ok(())
}

/// The steps; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = shared::mkdtemp("catalog-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut proc: Process = bench::spawn(&launch_command(browser, &profile), false)?;
    let mut port: Option<u16> = None;
    let mut ws: Option<WebSocket> = None;
    let done = (|| -> Result<()> {
        let devtools = *port.insert(devtools_port(&profile)?);
        let ws = ws.insert(shared::open_ws(devtools, SETTINGS_URL)?);
        steps_on(ws, out, &mut problems)
    })();
    let outcome = match done {
        Err(e) if caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            Ok(())
        }
        other => other,
    };
    shared::close(ws);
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
    Ok(problems)
}

/// What `thoron-qa-adblock-ui adblock-catalog-check` does; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = a.make_work() {
        return shared::crashed(err, &e);
    }
    match run(&a.browser_resolved(), &a.work, out) {
        Ok(problems) => shared::finish(out, "CATALOG", &problems),
        Err(e) => shared::crashed(err, &e),
    }
}
