// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The local web server: news.example and the ad hosts, on one loopback port over HTTPS, with a throwaway
//! certificate made for the run; the browser is told every one of them is here.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use thoron_common::tls;
use thoron_qa::{http, py};

use crate::{ads, AD_HOSTS, ARTICLE, NEWS, SCALE};

/// `certificate(work)`: a throwaway certificate for the demo's names, made for this run and written into `work`
/// (`demo-cert.pem`, `demo-key.pem`, as the Python wrote them); its `spki_pin()` is the hash of its key that the
/// browser is told to accept (so the pages show as secure, as real news sites are).
pub fn certificate(work: &std::path::Path) -> io::Result<tls::Certificate> {
    let names: Vec<tls::Name> = std::iter::once(NEWS)
        .chain(AD_HOSTS)
        .map(|host| tls::Name::Dns(host.to_string()))
        .collect();
    let now = tls::now();
    let certificate = tls::Certificate::self_signed(NEWS, &names, now - 86400, now + 2 * 86400)?;
    std::fs::write(work.join("demo-cert.pem"), certificate.pem())?;
    std::fs::write(work.join("demo-key.pem"), certificate.private_key_pem())?;
    Ok(certificate)
}

/// What the server answers a request.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    pub body: Vec<u8>,
}

impl Answer {
    fn new(body: Vec<u8>, kind: &'static str) -> Answer {
        Answer {
            status: 200,
            kind,
            body,
        }
    }

    fn not_found() -> Answer {
        Answer {
            status: 404,
            kind: "text/plain",
            body: Vec::new(),
        }
    }
}

/// The pages of the made-up site and its ads; the ad pictures are drawn once each.
#[derive(Default)]
pub struct Site {
    cache: Mutex<HashMap<String, Vec<u8>>>,
}

/// `urllib.parse.urlsplit(target)`: its path and its query.
fn split_target(target: &str) -> (&str, &str) {
    let target = target.split('#').next().unwrap_or("");
    let (head, query) = target.split_once('?').unwrap_or((target, ""));
    // an absolute address (scheme://host/path): the path after the host
    let path = match head.split_once("://") {
        Some((scheme, rest)) if !scheme.is_empty() && !scheme.contains('/') => {
            rest.find('/').map_or("", |at| &rest[at..])
        }
        _ => match head.strip_prefix("//") {
            Some(rest) => rest.find('/').map_or("", |at| &rest[at..]),
            None => head,
        },
    };
    (path, query)
}

/// `parse_qs(query).get(name, [default])[0]`: the first value given for `name` that is not empty.
fn query_value(query: &str, name: &str, default: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .filter(|(key, value)| py::unquote_plus(key) == name && !value.is_empty())
        .map(|(_, value)| py::unquote_plus(value))
        .next()
        .unwrap_or_else(|| default.to_string())
}

impl Site {
    pub fn new() -> Site {
        Site::default()
    }

    /// `do_GET()`: the answer to a GET of `target` with the Host header `host`.
    pub fn answer(&self, host: Option<&str>, target: &str) -> Answer {
        let host = host.unwrap_or("").split(':').next().unwrap_or("");
        let (path, query) = split_target(target);
        if host == NEWS {
            if path == "/" || path == "/cities/bicycle-commute" {
                return Answer::new(ARTICLE.to_vec(), "text/html; charset=utf-8");
            }
            return Answer::not_found();
        }
        if let Some(kind) = path.strip_prefix("/creative/").and_then(|p| p.strip_suffix(".png")) {
            if ads::size(kind).is_some() {
                let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                if !cache.contains_key(kind) {
                    if let Ok(png) = ads::creative(kind, SCALE) {
                        cache.insert(kind.to_string(), png);
                    }
                }
                if let Some(png) = cache.get(kind) {
                    return Answer::new(png.clone(), "image/png");
                }
            }
        }
        if path == "/ad" {
            let size = query_value(query, "size", "300x250");
            let kind = if ads::size(&size).is_some() {
                size.as_str()
            } else {
                "300x250"
            };
            return Answer::new(ads::frame_page(kind).into_bytes(), "text/html; charset=utf-8");
        }
        if path == "/js/sticky.js" {
            return Answer::new(ads::STICKY_JS.as_bytes().to_vec(), "text/javascript");
        }
        if path == "/js/overlay.js" {
            return Answer::new(ads::OVERLAY_JS.as_bytes().to_vec(), "text/javascript");
        }
        if path == "/pixel.gif" || path == "/iu3" {
            return Answer::new(ads::PIXEL.to_vec(), "image/gif");
        }
        Answer::not_found()
    }
}

/// The head of an answer, as `send_response` and the handler's `send_header` calls write it.
pub fn head(status: u16, kind: &str, length: usize, date: SystemTime) -> String {
    format!(
        "HTTP/1.1 {status} {}\r\nServer: BaseHTTP/0.6 thoron-demo\r\nDate: {}\r\nContent-Type: {kind}\r\n\
         Content-Length: {length}\r\nCache-Control: no-store\r\n\r\n",
        http::reason(status),
        http::http_date(date)
    )
}

/// `send_error(501, "Unsupported method (...)")`: what BaseHTTPRequestHandler answers a method it has no
/// handler for, the connection closed after it.
fn unsupported(method: &str) -> Vec<u8> {
    let message = format!("Unsupported method ({})", thoron_common::python::repr(method));
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let body = format!(
        "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
         <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
         <p>Error code: 501</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: 501 - {}.</p>\n    \
         </body>\n</html>\n",
        escape(&message),
        escape(http::explanation(501))
    );
    let mut out = format!(
        "HTTP/1.1 501 {message}\r\nServer: BaseHTTP/0.6 thoron-demo\r\nDate: {}\r\nConnection: close\r\n\
         Content-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n",
        http::http_date(SystemTime::now()),
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body.as_bytes());
    out
}

/// The requests of one connection, answered in HTTP/1.1 (kept open unless the browser says otherwise); a
/// connection the browser drops half way is no news.
pub fn serve<S: Read + Write>(stream: &mut S, site: &Site) {
    let mut buffered: Vec<u8> = Vec::new();
    loop {
        let head_end = loop {
            if let Some(at) = buffered.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            if buffered.len() > 65536 {
                return;
            }
            let mut block = [0u8; 8192];
            match stream.read(&mut block) {
                Ok(0) | Err(_) => return,
                Ok(n) => buffered.extend_from_slice(&block[..n]),
            }
        };
        let text: String = buffered[..head_end].iter().map(|&b| b as char).collect();
        buffered.drain(..head_end + 4);
        let mut lines = text.split("\r\n");
        let words = py::split(lines.next().unwrap_or(""));
        let [method, target, version] = words[..] else {
            return;
        };
        let mut close = version == "HTTP/1.0";
        let mut host = None;
        let mut length = 0usize;
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                let value = py::strip(value);
                match name.trim().to_ascii_lowercase().as_str() {
                    "connection" if value.eq_ignore_ascii_case("close") => close = true,
                    "connection" if value.eq_ignore_ascii_case("keep-alive") => close = false,
                    "content-length" => length = value.parse().unwrap_or(0),
                    "host" if host.is_none() => host = Some(value.to_string()),
                    _ => {}
                }
            }
        }
        while buffered.len() < length {
            let mut block = [0u8; 8192];
            match stream.read(&mut block) {
                Ok(0) | Err(_) => return,
                Ok(n) => buffered.extend_from_slice(&block[..n]),
            }
        }
        buffered.drain(..length);
        if method != "GET" {
            let _ = stream.write_all(&unsupported(method));
            let _ = stream.flush();
            return;
        }
        let answer = site.answer(host.as_deref(), target);
        let mut out = head(answer.status, answer.kind, answer.body.len(), SystemTime::now()).into_bytes();
        out.extend_from_slice(&answer.body);
        if stream.write_all(&out).and_then(|()| stream.flush()).is_err() || close {
            return;
        }
    }
}

/// `Server(cert, key)`: the site on 127.0.0.1 and a free port over HTTPS, a thread a connection; stopped when
/// dropped.
pub struct Server {
    pub port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Server {
    pub fn start(certificate: &tls::Certificate) -> io::Result<Server> {
        let tls = tls::Server::new(certificate)?;
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let site = Arc::new(Site::new());
        let thread = std::thread::spawn(move || {
            for conn in listener.incoming() {
                if stopping.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(conn) = conn else { continue };
                let (tls, site) = (tls.clone(), site.clone());
                std::thread::spawn(move || {
                    if let Ok(mut stream) = tls.accept(conn) {
                        serve(&mut stream, &site);
                        let _ = stream.shutdown();
                    }
                });
            }
        });
        Ok(Server {
            port,
            stop,
            thread: Some(thread),
        })
    }

    /// `shutdown()` and `server_close()`.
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
