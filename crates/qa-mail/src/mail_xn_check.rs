// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-xn-check`: Thoron M-Notifier reads X-notifier's file of accounts, checked end to end and
//! offline (ROADMAP P5.80). The file is written by thoron-qa-checks' `xn_file` with made-up accounts. The whole
//! text is [`crate::texts::MAIL_XN_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value, NULL};
use thoron_qa::error::Result;
use thoron_qa::mail_check::{feed, Gmail, MENU_URL};
use thoron_qa::mail_imap_check::{profile_text, ImapServer, Page};
use thoron_qa::{files, http, py};
use thoron_qa_checks::xn_file;

use crate::common::{
    at, attr_get, caught, ended, get, get_none, list, loads, sorted, text_of, tuple, verdict, Steps, EMPTY, NO_ITEMS,
};
use crate::texts::STATE_TEXT;

pub const PASSPHRASE: &str = "made-up passphrase";
pub const GMAIL: &str = "gmail.com";
pub const LISTED: &str = "alice@example.com";
pub const LISTED_NAME: &str = "Work";
/// Written without "@": a Gmail address.
pub const BARE_USER: &str = "thoronchecknosuchuser";
pub const BOX: &str = "carol@example.com";
/// The shape of an app password: 16 letters.
pub const APP_PASSWORD: &str = "abcd efgh ijkl mnop";
pub const PASSWORDS: [&str; 2] = ["made-up-password-1", "made-up-password-2"];
pub const ACCOUNTS: [(&str, &str, &str); 5] = [
    ("gmail", LISTED, PASSWORDS[0]),
    ("gmail", BARE_USER, PASSWORDS[1]),
    ("gmail", BOX, APP_PASSWORD),
    ("app_forums", "bob", "made-up-password-3"),
    ("scripts", "dave", "made-up-password-4"),
];
/// Twelve Google accounts (the M-Notifier once stopped after ten).
pub const MANY: usize = 12;

/// The preferences of the file: its sound, and a name and a switch of the listed account.
pub fn preferences() -> Vec<(String, i64, String)> {
    vec![
        ("soundUrl".into(), 0, String::new()),
        (format!("accounts.[gmail#{LISTED}].alias"), 0, LISTED_NAME.into()),
        (format!("accounts.[gmail#{LISTED}].enabled"), 2, "true".into()),
    ]
}

/// `the_file()`: X-notifier's file of the made-up accounts, sealed with [`PASSPHRASE`].
pub fn the_file() -> String {
    let prefs = preferences();
    let prefs: Vec<(&str, i64, &str)> = prefs.iter().map(|(n, k, v)| (n.as_str(), *k, v.as_str())).collect();
    xn_file::write(&ACCOUNTS, PASSPHRASE, xn_file::TOKEN, &prefs)
}

fn bare() -> String {
    format!("{BARE_USER}@{GMAIL}")
}

/// `wanted(state)`: the list the M-Notifier keeps, by address (a KeyError for an entry without one).
pub fn wanted(state: &Value) -> Result<Vec<(Value, Value)>> {
    let mut out: Vec<(Value, Value)> = Vec::new();
    // `state.get("wanted", [])`, each `w["email"]` a key that must hash
    let all = attr_get(state, "wanted")?.cloned().unwrap_or_else(|| NO_ITEMS.clone());
    for w in &py::iter_of(&all)? {
        let key = py::hashable(at(w, "email")?)?.clone();
        match out.iter_mut().find(|(k, _)| py::eq(k, &key)) {
            Some(slot) => slot.1 = w.clone(),
            None => out.push((key, w.clone())),
        }
    }
    Ok(out)
}

fn find<'a>(listed: &'a [(Value, Value)], email: &str) -> Option<&'a Value> {
    listed.iter().find(|(k, _)| py::eq(k, &json!(email))).map(|(_, w)| w)
}

/// `sorted(wanted(state))`: the list's addresses, sorted.
pub fn sorted_wanted(state: &Value) -> Result<Vec<Value>> {
    sorted(wanted(state)?.into_iter().map(|(k, _)| k).collect())
}

fn reprs(values: &[Value]) -> String {
    list(&values.iter().map(py::repr).collect::<Vec<_>>())
}

/// `wrong_problems(said, state)`: a wrong passphrase is told, and nothing is taken.
pub fn wrong_problems(said: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `"passphrase" not in said.lower()`: what the page said, as it is
    if !py::text_for(said, "lower")?.to_lowercase().contains("passphrase") {
        out.push(format!(
            "wrong: with a wrong passphrase the page says {}",
            py::repr(said)
        ));
    }
    if py::truthy_of(attr_get(state, "wanted")?) {
        out.push(format!(
            "wrong: accounts were taken all the same: {}",
            reprs(&sorted_wanted(state)?)
        ));
    }
    Ok(out)
}

static NUMBERS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").expect("a valid pattern"));

/// `read_problems(said, state)`: three Google accounts in the list, one a mailbox too, two entries left out.
pub fn read_problems(said: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    // `re.findall(r"\d+", said)`: Python's TypeError for what is not a text
    let text = py::text_for_re(said)?;
    let numbers: Vec<i64> = NUMBERS.find_iter(&text).filter_map(|m| py::int(m.as_str())).collect();
    if numbers != [3, 1, 2] {
        out.push(format!(
            "read: the page says {}, not 3 Google accounts, 1 mailbox and 2 left out",
            py::repr(said)
        ));
    }
    let listed = wanted(state)?;
    let keys = sorted(listed.iter().map(|(k, _)| k.clone()).collect())?;
    let want = sorted(vec![json!(LISTED), json!(bare()), json!(BOX)])?;
    if !py::eq(&Value::List(keys.clone()), &Value::List(want.clone())) {
        out.push(format!("read: the list holds {}, not {}", reprs(&keys), reprs(&want)));
    } else {
        let alias = get_none(find(&listed, LISTED).unwrap_or(&EMPTY), "alias");
        if !py::eq(alias, &json!(LISTED_NAME)) {
            out.push(format!(
                "read: {LISTED} has the name {}, not {}",
                py::repr(alias),
                thoron_common::python::repr(LISTED_NAME)
            ));
        }
        if !listed.iter().all(|(_, w)| py::truthy(get_none(w, "password"))) {
            out.push("read: an account of the list has no password kept".into());
        }
    }
    // `[a for a in state.get("accounts", []) if a.get("imap")]`
    let accounts = attr_get(state, "accounts")?
        .cloned()
        .unwrap_or_else(|| NO_ITEMS.clone());
    let mut owned = Vec::new();
    for a in py::iter_of(&accounts)? {
        if py::truthy_of(attr_get(&a, "imap")?) {
            owned.push(a);
        }
    }
    let boxes: Vec<&Value> = owned.iter().collect();
    let emails: Vec<Value> = boxes.iter().map(|a| at(a, "email").cloned()).collect::<Result<_>>()?;
    if !py::eq(&Value::List(emails.clone()), &json!([BOX])) {
        out.push(format!(
            "read: the mailboxes are {}, not [{}]",
            reprs(&emails),
            thoron_common::python::repr(BOX)
        ));
    } else if py::truthy(get_none(boxes[0], "problem")) {
        out.push(format!(
            "read: the mailbox by app password was not read: {}",
            py::repr(at(boxes[0], "problem")?)
        ));
    }
    Ok(out)
}

/// `secret_problems(kept_text, state_text)`: no password of the file in the profile's settings or the page.
pub fn secret_problems(kept_text: &str, state_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let joined = APP_PASSWORD.replace(' ', "");
    for secret in [PASSWORDS[0], PASSWORDS[1], APP_PASSWORD, &joined] {
        if kept_text.contains(secret) {
            out.push("secret: a password of the file is in the profile's settings as text".into());
        }
        if state_text.contains(secret) {
            out.push("secret: a password of the file is in what the page is told".into());
        }
    }
    out
}

/// `counted_problems(state)`: the accounts Gmail answers for, or read as a mailbox, are counted; the other is
/// not.
pub fn counted_problems(state: &Value) -> Result<Vec<String>> {
    let listed = wanted(state)?;
    let bare = bare();
    let mut out = Vec::new();
    if !py::truthy(get_none(find(&listed, LISTED).unwrap_or(&EMPTY), "counted")) {
        out.push(format!(
            "counted: {LISTED} is signed in at the stand-in for Gmail and is not shown as counted"
        ));
    }
    if !py::truthy(get_none(find(&listed, BOX).unwrap_or(&EMPTY), "counted")) {
        out.push(format!(
            "counted: {BOX} is read as a mailbox and is not shown as counted"
        ));
    }
    let counted = get(find(&listed, &bare).unwrap_or(&EMPTY), "counted");
    if counted.is_none_or(py::truthy) {
        out.push(format!(
            "counted: {bare} is not signed in anywhere and is shown as counted"
        ));
    }
    Ok(out)
}

/// The Google accounts found (those not read over IMAP).
fn google_found(state: &Value) -> Result<usize> {
    let mut n = 0;
    let accounts = attr_get(state, "accounts")?
        .cloned()
        .unwrap_or_else(|| NO_ITEMS.clone());
    for a in &py::iter_of(&accounts)? {
        if !py::truthy_of(attr_get(a, "imap")?) {
            at(a, "email")?;
            n += 1;
        }
    }
    Ok(n)
}

/// `many_problems(state)`: twelve Google accounts are all found.
pub fn many_problems(state: &Value) -> Result<Vec<String>> {
    let found = google_found(state)?;
    if found == MANY {
        return Ok(Vec::new());
    }
    Ok(vec![format!("many: {found} of {MANY} Google accounts were found")])
}

/// `signin_problems(before, other, after)`: "Sign in" opens Google's page with the address, and only for an
/// address of the list.
pub fn signin_problems(before: &[Value], other: &[Value], after: &[Value]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let opened: Vec<&Value> = after.iter().filter(|u| !py::contains(before, u)).collect();
    if other.iter().any(|u| !py::contains(before, u)) {
        out.push("sign-in: a page was opened for an address that is not in the list".into());
    }
    // `u.startswith(...) and "Email=..." in u` of each opened page, as Python reads it
    let email = format!("Email={}", py::quote(LISTED, ""));
    let mut pages = 0;
    for u in &opened {
        if py::text_for(u, "startswith")?.starts_with("https://accounts.google.com/AddSession") && py::in_of(&email, u)?
        {
            pages += 1;
        }
    }
    if pages != 1 {
        out.push(format!(
            "sign-in: Google's page with the address was not opened: {}",
            list(&opened.iter().map(|u| py::repr(u)).collect::<Vec<_>>())
        ));
    }
    Ok(out)
}

/// `kept_problems(state)`: after a restart the list is there, with its passwords.
pub fn kept_problems(state: &Value) -> Result<Vec<String>> {
    let listed = wanted(state)?;
    if listed.len() != 3 || !listed.iter().all(|(_, w)| py::truthy(get_none(w, "password"))) {
        let shown: Vec<String> = listed
            .iter()
            .map(|(e, w)| tuple(&[py::repr(e), py::repr(get_none(w, "password"))]))
            .collect();
        return Ok(vec![format!("kept: after a restart the list is {}", list(&shown))]);
    }
    Ok(Vec::new())
}

/// `{g["email"]: g for g in json.loads(backup).get("google", [])}`; None where Python's `except (ValueError,
/// AttributeError, KeyError, TypeError)` takes it.
fn google_of(backup: &Value) -> Option<Vec<(Value, Value)>> {
    let data = loads(backup.as_str()?).ok()?;
    let entries = attr_get(&data, "google").ok()?.unwrap_or(&NO_ITEMS).clone();
    let entries = entries.into_list()?;
    let mut out: Vec<(Value, Value)> = Vec::new();
    for g in entries {
        // a list or a dict as the key is the comprehension's TypeError, which Python's except takes too
        let key = py::hashable(at(&g, "email").ok()?).ok()?.clone();
        match out.iter_mut().find(|(k, _)| py::eq(k, &key)) {
            Some(slot) => slot.1 = g,
            None => out.push((key, g)),
        }
    }
    Some(out)
}

/// `backup_problems(bare, plain, sealed, after_remove, answer, back)`: the backup holds the list without
/// passwords, with them, and sealed; a removed account comes back from it.
pub fn backup_problems(
    bare: &Value,
    plain: &Value,
    sealed: &Value,
    after_remove: &Value,
    answer: &Value,
    back: &Value,
) -> Result<Vec<String>> {
    let (Some(without), Some(with_them)) = (google_of(bare), google_of(plain)) else {
        return Ok(vec![
            "backup: a backup is not JSON with the list of Google accounts".into()
        ]);
    };
    let mut out = Vec::new();
    let has_password = without
        .iter()
        .any(|(_, g)| g.as_object().is_some_and(|m| m.contains_key("password")));
    if find(&without, LISTED).is_none() || has_password {
        out.push("backup: the backup without passwords lacks the list, or holds a password".into());
    }
    let password = get_none(find(&with_them, LISTED).unwrap_or(&EMPTY), "password");
    if !py::eq(password, &json!(PASSWORDS[0])) {
        out.push("backup: the backup with passwords lacks the list's password".into());
    }
    let sealed = text_of(sealed)?;
    if PASSWORDS.iter().any(|secret| sealed.contains(secret)) || sealed.contains(LISTED) {
        out.push("backup: the sealed backup shows an address or a password".into());
    }
    if find(&wanted(after_remove)?, LISTED).is_some() {
        out.push("backup: the account was not removed".into());
    }
    let error = attr_get(answer, "error")?.unwrap_or(&NULL);
    if py::truthy(error) {
        out.push(format!("backup: reading the backup said {}", py::repr(error)));
    }
    let back = wanted(back)?;
    if !py::truthy(get_none(find(&back, LISTED).unwrap_or(&EMPTY), "password")) {
        out.push("backup: the removed account did not come back with its password".into());
    }
    Ok(out)
}

/// `_pages(port)`: the addresses of the browser's open pages.
pub fn pages(port: u16) -> Result<Vec<Value>> {
    let data = thoron_qa::py::loads_bytes(&http::get(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?)?;
    // `[t.get("url", "") for t in json.loads(...)]`
    let mut out = Vec::new();
    for t in py::iter_of(&data)? {
        out.push(attr_get(&t, "url")?.cloned().unwrap_or_else(|| json!("")));
    }
    Ok(out)
}

/// `_read_file(page, path, passphrase)`: the page made to read `path` as a person would: the passphrase typed,
/// the file chosen. What the page says.
pub fn read_file(page: &mut Page, path: &Path, passphrase: &str) -> Result<Value> {
    page.ws.call(
        "Runtime.evaluate",
        json!({"expression": format!(
            "document.getElementById('backup-state').textContent = '';\
             document.getElementById('backup-pass').value = {}; 1",
            py::dumps(&json!(passphrase))
        )}),
    )?;
    let document = page.ws.call("DOM.getDocument", Value::Null)?;
    let root = at(at(&document, "root")?, "nodeId")?.clone();
    let found = page
        .ws
        .call("DOM.querySelector", json!({"nodeId": root, "selector": "#import-file"}))?;
    let node = at(&found, "nodeId")?.clone();
    page.ws.call(
        "DOM.setFileInputFiles",
        json!({"files": [path.display().to_string()], "nodeId": node}),
    )?;
    let mut said = Value::Null;
    for attempt in 0..12 {
        py::sleep(0.5);
        let reply = page.ws.call(
            "Runtime.evaluate",
            json!({"expression": STATE_TEXT, "returnByValue": true}),
        )?;
        said = attr_get(at(&reply, "result")?, "value")?
            .cloned()
            .unwrap_or_else(|| json!(""));
        if py::truthy(&said) {
            break;
        }
        if attempt == 3 {
            // the browser did not tell the page that a file was chosen
            page.ws.call(
                "Runtime.evaluate",
                json!({"expression": "document.getElementById('import-file').dispatchEvent(new Event('change')); 1"}),
            )?;
        }
    }
    Ok(said)
}

fn steps(
    page: &mut Option<Page>,
    browser: &Path,
    profile: &Path,
    file: &Path,
    gmail: &Gmail,
    imap: &ImapServer,
    report: &mut Steps,
) -> Result<()> {
    *page = Some(Page::new(browser, profile, gmail.port, imap.port)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.ws.call("Page.navigate", json!({"url": format!("{MENU_URL}#manage")}))?;
    py::sleep(2.5);
    p.wait_for_passwords()?;
    let said = read_file(p, file, "not the passphrase")?;
    let state = p.state()?;
    report.report(
        "wrong",
        wrong_problems(&said, &state)?,
        &format!("the page says {}", py::repr(&said)),
    );

    let said = read_file(p, file, PASSPHRASE)?;
    let state = p.look()?;
    let found = read_problems(&said, &state)?;
    let detail = format!(
        "{}; list {}; sign-ins at the mail server {}",
        py::repr(&said),
        reprs(&sorted_wanted(&state)?),
        crate::mail_imap_check::logins_repr(imap)
    );
    report.report("read", found, &detail);
    report.report(
        "secret",
        secret_problems(&profile_text(profile), &py::dumps(&state)),
        "the profile and the page's state",
    );

    gmail
        .state()
        .answers
        .insert(0, (200, feed("Alice@Example.com", 2, &[])));
    let state = p.look()?;
    let found = counted_problems(&state)?;
    let mut counted = Map::new();
    let mut shown: Vec<String> = Vec::new();
    for (e, w) in wanted(&state)? {
        let value = get_none(&w, "counted").clone();
        match e.as_str() {
            Some(key) => {
                counted.insert(key.into(), value);
            }
            None => shown.push(format!("{}: {}", py::repr(&e), py::repr(&value))),
        }
    }
    let detail = if shown.is_empty() {
        py::str(&Value::Map(counted))
    } else {
        let mut all: Vec<String> = counted
            .iter()
            .map(|(k, v)| format!("{}: {}", k.repr(), py::repr(v)))
            .collect();
        all.extend(shown);
        format!("{{{}}}", all.join(", "))
    };
    report.report("counted", found, &detail);

    for index in 0..MANY {
        gmail.state().answers.insert(
            index as i64,
            (200, feed(&format!("user{index}@example.com"), index as i64, &[])),
        );
    }
    py::sleep(0.5);
    p.send("checkNow", &[])?;
    py::sleep(8.0);
    let state = p.state()?;
    let found = many_problems(&state)?;
    report.report("many", found, &format!("{} found", google_found(&state)?));
    for index in 1..MANY {
        gmail.state().answers.remove(&(index as i64));
    }
    gmail.state().answers.insert(0, (200, feed(LISTED, 2, &[])));

    let before = pages(p.port)?;
    p.send("signInGoogle", &[json!("eve@example.com")])?;
    py::sleep(1.5);
    let other = pages(p.port)?;
    p.send("signInGoogle", &[json!(LISTED)])?;
    py::sleep(2.5);
    let after = pages(p.port)?;
    let found = signin_problems(&before, &other, &after)?;
    // `[u[:90] for u in after if u not in before]`
    let mut opened = Vec::new();
    for u in after.iter().filter(|u| !py::contains(&before, u)) {
        opened.push(py::repr(&py::slice_to(u, 90)?));
    }
    report.report("sign-in", found, &list(&opened));

    if let Some(p) = page.take() {
        p.close()?;
    }
    *page = Some(Page::new(browser, profile, gmail.port, imap.port)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    let state = p.look()?;
    report.report("kept", kept_problems(&state)?, &reprs(&sorted_wanted(&state)?));

    let bare = p.ask("exportBackup", &[json!(false), json!("")])?;
    let plain = p.ask("exportBackup", &[json!(true), json!("")])?;
    let sealed = p.ask("exportBackup", &[json!(false), json!(PASSPHRASE)])?;
    p.send("removeGoogleAccount", &[json!(LISTED)])?;
    let after_remove = p.state()?;
    let answer = p.ask("importBackup", &[plain.clone(), json!("")])?;
    let back = p.state()?;
    let found = backup_problems(&bare, &plain, &sealed, &after_remove, &answer, &back)?;
    report.report(
        "backup",
        found,
        &format!("answer {}, list {}", py::str(&answer), reprs(&sorted_wanted(&back)?)),
    );
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-xn-", work)?;
    let name = profile
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let file = profile.parent().unwrap_or(work).join(format!("{name}.xn"));
    files::write_text_newline(&file, &the_file(), "\n")?;
    let mut report = Steps::new(out);
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(BOX, &APP_PASSWORD.replace(' ', ""), "", None)?;
    let mut page: Option<Page> = None;
    let result = steps(&mut page, browser, &profile, &file, &gmail, &imap, &mut report);
    let failed = match result {
        Ok(()) => None,
        Err(e) if caught(&e, &["OSError", "RuntimeError", "ValueError", "KeyError", "TypeError"]) => {
            report.problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if let Some(p) = page {
        p.close()?;
    }
    let _ = std::fs::remove_file(&file);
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
        Ok(problems) => verdict(out, &problems, "MAIL XN CHECK"),
        Err(e) => ended(err, &e),
    }
}
