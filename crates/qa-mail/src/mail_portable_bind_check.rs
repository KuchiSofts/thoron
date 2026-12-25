// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-portable-bind-check`: a password Thoron M-Notifier keeps in a portable copy goes only to the
//! server it was saved for, or that the person confirmed, checked end to end and offline. The whole text is
//! [`crate::texts::MAIL_PORTABLE_BIND_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{json, Value};
use thoron_common::python::repr;
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_check::{Gmail, MENU_URL};
use thoron_qa::mail_imap_check::{open_page, ImapServer, ImapState};
use thoron_qa::mail_manage_check::{
    arrow_scripts, launch_command, mailbox_edit, Page, A, B, LOOK_S, PASSWORD_A, PASSWORD_B,
};
use thoron_qa::process::Process;
use thoron_qa::{bench, files, py};
use thoron_qa_portable::portable_passphrase_check::{
    close_quietly, junction, lock_on_page, make_layout, remove_script_with, unlink_junction, Session, Win32, EDIT,
    IDOK, KEY_FILE, PAGE_URL, PASSPHRASE,
};

use crate::common::{
    account_of, close_finally, ended, get_is, get_none, items, json_text, loads, texts, verdict, Steps, NONE,
};
use crate::mail_auto_backup_check as auto;
use crate::mail_auto_backup_check::{auto_args, own_files, plain_problems, wait_for_new, AutoPage, WAIT_S};
use crate::mail_imap_check::logins_repr;
use crate::mail_manage_check::add_both;

/// The host [`mailbox_edit`] gives, and one a changed entry or backup names instead.
pub const HOST: &str = "imap.example.com";
pub const OTHER_HOST: &str = "imap.example.net";
/// The planted mailbox and its host.
pub const PLANTED: &str = "planted@example.net";
pub const PLANTED_HOST: &str = "imap.elsewhere.example";
/// The account of the list whose saved password is copied, and that password (not like an app password, which would
/// make a mailbox of its own).
const LISTED: &str = "erin@example.com";
const LISTED_PASSWORD: &str = "Made-up listed password 9";
/// Past the browser's own first look, 15 s after its start.
const FIRST_LOOK_S: f64 = 17.0;
/// The mails the stand-in holds.
const UNREAD: i64 = 3;

/// The list `thoron_mail.<key>` of the profile's settings.
fn list_of<'a>(prefs: &'a mut Value, key: &str) -> Result<&'a mut Vec<Value>> {
    prefs
        .get_mut("thoron_mail")
        .and_then(|mail| mail.get_mut(key))
        .and_then(Value::as_list_mut)
        .ok_or_else(|| Error::Runtime(format!("the profile keeps no thoron_mail.{key}")))
}

/// The mailbox `email` as the profile keeps it.
pub fn kept<'a>(prefs: &'a Value, email: &str) -> &'a Value {
    items(get_none(get_none(prefs, "thoron_mail"), "imap_accounts"))
        .iter()
        .find(|entry| get_is(entry, "email", email))
        .unwrap_or(&NONE)
}

/// How a kept entry holds its secret: "old" (alone), "bound" (with what it is for), "both" or "none".
pub fn form(entry: &Value) -> &'static str {
    let there = |key| !get_none(entry, key).is_null();
    match (there("secret"), there("bound_secret")) {
        (true, false) => "old",
        (false, true) => "bound",
        (true, true) => "both",
        (false, false) => "none",
    }
}

fn form_problems(step: &str, what: &str, entry: &Value, want: &str) -> Vec<String> {
    let found = form(entry);
    if found == want {
        Vec::new()
    } else {
        vec![format!("{step}: {what} is kept in the form {found}, not {want}")]
    }
}

/// The host of the kept mailbox `email` changed, and nothing else.
pub fn change_host(prefs: &mut Value, email: &str, host: &str) -> Result<()> {
    let entry = list_of(prefs, "imap_accounts")?
        .iter_mut()
        .find(|entry| get_is(entry, "email", email))
        .ok_or_else(|| Error::Runtime(format!("the profile keeps no mailbox {email}")))?;
    entry["host"] = json!(host);
    Ok(())
}

/// The secret of the list's first account copied into a new mailbox entry in the old form, as somebody who can only
/// write to the drive would.
pub fn plant(prefs: &mut Value) -> Result<()> {
    let secret = list_of(prefs, "google_accounts")?
        .first()
        .map(|entry| get_none(entry, "secret").clone())
        .filter(py::truthy)
        .ok_or_else(|| Error::Runtime("the account of the list has no saved password".into()))?;
    let entry = json!({"email": PLANTED, "host": PLANTED_HOST, "port": 993, "user": PLANTED, "webmail": "",
                       "secret": secret});
    let mail = &mut prefs["thoron_mail"];
    match mail.get_mut("imap_accounts").and_then(Value::as_list_mut) {
        Some(list) => list.push(entry),
        None => mail["imap_accounts"] = json!([entry]),
    }
    Ok(())
}

/// What is wrong when `email` must wait for its server to be confirmed: it is in the list (so its secret opened), it
/// says so with `host`, and nobody signed in to it nor connected without a sign-in.
pub fn asked_problems(step: &str, state: &Value, email: &str, host: &str, server: &ImapState) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let account = account_of(state, email)?;
    if !get_is(&account, "email", email) {
        out.push(format!("{step}: {email} is not in the list"));
    } else {
        if !get_is(&account, "problem", "unconfirmed") {
            out.push(format!(
                "{step}: {email} is not asked about (problem {}, unread {})",
                py::repr(get_none(&account, "problem")),
                py::repr(get_none(&account, "unread"))
            ));
        }
        let shown = get_none(&account, "server");
        if !get_is(shown, "host", host) {
            out.push(format!(
                "{step}: the server shown for {email} is {}",
                py::repr(get_none(shown, "host"))
            ));
        }
    }
    let sent: Vec<bool> = server
        .logins
        .iter()
        .filter(|(user, _)| user == email)
        .map(|l| l.1)
        .collect();
    if !sent.is_empty() {
        out.push(format!(
            "{step}: a saved password was sent for {email} before its server was confirmed: {} sign-in(s), {} with \
             the right password",
            sent.len(),
            sent.iter().filter(|ok| **ok).count()
        ));
    }
    out.extend(silent_problems(step, server));
    Ok(out)
}

/// A connection nobody signed in on: a look at a mailbox that was to be left alone.
fn silent_problems(step: &str, server: &ImapState) -> Vec<String> {
    if server.connections == server.logins.len() {
        return Vec::new();
    }
    vec![format!(
        "{step}: {} connection(s) for {} sign-in(s)",
        server.connections,
        server.logins.len()
    )]
}

/// What is wrong when `email` must be read without a question.
pub fn read_problems(step: &str, state: &Value, email: &str, server: &ImapState) -> Result<Vec<String>> {
    let account = account_of(state, email)?;
    let mut out = Vec::new();
    if !get_is(&account, "problem", "") || !py::eq(get_none(&account, "unread"), &json!(UNREAD)) {
        out.push(format!(
            "{step}: {email} is not read (problem {}, unread {})",
            py::repr(get_none(&account, "problem")),
            py::repr(get_none(&account, "unread"))
        ));
    }
    let mut tries = server.logins.iter().filter(|(user, _)| user == email).peekable();
    if tries.peek().is_none() || tries.any(|(_, ok)| !ok) {
        out.push(format!("{step}: no sign-in for {email}, or a refused one"));
    }
    Ok(out)
}

fn answer_problems(step: &str, what: &str, answer: &Value, want: &str) -> Vec<String> {
    if answer.as_str() == Some(want) {
        Vec::new()
    } else {
        vec![format!(
            "{step}: {what} was answered {}, not {}",
            py::repr(answer),
            repr(want)
        )]
    }
}

/// One throwaway copy: a portable layout around the build, the same build and the older one outside it (so they run
/// as installed copies), and one User Data folder for all three.
struct Copy<'a> {
    root: PathBuf,
    user_data: PathBuf,
    portable: PathBuf,
    installed: PathBuf,
    legacy: Option<PathBuf>,
    backups: PathBuf,
    gmail: &'a Gmail,
    imap: &'a ImapServer,
}

/// `root/<name>/v`, a junction to the browser's folder; the browser in it. Without a launcher and an App\current
/// beside it, it is no portable copy.
fn outside(root: &Path, name: &str, browser: &Path) -> Result<PathBuf> {
    let folder = root.join(name);
    std::fs::create_dir(&folder)?;
    junction(&folder.join("v"), browser.parent().unwrap_or(browser))?;
    Ok(folder.join("v").join(browser.file_name().unwrap_or_default()))
}

impl<'a> Copy<'a> {
    fn new(
        browser: &Path,
        legacy: Option<&Path>,
        work: &Path,
        gmail: &'a Gmail,
        imap: &'a ImapServer,
    ) -> Result<Copy<'a>> {
        let (portable, user_data) = make_layout(browser, work)?;
        let root = user_data.parent().unwrap_or(&user_data).to_path_buf();
        let mut copy = Copy {
            backups: root.join("backups"),
            root,
            user_data,
            portable,
            installed: PathBuf::new(),
            legacy: None,
            gmail,
            imap,
        };
        // made whole or taken away again by drop
        std::fs::create_dir(&copy.backups)?;
        copy.installed = outside(&copy.root, "Installed", browser)?;
        copy.legacy = legacy.map(|exe| outside(&copy.root, "Legacy", exe)).transpose()?;
        Ok(copy)
    }

    /// The browser that saves the old entries.
    fn older(&self) -> &Path {
        self.legacy.as_deref().unwrap_or(&self.installed)
    }

    /// `exe` started on the profile with every stand-in; its unlock window answered when it is `locked`.
    fn start(&self, exe: &Path, locked: bool) -> Result<Process> {
        let _ = std::fs::remove_file(self.user_data.join("DevToolsActivePort"));
        let mut extra = auto_args(&self.backups).to_vec();
        // the page's words are compared
        extra.push("--lang=en-US".into());
        // an extension another program of the PC offers every browser opens a question, which can hold the browser up
        extra.push("--disable-extensions".into());
        let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
        let command = launch_command(
            exe,
            &self.user_data,
            self.gmail.port,
            self.imap.port,
            &self.root.join("unused.json"),
            &extra,
        );
        let mut proc = bench::spawn(&command, false)?;
        if locked {
            let window = Win32;
            match window.wait_dialog(proc.pid(), EDIT, 60.0) {
                Ok(dialog) => {
                    window.set_text(dialog, EDIT, PASSPHRASE);
                    window.press(dialog, IDOK);
                }
                Err(e) => {
                    bench::kill_tree(&mut proc);
                    return Err(e);
                }
            }
        }
        Ok(proc)
    }

    /// `steps` on the notifier's page in one start of `exe`, which is closed whatever they gave.
    fn mail<T>(&self, exe: &Path, locked: bool, steps: impl FnOnce(&mut AutoPage) -> Result<T>) -> Result<T> {
        let mut proc = self.start(exe, locked)?;
        let (port, ws) = open_page(&mut proc, &self.user_data, &format!("{MENU_URL}#manage"))?;
        py::sleep(3.0);
        let mut page = AutoPage(Page { proc, port, ws });
        let done = page.0.wait_for_passwords().and_then(|()| steps(&mut page));
        let Page { mut proc, port, ws } = page.0;
        close_finally(&mut proc, port, ws, &self.user_data)?;
        done
    }

    /// The copy locked on its page, or its lock removed there, in one start.
    fn lock_page(&self, lock: bool) -> Result<()> {
        let mut proc = self.start(&self.portable, !lock)?;
        // the port first: without it nothing else could end the browser
        if let Err(e) = thoron_qa::adblock_site_switch_check::devtools_port(&self.user_data) {
            bench::kill_tree(&mut proc);
            return Err(e);
        }
        let mut session = Session::new(proc, &self.user_data)?;
        let done = if lock {
            lock_on_page(&mut session).map(|_| ())
        } else {
            session
                .go(PAGE_URL, 3.0)
                .and_then(|()| session.page(&remove_script_with(PASSPHRASE)))
                .and_then(|()| session.wait_text("message", "removed", 90.0))
                .map(|_| ())
        };
        close_quietly(Some(session));
        done?;
        if self.user_data.join(KEY_FILE).is_file() != lock {
            return Err(Error::Runtime(format!(
                "the copy was not {} on its page",
                if lock { "locked" } else { "unlocked" }
            )));
        }
        Ok(())
    }

    fn prefs_path(&self) -> PathBuf {
        self.user_data.join("Default").join("Preferences")
    }

    fn prefs(&self) -> Result<Value> {
        loads(&files::read_text(&self.prefs_path())?)
    }

    /// The closed profile's settings changed, as somebody who can write to the drive would.
    fn change_prefs(&self, change: impl FnOnce(&mut Value) -> Result<()>) -> Result<()> {
        let mut prefs = self.prefs()?;
        change(&mut prefs)?;
        Ok(files::write_text(&self.prefs_path(), &py::dumps(&prefs))?)
    }

    /// The stand-in counts from now.
    fn count_anew(&self) {
        let mut server = self.imap.state();
        server.connections = 0;
        server.logins.clear();
    }

    /// The end of a step's line: what the stand-in saw.
    fn traffic(&self) -> String {
        let connections = self.imap.state().connections;
        format!("{connections} connection(s), sign-ins {}", logins_repr(self.imap))
    }
}

impl Drop for Copy<'_> {
    fn drop(&mut self) {
        // the junctions first, by themselves: what they lead to is not ours
        for name in ["App", "Installed", "Legacy"] {
            let link = self.root.join(name).join("v");
            if std::fs::symlink_metadata(&link).is_ok() {
                unlink_junction(&link);
            }
        }
        files::rmtree(&self.root);
    }
}

/// The browser's own first look let pass, then "Check now"; the page's state after both.
fn after_two_looks(page: &mut AutoPage) -> Result<Value> {
    py::sleep(FIRST_LOOK_S);
    page.0.look()
}

/// The mailbox opened in the page's list; everything its row then says.
fn row_text(page: &mut AutoPage, email: &str) -> Result<String> {
    let [open, _] = arrow_scripts(email, 1);
    page.0.run(&open)?;
    py::sleep(0.5);
    let text = page.0.run(&format!(
        "[...document.querySelectorAll('#list .item')].find((r) => r.dataset.email === {}).textContent",
        py::dumps(&json!(email))
    ))?;
    Ok(text.as_str().unwrap_or_default().to_string())
}

/// "This is its server" pressed in the opened row; whether the page has that button.
fn press_confirm(page: &mut AutoPage) -> Result<bool> {
    let pressed = page.0.run(
        "(() => { const b = [...document.querySelectorAll('#list .item button')]\
         .find((x) => x.textContent === 'This is its server'); if (!b) { return false; } b.click(); return true; })()",
    )?;
    py::sleep(LOOK_S);
    Ok(py::truthy(&pressed))
}

/// Items 1, 4 and 5: old entries in a portable copy.
fn old_entries(c: &Copy, report: &mut Steps) -> Result<()> {
    c.count_anew();
    let state = c.mail(c.older(), false, |page| {
        add_both(&mut page.0)?;
        page.0.look()
    })?;
    let prefs = c.prefs()?;
    let mut found = Vec::new();
    for email in [A, B] {
        found.extend(read_problems("old-entries", &state, email, &c.imap.state())?);
        found.extend(form_problems("old-entries", email, kept(&prefs, email), "old"));
    }
    report.report("old-entries", found, &c.traffic());

    c.count_anew();
    c.mail(&c.portable, false, |page| {
        let state = after_two_looks(page)?;
        let mut found = Vec::new();
        for email in [A, B] {
            found.extend(asked_problems("asked", &state, email, HOST, &c.imap.state())?);
        }
        let said = row_text(page, A)?;
        for words in ["Confirm its server".to_string(), format!("{HOST}:993 ({A})")] {
            if !said.contains(&words) {
                found.push(format!(
                    "asked: the page does not say {}: {}",
                    repr(&words),
                    repr(&said)
                ));
            }
        }
        report.report("asked", found, &c.traffic());

        let pressed = press_confirm(page)?;
        let state = page.0.look()?;
        let mut found = read_problems("confirmed", &state, A, &c.imap.state())?;
        if !pressed {
            found.push("confirmed: the page has no \"This is its server\"".into());
        }
        found.extend(asked_problems("confirmed", &state, B, HOST, &c.imap.state())?);
        report.report("confirmed", found, &c.traffic());

        let webmail = "https://mail.example.com/";
        let edited = page.0.ask("editImapAccount", &[mailbox_edit(A, A, "", webmail)])?;
        let refused = page.0.ask("editImapAccount", &[mailbox_edit(B, B, "", webmail)])?;
        let state = page.0.look()?;
        let mut found = answer_problems("one-question", "the edit of the confirmed one", &edited, "");
        found.extend(answer_problems(
            "one-question",
            "the edit of the other without its password",
            &refused,
            "unconfirmed",
        ));
        found.extend(asked_problems("one-question", &state, B, HOST, &c.imap.state())?);
        // the profile is written a moment later
        py::sleep(1.5);
        report.report(
            "one-question",
            found,
            &format!("answers {} and {}", py::repr(&edited), py::repr(&refused)),
        );
        Ok(())
    })?;

    let prefs = c.prefs()?;
    let mut found = form_problems("restart", A, kept(&prefs, A), "bound");
    found.extend(form_problems("restart", B, kept(&prefs, B), "old"));
    let forms = format!("kept {} and {}", form(kept(&prefs, A)), form(kept(&prefs, B)));
    c.count_anew();
    let state = c.mail(&c.portable, false, after_two_looks)?;
    found.extend(read_problems("restart", &state, A, &c.imap.state())?);
    found.extend(asked_problems("restart", &state, B, HOST, &c.imap.state())?);
    report.report("restart", found, &format!("{forms}; {}", c.traffic()));

    c.change_prefs(|prefs| change_host(prefs, A, OTHER_HOST))?;
    c.count_anew();
    let state = c.mail(&c.portable, false, after_two_looks)?;
    let mut found = Vec::new();
    if get_is(&account_of(&state, A)?, "email", A) {
        found.push(format!("changed: {A} is still in the list"));
    }
    if c.imap.state().logins.iter().any(|(user, _)| user == A) {
        found.push(format!(
            "changed: the password of {A} was sent to the host written into its entry"
        ));
    }
    // the other one is still read from the changed file
    found.extend(asked_problems("changed", &state, B, HOST, &c.imap.state())?);
    report.report("changed", found, &c.traffic());
    Ok(())
}

/// Item 2a: a backup without passwords read back, as it is and with another host.
fn restored(c: &Copy, exe: &Path, step: &str, report: &mut Steps) -> Result<()> {
    let mut found = Vec::new();
    c.count_anew();
    c.mail(exe, false, |page| {
        let file = page.0.ask("exportBackup", &[json!(false), json!("")])?;
        let file = json_text(&file)?;
        let mut backup = loads(&file)?;
        if file.contains(PASSWORD_A) {
            found.push(format!("{step}: the backup without passwords holds one"));
        }
        let answer = page.0.ask("importBackup", &[json!(file), json!("")])?;
        found.extend(answer_problems(
            step,
            "the unchanged backup",
            get_none(&answer, "error"),
            "",
        ));
        let state = page.0.look()?;
        found.extend(read_problems(step, &state, A, &c.imap.state())?);

        let host = backup
            .get_mut("accounts")
            .and_then(|list| list.get_mut(0))
            .and_then(|entry| entry.get_mut("host"))
            .ok_or_else(|| Error::Runtime("the backup names no mailbox".into()))?;
        *host = json!(OTHER_HOST);
        c.count_anew();
        let answer = page.0.ask("importBackup", &[json!(py::dumps(&backup)), json!("")])?;
        found.extend(answer_problems(
            step,
            "the changed backup",
            get_none(&answer, "error"),
            "",
        ));
        page.0.look()?;
        let state = page.0.look()?;
        found.extend(asked_problems(step, &state, A, OTHER_HOST, &c.imap.state())?);
        Ok(())
    })?;
    let first = c.traffic();
    c.count_anew();
    let state = c.mail(exe, false, after_two_looks)?;
    found.extend(asked_problems(
        &format!("{step} (restart)"),
        &state,
        A,
        OTHER_HOST,
        &c.imap.state(),
    )?);
    report.report(
        step,
        found,
        &format!("changed: {first}; after a restart: {}", c.traffic()),
    );
    Ok(())
}

fn add_one(c: &Copy, exe: &Path) -> Result<Value> {
    c.count_anew();
    c.mail(exe, false, |page| {
        let answer = page.0.ask("addImapAccount", &[mailbox_edit("", A, PASSWORD_A, "")])?;
        if answer.as_str() != Some("") {
            return Err(Error::Runtime(format!(
                "the mailbox was not added: {}",
                py::repr(&answer)
            )));
        }
        page.0.look()
    })
}

/// Items 2 and 2a: an installed copy.
fn installed(c: &Copy, report: &mut Steps) -> Result<()> {
    add_one(c, c.older())?;
    c.count_anew();
    let (state, edited) = c.mail(&c.installed, false, |page| {
        let state = after_two_looks(page)?;
        let edit = mailbox_edit(A, A, "", "https://mail.example.com/");
        Ok((state, page.0.ask("editImapAccount", &[edit])?))
    })?;
    let prefs = c.prefs()?;
    let mut found = read_problems("installed", &state, A, &c.imap.state())?;
    found.extend(answer_problems("installed", "the edit", &edited, ""));
    found.extend(form_problems("installed", A, kept(&prefs, A), "old"));
    report.report("installed", found, &c.traffic());

    if let Some(legacy) = &c.legacy {
        c.count_anew();
        let state = c.mail(legacy, false, after_two_looks)?;
        let found = read_problems("installed-legacy", &state, A, &c.imap.state())?;
        report.report("installed-legacy", found, &c.traffic());
    }
    restored(c, &c.installed, "installed-restored", report)
}

/// Item 2a in a portable copy.
fn portable_restored(c: &Copy, report: &mut Steps) -> Result<()> {
    let state = add_one(c, &c.portable)?;
    let found = read_problems("portable-added", &state, A, &c.imap.state())?;
    report.report(
        "portable-added",
        found,
        &format!("kept {}; {}", form(kept(&c.prefs()?, A)), c.traffic()),
    );
    restored(c, &c.portable, "portable-restored", report)
}

/// Item 3: an entry planted while the copy is locked.
fn planted(c: &Copy, report: &mut Steps) -> Result<()> {
    c.lock_page(true)?;
    let answer = c.mail(&c.portable, true, |page| {
        let listed = json!([{"email": LISTED, "alias": "", "password": LISTED_PASSWORD}]);
        page.0.ask("importGoogleAccounts", &[listed])
    })?;
    let mut found = answer_problems("planted", "the account of the list", get_none(&answer, "error"), "");
    c.change_prefs(plant)?;
    found.extend(form_problems("planted", PLANTED, kept(&c.prefs()?, PLANTED), "old"));
    report.report(
        "planted",
        found,
        &format!("the saved password of {LISTED} copied into {PLANTED} at {PLANTED_HOST}"),
    );

    let look = |step: &str, locked: bool, report: &mut Steps| -> Result<()> {
        let state = c.mail(&c.portable, locked, after_two_looks)?;
        let found = asked_problems(step, &state, PLANTED, PLANTED_HOST, &c.imap.state())?;
        report.report(step, found, &c.traffic());
        Ok(())
    };
    c.count_anew();
    look("planted-locked", true, report)?;
    // counted from before the lock's page: that start may not connect either
    c.count_anew();
    c.lock_page(false)?;
    look("planted-removed", false, report)?;
    c.count_anew();
    c.lock_page(true)?;
    look("planted-relocked", true, report)
}

/// "Save one now" once no other backup is being written: its answer, and its own files then.
fn save_now(c: &Copy, page: &mut AutoPage) -> Result<(Value, Vec<String>)> {
    py::sleep(auto::LOOK_S as f64 * 2.5);
    let before = own_files(&c.backups);
    let answer = page.0.ask("saveAutoBackupNow", &[])?;
    let after = if answer.as_str() == Some("") {
        wait_for_new(&c.backups, &before, WAIT_S)
    } else {
        own_files(&c.backups)
    };
    Ok((answer, after))
}

fn auto_backup(state: &Value) -> &Value {
    get_none(state, "autoBackup")
}

/// The step wrote a backup sealed with a passphrase, and nothing is asked.
pub fn written_problems(step: &str, answer: &Value, before: &[String], after: &[String], state: &Value) -> Vec<String> {
    let mut out = answer_problems(step, "\"Save one now\"", answer, "");
    if !after
        .first()
        .is_some_and(|new| !before.contains(new) && new.ends_with(".thoron"))
    {
        out.push(format!(
            "{step}: no new sealed backup: {} -> {}",
            texts(before),
            texts(after)
        ));
    }
    if py::truthy(get_none(auto_backup(state), "error")) {
        out.push(format!("{step}: the page is told {}", py::str(auto_backup(state))));
    }
    out
}

/// The step wrote no backup and asks for the passphrase.
pub fn retype_problems(step: &str, answer: &Value, before: &[String], after: &[String], state: &Value) -> Vec<String> {
    let mut out = answer_problems(step, "\"Save one now\"", answer, "retype");
    if after != before {
        out.push(format!(
            "{step}: a backup was written: {} -> {}",
            texts(before),
            texts(after)
        ));
    }
    if !get_is(auto_backup(state), "error", "retype") {
        out.push(format!("{step}: the page is told {}", py::str(auto_backup(state))));
    }
    out
}

/// Item 6: the passphrase of the backup written by itself.
fn backups(c: &Copy, report: &mut Steps) -> Result<()> {
    let auto_kept = || -> Result<Value> { Ok(get_none(get_none(&c.prefs()?, "thoron_mail"), "auto_backup").clone()) };
    let files_line = |answer: &Value, before: &[String], after: &[String]| {
        format!(
            "answer {}, files {} -> {}",
            py::repr(answer),
            texts(before),
            texts(after)
        )
    };
    c.count_anew();
    let files = c.mail(c.older(), false, |page| {
        add_both(&mut page.0)?;
        page.click("auto-on")?;
        let plain = wait_for_new(&c.backups, &[], WAIT_S);
        page.keep_passphrase(auto::PASSPHRASE)?;
        Ok(wait_for_new(&c.backups, &plain, WAIT_S))
    })?;
    let mut found = form_problems("backup-old", "the passphrase", &auto_kept()?, "old");
    if !files.first().is_some_and(|name| name.ends_with(".thoron")) {
        found.push("backup-old: the newest backup is not sealed".into());
    }
    report.report("backup-old", found, &format!("files {}", texts(&files)));

    let before = own_files(&c.backups);
    let (answer, after, state) = c.mail(&c.installed, false, |page| {
        let (answer, after) = save_now(c, page)?;
        Ok((answer, after, page.0.state()?))
    })?;
    let mut found = written_problems("backup-installed", &answer, &before, &after, &state);
    found.extend(form_problems(
        "backup-installed",
        "the passphrase",
        &auto_kept()?,
        "old",
    ));
    report.report("backup-installed", found, &files_line(&answer, &before, &after));

    let before = own_files(&c.backups);
    c.mail(&c.portable, false, |page| {
        let (answer, after) = save_now(c, page)?;
        // a look at the mail has the page show the state again
        let state = page.0.look()?;
        let said = page.text("auto-state")?;
        let mut found = retype_problems("backup-asked", &answer, &before, &after, &state);
        if !(said.contains("Type its passphrase again") && said.contains("in a safer form")) {
            found.push(format!("backup-asked: the page says {}", repr(&said)));
        }
        report.report("backup-asked", found, &files_line(&answer, &before, &after));

        let before = own_files(&c.backups);
        page.keep_passphrase(auto::PASSPHRASE)?;
        let (answer, after) = save_now(c, page)?;
        let state = page.0.state()?;
        let mut found = written_problems("backup-typed", &answer, &before, &after, &state);
        if let Some(newest) = after.first() {
            let file = files::read_text(&c.backups.join(newest))?;
            let opened = page.0.ask("importBackup", &[json!(file), json!(auto::PASSPHRASE)])?;
            found.extend(answer_problems(
                "backup-typed",
                "the backup opened with it",
                get_none(&opened, "error"),
                "",
            ));
        }
        py::sleep(1.5); // the profile is written a moment later
        found.extend(form_problems("backup-typed", "the passphrase", &auto_kept()?, "bound"));
        report.report("backup-typed", found, &files_line(&answer, &before, &after));
        Ok(())
    })?;

    let before = own_files(&c.backups);
    let (answer, after, state) = c.mail(&c.portable, false, |page| {
        let (answer, after) = save_now(c, page)?;
        Ok((answer, after, page.0.state()?))
    })?;
    let found = written_problems("backup-restart", &answer, &before, &after, &state);
    report.report("backup-restart", found, &files_line(&answer, &before, &after));

    if let Some(legacy) = &c.legacy {
        let before = own_files(&c.backups);
        let (answer, after, state) = c.mail(legacy, false, |page| {
            let (answer, after) = save_now(c, page)?;
            Ok((answer, after, page.0.state()?))
        })?;
        let new: Vec<&String> = after.iter().filter(|name| !before.contains(name)).collect();
        let mut found = Vec::new();
        if new.is_empty() {
            found.push("backup-legacy: no backup was written".to_string());
        }
        for name in new {
            let file = files::read_text(&c.backups.join(name))?;
            // the page names the newest one only
            let told = if Some(name) == after.first() {
                state.clone()
            } else {
                json!({"autoBackup": {"on": true, "name": name, "last": 1}})
            };
            found.extend(
                plain_problems(name, &file, &told)?
                    .iter()
                    .map(|p| format!("backup-legacy: {p}")),
            );
        }
        report.report("backup-legacy", found, &files_line(&answer, &before, &after));
    }

    c.change_prefs(|prefs| {
        // the mailbox B was never confirmed in the portable copy: any secret of the profile does
        let entry = kept(prefs, B);
        let other = [get_none(entry, "secret"), get_none(entry, "bound_secret")]
            .into_iter()
            .find(|secret| py::truthy(secret))
            .cloned()
            .ok_or_else(|| Error::Runtime(format!("the profile keeps no secret for {B}")))?;
        prefs["thoron_mail"]["auto_backup"]["bound_secret"] = other;
        Ok(())
    })?;
    let before = own_files(&c.backups);
    let (answer, after, state) = c.mail(&c.portable, false, |page| {
        let (answer, after) = save_now(c, page)?;
        Ok((answer, after, page.0.state()?))
    })?;
    let found = retype_problems("backup-swapped", &answer, &before, &after, &state);
    report.report("backup-swapped", found, &files_line(&answer, &before, &after));
    Ok(())
}

/// A part of the check on a copy of its own.
type Part = fn(&Copy, &mut Steps) -> Result<()>;

/// `run(browser, work, legacy)`: every part, each on a copy of its own, so one that cannot go on does not stop the
/// others; the problems found.
pub fn run(browser: &Path, work: &Path, legacy: Option<&Path>, out: &mut dyn Write) -> Result<Vec<String>> {
    if !cfg!(windows) {
        return Ok(vec!["this check runs on Windows only".into()]);
    }
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(A, PASSWORD_A, "", None)?;
    imap.state().users.insert(B.into(), PASSWORD_B.into());
    // the planted entry's sign-in is taken only with the password that was copied
    imap.state().users.insert(PLANTED.into(), LISTED_PASSWORD.into());
    let mut report = Steps::new(out);
    let parts: [(&str, Part); 5] = [
        ("old entries", old_entries),
        ("installed copy", installed),
        ("portable copy, restored backup", portable_restored),
        ("planted entry", planted),
        ("backup by itself", backups),
    ];
    for (name, part) in parts {
        let done = Copy::new(browser, legacy, work, &gmail, &imap).and_then(|copy| part(&copy, &mut report));
        if let Err(e) = done {
            report.report(name, vec![format!("{name}: could not go on: {e}")], "stopped");
        }
    }
    Ok(report.problems)
}

/// `main()` after the command line.
pub fn main(browser: &Path, work: &Path, legacy: Option<&Path>, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(work) {
        return ended(err, &e.into());
    }
    let resolve = thoron_common::paths::resolve;
    match run(&resolve(browser), &resolve(work), legacy.map(resolve).as_deref(), out) {
        Ok(problems) => verdict(out, &problems, "MAIL PORTABLE BIND CHECK"),
        Err(e) => ended(err, &e),
    }
}
