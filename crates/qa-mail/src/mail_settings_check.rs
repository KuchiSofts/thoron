// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-settings-check`: Thoron M-Notifier's settings page and its sounds, checked end to end and
//! offline (ROADMAP P5.82). The whole text is [`crate::texts::MAIL_SETTINGS_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value, NULL};
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_check::{Gmail, MENU_URL};
use thoron_qa::mail_imap_check::{headers, imap_date, loads_or, ImapServer};
use thoron_qa::mail_manage_check::{mailbox_edit, Page};
use thoron_qa::{files, http, py};

use crate::common::{
    attr_get, caught, close_finally, ended, get, get0, get_none, json_text, list, loads, sorted, texts, verdict, Steps,
    EMPTY, NO_ITEMS,
};
use crate::texts::TAB_SCRIPT;

pub const A: &str = "carol@example.com";
pub const PASSWORD_A: &str = "made-up-pass-a1";
pub const B: &str = "dave@example.org";
pub const PASSWORD_B: &str = "made-up-pass-b2";
pub const LISTED: &str = "erin@example.net";
/// The sounds the M-Notifier makes itself.
pub const MADE: [&str; 10] = [
    "chime", "bell", "marimba", "pop", "drops", "bright", "soft", "knock", "ding", "beeps",
];
/// The page's tabs.
pub const TABS: [&str; 5] = ["accounts", "alerts", "counting", "display", "backup"];

fn are(value: Option<&Value>, want: &[&str]) -> bool {
    value.is_some_and(|v| py::eq(v, &json!(want)))
}

/// `tabs_problems(seen)`: five tabs, each showing its own part, the address keeping the tab.
pub fn tabs_problems(seen: &Value) -> Vec<String> {
    let mut out = Vec::new();
    if !are(get(seen, "tabs"), &TABS) {
        out.push(format!(
            "tabs: the page's tabs are {}, not {}",
            py::str(get_none(seen, "tabs")),
            texts(&TABS)
        ));
    }
    for name in TABS {
        if !are(get(seen, name), &[&format!("tab-{name}")]) {
            out.push(format!(
                "tabs: with {name} chosen, the parts shown are {}",
                py::str(get_none(seen, name))
            ));
        }
    }
    if !py::eq(get_none(seen, "address"), &json!("#manage/backup")) {
        out.push(format!(
            "tabs: the address does not keep the tab: {}",
            py::repr(get_none(seen, "address"))
        ));
    }
    if !are(get(seen, "reloaded"), &["tab-alerts"]) {
        out.push(format!(
            "tabs: #manage/alerts opened {}",
            py::str(get_none(seen, "reloaded"))
        ));
    }
    out
}

fn settings_url(url: &str) -> bool {
    match url.strip_prefix(MENU_URL) {
        Some("#manage") => true,
        Some(path) => path.strip_prefix("#manage/").is_some_and(|tab| TABS.contains(&tab)),
        None => false,
    }
}

/// The menu must be open before the click and a settings address must appear afterwards.
pub fn settings_problems(urls_before: &[Value], urls_after: &[Value]) -> Result<Vec<String>> {
    if !urls_before.iter().any(|url| url.as_str() == Some(MENU_URL)) {
        return Ok(vec!["settings: the menu was missing before the click".into()]);
    }
    let mut settings = urls_after.iter().filter(|url| url.as_str().is_some_and(settings_url));
    match (settings.next(), settings.next()) {
        (None, _) => Ok(vec![
            "settings: the menu's Settings button opened no settings page".into()
        ]),
        (_, Some(_)) => Ok(vec!["settings: more than one settings page is open".into()]),
        (Some(url), None) if urls_before.contains(url) => Ok(vec![
            "settings: the settings page was already open at that address".into(),
        ]),
        _ => Ok(Vec::new()),
    }
}

/// `list_problems(rows, text)`: every account listed once, and no address shown twice. `rows` and `text` are what
/// the page gave: `sorted(rows)` and `text.count(email)` as Python ran them.
pub fn list_problems(rows: &Value, text: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let got = py::sorted(rows)?;
    let want = sorted(vec![json!(A), json!(B), json!(LISTED)])?;
    if !py::eq(&Value::List(got), &Value::List(want)) {
        out.push(format!(
            "one list: the list holds {}, not each of {} once",
            py::str(rows),
            texts(&[A, B, LISTED])
        ));
    }
    for email in [A, B, LISTED] {
        let shown = count_of(text, email)?;
        if shown != 1 {
            out.push(format!("one list: {email} shows {shown} times on the page, not once"));
        }
    }
    Ok(out)
}

/// `text.count(email)`: a text's occurrences, a list's equal items; AttributeError for anything else.
fn count_of(text: &Value, email: &str) -> Result<usize> {
    match text {
        Value::Str(t) => Ok(t.to_string_lossy().matches(email).count()),
        Value::List(items) => Ok(items.iter().filter(|i| py::eq(i, &json!(email))).count()),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'count'",
            other.type_name()
        ))),
    }
}

/// `state.get("sound", {})`: AttributeError for what is not a dict.
fn sound(state: &Value) -> Result<Value> {
    Ok(attr_get(state, "sound")?.cloned().unwrap_or_else(|| EMPTY.clone()))
}

/// `d.get(key)` of what a page gave: AttributeError for what is not a dict.
fn at(d: &Value, key: &str) -> Result<Value> {
    Ok(attr_get(d, key)?.cloned().unwrap_or(Value::Null))
}

/// `sounds_problems(state, heard, kept)`: Windows' own sound and the ten made ones each heard; the sound and its
/// volume kept.
pub fn sounds_problems(state: &Value, heard: &Map, kept: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let sound = sound(state)?;
    let names = attr_get(&sound, "names")?.unwrap_or(&NO_ITEMS);
    if !py::eq(names, &json!(MADE)) {
        out.push(format!(
            "sounds: the made sounds are {}, not {}",
            py::str(names),
            texts(&MADE)
        ));
    }
    for name in std::iter::once("system").chain(MADE) {
        let last = heard.get(name).unwrap_or(&NULL);
        if !py::eq(last, &json!(name)) {
            out.push(format!(
                "sounds: asked to play {name}, the last sound was {}",
                py::repr(last)
            ));
        }
    }
    let (name, volume) = (attr_get(kept, "name")?, attr_get(kept, "volume")?);
    let (name, volume) = (name.unwrap_or(&NULL), volume.unwrap_or(&NULL));
    if !(py::eq(name, &json!("bell")) && py::eq(volume, &json!(40))) {
        out.push(format!(
            "sounds: the sound chosen is kept as ({}, {}), not ('bell', 40)",
            py::repr(name),
            py::repr(volume)
        ));
    }
    Ok(out)
}

/// `own_problems(before, after)`: an account with no sound of its own takes the one for all; one set to "no
/// sound" stays quiet.
pub fn own_problems(before: &Value, after: &Value) -> Result<Vec<String>> {
    let (b, a) = (sound(before)?, sound(after)?);
    let mut out = Vec::new();
    let accounts = at(&a, "accounts")?;
    if !py::eq(&accounts, &json!({A: "off", B: "pop"})) {
        out.push(format!(
            "own sound: the accounts' own sounds are {}",
            py::str(&accounts)
        ));
    }
    // `x - y != 1 or a.get("last") != "pop"`: the message works both out again
    let made = || -> Result<Value> { py::sub(&get0(after, "sounds")?, &get0(before, "sounds")?) };
    if !py::eq(&made()?, &json!(1)) || !py::eq(&at(&a, "last")?, &json!("pop")) {
        out.push(format!(
            "own sound: new mail at both made {} sound(s), the last {}; not one, 'pop'",
            py::str(&made()?),
            py::repr(&at(&a, "last")?)
        ));
    }
    let held = || -> Result<Value> { py::sub(&get0(&a, "held")?, &get0(&b, "held")?) };
    if !py::eq(&held()?, &json!(1)) || !py::eq(&at(&a, "lastQuiet")?, &json!("account")) {
        out.push(format!(
            "own sound: {} sound(s) held, for {}; not one, for the account",
            py::str(&held()?),
            py::repr(&at(&a, "lastQuiet")?)
        ));
    }
    Ok(out)
}

/// `quiet_problems(before, during, after)`: in quiet hours no sound plays and no notice shows; without them it
/// plays again.
pub fn quiet_problems(before: &Value, during: &Value, after: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let held = py::sub(&get0(&sound(during)?, "held")?, &get0(&sound(before)?, "held")?)?;
    let last_quiet = || -> Result<Value> { at(&sound(during)?, "lastQuiet") };
    if !py::eq(&at(during, "sounds")?, &at(before, "sounds")?)
        || !py::eq(&held, &json!(2))
        || !py::eq(&last_quiet()?, &json!("hours"))
    {
        out.push(format!(
            "quiet: in quiet hours {} sound(s) played and {} were held ({}); not 0 and 2, for the hours",
            py::str(&py::sub(&get0(during, "sounds")?, &get0(before, "sounds")?)?),
            py::str(&held),
            py::repr(&last_quiet()?)
        ));
    }
    if !py::eq(&at(during, "notices")?, &at(before, "notices")?) {
        out.push("quiet: in quiet hours a notice was shown".into());
    }
    let played = || -> Result<Value> { py::sub(&get0(after, "sounds")?, &get0(during, "sounds")?) };
    if !py::eq(&played()?, &json!(2)) {
        out.push(format!(
            "quiet: without quiet hours {} sound(s), not 2",
            py::str(&played()?)
        ));
    }
    Ok(out)
}

/// `backup_problems(backup)`: the backup holds the sound, the volume, the quiet rules and each account's own
/// sound.
pub fn backup_problems(backup: &str) -> Result<Vec<String>> {
    let Ok(data) = loads(backup) else {
        return Ok(vec!["backup: the backup is not JSON".into()]);
    };
    let settings = attr_get(&data, "settings")?.unwrap_or(&EMPTY);
    let sound = attr_get(settings, "sound")?.unwrap_or(&EMPTY);
    let want = json!({"name": "bell", "volume": 40, "accounts": {A: "off", B: "pop"}});
    let mut got = Map::new();
    for key in ["name", "volume", "accounts"] {
        got.insert(key.into(), attr_get(sound, key)?.cloned().unwrap_or(Value::Null));
    }
    let got = Value::Map(got);
    let mut out = Vec::new();
    if !py::eq(&got, &want) {
        out.push(format!(
            "backup: its sound is {}, not {}",
            py::str(&got),
            py::str(&want)
        ));
    }
    let keys: Vec<Value> = match sound {
        Value::Map(map) => map.keys().map(|k| json!(k)).collect(),
        _ => Vec::new(),
    };
    let rules = ["quietFullscreen", "quietInFront", "quietFrom", "quietTo"];
    if !rules.iter().all(|r| keys.iter().any(|k| k.as_str() == Some(r))) {
        out.push(format!(
            "backup: the quiet rules are not in it ({})",
            list(&sorted(keys)?.iter().map(py::repr).collect::<Vec<_>>())
        ));
    }
    Ok(out)
}

/// `open_pages(port)`: the browser's open pages, from its DevTools endpoint (127.0.0.1).
pub fn open_pages(port: u16) -> Result<String> {
    let bytes = http::get(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    String::from_utf8(bytes).map_err(|e| Error::Value(format!("'utf-8' codec can't decode the answer: {e}")))
}

/// DevTools also lists workers and other targets that cannot be the settings tab.
pub(crate) fn page_urls(pages: &Value) -> Result<Vec<Value>> {
    Ok(py::iter_of(pages)?
        .into_iter()
        .filter(|target| get_none(target, "type").as_str() == Some("page"))
        .filter_map(|target| get(&target, "url").cloned())
        .collect())
}

fn urls(port: u16) -> Result<Vec<Value>> {
    page_urls(&loads(&open_pages(port)?)?)
}

/// The hour and minute of the clock here (`time.localtime()`).
pub fn local_hour_minute() -> (i64, i64) {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTime {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(time: *mut SystemTime);
        }
        let mut now = SystemTime::default();
        // SAFETY: `now` is a valid SYSTEMTIME for the answer.
        unsafe { GetLocalTime(&mut now) };
        (now.hour as i64, now.minute as i64)
    }
    #[cfg(unix)]
    {
        // SAFETY: time() and localtime_r() are given valid places for their answers.
        unsafe {
            let now = libc::time(std::ptr::null_mut());
            let mut tm: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut tm);
            (tm.tm_hour as i64, tm.tm_min as i64)
        }
    }
}

/// What a page script answered as JSON (`json.loads(value or default)`).
fn json_of(value: &Value, default: &str) -> Result<Value> {
    loads_or(value, default)
}

fn steps(
    page: &mut Option<Page>,
    browser: &Path,
    profile: &Path,
    work: &Path,
    gmail: &Gmail,
    imap: &ImapServer,
    report: &mut Steps,
) -> Result<()> {
    let mut uid = 20;
    let mut new_mail = |imap: &ImapServer| {
        uid += 1;
        imap.state().messages.push((
            uid,
            imap_date(py::time() + 2.0),
            headers("gina@example.com", &format!("Note {uid}")),
        ));
        py::sleep(2.5);
    };

    *page = Some(Page::new(
        browser,
        profile,
        gmail.port,
        imap.port,
        &work.join("unused.json"),
        &[],
    )?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    for (email, password) in [(A, PASSWORD_A), (B, PASSWORD_B)] {
        if py::truthy(&p.ask("addImapAccount", &[mailbox_edit("", email, password, "")])?) {
            return Err(Error::Runtime(format!("the mailbox {email} was not added")));
        }
    }
    // an account of the list, and one of the mailboxes in the list as well
    p.ask(
        "importGoogleAccounts",
        &[json!([{"email": LISTED, "alias": "", "password": ""}, {"email": A, "alias": "", "password": ""}])],
    )?;
    p.look()?;
    p.send("setNotify", &[json!(true)])?;

    let mut seen = json_of(&p.run(TAB_SCRIPT)?, "{}")?;
    p.run("location.hash = '#manage/alerts'; location.reload(); 1")?;
    py::sleep(2.5);
    let reloaded = p.run(
        "JSON.stringify([...document.querySelectorAll('#page .panel')].filter((p) => !p.hidden).map((p) => p.id))",
    )?;
    // `seen["reloaded"] = page.run(...)`, then `json.loads(seen["reloaded"] or "[]")`: the item assignment Python
    // refuses for what is not a dict comes before the text is read as JSON
    match &seen {
        Value::Map(_) => {}
        Value::List(_) => {
            return Err(crate::common::type_error(
                "list indices must be integers or slices, not str",
            ))
        }
        other => {
            return Err(crate::common::type_error(format!(
                "'{}' object does not support item assignment",
                crate::common::type_name(other)
            )))
        }
    }
    let reloaded = json_of(&reloaded, "[]")?;
    if let Some(map) = seen.as_object_mut() {
        map.insert("reloaded".into(), reloaded);
    }
    report.report("tabs", tabs_problems(&seen), &py::str(&seen));

    p.run("location.hash = '#manage/accounts'; 1")?;
    py::sleep(0.8);
    let rows = json_of(
        &p.run("JSON.stringify([...document.querySelectorAll('#list .item')].map((item) => item.dataset.email))")?,
        "[]",
    )?;
    // `page.run(...) or ""`
    let text = py::or_else(p.run("document.body.innerText")?, json!(""));
    report.report("one list", list_problems(&rows, &text)?, &py::str(&rows));

    p.run(&format!("location.href = {}; 1", py::dumps(&json!(MENU_URL))))?;
    py::sleep(2.5);
    let before = urls(p.port)?;
    p.run("document.getElementById('gear').click(); 1")?;
    py::sleep(2.0);
    let after = urls(p.port)?;
    let found = settings_problems(&before, &after)?;
    report.report("settings", found, "open the M-Notifier settings page from the menu");
    // back to the page (a change of the part after # alone would not load it again)
    p.run(&format!(
        "location.replace({}); location.reload(); 1",
        py::dumps(&json!(format!("{MENU_URL}#manage")))
    ))?;
    py::sleep(2.5);

    let mut heard = Map::new();
    for name in std::iter::once("system").chain(MADE) {
        p.send("previewSound", &[json!(name), json!(50)])?;
        let state = p.state()?;
        heard.insert(name.into(), at(&sound(&state)?, "last")?);
    }
    p.send("setSound", &[json!("bell"), json!(40)])?;
    let state = p.state()?;
    let found = sounds_problems(&state, &heard, &sound(&state)?)?;
    let names = crate::common::len(attr_get(&sound(&state)?, "names")?.unwrap_or(&NO_ITEMS))?;
    report.report(
        "sounds",
        found,
        &format!("{names} made sounds, kept {}", py::str(&at(&sound(&state)?, "name")?)),
    );

    p.send("setAccountSound", &[json!(A), json!("off")])?;
    p.send("setAccountSound", &[json!(B), json!("pop")])?;
    let before_state = p.state()?;
    new_mail(imap);
    let after_state = p.look()?;
    let found = own_problems(&before_state, &after_state)?;
    report.report(
        "own sound",
        found,
        &format!(
            "sounds {} -> {}, last {}",
            py::str(&at(&before_state, "sounds")?),
            py::str(&at(&after_state, "sounds")?),
            py::repr(&at(&sound(&after_state)?, "last")?)
        ),
    );

    p.send("setAccountSound", &[json!(A), json!("")])?;
    let (hour, minute) = local_hour_minute();
    let minute = hour * 60 + minute;
    p.send(
        "setQuiet",
        &[
            json!({"fullscreen": true, "front": true, "from": (minute - 30).rem_euclid(1440),
                 "to": (minute + 30).rem_euclid(1440)}),
        ],
    )?;
    let before_state = p.state()?;
    new_mail(imap);
    let during = p.look()?;
    p.send(
        "setQuiet",
        &[json!({"fullscreen": true, "front": true, "from": -1, "to": -1})],
    )?;
    new_mail(imap);
    let after_state = p.look()?;
    let found = quiet_problems(&before_state, &during, &after_state)?;
    report.report(
        "quiet",
        found,
        &format!(
            "held {} -> {}, sounds after {}",
            py::str(&at(&sound(&before_state)?, "held")?),
            py::str(&at(&sound(&during)?, "held")?),
            py::str(&at(&after_state, "sounds")?)
        ),
    );

    p.send("setAccountSound", &[json!(A), json!("off")])?;
    let backup = p.ask("exportBackup", &[json!(false), json!("")])?;
    report.report(
        "backup",
        backup_problems(&json_text(&backup)?)?,
        "the sound settings in the backup",
    );
    if let Some(p) = page.take() {
        p.close()?;
    }
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-settings-", work)?;
    let mut report = Steps::new(out);
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(A, PASSWORD_A, "", None)?;
    imap.state().users.insert(B.into(), PASSWORD_B.into());
    let mut page: Option<Page> = None;
    let result = steps(&mut page, browser, &profile, work, &gmail, &imap, &mut report);
    let failed = match result {
        Ok(()) => None,
        Err(e)
            if caught(
                &e,
                &[
                    "OSError",
                    "RuntimeError",
                    "ValueError",
                    "KeyError",
                    "TypeError",
                    "AttributeError",
                ],
            ) =>
        {
            report.problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if let Some(Page { mut proc, port, ws }) = page {
        close_finally(&mut proc, port, ws, &profile)?;
    }
    files::rmtree(&profile);
    match failed {
        Some(e) => Err(e),
        None => Ok(report.problems),
    }
}

/// `main()` after the command line.
pub fn main(browser: &Path, work: &Path, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(work) {
        return ended(err, &e.into());
    }
    match run(&thoron_common::paths::resolve(browser), work, out) {
        Ok(problems) => verdict(out, &problems, "MAIL SETTINGS CHECK"),
        Err(e) => ended(err, &e),
    }
}
