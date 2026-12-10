// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail mail-auto-backup-check`: Thoron M-Notifier's backup written by itself into a chosen folder,
//! checked end to end and offline (ROADMAP P5.77). The whole text is [`crate::texts::MAIL_AUTO_BACKUP_DOC`].

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use thoron_common::pyjson::{json, Map, Value, NULL};
use thoron_qa::error::Result;
use thoron_qa::mail_check::Gmail;
use thoron_qa::mail_imap_check::{profile_text, ImapServer};
use thoron_qa::mail_manage_check::{Page, A, B, PASSWORD_A, PASSWORD_B};
use thoron_qa::{files, py};

use crate::common::{
    attr_get, caught, close_finally, ended, first_of, get_none, items, loads, sorted, texts, verdict, Steps, EMPTY,
    NO_ITEMS,
};
use crate::mail_manage_check::add_both;

pub const PASSPHRASE: &str = "a long made-up passphrase";
/// How often the browser is told to look (s).
pub const LOOK_S: u64 = 3;
/// How long a step waits for a file (s).
pub const WAIT_S: f64 = 20.0;
/// The person's files in the same folder, which it must never touch.
pub const OTHERS: [&str; 3] = [
    "thoron-m-notifier-backup-2026-01-01.json",
    "notes.txt",
    "thoron-m-notifier-auto-notes.json",
];

/// Its own files, as the browser names them.
pub static OWN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^thoron-m-notifier-auto-\d{4}-\d{2}-\d{2}-\d{6}\.(thoron|json)$").expect("a valid pattern")
});

/// `own_files(folder)`: its own files in `folder`, the newest first.
pub fn own_files(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| OWN.is_match(n))
        .collect();
    names.sort();
    names.reverse();
    names
}

/// `plain_problems(name, text, state)`: a backup that came by itself, without a passphrase: the mailboxes and not
/// one password.
pub fn plain_problems(name: &str, text: &str, state: &Value) -> Result<Vec<String>> {
    if !name.ends_with(".json") {
        return Ok(vec![format!(
            "plain: no backup came into the folder by itself ({})",
            thoron_common::python::repr(name)
        )]);
    }
    let Ok(backup) = loads(text) else {
        return Ok(vec![format!(
            "plain: {name} is not a backup ({} bytes)",
            text.chars().count()
        )]);
    };
    let mut out = Vec::new();
    let accounts = attr_get(&backup, "accounts")?.unwrap_or(&NO_ITEMS).clone();
    // `sorted(b.get("email") for b in backup.get("accounts", []))`: Python's iteration and get
    let mut boxes = Vec::new();
    for b in py::iter_of(&accounts)? {
        boxes.push(attr_get(&b, "email")?.cloned().unwrap_or(Value::Null));
    }
    let boxes = sorted(boxes)?;
    let want = [json!(A), json!(B)];
    let want = sorted(want.to_vec())?;
    if !py::eq(get_none(&backup, "format"), &json!("thoron-m-notifier-backup"))
        || py::truthy(get_none(&backup, "sealed"))
        || !py::eq(&Value::List(boxes.clone()), &Value::List(want))
    {
        out.push(format!(
            "plain: {name} holds the mailboxes {}",
            crate::common::list(&boxes.iter().map(py::repr).collect::<Vec<_>>())
        ));
    }
    let with_password = items(&accounts)
        .iter()
        .any(|b| b.as_object().is_some_and(|m| m.contains_key("password")));
    if text.contains(PASSWORD_A) || text.contains(PASSWORD_B) || with_password {
        out.push(format!("plain: {name} holds a password, without a passphrase"));
    }
    let auto = attr_get(state, "autoBackup")?.unwrap_or(&EMPTY);
    // `auto.get(...)` with Python's or: the first get raises AttributeError for what is not a dict
    if !py::truthy_of(attr_get(auto, "on")?)
        || !py::eq_of(attr_get(auto, "name")?, &json!(name))
        || py::truthy_of(attr_get(auto, "error")?)
        || !py::truthy_of(attr_get(auto, "last")?)
    {
        out.push(format!("plain: the page is told {}", py::str(auto)));
    }
    Ok(out)
}

/// `changed_problems(before, after, text)`: the order changed: one new file, with the new order.
pub fn changed_problems(before: &[String], after: &[String], text: &str) -> Result<Vec<String>> {
    if after.len() != before.len() + 1 || after.get(1..) != Some(before) {
        return Ok(vec![format!(
            "changed: the files went from {} to {}",
            texts(before),
            texts(after)
        )]);
    }
    let Ok(data) = loads(text) else {
        return Ok(vec!["changed: the new file is not a backup".into()]);
    };
    let settings = attr_get(&data, "settings")?.unwrap_or(&EMPTY);
    let order = attr_get(settings, "accountOrder")?.unwrap_or(&NO_ITEMS);
    let first_two: Vec<Value> = items(order).iter().take(2).cloned().collect();
    if py::eq(&Value::List(first_two), &json!([B, A])) {
        Ok(Vec::new())
    } else {
        Ok(vec![format!("changed: the new file's order is {}", py::str(order))])
    }
}

/// `sealed_problems(answers, name, text, profile, state)`: a kept passphrase seals the next file, which shows
/// nothing and opens with that passphrase only.
pub fn sealed_problems(answers: &Map, name: &str, text: &str, profile: &str, state: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let want = json!({"short": "short", "kept": "", "opened": "", "wrong": "wrong"});
    for (key, value) in want.as_object().into_iter().flatten() {
        let given = answers.get(key).unwrap_or(&NULL);
        if !py::eq(given, value) {
            out.push(format!(
                "sealed: {key} was answered {}, not {}",
                py::repr(given),
                py::repr(value)
            ));
        }
    }
    let sealed = match loads(text) {
        Ok(data) => attr_get(&data, "sealed")?.cloned().unwrap_or(Value::Null),
        Err(_) => Value::Bool(false),
    };
    if !name.ends_with(".thoron") || !py::truthy(&sealed) {
        out.push(format!(
            "sealed: the next file, {}, is not sealed",
            thoron_common::python::repr(name)
        ));
    }
    if [PASSWORD_A, PASSWORD_B, A, B, PASSPHRASE]
        .iter()
        .any(|secret| text.contains(secret))
    {
        out.push("sealed: the sealed file shows what is in it, or its passphrase".into());
    }
    if profile.contains(PASSPHRASE) {
        out.push("sealed: the passphrase is in the profile's files as it is".into());
    }
    if state.contains(PASSPHRASE) {
        out.push("sealed: the page was given the passphrase".into());
    }
    Ok(out)
}

/// `kept_problems(own, others)`: with 3 kept, only its own 3 newest files stay; the person's are untouched.
pub fn kept_problems(own: &[String], others: &[(&str, bool)]) -> Vec<String> {
    let mut out = Vec::new();
    if own.len() != 3 {
        out.push(format!(
            "kept: with 3 kept, the folder has {} of its own files: {}",
            own.len(),
            texts(own)
        ));
    }
    for (name, there) in others {
        if !there {
            out.push(format!("kept: the person's file {name} was touched"));
        }
    }
    out
}

/// `restart_problems(before, after_restart, after_delete)`: nothing new while nothing changed; its newest file
/// deleted, it is written again.
pub fn restart_problems(before: &[String], after_restart: &[String], after_delete: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if after_restart != before {
        out.push(format!(
            "restart: with nothing changed the files went from {} to {}",
            texts(before),
            texts(after_restart)
        ));
    }
    if after_delete.is_empty() || before.contains(&after_delete[0]) || after_delete.len() != before.len() {
        out.push(format!(
            "restart: its newest file deleted, the files are {} (were {})",
            texts(after_delete),
            texts(before)
        ));
    }
    out
}

/// `gone_problems(state, said, answer)`: the folder taken away is told, and "Save one now" answers "folder".
pub fn gone_problems(state: &Value, said: &str, answer: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let auto = attr_get(state, "autoBackup")?.unwrap_or(&EMPTY);
    if !py::eq(attr_get(auto, "error")?.unwrap_or(&Value::Null), &json!("folder")) {
        out.push(format!(
            "gone: the page is told {}",
            py::str(get_none(state, "autoBackup"))
        ));
    }
    if said.is_empty() || py::eq(&json!(said), attr_get(auto, "name")?.unwrap_or(&Value::Null)) {
        out.push(format!("gone: the page says {}", thoron_common::python::repr(said)));
    }
    if !py::eq(answer, &json!("folder")) {
        out.push(format!("gone: \"Save one now\" was answered {}", py::repr(answer)));
    }
    Ok(out)
}

/// `now_problems(answer, before, after, said)`: "Save one now" writes one at once.
pub fn now_problems(answer: &str, before: &[String], after: &[String], said: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !answer.is_empty() {
        out.push(format!(
            "now: \"Save one now\" was answered {}",
            thoron_common::python::repr(answer)
        ));
    }
    if after.len() != before.len() + 1 {
        let replaced = after.len() == before.len() && {
            let first = first_of(&json!(after))?;
            !before.iter().any(|b| py::eq(&json!(b), &first))
        };
        if !replaced {
            out.push(format!(
                "now: the files went from {} to {}",
                texts(before),
                texts(after)
            ));
        }
    }
    if said.is_empty() {
        out.push("now: the page said nothing".into());
    }
    Ok(out)
}

/// The command line switches of [`AutoPage`]: a look every few seconds, into `folder`.
pub fn auto_args(folder: &Path) -> [String; 2] {
    [
        format!("--thoron-mail-auto-backup-seconds-for-testing={LOOK_S}"),
        format!("--thoron-mail-auto-backup-folder-for-testing={}", folder.display()),
    ]
}

/// `AutoPage`: the M-Notifier's page with the backup written by itself looking every few seconds, into
/// `folder`, on its Backup tab.
pub struct AutoPage(pub Page);

impl AutoPage {
    pub fn new(browser: &Path, profile: &Path, gmail_port: u16, imap_port: u16, folder: &Path) -> Result<AutoPage> {
        let extra = auto_args(folder);
        let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
        let mut page = Page::new(
            browser,
            profile,
            gmail_port,
            imap_port,
            &folder.join("unused.json"),
            &extra,
        )?;
        page.run("location.hash = '#manage/backup'; 1")?;
        py::sleep(0.5);
        Ok(AutoPage(page))
    }

    /// `text(element)`: what an element of the page says.
    pub fn text(&mut self, element: &str) -> Result<String> {
        let value = self.0.run(&format!(
            "document.getElementById({}).textContent",
            py::dumps(&json!(element))
        ))?;
        Ok(if py::truthy(&value) {
            py::str(&value)
        } else {
            String::new()
        })
    }

    /// `click(element)`.
    pub fn click(&mut self, element: &str) -> Result<()> {
        self.0.run(&format!(
            "document.getElementById({}).click(); 1",
            py::dumps(&json!(element))
        ))?;
        py::sleep(0.8);
        Ok(())
    }

    /// `note_after(element)`: `element` pressed: what the page says then (its note), waited for up to 10 s.
    pub fn note_after(&mut self, element: &str) -> Result<String> {
        self.0.run("document.getElementById('auto-note').textContent = ''; 1")?;
        self.click(element)?;
        for _ in 0..40 {
            let said = self.text("auto-note")?;
            if !said.is_empty() {
                return Ok(said);
            }
            py::sleep(0.25);
        }
        Ok(String::new())
    }

    /// `keep_passphrase(passphrase)`: the passphrase typed and kept; what the page says.
    pub fn keep_passphrase(&mut self, passphrase: &str) -> Result<String> {
        self.0.run(&format!(
            "document.getElementById('auto-pass').value = {}; 1",
            py::dumps(&json!(passphrase))
        ))?;
        self.note_after("auto-pass-keep")
    }

    /// `set_keep(keep)`: how many of its files it keeps.
    pub fn set_keep(&mut self, keep: i64) -> Result<()> {
        self.0.run(&set_keep_script(keep))?;
        py::sleep(0.8);
        Ok(())
    }
}

/// The script of [`AutoPage::set_keep`].
pub fn set_keep_script(keep: i64) -> String {
    format!(
        "(() => {{ const s = document.getElementById('auto-keep'); s.value = '{keep}'; \
         s.dispatchEvent(new Event('change')); return 1; }})()"
    )
}

/// `wait_for_new(folder, before, seconds)`: its files once one that was not there `before` came, or as they are
/// after `seconds`.
pub fn wait_for_new(folder: &Path, before: &[String], seconds: f64) -> Vec<String> {
    let end = py::monotonic() + seconds;
    while py::monotonic() < end {
        let now = own_files(folder);
        if now.iter().any(|name| !before.contains(name)) {
            py::sleep(1.0); // its older files are taken away just after a new one is written
            return own_files(folder);
        }
        py::sleep(0.5);
    }
    own_files(folder)
}

/// `read(name)`: a file of the folder, "" when it is not there.
fn read(folder: &Path, name: &str) -> Result<String> {
    let path = folder.join(name);
    if path.is_file() {
        Ok(files::read_text(&path)?)
    } else {
        Ok(String::new())
    }
}

struct Run<'a> {
    browser: &'a Path,
    profile: PathBuf,
    folder_root: PathBuf,
    folder: PathBuf,
}

fn steps(page: &mut Option<AutoPage>, r: &Run, gmail: &Gmail, imap: &ImapServer, report: &mut Steps) -> Result<()> {
    let folder = &r.folder;
    *page = Some(AutoPage::new(r.browser, &r.profile, gmail.port, imap.port, folder)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.0.wait_for_passwords()?;
    add_both(&mut p.0)?;
    p.0.send("setOrder", &[json!([A, B])])?;

    py::sleep(LOOK_S as f64 * 2.5);
    let answer = p.0.ask("saveAutoBackupNow", &[])?;
    let found = if own_files(folder).is_empty() && py::eq(&answer, &json!("off")) {
        Vec::new()
    } else {
        vec![format!(
            "off: {} written, \"Save one now\" answered {}",
            texts(&own_files(folder)),
            py::repr(&answer)
        )]
    };
    let detail = format!("files {}, answer {}", texts(&own_files(folder)), py::repr(&answer));
    report.report("off", found, &detail);

    p.click("auto-on")?;
    let now = wait_for_new(folder, &[], WAIT_S);
    let name = now.first().cloned().unwrap_or_default();
    let text = read(folder, &name)?;
    let state = p.0.state()?;
    report.report(
        "plain",
        plain_problems(&name, &text, &state)?,
        &format!("files {}", texts(&now)),
    );

    py::sleep(LOOK_S as f64 * 3.5);
    let found = if own_files(folder) == now {
        Vec::new()
    } else {
        vec![format!(
            "unchanged: with nothing changed the files went from {} to {}",
            texts(&now),
            texts(&own_files(folder))
        )]
    };
    let detail = format!("files {}", texts(&own_files(folder)));
    report.report("unchanged", found, &detail);

    let before = own_files(folder);
    p.0.send("setOrder", &[json!([B, A])])?;
    let after = wait_for_new(folder, &before, WAIT_S);
    let text = match after.first() {
        Some(first) => read(folder, first)?,
        None => String::new(),
    };
    report.report(
        "changed",
        changed_problems(&before, &after, &text)?,
        &format!("files {}", texts(&after)),
    );

    let mut answers = Map::new();
    answers.insert("short".into(), p.0.ask("setAutoBackupPassphrase", &[json!("short1")])?);
    let before = own_files(folder);
    let said = p.keep_passphrase(PASSPHRASE)?;
    // kept: the page says so and is told it is kept (the words are in the browser's language)
    let kept = !said.is_empty() && {
        let state = p.0.state()?;
        py::truthy(attr_get(attr_get(&state, "autoBackup")?.unwrap_or(&EMPTY), "sealed")?.unwrap_or(&Value::Null))
    };
    answers.insert("kept".into(), json!(if kept { String::new() } else { said }));
    let after = wait_for_new(folder, &before, WAIT_S);
    let name = after.first().cloned().unwrap_or_default();
    let opened =
        p.0.ask("importBackup", &[json!(read(folder, &name)?), json!(PASSPHRASE)])?;
    answers.insert(
        "opened".into(),
        attr_get(&opened, "error")?.cloned().unwrap_or(Value::Null),
    );
    let wrong = p.0.ask(
        "importBackup",
        &[json!(read(folder, &name)?), json!("not the passphrase")],
    )?;
    answers.insert(
        "wrong".into(),
        attr_get(&wrong, "error")?.cloned().unwrap_or(Value::Null),
    );
    py::sleep(1.5); // the profile writes its settings a moment later
    let text = read(folder, &name)?;
    let kept_text = profile_text(&r.profile);
    let state = py::dumps(&p.0.state()?);
    let found = sealed_problems(&answers, &name, &text, &kept_text, &state)?;
    report.report(
        "sealed",
        found,
        &format!(
            "answers {}, file {}",
            py::str(&Value::Map(answers)),
            thoron_common::python::repr(&name)
        ),
    );

    for other in OTHERS {
        files::write_text(&folder.join(other), "the person's own file\n")?;
    }
    p.set_keep(3)?;
    let mut order = vec![A, B];
    for _ in 0..4 {
        let before = own_files(folder);
        p.0.send("setOrder", &[json!(order)])?;
        order.reverse();
        wait_for_new(folder, &before, WAIT_S);
    }
    let others: Vec<(&str, bool)> = OTHERS.iter().map(|o| (*o, folder.join(o).is_file())).collect();
    let found = kept_problems(&own_files(folder), &others);
    report.report("kept", found, &format!("files {}", texts(&own_files(folder))));
    if let Some(p) = page.take() {
        p.0.close()?;
    }

    *page = Some(AutoPage::new(r.browser, &r.profile, gmail.port, imap.port, folder)?);
    let Some(p) = page.as_mut() else { return Ok(()) };
    p.0.wait_for_passwords()?;
    let before = own_files(folder);
    py::sleep(LOOK_S as f64 * 3.5);
    let after_restart = own_files(folder);
    if let Some(newest) = after_restart.first() {
        std::fs::remove_file(folder.join(newest))?;
    }
    let after_delete = wait_for_new(folder, &own_files(folder), WAIT_S);
    report.report(
        "restart",
        restart_problems(&before, &after_restart, &after_delete),
        &format!(
            "{} -> {} -> {}",
            texts(&before),
            texts(&after_restart),
            texts(&after_delete)
        ),
    );

    let aside = r.folder_root.join("taken-away");
    std::fs::rename(folder, &aside)?;
    p.0.send("setOrder", &[json!([B, A])])?;
    py::sleep(LOOK_S as f64 * 2.5);
    // a look at the mail has the page show the state again, as it does every few minutes
    let state = p.0.look()?;
    let said = p.text("auto-state")?;
    let answer = p.0.ask("saveAutoBackupNow", &[])?;
    let found = gone_problems(&state, &said, &answer)?;
    let error = attr_get(attr_get(&state, "autoBackup")?.unwrap_or(&EMPTY), "error")?
        .cloned()
        .unwrap_or(Value::Null);
    report.report(
        "gone",
        found,
        &format!(
            "error {}, the page says {}, answer {}",
            py::repr(&error),
            thoron_common::python::repr(&said),
            py::repr(&answer)
        ),
    );

    std::fs::rename(&aside, folder)?;
    py::sleep(LOOK_S as f64 * 2.5);
    let before = own_files(folder);
    let said = p.note_after("auto-now")?;
    let after = wait_for_new(folder, &before, 5.0);
    let answer = match after.first() {
        Some(first) if !before.contains(first) => String::new(),
        _ => said.clone(),
    };
    report.report(
        "now",
        now_problems(&answer, &before, &after, &said)?,
        &format!(
            "{} -> {}, the page said {}",
            texts(&before),
            texts(&after),
            thoron_common::python::repr(&said)
        ),
    );
    if let Some(p) = page.take() {
        p.0.close()?;
    }
    Ok(())
}

/// `run(browser, work)`: every step; the problems found.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("mail-auto-", work)?;
    let folder_root = files::mkdtemp("mail-auto-files-", work)?;
    let folder = folder_root.join("backups");
    std::fs::create_dir(&folder)?;
    let r = Run {
        browser,
        profile,
        folder_root,
        folder,
    };
    let mut report = Steps::new(out);
    let gmail = Gmail::start()?;
    let imap = ImapServer::start(A, PASSWORD_A, "", None)?;
    imap.state().users.insert(B.into(), PASSWORD_B.into());
    let mut page: Option<AutoPage> = None;
    let result = steps(&mut page, &r, &gmail, &imap, &mut report);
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
                    "IndexError",
                ],
            ) =>
        {
            report.problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
    };
    if let Some(AutoPage(Page { mut proc, port, ws })) = page {
        close_finally(&mut proc, port, ws, &r.profile)?;
    }
    files::rmtree(&r.profile);
    files::rmtree(&r.folder_root);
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
        Ok(problems) => verdict(out, &problems, "MAIL AUTO BACKUP CHECK"),
        Err(e) => ended(err, &e),
    }
}
