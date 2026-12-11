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

/// The needles for each form of a secret, once each (`dict.fromkeys(forms)`): as UTF-16 and as UTF-8.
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
    }
    out
}

use thoron_common::python::repr;

struct Search<'a> {
    win: pp::Win32,
    exe: PathBuf,
    user_data: PathBuf,
    out: &'a mut dyn Write,
    problems: Vec<String>,
    proc: Option<Process>,
}

impl Search<'_> {
    /// A start unlocked with `typed` in the window, then the process searched for each of `forms`.
    fn unlock_and_search(&mut self, what: &str, typed: &str, forms: &[String], recovery: bool) -> Result<()> {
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
            return Ok(());
        }
        py::sleep(5.0); // the start settles; nothing else is typed
        let found = find_in_process(pid, &needles(forms))?;
        let said = if found.is_empty() {
            format!("the {what} is nowhere in the browser process")
        } else {
            format!("{} copies", found.len())
        };
        let _ = writeln!(
            self.out,
            "{}  memory after the {what}: {said}",
            if found.is_empty() { "PASS" } else { "FAIL" }
        );
        for line in found.iter().take(20) {
            let _ = writeln!(self.out, "      {line}");
        }
        if !found.is_empty() {
            self.problems.push(format!(
                "memory: {} copies of the {what} in the browser process",
                found.len()
            ));
        }
        Ok(())
    }
}

fn steps(s: &mut Search, session: &mut Option<pp::Session>) -> Result<()> {
    let passphrase = format!("scan {} ember {}", pp::token_hex(5), pp::token_hex(5));
    *session = Some(pp::Session::new(pp::launch(&s.exe, &s.user_data)?, &s.user_data)?);
    let first = session.as_mut().expect("just made");
    first.go(pp::PAGE_URL, 3.0)?;
    first.page(&pp::lock_script(&repr(&passphrase), true, 25))?;
    py::sleep(1.5);
    let recovery = first.run_text("document.getElementById('recovery-key').textContent")?;
    first.page(&pp::last_group_script(&py::repr(&pp::last4(&recovery)?), 25))?;
    let said = first.wait_text("message", "locked with your passphrase", 90.0)?;
    first.close()?;
    *session = None;
    if !py::in_of("locked with your passphrase", &said)? {
        s.problems
            .push(format!("lock: the copy was not locked ({})", py::repr(&said)));
        return Ok(());
    }

    s.unlock_and_search("passphrase", &passphrase, std::slice::from_ref(&passphrase), false)?;
    if s.proc.is_none() || !s.problems.is_empty() {
        return Ok(());
    }
    let port = thoron_qa::adblock_site_switch_check::devtools_port(&s.user_data)?;
    if let Some(mut proc) = s.proc.take() {
        thoron_qa::adblock_site_switch_check::close_browser(port, &mut proc)?;
    }
    // the recovery key as a person might type it (small letters, no dashes); searched for as typed, as shown,
    // and without its dashes
    let recovery = py::text_for(&recovery, "replace")?;
    let typed = recovery.replace('-', "").to_lowercase();
    let forms = [typed.clone(), recovery.clone(), recovery.replace('-', "")];
    s.unlock_and_search("recovery key", &typed, &forms, true)?;
    let Some(proc) = s.proc.take() else {
        return Ok(());
    };
    *session = Some(pp::Session::new(proc, &s.user_data)?);
    let browser = session.as_mut().expect("just made");
    // the control: a text the browser process surely holds (the address of the page it opens) is found by the
    // same search, so "nowhere" above means the search read that process's memory
    let marker = format!("thoroncontrol{}", pp::token_hex(6));
    browser.go(&format!("about:blank#{marker}"), 2.0)?;
    let control = find_in_process(
        browser.proc.pid(),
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
