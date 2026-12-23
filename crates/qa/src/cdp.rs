// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa cdp`: a small DevTools client for checking WebUI pages in a test build (ROADMAP P2.23).
//!
//! Starts the browser headless on a throwaway profile with DevTools on 127.0.0.1 (random port), opens a
//! chrome:// page in a new tab and returns its text (shadow DOM included) and a PNG screenshot. A small
//! WebSocket client of its own (on std::net) is enough for request/response DevTools calls; it also keeps the
//! events it reads when asked to, and [`Pump`] reads on a thread of its own so no event is lost while waiting.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use base64::Engine;
use thoron_common::pyjson::{json, Map, Value};

use crate::bench;
use crate::error::{Error, Result};
use crate::files;
use crate::http;
use crate::py;

pub use crate::texts::TEXT_JS;

/// A WebSocket to a DevTools endpoint on 127.0.0.1, with DevTools' request/response calls on it.
pub struct WebSocket {
    sock: TcpStream,
    buf: Vec<u8>,
    /// The id of the last call.
    pub next_id: u64,
    /// When true, [`WebSocket::call`] keeps the events (messages with a "method") it reads while it waits in
    /// [`WebSocket::events`], as the checks' recording connections do; `thoron-qa cdp` itself drops them.
    pub keep_events: bool,
    pub events: Vec<Value>,
    /// The flat session (DevTools' `sessionId`) every call goes to; None: the connection's own target.
    pub session: Option<String>,
}

/// The host and port of a `ws://` address, and its path.
fn parse_ws(url: &str) -> Result<(String, Option<u16>, String)> {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let path = path.split(['?', '#']).next().unwrap_or("").to_string();
    let authority = authority.rsplit_once('@').map(|(_, a)| a).unwrap_or(authority);
    let (host, port) = match authority.strip_prefix('[') {
        // an IPv6 address: [::1]:port
        Some(rest) => match rest.split_once(']') {
            Some((host, port)) => (host, port.strip_prefix(':').unwrap_or("")),
            None => (rest, ""),
        },
        None => authority.rsplit_once(':').unwrap_or((authority, "")),
    };
    let port = match port {
        "" => None,
        port => Some(
            port.parse::<u16>()
                .map_err(|_| Error::Value(format!("Port could not be cast to integer value as '{port}'")))?,
        ),
    };
    Ok((host.to_ascii_lowercase(), port, path))
}

impl WebSocket {
    /// `WebSocket(url)`: connected, with a time limit of 30 s for every read and write.
    pub fn new(url: &str) -> Result<WebSocket> {
        WebSocket::with_timeout(url, 30.0)
    }

    /// `WebSocket(target["webSocketDebuggerUrl"], timeout=timeout)` with the address as DevTools gave it:
    /// urlparse reads an empty value as no address and decodes any other that is no text (AttributeError).
    pub fn of_value(url: &Value, timeout: f64) -> Result<WebSocket> {
        WebSocket::with_timeout(&address(url)?, timeout)
    }

    /// `WebSocket(target["webSocketDebuggerUrl"], timeout=timeout)`: Python's error for a target of another shape.
    pub fn of_target(target: &Value, timeout: f64) -> Result<WebSocket> {
        WebSocket::of_value(&crate::py::subscript(target, &json!("webSocketDebuggerUrl"))?, timeout)
    }

    /// `WebSocket(url, timeout=timeout)`. Only an endpoint on 127.0.0.1 is accepted.
    pub fn with_timeout(url: &str, timeout: f64) -> Result<WebSocket> {
        let (host, port, path) = parse_ws(url)?;
        if host != "127.0.0.1" {
            return Err(Error::Value("only local DevTools endpoints are allowed".into()));
        }
        let port = port.ok_or_else(|| Error::Os("a DevTools endpoint needs a port".into()))?;
        let limit = Duration::from_secs_f64(timeout.max(0.001));
        let sock = TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), limit)?;
        sock.set_read_timeout(Some(limit))?;
        sock.set_write_timeout(Some(limit))?;
        let mut key = [0u8; 16];
        files::urandom(&mut key)?;
        let key = base64::engine::general_purpose::STANDARD.encode(key);
        let mut ws = WebSocket {
            sock,
            buf: Vec::new(),
            next_id: 0,
            keep_events: false,
            events: Vec::new(),
            session: None,
        };
        ws.sock.write_all(
            format!(
                "GET {path} HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
                 Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
            )
            .as_bytes(),
        )?;
        let mut head = Vec::new();
        while !contains(&head, b"\r\n\r\n") {
            let mut chunk = [0u8; 4096];
            let n = ws.sock.read(&mut chunk)?;
            if n == 0 {
                return Err(Error::Connection("DevTools closed the connection".into()));
            }
            head.extend_from_slice(&chunk[..n]);
        }
        let first_line = &head[..find(&head, b"\r\n").unwrap_or(head.len())];
        if !contains(first_line, b" 101 ") {
            return Err(Error::Connection(String::from_utf8_lossy(first_line).into_owned()));
        }
        let end = find(&head, b"\r\n\r\n").unwrap_or(head.len()) + 4;
        ws.buf = head[end.min(head.len())..].to_vec();
        Ok(ws)
    }

    /// The time limit of every read and write from now on; None waits for ever (`sock.settimeout(None)`).
    pub fn set_timeout(&self, timeout: Option<f64>) -> Result<()> {
        let limit = timeout.map(|t| Duration::from_secs_f64(t.max(0.001)));
        self.sock.set_read_timeout(limit)?;
        self.sock.set_write_timeout(limit)?;
        Ok(())
    }

    fn recv_exact(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.buf.len() < n {
            let mut chunk = vec![0u8; 1 << 16];
            let got = self.sock.read(&mut chunk)?;
            if got == 0 {
                return Err(Error::Connection("DevTools closed the connection".into()));
            }
            self.buf.extend_from_slice(&chunk[..got]);
        }
        let rest = self.buf.split_off(n);
        Ok(std::mem::replace(&mut self.buf, rest))
    }

    /// Sends `text` as one masked text frame.
    pub fn send(&mut self, text: &str) -> Result<()> {
        let data = text.as_bytes();
        let mut mask = [0u8; 4];
        files::urandom(&mut mask)?;
        let n = data.len();
        let mut frame = vec![0x81u8];
        if n < 126 {
            frame.push(0x80 | n as u8);
        } else if n < 65536 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(n as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(n as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        frame.extend(data.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
        self.sock.write_all(&frame)?;
        Ok(())
    }

    /// The next text message (its frames joined); other frames are read and dropped.
    pub fn recv(&mut self) -> Result<String> {
        let mut parts = Vec::new();
        loop {
            let head = self.recv_exact(2)?;
            let (b0, b1) = (head[0], head[1]);
            let mut n = (b1 & 0x7f) as u64;
            if n == 126 {
                let b = self.recv_exact(2)?;
                n = u16::from_be_bytes([b[0], b[1]]) as u64;
            } else if n == 127 {
                let b = self.recv_exact(8)?;
                n = u64::from_be_bytes(b.try_into().unwrap_or([0; 8]));
            }
            let payload = self.recv_exact(n as usize)?;
            if matches!(b0 & 0x0f, 0x1 | 0x0) {
                parts.extend_from_slice(&payload);
                if b0 & 0x80 != 0 {
                    return Ok(String::from_utf8_lossy(&parts).into_owned());
                }
            }
        }
    }

    /// The message `{"id", "method", "params"}` for the next call, as the Python tool wrote it.
    fn message(&mut self, method: &str, params: Value) -> String {
        self.next_id += 1;
        let params = if params.is_null() {
            Value::Map(Map::new())
        } else {
            params
        };
        let mut msg = json!({"id": self.next_id, "method": method, "params": params});
        if let Some(session) = &self.session {
            msg.set("sessionId", json!(session));
        }
        py::dumps(&msg)
    }

    /// `ws.call(method, **params)`: the call's result ({} when it has none); [`Error::Runtime`] with DevTools'
    /// error when it answers with one.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let text = self.message(method, params);
        self.send(&text)?;
        loop {
            // `msg.get("id")`: Python's AttributeError for a message that is no dict
            let msg = py::loads(&self.recv()?)?;
            if py::eq_of(py::get_of(&msg, "id")?, &json!(self.next_id)) {
                return reply_of(method, &msg);
            }
            if self.keep_events && msg.get("method").is_some() {
                self.events.push(msg);
            }
        }
    }

    /// `Runtime.evaluate` of `expression` with `returnByValue`: the value it gives (None when it has none), and
    /// [`Error::Runtime`] when the page throws.
    pub fn evaluate(&mut self, expression: &str) -> Result<Value> {
        evaluate_reply(self.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true}),
        )?)
    }

    /// Closes the connection.
    pub fn close(self) {
        let _ = self.sock.shutdown(std::net::Shutdown::Both);
    }

    /// Reads on a thread of its own from now on: see [`Pump`].
    pub fn into_pump(self) -> Result<Pump> {
        self.set_timeout(None)?;
        let writer = self.sock.try_clone()?;
        let (tx, rx) = mpsc::channel();
        let mut reader = WebSocket {
            sock: self.sock,
            buf: self.buf,
            next_id: 0,
            keep_events: false,
            events: Vec::new(),
            session: None,
        };
        std::thread::spawn(move || loop {
            match reader.recv().and_then(|text| py::loads(&text)) {
                Ok(msg) => {
                    if tx.send(Some(msg)).is_err() {
                        return;
                    }
                }
                Err(_) => {
                    let _ = tx.send(None);
                    return;
                }
            }
        });
        Ok(Pump {
            ws: WebSocket {
                sock: writer,
                buf: Vec::new(),
                next_id: self.next_id,
                keep_events: false,
                events: Vec::new(),
                session: None,
            },
            inbox: rx,
            events: Vec::new(),
            replies: Default::default(),
            closed: false,
        })
    }
}

/// The text of a DevTools address as `WebSocket()` reads it: urlparse reads an empty value as no address (the
/// ValueError for a host that is not 127.0.0.1) and decodes any other that is no text (AttributeError).
pub fn address(url: &Value) -> Result<String> {
    match url {
        Value::Str(text) => Ok(text.to_string_lossy()),
        empty if !py::truthy(empty) => Err(Error::Value("only local DevTools endpoints are allowed".into())),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'decode'",
            other.type_name()
        ))),
    }
}

/// A call's answer: `raise RuntimeError(f"{method}: {msg['error']}")` when it holds an error, else
/// `msg.get("result", {})`, each read as Python reads it.
pub(crate) fn reply_of(method: &str, msg: &Value) -> Result<Value> {
    if py::in_of("error", msg)? {
        let error = py::subscript(msg, &json!("error"))?;
        return Err(Error::Runtime(format!("{method}: {}", py::str(&error))));
    }
    Ok(py::get_of(msg, "result")?
        .cloned()
        .unwrap_or_else(|| Value::Map(Map::new())))
}

/// The value of a `Runtime.evaluate` reply (None when it has none); [`Error::Runtime`] when the page threw. A
/// reply of another shape ends with Python's error for it.
pub fn evaluate_reply(reply: Value) -> Result<Value> {
    if py::in_of("exceptionDetails", &reply)? {
        let details = py::subscript(&reply, &json!("exceptionDetails"))?;
        let text = py::str_of(py::get_of(&details, "text")?);
        let exception = py::get_of(&details, "exception")?.cloned().unwrap_or_else(|| json!({}));
        let description = py::get_of(&exception, "description")?.map(py::str).unwrap_or_default();
        return Err(Error::Runtime(format!("the page threw: {text} {description}")));
    }
    let result = py::get_of(&reply, "result")?.cloned().unwrap_or_else(|| json!({}));
    Ok(py::get_of(&result, "value")?.cloned().unwrap_or(Value::Null))
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    find(hay, needle).is_some()
}

/// A DevTools connection whose messages are read on a thread of their own, so the events that come while a call
/// waits are kept (`thoron-qa-adblock-lists adblock-breakage` reads its tab this way).
pub struct Pump {
    ws: WebSocket,
    inbox: Receiver<Option<Value>>,
    /// The events read so far, in order.
    pub events: Vec<Value>,
    /// `self.replies`, a dict by the message's id: kept as pairs, an id found by Python's ==.
    replies: Vec<(Value, Value)>,
    closed: bool,
}

impl Pump {
    /// Collects messages for up to `seconds`; false once the connection has closed. A message is sorted as
    /// Python sorted it (`"id" in msg`, then `self.replies[msg["id"]] = msg`), with Python's error for one of
    /// another shape.
    pub fn pump(&mut self, seconds: f64) -> Result<bool> {
        if self.closed {
            return Ok(false);
        }
        let end = py::monotonic() + seconds;
        loop {
            let left = end - py::monotonic();
            if left <= 0.0 {
                return Ok(true);
            }
            match self.inbox.recv_timeout(Duration::from_secs_f64(left)) {
                Err(RecvTimeoutError::Timeout) => return Ok(true),
                Err(RecvTimeoutError::Disconnected) | Ok(None) => {
                    self.closed = true;
                    return Ok(false);
                }
                Ok(Some(msg)) => self.sort(msg)?,
            }
        }
    }

    /// Waits up to `seconds` for the next message, then takes every message already there without waiting
    /// more; false once the connection has closed. Messages are sorted as in [`Pump::pump`].
    pub fn pump_some(&mut self, seconds: f64) -> Result<bool> {
        if self.closed {
            return Ok(false);
        }
        let mut wait = Duration::from_secs_f64(seconds.max(0.0));
        loop {
            match self.inbox.recv_timeout(wait) {
                Err(RecvTimeoutError::Timeout) => return Ok(true),
                Err(RecvTimeoutError::Disconnected) | Ok(None) => {
                    self.closed = true;
                    return Ok(false);
                }
                Ok(Some(msg)) => self.sort(msg)?,
            }
            wait = Duration::ZERO;
        }
    }

    fn sort(&mut self, msg: Value) -> Result<()> {
        if py::in_of("id", &msg)? {
            let id = py::subscript(&msg, &json!("id"))?;
            py::hashable(&id)?;
            match self.replies.iter_mut().find(|(k, _)| py::eq(k, &id)) {
                Some(slot) => slot.1 = msg,
                None => self.replies.push((id, msg)),
            }
        } else {
            self.events.push(msg);
        }
        Ok(())
    }

    /// A call that waits up to `timeout` seconds for its answer: [`Error::Runtime`] ("no answer") after them or
    /// when the connection closed.
    pub fn call(&mut self, method: &str, params: Value, timeout: f64) -> Result<Value> {
        let text = self.ws.message(method, params);
        let id = self.ws.next_id;
        self.ws.send(&text)?;
        let end = py::monotonic() + timeout;
        let mid = json!(id);
        loop {
            if let Some(at) = self.replies.iter().position(|(k, _)| py::eq(k, &mid)) {
                let (_, msg) = self.replies.remove(at);
                return reply_of(method, &msg);
            }
            if py::monotonic() > end || !self.pump_some(0.2)? {
                return Err(Error::Runtime(format!("{method}: no answer")));
            }
        }
    }

    /// Closes the connection (the reading thread ends with it).
    pub fn close(self) {
        self.ws.close();
    }
}

/// The page's text and picture.
pub struct Inspected {
    /// The page's text as the page gave it (`.get("value", "")`: a text from a real page).
    pub text: Value,
    /// The PNG; empty when the screenshot took too long.
    pub png: Vec<u8>,
}

/// `inspect()`: `page` opened in a headless browser on a throwaway profile in `work`, read after `settle`
/// seconds: its text (shadow DOM included) and a PNG of it.
pub fn inspect(
    browser: &Path,
    work: &Path,
    page: &str,
    settle: f64,
    width: u32,
    height: u32,
    start_wait: f64,
) -> Result<Inspected> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("cdp-", work)?;
    let urls = ["about:blank".to_string(), format!("--window-size={width},{height}")];
    let mut proc = bench::launch(browser, &profile, &urls, true)?;
    let result = (|| {
        let port_file = profile.join("DevToolsActivePort");
        let end = py::monotonic() + start_wait;
        while py::monotonic() < end && !port_file_ready(&port_file) {
            py::sleep(0.2);
        }
        let text = files::read_text(&port_file)?;
        let first = py::splitlines(&text).first().copied().unwrap_or("");
        let port = py::int(first).ok_or_else(|| {
            Error::Value(format!(
                "invalid literal for int() with base 10: {}",
                thoron_common::python::repr(first)
            ))
        })?;
        let target = http::put_json(&format!("http://127.0.0.1:{port}/json/new?{page}"), 10.0)?;
        py::sleep(settle);
        let mut ws = WebSocket::of_target(&target, 30.0)?;
        let read = (|| {
            let reply = ws.call(
                "Runtime.evaluate",
                json!({"expression": TEXT_JS, "returnByValue": true}),
            )?;
            // `ws.call(...)["result"].get("value", "")`
            let result = py::index_of(&reply, "result")?;
            let text = py::get_of(result, "value")?.cloned().unwrap_or_else(|| json!(""));
            // the picture is for a person to look at; on a busy machine it can take too long, and the text,
            // which the checks read, is not lost for that
            let png = match ws.call("Page.captureScreenshot", json!({"format": "png"})) {
                Ok(shot) => {
                    let data = shot.get("data").map(py::str).ok_or_else(|| Error::key("data"))?;
                    base64::engine::general_purpose::STANDARD
                        .decode(data.as_bytes())
                        .map_err(|e| Error::Value(e.to_string()))?
                }
                Err(e) if e.is_os() => Vec::new(),
                Err(e) => return Err(e),
            };
            Ok(Inspected { text, png })
        })();
        ws.close();
        read
    })();
    bench::stop(&mut proc, &profile);
    result
}

fn port_file_ready(path: &Path) -> bool {
    path.is_file()
        && files::read_text(path)
            .map(|t| !py::strip(&t).is_empty())
            .unwrap_or(false)
}

/// The command line of `thoron-qa cdp`.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub page: String,
    pub png: PathBuf,
    pub text: Option<PathBuf>,
    pub start_wait: f64,
    pub settle: f64,
}

/// What `thoron-qa cdp` does with its arguments: the page's text printed (and written to `text`), its picture
/// written to `png`. The exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let (page, png, text) = (a.page.as_str(), &a.png, a.text.as_deref());
    if !page.starts_with("chrome://") && !page.starts_with("about:") {
        let _ = writeln!(err, "cdp: only chrome:// and about: pages are checked");
        return 2;
    }
    let result = match inspect(&a.browser, &a.work, page, a.settle, 1280, 1600, a.start_wait) {
        Ok(result) => result,
        Err(e) => {
            let _ = writeln!(err, "{}", e.line());
            return 1;
        }
    };
    if !result.png.is_empty() {
        if let Err(e) = std::fs::write(png, &result.png) {
            let _ = writeln!(err, "OSError: {}", crate::error::os_text(&e));
            return 1;
        }
    } else {
        let _ = writeln!(err, "cdp: no picture (the screenshot took too long)");
    }
    // `a.text.write_text(result["text"])` needs a text (TypeError "data must be str, not int"); print shows any
    if let Some(path) = text {
        let Value::Str(page_text) = &result.text else {
            let _ = writeln!(err, "TypeError: data must be str, not {}", result.text.type_name());
            return 1;
        };
        if let Err(e) = files::write_text(path, &page_text.to_string_lossy()) {
            let _ = writeln!(err, "OSError: {}", crate::error::os_text(&e));
            return 1;
        }
    }
    let _ = writeln!(out, "{}", py::str(&result.text));
    0
}
