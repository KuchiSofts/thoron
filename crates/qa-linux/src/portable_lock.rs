// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux linux-portable-lock-check`: a Linux portable copy locked with a passphrase, end to end (ROADMAP
//! P4.9 on Linux), run on Windows. Its whole description, its help, is [`DOC`]; `probe` is the part that runs inside
//! the test machine (Linux only).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_key_ceremony::crypto::{aes_gcm_decrypt, aes_gcm_encrypt};
use thoron_qa::error::{Error, Result};
use thoron_qa::linux_keyring_check::SavedPassword;
use thoron_qa::linux_package_check::{read, wsl_path};
use thoron_qa::py;
use thoron_qa::wsl_test_vm as vm;

use crate::cli;
use crate::dark_mode::probe_results;
use crate::machine::{self, list_repr, tail};

pub use crate::texts::{
    PORTABLE_LOCK_DOC as DOC, PORTABLE_LOCK_FAKE_ZENITY as FAKE_ZENITY, PORTABLE_LOCK_SCRIPT as SCRIPT,
};
/// The second password (Chromium's fixed key, "v10"), as the settings import check writes it into Login Data.
pub use thoron_qa::linux_settings_import_check::FIXED_PASSWORD;

pub const STEPS: [&str; 15] = [
    "seed", "lock", "wrong", "unlock", "second", "recovery", "remember", "change", "tampered", "forged", "remove",
    "relock", "at-risk", "taken", "missing",
];
pub const PASSPHRASE: &str = "violet harbour lantern seven";
pub const NEW_PASSPHRASE: &str = "quiet orchard copper ninety";
pub const KEY_FILE: &str = "Thoron Portable Key";
pub const BACKUP_SUFFIX: &str = ".thoron-before-lock";
pub const KEYRING_PASSWORD: SavedPassword<'static> = SavedPassword {
    url: "https://example.org/login",
    username: "thoron-lock-keyring",
    password: "made-up-lock-keyring-secret",
};
pub const COOKIE_NAME: &str = "thoron_lock";
pub const COOKIE_VALUE: &str = "made-up-lock-cookie-value";
pub const COOKIE_DOMAIN: &str = "example.org";
pub const ARGS: [&str; 9] = [
    "--headless=new",
    "--no-first-run",
    "--no-default-browser-check",
    "--password-store=gnome-libsecret",
    "--disable-background-networking",
    "--disable-component-update",
    "--remote-debugging-address=127.0.0.1",
    "--remote-debugging-port=0",
    "about:blank",
];
pub const PAGE_URL: &str = "chrome://thoron-portable/";
/// Where Chromium keeps the encrypted values (components/thoron_portable_key/reencrypt_linux.cc).
pub const VALUES: [(&str, &str, &str); 4] = [
    ("Login Data", "logins", "password_value"),
    ("Login Data", "password_notes", "value"),
    ("Network/Cookies", "cookies", "encrypted_value"),
    ("Cookies", "cookies", "encrypted_value"),
];

/// The programs of the Linux build that go into the machine.
pub const PROGRAMS: [&str; 1] = ["thoron-qa-linux"];

// ----- pure parts, tested on Windows ------------------------------------------------------------------------------

/// The three bytes before an encrypted value: "v10", "v11" (Chromium's keys) or "t10" (the copy's own).
pub fn tag_of(value: &[u8]) -> String {
    if value.len() <= 3 {
        return String::new();
    }
    value[..3]
        .iter()
        .map(|&b| if b < 128 { b as char } else { '\u{fffd}' })
        .collect()
}

/// Values whose tag is not one of `want`, by database column.
pub fn tags_problems(tags: &[(String, Vec<String>)], want: &[&str]) -> Vec<String> {
    let mut sorted: Vec<&(String, Vec<String>)> = tags.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let wanted: BTreeSet<String> = want.iter().map(|w| w.to_string()).collect();
    let mut out = Vec::new();
    for (place, found) in sorted {
        let have: BTreeSet<String> = found.iter().cloned().collect();
        if have.difference(&wanted).next().is_some() {
            let have: Vec<String> = have.into_iter().collect();
            let wanted: Vec<String> = wanted.iter().cloned().collect();
            out.push(format!(
                "{place}: {} value(s), tags {}, not {}",
                found.len(),
                list_repr(&have),
                list_repr(&wanted)
            ));
        }
    }
    out
}

/// Local State's former key: 32 bytes in base64.
fn key_of(text: &str) -> Option<[u8; 32]> {
    STANDARD.decode(text).ok()?.try_into().ok()
}

/// `plain` as a lock with `key` keeps it: "t10", a 12-byte nonce, then the text and its tag, AES-256-GCM
/// (components/thoron_portable_key/reencrypt_linux.cc). The nonce is fixed: one value for each made-up key.
pub fn sealed_with(key: &str, plain: &[u8]) -> Option<Vec<u8>> {
    let nonce = [7u8; 12];
    let body = aes_gcm_encrypt(&key_of(key)?, &nonce, plain, b"");
    Some([b"t10".as_slice(), &nonce, &body].concat())
}

/// How many of `values` the lock with `key` wrote (`sealed_with`), and how many there are.
pub fn opened_by(key: &str, values: &[(String, Vec<Vec<u8>>)]) -> (usize, usize) {
    let opens = |value: &&Vec<u8>| {
        let nonce = value.get(3..15).and_then(|n| n.try_into().ok());
        tag_of(value) == "t10"
            && key_of(key)
                .zip(nonce)
                .is_some_and(|(key, nonce): ([u8; 32], [u8; 12])| {
                    aes_gcm_decrypt(&key, &nonce, &value[15..], b"").is_some()
                })
    };
    let all = || values.iter().flat_map(|(_, found)| found);
    (all().filter(opens).count(), all().count())
}

/// How many times the stand-in zenity was asked for `kind` (--entry, --error, --question).
pub fn asked(zenity_log: &[String], kind: &str) -> usize {
    let mark = format!("[{kind}]");
    zenity_log.iter().filter(|line| line.contains(&mark)).count()
}

/// The key file with one bit changed inside the passphrase lock's salt.
pub fn flipped(data: &[u8], at: usize) -> Vec<u8> {
    let mut changed = data.to_vec();
    changed[at] ^= 0x01;
    changed
}

// ----- inside the test machine ------------------------------------------------------------------------------------

#[cfg(unix)]
pub use probe::probe;

#[cfg(unix)]
pub(crate) mod probe {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use thoron_common::pyjson::{json, Map, Value};
    use thoron_common::sqlite::{self, Connection};
    use thoron_qa::error::{Error, Result};
    use thoron_qa::files;
    use thoron_qa::linux_keyring_check::{evaluate, Browser};
    use thoron_qa::linux_settings_import_check::{add_fixed_password, call, page};
    use thoron_qa::process::{self, Process};
    use thoron_qa::py;

    use super::*;
    use crate::dark_mode::named;
    use crate::keyring::{has_password, site};
    use crate::machine::{repr, tail};

    fn db_error(e: sqlite::Error) -> Error {
        Error::Runtime(format!("sqlite3.{}", e.python_name()))
    }

    /// The unpacked portable package and its launcher, started with the stand-in zenity.
    pub struct Copy {
        pub package: PathBuf,
        pub data: PathBuf,
        bin: PathBuf,
        typed: PathBuf,
        zenity_log: PathBuf,
        pub output: PathBuf,
        /// What the stand-in answers to a question: "0" (start without them) or "1" (Quit).
        pub answer: &'static str,
    }

    /// A browser the launcher started: DevTools on its password page.
    pub fn opened(proc: Process, profile: &Path) -> Result<Browser> {
        let text = files::read_text(&profile.join("DevToolsActivePort"))?;
        let first = py::split(&text).first().map(|s| s.to_string()).unwrap_or_default();
        let port = py::int(&first)
            .and_then(|p| u16::try_from(p).ok())
            .ok_or_else(|| Error::Value(format!("invalid literal for int() with base 10: {}", repr(&first))))?;
        py::sleep(3.0);
        let target = thoron_qa::http::put_json(
            &format!("http://127.0.0.1:{port}/json/new?chrome://password-manager/passwords"),
            10.0,
        )?;
        py::sleep(4.0);
        Ok(Browser {
            profile: profile.to_path_buf(),
            proc,
            port,
            page: target,
        })
    }

    pub(crate) fn cookies(b: &Browser) -> Result<Vec<Value>> {
        let found = call(&b.page, "Network.getAllCookies", 30.0, json!({}))?;
        // `[c.get("value") for c in found.get("cookies", []) if c.get("name") == COOKIE["name"]]`
        let listed = py::get_of(&found, "cookies")?.cloned().unwrap_or_else(|| json!([]));
        let mut out = Vec::new();
        for c in py::iter_of(&listed)? {
            if py::eq_of(py::get_of(&c, "name")?, &json!(COOKIE_NAME)) {
                out.push(py::get_of(&c, "value")?.cloned().unwrap_or(Value::Null));
            }
        }
        Ok(out)
    }

    impl Copy {
        pub fn new(package: &Path, work: &Path) -> Result<Copy> {
            let bin = work.join("fake-bin");
            fs::create_dir_all(&bin)?;
            files::write_text(&bin.join("zenity"), FAKE_ZENITY)?;
            fs::set_permissions(bin.join("zenity"), fs::Permissions::from_mode(0o755))?;
            let copy = Copy {
                package: package.to_path_buf(),
                data: package.join("User Data"),
                bin,
                typed: work.join("typed"),
                zenity_log: work.join("zenity.log"),
                output: work.join("launcher.log"),
                answer: "0",
            };
            files::write_text(&copy.zenity_log, "")?;
            Ok(copy)
        }

        pub fn launch(&self, typed: &[&str]) -> Result<Process> {
            self.launch_under(&[], typed)
        }

        /// The launcher started by `before` (a program and its arguments), or by itself.
        pub fn launch_under(&self, before: &[String], typed: &[&str]) -> Result<Process> {
            let lines: String = typed.iter().map(|t| format!("{t}\n")).collect();
            files::write_text(&self.typed, &lines)?;
            let _ = fs::remove_file(self.data.join("DevToolsActivePort"));
            let log = fs::OpenOptions::new().create(true).append(true).open(&self.output)?;
            let launcher = self.package.join("thoron");
            let mut command = match before.split_first() {
                Some((program, arguments)) => {
                    let mut command = Command::new(program);
                    command.args(arguments).arg(&launcher);
                    command
                }
                None => Command::new(&launcher),
            };
            command
                .args(ARGS)
                .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
                .env("DISPLAY", ":99")
                .env("TYPED", &self.typed)
                .env("ZENITY_LOG", &self.zenity_log)
                .env("ANSWER", self.answer)
                .stdout(log.try_clone()?)
                .stderr(log)
                .stdin(Stdio::null());
            use std::os::unix::process::CommandExt;
            // SAFETY: setsid is async-signal-safe and touches nothing of the parent; it runs in the child between
            // fork and exec.
            unsafe {
                command.pre_exec(|| {
                    libc::setsid();
                    Ok(())
                });
            }
            Process::spawn(&mut command)
        }

        /// True once the browser runs (DevTools is up), False when the launcher ended first.
        pub fn started(&self, proc: &mut Process, timeout: f64) -> Result<bool> {
            let end = py::monotonic() + timeout;
            while py::monotonic() < end {
                let port = self.data.join("DevToolsActivePort");
                if port.is_file() && !py::split(&files::read_text(&port).unwrap_or_default()).is_empty() {
                    return Ok(true);
                }
                if proc.poll().is_some() {
                    return Ok(false);
                }
                py::sleep(0.5);
            }
            Err(Error::Runtime("the browser neither started nor ended".into()))
        }

        pub fn zenity(&self) -> Vec<String> {
            let text = files::read_text_lossy(&self.zenity_log).unwrap_or_default();
            py::splitlines(&text).into_iter().map(String::from).collect()
        }

        pub fn open(&self, typed: &[&str]) -> Result<Browser> {
            let mut proc = self.launch(typed)?;
            if !self.started(&mut proc, 240.0)? {
                let code = proc.poll().map(|c| c.to_string()).unwrap_or_else(|| "None".into());
                return Err(Error::Runtime(format!("the copy did not start (exit {code})")));
            }
            opened(proc, &self.data)
        }

        pub fn values(&self) -> Result<Vec<(String, Vec<Vec<u8>>)>> {
            let mut out = Vec::new();
            for (file, table, column) in VALUES {
                let path = self.data.join("Default").join(file);
                if !path.is_file() {
                    continue;
                }
                let db = Connection::open(&path, true).map_err(db_error)?;
                let there = db
                    .rows(
                        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?",
                        &[table.into()],
                    )
                    .map_err(db_error)?;
                if !there.is_empty() {
                    let rows = db
                        .rows(&format!("SELECT {column} FROM {table}"), &[])
                        .map_err(db_error)?;
                    let found: Vec<Vec<u8>> = rows
                        .into_iter()
                        .filter_map(|r| match r.into_iter().next() {
                            Some(sqlite::Value::Blob(b)) if !b.is_empty() => Some(b),
                            Some(sqlite::Value::Text(t)) if !t.is_empty() => Some(t.into_bytes()),
                            _ => None,
                        })
                        .collect();
                    out.push((format!("{file}:{table}.{column}"), found));
                }
            }
            Ok(out)
        }

        /// The password of `entry` put back under `key` while the browser is closed, as a removal leaves one it could
        /// not turn. True when one row was written.
        pub fn seal_password(&self, key: &str, entry: &SavedPassword) -> Result<bool> {
            let Some(sealed) = sealed_with(key, entry.password.as_bytes()) else {
                return Ok(false);
            };
            let db = Connection::open(&self.data.join("Default").join("Login Data"), false).map_err(db_error)?;
            let rows = db
                .run(
                    "UPDATE logins SET password_value=? WHERE username_value=?",
                    &[sqlite::Value::Blob(sealed), entry.username.into()],
                )
                .map_err(db_error)?;
            Ok(rows == 1)
        }

        pub fn tags(&self) -> Result<Vec<(String, Vec<String>)>> {
            Ok(self
                .values()?
                .into_iter()
                .map(|(place, found)| (place, found.iter().map(|v| tag_of(v)).collect()))
                .collect())
        }

        pub fn local_state(&self) -> Result<Value> {
            let state = py::loads(&files::read_text(&self.data.join("Local State"))?)?;
            Ok(py::get_of(&state, "thoron_portable")?
                .cloned()
                .unwrap_or_else(|| json!({})))
        }

        /// What someone holding the drive can do: Local State is plain JSON.
        pub fn edit_local_state(&self, changes: &[(&str, Value)]) -> Result<()> {
            let path = self.data.join("Local State");
            let mut state = py::loads(&files::read_text(&path)?)?;
            // `state.setdefault("thoron_portable", {}).update(changes)`, with Python's errors for another shape
            let kind = state.type_name();
            let Value::Map(map) = &mut state else {
                return Err(Error::Attribute(format!(
                    "'{kind}' object has no attribute 'setdefault'"
                )));
            };
            let portable = map.entry("thoron_portable").or_insert_with(|| json!({}));
            let kind = portable.type_name();
            let Value::Map(portable) = portable else {
                return Err(Error::Attribute(format!("'{kind}' object has no attribute 'update'")));
            };
            for (key, value) in changes {
                portable.insert((*key).into(), value.clone());
            }
            files::write_text(&path, &py::dumps(&state))?;
            Ok(())
        }

        /// The copy's "remember this PC" items in the user's keyring.
        pub fn keyring_items(&self) -> Result<usize> {
            // bytes: secret-tool also prints each item's secret, which here is a random key, not text
            let found = process::run(
                Command::new("secret-tool").args(["search", "--all", "application", "thoron-portable"]),
                Some(30.0),
            )?;
            let mut all = found.stdout.clone();
            all.extend_from_slice(&found.stderr);
            Ok(all
                .split(|&b| b == b'\n' || b == b'\r')
                .filter(|line| line.starts_with(b"[/"))
                .count())
        }

        pub fn leftovers(&self) -> Vec<String> {
            let mut found = Vec::new();
            walk(&self.data, &mut |p| {
                if p.file_name()
                    .is_some_and(|n| n.to_string_lossy().ends_with(BACKUP_SUFFIX))
                {
                    if let Ok(relative) = p.strip_prefix(&self.data) {
                        found.push(relative.display().to_string());
                    }
                }
            });
            found.sort();
            found
        }

        pub fn plain_in_files(&self) -> Vec<String> {
            let secrets = [KEYRING_PASSWORD.password, FIXED_PASSWORD.password, COOKIE_VALUE];
            let mut out = std::collections::BTreeSet::new();
            for (file, _, _) in VALUES {
                let (folder, start) = match file.rsplit_once('/') {
                    Some((folder, name)) => (self.data.join("Default").join(folder), name),
                    None => (self.data.join("Default"), file),
                };
                for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    let path = entry.path();
                    if !name.starts_with(start) || !path.is_file() {
                        continue;
                    }
                    let data = fs::read(&path).unwrap_or_default();
                    if secrets.iter().any(|s| data.windows(s.len()).any(|w| w == s.as_bytes())) {
                        out.insert(name);
                    }
                }
            }
            out.into_iter().collect()
        }
    }

    fn walk(folder: &Path, each: &mut dyn FnMut(&Path)) {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            each(&path);
            if fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                walk(&path, each);
            }
        }
    }

    pub(crate) fn wait_until(what: &str, timeout: f64, ready: &mut dyn FnMut() -> bool) -> Result<()> {
        let end = py::monotonic() + timeout;
        while !ready() {
            if py::monotonic() >= end {
                return Err(Error::Runtime(format!("not within {timeout:.0} s: {what}")));
            }
            py::sleep(0.2);
        }
        Ok(())
    }

    /// `chrome://thoron-portable` in a tab of its own, once it shows whether the copy is locked: what is typed before
    /// its script ran is lost.
    pub(crate) fn lock_page(port: u16) -> Result<Value> {
        let tab = page(port, PAGE_URL)?;
        let shown = "document.readyState === 'complete' && (!document.getElementById('unlocked').hidden || \
                     !document.getElementById('locked').hidden)";
        // only `true`: on a page not drawn yet the script throws, and what it threw is a value too
        wait_until("the page of the lock", 60.0, &mut || {
            matches!(evaluate(&tab, shown), Ok(Value::Bool(true)))
        })?;
        Ok(tab)
    }

    /// The page asks for the lock to be confirmed; it shows a recovery key at the same moment.
    pub(crate) fn confirm_step(run: &dyn Fn(&str) -> Result<Value>) -> Result<()> {
        wait_until("the page's confirm step", 60.0, &mut || {
            matches!(run("!document.getElementById('confirm').hidden"), Ok(Value::Bool(true)))
        })
    }

    /// `_wait_text()`: what the page gave (`... or ""`), kept as it is; `want in text` with Python's in.
    pub(crate) fn wait_text(
        run: &dyn Fn(&str) -> Result<Value>,
        element: &str,
        want: &str,
        timeout: f64,
    ) -> Result<Value> {
        let end = py::monotonic() + timeout;
        let mut text = json!("");
        let expression = format!(
            "(document.getElementById({}) || {{}}).textContent || ''",
            py::dumps(&json!(element))
        );
        while py::monotonic() < end {
            text = py::or_else(run(&expression)?, json!(""));
            if py::in_of(want, &text)? {
                return Ok(text);
            }
            py::sleep(0.5);
        }
        Ok(text)
    }

    pub(crate) fn lock_form(pass: &str, recovery: bool) -> String {
        format!(
            "(() => {{ document.getElementById('pass').value = {p};\n                document.getElementById('repeat').value = {p};\n                document.getElementById('with-recovery').checked = {r};\n                document.getElementById('next').click(); }})()",
            p = py::dumps(&json!(pass)),
            r = if recovery { "true" } else { "false" }
        )
    }

    fn tags_json(tags: &[(String, Vec<String>)]) -> String {
        let map: Map = tags.iter().map(|(p, t)| (p.clone(), json!(t))).collect();
        py::dumps(&Value::Map(map))
    }

    fn tag_list<'a>(tags: &'a [(String, Vec<String>)], place: &str) -> &'a [String] {
        tags.iter()
            .find(|(p, _)| p == place)
            .map(|(_, t)| t.as_slice())
            .unwrap_or(&[])
    }

    pub(crate) type Problems = Vec<(String, Vec<String>)>;

    pub(crate) fn add(problems: &mut Problems, step: &str, issue: String) {
        crate::machine::push(problems, step, issue);
    }

    /// `any(KEYRING_PASSWORD["password"] == t for t in readable.values())`: `.values()` of what is no dict is
    /// Python's AttributeError.
    fn readable_password(readable: &Value) -> Result<bool> {
        match readable {
            Value::Map(m) => Ok(m.values().any(|t| *t == KEYRING_PASSWORD.password)),
            other => Err(Error::Attribute(format!(
                "'{}' object has no attribute 'values'",
                other.type_name()
            ))),
        }
    }

    /// Every step inside the test machine, as the user tester in a D-Bus session with GNOME's keyring.
    pub fn probe(_tools: &Path, package: &Path, out: &Path) -> Result<u8> {
        let work = out.parent().unwrap_or(Path::new("/")).join("lock-work");
        files::rmtree(&work);
        fs::create_dir_all(&work)?;
        let copy = Copy::new(package, &work)?;
        let mut problems: Problems = crate::machine::steps(&STEPS);
        let mut notes = Map::new();
        let key_file = copy.data.join(KEY_FILE);
        let mut b: Option<Browser> = None;
        let done = (|| -> Result<()> {
            // seed
            b = Some(copy.open(&[])?);
            let browser = b.as_mut().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let added = browser.add(&KEYRING_PASSWORD)?;
            let set_cookie = call(
                &browser.page,
                "Network.setCookie",
                30.0,
                json!({"name": COOKIE_NAME, "value": COOKIE_VALUE, "domain": COOKIE_DOMAIN, "path": "/",
                       "secure": true, "httpOnly": true, "expires": py::time() + 30.0 * 86400.0}),
            )?;
            let set_cookie = py::get_of(&set_cookie, "success")?.cloned().unwrap_or(Value::Null);
            py::sleep(40.0); // Chromium writes cookies to disk every 30 seconds
            close(&mut b);
            add_fixed_password(&copy.data)?;
            let seeded = copy.tags()?;
            notes.insert("seed".into(), json!(tags_json(&seeded)));
            if added != "added" || !matches!(set_cookie, Value::Bool(true)) {
                add(
                    &mut problems,
                    "seed",
                    format!("password {}, cookie {}", py::repr(&added), py::repr(&set_cookie)),
                );
            }
            let mut logins = tag_list(&seeded, "Login Data:logins.password_value").to_vec();
            logins.sort();
            if logins != ["v10", "v11"] {
                add(
                    &mut problems,
                    "seed",
                    format!(
                        "the passwords are not one v10 and one v11: {}",
                        crate::machine::list_repr(&logins)
                    ),
                );
            }
            if !seeded
                .iter()
                .any(|(place, found)| place.ends_with("cookies.encrypted_value") && !found.is_empty())
            {
                add(&mut problems, "seed", "no cookie in the database".into());
            }

            // lock
            b = Some(copy.open(&[])?);
            let browser = b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let tab = lock_page(browser.port)?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&lock_form(PASSPHRASE, true))?;
            confirm_step(&run)?;
            let recovery = run("document.getElementById('recovery-key').textContent")?;
            let recovery = if py::truthy(&recovery) {
                py::str(&recovery)
            } else {
                String::new()
            };
            run(&format!(
                "(() => {{ document.getElementById('last-group').value = {};\n                document.getElementById('lock').click(); }})()",
                py::dumps(&json!(tail(&recovery, 4)))
            ))?;
            let said = wait_text(&run, "message", "locked with your passphrase", 120.0)?;
            close(&mut b);
            let state = copy.local_state()?;
            notes.insert("lock".into(), py::slice_to(&said, 200)?);
            if !py::in_of("locked with your passphrase", &said)? {
                add(&mut problems, "lock", format!("the page said {}", py::repr(&said)));
            }
            if recovery.replace('-', "").chars().count() != 32 {
                add(
                    &mut problems,
                    "lock",
                    format!("no recovery key shown ({})", repr(&recovery)),
                );
            }
            if !key_file.is_file() {
                add(&mut problems, "lock", "no key file".into());
            }
            if !matches!(py::get_of(&state, "locked")?, Some(Value::Bool(true)))
                || !matches!(py::get_of(&state, "reencrypt_pending")?, Some(Value::Bool(true)))
            {
                add(&mut problems, "lock", format!("Local State: {}", py::repr(&state)));
            }
            if copy.tags()? != seeded {
                add(
                    &mut problems,
                    "lock",
                    format!(
                        "the values changed before the next start: {}",
                        py::repr(&tags_value(&copy.tags()?))
                    ),
                );
            }

            // wrong
            let before_key = if key_file.is_file() {
                fs::read(&key_file)?
            } else {
                Vec::new()
            };
            let before_values = copy.values()?;
            let mut proc = copy.launch(&["not the passphrase at all"])?;
            let ran = copy.started(&mut proc, 240.0)?;
            let code = if ran { None } else { Some(proc.wait_timeout(120.0)?) };
            notes.insert(
                "wrong".into(),
                json!(format!(
                    "exit {}, asked {} time(s)",
                    code_text(code),
                    asked(&copy.zenity(), "--entry")
                )),
            );
            if ran {
                add(
                    &mut problems,
                    "wrong",
                    "the browser started with a wrong passphrase".into(),
                );
                opened(proc, &copy.data)?.close();
            }
            if code != Some(0) {
                add(
                    &mut problems,
                    "wrong",
                    format!(
                        "quitting the question did not end the launcher with 0 (exit {})",
                        code_text(code)
                    ),
                );
            }
            if asked(&copy.zenity(), "--entry") != 2 {
                add(
                    &mut problems,
                    "wrong",
                    format!(
                        "the launcher did not ask again: {}",
                        crate::machine::list_repr(&copy.zenity())
                    ),
                );
            }
            if fs::read(&key_file)? != before_key || copy.values()? != before_values {
                add(&mut problems, "wrong", "the key file or a database changed".into());
            }

            // unlock
            b = Some(copy.open(&[PASSPHRASE])?);
            let browser = b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let readable = browser.readable()?;
            let jar = cookies(browser)?;

            // second
            let entries = asked(&copy.zenity(), "--entry");
            let singleton = copy.data.join("SingletonLock");
            let lock_link = if fs::symlink_metadata(&singleton).is_ok_and(|m| m.file_type().is_symlink()) {
                fs::read_link(&singleton)?.display().to_string()
            } else {
                String::new()
            };
            let mut second = copy.launch(&[])?;
            let second_code = match second.wait_timeout(120.0) {
                Ok(code) => Some(code),
                Err(Error::Expired(_)) => {
                    thoron_qa::bench::kill_tree(&mut second);
                    None
                }
                Err(e) => return Err(e),
            };
            notes.insert(
                "second".into(),
                json!(format!(
                    "exit {}, singleton lock {}",
                    code_text(second_code),
                    if lock_link.is_empty() { "missing" } else { "there" }
                )),
            );
            if asked(&copy.zenity(), "--entry") != entries {
                add(
                    &mut problems,
                    "second",
                    "the second start asked for the passphrase".into(),
                );
            }
            // Chromium's own answer: 0 when the open browser took the start, 21 (profile in use) when it did not
            // answer it (a headless one opens no window); never a second browser on the same profile
            if !matches!(second_code, Some(0) | Some(21)) {
                add(
                    &mut problems,
                    "second",
                    format!("the second start ended with {}", code_text(second_code)),
                );
            }
            py::sleep(40.0);
            close(&mut b);
            let tags = copy.tags()?;
            notes.insert("unlock".into(), json!(tags_json(&tags)));
            for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
                if !has_password(&readable, &entry)? {
                    add(
                        &mut problems,
                        "unlock",
                        format!("{} is not readable: {}", site(&entry), py::repr(&readable)),
                    );
                }
            }
            if !jar.iter().any(|v| *v == COOKIE_VALUE) {
                add(
                    &mut problems,
                    "unlock",
                    format!("the cookie is not readable: {}", py::repr(&Value::List(jar.clone()))),
                );
            }
            for issue in tags_problems(&tags, &["t10"]) {
                add(&mut problems, "unlock", issue);
            }
            if tag_list(&tags, "Login Data:logins.password_value").is_empty() {
                add(&mut problems, "unlock", "no password left in Login Data".into());
            }
            if !copy.leftovers().is_empty() {
                add(
                    &mut problems,
                    "unlock",
                    format!("checked copies left: {}", crate::machine::list_repr(&copy.leftovers())),
                );
            }
            if !matches!(
                py::get_of(&copy.local_state()?, "reencrypt_pending")?,
                Some(Value::Bool(false))
            ) {
                add(
                    &mut problems,
                    "unlock",
                    format!("still pending: {}", py::repr(&copy.local_state()?)),
                );
            }
            if !copy.plain_in_files().is_empty() {
                add(
                    &mut problems,
                    "unlock",
                    format!(
                        "a value is in a file as it is: {}",
                        crate::machine::list_repr(&copy.plain_in_files())
                    ),
                );
            }

            // recovery
            let typed = recovery.replace('-', "").to_lowercase();
            b = Some(copy.open(&[&typed])?);
            let readable = b.as_ref().map(|b| b.readable()).transpose()?.unwrap_or(Value::Null);
            close(&mut b);
            let listed = py::len_of(&readable)?;
            notes.insert("recovery".into(), json!(format!("{listed} password(s) listed")));
            if !readable_password(&readable)? {
                add(
                    &mut problems,
                    "recovery",
                    format!("the password is not readable: {}", py::repr(&readable)),
                );
            }

            // remember
            b = Some(copy.open(&[PASSPHRASE])?);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run("document.getElementById('remember-pc').click()")?;
            let remembered = wait_text(&run, "message", "remembered", 120.0)?;
            close(&mut b);
            let items_remembered = copy.keyring_items()?;
            let entries = asked(&copy.zenity(), "--entry");
            b = Some(copy.open(&[])?);
            let readable = b.as_ref().map(|b| b.readable()).transpose()?.unwrap_or(Value::Null);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run("document.getElementById('forget-pc').click()")?;
            let forgotten = wait_text(&run, "message", "forgotten", 120.0)?;
            close(&mut b);
            let items_forgotten = copy.keyring_items()?;
            let asked_remembered = asked(&copy.zenity(), "--entry") - entries;
            let entries = asked(&copy.zenity(), "--entry");
            b = Some(copy.open(&[PASSPHRASE])?);
            close(&mut b);
            notes.insert(
                "remember".into(),
                json!(format!(
                    "{} / {} / keyring items {items_remembered}, then {items_forgotten}",
                    py::str(&py::slice_to(&remembered, 90)?),
                    py::str(&py::slice_to(&forgotten, 60)?)
                )),
            );
            if items_remembered != 1 || items_forgotten != 0 {
                add(
                    &mut problems,
                    "remember",
                    format!(
                        "the keyring held {items_remembered} item(s) once remembered and {items_forgotten} once \
                         forgotten (want 1, then 0)"
                    ),
                );
            }
            if !py::in_of("keyring", &remembered)? {
                add(
                    &mut problems,
                    "remember",
                    format!("the page said {}", py::repr(&remembered)),
                );
            }
            if asked_remembered != 0 {
                add(
                    &mut problems,
                    "remember",
                    "a remembered PC was asked for the passphrase".into(),
                );
            }
            if !readable_password(&readable)? {
                add(
                    &mut problems,
                    "remember",
                    format!("the password is not readable: {}", py::repr(&readable)),
                );
            }
            if !py::in_of("forgotten", &forgotten)? || asked(&copy.zenity(), "--entry") - entries != 1 {
                add(
                    &mut problems,
                    "remember",
                    format!(
                        "after forgetting this PC the copy did not ask again ({})",
                        py::repr(&forgotten)
                    ),
                );
            }

            // change
            b = Some(copy.open(&[PASSPHRASE])?);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&format!(
                "(() => {{ document.getElementById('current').value = {};\n                document.getElementById('fresh').value = {n};\n                document.getElementById('fresh-repeat').value = {n};\n                document.getElementById('change').click(); }})()",
                py::dumps(&json!(PASSPHRASE)),
                n = py::dumps(&json!(NEW_PASSPHRASE))
            ))?;
            let changed = wait_text(&run, "message", "changed", 120.0)?;
            close(&mut b);
            let entries = asked(&copy.zenity(), "--entry");
            b = Some(copy.open(&[PASSPHRASE, NEW_PASSPHRASE])?);
            let readable = b.as_ref().map(|b| b.readable()).transpose()?.unwrap_or(Value::Null);
            close(&mut b);
            notes.insert("change".into(), py::slice_to(&changed, 200)?);
            if !py::in_of("changed", &changed)? {
                add(&mut problems, "change", format!("the page said {}", py::repr(&changed)));
            }
            if asked(&copy.zenity(), "--entry") - entries != 2 {
                add(&mut problems, "change", "the old passphrase was not refused".into());
            }
            if !readable_password(&readable)? {
                add(
                    &mut problems,
                    "change",
                    format!("the password is not readable: {}", py::repr(&readable)),
                );
            }

            // tampered
            let good = fs::read(&key_file)?;
            fs::write(&key_file, flipped(&good, 30))?;
            let entries = asked(&copy.zenity(), "--entry");
            let mut proc = copy.launch(&[NEW_PASSPHRASE])?;
            let ran = copy.started(&mut proc, 240.0)?;
            let flipped_code = if ran { None } else { Some(proc.wait_timeout(120.0)?) };
            if ran {
                opened(proc, &copy.data)?.close();
                add(&mut problems, "tampered", "a changed key file opened the copy".into());
            }
            if asked(&copy.zenity(), "--entry") - entries != 2 || flipped_code != Some(0) {
                add(
                    &mut problems,
                    "tampered",
                    format!("a changed key file was not refused (exit {})", code_text(flipped_code)),
                );
            }
            fs::write(&key_file, &good[..good.len().min(40)])?; // cut short: damaged
            let mut proc = copy.launch(&[NEW_PASSPHRASE])?;
            let ran = copy.started(&mut proc, 240.0)?;
            let code = if ran { None } else { Some(proc.wait_timeout(120.0)?) };
            if ran {
                opened(proc, &copy.data)?.close();
            }
            fs::write(&key_file, &good)?;
            let errors: Vec<String> = copy.zenity().into_iter().filter(|l| l.contains("[--error]")).collect();
            let shown = errors
                .last()
                .map(|e| crate::machine::head(e, 160).to_string())
                .unwrap_or_else(|| "nothing shown".into());
            notes.insert(
                "tampered".into(),
                json!(format!(
                    "changed: exit {}; damaged: exit {}, {shown}",
                    code_text(flipped_code),
                    code_text(code)
                )),
            );
            if ran || code != Some(82) {
                let what = if ran {
                    "started".to_string()
                } else {
                    format!("ended with {}", code_text(code))
                };
                add(
                    &mut problems,
                    "tampered",
                    format!("a damaged key file: the browser {what}"),
                );
            }
            if errors.last().is_none_or(|e| !e.contains("key file")) {
                add(
                    &mut problems,
                    "tampered",
                    format!("the launcher did not show why: {}", crate::machine::list_repr(&errors)),
                );
            }
            if copy.data.join("Thoron Unlock Problem").exists() {
                add(&mut problems, "tampered", "the problem file was left".into());
            }

            // forged
            let locked_tags = copy.tags()?;
            copy.edit_local_state(&[("remove_pending", json!(true)), ("remove_proof", json!("AAAA"))])?;
            b = Some(copy.open(&[NEW_PASSPHRASE])?);
            let readable = b.as_ref().map(|b| b.readable()).transpose()?.unwrap_or(Value::Null);
            close(&mut b);
            let state = copy.local_state()?;
            // `{k: v for k, v in state.items() if k != "former_key"}`
            let Value::Map(items) = &state else {
                return Err(Error::Attribute(format!(
                    "'{}' object has no attribute 'items'",
                    state.type_name()
                )));
            };
            let shown: Map = items
                .iter()
                .filter(|(k, _)| *k != "former_key")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            notes.insert("forged".into(), json!(py::dumps(&Value::Map(shown))));
            if !key_file.is_file() {
                add(&mut problems, "forged", "an edited Local State removed the lock".into());
            }
            if copy.tags()? != locked_tags {
                add(
                    &mut problems,
                    "forged",
                    format!("the values changed: {}", py::repr(&tags_value(&copy.tags()?))),
                );
            }
            if !matches!(py::get_of(&state, "remove_pending")?, Some(Value::Bool(false)))
                || py::truthy_of(py::get_of(&state, "remove_proof")?)
            {
                add(
                    &mut problems,
                    "forged",
                    format!("the request was not dropped: {}", py::repr(&state)),
                );
            }
            if !readable_password(&readable)? {
                add(
                    &mut problems,
                    "forged",
                    format!("the password is not readable: {}", py::repr(&readable)),
                );
            }

            // remove
            let locked_values = copy.values()?;
            b = Some(copy.open(&[NEW_PASSPHRASE])?);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&format!(
                "(() => {{ document.getElementById('check-pass').value = {};\n                document.getElementById('remove').click(); }})()",
                py::dumps(&json!(NEW_PASSPHRASE))
            ))?;
            let removed = wait_text(&run, "message", "next start", 120.0)?;
            close(&mut b);
            let pending = copy.local_state()?;
            b = Some(copy.open(&[NEW_PASSPHRASE])?); // the start that takes the lock away
            close(&mut b);
            let back = copy.tags()?;
            let state = copy.local_state()?;
            let entries = asked(&copy.zenity(), "--entry");
            b = Some(copy.open(&[])?);
            let browser = b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let readable = browser.readable()?;
            let jar = cookies(browser)?;
            close(&mut b);
            // the counter-check of the relock step: the key it tries there is the one this lock had
            let former_key = py::str_of(py::get_of(&state, "former_key")?);
            let (opened, all) = opened_by(&former_key, &locked_values);
            notes.insert(
                "remove".into(),
                json!(format!(
                    "the kept key opens {opened} of the lock's {all} values / {} / {}",
                    py::str(&py::slice_to(&removed, 60)?),
                    tags_json(&back)
                )),
            );
            if !py::in_of("next start", &removed)?
                || !matches!(py::get_of(&pending, "remove_pending")?, Some(Value::Bool(true)))
            {
                add(
                    &mut problems,
                    "remove",
                    format!(
                        "the page said {}; Local State {}",
                        py::repr(&removed),
                        py::repr(&pending)
                    ),
                );
            }
            // Chromium's fixed key, which every Linux build reads, even with GNOME's keyring there
            for issue in tags_problems(&back, &["v10"]) {
                add(&mut problems, "remove", issue);
            }
            if key_file.exists()
                || !matches!(py::get_of(&state, "locked")?, Some(Value::Bool(false)))
                || !matches!(py::get_of(&state, "remove_pending")?, Some(Value::Bool(false)))
            {
                add(
                    &mut problems,
                    "remove",
                    format!(
                        "the lock is still there: key file {}, Local State {}",
                        if key_file.exists() { "True" } else { "False" },
                        py::repr(&state)
                    ),
                );
            }
            // `len(py::get_of(&state, "former_key")? or "")`
            let former = py::get_of(&state, "former_key")?.cloned().unwrap_or(Value::Null);
            if py::len_of(&py::or_else(former, json!("")))? != 44 {
                // 32 bytes in base64
                add(
                    &mut problems,
                    "remove",
                    "the copy's key was not kept for reading".into(),
                );
            }
            if all == 0 || opened != all {
                add(
                    &mut problems,
                    "remove",
                    format!("the kept key opens {opened} of the {all} values the lock had"),
                );
            }
            if !py::truthy_of(py::get_of(&pending, "remove_proof")?) {
                add(&mut problems, "remove", "the page's request carries no proof".into());
            }
            if asked(&copy.zenity(), "--entry") != entries {
                add(&mut problems, "remove", "the copy still asks for a passphrase".into());
            }
            for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
                if !has_password(&readable, &entry)? {
                    add(
                        &mut problems,
                        "remove",
                        format!(
                            "{} is not readable after the removal: {}",
                            site(&entry),
                            py::repr(&readable)
                        ),
                    );
                }
            }
            if !jar.iter().any(|v| *v == COOKIE_VALUE) {
                add(
                    &mut problems,
                    "remove",
                    format!(
                        "the cookie is not readable after the removal: {}",
                        py::repr(&Value::List(jar.clone()))
                    ),
                );
            }
            if !copy.leftovers().is_empty() {
                add(
                    &mut problems,
                    "remove",
                    format!("checked copies left: {}", crate::machine::list_repr(&copy.leftovers())),
                );
            }

            // relock
            let former = py::get_of(&copy.local_state()?, "former_key")?.cloned();
            if !copy.seal_password(&former_key, &FIXED_PASSWORD)? {
                add(
                    &mut problems,
                    "relock",
                    "no password could be put back under the former key".into(),
                );
            }
            b = Some(copy.open(&[])?);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&lock_form(PASSPHRASE, false))?;
            confirm_step(&run)?;
            run("document.getElementById('lock').click()")?;
            let relocked = wait_text(&run, "message", "locked with your passphrase", 120.0)?;
            close(&mut b);
            let after_lock = copy.local_state()?;
            b = Some(copy.open(&[PASSPHRASE])?);
            let browser = b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let readable = browser.readable()?;
            let jar = cookies(browser)?;
            py::sleep(5.0);
            close(&mut b);
            let tags = copy.tags()?;
            let (opened, all) = opened_by(&former_key, &copy.values()?);
            notes.insert(
                "relock".into(),
                json!(format!(
                    "the removed lock's key opens {opened} of the new lock's {all} values / {} / {}",
                    py::str(&py::slice_to(&relocked, 60)?),
                    tags_json(&tags)
                )),
            );
            if !py::in_of("locked with your passphrase", &relocked)? || !key_file.is_file() {
                add(
                    &mut problems,
                    "relock",
                    format!("the page said {}", py::repr(&relocked)),
                );
            }
            if !former.as_ref().is_some_and(py::truthy) || py::truthy_of(py::get_of(&after_lock, "former_key")?) {
                add(
                    &mut problems,
                    "relock",
                    "the former key was not there before, or stayed in Local State beside the lock".into(),
                );
            }
            for issue in tags_problems(&tags, &["t10"]) {
                add(&mut problems, "relock", issue);
            }
            if all == 0 || opened != 0 {
                add(
                    &mut problems,
                    "relock",
                    format!("the removed lock's key opens {opened} of the new lock's {all} values"),
                );
            }
            for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
                if !has_password(&readable, &entry)? {
                    add(
                        &mut problems,
                        "relock",
                        format!(
                            "{} is not readable after locking again: {}",
                            site(&entry),
                            py::repr(&readable)
                        ),
                    );
                }
            }
            if !jar.iter().any(|v| *v == COOKIE_VALUE) {
                add(
                    &mut problems,
                    "relock",
                    format!(
                        "the cookie is not readable after locking again: {}",
                        py::repr(&Value::List(jar.clone()))
                    ),
                );
            }

            // at-risk
            let folder = copy.data.join("Default");
            let database = folder.join("Login Data");
            let kept = folder.join(format!("Login Data{BACKUP_SUFFIX}"));
            fs::rename(&database, &kept)?;
            let whole = fs::read(&kept)?;
            let mode = fs::metadata(&folder)?.permissions();
            let errors = asked(&copy.zenity(), "--error");
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o555))?;
            let quit = (|| -> Result<Option<i64>> {
                let mut proc = copy.launch(&[PASSPHRASE])?;
                if copy.started(&mut proc, 240.0)? {
                    self::opened(proc, &copy.data)?.close();
                    return Ok(None);
                }
                Ok(Some(proc.wait_timeout(120.0)?))
            })();
            fs::set_permissions(&folder, mode)?;
            let quit = quit?;
            let said: Vec<String> = copy
                .zenity()
                .into_iter()
                .filter(|l| l.contains("[--error]"))
                .skip(errors)
                .collect();
            let untouched = !database.exists() && fs::read(&kept).ok().as_deref() == Some(&whole[..]);
            b = Some(copy.open(&[PASSPHRASE])?);
            let browser = b.as_ref().ok_or_else(|| Error::Runtime("no browser".into()))?;
            let readable = browser.readable()?;
            close(&mut b);
            notes.insert(
                "at-risk".into(),
                json!(format!(
                    "exit {}; {}",
                    code_text(quit),
                    said.last()
                        .map(|l| crate::machine::head(l, 160).to_string())
                        .unwrap_or_else(|| "nothing shown".into())
                )),
            );
            if quit != Some(82) || !said.iter().any(|l| l.contains("its good copy")) {
                add(
                    &mut problems,
                    "at-risk",
                    format!(
                        "the start did not quit over the copy (exit {}), shown: {}",
                        code_text(quit),
                        crate::machine::list_repr(&said)
                    ),
                );
            }
            if !untouched {
                add(
                    &mut problems,
                    "at-risk",
                    "the start that quit changed Login Data or its copy".into(),
                );
            }
            for entry in [KEYRING_PASSWORD, FIXED_PASSWORD] {
                if !has_password(&readable, &entry)? {
                    add(
                        &mut problems,
                        "at-risk",
                        format!(
                            "{} is not readable after the copy was put back: {}",
                            site(&entry),
                            py::repr(&readable)
                        ),
                    );
                }
            }
            if !database.is_file() || !copy.leftovers().is_empty() {
                add(
                    &mut problems,
                    "at-risk",
                    format!(
                        "Login Data is {}, copies left: {}",
                        if database.is_file() { "back" } else { "not back" },
                        crate::machine::list_repr(&copy.leftovers())
                    ),
                );
            }

            // taken
            let taken = package
                .parent()
                .unwrap_or(Path::new("/"))
                .join(format!("{KEY_FILE}.taken"));
            fs::rename(&key_file, &taken)?;
            copy.edit_local_state(&[("locked", json!(false))])?;
            let questions = copy.zenity().iter().filter(|l| l.contains("[--question]")).count();
            // the browser finds the lock's values and stops (82); the launcher asks at once, with its reason, and
            // the stand-in answers "start without them"
            b = Some(copy.open(&[])?);
            close(&mut b);
            let asked_now: Vec<String> = copy
                .zenity()
                .into_iter()
                .filter(|l| l.contains("[--question]"))
                .skip(questions)
                .collect();
            let mut aside: Vec<String> = fs::read_dir(copy.data.join("Default"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.contains(".thoron-without-key"))
                .collect();
            aside.sort();
            let last = asked_now
                .last()
                .map(|l| crate::machine::head(l, 160).to_string())
                .unwrap_or_else(|| "nothing".into());
            notes.insert(
                "taken".into(),
                json!(format!(
                    "asked: {last}; set aside {}",
                    crate::machine::list_repr(&aside)
                )),
            );
            if asked_now.len() != 1 || !asked_now[0].contains("key file") {
                add(
                    &mut problems,
                    "taken",
                    format!(
                        "the launcher did not ask, with the browser's reason: {}",
                        crate::machine::list_repr(&asked_now)
                    ),
                );
            }
            if !aside.iter().any(|n| n == "Login Data.thoron-without-key") {
                add(
                    &mut problems,
                    "taken",
                    format!(
                        "the locked databases were not set aside: {}",
                        crate::machine::list_repr(&aside)
                    ),
                );
            }
            if !matches!(py::get_of(&copy.local_state()?, "locked")?, Some(Value::Bool(false))) {
                add(
                    &mut problems,
                    "taken",
                    format!("the copy is still marked as locked: {}", py::repr(&copy.local_state()?)),
                );
            }
            let _ = fs::remove_file(&taken);

            // missing
            b = Some(copy.open(&[])?);
            let tab = lock_page(b.as_ref().map(|b| b.port).unwrap_or(0))?;
            let run = |expression: &str| evaluate(&tab, expression);
            run(&lock_form(PASSPHRASE, false))?;
            confirm_step(&run)?;
            run("document.getElementById('lock').click()")?;
            let relocked = wait_text(&run, "message", "locked with your passphrase", 120.0)?;
            close(&mut b);
            if !py::in_of("locked with your passphrase", &relocked)? {
                add(
                    &mut problems,
                    "missing",
                    format!("locking again: the page said {}", py::repr(&relocked)),
                );
            }
            // kept beside the package, on the same drive
            fs::rename(&key_file, package.parent().unwrap_or(Path::new("/")).join(KEY_FILE))?;
            let questions = asked(&copy.zenity(), "--question");
            b = Some(copy.open(&[])?);
            close(&mut b);
            notes.insert("missing".into(), json!(py::dumps(&copy.local_state()?)));
            if asked(&copy.zenity(), "--question") != questions + 1 {
                add(
                    &mut problems,
                    "missing",
                    "the launcher did not ask before starting without the key file".into(),
                );
            }
            if !matches!(py::get_of(&copy.local_state()?, "locked")?, Some(Value::Bool(false))) {
                add(
                    &mut problems,
                    "missing",
                    format!("the copy is still marked as locked: {}", py::repr(&copy.local_state()?)),
                );
            }
            Ok(())
        })();
        if let Err(e) = done {
            // the reason goes into the results; the host reads it
            crate::machine::push(&mut problems, "error", named(&e));
            // the steps after the one that stopped never ran
            if let Some(stopped) = STEPS.iter().position(|s| !notes.contains_key(*s)) {
                for step in &STEPS[stopped + 1..] {
                    add(&mut problems, step, "not reached".into());
                }
            }
        }
        close(&mut b);
        let launcher = if copy.output.is_file() {
            files::read_text_lossy(&copy.output).unwrap_or_default()
        } else {
            String::new()
        };
        notes.insert("launcher".into(), json!(tail(&launcher, 1500)));
        let problems: Map = problems.into_iter().map(|(s, i)| (s, json!(i))).collect();
        files::write_text(out, &py::dumps(&json!({"problems": problems, "notes": notes})))?;
        Ok(0)
    }

    pub(crate) fn close(b: &mut Option<Browser>) {
        if let Some(mut browser) = b.take() {
            browser.close();
        }
    }

    pub(crate) fn code_text(code: Option<i64>) -> String {
        code.map(|c| c.to_string()).unwrap_or_else(|| "None".into())
    }

    fn tags_value(tags: &[(String, Vec<String>)]) -> Value {
        Value::Map(tags.iter().map(|(p, t)| (p.clone(), json!(t))).collect())
    }
}

/// The probe runs inside a Linux test machine only.
#[cfg(not(unix))]
pub fn probe(_tools: &Path, _package: &Path, _out: &Path) -> Result<u8> {
    Err(thoron_qa::error::Error::Os(
        "the probe runs inside a Linux test machine".into(),
    ))
}

// ----- on Windows -------------------------------------------------------------------------------------------------

/// One machine: put back to its clean state, the package unpacked, the probe run in a D-Bus session.
pub fn run_machine(
    name: &str,
    root: &Path,
    work: &Path,
    archive: &Path,
    deb: &Path,
    linux_tools: &Path,
    script_text: &str,
) -> Result<Value> {
    vm::restore(root, name)?;
    let folder = work.join(name);
    // files the test machine left read-only are made writable
    machine::remove_writable(&folder)?;
    machine::make(&folder)?;
    let script = folder.join("check.sh");
    fs::write(&script, vm::waiting_for_dpkg_lock(script_text))?;
    let tools = folder.join("tools");
    machine::linux_tools(linux_tools, &tools, &PROGRAMS)?;
    let args = vec![
        "bash".to_string(),
        wsl_path(&script)?,
        wsl_path(&folder)?,
        wsl_path(archive)?,
        wsl_path(deb)?,
        wsl_path(&tools)?,
    ];
    let done = machine::as_root(name, &args, 3600.0)?;
    machine::keep(&folder.join("run-output.txt"), &done)?;
    let out = folder.join("out");
    if read(&out, "deps_exit") != "0" {
        return Ok(json!({"problems": {"setup": [format!(
            "the libraries did not install: {}",
            tail(&read(&out, "apt-deps.txt"), 400)
        )]}}));
    }
    let found = probe_results(&read(&out, "probe.json"));
    if !py::truthy(&found) {
        return Ok(json!({"problems": {"probe": [format!(
            "the probe wrote nothing: {}",
            tail(&read(&out, "probe.txt"), 400)
        )]}}));
    }
    Ok(found)
}

/// The command line.
pub struct Options {
    pub archive: PathBuf,
    pub deb: PathBuf,
    pub root: PathBuf,
    pub work: PathBuf,
    pub machines: Vec<String>,
    pub linux_tools: PathBuf,
}

/// One machine's report ([`machine::report_steps`]), then, as the Python check went on with the problems counted
/// so far (`failed`, over every machine): `if failed and notes.get("launcher"): print("launcher output (end):\n" +
/// notes["launcher"])`. The problems counted now. Err: what Python raised.
pub(crate) fn report(found: &Value, failed: usize, out: &mut dyn Write) -> Result<usize> {
    let (counted, notes) = machine::report_steps(found, 160, out)?;
    let failed = failed + counted;
    if failed > 0 {
        match machine::attr_get(&notes, "launcher")? {
            Some(Value::Str(text)) if !text.is_empty() => {
                let _ = writeln!(out, "launcher output (end):\n{}", text.to_string_lossy());
            }
            Some(other) if py::truthy(other) => {
                let shown = other.type_name();
                return Err(Error::Type(format!(
                    "can only concatenate str (not \"{shown}\") to str"
                )));
            }
            _ => {}
        }
    }
    Ok(failed)
}

/// One of the two checks of a locked Linux copy: they differ in their steps and share the rest.
pub struct Check {
    pub command: &'static str,
    pub doc: &'static str,
    pub title: &'static str,
    pub script: String,
    pub probe: fn(&Path, &Path, &Path) -> Result<u8>,
}

pub fn main(check: &Check, a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let mut failed = 0;
    for name in machine::machines(&a.machines) {
        let _ = writeln!(out, "== {name}");
        let found = run_machine(
            &name,
            &a.root,
            &machine::resolve(&a.work),
            &machine::resolve(&a.archive),
            &machine::resolve(&a.deb),
            &a.linux_tools,
            &check.script,
        );
        let found = match found {
            Ok(found) => found,
            Err(e) => return machine::stopped(err, &e),
        };
        failed = match report(&found, failed, out) {
            Ok(failed) => failed,
            Err(e) => return machine::stopped(err, &e),
        };
    }
    machine::verdict(out, check.title, failed)
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let check = Check {
        command: "linux-portable-lock-check",
        doc: DOC,
        title: "LINUX PORTABLE LOCK CHECK",
        script: SCRIPT.to_string(),
        probe,
    };
    cli_of(&check, argv, out, err)
}

pub(crate) fn cli_of(check: &Check, argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--archive", Kind::Text),
        Opt::new("--deb", Kind::Text),
        Opt::new("--root", Kind::Text),
        Opt::new("--work", Kind::Text),
        Opt::new("--machine", Kind::List),
        Opt::new("--linux-tools", Kind::Text).help(cli::LINUX_TOOLS),
    ];
    let probe_opts = [
        Opt::new("--tools", Kind::Text).required(),
        Opt::new("--package", Kind::Text).required(),
        Opt::new("--out", Kind::Text).required(),
    ];
    let prog = format!("{} {}", cli::PROGRAM, check.command);
    let (a, is_probe) = match cli::parse_with_probe(&prog, check.doc, &opts, &probe_opts, argv, out, err) {
        Ok(parsed) => parsed,
        Err(code) => return code,
    };
    let path = |name: &str| PathBuf::from(a.get(name).unwrap_or_default());
    if is_probe {
        return (check.probe)(&path("--tools"), &path("--package"), &path("--out"))
            .unwrap_or_else(|e| machine::stopped(err, &e));
    }
    let needed = ["--archive", "--deb", "--root", "--work", "--linux-tools"];
    if needed.iter().any(|n| a.get(n).is_none()) {
        return cli::error(
            &cli::usage_with_probe(&prog, &opts),
            &prog,
            "--archive, --deb, --root, --work and --linux-tools are needed",
            err,
        );
    }
    let options = Options {
        archive: path("--archive"),
        deb: path("--deb"),
        root: path("--root"),
        work: path("--work"),
        machines: a.list("--machine"),
        linux_tools: path("--linux-tools"),
    };
    main(check, &options, out, err)
}
