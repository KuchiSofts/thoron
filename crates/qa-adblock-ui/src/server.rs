// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The checks' local page server, in the manner of `http.server.ThreadingHTTPServer` with a
//! `BaseHTTPRequestHandler` of their own: 127.0.0.1 and a free port, a thread a connection, and answers in the
//! handler's `protocol_version`. Most checks' handlers say "HTTP/1.1", and then a connection stays open for the
//! next request as Python's does (thoron-qa's server answers in HTTP/1.0 only, one request a connection).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use thoron_qa::http::{http_date, reason, Request};

/// What the handler's `protocol_version` is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Protocol {
    /// "HTTP/1.0", `BaseHTTPRequestHandler`'s default: one request a connection.
    Http10,
    /// "HTTP/1.1": the connection stays open unless the request or the answer closes it.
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

/// The answer a handler writes, the way `BaseHTTPRequestHandler` writes one: `send_response`, `send_header`,
/// `end_headers`, then the body with `write`.
pub struct Reply<'a> {
    stream: &'a mut TcpStream,
    protocol: Protocol,
    head: Vec<u8>,
    close: Option<bool>,
}

impl Reply<'_> {
    /// `send_response(status)`: the status line, then the server's name and the date.
    pub fn send_response(&mut self, status: u16) {
        self.head
            .extend_from_slice(format!("{} {status} {}\r\n", self.protocol.text(), reason(status)).as_bytes());
        self.send_header("Server", "BaseHTTP/0.6 thoron-qa");
        self.send_header("Date", &http_date(SystemTime::now()));
    }

    /// `send_header(name, value)`; a "Connection" header decides whether the connection is closed after it.
    pub fn send_header(&mut self, name: &str, value: &str) {
        self.head.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        if name.eq_ignore_ascii_case("connection") {
            if value.eq_ignore_ascii_case("close") {
                self.close = Some(true);
            } else if value.eq_ignore_ascii_case("keep-alive") {
                self.close = Some(false);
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

    /// `send_error(status, message)`: Python's own small HTML page for the error; the connection is closed
    /// after it.
    pub fn send_error(&mut self, status: u16, message: &str) -> io::Result<()> {
        let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let body = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
             <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
             <p>Error code: {status}</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: {status} - \
             {}.</p>\n    </body>\n</html>\n",
            escape(message),
            escape(reason(status))
        );
        self.send_response(status);
        self.send_header("Connection", "close");
        self.send_header("Content-Type", "text/html;charset=utf-8");
        self.send_header("Content-Length", &body.len().to_string());
        self.end_headers()?;
        self.write(body.as_bytes())
    }

    /// The answer for a method the handler has no `do_<method>` for.
    pub fn unsupported(&mut self, method: &str) {
        let _ = self.send_error(
            501,
            &format!("Unsupported method ({})", thoron_common::python::repr(method)),
        );
    }
}

type Handler = dyn Fn(&Request, &mut Reply) + Send + Sync;

/// A local HTTP server: 127.0.0.1, a free port, a thread a connection; stopped when dropped (connections still
/// open are left to end by themselves, as with Python's `daemon_threads`).
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    /// Serving from now on; `handler` answers each request.
    pub fn start(
        protocol: Protocol,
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
                std::thread::spawn(move || serve(stream, protocol, &*handler));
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

    /// `shutdown()` and `server_close()`: no new connection is taken.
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

/// `(major, minor)` of "HTTP/x.y".
fn version_of(text: &str) -> Option<(u32, u32)> {
    let (major, minor) = text.strip_prefix("HTTP/")?.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// One request read and answered; whether the connection stays open for another.
fn one_request(
    reader: &mut BufReader<TcpStream>,
    stream: &mut TcpStream,
    client: SocketAddr,
    protocol: Protocol,
    handler: &Handler,
) -> bool {
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return false;
    }
    let request_line = line.trim_end_matches(['\r', '\n']).to_string();
    let words: Vec<&str> = request_line.split_whitespace().collect();
    let mut reply = Reply {
        stream,
        protocol,
        head: Vec::new(),
        close: None,
    };
    let (method, path, version) = match words.as_slice() {
        [] => return false,
        [method, path, version] if version_of(version).is_some() => (*method, *path, *version),
        _ => {
            let _ = reply.send_error(
                400,
                &format!("Bad request syntax ({})", thoron_common::python::repr(&request_line)),
            );
            return false;
        }
    };
    let mut close = true;
    if version_of(version).is_some_and(|v| v >= (1, 1)) && protocol == Protocol::Http11 {
        close = false;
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
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.to_ascii_lowercase())
    };
    match header("connection").as_deref() {
        Some("close") => close = true,
        Some("keep-alive") if protocol == Protocol::Http11 => close = false,
        _ => {}
    }
    let length = header("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0u8; length];
    if reader.read_exact(&mut body).is_err() {
        return false;
    }
    let request = Request {
        method: method.to_string(),
        path: path.to_string(),
        version: version.to_string(),
        headers,
        body,
        client,
    };
    handler(&request, &mut reply);
    let _ = reply.stream.flush();
    !reply.close.unwrap_or(close)
}

fn serve(stream: TcpStream, protocol: Protocol, handler: &Handler) {
    let Ok(client) = stream.peer_addr() else { return };
    let Ok(read_side) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read_side);
    let mut stream = stream;
    while one_request(&mut reader, &mut stream, client, protocol, handler) {}
    let _ = stream.shutdown(Shutdown::Write);
}

/// `(self.headers.get("Host") or "").split(":")[0]`: the name the request was sent to.
pub fn host_name(request: &Request) -> String {
    request
        .header("Host")
        .unwrap_or("")
        .split(':')
        .next()
        .unwrap_or("")
        .to_string()
}

/// `self.path.split("?")[0]`.
pub fn path_only(request: &Request) -> &str {
    request.path.split('?').next().unwrap_or("")
}

/// The usual answer of the checks' handlers: 200, its type, its length, then the body; `no_store` adds
/// "Cache-Control: no-store", `extra` more headers after it.
pub fn send(reply: &mut Reply, status: u16, kind: &str, body: &[u8], no_store: bool, extra: &[(&str, &str)]) {
    reply.send_response(status);
    reply.send_header("Content-Type", kind);
    reply.send_header("Content-Length", &body.len().to_string());
    if no_store {
        reply.send_header("Cache-Control", "no-store");
    }
    for (name, value) in extra {
        reply.send_header(name, value);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}
