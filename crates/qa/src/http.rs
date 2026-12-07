// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! HTTP on this machine only, as the Python checks use it: a client in the manner of `urllib.request.urlopen`
//! (GET or PUT to the browser's DevTools endpoint or a test page, the body read whole, an error for a status of
//! 400 and up), and a server in the manner of `http.server.ThreadingHTTPServer` with a `BaseHTTPRequestHandler`
//! of Python 3.12 (127.0.0.1 and a free port, a thread a connection, HTTP/1.0 answers that close the connection,
//! or HTTP/1.1 ones that keep it open as a handler with `protocol_version = "HTTP/1.1"` does). Requests are read
//! as `parse_request()` reads them (the 65536-byte line limits, the version checks, HTTP/0.9, the headers as
//! `http.client.parse_headers` reads them, "Expect: 100-continue"), and answers written as `send_response()`,
//! `send_header()`, `end_headers()`, `send_error()` and `wfile.write()` write them. What the handler raised (and
//! what the server's own reading and writing raised) ends the connection and is reported on stderr as
//! socketserver's `handle_error` reports it, the exception's last line in place of its traceback.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use thoron_common::pyjson::Value;

use crate::error::{Error, Result};
use crate::py;

/// The parts of an `http://` address.
#[derive(Debug, PartialEq)]
pub struct Url {
    pub host: String,
    pub port: u16,
    /// The path with its query, as it goes into the request line.
    pub target: String,
}

/// An `http://host[:port]/path?query` address taken apart; [`Error::Value`] for anything else.
pub fn parse_url(url: &str) -> Result<Url> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| Error::Value(format!("unknown url type: {}", thoron_common::python::repr(url))))?;
    let (authority, target) = match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => (&rest[..i], rest[i..].to_string()),
        Some(i) => (&rest[..i], format!("/{}", &rest[i..])),
        None => (rest, "/".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() => {
            let port = port
                .parse()
                .map_err(|_| Error::Value(format!("nonnumeric port: '{port}'")))?;
            (host, port)
        }
        Some((host, _)) => (host, 80),
        None => (authority, 80),
    };
    if host.is_empty() {
        return Err(Error::Value("no host given".into()));
    }
    Ok(Url {
        host: host.to_string(),
        port,
        target,
    })
}

fn connect(host: &str, port: u16, timeout: Duration) -> Result<TcpStream> {
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => {
                stream.set_read_timeout(Some(timeout))?;
                stream.set_write_timeout(Some(timeout))?;
                return Ok(stream);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last
        .map(Error::from)
        .unwrap_or_else(|| Error::Os(format!("no address for {host}"))))
}

/// An answer: its status, its headers in order, and its body.
#[derive(Debug)]
pub struct Reply {
    pub status: u16,
    pub reason: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    /// The first header of that name (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// `urllib.request.urlopen(Request(url, data=body, method=method), timeout=timeout)`: the answer, whatever its
/// status.
pub fn fetch(method: &str, url: &str, body: Option<&[u8]>, headers: &[(&str, &str)], timeout: f64) -> Result<Reply> {
    let url_parts = parse_url(url)?;
    let timeout = Duration::from_secs_f64(timeout.max(0.001));
    // urllib makes an OSError while connecting or sending a URLError: "<urlopen error ...>"
    let urlopen_error = |e: Error| match e {
        Error::Os(t) | Error::Connection(t) | Error::Timeout(t) => Error::Os(format!("<urlopen error {t}>")),
        other => other,
    };
    let mut stream = connect(&url_parts.host, url_parts.port, timeout).map_err(urlopen_error)?;
    stream
        .write_all(&request_head(method, &url_parts, body, headers))
        .and_then(|()| stream.write_all(body.unwrap_or_default()))
        .map_err(|e| urlopen_error(e.into()))?;
    read_reply(stream)
}

/// What urllib sends before the body, in its order: the request line and Accept-Encoding (http.client's), a
/// Content-Length of 0 for a method that expects a body and has none (http.client's), then urllib's own headers
/// (with a body, its Content-Type unless the caller gives one, and its Content-Length; the host; the program's
/// name), the caller's, and Connection: close; every name title-cased. The program's name is "thoron-qa" where
/// Python's was its own ("Python-urllib/3.12").
fn request_head(method: &str, url_parts: &Url, body: Option<&[u8]>, headers: &[(&str, &str)]) -> Vec<u8> {
    let given = |name: &str| headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));
    let host = if url_parts.port == 80 {
        url_parts.host.clone()
    } else {
        format!("{}:{}", url_parts.host, url_parts.port)
    };
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nAccept-Encoding: identity\r\n",
        url_parts.target
    );
    match body {
        None if matches!(method, "POST" | "PUT" | "PATCH") && !given("content-length") => {
            head.push_str("Content-Length: 0\r\n");
        }
        None => {}
        Some(body) => {
            if !given("content-type") {
                head.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
            }
            if !given("content-length") {
                head.push_str(&format!("Content-Length: {}\r\n", body.len()));
            }
        }
    }
    head.push_str(&format!("Host: {host}\r\nUser-Agent: thoron-qa\r\n"));
    for (k, v) in headers {
        head.push_str(&format!("{}: {v}\r\n", title(k)));
    }
    head.push_str("Connection: close\r\n\r\n");
    head.into_bytes()
}

/// `str.title()` of a header name: each letter after one that is not a letter upper case, the others lower.
fn title(name: &str) -> String {
    let mut after_letter = false;
    name.chars()
        .map(|c| {
            let out = if after_letter {
                c.to_ascii_lowercase()
            } else {
                c.to_ascii_uppercase()
            };
            after_letter = c.is_ascii_alphabetic();
            out
        })
        .collect()
}

fn read_reply(stream: TcpStream) -> Result<Reply> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Err(Error::Connection(
                "Remote end closed connection without response".into(),
            ));
        }
        let status_line = line.trim_end().to_string();
        let mut parts = status_line.splitn(3, ' ');
        let version = parts.next().unwrap_or("");
        let status: u16 = parts
            .next()
            .and_then(|s| s.parse().ok())
            .filter(|_| version.starts_with("HTTP/"))
            .ok_or_else(|| Error::Os(format!("BadStatusLine: {status_line}")))?;
        let reason = parts.next().unwrap_or("").to_string();
        let mut headers = Vec::new();
        loop {
            line.clear();
            if reader.read_line(&mut line)? == 0 {
                break;
            }
            let text = line.trim_end_matches(['\r', '\n']);
            if text.is_empty() {
                break;
            }
            if let Some((k, v)) = text.split_once(':') {
                headers.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
        // an informational answer (103 Early Hints) comes before the real one
        if (100..200).contains(&status) {
            continue;
        }
        let mut reply = Reply {
            status,
            reason,
            headers,
            body: Vec::new(),
        };
        if reply
            .header("transfer-encoding")
            .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
        {
            reply.body = read_chunked(&mut reader)?;
        } else if let Some(length) = reply.header("content-length").and_then(|v| v.parse::<usize>().ok()) {
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            reply.body = body;
        } else {
            reader.read_to_end(&mut reply.body)?;
        }
        return Ok(reply);
    }
}

fn read_chunked(reader: &mut impl BufRead) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        reader.read_line(&mut line)?;
        let size = line.trim().split(';').next().unwrap_or("");
        let size = usize::from_str_radix(size, 16).map_err(|_| Error::Os("IncompleteRead".into()))?;
        if size == 0 {
            // the trailer, up to its empty line
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                    return Ok(body);
                }
            }
        }
        let start = body.len();
        body.resize(start + size, 0);
        reader.read_exact(&mut body[start..])?;
        line.clear();
        reader.read_line(&mut line)?;
    }
}

/// `urllib.request.urlopen(...).read()`: the body, and an error (an OSError, as urllib's HTTPError) for a status
/// of 400 and up.
pub fn open(method: &str, url: &str, timeout: f64) -> Result<Vec<u8>> {
    let reply = fetch(method, url, None, &[], timeout)?;
    if reply.status >= 400 {
        return Err(Error::Os(format!("HTTP Error {}: {}", reply.status, reply.reason)));
    }
    Ok(reply.body)
}

/// GET `url`: the body.
pub fn get(url: &str, timeout: f64) -> Result<Vec<u8>> {
    open("GET", url, timeout)
}

/// GET `url`: the body read as JSON.
pub fn get_json(url: &str, timeout: f64) -> Result<Value> {
    py::loads_bytes(&get(url, timeout)?)
}

/// PUT `url` (no body): the body of the answer read as JSON.
pub fn put_json(url: &str, timeout: f64) -> Result<Value> {
    py::loads_bytes(&open("PUT", url, timeout)?)
}

/// A request to [`Server`].
#[derive(Debug)]
pub struct Request {
    pub method: String,
    /// The path with its query, as the request line has it (a "//" at its start made one "/", as Python does).
    pub path: String,
    /// `request_version`: as the request line says, or "HTTP/0.9" for a request line of two words.
    pub version: String,
    /// The headers in their order, read as `http.client.parse_headers` reads them.
    pub headers: Vec<(String, String)>,
    /// The body by its Content-Length, when the server reads it for the handler ([`Handling::read_body`]).
    pub body: Vec<u8>,
    pub client: SocketAddr,
}

impl Request {
    /// The first header of that name (any case), as `self.headers.get(name)`.
    pub fn header(&self, name: &str) -> Option<&str> {
        header_of(&self.headers, name)
    }
}

fn header_of<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// The protocol a server answers in, as a handler's `protocol_version` sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    /// "HTTP/1.0" (Python's default): one request a connection.
    Http10,
    /// "HTTP/1.1": the connection stays open for the next request unless either side says "close".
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

/// How a server's handler is set up, as a `BaseHTTPRequestHandler` subclass sets itself up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Handling {
    /// `protocol_version`.
    pub protocol: Protocol,
    /// The methods the handler has a `do_<METHOD>` for: any other is answered 501 before the handler is called.
    /// None: every method reaches the handler.
    pub methods: Option<&'static [&'static str]>,
    /// The body (by its Content-Length, up to 1 MiB) read before the handler is called, into [`Request::body`].
    /// False leaves it to the handler, as a Python handler reads `rfile` itself ([`Responder::read_body`]).
    pub read_body: bool,
    /// `version_string()`, the Server header: [`SERVER`] for a `BaseHTTPRequestHandler`, [`SIMPLE_SERVER`] for a
    /// `SimpleHTTPRequestHandler`.
    pub server: &'static str,
    /// `log_message()` kept as Python has it (not silenced, as the checks' handlers silence it): each answer and
    /// each error written on the error stream ([`log_line`]).
    pub log: bool,
    /// The server's `handle_error()` silenced (overridden to do nothing): what a handler raised ends its connection
    /// without the report on stderr.
    pub quiet_errors: bool,
}

impl Default for Handling {
    fn default() -> Handling {
        Handling {
            protocol: Protocol::Http10,
            methods: None,
            read_body: true,
            server: SERVER,
            log: false,
            quiet_errors: false,
        }
    }
}

/// The longest body read for a handler; a longer one is left unread and the connection closed after the answer
/// (every handler of the checks refuses one over 64 KiB anyway).
const BODY_LIMIT: usize = 1 << 20;

/// `http.client._MAXLINE`: the longest request line or header line.
const MAX_LINE: usize = 65536;

/// `http.client._MAXHEADERS`: the most header lines, the empty one after them counted.
const MAX_HEADERS: usize = 100;

/// `version_string()` of a `BaseHTTPRequestHandler` (Python's own version is not named: the Rust is not Python).
pub const SERVER: &str = "BaseHTTP/0.6 thoron-qa";

/// `version_string()` of a `SimpleHTTPRequestHandler`.
pub const SIMPLE_SERVER: &str = "SimpleHTTP/0.6 thoron-qa";

/// The answer a handler writes, the way `BaseHTTPRequestHandler` writes one: `send_response`, `send_header`,
/// `end_headers`, then the body with `write`.
pub struct Responder {
    /// The connection: read through the buffer, written through `get_mut()`.
    input: BufReader<Box<dyn Conn>>,
    head: Vec<u8>,
    protocol: Protocol,
    /// `request_version`: an answer to an HTTP/0.9 request has no status line and no headers.
    version: String,
    /// `command`: the request's method, empty while it is not known (a HEAD gets no error page).
    method: String,
    /// `close_connection`: no other request is read on this connection after this one.
    close: bool,
    /// The handler raised, in Python: nothing more is sent, and the connection ends.
    failed: bool,
    /// `close_connection` as it was when a write failed, for [`Responder::caught`].
    close_at_failure: bool,
    /// What was raised, as the last line of its traceback, for `handle_error()` to report.
    raised: Option<String>,
    /// The Server header ([`Handling::server`]).
    server: &'static str,
    /// [`Handling::log`], the client's address and `requestline`, for the log lines.
    log: bool,
    client: Option<SocketAddr>,
    requestline: String,
}

/// The reason Python 3.12 gives each status (`BaseHTTPRequestHandler.responses`); "" for one it does not know.
pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        102 => "Processing",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        207 => "Multi-Status",
        208 => "Already Reported",
        226 => "IM Used",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        305 => "Use Proxy",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        407 => "Proxy Authentication Required",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Request Entity Too Large",
        414 => "Request-URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Requested Range Not Satisfiable",
        417 => "Expectation Failed",
        418 => "I'm a Teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Entity",
        423 => "Locked",
        424 => "Failed Dependency",
        425 => "Too Early",
        426 => "Upgrade Required",
        428 => "Precondition Required",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        506 => "Variant Also Negotiates",
        507 => "Insufficient Storage",
        508 => "Loop Detected",
        510 => "Not Extended",
        511 => "Network Authentication Required",
        _ => "",
    }
}

/// The longer explanation Python 3.12 gives each status (`BaseHTTPRequestHandler.responses`), on its error pages;
/// "" for a status without one or one it does not know.
pub fn explanation(status: u16) -> &'static str {
    match status {
        100 => "Request received, please continue",
        101 => "Switching to new protocol; obey Upgrade header",
        200 => "Request fulfilled, document follows",
        201 => "Document created, URL follows",
        202 => "Request accepted, processing continues off-line",
        203 => "Request fulfilled from cache",
        204 => "Request fulfilled, nothing follows",
        205 => "Clear input form for further input",
        206 => "Partial content follows",
        300 => "Object has several resources -- see URI list",
        301 | 308 => "Object moved permanently -- see URI list",
        302 | 307 => "Object moved temporarily -- see URI list",
        303 => "Object moved -- see Method and URL list",
        304 => "Document has not changed since given time",
        305 => "You must use proxy specified in Location to access this resource",
        400 => "Bad request syntax or unsupported method",
        401 => "No permission -- see authorization schemes",
        402 => "No payment -- see charging schemes",
        403 => "Request forbidden -- authorization will not help",
        404 => "Nothing matches the given URI",
        405 => "Specified method is invalid for this resource",
        406 => "URI not available in preferred format",
        407 => "You must authenticate with this proxy before proceeding",
        408 => "Request timed out; try again later",
        409 => "Request conflict",
        410 => "URI no longer exists and has been permanently removed",
        411 => "Client must specify Content-Length",
        412 => "Precondition in headers is false",
        413 => "Entity is too large",
        414 => "URI is too long",
        415 => "Entity body in unsupported format",
        416 => "Cannot satisfy request range",
        417 => "Expect condition could not be satisfied",
        418 => "Server refuses to brew coffee because it is a teapot.",
        421 => "Server is not able to produce a response",
        428 => "The origin server requires the request to be conditional",
        429 => "The user has sent too many requests in a given amount of time (\"rate limiting\")",
        431 => "The server is unwilling to process the request because its header fields are too large",
        451 => "The server is denying access to the resource as a consequence of a legal demand",
        500 => "Server got itself in trouble",
        501 => "Server does not support this operation",
        502 => "Invalid responses from another server/proxy",
        503 => "The server cannot process the request due to a high load",
        504 => "The gateway server did not receive a timely response",
        505 => "Cannot fulfill request",
        511 => "The client needs to authenticate to gain network access",
        _ => "",
    }
}

/// `email.utils.formatdate(usegmt=True)` of now: "Wed, 03 Dec 2026 10:00:00 GMT".
pub fn http_date(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    thoron_common::python::formatdate_gmt(secs)
}

fn given_up() -> io::Error {
    io::Error::other("the answer was given up")
}

impl Responder {
    /// `send_response(status)`: the status line, then the server's name and the date.
    pub fn send_response(&mut self, status: u16) {
        self.send_response_message(status, None);
    }

    /// `send_response(status, message)`: `message` (the status's own reason when None) in the status line.
    pub fn send_response_message(&mut self, status: u16, message: Option<&str>) {
        // log_request(code): '"<request line>" <code> -'
        self.log_message(&format!("\"{}\" {status} -", self.requestline));
        self.send_response_only(status, message);
        let server = self.server;
        self.send_header("Server", server);
        self.send_header("Date", &http_date(SystemTime::now()));
    }

    /// `send_response_only(status, message)`: the status line alone (an early "103 Early Hints", the "100
    /// Continue" before a body).
    pub fn send_response_only(&mut self, status: u16, message: Option<&str>) {
        if self.version != "HTTP/0.9" {
            let message = message.unwrap_or(reason(status));
            self.buffer(&format!("{} {status} {message}\r\n", self.protocol.text()));
        }
    }

    /// `send_header(name, value)`; a "Connection" header decides whether the connection stays open.
    pub fn send_header(&mut self, name: &str, value: &str) {
        if self.failed {
            return;
        }
        if self.version != "HTTP/0.9" {
            self.buffer(&format!("{name}: {value}\r\n"));
        }
        if name.eq_ignore_ascii_case("connection") {
            if value.eq_ignore_ascii_case("close") {
                self.close = true;
            } else if value.eq_ignore_ascii_case("keep-alive") {
                self.close = false;
            }
        }
    }

    /// A line of the head, encoded as Python encodes it (latin-1, strictly).
    fn buffer(&mut self, text: &str) {
        if self.failed {
            return;
        }
        match text
            .chars()
            .map(|c| u8::try_from(u32::from(c)).ok())
            .collect::<Option<Vec<u8>>>()
        {
            Some(bytes) => self.head.extend_from_slice(&bytes),
            // Python's UnicodeEncodeError: the handler ends there, and the connection with it
            None => self.abort(),
        }
    }

    /// `end_headers()`: the headers so far, and the empty line after them, sent.
    pub fn end_headers(&mut self) -> io::Result<()> {
        if self.failed {
            return Err(given_up());
        }
        if self.version != "HTTP/0.9" {
            self.head.extend_from_slice(b"\r\n");
            let head = std::mem::take(&mut self.head);
            if let Err(e) = self.input.get_mut().write_all(&head) {
                self.write_failed(&e);
                return Err(e);
            }
        }
        Ok(())
    }

    /// `wfile.write(bytes)`: written as it is, at once. What a failed write raises ends the answer and is
    /// reported as Python's server reports it, unless the handler catches it ([`Responder::caught`]).
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        if self.failed {
            return Err(given_up());
        }
        let written = self.input.get_mut().write_all(bytes);
        if let Err(e) = &written {
            self.write_failed(e);
        }
        written
    }

    /// A write to the connection failed: Python raised its OSError there.
    fn write_failed(&mut self, error: &io::Error) {
        self.close_at_failure = self.close;
        self.fail_os(error);
    }

    /// `except OSError: pass` around writes, one of which failed: the error is let go, so nothing is reported and
    /// the connection stays as it was (a kept one has its next request read, and what that read raises is
    /// reported); a later write is tried again. Only for right after a failed write.
    pub fn caught(&mut self) {
        self.failed = false;
        self.close = self.close_at_failure;
        self.raised = None;
    }

    /// `wfile.flush()`.
    pub fn flush(&mut self) -> io::Result<()> {
        self.input.get_mut().flush()
    }

    /// A whole answer: the status, the headers as given (in their order), Content-Length when they have none,
    /// then the body.
    pub fn send(&mut self, status: u16, headers: &[(&str, &str)], body: &[u8]) -> io::Result<()> {
        self.send_response(status);
        for (k, v) in headers {
            self.send_header(k, v);
        }
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-length")) {
            self.send_header("Content-Length", &body.len().to_string());
        }
        self.end_headers()?;
        self.write(body)
    }

    /// `send_error(status, message)`: the message (the status's own reason when None) in the status line, and
    /// Python's own small HTML page for the error (none for a HEAD); the connection is closed after it.
    pub fn send_error(&mut self, status: u16, message: Option<&str>) -> io::Result<()> {
        self.send_error_explained(status, message, None)
    }

    /// `send_error(status, message, explain)`: as [`Responder::send_error`], with `explain` (the status's own
    /// explanation when None) on the page.
    pub fn send_error_explained(
        &mut self,
        status: u16,
        message: Option<&str>,
        explain: Option<&str>,
    ) -> io::Result<()> {
        let (short, long) = if reason(status).is_empty() {
            ("???", "???")
        } else {
            (reason(status), explanation(status))
        };
        let message = message.unwrap_or(short);
        let explain = explain.unwrap_or(long);
        self.log_message(&format!("code {status}, message {message}"));
        self.send_response_message(status, Some(message));
        self.send_header("Connection", "close");
        // no body for 1xx, 204, 205 and 304
        let body = (status >= 200 && !matches!(status, 204 | 205 | 304)).then(|| {
            format!(
                "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
                 <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
                 <p>Error code: {status}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: \
                 {status} - {}.</p>\n    </body>\n</html>\n",
                html_escape(message),
                html_escape(explain)
            )
        });
        if let Some(body) = &body {
            self.send_header("Content-Type", "text/html;charset=utf-8");
            self.send_header("Content-Length", &body.len().to_string());
        }
        self.end_headers()?;
        match body {
            Some(body) if self.method != "HEAD" => self.write(body.as_bytes()),
            _ => Ok(()),
        }
    }

    /// `log_message(text)` when the server logs ([`Handling::log`]): [`log_line`] on the error stream.
    fn log_message(&self, text: &str) {
        if let (true, Some(client)) = (self.log, self.client) {
            let line = log_line(&client.ip().to_string(), &local_time(SystemTime::now()), text);
            let _ = io::stderr().write_all(line.as_bytes());
        }
    }

    /// `close_connection = True`: no other request is read on this connection.
    pub fn close_connection(&mut self) {
        self.close = true;
    }

    /// The handler gave up (it raised, in Python): what it buffered is dropped, nothing more is sent, and the
    /// connection is closed after it. Nothing is reported ([`Responder::fail`] reports what was raised).
    pub fn abort(&mut self) {
        self.failed = true;
        self.close = true;
        self.head.clear();
    }

    /// The handler raised `exception` (the last line of its traceback, "ValueError: ..."): as [`Responder::abort`],
    /// and the server reports it on stderr as socketserver's `handle_error()` does, unless the server silences it
    /// ([`Handling::quiet_errors`]).
    pub fn fail(&mut self, exception: impl Into<String>) {
        self.abort();
        if self.raised.is_none() {
            self.raised = Some(exception.into());
        }
    }

    /// [`Responder::fail`] with the OSError Python raises for `error` (a write to, or a read from, a connection the
    /// other end dropped: "ConnectionResetError: [WinError 10054] ...").
    pub fn fail_os(&mut self, error: &io::Error) {
        self.fail(raised_by(error));
    }

    /// `rfile.read(n)`: up to `n` bytes of the request's body, fewer when the other end stops sending (all it
    /// sends for `usize::MAX`). For a server that leaves the body to its handler ([`Handling::read_body`]).
    pub fn read_body(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut body = Vec::with_capacity(n.min(BODY_LIMIT));
        (&mut self.input).take(n as u64).read_to_end(&mut body)?;
        Ok(body)
    }

    /// Reads what the other end still sends until it closes the connection, for at most `timeout` seconds
    /// between two bytes (`connection.settimeout(timeout)`, then `rfile.read(1)` until it gives nothing).
    pub fn drain(&mut self, timeout: f64) {
        let _ = self
            .input
            .get_ref()
            .tcp()
            .set_read_timeout(Some(Duration::from_secs_f64(timeout.max(0.001))));
        let mut byte = [0u8; 1];
        while matches!(self.input.read(&mut byte), Ok(1)) {}
    }

    /// The connection itself, for a handler that writes in its own way.
    pub fn stream(&mut self) -> &mut dyn Write {
        self.input.get_mut()
    }
}

/// The OSError Python raises for an error of a connection, as its traceback ends: the class its errno makes and
/// the system's number and words.
pub fn raised_by(error: &io::Error) -> String {
    let class = match error.raw_os_error() {
        Some(code) if cfg!(windows) => {
            thoron_common::python::os_error_class(thoron_common::python::winerror_to_errno(code))
        }
        Some(errno) => thoron_common::python::os_error_class(errno),
        None => "OSError",
    };
    format!("{class}: {}", crate::error::os_text(error))
}

/// socketserver's `handle_error(request, client_address)`: a line of 40 dashes, the client, what was raised (the
/// last line of the traceback in place of the whole), and the dashes again.
pub fn error_report(client: SocketAddr, raised: &str) -> String {
    let line = "-".repeat(40);
    let client = match client {
        SocketAddr::V4(v4) => format!("('{}', {})", v4.ip(), v4.port()),
        SocketAddr::V6(v6) => format!("('{}', {}, {}, {})", v6.ip(), v6.port(), v6.flowinfo(), v6.scope_id()),
    };
    format!("{line}\nException occurred during processing of request from {client}\n{raised}\n{line}\n")
}

/// `html.escape(text, quote=False)`.
fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// What answers each request.
pub type Handler = dyn Fn(&Request, &mut Responder) + Send + Sync;

/// A local HTTP server: 127.0.0.1, a free port, a thread a connection; stopped when dropped (connections still
/// open are left to end by themselves, as with Python's `daemon_threads`).
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Starts serving on 127.0.0.1 and a free port; `handler` answers each request.
    pub fn start(handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static) -> io::Result<Server> {
        Server::start_on(0, handler)
    }

    /// Starts serving on 127.0.0.1 and `port` (0: a free one).
    pub fn start_on(
        port: u16,
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        Server::start_with(port, Protocol::Http10, handler)
    }

    /// Starts serving on 127.0.0.1 and `port` (0: a free one), answering in `protocol`.
    pub fn start_with(
        port: u16,
        protocol: Protocol,
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let handling = Handling {
            protocol,
            ..Handling::default()
        };
        Server::start_handling(port, handling, handler)
    }

    /// Starts serving on 127.0.0.1 and a free port, answering in `protocol`: `handler` answers each request
    /// whose method is one of `methods` (a handler's `do_GET`, `do_POST`); any other method gets Python's 501.
    pub fn start_methods(
        protocol: Protocol,
        methods: &'static [&'static str],
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let handling = Handling {
            protocol,
            methods: Some(methods),
            ..Handling::default()
        };
        Server::start_handling(0, handling, handler)
    }

    /// Starts serving on 127.0.0.1 and `port` (0: a free one), set up as `handling` says.
    pub fn start_handling(
        port: u16,
        handling: Handling,
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let handler: Arc<Handler> = Arc::new(handler);
        Server::start_tcp(port, move |stream| serve(stream, handling, &*handler))
    }

    /// `socketserver.ThreadingTCPServer` on 127.0.0.1 and `port` (0: a free one): each connection is handed to
    /// `handler` on a thread of its own, and closed when the handler returns.
    pub fn start_tcp(port: u16, handler: impl Fn(TcpStream) + Send + Sync + 'static) -> io::Result<Server> {
        Server::start_tcp_at("127.0.0.1", port, handler)
    }

    /// Starts serving on `address` and `port` (0: a free one), set up as `handling` says (`http.server`'s
    /// command line binds where it is told).
    pub fn start_handling_at(
        address: &str,
        port: u16,
        handling: Handling,
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let handler: Arc<Handler> = Arc::new(handler);
        Server::start_tcp_at(address, port, move |stream| serve(stream, handling, &*handler))
    }

    /// A `socketserver.ThreadingTCPServer` (`allow_reuse_address` off, unlike `http.server`'s servers) with an
    /// `http.server` handler: [`Server::start`] without SO_REUSEADDR.
    pub fn start_without_reuse(
        handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let handler: Arc<Handler> = Arc::new(handler);
        let handling = Handling::default();
        Server::start_tcp_reuse("127.0.0.1", 0, false, move |stream| serve(stream, handling, &*handler))
    }

    /// [`Server::start_tcp`] on `address`, SO_REUSEADDR set as `http.server`'s servers set it.
    pub fn start_tcp_at(
        address: &str,
        port: u16,
        handler: impl Fn(TcpStream) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        Server::start_tcp_reuse(address, port, true, handler)
    }

    /// [`Server::start_tcp`] on `address` (its first address, as `getaddrinfo` gives them), its socket made as
    /// `socketserver.TCPServer` makes it: SO_REUSEADDR when `reuse_address`, `listen(5)`.
    pub fn start_tcp_reuse(
        address: &str,
        port: u16,
        reuse_address: bool,
        handler: impl Fn(TcpStream) + Send + Sync + 'static,
    ) -> io::Result<Server> {
        let first = (address, port)
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "could not resolve to any addresses"))?;
        let listener = thoron_common::net::tcp_server(first, reuse_address)?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<dyn Fn(TcpStream) + Send + Sync> = Arc::new(handler);
        let stopping = stop.clone();
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let handler = handler.clone();
                std::thread::spawn(move || handler(stream));
            }
        });
        Ok(Server {
            port,
            stop,
            thread: Some(thread),
        })
    }

    /// `server_address[1]`.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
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

/// A connection a server answers on: a TCP connection, or one in TLS over it.
pub trait Conn: Read + Write + Send {
    /// The TCP connection (under the TLS).
    fn tcp(&self) -> &TcpStream;
}

impl Conn for TcpStream {
    fn tcp(&self) -> &TcpStream {
        self
    }
}

impl Conn for thoron_common::tls::TlsStream<TcpStream> {
    fn tcp(&self) -> &TcpStream {
        self.get_ref()
    }
}

/// `handle()`, `finish()` and `shutdown_request()`: one request, then more while the connection is kept; then
/// the connection is closed.
fn serve(stream: TcpStream, handling: Handling, handler: &Handler) {
    serve_connection(Box::new(stream), handling, handler);
}

/// [`Server`]'s answering of one connection, for a server that sets the connection up itself (TLS first, as an
/// `ssl` wrapped server socket): its requests read and answered as `handling` says, until it is closed.
pub fn serve_connection(conn: Box<dyn Conn>, handling: Handling, handler: &Handler) {
    serve_connection_reporting(conn, handling, handler, &mut io::stderr());
}

/// [`serve_connection`] with what was raised reported on `report` (the error stream there).
pub fn serve_connection_reporting(conn: Box<dyn Conn>, handling: Handling, handler: &Handler, report: &mut dyn Write) {
    let Ok(client) = conn.tcp().peer_addr() else { return };
    let mut reply = Responder {
        input: BufReader::new(conn),
        head: Vec::new(),
        protocol: handling.protocol,
        version: String::new(),
        method: String::new(),
        close: true,
        failed: false,
        close_at_failure: true,
        raised: None,
        server: handling.server,
        log: handling.log,
        client: None,
        requestline: String::new(),
    };
    loop {
        handle_one(&mut reply, client, handling, handler);
        if reply.close {
            break;
        }
    }
    let _ = reply.input.get_mut().flush();
    if let Some(raised) = reply.raised.take() {
        if !handling.quiet_errors {
            let _ = report.write_all(error_report(client, &raised).as_bytes());
        }
    }
    let _ = reply.input.get_ref().tcp().shutdown(Shutdown::Write);
    discard_unread(&mut reply.input);
}

/// What the other end has sent and nothing read (a body nobody asked for) is taken off before the connection is
/// closed: a socket closed with bytes unread resets the connection, and the other end can lose the answer it has
/// not read yet.
fn discard_unread(input: &mut BufReader<Box<dyn Conn>>) {
    if input.get_ref().tcp().set_nonblocking(true).is_err() {
        return;
    }
    let mut buffer = [0u8; 4096];
    let mut left = BODY_LIMIT;
    while left > 0 {
        match input.read(&mut buffer) {
            Ok(n) if n > 0 => left = left.saturating_sub(n),
            _ => break,
        }
    }
}

/// `rfile.readline(65537)`: a line with its end, of at most 65537 bytes; empty at the end of the stream.
fn read_line(input: &mut BufReader<Box<dyn Conn>>) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    input.take(MAX_LINE as u64 + 1).read_until(b'\n', &mut line)?;
    Ok(line)
}

/// A line of `log_message()`: "<address> - - [<local time>] <text>", the control characters of the text (and
/// its backslashes) escaped as Python 3.12 escapes them.
pub fn log_line(address: &str, when: &str, text: &str) -> String {
    let mut shown = String::new();
    for c in text.chars() {
        match c as u32 {
            0..=0x1f | 0x7f..=0x9f => shown.push_str(&format!("\\x{:02x}", c as u32)),
            0x5c => shown.push_str("\\\\"),
            _ => shown.push(c),
        }
    }
    format!("{address} - - [{when}] {shown}\n")
}

/// `log_date_time_string()`: "03/Dec/2026 14:05:09" in the local time (UTC on Windows, where this is only
/// built: the program that logs runs in a Linux test machine).
pub fn local_time(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (year, month, day, hour, minute, second) = thoron_common::python::gmtime(secs + local_offset(secs));
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{day:02}/{}/{year:04} {hour:02}:{minute:02}:{second:02}",
        MONTHS[(month - 1) as usize]
    )
}

/// The local time's distance from UTC at `secs`, in seconds (`time.localtime`).
#[cfg(unix)]
fn local_offset(secs: i64) -> i64 {
    let t = secs as libc::time_t;
    // SAFETY: localtime_r reads `t` and fills `tm`, both owned here; it keeps no pointer to either.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(not(unix))]
fn local_offset(_secs: i64) -> i64 {
    0
}

/// `str(bytes, "iso-8859-1")`.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| char::from(*b)).collect()
}

/// `handle_one_request()`: one request read and answered (or refused). A failed read ends the connection without
/// an answer, as Python's exception does.
fn handle_one(reply: &mut Responder, client: SocketAddr, handling: Handling, handler: &Handler) {
    reply.client = Some(client);
    reply.requestline.clear();
    reply.head.clear();
    reply.failed = false;
    reply.close = true;
    reply.method.clear();
    reply.version = "HTTP/0.9".into();
    let raw = match read_line(&mut reply.input) {
        Ok(raw) => raw,
        // TimeoutError: handle_one_request logs it and closes the connection
        Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
            reply.log_message("Request timed out: TimeoutError('timed out')");
            return;
        }
        Err(e) => return reply.fail_os(&e),
    };
    if raw.len() > MAX_LINE {
        reply.version.clear();
        if let Err(e) = reply.send_error(414, None) {
            reply.fail_os(&e);
        }
        return;
    }
    if raw.is_empty() {
        return;
    }
    let Some(mut request) = parse_request(reply, &raw, client) else {
        return;
    };
    if let Some(methods) = handling.methods {
        if !methods.contains(&request.method.as_str()) {
            let method = thoron_common::python::repr(&request.method);
            if let Err(e) = reply.send_error(501, Some(&format!("Unsupported method ({method})"))) {
                reply.fail_os(&e);
            }
            return;
        }
    }
    if handling.read_body {
        // int(self.headers.get("Content-Length") or 0), then rfile.read() of it
        let length = request.header("Content-Length").and_then(py::int).unwrap_or(0).max(0) as u64;
        if length as usize <= BODY_LIMIT {
            let mut body = vec![0u8; length as usize];
            match reply.input.read_exact(&mut body) {
                Ok(()) => request.body = body,
                Err(_) => reply.close = true,
            }
        } else {
            // left unread: nothing more can be read from this connection
            reply.close = true;
        }
    }
    handler(&request, reply);
    let _ = reply.input.get_mut().flush();
}

/// A request version's number and the text after "HTTP/", or None for one Python refuses (a part that is not
/// digits, more than 10 of them, or not two parts).
fn version_number(version: &str) -> Option<(&str, (u64, u64))> {
    let base = version.strip_prefix("HTTP/")?;
    let (major, minor) = base.split_once('.')?;
    let part = |p: &str| -> Option<u64> {
        if p.is_empty() || p.len() > 10 || !p.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        p.parse().ok()
    };
    if minor.contains('.') {
        return None;
    }
    Some((base, (part(major)?, part(minor)?)))
}

/// `parse_request()`: the request, or None when an error was answered or the line had no words.
fn parse_request(reply: &mut Responder, raw: &[u8], client: SocketAddr) -> Option<Request> {
    let line = latin1(raw);
    let request_line = line.trim_end_matches(['\r', '\n']);
    reply.requestline = request_line.to_string();
    let words: Vec<&str> = request_line.split(py::is_space).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return None;
    }
    if words.len() >= 3 {
        let version = words[words.len() - 1];
        let Some((base, number)) = version_number(version) else {
            let text = format!("Bad request version ({})", thoron_common::python::repr(version));
            if let Err(e) = reply.send_error(400, Some(&text)) {
                reply.fail_os(&e);
            }
            return None;
        };
        if number >= (1, 1) && reply.protocol == Protocol::Http11 {
            reply.close = false;
        }
        if number >= (2, 0) {
            if let Err(e) = reply.send_error(505, Some(&format!("Invalid HTTP version ({base})"))) {
                reply.fail_os(&e);
            }
            return None;
        }
        reply.version = version.to_string();
    }
    if !(2..=3).contains(&words.len()) {
        let text = format!("Bad request syntax ({})", thoron_common::python::repr(request_line));
        if let Err(e) = reply.send_error(400, Some(&text)) {
            reply.fail_os(&e);
        }
        return None;
    }
    let (method, mut path) = (words[0].to_string(), words[1].to_string());
    if words.len() == 2 {
        reply.close = true;
        if method != "GET" {
            let text = format!("Bad HTTP/0.9 request type ({})", thoron_common::python::repr(&method));
            if let Err(e) = reply.send_error(400, Some(&text)) {
                reply.fail_os(&e);
            }
            return None;
        }
    }
    reply.method = method.clone();
    if path.starts_with("//") {
        path = format!("/{}", path.trim_start_matches('/'));
    }
    let headers = match read_headers(&mut reply.input) {
        Ok(Ok(headers)) => headers,
        Ok(Err(HeaderError::LineTooLong)) => {
            let explain = format!("got more than {MAX_LINE} bytes when reading header line");
            if let Err(e) = reply.send_error_explained(431, Some("Line too long"), Some(&explain)) {
                reply.fail_os(&e);
            }
            return None;
        }
        Ok(Err(HeaderError::TooMany)) => {
            let explain = format!("got more than {MAX_HEADERS} headers");
            if let Err(e) = reply.send_error_explained(431, Some("Too many headers"), Some(&explain)) {
                reply.fail_os(&e);
            }
            return None;
        }
        Err(e) => {
            reply.fail_os(&e);
            return None;
        }
    };
    let connection = header_of(&headers, "Connection").unwrap_or("").to_ascii_lowercase();
    if connection == "close" {
        reply.close = true;
    } else if connection == "keep-alive" && reply.protocol == Protocol::Http11 {
        reply.close = false;
    }
    let expect = header_of(&headers, "Expect").unwrap_or("").to_ascii_lowercase();
    if expect == "100-continue" && reply.protocol == Protocol::Http11 && reply.version.as_str() >= "HTTP/1.1" {
        // handle_expect_100()
        reply.send_response_only(100, None);
        if let Err(e) = reply.end_headers() {
            reply.fail_os(&e);
            return None;
        }
    }
    Some(Request {
        method,
        path,
        version: reply.version.clone(),
        headers,
        body: Vec::new(),
        client,
    })
}

enum HeaderError {
    LineTooLong,
    TooMany,
}

/// `http.client.parse_headers(rfile)`: the header lines up to the empty one, then read as `email.parser` reads
/// them.
fn read_headers(
    input: &mut BufReader<Box<dyn Conn>>,
) -> io::Result<std::result::Result<Vec<(String, String)>, HeaderError>> {
    let mut lines = Vec::new();
    loop {
        let line = read_line(input)?;
        if line.len() > MAX_LINE {
            return Ok(Err(HeaderError::LineTooLong));
        }
        let end = matches!(line.as_slice(), b"" | b"\r\n" | b"\n");
        lines.push(line);
        if lines.len() > MAX_HEADERS {
            return Ok(Err(HeaderError::TooMany));
        }
        if end {
            break;
        }
    }
    Ok(Ok(parse_header_lines(&latin1(&lines.concat()))))
}

/// The lines of `text` with their ends, split at "\r\n", "\r" or "\n" as `email.feedparser` splits them.
fn lines_with_ends(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        let end = match bytes[i] {
            b'\r' if bytes.get(i + 1) == Some(&b'\n') => i + 2,
            b'\r' | b'\n' => i + 1,
            _ => {
                i += 1;
                continue;
            }
        };
        out.push(&text[start..end]);
        (start, i) = (end, end);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// email's `headerRE`: "From ", a name of printable characters other than ':' followed by ':', or white space
/// first.
fn header_like(line: &str) -> bool {
    if line.starts_with("From ") || line.starts_with([' ', '\t']) {
        return true;
    }
    let name = line.find(|c: char| !matches!(c, '\x21'..='\x39' | '\x3b'..='\x7e'));
    line[name.unwrap_or(line.len())..].starts_with(':')
}

/// The headers of a request's head, as `email.parser.Parser` (policy compat32) reads them: up to the first line
/// that is no header; a line that starts with white space goes on the header before it (with its line end, as
/// Python keeps it), a "From " line and a line that starts with ':' are no header.
fn parse_header_lines(text: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = lines_with_ends(text)
        .into_iter()
        .take_while(|l| header_like(l))
        .collect();
    let mut headers = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for (number, line) in lines.iter().enumerate() {
        if line.starts_with([' ', '\t']) {
            if !current.is_empty() {
                current.push(line);
            }
            continue;
        }
        store_header(&mut current, &mut headers);
        if line.starts_with("From ") {
            // the last line is the body's first, pushed back
            if number != 0 && number + 1 == lines.len() {
                break;
            }
            continue;
        }
        if line.find(':').is_some_and(|i| i > 0) {
            current.push(line);
        }
    }
    store_header(&mut current, &mut headers);
    headers
}

/// compat32's `header_source_parse()`: the name up to the ':' as it is; the value is the rest of the first line
/// and the lines after it, white space and line ends stripped at its start and line ends at its end.
fn store_header(current: &mut Vec<&str>, headers: &mut Vec<(String, String)>) {
    if let Some((first, rest)) = current.split_first() {
        let (name, value) = first.split_once(':').unwrap_or((first, ""));
        let value = [value].iter().chain(rest).copied().collect::<String>();
        let value = value
            .trim_start_matches([' ', '\t', '\r', '\n'])
            .trim_end_matches(['\r', '\n']);
        headers.push((name.to_string(), value.to_string()));
    }
    current.clear();
}

/// What `BaseHTTPRequestHandler` answers a request whose method its handler has no `do_<METHOD>` for (501, and
/// the connection closed): true when `request`'s method is not one of `methods` and that answer was given.
pub fn unsupported(request: &Request, reply: &mut Responder, methods: &[&str]) -> bool {
    if methods.contains(&request.method.as_str()) {
        return false;
    }
    let method = thoron_common::python::repr(&request.method);
    let _ = reply.send_error(501, Some(&format!("Unsupported method ({method})")));
    true
}
