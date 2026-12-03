// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A local HTTP server as Python's `http.server.ThreadingHTTPServer` with a `BaseHTTPRequestHandler`: 127.0.0.1
//! and a free port, a thread a connection, and the handler's `protocol_version`: "HTTP/1.1" keeps a connection
//! for the next request (as the checks' servers with `protocol_version = "HTTP/1.1"` do), "HTTP/1.0" answers one
//! request a connection. Requests are read as `parse_request()` reads them (a request line, headers, nothing
//! more: a handler reads a body itself), and answers written as `send_response()`, `send_header()`,
//! `end_headers()` and `wfile.write()` write them.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use thoron_qa::http::{http_date, reason};

/// The request line's parts and the headers.
#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// The path with its query, as the request line has it.
    pub path: String,
    pub version: String,
    pub headers: Vec<(String, String)>,
}

impl Request {
    /// `self.headers.get(name)`: the first header of that name (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

struct Conn {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    head: Vec<u8>,
    close: bool,
    protocol: &'static str,
    version: String,
}

/// What a handler answers with.
pub struct Reply<'a> {
    conn: &'a mut Conn,
}

impl Reply<'_> {
    /// `send_response(code)`: the status line, the server's name and the date.
    pub fn send_response(&mut self, code: u16) {
        self.status_line(code, reason(code));
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
    }

    fn status_line(&mut self, code: u16, message: &str) {
        if self.conn.version != "HTTP/0.9" {
            let line = format!("{} {code} {message}\r\n", self.conn.protocol);
            self.conn.head.extend_from_slice(line.as_bytes());
        }
    }

    /// `send_header(name, value)`; a "Connection" header decides whether the connection is kept.
    pub fn send_header(&mut self, name: &str, value: &str) {
        if self.conn.version != "HTTP/0.9" {
            self.conn
                .head
                .extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        if name.eq_ignore_ascii_case("connection") {
            if value.eq_ignore_ascii_case("close") {
                self.conn.close = true;
            } else if value.eq_ignore_ascii_case("keep-alive") {
                self.conn.close = false;
            }
        }
    }

    /// `end_headers()`: the headers so far, and the empty line after them, sent.
    pub fn end_headers(&mut self) -> io::Result<()> {
        if self.conn.version != "HTTP/0.9" {
            self.conn.head.extend_from_slice(b"\r\n");
        }
        let head = std::mem::take(&mut self.conn.head);
        self.conn.writer.write_all(&head)?;
        self.conn.writer.flush()
    }

    /// `wfile.write(bytes)`.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.conn.writer.write_all(bytes)
    }

    /// `rfile.read(n)`: up to `n` bytes of the request's body (fewer when the client stops sending).
    pub fn read_body(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut body = Vec::with_capacity(n.min(1 << 20));
        (&mut self.conn.reader).take(n as u64).read_to_end(&mut body)?;
        Ok(body)
    }

    /// The handler gave up (it raised, in Python): the connection is closed after it, without more.
    pub fn abort(&mut self) {
        self.conn.close = true;
        self.conn.head.clear();
    }

    /// `send_error(code, message)`: Python's own small HTML page, and the connection closed after it.
    pub fn send_error(&mut self, code: u16, message: Option<&str>) {
        let (short, long) = explain(code);
        let message = message.unwrap_or(short);
        self.status_line(code, message);
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
        self.send_header("Connection", "close");
        let with_body = code >= 200 && !matches!(code, 204 | 205 | 304);
        let body = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
             <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
             <p>Error code: {code}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: {code} - \
             {}.</p>\n    </body>\n</html>\n",
            escape(message),
            escape(long)
        );
        if with_body {
            self.send_header("Content-Type", "text/html;charset=utf-8");
            self.send_header("Content-Length", &body.len().to_string());
        }
        if self.end_headers().is_ok() && with_body {
            let _ = self.write(body.as_bytes());
        }
    }
}

/// Python's short and long texts of the errors the server itself sends.
fn explain(code: u16) -> (&'static str, &'static str) {
    match code {
        400 => ("Bad Request", "Bad request syntax or unsupported method"),
        404 => ("Not Found", "Nothing matches the given URI"),
        414 => ("Request-URI Too Long", "URI is too long"),
        431 => (
            "Request Header Fields Too Large",
            "The server refused this request because the request header fields are too large",
        ),
        501 => ("Not Implemented", "Server does not support this operation"),
        505 => ("HTTP Version Not Supported", "Cannot fulfill request"),
        _ => ("???", "???"),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

type Handler = dyn Fn(&Request, &mut Reply) + Send + Sync;

/// A local HTTP server; stopped when dropped.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serving from now on on 127.0.0.1 and a free port. `protocol` is "HTTP/1.1" or "HTTP/1.0"; `methods` are the
    /// ones the handler has (`do_GET`, `do_POST`: others are answered 501); `handler` answers each request.
    pub fn start(
        protocol: &'static str,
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

    /// `shutdown()` and `server_close()`: no new connection is taken; ones being served go on (daemon threads).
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

/// `handle()`: one request, then more while the connection is kept.
fn serve(stream: TcpStream, protocol: &'static str, methods: &[&str], handler: &Handler) {
    let Ok(writer) = stream.try_clone() else { return };
    let mut conn = Conn {
        reader: BufReader::new(stream),
        writer,
        head: Vec::new(),
        close: true,
        protocol,
        version: String::new(),
    };
    loop {
        handle_one(&mut conn, methods, handler);
        let _ = conn.writer.flush();
        if conn.close {
            break;
        }
    }
    let _ = conn.writer.shutdown(Shutdown::Write);
}

/// A line of at most `limit` bytes, its end included; empty at the end of the stream.
fn read_line(reader: &mut BufReader<TcpStream>, limit: u64) -> Vec<u8> {
    let mut line = Vec::new();
    if (&mut *reader).take(limit).read_until(b'\n', &mut line).is_err() {
        line.clear();
    }
    line
}

/// `handle_one_request()`.
fn handle_one(conn: &mut Conn, methods: &[&str], handler: &Handler) {
    conn.head.clear();
    let raw = read_line(&mut conn.reader, 65537);
    if raw.len() > 65536 {
        conn.version = String::new();
        Reply { conn }.send_error(414, None);
        return;
    }
    if raw.is_empty() {
        conn.close = true;
        return;
    }
    let Some(request) = parse_request(conn, &raw) else {
        return;
    };
    if !methods.contains(&request.method.as_str()) {
        let message = format!("Unsupported method ({})", thoron_common::python::repr(&request.method));
        Reply { conn }.send_error(501, Some(&message));
        return;
    }
    handler(&request, &mut Reply { conn });
}

/// `parse_request()`: the request, or None when an error was answered (or the line was empty).
fn parse_request(conn: &mut Conn, raw: &[u8]) -> Option<Request> {
    conn.version = "HTTP/0.9".into();
    conn.close = true;
    // iso-8859-1, as Python reads the request line
    let line: String = raw.iter().map(|b| *b as char).collect();
    let line = line.trim_end_matches(['\r', '\n']).to_string();
    let words: Vec<&str> = line.split(thoron_qa::py::is_space).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    if words.len() >= 3 {
        let version = words[words.len() - 1];
        let number = version.strip_prefix("HTTP/").and_then(|base| {
            let parts: Vec<&str> = base.split('.').collect();
            let digits = |p: &&str| !p.is_empty() && p.len() <= 10 && p.bytes().all(|b| b.is_ascii_digit());
            (parts.len() == 2 && parts.iter().all(digits)).then(|| {
                (
                    parts[0].parse::<u64>().unwrap_or(0),
                    parts[1].parse::<u64>().unwrap_or(0),
                )
            })
        });
        let Some(number) = number else {
            let message = format!("Bad request version ({})", thoron_common::python::repr(version));
            Reply { conn }.send_error(400, Some(&message));
            return None;
        };
        if number >= (1, 1) && conn.protocol >= "HTTP/1.1" {
            conn.close = false;
        }
        if number >= (2, 0) {
            let base = &version["HTTP/".len()..];
            Reply { conn }.send_error(505, Some(&format!("Invalid HTTP version ({base})")));
            return None;
        }
        conn.version = version.to_string();
    }
    if !(2..=3).contains(&words.len()) {
        let message = format!("Bad request syntax ({})", thoron_common::python::repr(&line));
        Reply { conn }.send_error(400, Some(&message));
        return None;
    }
    let (method, mut path) = (words[0].to_string(), words[1].to_string());
    if words.len() == 2 {
        conn.close = true;
        if method != "GET" {
            let message = format!("Bad HTTP/0.9 request type ({})", thoron_common::python::repr(&method));
            Reply { conn }.send_error(400, Some(&message));
            return None;
        }
    }
    if path.starts_with("//") {
        path = format!("/{}", path.trim_start_matches('/'));
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let raw = read_line(&mut conn.reader, 65537);
        if raw.len() > 65536 {
            Reply { conn }.send_error(431, Some("Line too long"));
            return None;
        }
        let text: String = raw.iter().map(|b| *b as char).collect();
        if text.is_empty() || text == "\r\n" || text == "\n" {
            break;
        }
        if headers.len() >= 100 {
            Reply { conn }.send_error(431, Some("Too many headers"));
            return None;
        }
        let text = text.trim_end_matches(['\r', '\n']);
        if text.starts_with([' ', '\t']) {
            // a folded line goes on the header before it
            if let Some(last) = headers.last_mut() {
                last.1.push(' ');
                last.1.push_str(text.trim_start());
            }
            continue;
        }
        if let Some((name, value)) = text.split_once(':') {
            headers.push((name.to_string(), value.trim_start_matches([' ', '\t']).to_string()));
        }
    }
    let request = Request {
        method,
        path,
        version: conn.version.clone(),
        headers,
    };
    let connection = request.header("Connection").unwrap_or("").to_ascii_lowercase();
    if connection == "close" {
        conn.close = true;
    } else if connection == "keep-alive" && conn.protocol >= "HTTP/1.1" {
        conn.close = false;
    }
    let expect = request.header("Expect").unwrap_or("").to_ascii_lowercase();
    if expect == "100-continue" && conn.protocol >= "HTTP/1.1" && conn.version.as_str() >= "HTTP/1.1" {
        let mut reply = Reply { conn };
        reply.status_line(100, reason(100));
        if reply.end_headers().is_err() {
            return None;
        }
    }
    Some(request)
}

/// `urllib.parse.urlsplit(path)`: the path and the query of a request's target.
pub fn split_target(target: &str) -> (&str, &str) {
    let target = target.split('#').next().unwrap_or("");
    target.split_once('?').unwrap_or((target, ""))
}

/// `urllib.parse.unquote_plus`: `+` a space, %XX decoded as UTF-8 (what is no UTF-8 replaced).
pub fn unquote_plus(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                let hex = |d: u8| (d as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
                i += 3;
                continue;
            }
            other => out.push(other),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `urllib.parse.parse_qs(query).get(name)`: every value of `name`, in order (empty values left out).
pub fn query_values(query: &str, name: &str) -> Vec<String> {
    query
        .split('&')
        .filter_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (!value.is_empty() && unquote_plus(key) == name).then(|| unquote_plus(value))
        })
        .collect()
}
