// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-imap-check`: Thoron M-Notifier's mailboxes by address and password, and its backup, checked
//! end to end and offline (ROADMAP P5.77). The whole text is [`crate::texts::MAIL_IMAP_DOC`]. The mail server,
//! the time as IMAP writes it and the notifier's page are in thoron-qa (`mail_imap_check`).

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value, NULL};
use thoron_qa::error::Result;
use thoron_qa::mail_check::Gmail;
use thoron_qa::mail_imap_check::{headers, imap_date, profile_text, ImapServer, Page};
use thoron_qa::{files, py};

use crate::common::{
    at, attr_get, caught, close_finally, ended, first_of, get, get0, get_none, get_or, json_text, len, loads, sorted,
    text_of, tuple, tuples, verdict, Steps, EMPTY, NO_ITEMS,
};
use crate::common::{first_account, pget};

/// The made-up mailbox, its password, and the passphrase of its sealed backup.
pub const EMAIL: &str = "carol@example.com";
pub const PASSWORD: &str = "made-up-app-pass-7";
pub const PASSPHRASE: &str = "correct horse battery";

/// `mailbox(state)`: the first account read over IMAP; None when there is none.
pub fn mailbox(state: &Value) -> Result<Option<Value>> {
    first_account(state, |a| Ok(py::truthy(&pget(a, "imap")?)))
}

/// `box and (box.get('unread'), box.get('problem'))`, as written in a message.
fn unread_and_problem(found: Option<&Value>) -> String {
    match found {
        None => "None".into(),
        Some(b) if !py::truthy(b) => py::str(b),
        Some(b) => tuple(&[py::repr(get_none(b, "unread")), py::repr(get_none(b, "problem"))]),
    }
}

/// `refused_problems(answer, state)`: a wrong password is refused, and nothing is added.
pub fn refused_problems(answer: &Value, state: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !py::eq(answer, &json!("sign-in")) {
        out.push(format!(
            "refused: a wrong password was answered {}, not 'sign-in'",
            py::repr(answer)
        ));
    }
    if mailbox(state)?.is_some() {
        out.push("refused: the mailbox was added with a wrong password".into());
    }
    Ok(out)
}

/// `added_problems(answer, state)`: the right password adds it, counts it and reads its newest messages.
pub fn added_problems(answer: &Value, state: &Value) -> Result<Vec<String>> {
    let found = mailbox(state)?;
    let Some(found) = found.as_ref().filter(|_| !py::truthy(answer)) else {
        return Ok(vec![format!(
            "added: the answer was {} and the mailbox is {}",
            py::repr(answer),
            if found.is_some() { "there" } else { "not there" }
        )]);
    };
    let mut out = Vec::new();
    let (email, unread) = (at(found, "email")?, at(found, "unread")?);
    let problem = get_none(found, "problem");
    if !(py::eq(email, &json!(EMAIL)) && py::eq(unread, &json!(3)) && py::eq(problem, &json!(""))) {
        out.push(format!(
            "added: the mailbox is {}, not ({}, 3, '')",
            tuple(&[py::repr(email), py::repr(unread), py::repr(problem)]),
            thoron_common::python::repr(EMAIL)
        ));
    }
    // `sorted((m.get("from"), m.get("fromEmail"), m.get("subject")) for m in box.get("latest", []))`
    let mut read = Vec::new();
    for m in py::iter_of(get_or(found, "latest", &NO_ITEMS))? {
        read.push(json!([pget(&m, "from")?, pget(&m, "fromEmail")?, pget(&m, "subject")?]));
    }
    let read = sorted(read)?;
    let want = sorted(vec![
        json!(["Dana \u{2713}", "dana@example.com", "Caf\u{e9} plans"]),
        json!(["Eli", "eli@example.org", "Pr\u{e9}sentation"]),
        json!(["", "frank@example.net", "Plain subject"]),
    ])?;
    if !py::eq(&Value::List(read.clone()), &Value::List(want.clone())) {
        out.push(format!(
            "added: its messages read {}, not {}",
            tuples(&read),
            tuples(&want)
        ));
    }
    if !py::eq(get_none(found, "new"), &json!(0)) || py::truthy(get_none(state, "problem")) {
        out.push(format!(
            "added: {} new at the first look, problem {}",
            py::str(get_none(found, "new")),
            py::repr(get_none(state, "problem"))
        ));
    }
    Ok(out)
}

/// `secret_problems(profile_text, state_text)`: the password is nowhere in the profile's files nor in the page.
pub fn secret_problems(profile_text: &str, state_text: &str) -> Vec<String> {
    let mut out = Vec::new();
    if profile_text.contains(PASSWORD) {
        out.push("secret: the password is in the profile's files as it is".into());
    }
    if state_text.contains(PASSWORD) {
        out.push("secret: the page was given the password".into());
    }
    out
}

/// `(box.get('unread'), box.get('new'))`.
fn unread_and_new(found: &Value) -> (Value, Value) {
    (get_none(found, "unread").clone(), get_none(found, "new").clone())
}

fn pair_is(pair: &(Value, Value), unread: i64, new: i64) -> bool {
    py::eq(&pair.0, &json!(unread)) && py::eq(&pair.1, &json!(new))
}

fn pair_repr(pair: &(Value, Value)) -> String {
    tuple(&[py::repr(&pair.0), py::repr(&pair.1)])
}

/// `new_problems(before, after)`: a message that comes later is new, and makes the sound.
pub fn new_problems(before: &Value, after: &Value) -> Result<Vec<String>> {
    let pair = unread_and_new(&mailbox(after)?.unwrap_or_else(|| EMPTY.clone()));
    let mut out = Vec::new();
    if !pair_is(&pair, 4, 1) {
        out.push(format!("new: (unread, new) is {}, not (4, 1)", pair_repr(&pair)));
    }
    // `after.get("sounds", 0) - before.get("sounds", 0) != 1`, with Python's `-`
    let made = py::sub(&get0(after, "sounds")?, &get0(before, "sounds")?)?;
    if !py::eq(&made, &json!(1)) {
        out.push(format!("new: the sound was made {} time(s), not once", py::str(&made)));
    }
    Ok(out)
}

/// `seen_problems(state)`: the mailbox opened from the menu, its new mail counts from then.
pub fn seen_problems(state: &Value) -> Result<Vec<String>> {
    let pair = unread_and_new(&mailbox(state)?.unwrap_or_else(|| EMPTY.clone()));
    if !pair_is(&pair, 4, 0) {
        return Ok(vec![format!(
            "seen: after the mailbox was opened, (unread, new) is {}",
            pair_repr(&pair)
        )]);
    }
    Ok(Vec::new())
}

/// `restart_problems(state)`: after a restart the mailbox is there and is looked at.
pub fn restart_problems(state: &Value) -> Result<Vec<String>> {
    let found = mailbox(state)?;
    let found = found.as_ref();
    let ok = found.is_some_and(|b| {
        py::truthy(b) && py::eq(get_none(b, "unread"), &json!(4)) && !py::truthy(get_none(b, "problem"))
    });
    if !ok {
        return Ok(vec![format!(
            "restart: after a restart the mailbox is {}",
            unread_and_problem(found)
        )]);
    }
    Ok(Vec::new())
}

/// `backup_problems(sealed, bare, plain, answers, back)`: what each export holds, how each import was answered,
/// and the mailbox read back.
pub fn backup_problems(sealed: &str, bare: &str, plain: &str, answers: &Map, back: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let (Ok(sealed_file), Ok(bare_file), Ok(plain_file)) = (loads(sealed), loads(bare), loads(plain)) else {
        return Ok(vec!["backup: an export is not JSON".into()]);
    };
    // `.get(...)` and `.get("accounts", [{}])[0].get(...)` of each export, with Python's errors, in its order
    let first_get = |file: &Value, key: &str| -> Result<Value> {
        let accounts = attr_get(file, "accounts")?.cloned().unwrap_or_else(|| json!([{}]));
        Ok(attr_get(&first_of(&accounts)?, key)?.cloned().unwrap_or(Value::Null))
    };
    if !py::truthy_of(attr_get(&sealed_file, "sealed")?) || sealed.contains(PASSWORD) || sealed.contains(EMAIL) {
        out.push("backup: the sealed backup is not sealed, or shows what is in it".into());
    }
    let bare_wrong = py::truthy_of(attr_get(&bare_file, "sealed")?)
        || bare.contains(PASSWORD)
        || !py::eq(&first_get(&bare_file, "email")?, &json!(EMAIL));
    if bare_wrong {
        out.push("backup: the backup without a passphrase holds a password, or not the mailbox".into());
    }
    if !py::eq(&first_get(&plain_file, "password")?, &json!(PASSWORD)) {
        out.push("backup: asked to, the backup does not hold the password".into());
    }
    let want = json!({"removed": false, "wrong": "wrong", "none": "passphrase", "changed": "wrong", "bare": "",
                      "bare_boxes": 0, "right": "", "right_boxes": 1});
    for (name, value) in want.as_object().into_iter().flatten() {
        let given = answers.get(name).unwrap_or(&NULL);
        if !py::eq(given, value) {
            out.push(format!(
                "backup: {name} is {}, not {}",
                py::repr(given),
                py::repr(value)
            ));
        }
    }
    let found = mailbox(back)?;
    let found = found.as_ref();
    let ok = found.is_some_and(|b| {
        py::truthy(b) && py::eq(get_none(b, "unread"), &json!(4)) && !py::truthy(get_none(b, "problem"))
    });
    if !ok {
        out.push(format!(
            "backup: read back, the mailbox is {}",
            unread_and_problem(found)
        ));
    }
    Ok(out)
}

/// The data of a sealed backup changed at its end (6 letters), so that it no longer opens.
pub fn changed_backup(sealed: &Value) -> Result<String> {
    let mut changed = crate::common::loads_value(sealed)?;
    let data = text_of(at(&changed, "data")?)?.to_string();
    let chars: Vec<char> = data.chars().collect();
    let kept: String = chars[..chars.len().saturating_sub(6)].iter().collect();
    let tail = if data.ends_with("AAAAAA") { "BBBBBB" } else { "AAAAAA" };
    changed["data"] = json!(format!("{kept}{tail}"));
    Ok(py::dumps(&changed))
}

/// `page.ask(...)["error"]` and the like: a key of an answer.
fn answer_at(answer: &Value, key: &str) -> Result<Value> {
    at(answer, key).cloned()
}

fn steps(
    page: &mut Option<Page>,
    browser: &Path,
    profile: &Path,
    gmail: &Gmail,
    imap: &ImapServer,
    steps: &mut Steps,
) -> Result<()> {
    let account = json!({"email": EMAIL, "password": PASSWORD, "host": "imap.example.com", "port": 993, "user": "",
                         "webmail": ""});
    *page = Some(Page::new(browser, profile, gmail.port, imap.port)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    let mut wrong = account.clone();
    wrong["password"] = json!("not-the-password");
    let answer = p.ask("addImapAccount", &[wrong])?;
    let state = p.look()?;
    let logins = logins_repr(imap);
    steps.report(
        "refused",
        refused_problems(&answer, &state)?,
        &format!("answer {}, sign-ins {logins}", py::repr(&answer)),
    );

    let answer = p.ask("addImapAccount", &[account])?;
    let state = p.look()?;
    let found = mailbox(&state)?.unwrap_or_else(|| EMPTY.clone());
    let problems = added_problems(&answer, &state)?;
    steps.report(
        "added",
        problems,
        &format!(
            "answer {}, unread {}, {} messages read",
            py::repr(&answer),
            py::str(get_none(&found, "unread")),
            len(get_or(&found, "latest", &NO_ITEMS))?
        ),
    );

    py::sleep(1.5); // the profile writes its settings a moment later
    steps.report(
        "secret",
        secret_problems(&profile_text(profile), &py::dumps(&state)),
        "looked in the profile's files",
    );

    imap.state()
        .messages
        .push((16, imap_date(py::time() + 2.0), headers("gina@example.com", "Just in")));
    py::sleep(2.5);
    let after = p.look()?;
    steps.report(
        "new",
        new_problems(&state, &after)?,
        &format!(
            "sounds {} -> {}",
            py::str(get_none(&state, "sounds")),
            py::str(get_none(&after, "sounds"))
        ),
    );

    let index = get(&found, "index").cloned().unwrap_or(json!(-1));
    p.send("openInbox", &[index])?;
    steps.report("seen", seen_problems(&p.state()?)?, "opened from the menu");
    if let Some(p) = page.take() {
        p.close()?;
    }

    *page = Some(Page::new(browser, profile, gmail.port, imap.port)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.wait_for_passwords()?;
    let state = p.look()?;
    steps.report(
        "restart",
        restart_problems(&state)?,
        &format!(
            "the mailbox after a restart: {} unread",
            py::str(get_none(&mailbox(&state)?.unwrap_or_else(|| EMPTY.clone()), "unread"))
        ),
    );

    let sealed = p.ask("exportBackup", &[json!(false), json!(PASSPHRASE)])?;
    let bare = p.ask("exportBackup", &[json!(false), json!("")])?;
    let plain = p.ask("exportBackup", &[json!(true), json!("")])?;
    p.send("removeImapAccount", &[json!(EMAIL)])?;
    py::sleep(1.0);
    let mut answers = Map::new();
    answers.insert("removed".into(), json!(mailbox(&p.look()?)?.is_some()));
    let got = p.ask("importBackup", &[sealed.clone(), json!("not the passphrase")])?;
    answers.insert("wrong".into(), answer_at(&got, "error")?);
    let got = p.ask("importBackup", &[sealed.clone(), json!("")])?;
    answers.insert("none".into(), answer_at(&got, "error")?);
    let changed = changed_backup(&sealed)?;
    let got = p.ask("importBackup", &[json!(changed), json!(PASSPHRASE)])?;
    answers.insert("changed".into(), answer_at(&got, "error")?);
    // a backup without passwords brings no mailbox back (it has no password for it here)
    let got = p.ask("importBackup", &[bare.clone(), json!("")])?;
    let (error, boxes) = (answer_at(&got, "error")?, answer_at(&got, "accounts")?);
    answers.insert("bare".into(), error);
    answers.insert("bare_boxes".into(), boxes);
    let got = p.ask("importBackup", &[sealed.clone(), json!(PASSPHRASE)])?;
    let (error, boxes) = (answer_at(&got, "error")?, answer_at(&got, "accounts")?);
    answers.insert("right".into(), error);
    answers.insert("right_boxes".into(), boxes);
    let back = p.look()?;
    let found = backup_problems(
        &json_text(&sealed)?,
        &json_text(&bare)?,
        &json_text(&plain)?,
        &answers,
        &back,
    )?;
    steps.report("backup", found, &py::repr(&Value::Map(answers)));
    if let Some(p) = page.take() {
        p.close()?;
    }
    Ok(())
}

/// `imap.logins` as Python prints it: `[('carol@example.com', False)]`.
pub fn logins_repr(imap: &ImapServer) -> String {
    crate::common::list(
        &imap
            .state()
            .logins
            .iter()
            .map(|(user, ok)| {
                tuple(&[
                    thoron_common::python::repr(user),
                    if *ok { "True" } else { "False" }.into(),
                ])
            })
            .collect::<Vec<_>>(),
    )
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-imap-", work)?;
    let mut report = Steps::new(out);
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(EMAIL, PASSWORD, "", None)?;
    let mut page: Option<Page> = None;
    let result = steps(&mut page, browser, &profile, &gmail, &imap, &mut report);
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
                    "IndexError",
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
        Ok(problems) => verdict(out, &problems, "MAIL IMAP CHECK"),
        Err(e) => ended(err, &e),
    }
}
