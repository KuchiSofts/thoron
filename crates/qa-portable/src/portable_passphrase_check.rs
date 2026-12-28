// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/portable_passphrase_check.txt")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check as site;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::process::Process;
use thoron_qa::{files, py};

pub const PAGE_URL: &str = "chrome://thoron-portable/";
/// The page asks for the lock to be confirmed; it shows a recovery key at the same moment.
pub const CONFIRM_SHOWN: &str = "!document.getElementById('confirm').hidden";
pub const PASSPHRASE: &str = "violet harbour lantern seven";
pub const NEW_PASSPHRASE: &str = "quiet orchard copper ninety";
pub const KEY_FILE: &str = "Thoron Portable Key";
/// The pre-lock file beside it: the keys from before the lock, sealed with the lock's key (threat model, residual 10).
pub const PRE_LOCK_FILE: &str = "Thoron Portable Key.prelock";

// the unlock window's controls (unlock_dialog_win.cc)
pub const EDIT: i32 = 102;
pub const REMEMBER: i32 = 103;
pub const STATUS: i32 = 104;
pub const SWITCH: i32 = 105;
pub const IDOK: i32 = 1;
/// The text of a Windows message box (its static control's id).
pub const MESSAGE_TEXT: i32 = 0xFFFF;
pub const IDCANCEL: i32 = 2;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

/// The few window calls the check needs (user32), on the browser's own dialogs only.
pub struct Win32;

impl Win32 {
    /// The visible dialog windows of process `pid`.
    pub fn dialogs(&self, pid: u32) -> Vec<isize> {
        #[cfg(windows)]
        {
            thoron_qa::win::dialogs(pid)
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            Vec::new()
        }
    }

    /// Whether a dialog has control `item`.
    pub fn has(&self, dialog: isize, item: i32) -> bool {
        crate::winsys::has_item(dialog, item)
    }

    /// The dialog of `pid` that has control `item`.
    pub fn wait_dialog(&self, pid: u32, item: i32, timeout: f64) -> Result<isize> {
        let end = crate::util::now() + timeout;
        while crate::util::now() < end {
            if let Some(hwnd) = self.dialogs(pid).into_iter().find(|h| self.has(*h, item)) {
                return Ok(hwnd);
            }
            py::sleep(0.2);
        }
        Err(Error::Runtime(format!("no window with control {item} appeared")))
    }

    pub fn text(&self, dialog: isize, item: i32) -> String {
        #[cfg(windows)]
        {
            thoron_qa::win::dialog_text(dialog, item)
        }
        #[cfg(not(windows))]
        {
            let _ = (dialog, item);
            String::new()
        }
    }

    pub fn set_text(&self, dialog: isize, item: i32, value: &str) {
        #[cfg(windows)]
        thoron_qa::win::set_dialog_text(dialog, item, value);
        #[cfg(not(windows))]
        let _ = (dialog, item, value);
    }

    pub fn check(&self, dialog: isize, item: i32) {
        crate::winsys::check(dialog, item);
    }

    /// Posted: the dialog checks a passphrase for a second or two before it answers.
    pub fn press(&self, dialog: isize, item: i32) {
        #[cfg(windows)]
        thoron_qa::win::press_dialog_button(dialog, item);
        #[cfg(not(windows))]
        let _ = (dialog, item);
    }

    /// The text as a keyboard gives it to the field: a WM_CHAR message a character, posted.
    pub fn type_into(&self, dialog: isize, item: i32, text: &str) {
        #[cfg(windows)]
        thoron_qa::win::type_into(dialog, item, text);
        #[cfg(not(windows))]
        let _ = (dialog, item, text);
    }
}

/// `secrets.token_hex(n)`.
pub fn token_hex(n: usize) -> String {
    let mut bytes = vec![0u8; n];
    let _ = files::urandom(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A local page that sets a cookie (/set), another one (/set-after: `thoronafter`, for what is saved after a lock)
/// and shows the cookies it gets (/get).
pub struct CookieServer {
    pub value: String,
    pub after: String,
    server: Server,
}

impl CookieServer {
    pub fn new() -> Result<CookieServer> {
        let value = token_hex(12);
        let after = token_hex(12);
        let cookie = value.clone();
        let cookie_after = after.clone();
        let server = Server::start(move |request, reply| {
            if request.method != "GET" {
                let message = format!("Unsupported method ({})", thoron_common::python::repr(&request.method));
                let _ = reply.send_error(501, Some(&message));
                return;
            }
            let body = if request.path == "/get" {
                request.header("Cookie").unwrap_or("").as_bytes().to_vec()
            } else {
                b"set".to_vec()
            };
            reply.send_response(200);
            if request.path == "/set" {
                reply.send_header(
                    "Set-Cookie",
                    &format!("thoronportable={cookie}; Max-Age=864000; Path=/"),
                );
            }
            if request.path == "/set-after" {
                reply.send_header(
                    "Set-Cookie",
                    &format!("thoronafter={cookie_after}; Max-Age=864000; Path=/"),
                );
            }
            reply.send_header("Content-Type", "text/plain");
            reply.send_header("Content-Length", &body.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(&body);
            }
        })?;
        Ok(CookieServer { value, after, server })
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.server.port())
    }

    pub fn close(mut self) {
        self.server.shutdown();
    }
}

/// `cmd /c mklink /J <link> <target>`, which must work.
pub fn junction(link: &Path, target: &Path) -> Result<()> {
    let args = [
        "cmd".to_string(),
        "/c".into(),
        "mklink".into(),
        "/J".into(),
        link.display().to_string(),
        target.display().to_string(),
    ];
    let done = thoron_qa::process::run(Command::new(&args[0]).args(&args[1..]), None)?;
    if done.code != 0 {
        return Err(Error::Os(format!(
            "Command '{}' returned non-zero exit status {}.",
            crate::util::list(&args),
            done.code
        )));
    }
    Ok(())
}

/// `cmd /c rmdir <link>`: a junction removed by itself, never what it leads to.
pub fn unlink_junction(link: &Path) {
    let _ = thoron_qa::process::run(Command::new("cmd").args(["/c", "rmdir"]).arg(link), None);
}

/// A portable layout around the build: <root>\Thoron.exe, <root>\App\current and the build's folder as
/// <root>\App\v (a junction). Returns the browser to start and the User Data folder.
pub fn make_layout(browser: &Path, work: &Path) -> Result<(PathBuf, PathBuf)> {
    let root = files::mkdtemp("portable-passphrase-", work)?;
    fs::write(root.join("Thoron.exe"), b"launcher stand-in")?;
    fs::create_dir_all(root.join("App").join("current"))?;
    junction(&root.join("App").join("v"), browser.parent().unwrap_or(browser))?;
    let name = browser.file_name().unwrap_or_default();
    Ok((root.join("App").join("v").join(name), root.join("User Data")))
}

pub fn launch(browser: &Path, user_data: &Path) -> Result<Process> {
    let _ = fs::remove_file(user_data.join("DevToolsActivePort"));
    let mut command = Command::new(browser);
    command
        .args([
            "--headless=new".to_string(),
            format!("--user-data-dir={}", user_data.display()),
            "--no-first-run".into(),
            "--no-default-browser-check".into(),
            "--disable-background-networking".into(),
            "--disable-component-update".into(),
            // an extension another program of the PC offers every browser opens a question, which can hold it up
            "--disable-extensions".into(),
            "--remote-debugging-address=127.0.0.1".into(),
            "--remote-debugging-port=0".into(),
            "about:blank".into(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Process::spawn(&mut command)
}

/// One start of the browser, once it runs: DevTools on a tab.
pub struct Session {
    pub proc: Process,
    pub port: u16,
    ws: Option<WebSocket>,
}

impl Session {
    pub fn new(mut proc: Process, user_data: &Path) -> Result<Session> {
        match site::devtools_port(user_data) {
            Ok(port) => Ok(Session { proc, port, ws: None }),
            Err(e) => {
                // nobody else holds this browser, and a message box may keep it open
                proc.kill();
                Err(e)
            }
        }
    }

    pub fn go(&mut self, url: &str, settle: f64) -> Result<()> {
        if let Some(ws) = self.ws.take() {
            ws.close();
        }
        let target = site::open(self.port, url)?;
        self.ws = Some(WebSocket::of_target(&target, 30.0)?);
        py::sleep(settle);
        Ok(())
    }

    pub fn run(&mut self, expression: &str) -> Result<Value> {
        let ws = self
            .ws
            .as_mut()
            .ok_or_else(|| Error::Os("'NoneType' object has no attribute 'call'".into()))?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
        )?;
        // `reply.get("result", {}).get("value")`
        let result = py::get_of(&reply, "result")?.cloned().unwrap_or_else(|| json!({}));
        Ok(py::get_of(&result, "value")?.cloned().unwrap_or(Value::Null))
    }

    /// `run(expression) or ""`: what the page gave, as it is.
    pub fn run_text(&mut self, expression: &str) -> Result<Value> {
        Ok(py::or_else(self.run(expression)?, json!("")))
    }

    pub fn body(&mut self, url: &str) -> Result<Value> {
        self.go(url, 1.5)?;
        // a busy PC may not have the page yet: an empty one is read again for up to 10 s
        let end = crate::util::now() + 10.0;
        loop {
            let text = self.run_text("document.body.innerText")?;
            if text != json!("") || crate::util::now() >= end {
                return Ok(text);
            }
            py::sleep(0.5);
        }
    }

    pub fn wait_text(&mut self, element: &str, want: &str, timeout: f64) -> Result<Value> {
        let end = crate::util::now() + timeout;
        let mut text = json!("");
        while crate::util::now() < end {
            text = self.run_text(&format!(
                "document.getElementById({}).textContent",
                py::dumps(&json!(element))
            ))?;
            // `want in text`: Python's in on what the page gave
            if py::in_of(want, &text)? {
                return Ok(text);
            }
            py::sleep(0.5);
        }
        Ok(text)
    }

    /// Waits up to 60 s for `expression` to be `true` in the page. A script that throws on a page not drawn yet is
    /// no answer.
    pub fn wait_true(&mut self, expression: &str) -> Result<()> {
        let end = crate::util::now() + 60.0;
        while crate::util::now() < end {
            if matches!(self.run(expression), Ok(Value::Bool(true))) {
                return Ok(());
            }
            py::sleep(0.3);
        }
        Err(Error::Runtime(format!("the page did not get to: {expression}")))
    }

    /// `chrome://thoron-portable`, once it shows whether the copy is locked: what is typed or pressed before its
    /// script ran is lost.
    pub fn go_lock_page(&mut self) -> Result<()> {
        self.go(PAGE_URL, 0.0)?;
        self.wait_true(
            "document.readyState === 'complete' && (!document.getElementById('unlocked').hidden || \
             !document.getElementById('locked').hidden)",
        )
    }

    /// The lock page's message once it holds `want`; an error with the page's own words when it does not.
    pub fn answered(&mut self, want: &str) -> Result<Value> {
        let said = self.wait_text("message", want, 90.0)?;
        if py::in_of(want, &said)? {
            return Ok(said);
        }
        let problem = self.run_text("document.getElementById('problem').textContent")?;
        Err(Error::Runtime(format!(
            "the lock page did not say {want:?}: {} {}",
            py::repr(&said),
            py::repr(&problem)
        )))
    }

    pub fn page(&mut self, script: &str) -> Result<()> {
        self.run(&format!("(() => {{{script}}})()"))?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(ws) = self.ws.take() {
            ws.close();
        }
        site::close_browser(self.port, &mut self.proc)
    }
}

/// A session closed in a `finally`: one that cannot be closed is ended.
pub fn close_quietly(session: Option<Session>) {
    if let Some(mut session) = session {
        if let Err(e) = session.close() {
            if e.is_os() || e.is_runtime() {
                session.proc.kill();
            }
        }
    }
}

pub fn local_state(user_data: &Path) -> Result<Value> {
    py::loads(&files::read_text(&user_data.join("Local State"))?)
}

/// `state.get(a, {}).get(b)`, with Python's get on the browser's Local State.
pub fn dig<'a>(state: &'a Value, a: &str, b: &str) -> Result<Option<&'a Value>> {
    match py::get_of(state, a)? {
        Some(inner) => py::get_of(inner, b),
        None => Ok(None),
    }
}

/// The cookie is in the profile's database, encrypted (v10), and its value is not there as it is.
pub fn cookie_encrypted(user_data: &Path, value: &str) -> Result<bool> {
    cookie_encrypted_as(user_data, "thoronportable", value, b"v10")
}

/// The cookie `name` is in the profile's database, encrypted under `tag` ("v10": Chromium's key from Local State;
/// "t10": a lock's own key), and its value is not there as it is.
pub fn cookie_encrypted_as(user_data: &Path, name: &str, value: &str, tag: &[u8]) -> Result<bool> {
    use thoron_common::sqlite::{immutable_rows as rows, Value as Cell};
    let db = user_data.join("Default").join("Network").join("Cookies");
    let copy = db.with_file_name("Cookies.check");
    fs::copy(&db, &copy)?;
    let found = rows(
        &copy,
        &format!("SELECT value, encrypted_value FROM cookies WHERE name = '{name}'"),
    );
    let _ = fs::remove_file(&copy);
    let rows = found.ok_or_else(|| Error::Os("the cookie database could not be read".into()))?;
    let plain_empty = |cell: &Cell| match cell {
        Cell::Null => true,
        Cell::Text(t) => t.is_empty(),
        Cell::Blob(b) => b.is_empty(),
        Cell::Integer(i) => *i == 0,
        Cell::Real(f) => *f == 0.0,
    };
    let bytes = |cell: &Cell| match cell {
        Cell::Blob(b) => b.clone(),
        Cell::Text(t) => t.as_bytes().to_vec(),
        _ => Vec::new(),
    };
    let needle = value.as_bytes();
    Ok(!rows.is_empty()
        && rows.iter().all(|row| {
            let enc = row.get(1).map(bytes).unwrap_or_default();
            row.first().is_some_and(plain_empty)
                && enc.starts_with(tag)
                && !enc.windows(needle.len().max(1)).any(|w| w == needle)
        }))
}

/// `json.dumps(text)`.
fn js(text: &str) -> String {
    py::dumps(&json!(text))
}

struct Check<'a> {
    win: Win32,
    exe: PathBuf,
    user_data: PathBuf,
    cookies: &'a CookieServer,
    out: &'a mut dyn Write,
    problems: Vec<String>,
}

impl Check<'_> {
    fn report(&mut self, name: &str, found: Vec<String>, detail: &str) {
        let verdict = if found.is_empty() { "PASS" } else { "FAIL" };
        let _ = writeln!(self.out, "{verdict}  {name}: {detail}");
        self.problems.extend(found);
    }

    fn start(&self) -> Result<Process> {
        launch(&self.exe, &self.user_data)
    }

    /// Waits up to 60 s for the unlock window's message to say "open"; what it said.
    fn status_after_try(&self, dialog: isize) -> String {
        let end = crate::util::now() + 60.0;
        let mut said = String::new();
        while crate::util::now() < end {
            said = self.win.text(dialog, STATUS);
            if said.contains("open") {
                break;
            }
            py::sleep(0.3);
        }
        said
    }

    /// Types into the unlock window; returns the window's message after a wrong try ("" if none).
    fn unlock(&self, proc: &Process, secret: &str, recovery: bool, remember: bool, wrong: &str) -> Result<String> {
        let dialog = self.win.wait_dialog(proc.pid(), EDIT, 60.0)?;
        let mut said = String::new();
        if !wrong.is_empty() {
            self.win.set_text(dialog, EDIT, wrong);
            self.win.press(dialog, IDOK);
            said = self.status_after_try(dialog);
        }
        if recovery {
            self.win.press(dialog, SWITCH);
            py::sleep(0.5);
        }
        if remember {
            self.win.check(dialog, REMEMBER);
        }
        self.win.set_text(dialog, EDIT, secret);
        self.win.press(dialog, IDOK);
        Ok(said)
    }

    /// True when the start shows the unlock window, false when the browser starts without it.
    fn asks(&self, proc: &Process, timeout: f64) -> Result<bool> {
        let end = crate::util::now() + timeout;
        while crate::util::now() < end {
            if self.win.dialogs(proc.pid()).iter().any(|h| self.win.has(*h, EDIT)) {
                return Ok(true);
            }
            if self.user_data.join("DevToolsActivePort").exists() {
                return Ok(false);
            }
            py::sleep(0.2);
        }
        Err(Error::Runtime("the browser neither asked nor started".into()))
    }

    fn cookie_seen(&self, s: &mut Session) -> Result<bool> {
        let body = s.body(&self.cookies.url("/get"))?;
        py::in_of(&format!("thoronportable={}", self.cookies.value), &body)
    }

    /// Whether the page gets both cookies: the one of /set and the one of /set-after.
    fn cookies_seen(&self, s: &mut Session) -> Result<(bool, bool)> {
        let body = s.body(&self.cookies.url("/get"))?;
        Ok((
            py::in_of(&format!("thoronportable={}", self.cookies.value), &body)?,
            py::in_of(&format!("thoronafter={}", self.cookies.after), &body)?,
        ))
    }
}

/// Statements on lines of their own, each after the first indented as it was in the Python check's source.
fn lines(statements: &[String], indent: usize) -> String {
    statements.join(&format!("\n{}", " ".repeat(indent)))
}

/// The page's lock form filled and sent: `value` is the passphrase as a JavaScript text.
pub fn lock_script(value: &str, with_recovery: bool, indent: usize) -> String {
    lines(
        &[
            format!("document.getElementById('pass').value = {value};"),
            format!("document.getElementById('repeat').value = {value};"),
            format!("document.getElementById('with-recovery').checked = {with_recovery};"),
            "document.getElementById('next').click();".into(),
        ],
        indent,
    )
}

/// The recovery key's last group typed back, and the lock pressed.
pub fn last_group_script(value: &str, indent: usize) -> String {
    lines(
        &[
            format!("document.getElementById('last-group').value = {value};"),
            "document.getElementById('lock').click();".into(),
        ],
        indent,
    )
}

pub fn change_script() -> String {
    lines(
        &[
            format!("document.getElementById('current').value = {};", js(PASSPHRASE)),
            format!("document.getElementById('fresh').value = {};", js(NEW_PASSPHRASE)),
            format!(
                "document.getElementById('fresh-repeat').value = {};",
                js(NEW_PASSPHRASE)
            ),
            "document.getElementById('change').click();".into(),
        ],
        25,
    )
}

pub fn remove_script() -> String {
    remove_script_with(NEW_PASSPHRASE)
}

/// The page's removal of the lock with `passphrase`.
pub fn remove_script_with(passphrase: &str) -> String {
    lines(
        &[
            format!("document.getElementById('check-pass').value = {};", js(passphrase)),
            "document.getElementById('remove').click();".into(),
        ],
        25,
    )
}

/// `text[-4:]`.
/// `recovery[-4:]`: the last four of a text or a list, Python's TypeError for what does not slice.
pub fn last4(value: &Value) -> Result<Value> {
    match value {
        Value::Str(text) => {
            let points: Vec<_> = text.code_points().collect();
            let from = points.len().saturating_sub(4);
            Ok(Value::Str(thoron_common::pyjson::Text::from_code_points(
                points[from..].iter().copied(),
            )))
        }
        Value::List(items) => Ok(Value::List(items[items.len().saturating_sub(4)..].to_vec())),
        // a dict is looked up with the slice as its key (Python 3.12 hashes slices)
        Value::Map(_) => Err(Error::Key("slice(-4, None, None)".into())),
        other => Err(Error::Type(format!(
            "'{}' object is not subscriptable",
            other.type_name()
        ))),
    }
}

/// The copy locked on its page with [`PASSPHRASE`]; the recovery key it showed.
pub fn lock_on_page(s: &mut Session) -> Result<Value> {
    s.go_lock_page()?;
    s.page(&lock_script(&js(PASSPHRASE), true, 19))?;
    s.wait_true(CONFIRM_SHOWN)?;
    let recovery = s.run_text("document.getElementById('recovery-key').textContent")?;
    s.page(&last_group_script(&py::dumps(&last4(&recovery)?), 19))?;
    s.answered("locked with your passphrase")?;
    Ok(recovery)
}

fn locked_flag(state: &Value) -> Result<Option<&Value>> {
    dig(state, "thoron_portable", "locked")
}

fn is_true(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(true)))
}

fn is_false(value: Option<&Value>) -> bool {
    matches!(value, Some(Value::Bool(false)))
}

use thoron_common::python::repr;

fn steps(c: &mut Check, session: &mut Option<Session>) -> Result<()> {
    let key_file = c.user_data.join(KEY_FILE);

    // lock
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.body(&c.cookies.url("/set"))?;
    let before_lock = c.cookie_seen(s)?;
    let recovery = lock_on_page(s)?;
    s.close()?;
    *session = None;
    let state = local_state(&c.user_data)?;
    // `recovery.replace("-", "")` is the next thing done with it
    let recovery = py::text_for(&recovery, "replace")?;
    let mut found = if before_lock {
        Vec::new()
    } else {
        vec!["lock: the cookie was not set before locking".to_string()]
    };
    if recovery.replace('-', "").chars().count() != 32 {
        found.push(format!("lock: no recovery key shown ({})", repr(&recovery)));
    }
    if !key_file.is_file() {
        found.push("lock: no key file".into());
    }
    if dig(&state, "os_crypt", "encrypted_key")?.is_some_and(py::truthy) {
        found.push("lock: Local State still holds the key".into());
    }
    if !is_true(locked_flag(&state)?) {
        found.push("lock: the copy is not marked as locked".into());
    }
    if !cookie_encrypted(&c.user_data, &c.cookies.value)? {
        found.push("lock: the cookie is not in the database encrypted".into());
    }
    let size = if key_file.is_file() {
        fs::metadata(&key_file)?.len()
    } else {
        0
    };
    c.report("lock", found, &format!("key file {size} bytes"));

    // quit
    let before = fs::read(&key_file)?;
    let mut proc = c.start()?;
    let dialog = c.win.wait_dialog(proc.pid(), EDIT, 60.0)?;
    c.win.set_text(dialog, EDIT, "not the passphrase at all");
    c.win.press(dialog, IDOK);
    let said = c.status_after_try(dialog);
    c.win.press(dialog, IDCANCEL);
    let code = match proc.wait_timeout(60.0) {
        Ok(code) => Some(code),
        Err(Error::Expired(_)) => {
            proc.kill();
            None
        }
        Err(e) => return Err(e),
    };
    let mut found = if said.contains("does not open") {
        Vec::new()
    } else {
        vec![format!("quit: a wrong passphrase was answered {}", repr(&said))]
    };
    if code.is_none() {
        found.push("quit: the browser did not end".into());
    }
    if c.user_data.join("DevToolsActivePort").exists() {
        found.push("quit: the browser started anyway".into());
    }
    if fs::read(&key_file)? != before {
        found.push("quit: the key file changed".into());
    }
    let code_shown = code.map_or("None".to_string(), |c| c.to_string());
    c.report("quit", found, &format!("said {}, exit {code_shown}", repr(&said)));

    // recovery; a locked copy writes no crash reports (they would be on its drive and may hold its key), where
    // the unlocked copy had its Crashpad folder
    let unlocked_reports = c.user_data.join("Crashpad").is_dir();
    files::rmtree(&c.user_data.join("Crashpad"));
    let proc = c.start()?;
    c.unlock(&proc, &recovery.replace('-', "").to_lowercase(), true, false, "")?;
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    let mut found = if c.cookie_seen(s)? {
        Vec::new()
    } else {
        vec!["recovery: the cookie is not readable".to_string()]
    };
    s.close()?;
    *session = None;
    if !unlocked_reports {
        found.push("recovery: the unlocked copy had no Crashpad folder to compare with".into());
    }
    if c.user_data.join("Crashpad").exists() {
        found.push("recovery: the locked copy made a Crashpad folder on its drive".into());
    }
    c.report(
        "recovery",
        found,
        "opened with the recovery key; no crash reports while locked",
    );

    // remember
    let proc = c.start()?;
    c.unlock(&proc, PASSPHRASE, false, true, "")?;
    *session = Some(Session::new(proc, &c.user_data)?);
    session.as_mut().expect("just made").close()?;
    let proc = c.start()?;
    let asked = c.asks(&proc, 30.0)?;
    if asked {
        c.unlock(&proc, PASSPHRASE, false, false, "")?;
    }
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    let mut found = if asked {
        vec!["remember: the copy asked again on this PC".to_string()]
    } else {
        Vec::new()
    };
    if !c.cookie_seen(s)? {
        found.push("remember: the cookie is not readable".into());
    }
    c.report(
        "remember",
        found,
        if asked {
            "asked"
        } else {
            "opened without the passphrase"
        },
    );

    // forget
    let s = session.as_mut().expect("still open");
    s.go_lock_page()?;
    s.page("document.getElementById('forget-pc').click();")?;
    let forgotten = s.wait_text("message", "forgotten", 90.0)?;
    s.close()?;
    *session = None;
    let proc = c.start()?;
    let asked = c.asks(&proc, 30.0)?;
    if asked {
        c.unlock(&proc, PASSPHRASE, false, false, "")?;
    }
    *session = Some(Session::new(proc, &c.user_data)?);
    let mut found = if asked {
        Vec::new()
    } else {
        vec!["forget: the next start did not ask for the passphrase".to_string()]
    };
    if !py::in_of("forgotten", &forgotten)? {
        found.push(format!("forget: the page said {}", py::repr(&forgotten)));
    }
    c.report("forget", found, &py::str(&forgotten));

    // change
    let s = session.as_mut().expect("still open");
    s.go_lock_page()?;
    s.page(&change_script())?;
    let changed = s.wait_text("message", "changed", 90.0)?;
    s.close()?;
    *session = None;
    let proc = c.start()?;
    let said = c.unlock(&proc, NEW_PASSPHRASE, false, false, PASSPHRASE)?;
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    let mut found = if py::in_of("changed", &changed)? {
        Vec::new()
    } else {
        vec![format!("change: the page said {}", py::repr(&changed))]
    };
    if !said.contains("does not open") {
        found.push(format!("change: the old passphrase was answered {}", repr(&said)));
    }
    if !c.cookie_seen(s)? {
        found.push("change: the cookie is not readable".into());
    }
    s.close()?;
    *session = None;
    c.report("change", found, &format!("old passphrase: {}", repr(&said)));

    // tampered
    let good = fs::read(&key_file)?;
    let mut bad = good.clone();
    if bad.len() <= 30 {
        return Err(Error::Index("bytearray index out of range".into()));
    }
    bad[30] ^= 0x01; // inside the passphrase lock's salt
    fs::write(&key_file, &bad)?;
    let mut proc = c.start()?;
    let dialog = c.win.wait_dialog(proc.pid(), EDIT, 60.0)?;
    c.win.set_text(dialog, EDIT, NEW_PASSPHRASE);
    c.win.press(dialog, IDOK);
    let said = c.status_after_try(dialog);
    c.win.press(dialog, IDCANCEL);
    proc.wait_timeout(60.0)?;
    fs::write(&key_file, &good)?;
    let found = if said.contains("does not open") {
        Vec::new()
    } else {
        vec![format!("tampered: answered {}", repr(&said))]
    };
    c.report("tampered", found, &format!("said {}", repr(&said)));

    // remove
    let proc = c.start()?;
    c.unlock(&proc, NEW_PASSPHRASE, false, false, "")?;
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.go_lock_page()?;
    s.page(&remove_script())?;
    let removed = s.wait_text("message", "removed", 90.0)?;
    s.close()?;
    *session = None;
    let state = local_state(&c.user_data)?;
    let mut found = if py::in_of("removed", &removed)? {
        Vec::new()
    } else {
        vec![format!("remove: the page said {}", py::repr(&removed))]
    };
    if key_file.exists() {
        found.push("remove: the key file is still there".into());
    }
    if !dig(&state, "os_crypt", "encrypted_key")?.is_some_and(py::truthy) {
        found.push("remove: Local State has no key".into());
    }
    if !is_false(locked_flag(&state)?) {
        found.push("remove: the copy is still marked as locked".into());
    }
    if c.user_data.join(PRE_LOCK_FILE).exists() {
        found.push("remove: the pre-lock file is still there".into());
    }
    // the lock had a key from before it: that one is Local State's key again, the lock's own only reads
    if !dig(&state, "thoron_portable", "former_lock_key")?.is_some_and(py::truthy) {
        found.push("remove: Local State does not keep the lock's key for reading".into());
    }
    let mut proc = c.start()?;
    if c.asks(&proc, 30.0)? {
        found.push("remove: the copy still asks for a passphrase".into());
        proc.kill();
    } else {
        *session = Some(Session::new(proc, &c.user_data)?);
        let s = session.as_mut().expect("just made");
        if !c.cookie_seen(s)? {
            found.push("remove: the cookie is not readable".into());
        }
        s.close()?;
        *session = None;
    }
    c.report("remove", found, &py::str(&removed));

    // relock-remove: locked again (its pre-lock file seals the first lock's key, which the cookie is under) and
    // removed with no start between; the pre-lock file stays "pending", and the next start moves what its keys open
    // to the removed lock's key: the cookie opens and nothing is under a key the copy no longer has
    let found = relock_remove(c, session)?;
    c.report(
        "relock-remove",
        found,
        "a lock removed before its first start lost no value",
    );

    // missing
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    lock_on_page(s)?;
    s.close()?;
    *session = None;
    fs::remove_file(&key_file)?;
    let mut proc = c.start()?;
    let boxed = c.win.wait_dialog(proc.pid(), IDNO, 60.0)?;
    c.win.press(boxed, IDNO);
    proc.wait_timeout(60.0)?;
    let still = is_true(locked_flag(&local_state(&c.user_data)?)?);
    let proc = c.start()?;
    let boxed = c.win.wait_dialog(proc.pid(), IDYES, 60.0)?;
    c.win.press(boxed, IDYES);
    *session = Some(Session::new(proc, &c.user_data)?);
    session.as_mut().expect("just made").close()?;
    *session = None;
    let mut found = if still {
        Vec::new()
    } else {
        vec!["missing: No did not keep the copy marked as locked".to_string()]
    };
    if !is_false(locked_flag(&local_state(&c.user_data)?)?) {
        found.push("missing: Yes left the copy marked as locked".into());
    }
    c.report("missing", found, "No quit, Yes started without");

    // junk-new: locked again, the key file deleted and a junk "Thoron Portable Key.new" put in its place; the start
    // must still ask about the missing key file, not take the junk file as an unfinished first setup
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    lock_on_page(s)?;
    s.close()?;
    *session = None;
    fs::remove_file(&key_file)?;
    fs::write(c.user_data.join(format!("{KEY_FILE}.new")), b"not a key file")?;
    let found = start_must_ask(c, "junk-new")?;
    c.report("junk-new", found, "a junk .new file did not skip the question");

    // edited: locked again, the key file deleted and Local State edited to say the copy is not locked; the lock's
    // values in the cookie database still make the start ask
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.body(&c.cookies.url("/set"))?;
    lock_on_page(s)?;
    s.close()?;
    *session = None;
    fs::remove_file(&key_file)?;
    let path = c.user_data.join("Local State");
    let text = files::read_text(&path)?;
    let marked = "\"thoron_portable\":{\"locked\":true";
    let mut found = Vec::new();
    if text.matches(marked).count() == 1 {
        fs::write(&path, text.replace(marked, "\"thoron_portable\":{\"locked\":false"))?;
        found.extend(start_must_ask(c, "edited")?);
    } else {
        found.push("edited: Local State does not mark the copy as locked in one place".into());
    }
    c.report("edited", found, "an edited Local State did not skip the question");

    // at-risk: a start that can neither put the only good copy of a database back nor keep it safe quits and says so
    let found = at_risk(c, session)?;
    c.report(
        "at-risk",
        found,
        "the start quit, said why, and put the copy back once it could",
    );

    // new-key (threat model, residual 10): the lock gets a key of its own and the next start encrypts the copy's
    // values again with it
    let found = new_key(c, session)?;
    c.report(
        "new-key",
        found,
        "a Local State from before the lock opens nothing saved after it, nor what was turned",
    );
    Ok(())
}

/// The owner's case: lock, start, remove (the steps before), lock again, remove with no start between, start.
fn relock_remove(c: &mut Check, session: &mut Option<Session>) -> Result<Vec<String>> {
    let mut found = Vec::new();
    if !cookie_encrypted_as(&c.user_data, "thoronportable", &c.cookies.value, b"t10")? {
        found.push("relock-remove: the cookie is not under the first lock's key before the step".into());
    }
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    lock_on_page(s)?;
    s.go_lock_page()?;
    s.page(&remove_script_with(PASSPHRASE))?;
    let removed = s.wait_text("message", "removed", 90.0)?;
    s.close()?;
    *session = None;
    if !py::in_of("removed", &removed)? {
        found.push(format!("relock-remove: the page said {}", py::repr(&removed)));
    }
    if c.user_data.join(KEY_FILE).exists() {
        found.push("relock-remove: the key file is still there".into());
    }
    if pre_lock_state(&c.user_data).as_deref() != Some("pending") {
        found.push("relock-remove: the pre-lock file of a lock removed before its first start is not kept".into());
    }
    match start_and_read(c, session)? {
        None => found.push("relock-remove: the start asked for a passphrase".into()),
        Some((before, _)) => {
            if !before {
                found.push("relock-remove: the cookie of the first lock is lost".into());
            }
        }
    }
    if c.user_data.join(PRE_LOCK_FILE).exists() {
        found.push("relock-remove: the start left the pre-lock file".into());
    }
    if dig(&local_state(&c.user_data)?, "thoron_portable", "new_key_problem")?.is_some_and(py::truthy) {
        found.push("relock-remove: the start reports a database it could not do".into());
    }
    // a second start: everything still opens
    match start_and_read(c, session)? {
        None => found.push("relock-remove: the second start asked for a passphrase".into()),
        Some((before, _)) => {
            if !before {
                found.push("relock-remove: the cookie is lost at the second start".into());
            }
        }
    }
    Ok(found)
}

/// legacy-lock: a copy locked by Thoron 0.1.9 (`legacy`, its thoron.exe), whose key file has no pre-lock flag and
/// which has no pre-lock file, and whose oldest cookie row is under a key long gone (as a copy used unlocked on
/// another PC before its lock keeps): this build opens it with the passphrase and starts, asks nothing about a lost
/// pre-lock file, sets nothing aside, and the copy's cookie opens. (Chromium itself then drops the dead row's site
/// group, as 0.1.9 did: that row is on a site of its own.)
fn legacy_lock(c: &mut Check, session: &mut Option<Session>, legacy: &Path, browser: &Path, work: &Path) -> Result<()> {
    let (legacy_exe, legacy_data) = make_layout(legacy, work)?;
    let root = legacy_data.parent().unwrap_or(&legacy_data).to_path_buf();
    let exe = std::mem::replace(&mut c.exe, legacy_exe);
    let user_data = std::mem::replace(&mut c.user_data, legacy_data);
    let ran = legacy_steps(c, session, &root, browser, legacy);
    close_quietly(session.take());
    c.exe = exe;
    c.user_data = user_data;
    unlink_junction(&root.join("App").join("v"));
    files::rmtree(&root);
    let found = ran?;
    c.report(
        "legacy-lock",
        found,
        "a 0.1.9 lock with a dead key's oldest row starts as before",
    );
    Ok(())
}

fn legacy_steps(
    c: &mut Check,
    session: &mut Option<Session>,
    root: &Path,
    browser: &Path,
    legacy: &Path,
) -> Result<Vec<String>> {
    use thoron_common::sqlite::{Connection, Value as Cell};
    let mut found = Vec::new();
    // locked by 0.1.9
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.body(&c.cookies.url("/set"))?;
    lock_on_page(s)?;
    s.close()?;
    *session = None;
    let key_file = fs::read(c.user_data.join(KEY_FILE))?;
    if key_file.get(8) != Some(&1) {
        found.push("legacy-lock: 0.1.9 did not write a format 1 key file".into());
    }
    if c.user_data.join(PRE_LOCK_FILE).exists() {
        found.push("legacy-lock: 0.1.9 wrote a pre-lock file".into());
    }
    // the oldest row under a key long gone
    let db = c.user_data.join("Default").join("Network").join("Cookies");
    let mut dead = b"v10".to_vec();
    dead.extend(token_hex(30).into_bytes());
    {
        let conn = Connection::open(&db, false).map_err(|e| Error::Os(thoron_common::sqlite::error_text(e)))?;
        let sql = |e| Error::Os(thoron_common::sqlite::error_text(e));
        conn.execute("CREATE TEMP TABLE dead AS SELECT * FROM cookies WHERE name = 'thoronportable'")
            .map_err(sql)?;
        conn.run(
            // another site: Chromium drops the whole site group of a cookie it cannot decrypt, as 0.1.9 did
            "UPDATE dead SET name = 'thorondead', host_key = 'dead.invalid', encrypted_value = ?",
            &[Cell::from(dead.clone())],
        )
        .map_err(sql)?;
        conn.execute("INSERT INTO cookies SELECT * FROM dead").map_err(sql)?;
        conn.execute("UPDATE cookies SET rowid = -1 WHERE name = 'thorondead'")
            .map_err(sql)?;
    }
    // this build
    let v = root.join("App").join("v");
    unlink_junction(&v);
    junction(&v, browser.parent().unwrap_or(browser))?;
    let legacy = legacy.parent().unwrap_or(legacy);
    let mut proc = c.start()?;
    c.unlock(&proc, PASSPHRASE, false, false, "")?;
    let end = crate::util::now() + 60.0;
    let mut asked = false;
    while crate::util::now() < end {
        if let Some(h) = c.win.dialogs(proc.pid()).into_iter().find(|h| c.win.has(*h, IDYES)) {
            asked = true;
            c.win.press(h, IDNO);
            break;
        }
        if c.user_data.join("DevToolsActivePort").exists() {
            break;
        }
        py::sleep(0.2);
    }
    if asked {
        found.push("legacy-lock: the start asked about a lost pre-lock file".into());
        let _ = proc.wait_timeout(60.0);
        return Ok(found);
    }
    if !c.user_data.join("DevToolsActivePort").exists() {
        proc.kill();
        found.push("legacy-lock: the browser did not start".into());
        return Ok(found);
    }
    *session = Some(Session::new(proc, &c.user_data)?);
    if !c.cookie_seen(session.as_mut().expect("just made"))? {
        found.push("legacy-lock: the cookie does not open".into());
    }
    session.as_mut().expect("still open").close()?;
    *session = None;
    if leftover_aside(&c.user_data) {
        found.push("legacy-lock: a database was set aside".into());
    }
    // this build marked the key file (format 2, "t10 in use", no pre-lock flag), so 0.1.9 refuses the copy as a
    // later Thoron's instead of dropping what this build saved under the copy's tag
    let key_file = fs::read(c.user_data.join(KEY_FILE))?;
    if key_file.get(8) != Some(&2) || key_file.get(9) != Some(&2) {
        found.push(format!(
            "legacy-lock: the key file is not marked as opened by this build ({:?})",
            key_file.get(8..10)
        ));
    }
    unlink_junction(&v);
    junction(&v, legacy)?;
    let mut proc = c.start()?;
    let (seen, said) = message_of_start(c, &proc);
    if !said.contains("newer Thoron") {
        found.push(format!(
            "legacy-lock: 0.1.9 did not refuse the copy ({seen}, said {})",
            repr(&said)
        ));
        proc.kill();
    } else {
        let _ = proc.wait_timeout(60.0);
    }
    Ok(found)
}

/// Whether anything under `folder` was set aside (".thoron-without-key").
fn leftover_aside(folder: &Path) -> bool {
    let Ok(entries) = fs::read_dir(folder) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            leftover_aside(&path)
        } else {
            path.to_string_lossy().contains(".thoron-without-key")
        }
    })
}

/// The state line of the pre-lock file ("pending" or "moved"); None when there is no such file.
pub fn pre_lock_state(user_data: &Path) -> Option<String> {
    let text = fs::read_to_string(user_data.join(PRE_LOCK_FILE)).ok()?;
    let mut lines = text.lines();
    if lines.next()? != "Thoron pre-lock keys 1" {
        return None;
    }
    lines.next().map(str::to_string)
}

/// A start that must not ask for a passphrase, and which of the two cookies the page then gets; None when it asked.
fn start_and_read(c: &mut Check, session: &mut Option<Session>) -> Result<Option<(bool, bool)>> {
    let mut proc = c.start()?;
    if c.asks(&proc, 30.0)? {
        proc.kill();
        return Ok(None);
    }
    *session = Some(Session::new(proc, &c.user_data)?);
    let seen = c.cookies_seen(session.as_mut().expect("just made"))?;
    session.as_mut().expect("still open").close()?;
    *session = None;
    Ok(Some(seen))
}

/// The names of the files under `folder` (all levels) a re-encryption copy left (".thoron-before-lock").
fn leftover_copies(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(folder) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(leftover_copies(&path));
        } else if path.to_string_lossy().contains(".thoron-before-lock") {
            found.push(path.file_name().unwrap_or_default().to_string_lossy().into_owned());
        }
    }
    found
}

/// The copy (not locked) gets a cookie; its Local State and cookie database are kept as an old backup would keep
/// them; it is locked; the next start opens it with the passphrase, which encrypts its values again with the lock's
/// own key, and a second cookie is saved. Then the attack: the key file gone and the old Local State put back (this
/// Windows account opens its key). Neither cookie may open. With the old cookie database put back too, the cookie of
/// before the lock opens (that backup holds it, as the threat model says) and the one saved after it does not: the
/// check of the attack is shown to read with the old key at all.
fn new_key(c: &mut Check, session: &mut Option<Session>) -> Result<Vec<String>> {
    let key_file = c.user_data.join(KEY_FILE);
    let local_state_file = c.user_data.join("Local State");
    let cookie_db = c.user_data.join("Default").join("Network").join("Cookies");
    let root = c.user_data.parent().unwrap_or(&c.user_data).to_path_buf();
    let mut found = Vec::new();

    // before the lock
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.body(&c.cookies.url("/set"))?;
    let seen = c.cookie_seen(s)?;
    s.close()?;
    *session = None;
    if !seen {
        found.push("new-key: the cookie was not set before the lock".into());
    }
    if !dig(&local_state(&c.user_data)?, "os_crypt", "encrypted_key")?.is_some_and(py::truthy) {
        found.push("new-key: Local State held no key before the lock".into());
    }
    let old_local_state = fs::read(&local_state_file)?;
    let old_cookies = fs::read(&cookie_db)?;

    // the lock
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    lock_on_page(session.as_mut().expect("just made"))?;
    session.as_mut().expect("still open").close()?;
    *session = None;
    let state = local_state(&c.user_data)?;
    if dig(&state, "os_crypt", "encrypted_key")?.is_some_and(py::truthy) {
        found.push("new-key: Local State still holds the key from before the lock".into());
    }
    if pre_lock_state(&c.user_data).as_deref() != Some("pending") {
        found.push("new-key: the key from before the lock is not kept sealed in the pre-lock file".into());
    }

    // the first start after the lock: every value under the new key, then a cookie saved after the lock
    let proc = c.start()?;
    c.unlock(&proc, PASSPHRASE, false, false, "")?;
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    let before_readable = c.cookie_seen(s)?;
    s.body(&c.cookies.url("/set-after"))?;
    let (_, after_readable) = c.cookies_seen(s)?;
    s.close()?;
    *session = None;
    if !before_readable {
        found.push("new-key: the cookie from before the lock is not readable after it".into());
    }
    if !after_readable {
        found.push("new-key: the cookie saved after the lock was not set".into());
    }
    let state = local_state(&c.user_data)?;
    if pre_lock_state(&c.user_data).as_deref() != Some("moved") {
        found.push("new-key: the pre-lock file does not say the values were moved".into());
    }
    if dig(&state, "thoron_portable", "new_key_problem")?.is_some_and(py::truthy) {
        found.push("new-key: the start reports a database it could not do".into());
    }
    if dig(&state, "os_crypt", "encrypted_key")?.is_some_and(py::truthy) {
        found.push("new-key: Local State holds a key again".into());
    }
    if !cookie_encrypted_as(&c.user_data, "thoronportable", &c.cookies.value, b"t10")? {
        found.push("new-key: the cookie from before the lock is not under the lock's key (t10)".into());
    }
    if !cookie_encrypted_as(&c.user_data, "thoronafter", &c.cookies.after, b"t10")? {
        found.push("new-key: the cookie saved after the lock is not under the lock's key (t10)".into());
    }
    let copies = leftover_copies(&c.user_data);
    if !copies.is_empty() {
        found.push(format!("new-key: copies of the old databases are left: {copies:?}"));
    }

    // the attack: the key file gone, the Local State from before the lock put back
    fs::rename(&key_file, root.join("key file set aside"))?;
    fs::write(&local_state_file, &old_local_state)?;
    match start_and_read(c, session)? {
        None => found.push("new-key: the start with the old Local State asked for a passphrase".into()),
        Some((before, after)) => {
            if before {
                found.push("new-key: the old Local State opens the cookie from before the lock".into());
            }
            if after {
                found.push("new-key: the old Local State opens the cookie saved after the lock".into());
            }
        }
    }
    // the control: with the old cookie database as well, the old key reads what that backup holds
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let _ = fs::remove_file(cookie_db.with_file_name(format!("Cookies{suffix}")));
    }
    fs::write(&cookie_db, &old_cookies)?;
    fs::write(&local_state_file, &old_local_state)?;
    match start_and_read(c, session)? {
        None => found.push("new-key: the start with the old backup asked for a passphrase".into()),
        Some((before, after)) => {
            if !before {
                found.push(
                    "new-key: control: the old backup did not open its own cookie, so the attack read nothing".into(),
                );
            }
            if after {
                found.push("new-key: the old backup opens the cookie saved after the lock".into());
            }
        }
    }
    Ok(found)
}

/// Whether files can be made in `folder` by anyone, by an entry of its access list that denies it (icacls).
fn allow_new_files(folder: &Path, allow: bool) -> Result<()> {
    let everyone = if allow { "*S-1-1-0" } else { "*S-1-1-0:(WD,AD)" };
    let done = Command::new("icacls.exe")
        .arg(folder)
        .args([if allow { "/remove:d" } else { "/deny" }, everyone, "/q"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if done.success() {
        return Ok(());
    }
    Err(Error::Runtime(format!(
        "icacls on the {} folder: {done}",
        folder.file_name().unwrap_or_default().to_string_lossy()
    )))
}

/// The copy (not locked) is locked, and before the next start turns its values Login Data is gone and only its copy,
/// "Login Data.thoron-before-lock", is there, as an end in the middle of that work leaves it. In a folder that takes
/// no new file the start must say so and quit with the copy as it was; the start after that, in a folder that takes
/// files again, puts Login Data back, with what was in it. The lock is removed at the end.
fn at_risk(c: &mut Check, session: &mut Option<Session>) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let ran = at_risk_starts(c, session, &mut found);
    if ran.is_err() {
        // what was found before the error is part of the report
        c.problems.append(&mut found);
    }
    ran.map(|()| found)
}

/// A mark in Login Data, so that a new, empty database in its place is told apart from the one that was there.
fn mark_logins(database: &Path) -> Result<()> {
    use thoron_common::sqlite::{error_text, Connection};
    if !database.is_file() {
        // opened, it would be made
        return Err(Error::Runtime("at-risk: the profile has no Login Data".into()));
    }
    let conn = Connection::open(database, false).map_err(|e| Error::Os(error_text(e)))?;
    conn.execute("CREATE TABLE thoron_check (mark TEXT); INSERT INTO thoron_check VALUES ('kept')")
        .map_err(|e| Error::Os(error_text(e)))
}

/// Whether Login Data still holds the mark of [`mark_logins`].
fn logins_marked(database: &Path) -> bool {
    use thoron_common::sqlite::immutable_rows;
    immutable_rows(database, "SELECT mark FROM thoron_check")
        .is_some_and(|rows| rows.len() == 1 && rows[0].first().and_then(|v| v.as_text()) == Some("kept"))
}

fn at_risk_starts(c: &mut Check, session: &mut Option<Session>, found: &mut Vec<String>) -> Result<()> {
    let profile = c.user_data.join("Default");
    let (database, copy) = (
        profile.join("Login Data"),
        profile.join("Login Data.thoron-before-lock"),
    );
    *session = Some(Session::new(c.start()?, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    s.body(&c.cookies.url("/set"))?;
    lock_on_page(s)?;
    s.close()?;
    *session = None;
    mark_logins(&database)?;
    fs::rename(&database, &copy)?;
    let whole = fs::read(&copy)?;

    allow_new_files(&profile, false)?;
    let quit = at_risk_start(c);
    let allowed = allow_new_files(&profile, true);
    found.extend(quit?);
    allowed?;
    if database.exists() || fs::read(&copy).ok().as_deref() != Some(&whole[..]) {
        found.push("at-risk: the start that quit changed Login Data or its copy".into());
    }

    let mut proc = c.start()?;
    if let Err(e) = c.unlock(&proc, PASSPHRASE, false, false, "") {
        proc.kill();
        return Err(e);
    }
    *session = Some(Session::new(proc, &c.user_data)?);
    let s = session.as_mut().expect("just made");
    if !c.cookie_seen(s)? {
        found.push("at-risk: the cookie is not readable at the start after the one that quit".into());
    }
    let copies = leftover_copies(&c.user_data);
    if !database.exists() || !copies.is_empty() {
        found.push(format!(
            "at-risk: Login Data {}, copies left: {copies:?}",
            if database.exists() { "is back" } else { "is not back" }
        ));
    }
    s.go_lock_page()?;
    s.page(&remove_script_with(PASSPHRASE))?;
    s.answered("removed")?;
    s.close()?;
    *session = None;
    if !logins_marked(&database) {
        found.push("at-risk: Login Data does not hold what was in it before: it is not the one that was kept".into());
    }
    Ok(())
}

/// The start of [`at_risk`] that has to quit: unlocked, it must show a message about the good copy, and end once that
/// is closed.
fn at_risk_start(c: &Check) -> Result<Vec<String>> {
    let mut proc = c.start()?;
    if let Err(e) = c.unlock(&proc, PASSPHRASE, false, false, "") {
        proc.kill();
        return Err(e);
    }
    let (seen, said) = message_of_start(c, &proc);
    if !said.contains("its good copy") {
        proc.kill();
        return Ok(vec![format!(
            "at-risk: the start did not quit over the copy ({seen}, said {})",
            repr(&said)
        )]);
    }
    Ok(match proc.wait_timeout(60.0) {
        Ok(_) => Vec::new(),
        Err(e) => {
            proc.kill();
            vec![format!("at-risk: the browser stayed after its message: {e}")]
        }
    })
}

/// What a start shows within a minute, a message box or the browser itself, and the box's text; the box is closed.
fn message_of_start(c: &Check, proc: &Process) -> (&'static str, String) {
    let end = crate::util::now() + 60.0;
    while crate::util::now() < end {
        // a message box: no edit field; its OK button is IDOK or, alone, IDCANCEL
        if let Some(h) = c.win.dialogs(proc.pid()).into_iter().find(|h| !c.win.has(*h, EDIT)) {
            let said = c.win.text(h, MESSAGE_TEXT);
            for button in [IDOK, IDCANCEL] {
                if c.win.has(h, button) {
                    c.win.press(h, button);
                }
            }
            return ("a message", said);
        }
        if c.user_data.join("DevToolsActivePort").exists() {
            return ("the browser started", String::new());
        }
        py::sleep(0.2);
    }
    ("nothing", String::new())
}

/// Starts the copy, which must ask about its missing key file; Yes starts it without (so the next step finds a copy
/// that is not locked).
fn start_must_ask(c: &mut Check, step: &str) -> Result<Vec<String>> {
    let mut proc = c.start()?;
    let mut found = Vec::new();
    match c.win.wait_dialog(proc.pid(), IDYES, 60.0) {
        Ok(boxed) => {
            c.win.press(boxed, IDYES);
            Session::new(proc, &c.user_data)?.close()?;
        }
        Err(_) => {
            found.push(format!("{step}: the start did not ask about the missing key file"));
            proc.kill();
        }
    }
    Ok(found)
}

pub fn run(browser: &Path, work: &Path, legacy: Option<&Path>, out: &mut dyn Write) -> Result<Vec<String>> {
    if !cfg!(windows) {
        return Ok(vec!["this check runs on Windows only".into()]);
    }
    let cookies = CookieServer::new()?;
    let (exe, user_data) = match make_layout(browser, work) {
        Ok(layout) => layout,
        Err(e) => {
            cookies.close();
            return Err(e);
        }
    };
    let root = user_data.parent().unwrap_or(&user_data).to_path_buf();
    let mut c = Check {
        win: Win32,
        exe,
        user_data,
        cookies: &cookies,
        out,
        problems: Vec::new(),
    };
    let mut session = None;
    let mut ran = steps(&mut c, &mut session);
    if let (Ok(()), Some(legacy)) = (&ran, legacy) {
        ran = legacy_lock(&mut c, &mut session, legacy, browser, work);
    }
    let mut problems = std::mem::take(&mut c.problems);
    if let Err(e) = ran {
        if matches!(e, Error::Index(_) | Error::Bench(_)) {
            close_quietly(session);
            cookies.close();
            return Err(e);
        }
        problems.push(format!("the run failed: {e}"));
    }
    close_quietly(session);
    cookies.close();
    unlink_junction(&root.join("App").join("v"));
    files::rmtree(&root);
    Ok(problems)
}

pub const PROG: &str = "thoron-qa-portable portable-passphrase-check";

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_common::pyargs::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the test copy"),
        Opt::new("--legacy-browser", Kind::Text)
            .help("thoron.exe of Thoron 0.1.9, for the legacy-lock step (skipped without it)"),
    ];
    let a = match crate::parse(PROG, crate::texts::PORTABLE_PASSPHRASE_CHECK, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let work = PathBuf::from(a.get("--work").unwrap_or_default());
    if let Err(e) = fs::create_dir_all(&work) {
        return crate::crashed(&e.into(), err);
    }
    let browser = crate::resolve(a.get("--browser").unwrap_or_default());
    let legacy = a.get("--legacy-browser").map(crate::resolve);
    let problems = match run(
        &browser,
        &crate::resolve(&work.to_string_lossy()),
        legacy.as_deref(),
        out,
    ) {
        Ok(problems) => problems,
        Err(e) => return crate::crashed(&e, err),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "PORTABLE PASSPHRASE CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "PORTABLE PASSPHRASE CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
