// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/qa/mail_imap_check.py (Thoron M-Notifier's mailboxes by address and password, and its
//! backup, ROADMAP P5.77) that the other mail checks use: a time as IMAP writes it, a mail's headers, the
//! made-up mail server (IMAP in plain text, or behind TLS as Proton Mail Bridge is), the text a profile keeps,
//! and the notifier's page in one start of the browser.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Value};

use crate::adblock_site_switch_check::{close_browser, devtools_port, open};
use crate::bench;
use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::files;
use crate::http;
use crate::mail_check::{GET_STATE, MENU_URL};
use crate::process::Process;
use crate::py;

/// How long a look at the mailboxes is given (s).
pub const LOOK_S: f64 = 4.0;

/// The months as IMAP names them (English, whatever the PC's language).
pub const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `imap_date(seconds)`: a time as IMAP writes it ("16-Nov-2026 10:00:00 +0000").
pub fn imap_date(seconds: f64) -> String {
    let t = py::gmtime(seconds);
    format!(
        "{:02}-{}-{} {:02}:{:02}:{:02} +0000",
        t.day,
        MONTHS[(t.month - 1) as usize],
        t.year,
        t.hour,
        t.minute,
        t.second
    )
}

/// `headers(sender, subject)`: a mail's From and Subject headers (ASCII; non-ASCII text comes encoded).
pub fn headers(sender: &str, subject: &str) -> Vec<u8> {
    format!("From: {sender}\r\nSubject: {subject}\r\n\r\n").into_bytes()
}

/// `OLD`: the mails the server holds from the start, by UID.
pub fn old() -> Vec<(i64, Vec<u8>)> {
    vec![
        (
            11,
            headers(
                "=?UTF-8?B?RGFuYSDinJM=?= <dana@example.com>",
                "=?utf-8?Q?Caf=C3=A9_plans?=",
            ),
        ),
        (
            12,
            headers("\"Eli\" <eli@example.org>", "=?iso-8859-1?Q?Pr=E9sentation?="),
        ),
        (15, headers("frank@example.net", "Plain subject")),
    ]
}

/// A connection that reads and writes, plain or behind TLS.
pub trait Stream: Read + Write + Send {}

impl<T: Read + Write + Send> Stream for T {}

/// The TLS side of the server (Python's `ssl.SSLContext` with `wrap_socket(sock, server_side=True)`): a
/// connection made secure, or an error when the handshake fails.
pub trait TlsContext: Send + Sync {
    fn wrap(&self, stream: TcpStream) -> io::Result<Box<dyn Stream>>;
}

/// A TLS side made from a certificate, as Proton Mail Bridge's (`ssl.SSLContext(PROTOCOL_TLS_SERVER)` with
/// `load_cert_chain`): Windows' SChannel; other systems say they are not supported yet.
pub struct Tls(pub thoron_common::tls::Server);

impl TlsContext for Tls {
    fn wrap(&self, stream: TcpStream) -> io::Result<Box<dyn Stream>> {
        Ok(Box::new(self.0.accept(stream)?))
    }
}

/// What [`ImapServer`] keeps; a step may change it, as a person changes a password.
pub struct ImapState {
    /// Every sign-in it takes: name to password.
    pub users: HashMap<String, String>,
    /// "" (plain text), "starttls" (plain until TLS is asked for) or "ssl" (TLS at once).
    pub tls: String,
    /// Its TLS side; a step may give it another certificate, as Bridge makes a new one when installed again.
    pub context: Option<Arc<dyn TlsContext>>,
    /// The sessions that reached TLS.
    pub secured: usize,
    /// (UID, INTERNALDATE, headers) of every mail, in order.
    pub messages: Vec<(i64, String, Vec<u8>)>,
    /// Every sign-in tried: the name, and whether it was taken.
    pub logins: Vec<(String, bool)>,
}

/// A stand-in for a mail server: IMAP on 127.0.0.1, made-up mailboxes. With `tls` it stands in for Proton Mail
/// Bridge, a mail server on the person's own computer with a certificate it made itself: "starttls" greets in
/// plain text and starts TLS when asked (Bridge's default), "ssl" waits for TLS at once (Bridge's other choice).
/// Stopped when dropped.
pub struct ImapServer {
    server: http::Server,
    pub port: u16,
    pub user: String,
    pub password: String,
    state: Arc<Mutex<ImapState>>,
}

/// `binascii.a2b_base64(text)` as `base64.b64decode()` calls it (not strict): letters outside the alphabet are
/// skipped, the data ends at its padding; None where Python raises (non-ASCII text, incorrect padding).
pub fn b64decode(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() {
        return None;
    }
    let value = |c: u8| -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let (mut out, mut quad, mut left, mut pads) = (Vec::new(), 0u8, 0u8, 0u8);
    for c in text.bytes() {
        if c == b'=' {
            if quad >= 2 {
                pads += 1;
                if quad + pads >= 4 {
                    return Some(out);
                }
            }
            continue;
        }
        let Some(v) = value(c) else { continue };
        pads = 0;
        match quad {
            0 => {
                quad = 1;
                left = v;
            }
            1 => {
                quad = 2;
                out.push((left << 2) | (v >> 4));
                left = v & 0x0f;
            }
            2 => {
                quad = 3;
                out.push((left << 4) | (v >> 2));
                left = v & 0x03;
            }
            _ => {
                quad = 0;
                out.push((left << 6) | v);
                left = 0;
            }
        }
    }
    (quad == 0).then_some(out)
}

/// The user and password of an AUTHENTICATE PLAIN answer ("\0user\0password" in base64); empty ones when it is
/// not one.
fn plain_sign_in(given: &str) -> (String, String) {
    let decoded = b64decode(given).and_then(|bytes| String::from_utf8(bytes).ok());
    if let Some(text) = decoded {
        let parts: Vec<&str> = text.split('\0').collect();
        if let [_, user, password] = parts.as_slice() {
            return (user.to_string(), password.to_string());
        }
    }
    (String::new(), String::new())
}

/// One connection to the server, plain or behind TLS.
enum Conn {
    Plain(BufReader<TcpStream>),
    Tls(BufReader<Box<dyn Stream>>),
}

impl Conn {
    fn readline(&mut self) -> Vec<u8> {
        let mut line = Vec::new();
        let _ = match self {
            Conn::Plain(r) => r.read_until(b'\n', &mut line),
            Conn::Tls(r) => r.read_until(b'\n', &mut line),
        };
        line
    }

    /// `say(text)`: the text encoded as ASCII, which fails (and ends the session) for any other character.
    fn say(&mut self, text: &str) -> io::Result<()> {
        if !text.is_ascii() {
            return Err(io::Error::other("'ascii' codec can't encode the answer"));
        }
        self.write(text.as_bytes())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Conn::Plain(r) => r.get_mut().write_all(bytes),
            Conn::Tls(r) => {
                r.get_mut().write_all(bytes)?;
                r.get_mut().flush()
            }
        }
    }
}

/// `start_tls()`: the plain connection made secure (what was read ahead in plain text is dropped: nothing waits
/// in it, TLS starts after the answer); None when the handshake fails.
fn start_tls(conn: Conn, state: &Mutex<ImapState>) -> Option<Conn> {
    let Conn::Plain(reader) = conn else { return None };
    let context = state.lock().unwrap_or_else(|e| e.into_inner()).context.clone()?;
    let secure = context.wrap(reader.into_inner()).ok()?;
    state.lock().unwrap_or_else(|e| e.into_inner()).secured += 1;
    Some(Conn::Tls(BufReader::new(secure)))
}

/// `Handler.handle()`: one session, until the client logs out or goes.
fn handle(stream: TcpStream, state: &Mutex<ImapState>) -> io::Result<()> {
    let tls = state.lock().unwrap_or_else(|e| e.into_inner()).tls.clone();
    // before TLS a Bridge-like server takes nothing but STARTTLS (no password in plain text)
    let mut plain = tls == "starttls";
    let mut conn = Conn::Plain(BufReader::new(stream));
    if tls == "ssl" {
        match start_tls(conn, state) {
            Some(secure) => conn = secure,
            None => return Ok(()),
        }
    }
    conn.write(if plain {
        b"* OK [CAPABILITY IMAP4rev1 STARTTLS LOGINDISABLED] ready\r\n"
    } else {
        b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN] ready\r\n"
    })?;
    let mut signed_in = false;
    loop {
        let line = conn.readline();
        if line.is_empty() {
            return Ok(());
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\r', '\n']);
        let (tag, rest) = text.split_once(' ').unwrap_or((text, ""));
        let command = rest.to_uppercase();
        if plain {
            if command == "STARTTLS" {
                conn.say(&format!("{tag} OK Begin TLS negotiation now\r\n"))?;
                match start_tls(conn, state) {
                    Some(secure) => conn = secure,
                    None => return Ok(()),
                }
                plain = false;
            } else if command == "CAPABILITY" {
                conn.say(&format!(
                    "* CAPABILITY IMAP4rev1 STARTTLS LOGINDISABLED\r\n{tag} OK\r\n"
                ))?;
            } else if command == "LOGOUT" {
                conn.say(&format!("* BYE\r\n{tag} OK\r\n"))?;
                return Ok(());
            } else {
                conn.say(&format!("{tag} BAD start TLS first\r\n"))?;
            }
            continue;
        }
        if command == "CAPABILITY" {
            conn.say(&format!("* CAPABILITY IMAP4rev1 AUTH=PLAIN\r\n{tag} OK\r\n"))?;
        } else if command.starts_with("AUTHENTICATE PLAIN") {
            let mut given = py::strip(&rest.chars().skip("AUTHENTICATE PLAIN".len()).collect::<String>()).to_string();
            if given.is_empty() {
                conn.write(b"+ \r\n")?;
                let answer = conn.readline();
                // decode("ascii", "replace"): a byte above 127 is not ASCII, so the answer is no sign-in
                given = answer
                    .iter()
                    .map(|b| if b.is_ascii() { *b as char } else { '\u{fffd}' })
                    .collect::<String>();
                given = py::strip(&given).to_string();
            }
            let (user, password) = plain_sign_in(&given);
            let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
            signed_in = !user.is_empty() && s.users.get(&user) == Some(&password);
            s.logins.push((user, signed_in));
            drop(s);
            conn.say(&if signed_in {
                format!("{tag} OK signed in\r\n")
            } else {
                format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n")
            })?;
        } else if command == "LOGOUT" {
            conn.say(&format!("* BYE\r\n{tag} OK\r\n"))?;
            return Ok(());
        } else if !signed_in {
            conn.say(&format!("{tag} BAD sign in first\r\n"))?;
        } else if command.starts_with("EXAMINE") {
            let n = state.lock().unwrap_or_else(|e| e.into_inner()).messages.len();
            conn.say(&format!(
                "* {n} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n{tag} OK [READ-ONLY] done\r\n"
            ))?;
        } else if command == "UID SEARCH UNSEEN" {
            let uids: Vec<String> = state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .messages
                .iter()
                .map(|m| m.0.to_string())
                .collect();
            conn.say(&format!("* SEARCH {}\r\n{tag} OK\r\n", uids.join(" ")))?;
        } else if command.starts_with("UID FETCH") {
            // rest.split()[2]: without it the session ends, as the Python handler fails there
            let Some(set) = py::split(rest).get(2).map(|s| s.to_string()) else {
                return Ok(());
            };
            // {int(n) for n in ... if n.isdigit()}: a digit int() refuses (a superscript) ends the session
            let mut wanted: Vec<i128> = Vec::new();
            for n in set.split(',').filter(|n| thoron_common::python::isdigit(n)) {
                let Some(number) = thoron_common::python::int(n) else {
                    return Ok(());
                };
                wanted.push(number);
            }
            let messages = state.lock().unwrap_or_else(|e| e.into_inner()).messages.clone();
            for (seq, (uid, date, data)) in messages.iter().enumerate() {
                if wanted.contains(&i128::from(*uid)) {
                    let mut out = format!(
                        "* {} FETCH (UID {uid} INTERNALDATE \"{date}\" BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n",
                        seq + 1,
                        data.len()
                    )
                    .into_bytes();
                    out.extend_from_slice(data);
                    out.extend_from_slice(b")\r\n");
                    conn.write(&out)?;
                }
            }
            conn.say(&format!("{tag} OK\r\n"))?;
        } else {
            conn.say(&format!("{tag} BAD\r\n"))?;
        }
    }
}

impl ImapServer {
    /// Serving from now on: `user` signs in with `password`; `tls` is "", "starttls" or "ssl", with `context` as
    /// its TLS side.
    pub fn start(user: &str, password: &str, tls: &str, context: Option<Arc<dyn TlsContext>>) -> Result<ImapServer> {
        let day_ago = py::time() - 86400.0;
        let messages = old()
            .into_iter()
            .map(|(uid, data)| (uid, imap_date(day_ago + uid as f64), data))
            .collect();
        let state = Arc::new(Mutex::new(ImapState {
            users: HashMap::from([(user.to_string(), password.to_string())]),
            tls: tls.to_string(),
            context,
            secured: 0,
            messages,
            logins: Vec::new(),
        }));
        let shared = state.clone();
        let server = http::Server::start_tcp(0, move |stream| {
            let _ = handle(stream, &shared);
        })?;
        let port = server.port();
        Ok(ImapServer {
            server,
            port,
            user: user.to_string(),
            password: password.to_string(),
            state,
        })
    }

    /// What it keeps, to read or change.
    pub fn state(&self) -> MutexGuard<'_, ImapState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

/// The command line [`launch`] starts.
pub fn launch_command(browser: &Path, profile: &Path, gmail_port: u16, imap_port: u16) -> Vec<String> {
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronMailNotifier".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        format!("--thoron-mail-feeds-for-testing=http://127.0.0.1:{gmail_port}/"),
        format!("--thoron-mail-imap-for-testing=127.0.0.1:{imap_port}"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

/// `_launch()`: the browser headless on `profile`, Gmail's feeds and the mail server sent to the local stand-ins.
pub fn launch(browser: &Path, profile: &Path, gmail_port: u16, imap_port: u16) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, gmail_port, imap_port), false)
}

/// The files under `folder`, as `rglob("*")` walks it: a folder's entries, then each of its folders in turn.
fn walk(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            folders.push(path.clone());
        }
        out.push(path);
    }
    for sub in folders {
        walk(&sub, out);
    }
}

/// `profile_text()`: what the profile keeps as text, its settings files (Preferences, Secure Preferences and Local
/// State), joined by new lines.
pub fn profile_text(profile: &Path) -> String {
    let mut paths = Vec::new();
    walk(profile, &mut paths);
    let mut out = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if path.is_file() && ["Preferences", "Secure Preferences", "Local State"].contains(&name.as_str()) {
            if let Ok(text) = files::read_text_lossy(&path) {
                out.push(text);
            }
        }
    }
    out.join("\n")
}

/// The expression that sends the page's message `name` with `args` and gives its answer as JSON
/// (`sendWithPromise`).
pub fn ask_expression(name: &str, args: &[Value]) -> String {
    let all: Vec<String> = std::iter::once(py::dumps(&json!(name)))
        .chain(args.iter().map(py::dumps))
        .collect();
    format!(
        "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise({})).then((v) => JSON.stringify(v))",
        all.join(", ")
    )
}

/// The expression that sends the page's message `name` with `args`, unanswered (`chrome.send`).
pub fn send_expression(name: &str, args: &[Value]) -> String {
    format!(
        "chrome.send({}, {}); 1",
        py::dumps(&json!(name)),
        py::dumps(&Value::Array(args.to_vec()))
    )
}

/// `json.loads(value or default)`.
pub fn loads_or(value: &Value, default: &str) -> Result<Value> {
    if py::truthy(value) {
        py::loads(&py::str(value))
    } else {
        py::loads(default)
    }
}

/// The value of a `Runtime.evaluate` reply (None when it has none).
pub fn reply_value(reply: &Value) -> Value {
    reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null)
}

/// Whether a check stops the browser when this went wrong on its start (`except (OSError, RuntimeError,
/// ValueError, KeyError)`).
pub fn stops_browser(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_))
}

/// DevTools on a new tab of `url`, once the browser `proc` on `profile` runs; when that fails the browser is
/// stopped and its profile removed.
pub fn open_page(proc: &mut Process, profile: &Path, url: &str) -> Result<(u16, WebSocket)> {
    let opened = (|| -> Result<(u16, WebSocket)> {
        let port = devtools_port(profile)?;
        let target = open(port, url)?;
        let ws_url = target
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        Ok((port, WebSocket::new(&ws_url)?))
    })();
    if let Err(e) = &opened {
        if stops_browser(e) {
            bench::stop(proc, profile);
        }
    }
    opened
}

/// The M-Notifier's page in one start of the browser.
pub struct Page {
    pub proc: Process,
    pub port: u16,
    pub ws: WebSocket,
}

impl Page {
    /// The browser started on `profile` with the stand-ins on `gmail_port` and `imap_port`, the notifier's page
    /// open.
    pub fn new(browser: &Path, profile: &Path, gmail_port: u16, imap_port: u16) -> Result<Page> {
        let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
        let mut proc = launch(browser, profile, gmail_port, imap_port)?;
        let (port, ws) = open_page(&mut proc, profile, MENU_URL)?;
        py::sleep(3.0);
        Ok(Page { proc, port, ws })
    }

    /// `ask(name, *args)`: a message that is answered (sendWithPromise); its answer.
    pub fn ask(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        let reply = self.ws.call(
            "Runtime.evaluate",
            json!({"awaitPromise": true, "returnByValue": true, "expression": ask_expression(name, args)}),
        )?;
        loads_or(&reply_value(&reply), "null")
    }

    /// `send(name, *args)`: a message that is not answered.
    pub fn send(&mut self, name: &str, args: &[Value]) -> Result<()> {
        self.ws
            .call("Runtime.evaluate", json!({"expression": send_expression(name, args)}))?;
        py::sleep(0.6);
        Ok(())
    }

    /// `state()`: the page's whole state.
    pub fn state(&mut self) -> Result<Value> {
        let reply = self.ws.call(
            "Runtime.evaluate",
            json!({"expression": GET_STATE, "awaitPromise": true, "returnByValue": true}),
        )?;
        loads_or(&reply_value(&reply), "{}")
    }

    /// `look()`: a look at every mailbox now, and the state after it.
    pub fn look(&mut self) -> Result<Value> {
        self.send("checkNow", &[])?;
        py::sleep(LOOK_S);
        self.state()
    }

    /// `wait_for_passwords()`: up to 10 s for the page to take mailboxes (the browser's password store is ready).
    pub fn wait_for_passwords(&mut self) -> Result<()> {
        for _ in 0..40 {
            if py::truthy_of(self.state()?.get("canAddMailbox")) {
                return Ok(());
            }
            py::sleep(0.25);
        }
        Ok(())
    }

    /// `close()`: the page's connection closed and the browser closed normally.
    pub fn close(self) -> Result<()> {
        let Page { mut proc, port, ws } = self;
        ws.close();
        close_browser(port, &mut proc)
    }
}
