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

use crate::shared::{self, caught, eval, head, text_of, verdict, Options};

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

fn items(value: Option<&Value>) -> Vec<Value> {
    value.and_then(Value::as_array).cloned().unwrap_or_default()
}

/// The page's catalog as read: group -> its lists, and whether it says that no list matches.
pub fn groups_of(seen: &Value) -> (Map, bool) {
    let all = items(Some(seen));
    let mut groups = Map::new();
    for g in &all {
        if let Some(group) = shared::get(g, "group") {
            groups.insert(
                py::str(group).into(),
                shared::get(g, "lists").cloned().unwrap_or(Value::Null),
            );
        }
    }
    let none = all.iter().find_map(|g| shared::get(g, "none")).is_some_and(py::truthy);
    (groups, none)
}

fn texts(lists: &[Value], n: usize) -> String {
    let heads: Vec<String> = lists.iter().map(|lst| head(&text_of(lst, "text"), n)).collect();
    shared::str_list(&heads)
}

pub fn flags_problems(seen: &Value) -> Vec<String> {
    let (groups, _) = groups_of(seen);
    let regional = items(groups.get(REGIONS));
    let mut out = Vec::new();
    if regional.len() < 30 {
        out.push(format!(
            "flags: {} lists for regions and languages, not all of them",
            regional.len()
        ));
    }
    let no_flag: Vec<Value> = regional
        .iter()
        .filter(|lst| !py::truthy_of(shared::get(lst, "flags")))
        .cloned()
        .collect();
    if !no_flag.is_empty() {
        out.push(format!(
            "flags: lists without a flag: {}",
            texts(&no_flag[..no_flag.len().min(5)], 40)
        ));
    }
    let mut letters: Vec<Value> = Vec::new();
    for lst in &regional {
        for f in items(shared::get(lst, "flags")) {
            let shapes = shared::number(shared::get(&f, "shapes")).unwrap_or(0.0);
            let letter = shared::get(&f, "letters").cloned().unwrap_or(Value::Null);
            if (py::truthy(&letter) || shapes < 2.0) && !py::contains(&letters, &letter) {
                letters.push(letter);
            }
        }
    }
    letters.sort_by_key(py::str);
    if !letters.is_empty() {
        out.push(format!(
            "flags: countries shown by their letters, not drawn: {}",
            py::repr(&Value::List(letters))
        ));
    }
    let emoji: Vec<Value> = regional
        .iter()
        .filter(|lst| {
            text_of(lst, "text")
                .chars()
                .any(|c| (0x1F1E6..=0x1F1FF).contains(&(c as u32)))
        })
        .cloned()
        .collect();
    if !emoji.is_empty() {
        out.push(format!(
            "flags: flag emoji still shown in {}",
            texts(&emoji[..emoji.len().min(5)], 40)
        ));
    }
    out
}

pub fn suggest_problems(seen: &Value, country: &str) -> Vec<String> {
    let (groups, _) = groups_of(seen);
    let suggested = items(groups.get(SUGGESTED));
    if suggested.is_empty() {
        return vec!["suggest: no lists are suggested for the browser's language".into()];
    }
    let mut out = Vec::new();
    let for_country = |lst: &Value| {
        items(shared::get(lst, "flags"))
            .iter()
            .any(|f| py::eq_of(shared::get(f, "name"), &json!(country)))
    };
    if !suggested.iter().all(for_country) {
        out.push(format!(
            "suggest: a suggested list is not one for {country}: {}",
            texts(&suggested, 40)
        ));
    }
    out
}

pub fn find_problems(found: &Value, nothing: &Value, country: &str) -> Vec<String> {
    let (groups, none) = groups_of(found);
    let mut out = Vec::new();
    let lists: Vec<Value> = groups.values().flat_map(|group| items(Some(group))).collect();
    let lower = country.to_lowercase();
    let names = |lst: &Value| text_of(lst, "text").to_lowercase().contains(&lower);
    if lists.is_empty() || none {
        out.push(format!(
            "find: typing {} found no list",
            thoron_common::python::repr(country)
        ));
    } else if !lists.iter().all(names) {
        let others: Vec<Value> = lists.iter().filter(|lst| !names(lst)).cloned().collect();
        out.push(format!(
            "find: typing {} kept lists that do not name it: {}",
            thoron_common::python::repr(country),
            texts(&others, 40)
        ));
    }
    let (groups, none) = groups_of(nothing);
    if !groups.is_empty() || !none {
        out.push("find: typing nonsense kept lists, or did not say that no list matches".into());
    }
    out
}

fn strings(value: Option<&Value>) -> Vec<String> {
    items(value).iter().map(py::str).collect()
}

pub fn setting_problems(found: &Value, everything: &Value, nothing: &Value, word: &str) -> Vec<String> {
    let mut out = Vec::new();
    let shown = strings(shared::get(found, "shown"));
    let lower = word.to_lowercase();
    if shown.is_empty() || !shown.iter().all(|s| s.to_lowercase().contains(&lower)) {
        let first: Vec<Value> = items(shared::get(found, "shown")).into_iter().take(5).collect();
        out.push(format!(
            "setting: typing {} kept settings without it: {}",
            thoron_common::python::repr(word),
            py::repr(&Value::List(first))
        ));
    }
    if items(shared::get(found, "headings")).len() >= items(shared::get(everything, "headings")).len() {
        out.push("setting: the headings without a matching setting stayed".into());
    }
    if items(shared::get(everything, "shown")).len() <= shown.len() {
        out.push("setting: an empty search did not show every setting again".into());
    }
    if py::truthy_of(shared::get(nothing, "shown")) || !py::truthy_of(shared::get(nothing, "none")) {
        out.push("setting: typing nonsense kept settings, or did not say that none matches".into());
    }
    out
}

/// `by_place`: the preview for each toolbar position, as `b`, `M`, `S` and the address bar's `[...]`.
pub fn preview_problems(by_place: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let menu = text_of(by_place, "menu");
    if !menu.ends_with("SM") {
        out.push(format!(
            "preview: 'next to the menu' shows {}, not the shield right before the menu",
            thoron_common::python::repr(&menu)
        ));
    }
    let default = text_of(by_place, "extensions");
    if default.matches('S').count() != 2 || default.ends_with("SM") {
        out.push(format!(
            "preview: the default shows {}, not a shield in the address bar and after the extensions",
            thoron_common::python::repr(&default)
        ));
    }
    out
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
    let checks = [
        ("flags", flags_problems(&seen)),
        ("suggest", suggest_problems(&seen, "Deutschland")),
    ];
    for (step, found) in checks {
        let (groups, _) = groups_of(&seen);
        let detail = if step == "flags" {
            format!("{} regional lists", items(groups.get(REGIONS)).len())
        } else {
            texts(&items(groups.get(SUGGESTED)), 30)
        };
        let _ = writeln!(out, "{}  {step}: {detail}", verdict(&found));
        problems.extend(found);
    }

    eval(ws, &type_into("catalog-find", "Österreich"))?;
    let found_lists = shared::loads_or(&eval(ws, READ_CATALOG)?, "[]")?;
    eval(ws, &type_into("catalog-find", "qqxqq"))?;
    let nothing = shared::loads_or(&eval(ws, READ_CATALOG)?, "[]")?;
    eval(ws, &type_into("catalog-find", ""))?;
    let found = find_problems(&found_lists, &nothing, "Österreich");
    let lists: Vec<Value> = groups_of(&found_lists)
        .0
        .values()
        .flat_map(|group| items(Some(group)))
        .collect();
    let _ = writeln!(out, "{}  find: {}", verdict(&found), texts(&lists, 30));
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
    let found = setting_problems(&found_settings, &everything, &nothing_settings, "Menü");
    let length = |v: &Value| -> Result<usize> {
        match shared::item(v, "shown")? {
            Value::List(items) => Ok(items.len()),
            Value::Str(text) => Ok(text.len()),
            other => Err(thoron_qa::error::Error::Value(format!(
                "object of type '{}' has no len()",
                shared::type_name(other)
            ))),
        }
    };
    let _ = writeln!(
        out,
        "{}  setting: {} of {} settings shown, under {}",
        verdict(&found),
        length(&found_settings)?,
        length(&everything)?,
        py::str(shared::item(&found_settings, "headings")?)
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
    let found = preview_problems(&by_place);
    let _ = writeln!(out, "{}  preview: {}", verdict(&found), py::repr(&by_place));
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
