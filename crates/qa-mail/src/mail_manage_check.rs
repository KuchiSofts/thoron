// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-manage-check`: Thoron M-Notifier's accounts in the person's order, its mailboxes and the
//! accounts of its list edited, and its backup saved by the browser into a file, checked end to end and offline
//! (ROADMAP P5.81). The whole text is [`crate::texts::MAIL_MANAGE_DOC`]. The notifier's own page (#manage) and
//! the two made-up mailboxes are in thoron-qa (`mail_manage_check`).

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value, NULL};
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_check::Gmail;
use thoron_qa::mail_imap_check::{profile_text, ImapServer};
use thoron_qa::mail_manage_check::{mailbox_edit, Page, A, B, PASSWORD_A, PASSWORD_B};
use thoron_qa::{files, py};

use crate::common::{
    account_of, accounts_of, attr_get, caught, close_finally, ended, get, get_none, get_or, json_text, list, loads,
    pget, sorted, tuple, verdict, Steps, EMPTY, NO_ITEMS,
};

pub const NEW_PASSWORD: &str = "made-up-pass-a3";
pub const RENAMED: &str = "carol.new@example.com";
pub const PASSPHRASE: &str = "correct horse battery";
pub const LIST_PASSWORD: &str = "not an app password";
pub const APP_PASSWORD: &str = "abcd efgh ijkl mnop";
pub const WEBMAIL: &str = "https://mail.example.com/";
/// Gmail's own domain: the made-up Gmail addresses (Gmail's own rules: no dots, an app password) are written as
/// parts.
pub const GMAIL: &str = "gmail.com";

pub fn erin() -> String {
    format!("erin@{GMAIL}")
}

pub fn erin_w() -> String {
    format!("erin.w@{GMAIL}")
}

pub fn erin_w_dotless() -> String {
    format!("erinw@{GMAIL}")
}

pub fn fay() -> String {
    format!("fay@{GMAIL}")
}

/// `emails(state)`: the accounts' addresses, in the list's order.
pub fn emails(state: &Value) -> Result<Vec<Value>> {
    accounts_of(state)?.iter().map(|a| pget(a, "email")).collect()
}

fn reprs(values: &[Value]) -> String {
    list(&values.iter().map(py::repr).collect::<Vec<_>>())
}

fn are(values: &[Value], want: &[&str]) -> bool {
    values.len() == want.len() && values.iter().zip(want).all(|(v, w)| py::eq(v, &json!(w)))
}

/// `account(state, email)`: the account of that address ({} when there is none).
pub fn account(state: &Value, email: &str) -> Result<Value> {
    account_of(state, email)
}

fn unread_and_problem(found: &Value) -> String {
    tuple(&[
        py::repr(get_none(found, "unread")),
        py::repr(get_none(found, "problem")),
    ])
}

/// `order_problems(after_set, after_arrow, after_drag, after_restart)`: the list follows each change of order.
pub fn order_problems(
    after_set: &[Value],
    after_arrow: &[Value],
    after_drag: &[Value],
    after_restart: &[Value],
) -> Vec<String> {
    let mut out = Vec::new();
    for (name, got, want) in [
        ("set", after_set, [B, A]),
        ("arrow", after_arrow, [A, B]),
        ("drag", after_drag, [B, A]),
        ("restart", after_restart, [B, RENAMED]),
    ] {
        if !are(got, &want) {
            out.push(format!(
                "order: after the {name} the list is {}, not {}",
                reprs(got),
                crate::common::texts(&want)
            ));
        }
    }
    out
}

/// `refused_problems(answer, state)`: an edit with a wrong password is refused and changes nothing.
pub fn refused_problems(answer: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(answer, &json!("sign-in")) {
        out.push(format!(
            "refused: a wrong password was answered {}, not 'sign-in'",
            py::repr(answer)
        ));
    }
    let found = &account(state, A)?;
    if !py::eq(get_none(found, "unread"), &json!(3)) || py::truthy(get_none(found, "problem")) {
        out.push(format!(
            "refused: afterwards the mailbox is {}, not (3, '')",
            unread_and_problem(found)
        ));
    }
    Ok(out)
}

/// `password_problems(before, answer, after, files)`: the new password is signed in to and kept, and is nowhere
/// as it is.
pub fn password_problems(before: &Value, answer: &Value, after: &Value, files: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(get_none(&account(before, A)?, "problem"), &json!("sign-in")) {
        out.push(
            "password: with its password changed at the server, the mailbox did not say the sign-in failed".into(),
        );
    }
    // read in the condition, or else in the message: either way Python reads it here
    let now = &account(after, A)?;
    if py::truthy(answer) || py::truthy(get_none(now, "problem")) || !py::eq(get_none(now, "unread"), &json!(3)) {
        out.push(format!(
            "password: the edit was answered {} and the mailbox is {}",
            py::repr(answer),
            unread_and_problem(now)
        ));
    }
    if files.contains(NEW_PASSWORD) {
        out.push("password: the new password is in the profile's files as it is".into());
    }
    if py::dumps(after).contains(NEW_PASSWORD) {
        out.push("password: the page was given the password".into());
    }
    Ok(out)
}

/// `renamed_problems(answer, state)`: a new address takes its password, place and watching along.
pub fn renamed_problems(answer: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy(answer) {
        out.push(format!("renamed: the edit was answered {}", py::repr(answer)));
    }
    let found = &account(state, RENAMED)?;
    let listed = emails(state)?;
    if py::contains(&listed, &json!(A)) || !py::truthy(found) {
        out.push(format!("renamed: the list is {}", reprs(&listed)));
    } else if py::truthy(get_none(found, "problem")) || !py::eq(get_none(found, "unread"), &json!(3)) {
        out.push(format!(
            "renamed: the mailbox's password did not come along: {}",
            unread_and_problem(found)
        ));
    } else if !matches!(get(found, "watched"), Some(Value::Bool(false))) {
        out.push("renamed: the mailbox was not watched, and is watched under its new address".into());
    }
    if !are(&listed, &[B, RENAMED]) {
        out.push(format!("renamed: its place in the order was lost: {}", reprs(&listed)));
    }
    Ok(out)
}

/// `webmail_problems(answer, state)`: only the mail page changed, without signing in again.
pub fn webmail_problems(answer: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if py::truthy(answer) {
        out.push(format!(
            "webmail: changing only the mail page was answered {} (signed in again?)",
            py::repr(answer)
        ));
    }
    let found = &account(state, RENAMED)?;
    let server = get_or(found, "server", &EMPTY);
    if !py::eq(attr_get(server, "webmail")?.unwrap_or(&Value::Null), &json!(WEBMAIL)) {
        out.push(format!(
            "webmail: the mail page is {}",
            py::str(get_none(found, "server"))
        ));
    }
    Ok(out)
}

/// `{a.get("email"): a for a in accounts}`: each address once, at its first place, with its last account.
fn by_email(accounts: &Value) -> Result<Vec<(Value, Value)>> {
    let mut out: Vec<(Value, Value)> = Vec::new();
    for a in py::iter_of(accounts)? {
        let key = pget(&a, "email")?;
        py::hashable(&key)?;
        match out.iter_mut().find(|(k, _)| py::eq(k, &key)) {
            Some(slot) => slot.1 = a,
            None => out.push((key, a)),
        }
    }
    Ok(out)
}

/// `list_problems(answers, state, backup)`: an account of the list edited, another's address refused, an app
/// password that makes it a mailbox.
pub fn list_problems(answers: &Map, state: &Value, backup: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let want = json!({"imported": 2, "renamed": "", "taken": "exists", "app": ""});
    for (name, value) in want.as_object().into_iter().flatten() {
        let given = answers.get(name).unwrap_or(&NULL);
        if !py::eq(given, value) {
            out.push(format!("list: {name} is {}, not {}", py::repr(given), py::repr(value)));
        }
    }
    let listed = by_email(attr_get(state, "wanted")?.unwrap_or(&NO_ITEMS))?;
    let find = |email: &str| listed.iter().find(|(k, _)| py::eq(k, &json!(email))).map(|(_, a)| a);
    let wanted = find(&erin_w()).cloned().unwrap_or_else(|| EMPTY.clone());
    if find(&erin()).is_some()
        || !py::eq(get_none(&wanted, "alias"), &json!("Erin W"))
        || !py::truthy(get_none(&wanted, "password"))
    {
        let keys = sorted(listed.iter().map(|(k, _)| k.clone()).collect())?;
        out.push(format!(
            "list: after the edit the list is {}, the account {}",
            reprs(&keys),
            py::str(&wanted)
        ));
    }
    let shown = py::dumps(state);
    for secret in [LIST_PASSWORD, APP_PASSWORD, &APP_PASSWORD.replace(' ', "")] {
        if shown.contains(secret) {
            out.push("list: the page was given a password".into());
        }
    }
    let boxes = match loads(backup) {
        Ok(data) => attr_get(&data, "accounts")?.cloned().unwrap_or(Value::List(Vec::new())),
        Err(_) => Value::List(Vec::new()),
    };
    // `any(b.get("email") == ERIN_W and b.get("host") == "imap.gmail.com" for b in boxes)`
    let mut made = false;
    for b in py::iter_of(&boxes)? {
        if py::eq(&pget(&b, "email")?, &json!(erin_w())) && py::eq(&pget(&b, "host")?, &json!("imap.gmail.com")) {
            made = true;
            break;
        }
    }
    if !made {
        out.push("list: a new app password did not make the account a mailbox".into());
    }
    Ok(out)
}

// SealBackup limits the input to 4 MiB. SealedDict allows twice that for the JSON file.
const MAX_BACKUP_BYTES: usize = 4 * 1024 * 1024;

/// Check the file layout written by SealBackup. Only opening the backup verifies the tag.
fn sealed_backup(file: &Value) -> bool {
    let bytes = |field| {
        get(file, field)
            .and_then(Value::as_str)
            .and_then(|text| thoron_common::base64::decode_text(text, true).ok())
            .map(|data| data.len())
    };
    // Extra fields could carry account details outside the sealed data.
    matches!(file, Value::Map(fields) if fields.len() == 10)
        && get_none(file, "format").as_str() == Some("thoron-m-notifier-backup")
        && matches!(get(file, "sealed"), Some(Value::Bool(true)))
        && get_none(file, "kdf").as_str() == Some("scrypt")
        && [("version", 1), ("n", 32768), ("r", 8), ("p", 1)]
            .iter()
            .all(|(field, expected)| get_none(file, field).int_value() == Some(*expected))
        && bytes("salt") == Some(16)
        && bytes("nonce") == Some(12)
        // The encrypted backup must have content in addition to the 16-byte tag.
        && bytes("data").is_some_and(|len| (17..=MAX_BACKUP_BYTES + 16).contains(&len))
}

/// `saved_problems(answer, text, page_answer, sealed)`: the backup saved into a file holds it all, with the order;
/// through the page's button, sealed, it shows nothing.
pub fn saved_problems(answer: &Value, text: &str, page_answer: &str, sealed: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(attr_get(answer, "error")?.unwrap_or(&Value::Null), &json!(""))
        || !py::eq(get_none(answer, "name"), &json!("saved.json"))
    {
        out.push(format!("saved: the save was answered {}", py::str(answer)));
    }
    let Ok(backup) = loads(text) else {
        out.push(format!(
            "saved: the file is not a backup ({} bytes)",
            text.chars().count()
        ));
        return Ok(out);
    };
    // `sorted(b.get("email") for b in backup.get("accounts", []))`
    let mut boxes = Vec::new();
    for b in py::iter_of(attr_get(&backup, "accounts")?.unwrap_or(&NO_ITEMS))? {
        boxes.push(pget(&b, "email")?);
    }
    let boxes = sorted(boxes)?;
    let holds_both = [B, RENAMED].iter().all(|e| py::contains(&boxes, &json!(e)));
    if !py::eq(get_none(&backup, "format"), &json!("thoron-m-notifier-backup")) || !holds_both {
        out.push(format!("saved: the file holds the mailboxes {}", reprs(&boxes)));
    }
    let settings = attr_get(&backup, "settings")?.unwrap_or(&EMPTY);
    let order = attr_get(settings, "accountOrder")?.unwrap_or(&NO_ITEMS);
    // `[:2]`: a text slices as well, and is no list
    if !py::eq(&py::slice_to(order, 2)?, &json!([B, RENAMED])) {
        out.push(format!(
            "saved: the file's order is {}",
            py::str(get_none(settings, "accountOrder"))
        ));
    }
    if !page_answer.contains("saved.json") {
        out.push(format!(
            "saved: through the page's button the page said {}",
            thoron_common::python::repr(page_answer)
        ));
    }
    if sealed.len() > 2 * MAX_BACKUP_BYTES {
        out.push("saved: the sealed backup exceeds the file size limit".into());
        return Ok(out);
    }
    let Ok(sealed_file) = loads(sealed) else {
        out.push("saved: through the page's button the file is not a backup".into());
        return Ok(out);
    };
    // Check decoded strings too, so a JSON escape cannot hide an address or a password.
    let decoded = py::compact(&sealed_file);
    let exposed = [
        A,
        B,
        RENAMED,
        &erin(),
        &erin_w(),
        &erin_w_dotless(),
        &fay(),
        PASSWORD_A,
        PASSWORD_B,
        NEW_PASSWORD,
        LIST_PASSWORD,
        APP_PASSWORD,
        &APP_PASSWORD.replace(' ', ""),
        PASSPHRASE,
    ]
    .iter()
    .any(|detail| sealed.contains(detail) || decoded.contains(detail));
    if !sealed_backup(&sealed_file) || exposed {
        out.push("saved: the sealed backup has invalid fields or exposes account details".into());
    }
    Ok(out)
}

/// `unwritable_problems(answer, target)`: a file that cannot be written is told, and nothing is left there.
pub fn unwritable_problems(answer: &Value, target: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(attr_get(answer, "error")?.unwrap_or(&Value::Null), &json!("write")) {
        out.push(format!(
            "unwritable: a file that cannot be written was answered {}",
            py::str(answer)
        ));
    }
    if target.exists() {
        out.push("unwritable: something was left where the file could not be written".into());
    }
    Ok(out)
}

/// The two mailboxes added; a RuntimeError when the page did not take them.
pub fn add_both(page: &mut Page) -> Result<()> {
    let mut added = Vec::new();
    for (a, p) in [(A, PASSWORD_A), (B, PASSWORD_B)] {
        added.push(page.ask("addImapAccount", &[mailbox_edit("", a, p, "")])?);
    }
    if !(added.len() == 2 && added.iter().all(|a| py::eq(a, &json!("")))) {
        return Err(Error::Runtime(format!(
            "the two mailboxes were not added: {}",
            reprs(&added)
        )));
    }
    Ok(())
}

/// A file's text when it is there, "" when it is not.
fn read_if_there(path: &Path) -> Result<String> {
    if path.exists() {
        Ok(files::read_text(path)?)
    } else {
        Ok(String::new())
    }
}

#[allow(clippy::too_many_arguments)]
fn steps(
    page: &mut Option<Page>,
    browser: &Path,
    profile: &Path,
    saved: &Path,
    unwritable: &Path,
    gmail: &Gmail,
    imap: &ImapServer,
    report: &mut Steps,
) -> Result<()> {
    *page = Some(Page::new(browser, profile, gmail.port, imap.port, saved, &[])?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    add_both(p)?;
    p.look()?;
    p.send("setOrder", &[json!([B, A])])?;
    let after_set = emails(&p.state()?)?;
    p.arrow(A, -1)?;
    let after_arrow = emails(&p.state()?)?;
    p.drag(B, A)?;
    let after_drag = emails(&p.state()?)?;

    let answer = p.ask("editImapAccount", &[mailbox_edit(A, A, "not-the-password", "")])?;
    let state = p.look()?;
    report.report(
        "refused",
        refused_problems(&answer, &state)?,
        &format!("answer {}", py::repr(&answer)),
    );

    imap.state().users.insert(A.into(), NEW_PASSWORD.into());
    let before = p.look()?;
    let answer = p.ask("editImapAccount", &[mailbox_edit(A, A, NEW_PASSWORD, "")])?;
    let after = p.look()?;
    py::sleep(1.5); // the profile writes its settings a moment later
    report.report(
        "password",
        password_problems(&before, &answer, &after, &profile_text(profile))?,
        &format!(
            "answer {}, problem before {}",
            py::repr(&answer),
            py::repr(get_none(&account(&before, A)?, "problem"))
        ),
    );

    p.send("setWatched", &[json!(A), json!(false)])?;
    imap.state().users.insert(RENAMED.into(), NEW_PASSWORD.into());
    let answer = p.ask("editImapAccount", &[mailbox_edit(A, RENAMED, "", "")])?;
    let state = p.look()?;
    report.report(
        "renamed",
        renamed_problems(&answer, &state)?,
        &format!("answer {}, list {}", py::repr(&answer), reprs(&emails(&state)?)),
    );

    // the server would refuse a sign-in now: only the mail page changes, so none is made
    imap.state().users.insert(RENAMED.into(), "changed-meanwhile".into());
    let answer = p.ask("editImapAccount", &[mailbox_edit(RENAMED, RENAMED, "", WEBMAIL)])?;
    let state = p.state()?;
    imap.state().users.insert(RENAMED.into(), NEW_PASSWORD.into());
    report.report(
        "webmail",
        webmail_problems(&answer, &state)?,
        &format!("answer {}", py::repr(&answer)),
    );

    let mut answers = Map::new();
    let imported = p.ask(
        "importGoogleAccounts",
        &[json!([{"email": erin(), "alias": "Erin", "password": LIST_PASSWORD},
                 {"email": fay(), "alias": "Fay", "password": ""}])],
    )?;
    answers.insert(
        "imported".into(),
        attr_get(&imported, "google")?.cloned().unwrap_or(Value::Null),
    );
    let renamed = p.ask(
        "editGoogleAccount",
        &[json!({"before": erin(), "email": erin_w(), "alias": "Erin W", "password": ""})],
    )?;
    answers.insert("renamed".into(), renamed);
    let taken = p.ask(
        "editGoogleAccount",
        &[json!({"before": fay(), "email": erin_w_dotless(), "alias": "Fay", "password": ""})],
    )?;
    answers.insert("taken".into(), taken);
    let app = p.ask(
        "editGoogleAccount",
        &[json!({"before": erin_w(), "email": erin_w(), "alias": "Erin W", "password": APP_PASSWORD})],
    )?;
    answers.insert("app".into(), app);
    let state = p.state()?;
    let backup = p.ask("exportBackup", &[json!(false), json!("")])?;
    let found = list_problems(&answers, &state, &json_text(&backup)?)?;
    report.report("list", found, &py::str(&Value::Map(answers)));

    let answer = p.ask("saveBackup", &[json!(false), json!("")])?;
    let text = read_if_there(saved)?;
    let said = p.save_with_button(PASSPHRASE)?;
    let sealed = read_if_there(saved)?;
    report.report(
        "saved",
        saved_problems(&answer, &text, &said, &sealed)?,
        &format!(
            "answer {}, {} then {} bytes, the page said {}",
            py::str(&answer),
            text.chars().count(),
            sealed.chars().count(),
            thoron_common::python::repr(&said)
        ),
    );
    if let Some(p) = page.take() {
        p.close()?;
    }

    *page = Some(Page::new(browser, profile, gmail.port, imap.port, unwritable, &[])?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    // the two mailboxes first; the account of the list that became a mailbox comes after them
    let after_restart: Vec<Value> = emails(&p.look()?)?.into_iter().take(2).collect();
    report.report(
        "order",
        order_problems(&after_set, &after_arrow, &after_drag, &after_restart),
        &format!(
            "{} -> arrow {} -> drag {}; after a restart {}",
            reprs(&after_set),
            reprs(&after_arrow),
            reprs(&after_drag),
            reprs(&after_restart)
        ),
    );
    let answer = p.ask("saveBackup", &[json!(false), json!("")])?;
    report.report(
        "unwritable",
        unwritable_problems(&answer, unwritable)?,
        &format!("answer {}", py::str(&answer)),
    );
    if let Some(p) = page.take() {
        p.close()?;
    }
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-manage-", work)?;
    let folder = files::mkdtemp("mail-manage-files-", work)?;
    let saved = folder.join("saved.json");
    let unwritable = folder.join("no-such-folder").join("saved.json");
    let mut report = Steps::new(out);
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(A, PASSWORD_A, "", None)?;
    imap.state().users.insert(B.into(), PASSWORD_B.into());
    let mut page: Option<Page> = None;
    let result = steps(
        &mut page,
        browser,
        &profile,
        &saved,
        &unwritable,
        &gmail,
        &imap,
        &mut report,
    );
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
    files::rmtree(&folder);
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
        Ok(problems) => verdict(out, &problems, "MAIL MANAGE CHECK"),
        Err(e) => ended(err, &e),
    }
}
