// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! HTTP on this machine only, as the Python checks use it: a client in the manner of `urllib.request.urlopen`
//! (GET or PUT to the browser's DevTools endpoint or a test page, the body read whole, an error for a status of
//! 400 and up), and a server in the manner of `http.server.ThreadingHTTPServer` with a `BaseHTTPRequestHandler`
//! (127.0.0.1 and a free port, a thread a connection, HTTP/1.0 answers that close the connection, or HTTP/1.1
//! ones that keep it open as a handler with `protocol_version = "HTTP/1.1"` does).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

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
    let mut stream = connect(&url_parts.host, url_parts.port, timeout)?;
    let host = if url_parts.port == 80 {
        url_parts.host.clone()
    } else {
        format!("{}:{}", url_parts.host, url_parts.port)
    };
    let mut head = format!(
        "{method} {} HTTP/1.1\r\nAccept-Encoding: identity\r\nHost: {host}\r\n",
        url_parts.target
    );
    let has_length = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-length"));
    if let Some(body) = body {
        if !has_length {
            head.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
    } else if matches!(method, "POST" | "PUT" | "PATCH") && !has_length {
        // http.client says there is no body for a method that expects one
        head.push_str("Content-Length: 0\r\n");
    }
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("Connection: close\r\n\r\n");
    stream.write_all(head.as_bytes())?;
    if let Some(body) = body {
        stream.write_all(body)?;
    }
    read_reply(stream)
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
    /// The path with its query, as the request line has it.
    pub path: String,
    pub version: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub client: SocketAddr,
}

impl Request {
    /// The first header of that name (any case), as `self.headers.get(name)`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// The answer a handler writes, the way `BaseHTTPRequestHandler` writes one: `send_response`, `send_header`,
/// `end_headers`, then the body with `write`.
pub struct Responder {
    stream: TcpStream,
    head: Vec<u8>,
    protocol: Protocol,
    /// `close_connection`: no other request is read on this connection after this one.
    close: bool,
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

/// The reason Python gives each status.
pub fn reason(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        103 => "Early Hints",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        206 => "Partial Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        410 => "Gone",
        416 => "Requested Range Not Satisfiable",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// The longer explanation Python gives each status (`BaseHTTPRequestHandler.responses`), on its error pages.
pub fn explanation(status: u16) -> &'static str {
    match status {
        100 => "Request received, please continue",
        101 => "Switching to new protocol; obey Upgrade header",
        200 => "Request fulfilled, document follows",
        201 => "Document created, URL follows",
        202 => "Request accepted, processing continues off-line",
        204 => "Request fulfilled, nothing follows",
        206 => "Partial content follows",
        301 | 308 => "Object moved permanently -- see URI list",
        302 | 307 => "Object moved temporarily -- see URI list",
        303 => "Object moved -- see Method and URL list",
        304 => "Document has not changed since given time",
        400 => "Bad request syntax or unsupported method",
        401 => "No permission -- see authorization schemes",
        403 => "Request forbidden -- authorization will not help",
        404 => "Nothing matches the given URI",
        405 => "Specified method is invalid for this resource",
        408 => "Request timed out; try again later",
        410 => "URI no longer exists and has been permanently removed",
        416 => "Cannot satisfy request range",
        429 => "The user has sent too many requests in a given amount of time (\"rate limiting\")",
        500 => "Server got itself in trouble",
        501 => "Server does not support this operation",
        502 => "Invalid responses from another server/proxy",
        503 => "The server cannot process the request due to a high load",
        504 => "The gateway server did not receive a timely response",
        _ => "",
    }
}

/// `email.utils.formatdate(usegmt=True)` of now: "Wed, 03 Dec 2026 10:00:00 GMT".
pub fn http_date(time: SystemTime) -> String {
    let secs = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rest) = (secs.div_euclid(86400), secs.rem_euclid(86400));
    // the civil date of a day number (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(month - 1) as usize],
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

impl Responder {
    /// `send_response(status)`: the status line, then the server's name and the date.
    pub fn send_response(&mut self, status: u16) {
        self.send_response_only(status);
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
    }

    /// `send_response_only(status)`: the status line alone.
    pub fn send_response_only(&mut self, status: u16) {
        self.head
            .extend_from_slice(format!("{} {status} {}\r\n", self.protocol.text(), reason(status)).as_bytes());
    }

    /// `send_header(name, value)`; a "Connection" header decides whether the connection stays open.
    pub fn send_header(&mut self, name: &str, value: &str) {
        self.head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        if name.eq_ignore_ascii_case("connection") {
            if value.eq_ignore_ascii_case("close") {
                self.close = true;
            } else if value.eq_ignore_ascii_case("keep-alive") {
                self.close = false;
            }
        }
    }

    /// `end_headers()`: the headers so far, and the empty line after them, sent.
    pub fn end_headers(&mut self) -> io::Result<()> {
        self.head.extend_from_slice(b"\r\n");
        let head = std::mem::take(&mut self.head);
        self.stream.write_all(&head)?;
        self.stream.flush()
    }

    /// `wfile.write(bytes)`.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.stream.write_all(bytes)
    }

    /// A whole answer: the status, the headers, Content-Length and the body.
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
    /// Python's own small HTML page for the error.
    pub fn send_error(&mut self, status: u16, message: Option<&str>) -> io::Result<()> {
        let known = !reason(status).is_empty();
        let short = message.unwrap_or(if known { reason(status) } else { "???" });
        let body = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
             <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
             <p>Error code: {status}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: {status} - \
             {}.</p>\n    </body>\n</html>\n",
            html_escape(short),
            html_escape(if known { explanation(status) } else { "???" })
        );
        self.head
            .extend_from_slice(format!("{} {status} {short}\r\n", self.protocol.text()).as_bytes());
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
        self.send_header("Connection", "close");
        let with_body = status >= 200 && !matches!(status, 204 | 205 | 304);
        if with_body {
            self.send_header("Content-Type", "text/html;charset=utf-8");
            self.send_header("Content-Length", &body.len().to_string());
        }
        self.end_headers()?;
        if with_body {
            self.write(body.as_bytes())?;
        }
        Ok(())
    }

    /// `close_connection = True`: no other request is read on this connection (as when a Python handler fails).
    pub fn close_connection(&mut self) {
        self.close = true;
    }

    /// The connection itself, for a handler that writes in its own way.
    pub fn stream(&mut self) -> &mut TcpStream {
        &mut self.stream
    }
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

type Handler = dyn Fn(&Request, &mut Responder) + Send + Sync;

/// A local HTTP server: 127.0.0.1, a free port, a thread a connection; stopped when dropped.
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
        let handler: Arc<Handler> = Arc::new(handler);
        Server::start_tcp(port, move |stream| serve(stream, protocol, &*handler))
    }

    /// `socketserver.ThreadingTCPServer` on 127.0.0.1 and `port` (0: a free one): each connection is handed to
    /// `handler` on a thread of its own, and closed when the handler returns.
    pub fn start_tcp(port: u16, handler: impl Fn(TcpStream) + Send + Sync + 'static) -> io::Result<Server> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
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

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// `shutdown()` and `server_close()`: no new connection is taken; ones being answered finish.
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

fn serve(stream: TcpStream, protocol: Protocol, handler: &Handler) {
    let Ok(client) = stream.peer_addr() else { return };
    let Ok(read_side) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read_side);
    let mut responder = Responder {
        stream,
        head: Vec::new(),
        protocol,
        close: true,
    };
    // handle(): one request, then more while neither side has closed the connection
    while handle_one(&mut reader, &mut responder, client, handler) && !responder.close {}
    let _ = responder.stream.flush();
    let _ = responder.stream.shutdown(Shutdown::Write);
}

/// `handle_one_request()`: one request read and answered; false when there was none.
fn handle_one(
    reader: &mut BufReader<TcpStream>,
    responder: &mut Responder,
    client: SocketAddr,
    handler: &Handler,
) -> bool {
    responder.close = true;
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let request_line = line.trim_end_matches(['\r', '\n']).to_string();
    let words: Vec<&str> = request_line.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    let (method, path, version) = match words.as_slice() {
        [method, path, version] if version.starts_with("HTTP/") => {
            (method.to_string(), path.to_string(), version.to_string())
        }
        [method, path] if *method == "GET" => (method.to_string(), path.to_string(), "HTTP/0.9".to_string()),
        _ => {
            let _ = responder.send_error(400, Some(&format!("Bad request syntax ({request_line:?})")));
            return false;
        }
    };
    let at_least_1_1 = version
        .strip_prefix("HTTP/")
        .and_then(|v| v.split_once('.'))
        .and_then(|(major, minor)| Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?)))
        .is_some_and(|v| v >= (1, 1));
    if at_least_1_1 && responder.protocol == Protocol::Http11 {
        responder.close = false;
    }
    let mut headers = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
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
    let connection = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("connection"))
        .map(|(_, v)| v.to_ascii_lowercase());
    match connection.as_deref() {
        Some("close") => responder.close = true,
        Some("keep-alive") if responder.protocol == Protocol::Http11 => responder.close = false,
        _ => {}
    }
    let length = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        body.clear();
        responder.close = true;
    }
    let request = Request {
        method,
        path,
        version,
        headers,
        body,
        client,
    };
    handler(&request, responder);
    let _ = responder.stream.flush();
    true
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
