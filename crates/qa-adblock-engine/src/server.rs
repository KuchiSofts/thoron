// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks' local web server, in the manner of `http.server.ThreadingHTTPServer` with a
//! `BaseHTTPRequestHandler`: 127.0.0.1 and a free port, a thread a connection, and the protocol the handler
//! names. With HTTP/1.0 each connection answers one request; with HTTP/1.1 it stays open for the next one, as
//! Python's does (several checks need that: Chromium reads early hints over HTTP/1.1 only, among others).
//! thoron-qa's server speaks HTTP/1.0 alone, so the checks of this crate use this one.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

pub use thoron_qa::http::Request;
use thoron_qa::http::{http_date, reason};

/// The protocol a handler answers with (`protocol_version`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Protocol {
    Http10,
    Http11,
}

impl Protocol {
    fn text(self) -> &'static str {
        match self {
            Protocol::Http10 => "HTTP/1.0",
            Protocol::Http11 => "HTTP/1.1",
        }
    }
}

/// The reason Python gives a status (3.12's `http.HTTPStatus`), for the ones thoron-qa does not name.
pub fn phrase(status: u16) -> &'static str {
    match status {
        413 => "Request Entity Too Large",
        414 => "Request-URI Too Long",
        431 => "Request Header Fields Too Large",
        505 => "HTTP Version Not Supported",
        other => reason(other),
    }
}

/// The long text Python's error page gives a status.
fn explanation(status: u16) -> &'static str {
    match status {
        400 => "Bad request syntax or unsupported method",
        414 => "URI is too long",
        501 => "Server does not support this operation",
        505 => "Cannot fulfill request",
        _ => "???",
    }
}

/// The longest body read before the handler is called; a longer one is left unread and the connection closed
/// after the answer (every handler of the checks refuses one over 64 KiB anyway).
const BODY_LIMIT: usize = 1 << 20;

/// The answer a handler writes, the way `BaseHTTPRequestHandler` writes one: `send_response`, `send_header`,
/// `end_headers`, then the body with `write`.
pub struct Reply<'a> {
    stream: &'a TcpStream,
    input: &'a mut BufReader<TcpStream>,
    head: Vec<u8>,
    protocol: Protocol,
    request_version: String,
    method: String,
    /// `close_connection`: whether this answer is the connection's last.
    pub close_connection: bool,
}

impl Reply<'_> {
    /// `send_response(status)`: the status line, then the server's name and the date.
    pub fn send_response(&mut self, status: u16) {
        self.send_response_message(status, None);
    }

    /// `send_response(status, message)`.
    pub fn send_response_message(&mut self, status: u16, message: Option<&str>) {
        self.send_response_only(status, message);
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
    }

    /// `send_response_only(status, message)`: the status line alone.
    pub fn send_response_only(&mut self, status: u16, message: Option<&str>) {
        if self.request_version != "HTTP/0.9" {
            let message = message.unwrap_or(phrase(status));
            let line = format!("{} {status} {message}\r\n", self.protocol.text());
            self.head.extend_from_slice(line.as_bytes());
        }
    }

    /// `send_header(name, value)`; "Connection: close" makes this answer the last.
    pub fn send_header(&mut self, name: &str, value: &str) {
        if self.request_version != "HTTP/0.9" {
            self.head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        if name.eq_ignore_ascii_case("connection") {
            if value.eq_ignore_ascii_case("close") {
                self.close_connection = true;
            } else if value.eq_ignore_ascii_case("keep-alive") {
                self.close_connection = false;
            }
        }
    }

    /// `end_headers()`: the headers so far, and the empty line after them, sent.
    pub fn end_headers(&mut self) -> io::Result<()> {
        if self.request_version != "HTTP/0.9" {
            self.head.extend_from_slice(b"\r\n");
        }
        let head = std::mem::take(&mut self.head);
        let mut stream = self.stream;
        stream.write_all(&head)?;
        stream.flush()
    }

    /// `wfile.write(bytes)`: written as it is, at once.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut stream = self.stream;
        stream.write_all(bytes)
    }

    /// `wfile.flush()`.
    pub fn flush(&mut self) -> io::Result<()> {
        let mut stream = self.stream;
        stream.flush()
    }

    /// A whole answer: the status, the headers as given (in their order), then the body.
    pub fn send(&mut self, status: u16, headers: &[(&str, &str)], body: &[u8]) -> io::Result<()> {
        self.send_response(status);
        for (name, value) in headers {
            self.send_header(name, value);
        }
        self.end_headers()?;
        self.write(body)
    }

    /// `send_error(status, message)`: Python's own small HTML page for the error; the connection closes after it.
    pub fn send_error(&mut self, status: u16, message: Option<&str>) -> io::Result<()> {
        let message = message.unwrap_or(phrase(status)).to_string();
        let body = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
             <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
             <p>Error code: {status}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: {status} - \
             {}.</p>\n    </body>\n</html>\n",
            escape(&message),
            escape(explanation(status))
        );
        self.send_response_message(status, Some(&message));
        self.send_header("Connection", "close");
        let with_body = status >= 200 && !matches!(status, 204 | 205 | 304);
        if with_body {
            self.send_header("Content-Type", "text/html;charset=utf-8");
            self.send_header("Content-Length", &body.len().to_string());
        }
        self.end_headers()?;
        if with_body && self.method != "HEAD" {
            self.write(body.as_bytes())?;
        }
        Ok(())
    }

    /// Reads what the other end still sends until it closes the connection, for at most `timeout` seconds
    /// between two bytes (`connection.settimeout(timeout)`, then `rfile.read(1)` until it gives nothing).
    pub fn drain(&mut self, timeout: f64) {
        let _ = self.stream.set_read_timeout(Some(Duration::from_secs_f64(timeout)));
        let mut byte = [0u8; 1];
        while matches!(self.input.read(&mut byte), Ok(1)) {}
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

type Handler = dyn Fn(&Request, &mut Reply) + Send + Sync;

/// A local web server: 127.0.0.1, a free port, a thread a connection; stopped when dropped.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serving from now on: `handler` answers each request whose method is one of `methods` (a handler's
    /// `do_GET`, `do_POST`); any other method gets Python's 501.
    pub fn start(
        protocol: Protocol,
        methods: &'static [&'static str],
        handler: impl Fn(&Request, &mut Reply) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let stopping = stop.clone();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let handler = handler.clone();
                std::thread::spawn(move || serve(stream, protocol, methods, &*handler));
            }
        });
        Ok(Server {
            port,
            stop,
            thread: Some(thread),
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `shutdown()` and `server_close()`: no new connection is taken; ones being answered go on.
    pub fn shutdown(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.stop.store(true, Ordering::SeqCst);
            // the listener waits in accept(): a connection of our own wakes it
            let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), Duration::from_secs(5));
            let _ = thread.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A line as Python's `readline(limit)` gives it: up to and with its "\n", or `limit` bytes.
fn read_line(reader: &mut BufReader<TcpStream>, limit: usize) -> Vec<u8> {
    let mut line = Vec::new();
    while let Ok(available) = reader.fill_buf() {
        if available.is_empty() {
            break;
        }
        let room = limit - line.len();
        let take = available.iter().take(room).position(|b| *b == b'\n');
        let n = match take {
            Some(i) => i + 1,
            None => available.len().min(room),
        };
        line.extend_from_slice(&available[..n]);
        reader.consume(n);
        if take.is_some() || line.len() >= limit {
            break;
        }
    }
    line
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

/// A request's version: (major, minor), or None for one Python refuses.
fn version_number(version: &str) -> Option<(u32, u32)> {
    let number = version.strip_prefix("HTTP/")?;
    let (major, minor) = number.split_once('.')?;
    let part = |p: &str| -> Option<u32> {
        if p.is_empty() || p.len() > 10 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    if minor.contains('.') {
        return None;
    }
    Some((part(major)?, part(minor)?))
}

fn serve(stream: TcpStream, protocol: Protocol, methods: &[&str], handler: &Handler) {
    let Ok(client) = stream.peer_addr() else { return };
    let Ok(read_side) = stream.try_clone() else { return };
    let mut input = BufReader::new(read_side);
    loop {
        let close = serve_one(&stream, &mut input, client, protocol, methods, handler);
        if close {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Write);
}

/// `handle_one_request()`: whether the connection ends after it.
fn serve_one(
    stream: &TcpStream,
    input: &mut BufReader<TcpStream>,
    client: SocketAddr,
    protocol: Protocol,
    methods: &[&str],
    handler: &Handler,
) -> bool {
    let raw = read_line(input, 65537);
    let mut reply = Reply {
        stream,
        input,
        head: Vec::new(),
        protocol,
        request_version: "HTTP/0.9".into(),
        method: String::new(),
        close_connection: true,
    };
    if raw.len() > 65536 {
        let _ = reply.send_error(414, None);
        return true;
    }
    if raw.is_empty() {
        return true;
    }
    let line = latin1(&raw);
    let request_line = line.trim_end_matches(['\r', '\n']).to_string();
    let words: Vec<&str> = request_line.split_whitespace().collect();
    if words.is_empty() {
        return true;
    }
    if words.len() >= 3 {
        let version = words[words.len() - 1];
        let Some(number) = version_number(version) else {
            let text = format!("Bad request version ({})", thoron_common::python::repr(version));
            let _ = reply.send_error(400, Some(&text));
            return true;
        };
        if number >= (1, 1) && protocol == Protocol::Http11 {
            reply.close_connection = false;
        }
        if number >= (2, 0) {
            let text = format!("Invalid HTTP version ({}.{})", number.0, number.1);
            let _ = reply.send_error(505, Some(&text));
            return true;
        }
        reply.request_version = version.to_string();
    }
    if !(2..=3).contains(&words.len()) {
        let text = format!("Bad request syntax ({})", thoron_common::python::repr(&request_line));
        let _ = reply.send_error(400, Some(&text));
        return true;
    }
    let method = words[0].to_string();
    let mut path = words[1].to_string();
    if words.len() == 2 {
        reply.close_connection = true;
        if method != "GET" {
            let text = format!("Bad HTTP/0.9 request type ({})", thoron_common::python::repr(&method));
            let _ = reply.send_error(400, Some(&text));
            return true;
        }
    }
    if path.starts_with("//") {
        path = format!("/{}", path.trim_start_matches('/'));
    }
    reply.method = method.clone();
    // the headers, as http.client.parse_headers reads them (a line that starts with white space goes on the one
    // before it)
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let raw = read_line(reply.input, 65537);
        if raw.len() > 65536 {
            let _ = reply.send_error(431, Some("Line too long"));
            return true;
        }
        if raw.is_empty() || raw == b"\r\n" || raw == b"\n" {
            break;
        }
        let text = latin1(&raw);
        let text = text.trim_end_matches(['\r', '\n']);
        if text.starts_with([' ', '\t']) {
            if let Some(last) = headers.last_mut() {
                last.1.push_str(text);
            }
            continue;
        }
        if let Some((name, value)) = text.split_once(':') {
            headers.push((name.to_string(), value.trim_start_matches([' ', '\t']).to_string()));
        }
    }
    let header = |name: &str| -> Option<&str> {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let connection = header("Connection").unwrap_or("").to_ascii_lowercase();
    if connection == "close" {
        reply.close_connection = true;
    } else if connection == "keep-alive" && protocol == Protocol::Http11 {
        reply.close_connection = false;
    }
    let expect = header("Expect").unwrap_or("").to_ascii_lowercase();
    if expect == "100-continue" && protocol == Protocol::Http11 && reply.request_version.as_str() >= "HTTP/1.1" {
        reply.send_response_only(100, None);
        if reply.end_headers().is_err() {
            return true;
        }
    }
    if !methods.contains(&method.as_str()) {
        let text = format!("Unsupported method ({})", thoron_common::python::repr(&method));
        let _ = reply.send_error(501, Some(&text));
        return true;
    }
    let length = header("Content-Length")
        .and_then(thoron_qa::py::int)
        .unwrap_or(0)
        .max(0) as usize;
    let mut body = Vec::new();
    if length <= BODY_LIMIT {
        body = vec![0u8; length];
        if reply.input.read_exact(&mut body).is_err() {
            body.clear();
        }
    } else {
        // left unread: nothing more can be read from this connection
        reply.close_connection = true;
    }
    let version = reply.request_version.clone();
    let request = Request {
        method,
        path,
        version,
        headers,
        body,
        client,
    };
    handler(&request, &mut reply);
    let _ = reply.flush();
    reply.close_connection
}
