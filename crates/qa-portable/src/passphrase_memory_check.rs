// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/passphrase_memory_check.txt")]

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_qa::error::{Error, Result};
use thoron_qa::process::Process;
use thoron_qa::{files, py};

use crate::portable_passphrase_check as pp;

/// Where each needle lies in the readable memory of `pid`: one line a copy, the memory itself never kept.
pub fn find_in_process(pid: u32, needles: &[(String, Vec<u8>)]) -> Result<Vec<String>> {
    crate::winsys::find_in_process(pid, needles)
}

/// `text.encode("utf-16-le")`.
pub fn utf16le(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// How much of a form's end is searched for besides the whole of it.
const END: usize = 10;

/// The needles for each form of a secret, once each (`dict.fromkeys(forms)`): as UTF-16 and as UTF-8, whole and its
/// last characters alone. Freed memory keeps the end of a text whose start the allocator wrote over with its own
/// list, so a search for the whole text alone misses what was freed and not wiped.
pub fn needles(forms: &[String]) -> Vec<(String, Vec<u8>)> {
    let mut unique: Vec<&String> = Vec::new();
    for form in forms {
        if !unique.contains(&form) {
            unique.push(form);
        }
    }
    let mut out = Vec::new();
    for (i, form) in unique.iter().enumerate() {
        out.push((format!("form {} UTF-16", i + 1), utf16le(form)));
        out.push((format!("form {} UTF-8", i + 1), form.as_bytes().to_vec()));
        let from = form.char_indices().rev().nth(END - 1).map_or(0, |(at, _)| at);
        out.push((format!("end of form {} UTF-16", i + 1), utf16le(&form[from..])));
        out.push((format!("end of form {} UTF-8", i + 1), form.as_bytes()[from..].to_vec()));
    }
    out
}

/// `text` as a page script makes it, without the text itself in the script: the script goes to the page through the
/// browser process (DevTools), and a copy left there by the check would look like the browser's.
pub fn masked(text: &str) -> String {
    let codes: Vec<String> = text.encode_utf16().map(|c| (c ^ MASK).to_string()).collect();
    format!("String.fromCharCode(...[{}].map((c) => c ^ {MASK}))", codes.join(","))
}

/// The text of the element `id`, masked the same way on its way back.
pub fn masked_text_script(id: &str) -> String {
    format!("Array.from(document.getElementById('{id}').textContent, (c) => c.charCodeAt(0) ^ {MASK}).join(' ')")
}

/// What [`masked_text_script`] gave, as it was on the page.
pub fn unmasked(codes: &str) -> Option<String> {
    let codes: std::result::Result<Vec<u16>, _> = codes.split_whitespace().map(str::parse::<u16>).collect();
    String::from_utf16(&codes.ok()?.iter().map(|c| c ^ MASK).collect::<Vec<u16>>()).ok()
}

const MASK: u16 = 90;

/// The page's change of the passphrase; both values are script expressions.
pub fn change_script(current: &str, fresh: &str) -> String {
    format!(
        "document.getElementById('current').value = {current}; document.getElementById('fresh').value = {fresh}; \
         document.getElementById('fresh-repeat').value = {fresh}; document.getElementById('change').click();"
    )
}

/// The passphrase (a script expression) typed into the page's check field, and `button` pressed.
pub fn checked_script(pass: &str, button: &str) -> String {
    format!("document.getElementById('check-pass').value = {pass}; document.getElementById('{button}').click();")
}

/// A passphrase of 890 characters (1024 are allowed): a freed copy of a common size is likely to be written over
/// before the search by what the busy browser allocates next.
pub fn long_passphrase(word: &str) -> String {
    format!("scan {} {word} {}", pp::token_hex(220), pp::token_hex(219))
}

/// A recovery key as a person might type it (small letters, no dashes), as shown, and without its dashes.
pub fn recovery_forms(shown: &str) -> [String; 3] {
    let bare = shown.replace('-', "");
    [bare.to_lowercase(), shown.to_string(), bare]
}

struct Search<'a> {
    win: pp::Win32,
    exe: PathBuf,
    user_data: PathBuf,
    out: &'a mut dyn Write,
    problems: Vec<String>,
    proc: Option<Process>,
}

impl Search<'_> {
    /// A start unlocked with `typed` in the window, then the process searched for each of `forms`. False when the
    /// copy did not open.
    fn unlock_and_search(&mut self, what: &str, typed: &str, forms: &[String], recovery: bool) -> Result<bool> {
        let port_file = self.user_data.join("DevToolsActivePort");
        let _ = std::fs::remove_file(&port_file);
        self.proc = Some(pp::launch(&self.exe, &self.user_data)?);
        let pid = self.proc.as_ref().map_or(0, Process::pid);
        let dialog = self.win.wait_dialog(pid, pp::EDIT, 60.0)?;
        if recovery {
            self.win.press(dialog, pp::SWITCH);
            py::sleep(0.8);
        }
        self.win.type_into(dialog, pp::EDIT, typed);
        py::sleep(0.5);
        self.win.press(dialog, pp::IDOK);
        let end = crate::util::now() + 90.0;
        while crate::util::now() < end && !port_file.exists() {
            py::sleep(0.3);
        }
        let opened = port_file.exists();
        let _ = writeln!(
            self.out,
            "{}  unlocked with the {what}: {}",
            if opened { "PASS" } else { "FAIL" },
            if opened {
                "the copy opened"
            } else {
                "the copy did not open"
            }
        );
        if !opened {
            self.problems
                .push(format!("unlocked: the copy did not open with the {what}"));
            return Ok(false);
        }
        py::sleep(5.0); // the start settles; nothing else is typed
        self.search(pid, what, &[(what, forms)])?;
        Ok(true)
    }

    /// The process searched after `after` for every form of each secret, one line a secret.
    fn search(&mut self, pid: u32, after: &str, secrets: &[(&str, &[String])]) -> Result<()> {
        for (what, forms) in secrets {
            let found = find_in_process(pid, &needles(forms))?;
            // every whole copy is found by its end too
            let copies = found.iter().filter(|line| line.starts_with("end of")).count();
            let said = if found.is_empty() {
                format!("the {what} is nowhere in the browser process")
            } else {
                format!("{copies} copies of the {what} or its end")
            };
            let _ = writeln!(
                self.out,
                "{}  memory after the {after}: {said}",
                if found.is_empty() { "PASS" } else { "FAIL" }
            );
            for line in found.iter().take(20) {
                let _ = writeln!(self.out, "      {line}");
            }
            if !found.is_empty() {
                self.problems.push(format!(
                    "memory: {copies} copies of the {what} or its end in the browser process after the {after}"
                ));
            }
        }
        Ok(())
    }

    /// `script` on the page, its answer awaited in the page's message. False, with a problem, for another one.
    fn on_page(&mut self, session: &mut pp::Session, what: &str, script: &str, want: &str) -> Result<bool> {
        session.page(script)?;
        let said = session.wait_text("message", want, 90.0)?;
        let done = py::in_of(want, &said)?;
        if !done {
            let problem = session.run_text("document.getElementById('problem').textContent")?;
            let line = format!(
                "the page's {what}: the page said {} {}",
                py::repr(&said),
                py::repr(&problem)
            );
            let _ = writeln!(self.out, "FAIL  {line}");
            self.problems.push(line);
        }
        Ok(done)
    }

    /// The recovery key the page shows in `id`.
    fn shown_key(&mut self, session: &mut pp::Session, id: &str) -> Result<String> {
        let ready = format!("document.getElementById('{id}').textContent.length > 0");
        wait_true(session, &ready)?;
        let codes = session.run_text(&masked_text_script(id))?;
        unmasked(&py::str(&codes))
            .filter(|key| key.replace('-', "").len() == 32)
            .ok_or_else(|| Error::Value(format!("the page shows no recovery key in {id}")))
    }
}

/// Waits up to 60 s for `expression` to be true in the page.
fn wait_true(session: &mut pp::Session, expression: &str) -> Result<()> {
    let end = crate::util::now() + 60.0;
    while crate::util::now() < end {
        if py::truthy(&session.run(expression).unwrap_or(thoron_common::pyjson::Value::Null)) {
            return Ok(());
        }
        py::sleep(0.3);
    }
    Err(Error::Runtime(format!("the page did not get to: {expression}")))
}

/// chrome://thoron-portable, once it shows the part `id` ("unlocked" or "locked").
fn open_page(session: &mut pp::Session, id: &str) -> Result<()> {
    session.go(pp::PAGE_URL, 0.0)?;
    wait_true(
        session,
        &format!("document.readyState === 'complete' && !document.getElementById('{id}').hidden"),
    )
}

fn steps(s: &mut Search, session: &mut Option<pp::Session>) -> Result<()> {
    let passphrase = long_passphrase("ember");
    let fresh = long_passphrase("cedar");
    let passphrase_forms = [passphrase.clone()];
    let fresh_forms = [fresh.clone()];
    *session = Some(pp::Session::new(pp::launch(&s.exe, &s.user_data)?, &s.user_data)?);
    let first = session.as_mut().expect("just made");
    open_page(first, "unlocked")?;
    first.page(&pp::lock_script(&masked(&passphrase), true, 25))?;
    let recovery = s.shown_key(first, "recovery-key")?;
    let recovery_forms = recovery_forms(&recovery);
    let last = pp::last_group_script(&masked(&recovery[recovery.len() - 4..]), 25);
    if !s.on_page(first, "lock", &last, "locked with your passphrase")? {
        return Ok(());
    }
    s.search(
        first.proc.pid(),
        "page's lock",
        &[("passphrase", &passphrase_forms), ("recovery key", &recovery_forms)],
    )?;
    first.close()?;
    *session = None;

    if !s.unlock_and_search("passphrase", &passphrase, &passphrase_forms, false)? {
        return Ok(());
    }
    let port = thoron_qa::adblock_site_switch_check::devtools_port(&s.user_data)?;
    if let Some(mut proc) = s.proc.take() {
        thoron_qa::adblock_site_switch_check::close_browser(port, &mut proc)?;
    }
    if !s.unlock_and_search("recovery key", &recovery_forms[0], &recovery_forms, true)? {
        return Ok(());
    }
    let Some(proc) = s.proc.take() else {
        return Ok(());
    };
    *session = Some(pp::Session::new(proc, &s.user_data)?);
    let browser = session.as_mut().expect("just made");
    let pid = browser.proc.pid();

    // the page of the locked copy: each change is made with what the one before left, in this one process
    open_page(browser, "locked")?;
    let change = change_script(&masked(&passphrase), &masked(&fresh));
    if !s.on_page(browser, "passphrase change", &change, "changed")? {
        return Ok(());
    }
    let mut secrets: Vec<(&str, &[String])> = vec![
        ("old passphrase", &passphrase_forms),
        ("new passphrase", &fresh_forms),
        ("recovery key", &recovery_forms),
    ];
    s.search(pid, "page's passphrase change", &secrets)?;
    let renew = checked_script(&masked(&fresh), "new-recovery");
    if !s.on_page(browser, "new recovery key", &renew, "new recovery key")? {
        return Ok(());
    }
    let new_recovery_forms = self::recovery_forms(&s.shown_key(browser, "new-key")?);
    secrets.push(("new recovery key", &new_recovery_forms));
    s.search(pid, "page's new recovery key", &secrets)?;
    let remove = checked_script(&masked(&fresh), "remove");
    if s.on_page(browser, "removal", &remove, "removed")? {
        s.search(pid, "page's removal", &secrets)?;
    }

    // the control: a text the browser process surely holds (the address of the page it opens) is found by the
    // same search, so "nowhere" above means the search read that process's memory
    let marker = format!("thoroncontrol{}", pp::token_hex(6));
    browser.go(&format!("about:blank#{marker}"), 2.0)?;
    let control = find_in_process(
        pid,
        &[
            ("UTF-16".into(), utf16le(&marker)),
            ("UTF-8".into(), marker.as_bytes().to_vec()),
        ],
    )?;
    let said = if control.is_empty() {
        "the marker was not found".to_string()
    } else {
        format!("a marker the browser holds was found ({} copies)", control.len())
    };
    let _ = writeln!(
        s.out,
        "{}  control: {said}",
        if control.is_empty() { "FAIL" } else { "PASS" }
    );
    if control.is_empty() {
        s.problems
            .push("control: the search did not find a text the browser process holds".into());
    }
    Ok(())
}

pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    if !cfg!(windows) {
        return Ok(vec!["this check runs on Windows only".into()]);
    }
    let (exe, user_data) = pp::make_layout(browser, work)?;
    let root = user_data.parent().unwrap_or(&user_data).to_path_buf();
    let mut s = Search {
        win: pp::Win32,
        exe,
        user_data,
        out,
        problems: Vec::new(),
        proc: None,
    };
    let mut session = None;
    let ran = steps(&mut s, &mut session);
    if let Some(mut session) = session {
        let _ = session.close();
    } else if let Some(mut proc) = s.proc.take() {
        proc.kill();
    }
    py::sleep(2.0);
    // the junction to the build goes first, by itself: removing the folder must never reach the build
    let link = root.join("App").join("v");
    pp::unlink_junction(&link);
    if !link.exists() {
        files::rmtree(&root);
    }
    ran?;
    Ok(s.problems)
}

pub const PROG: &str = "thoron-qa-portable passphrase-memory-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
    ];
    let a = match crate::parse(PROG, crate::texts::PASSPHRASE_MEMORY_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = std::fs::create_dir_all(&work) {
        return crate::crashed(&Error::from(e), err);
    }
    let browser = crate::resolve(a.get("--browser").unwrap_or_default());
    let found = match run(&browser, &crate::resolve(&work.to_string_lossy()), out) {
        Ok(found) => found,
        Err(e) => return crate::crashed(&e, err),
    };
    if found.is_empty() {
        let _ = writeln!(out, "PASSPHRASE MEMORY CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PASSPHRASE MEMORY CHECK: FAILED ({} problem(s))", found.len());
        1
    }
}
