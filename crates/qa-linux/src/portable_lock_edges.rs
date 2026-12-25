// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-portable-lock-edges-check`: a locked Linux portable copy when something goes wrong
//! (ROADMAP P4.9 on Linux), run on Windows. Its whole description, its help, is [`DOC`]; the machine, the copy and
//! the command line are [`crate::portable_lock`]'s.

use std::io::Write;

use crate::portable_lock::{cli_of, Check, SCRIPT};

pub use crate::texts::{PORTABLE_LOCK_EDGES_DOC as DOC, PORTABLE_LOCK_EDGES_HOLDER as HOLDER};

pub const COMMAND: &str = "linux-portable-lock-edges-check";
pub const STEPS: [&str; 11] = [
    "seed", "memory", "held", "beside", "before", "after", "late", "stray", "named", "nothing", "linked",
];
/// The databases that hold the seeded values; a copy has one of the two cookie files.
pub const DATABASES: [&str; 3] = ["Login Data", "Network/Cookies", "Cookies"];
/// How long strace holds the browser at the deletion, in microseconds: longer than the check looks.
const HOLD_US: u64 = 600_000_000;

/// The lock check's script with this check's command, strace beside the other packages, and root's holder.
pub fn script() -> String {
    SCRIPT
        .replace(" linux-portable-lock-check probe ", &format!(" {COMMAND} probe "))
        .replace(" libsecret-tools ", " libsecret-tools strace ")
        .replace(
            "# the user's own runtime folder",
            &format!("{HOLDER}# the user's own runtime folder"),
        )
        .replace(
            "echo done > \"$out/reached\"",
            "kill \"$holder\"; chattr -i \"$state\" 2>/dev/null\necho done > \"$out/reached\"",
        )
}

/// Where strace holds the browser at the deletion of the key file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hold {
    Before,
    After,
}

/// strace around the launcher and all it starts: only the deletions of `key_file` are looked at, and held.
pub fn strace(hold: Hold, key_file: &str, log: &str) -> Vec<String> {
    let delay = match hold {
        Hold::Before => "delay_enter",
        Hold::After => "delay_exit",
    };
    let inject = format!("inject=unlink,unlinkat:{delay}={HOLD_US}");
    [
        "strace",
        "-f",
        "-o",
        log,
        "-P",
        key_file,
        "-e",
        "trace=unlink,unlinkat",
        "-e",
        &inject,
    ]
    .map(String::from)
    .to_vec()
}

/// The session of a process, from its /proc/<pid>/stat (its name may hold spaces and brackets).
pub fn session_of(stat: &str) -> Option<i64> {
    stat.rsplit_once(')')?.1.split_whitespace().nth(3)?.parse().ok()
}

/// A readable mapping of /proc/<pid>/maps: its first address and its length.
pub fn readable_mapping(line: &str) -> Option<(u64, usize)> {
    let mut parts = line.split_whitespace();
    let (from, to) = parts.next()?.split_once('-')?;
    let from = u64::from_str_radix(from, 16).ok()?;
    let to = u64::from_str_radix(to, 16).ok()?;
    (parts.next()?.starts_with('r') && to > from).then_some((from, (to - from) as usize))
}

/// How many times `needle` is in `data`.
pub fn copies(data: &[u8], needle: &[u8]) -> usize {
    data.windows(needle.len().max(1)).filter(|w| *w == needle).count()
}

#[cfg(unix)]
pub use probe::probe;

#[cfg(unix)]
mod probe {
    use std::fs;
    use std::os::unix::fs::{symlink, FileExt};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use thoron_common::pyjson::{json, Map, Value};
    use thoron_common::sqlite::{self, Connection};
    use thoron_qa::bench::kill_tree;
    use thoron_qa::error::{Error, Result};
    use thoron_qa::linux_keyring_check::{evaluate, Browser};
    use thoron_qa::linux_settings_import_check::{add_fixed_password, call, page};
    use thoron_qa::process::Process;
    use thoron_qa::{files, py};

    use super::*;
    use crate::dark_mode::named;
    use crate::keyring::has_password;
    use crate::machine::{list_repr, tail};
    use crate::portable_lock::probe::{add, close, code_text, cookies, lock_form, opened, wait_text, Copy, Problems};
    use crate::portable_lock::{
        asked, flipped, tags_problems, ARGS, COOKIE_DOMAIN, COOKIE_NAME, COOKIE_VALUE, FIXED_PASSWORD,
        KEYRING_PASSWORD, KEY_FILE, PAGE_URL, PASSPHRASE,
    };

    const TAKEN_OUT: &str = "were taken out of its databases";
    const ASIDE: &str = ".thoron-without-key";

    fn wait_until(what: &str, timeout: f64, ready: &mut dyn FnMut() -> bool) -> Result<()> {
        let end = py::monotonic() + timeout;
        while !ready() {
            if py::monotonic() >= end {
                return Err(Error::Runtime(format!("not within {timeout:.0} s: {what}")));
            }
            py::sleep(0.2);
        }
        Ok(())
    }

    struct Edges {
        copy: Copy,
        work: PathBuf,
        /// The script's results folder, where root's holder looks.
        out: PathBuf,
        key_file: PathBuf,
        problems: Problems,
        notes: Map,
        b: Option<Browser>,
    }

    impl Edges {
        fn add(&mut self, step: &str, issue: impl Into<String>) {
            add(&mut self.problems, step, issue.into());
        }

        fn note(&mut self, step: &str, text: String) {
            self.notes.insert(step.into(), json!(text));
        }

        fn open(&mut self, typed: &[&str]) -> Result<&Browser> {
            self.b = Some(self.copy.open(typed)?);
            self.browser()
        }

        fn browser(&self) -> Result<&Browser> {
            self.b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))
        }

        fn close(&mut self) {
            close(&mut self.b);
        }

        fn profile(&self) -> PathBuf {
            self.copy.data.join("Default")
        }

        fn count(&self, kind: &str) -> usize {
            asked(&self.copy.zenity(), kind)
        }

        /// What the launcher and the browser wrote so far, and what they write after `from` bytes of it.
        fn output(&self) -> usize {
            fs::metadata(&self.copy.output).map_or(0, |m| m.len() as usize)
        }

        fn said_since(&self, from: usize) -> String {
            let all = fs::read(&self.copy.output).unwrap_or_default();
            String::from_utf8_lossy(all.get(from..).unwrap_or_default()).into_owned()
        }

        /// The page of the open browser, once its script showed the copy's state.
        fn page(&self) -> Result<Value> {
            let tab = page(self.browser()?.port, PAGE_URL)?;
            let shown = "document.readyState === 'complete' && (!document.getElementById('unlocked').hidden || \
                         !document.getElementById('locked').hidden)";
            wait_until("the page of the lock", 60.0, &mut || {
                evaluate(&tab, shown).is_ok_and(|v| py::truthy(&v))
            })?;
            Ok(tab)
        }

        /// An open, unlocked copy locked on its page, and closed.
        fn lock(&mut self, step: &str) -> Result<()> {
            let tab = self.page()?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&lock_form(PASSPHRASE, false))?;
            wait_until("the page's confirm step", 60.0, &mut || {
                run("!document.getElementById('confirm').hidden").is_ok_and(|v| py::truthy(&v))
            })?;
            run("document.getElementById('lock').click()")?;
            let said = wait_text(&run, "message", "locked with your passphrase", 120.0)?;
            self.close();
            if !py::in_of("locked with your passphrase", &said)? || !self.key_file.is_file() {
                self.add(step, format!("locking: the page said {}", py::repr(&said)));
            }
            Ok(())
        }

        /// The locked copy opened with its passphrase, the lock's removal asked for on its page, and closed.
        fn ask_removal(&mut self, step: &str) -> Result<()> {
            self.open(&[PASSPHRASE])?;
            let tab = self.page()?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&format!(
                "(() => {{ document.getElementById('check-pass').value = {}; \
                 document.getElementById('remove').click(); }})()",
                py::dumps(&json!(PASSPHRASE))
            ))?;
            let said = wait_text(&run, "message", "next start", 120.0)?;
            self.close();
            if !py::in_of("next start", &said)? {
                self.add(step, format!("the removal: the page said {}", py::repr(&said)));
            }
            Ok(())
        }

        /// Local State's text under `thoron_portable`, or "" (also while it is being replaced).
        fn state(&self, key: &str) -> String {
            let state = self.copy.local_state().unwrap_or_else(|_| json!({}));
            match py::get_of(&state, key) {
                Ok(Some(value)) if py::truthy(value) => py::str(value),
                _ => String::new(),
            }
        }

        /// Both passwords read in the open browser.
        fn both_read(&mut self, step: &str) -> Result<()> {
            let readable = self.browser()?.readable()?;
            for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
                if !has_password(&readable, &entry)? {
                    self.add(
                        step,
                        format!("{} is not readable: {}", entry.username, py::repr(&readable)),
                    );
                }
            }
            Ok(())
        }

        fn all_tagged(&mut self, step: &str, tag: &str) -> Result<()> {
            let tags = self.copy.tags()?;
            if tags.iter().all(|(_, found)| found.is_empty()) {
                self.add(step, "the databases hold no value");
            }
            for issue in tags_problems(&tags, &[tag]) {
                self.add(step, issue);
            }
            Ok(())
        }

        /// The copy starts unlocked, asking nothing, and both passwords read.
        fn opens_unlocked(&mut self, step: &str) -> Result<()> {
            let (entries, questions) = (self.count("--entry"), self.count("--question"));
            self.open(&[])?;
            self.both_read(step)?;
            self.close();
            if self.count("--entry") != entries || self.count("--question") != questions {
                self.add(step, "the unlocked copy asked something");
            }
            self.all_tagged(step, "v10")
        }

        /// The files with the seeded values and the key file, byte for byte.
        fn bytes(&self) -> Vec<(String, Vec<u8>)> {
            let profile = self.profile();
            let mut out: Vec<(String, Vec<u8>)> = DATABASES
                .iter()
                .filter_map(|name| Some((name.to_string(), fs::read(profile.join(name)).ok()?)))
                .collect();
            if let Ok(key) = fs::read(&self.key_file) {
                out.push((KEY_FILE.into(), key));
            }
            out
        }

        /// The databases of `saved` put in place, without what SQLite kept beside the ones they replace.
        fn put_back(&self, saved: &[(String, Vec<u8>)]) -> Result<()> {
            for (name, data) in saved.iter().filter(|(name, _)| name != KEY_FILE) {
                let file = self.profile().join(name);
                for side in ["-journal", "-wal", "-shm"] {
                    let _ = fs::remove_file(self.profile().join(format!("{name}{side}")));
                }
                fs::write(file, data)?;
            }
            Ok(())
        }

        /// The whole copies set aside in the profile.
        fn aside(&self) -> Vec<String> {
            let mut out = Vec::new();
            for folder in ["", "Network"] {
                for entry in fs::read_dir(self.profile().join(folder))
                    .into_iter()
                    .flatten()
                    .flatten()
                {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.contains(ASIDE) {
                        out.push(name);
                    }
                }
            }
            out.sort();
            out
        }

        /// Local State made immutable by root's holder, or writable again.
        fn hold_local_state(&self, held: bool) -> Result<()> {
            if held {
                files::write_text(&self.out.join("hold"), "")?;
            } else {
                let _ = fs::remove_file(self.out.join("hold"));
            }
            let mark = self.out.join("held");
            wait_until("root's holder of Local State (holder.txt)", 30.0, &mut || {
                mark.exists() == held
            })
        }

        fn pre_lock(&self) -> PathBuf {
            self.copy.data.join(format!("{KEY_FILE}.prelock"))
        }
    }

    /// The processes of the session `leader` leads: its number and its program.
    fn processes(leader: u32) -> Vec<(i32, PathBuf)> {
        let mut out = Vec::new();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            let stat = fs::read_to_string(entry.path().join("stat")).unwrap_or_default();
            if session_of(&stat) == Some(i64::from(leader)) {
                if let Ok(program) = fs::read_link(entry.path().join("exe")) {
                    out.push((pid, program));
                }
            }
        }
        out
    }

    /// How many copies of each needle the readable memory of `pid` holds.
    fn in_memory(pid: i32, needles: &[&[u8]]) -> Result<Vec<usize>> {
        let maps = fs::read_to_string(format!("/proc/{pid}/maps"))?;
        let bytes = fs::File::open(format!("/proc/{pid}/mem"))?;
        let mut found = vec![0; needles.len()];
        for (from, length) in maps.lines().filter_map(readable_mapping) {
            let mut data = vec![0u8; length];
            // the kernel's own mappings ([vvar]) refuse the read
            if let Ok(read) = bytes.read_at(&mut data, from) {
                for (count, needle) in found.iter_mut().zip(needles) {
                    *count += copies(&data[..read], needle);
                }
            }
        }
        Ok(found)
    }

    fn seed(e: &mut Edges) -> Result<()> {
        e.open(&[])?;
        let browser = e.browser()?;
        let added = browser.add(&KEYRING_PASSWORD)?;
        call(
            &browser.page,
            "Network.setCookie",
            30.0,
            json!({"name": COOKIE_NAME, "value": COOKIE_VALUE, "domain": COOKIE_DOMAIN, "path": "/",
                   "secure": true, "httpOnly": true, "expires": py::time() + 30.0 * 86400.0}),
        )?;
        // Chromium writes cookies in its own time: the name, which is not encrypted, shows in the file
        let profile = e.profile();
        wait_until("the cookie on the drive", 90.0, &mut || {
            DATABASES[1..].iter().any(|name| {
                ["", "-journal", "-wal"].iter().any(|side| {
                    fs::read(profile.join(format!("{name}{side}")))
                        .is_ok_and(|data| copies(&data, COOKIE_NAME.as_bytes()) > 0)
                })
            })
        })?;
        e.close();
        add_fixed_password(&e.copy.data)?;
        if added != "added" {
            e.add("seed", format!("password {}", py::repr(&added)));
        }
        e.open(&[])?;
        e.lock("seed")?;
        e.note("seed", format!("saved and locked: {}", list_repr(&names(&e.bytes()))));
        Ok(())
    }

    fn names(files: &[(String, Vec<u8>)]) -> Vec<String> {
        files.iter().map(|(name, _)| name.clone()).collect()
    }

    fn memory(e: &mut Edges) -> Result<()> {
        let leader = {
            let browser = e.open(&[PASSPHRASE])?;
            browser.proc.pid()
        };
        let package = fs::canonicalize(&e.copy.package)?;
        let shells: Vec<(i32, PathBuf)> = processes(leader)
            .into_iter()
            .filter(|(_, program)| !program.starts_with(&package))
            .collect();
        let end = &PASSPHRASE[PASSPHRASE.len() - 13..];
        let path = package.display().to_string();
        let mut seen = Vec::new();
        let mut control = 0;
        for (pid, program) in &shells {
            let found = in_memory(*pid, &[PASSPHRASE.as_bytes(), end.as_bytes(), path.as_bytes()])?;
            control += found[2];
            seen.push(format!(
                "{}: passphrase {}, its end {}, package path {}",
                program.display(),
                found[0],
                found[1],
                found[2]
            ));
            if found[0] + found[1] > 0 {
                e.add(
                    "memory",
                    format!("the passphrase is in the memory of {}", program.display()),
                );
            }
        }
        if control == 0 {
            e.add(
                "memory",
                "the search found nothing it must find: no launcher, or its memory was not read",
            );
        }
        e.note("memory", seen.join("; "));
        e.close();
        e.all_tagged("memory", "t10")
    }

    fn held(e: &mut Edges) -> Result<()> {
        e.ask_removal("held")?;
        e.hold_local_state(true)?;
        let from = e.output();
        let ran = e.open(&[PASSPHRASE]).map(|_| ());
        e.close();
        e.hold_local_state(false)?;
        ran?;
        let said = e.said_since(from);
        let told = said.contains("Local State could not be written or the key file could not be removed");
        e.note(
            "held",
            format!("told on stderr: {told}, key file there: {}", e.key_file.is_file()),
        );
        if !told {
            e.add("held", format!("stderr does not say it: {}", tail(&said, 400)));
        }
        if !e.key_file.is_file() {
            e.add("held", "the key file is gone, and Local State could not take the key");
        }
        if !e.state("former_key").is_empty() || e.state("locked").is_empty() {
            e.add("held", "Local State does not say locked");
        }
        e.all_tagged("held", "t10")
    }

    /// Something beside the key file that cannot be deleted: the key file is not deleted either, and the lock stays.
    fn beside(e: &mut Edges) -> Result<()> {
        if e.state("remove_pending").is_empty() {
            e.add("beside", "Local State asks for no removal before the start");
        }
        // a folder with something in it is not deleted as a file
        let stuck = e.copy.data.join(format!("{KEY_FILE}.damaged"));
        fs::create_dir_all(stuck.join("x"))?;
        let from = e.output();
        let mut ran = e.open(&[PASSPHRASE]).map(|_| ());
        if ran.is_ok() {
            ran = e.both_read("beside");
        }
        e.close();
        fs::remove_dir_all(&stuck)?;
        ran?;
        let said = e.said_since(from);
        let told = said.contains("Local State could not be written or the key file could not be removed");
        e.note(
            "beside",
            format!("told on stderr: {told}, key file there: {}", e.key_file.is_file()),
        );
        if !told {
            e.add("beside", format!("stderr does not say it: {}", tail(&said, 400)));
        }
        if !e.key_file.is_file() {
            e.add("beside", "the key file is gone while what was beside it stayed");
        }
        if !e.state("former_key").is_empty() || e.state("locked").is_empty() {
            e.add("beside", "Local State does not say locked");
        }
        e.all_tagged("beside", "t10")
    }

    /// A start with a removal asked for, held by strace at the deletion of the key file and killed there.
    fn killed_start(e: &mut Edges, step: &str, hold: Hold) -> Result<()> {
        if e.state("remove_pending").is_empty() {
            e.add(step, "Local State asks for no removal before the start");
        }
        let log = e.work.join(format!("strace-{step}.log"));
        // the path as the launcher gives it to the browser
        let key_file = fs::canonicalize(&e.copy.data)?.join(KEY_FILE);
        let under = strace(hold, &key_file.display().to_string(), &log.display().to_string());
        let program = fs::canonicalize(&e.copy.package)?.join("Application");
        let mut proc = e.copy.launch_under(&under, &[PASSPHRASE])?;
        let reached = wait_until(
            "the browser held at the key file's deletion",
            300.0,
            &mut || match hold {
                Hold::Before => !e.state("former_key").is_empty(),
                Hold::After => !e.key_file.exists(),
            },
        );
        // the browser first: strace ended first would let it go on
        for (pid, exe) in processes(proc.pid()) {
            if exe.starts_with(&program) {
                // SAFETY: kill takes plain numbers; a process that is gone gives an error, which is ignored.
                unsafe {
                    libc::kill(pid, libc::SIGKILL);
                }
            }
        }
        let ended = proc.wait_timeout(60.0).ok();
        kill_tree(&mut proc);
        if let Err(error) = reached {
            let traced = files::read_text_lossy(&log).unwrap_or_default();
            return Err(Error::Runtime(format!("{error:?}; strace: {}", tail(&traced, 300))));
        }
        let kept = e.key_file.is_file();
        e.note(
            step,
            format!(
                "killed (the launcher ended with {}); Local State has the key: {}, key file there: {kept}",
                code_text(ended),
                !e.state("former_key").is_empty()
            ),
        );
        if e.state("former_key").is_empty() {
            e.add(step, "the key file goes before Local State on the drive has the key");
        }
        if kept != (hold == Hold::Before) {
            e.add(step, format!("killed at another point: the key file is there: {kept}"));
        }
        Ok(())
    }

    fn before(e: &mut Edges) -> Result<()> {
        killed_start(e, "before", Hold::Before)?;
        let entries = e.count("--entry");
        e.open(&[PASSPHRASE])?;
        e.close();
        if e.count("--entry") != entries + 1 {
            e.add("before", "the next start did not ask for the passphrase once");
        }
        if e.key_file.exists() {
            e.add("before", "the next start did not remove the lock");
        }
        if e.state("former_key").is_empty() || !e.state("locked").is_empty() {
            e.add(
                "before",
                "after the removal Local State does not hold the key for reading, or says locked",
            );
        }
        e.opens_unlocked("before")
    }

    fn after(e: &mut Edges) -> Result<()> {
        e.open(&[])?;
        e.lock("after")?;
        e.ask_removal("after")?;
        killed_start(e, "after", Hold::After)?;
        e.opens_unlocked("after")
    }

    /// A browser that was still closing writes its Local State after the removal: a usual close of the browser that
    /// removed the lock puts the removal's record back.
    fn late(e: &mut Edges) -> Result<()> {
        e.open(&[])?;
        e.lock("late")?;
        e.ask_removal("late")?;
        let state = e.copy.data.join("Local State");
        let closing = fs::read(&state)?;
        e.open(&[PASSPHRASE])?;
        let removed = !e.key_file.exists() && !e.state("former_key").is_empty();
        let beside = e.copy.data.join("Local State.closing");
        fs::write(&beside, &closing)?;
        fs::rename(&beside, &state)?;
        let replaced = e.state("former_key").is_empty();
        e.close();
        let (key, locked) = (!e.state("former_key").is_empty(), !e.state("locked").is_empty());
        e.note(
            "late",
            format!(
                "removed at the start: {removed}; the older Local State in place: {replaced}; after the close \
                 Local State has the key: {key}, says locked: {locked}"
            ),
        );
        if !removed {
            e.add("late", "the start did not remove the lock");
        }
        if !replaced {
            e.add("late", "the older Local State was not put in place");
        }
        if !key || locked {
            e.add(
                "late",
                "a Local State written late stays after a usual close: the copy says locked and has no key file",
            );
        }
        e.opens_unlocked("late")
    }

    /// One byte of the saved password of `username` changed, the browser closed.
    fn damage_password(e: &Edges, username: &str) -> Result<bool> {
        let error = |e: sqlite::Error| Error::Runtime(format!("sqlite3.{}", e.python_name()));
        let db = Connection::open(&e.profile().join("Login Data"), false).map_err(error)?;
        let rows = db
            .rows(
                "SELECT password_value FROM logins WHERE username_value=?",
                &[username.into()],
            )
            .map_err(error)?;
        let Some(sqlite::Value::Blob(value)) = rows.into_iter().next().and_then(|r| r.into_iter().next()) else {
            return Ok(false);
        };
        let changed = flipped(&value, value.len() - 1);
        let done = db
            .run(
                "UPDATE logins SET password_value=? WHERE username_value=?",
                &[sqlite::Value::Blob(changed), username.into()],
            )
            .map_err(error)?;
        Ok(value.starts_with(b"t10") && done == 1)
    }

    fn stray(e: &mut Edges) -> Result<()> {
        e.open(&[])?;
        e.lock("stray")?;
        if !e.pre_lock().is_file() {
            e.add("stray", "the second lock wrote no pre-lock file");
        }
        e.open(&[PASSPHRASE])?;
        e.close();
        e.all_tagged("stray", "t10")?;
        if !damage_password(e, FIXED_PASSWORD.username)? {
            e.add("stray", "no saved password under the copy's key could be changed");
        }
        let _ = fs::remove_file(e.pre_lock());
        let (from, entries, questions) = (e.output(), e.count("--entry"), e.count("--question"));
        e.open(&[PASSPHRASE])?;
        let readable = e.browser()?.readable()?;
        let jar = cookies(e.browser()?)?;
        let tab = e.page()?;
        let named = wait_text(
            &|expression: &str| evaluate(&tab, expression),
            "message",
            "Login Data.thoron-without-key",
            30.0,
        )?;
        e.close();
        if e.count("--entry") != entries + 1 || e.count("--question") != questions {
            e.add("stray", "the start asked more than the passphrase");
        }
        let said = e.said_since(from);
        if !said.contains(TAKEN_OUT) {
            e.add(
                "stray",
                format!("stderr tells of no value taken out: {}", tail(&said, 400)),
            );
        }
        if !has_password(&readable, &KEYRING_PASSWORD)? || has_password(&readable, &FIXED_PASSWORD)? {
            e.add(
                "stray",
                format!("not the other password alone reads: {}", py::repr(&readable)),
            );
        }
        if !jar.iter().any(|v| *v == COOKIE_VALUE) {
            e.add("stray", "the cookie is not readable");
        }
        if e.aside() != ["Login Data.thoron-without-key"] {
            e.add("stray", format!("set aside: {}", list_repr(&e.aside())));
        }
        if !py::in_of("Login Data.thoron-without-key", &named)? {
            e.add(
                "stray",
                format!("the page does not name the copy: {}", py::repr(&named)),
            );
        }
        let from = e.output();
        e.open(&[PASSPHRASE])?;
        e.close();
        let again = e.said_since(from);
        if again.contains(TAKEN_OUT) || again.contains("not all could be taken out") || e.aside().len() != 1 {
            e.add("stray", "the start after it took values out again");
        }
        e.note(
            "stray",
            format!("set aside {}; the page: {}", list_repr(&e.aside()), py::str(&named)),
        );
        Ok(())
    }

    /// A start of the locked copy whose stderr must name `file` as not done.
    fn names_file(e: &mut Edges, file: &Path, also: &str) -> Result<()> {
        let from = e.output();
        e.open(&[PASSPHRASE])?;
        e.close();
        let said = e.said_since(from);
        let want = format!("not done: {}", file.display());
        if !said.contains(&want) || !said.contains(also) {
            e.add("named", format!("stderr does not say {want}: {}", tail(&said, 400)));
        }
        Ok(())
    }

    fn named_files(e: &mut Edges) -> Result<()> {
        let profile = fs::canonicalize(e.profile())?;
        let database = profile.join("Login Data");
        let real = e.work.join("Login Data elsewhere");
        fs::copy(&database, &real)?;
        fs::remove_file(&database)?;
        symlink(&real, &database)?;
        let named = names_file(e, &database, "a database that is a link is refused");
        fs::remove_file(&database)?;
        fs::copy(&real, &database)?;
        named?;
        let damaged = profile.join("Login Data For Account");
        let _ = fs::remove_file(profile.join("Login Data For Account-journal"));
        fs::write(&damaged, [0x5au8; 8192])?;
        let named = names_file(e, &damaged, "");
        let _ = fs::remove_file(&damaged);
        e.note(
            "named",
            "a linked Login Data and a damaged Login Data For Account were tried".into(),
        );
        named
    }

    /// The browser itself started with the passphrase on its input, without the launcher: its exit code and stderr.
    fn started_alone(e: &Edges) -> Result<(Option<i64>, String)> {
        let package = fs::canonicalize(&e.copy.package)?;
        let current = files::read_text(&package.join("Application").join("current"))?;
        let version = py::split(&current).first().map(|s| s.to_string()).unwrap_or_default();
        let input = e.work.join("typed-alone");
        files::write_text(&input, &format!("passphrase\n{PASSPHRASE}"))?;
        let output = e.work.join("alone.log");
        let mut command = Command::new(package.join("Application").join(version).join("thoron"));
        command
            .arg(format!("--user-data-dir={}", package.join("User Data").display()))
            .arg("--thoron-portable-secret-fd=0")
            .args(ARGS)
            .stdin(fs::File::open(&input)?)
            .stdout(Stdio::null())
            .stderr(fs::File::create(&output)?);
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut proc = Process::spawn(&mut command)?;
        let code = proc.wait_timeout(120.0).ok();
        kill_tree(&mut proc);
        Ok((code, files::read_text_lossy(&output).unwrap_or_default()))
    }

    fn nothing(e: &mut Edges) -> Result<Vec<(String, Vec<u8>)>> {
        // the databases of this lock, whose key goes with it
        let saved = e.bytes();
        e.all_tagged("nothing", "t10")?;
        e.ask_removal("nothing")?;
        e.open(&[PASSPHRASE])?;
        e.close();
        if e.key_file.exists() {
            e.add("nothing", "the lock was not removed");
        }
        e.open(&[])?;
        e.lock("nothing")?;
        e.put_back(&saved)?;
        let _ = fs::remove_file(e.pre_lock());
        let was = e.bytes();

        let (entries, questions, aside) = (e.count("--entry"), e.count("--question"), e.aside());
        e.copy.answer = "1";
        let mut proc = e.copy.launch(&[PASSPHRASE])?;
        let ran = e.copy.started(&mut proc, 240.0)?;
        e.copy.answer = "0";
        if ran {
            opened(proc, &e.copy.data)?.close();
            e.add(
                "nothing",
                "the copy started without asking whether to start without the values",
            );
            return Ok(saved);
        }
        let quit = Some(proc.wait_timeout(120.0)?);
        let question = e
            .copy
            .zenity()
            .into_iter()
            .rfind(|l| l.contains("[--question]"))
            .unwrap_or_default();
        if e.count("--entry") != entries + 1 || e.count("--question") != questions + 1 || quit != Some(0) {
            e.add("nothing", format!("Quit: the launcher ended with {}", code_text(quit)));
        }
        if !question.contains("under the key it had before its lock") {
            e.add("nothing", format!("the question does not say why: {question}"));
        }
        if e.bytes() != was || e.aside() != aside {
            e.add("nothing", "Quit changed a database or the key file");
        }

        let (alone, said) = started_alone(e)?;
        let _ = fs::remove_file(e.copy.data.join("Thoron Unlock Problem"));
        if alone != Some(84) || !said.contains("Thoron Portable Key.prelock") {
            e.add(
                "nothing",
                format!(
                    "without the question: exit {}, stderr {}",
                    code_text(alone),
                    tail(&said, 400)
                ),
            );
        }
        if e.bytes() != was {
            e.add(
                "nothing",
                "the start without the question changed a database or the key file",
            );
        }

        let (entries, questions) = (e.count("--entry"), e.count("--question"));
        e.open(&[PASSPHRASE, PASSPHRASE])?;
        e.close();
        if e.count("--entry") != entries + 2 || e.count("--question") != questions + 1 {
            e.add(
                "nothing",
                "not the passphrase, one question and the passphrase once more were asked",
            );
        }
        let new: Vec<String> = e.aside().into_iter().filter(|name| !aside.contains(name)).collect();
        if !["Login Data", "Cookies"]
            .iter()
            .all(|name| new.iter().any(|n| n.starts_with(&format!("{name}{ASIDE}"))))
        {
            e.add(
                "nothing",
                format!("not a whole copy of each database is kept: {}", list_repr(&new)),
            );
        }
        e.note(
            "nothing",
            format!(
                "Quit: {}; alone: exit {}; set aside {}",
                code_text(quit),
                code_text(alone),
                list_repr(&new)
            ),
        );
        Ok(saved)
    }

    fn linked(e: &mut Edges, saved: &[(String, Vec<u8>)]) -> Result<()> {
        // locked values in both databases again, whatever key they are under
        e.put_back(saved)?;
        e.all_tagged("linked", "t10")?;
        let elsewhere = e.work.join("Default elsewhere");
        fs::rename(e.profile(), &elsewhere)?;
        symlink(&elsewhere, e.profile())?;
        fs::rename(&e.key_file, e.work.join("key file taken"))?;
        let (was, questions) = (e.bytes(), e.count("--question"));
        let mut proc = e.copy.launch(&[])?;
        let ran = e.copy.started(&mut proc, 240.0)?;
        if ran {
            opened(proc, &e.copy.data)?.close();
            e.add("linked", "the copy started on a linked profile");
            return Ok(());
        }
        let code = Some(proc.wait_timeout(120.0)?);
        let window = e
            .copy
            .zenity()
            .into_iter()
            .rfind(|l| l.contains("[--error]"))
            .unwrap_or_default();
        e.note("linked", format!("exit {}; {window}", code_text(code)));
        if code != Some(82) || e.count("--question") != questions + 1 {
            e.add(
                "linked",
                format!("the launcher ended with {} after its question", code_text(code)),
            );
        }
        if !window.contains("could not be set aside") {
            e.add("linked", format!("no window says why: {window}"));
        }
        if e.bytes() != was {
            e.add("linked", "a database changed");
        }
        Ok(())
    }

    fn all(e: &mut Edges) -> Result<()> {
        seed(e)?;
        memory(e)?;
        held(e)?;
        beside(e)?;
        before(e)?;
        after(e)?;
        late(e)?;
        stray(e)?;
        named_files(e)?;
        let saved = nothing(e)?;
        linked(e, &saved)
    }

    /// Every step inside the test machine, as the user tester in a D-Bus session with GNOME's keyring.
    pub fn probe(_tools: &Path, package: &Path, out: &Path) -> Result<u8> {
        let results = out.parent().unwrap_or(Path::new("/")).to_path_buf();
        // on the machine's own drive, not in the results on Windows' one: links and renames of the profile
        let work = package.parent().unwrap_or(Path::new("/")).join("edges-work");
        files::rmtree(&work);
        fs::create_dir_all(&work)?;
        let copy = Copy::new(package, &work)?;
        let key_file = copy.data.join(KEY_FILE);
        let mut e = Edges {
            copy,
            work,
            out: results,
            key_file,
            problems: crate::machine::steps(&STEPS),
            notes: Map::new(),
            b: None,
        };
        if let Err(error) = all(&mut e) {
            // the reason goes into the results; the host reads it. The steps after the one that stopped never ran.
            crate::machine::push(&mut e.problems, "error", named(&error));
            for step in STEPS {
                if !e.notes.contains_key(step) {
                    e.add(step, "not reached, or not to its end");
                }
            }
        }
        e.close();
        let _ = e.hold_local_state(false);
        let launcher = files::read_text_lossy(&e.copy.output).unwrap_or_default();
        e.notes.insert("launcher".into(), json!(tail(&launcher, 6000)));
        let problems: Map = e.problems.into_iter().map(|(s, i)| (s, json!(i))).collect();
        files::write_text(out, &py::dumps(&json!({"problems": problems, "notes": e.notes})))?;
        Ok(0)
    }
}

/// The probe runs inside a Linux test machine only.
#[cfg(not(unix))]
pub use crate::portable_lock::probe;

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let check = Check {
        command: COMMAND,
        doc: DOC,
        title: "LINUX PORTABLE LOCK EDGES CHECK",
        script: script(),
        probe,
    };
    cli_of(&check, argv, out, err)
}
