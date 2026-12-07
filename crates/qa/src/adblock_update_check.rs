// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of tools/qa/adblock_update_check.py (native ad-blocking list updates, ROADMAP P5.15) that other
//! checks use: the bundled lists file split by list, and the local server that serves the lists and a page that
//! keeps making requests. The check itself is in crates/qa-checks.

use std::sync::{Arc, Mutex, MutexGuard};

use indexmap::IndexMap;
use thoron_common::pyint::{self, Int};

use crate::error::Result;
use crate::http::{self, Responder};
use crate::py;

/// The line that starts each list in the bundled lists file.
pub const MARKER: &str = "! thoron-list: ";

/// The host the test page loads a script from every second.
pub const PROBE_HOST: &str = "update-probe.test";

/// How often the test page makes its requests (ms).
pub const INTERVAL_MS: i64 = 1000;

/// The test page, with `%(host)s` and `%(interval)d` to fill in ([`page`]).
pub use crate::texts::UPDATE_PAGE as PAGE;

/// `PAGE % {"host": PROBE_HOST, "interval": INTERVAL_MS}`.
pub fn page() -> String {
    PAGE.replace("%(host)s", PROBE_HOST)
        .replace("%(interval)d", &INTERVAL_MS.to_string())
}

/// `text.splitlines(keepends=True)`: the lines with their ends, at every line boundary `str` knows.
pub fn splitlines_keepends(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '\r' => {
                if let Some((_, '\n')) = chars.peek() {
                    chars.next();
                    i + 2
                } else {
                    i + 1
                }
            }
            '\n' | '\u{b}' | '\u{c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                i + c.len_utf8()
            }
            _ => continue,
        };
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// Lists by id, in the order the ids first came (a Python dict).
pub type Lists = IndexMap<String, String>;

/// `split_lists()`: the bundled lists file, by list id (its "! thoron-list: <id>" lines), in the order the ids
/// first come; text before the first marker is ignored, and a list named again keeps its place and only its last
/// text.
pub fn split_lists(text: &str) -> Lists {
    let mut lists = Lists::new();
    let mut current: Option<String> = None;
    for line in splitlines_keepends(text) {
        if let Some(id) = line.strip_prefix(MARKER) {
            let id = py::strip(id).to_string();
            lists.insert(id.clone(), String::new());
            current = Some(id);
        } else if let Some(id) = &current {
            if let Some(list) = lists.get_mut(id) {
                list.push_str(line);
            }
        }
    }
    lists
}

/// What [`ListServer`] keeps: the lists it serves (a step may change them) and what it was asked.
#[derive(Debug, Default)]
pub struct ListState {
    pub lists: Lists,
    /// How many lists were asked for.
    pub list_requests: usize,
    /// The ids of the lists asked for, in order.
    pub requested: Vec<String>,
    /// The `n` of every /tick (-1 when it is not a number), an int of any size.
    pub ticks: Vec<Int>,
    /// The `n` of every /probe.js.
    pub probes: Vec<Int>,
}

impl ListState {
    /// `made`: how many rounds of requests the page has made (`max(ticks, default=-1) + 1`).
    pub fn made(&self) -> Int {
        let most = self.ticks.iter().max().cloned().unwrap_or_else(|| Int::from(-1i64));
        most.add(&Int::from(1i64))
    }
}

/// `urllib.parse.parse_qs(query).get(name, [default])[0]`: the first non-empty value of `name`.
pub fn query_value(query: &str, name: &str, default: &str) -> String {
    thoron_common::urllib::query_values(query, name)
        .into_iter()
        .next()
        .unwrap_or_else(|| default.to_string())
}

/// `int(n) if n.isdigit() else -1`: an int of any size for digits of any script; Err with the ValueError Python
/// raises for a digit int() does not read (a superscript, a circled one) or more than 4300 digits.
pub fn number(n: &str) -> std::result::Result<Int, String> {
    if thoron_common::python::isdigit(n) {
        pyint::int_str(n).map_err(|text| format!("ValueError: {text}"))
    } else {
        Ok(Int::from(-1i64))
    }
}

fn send(reply: &mut Responder, code: u16, kind: &str, body: &[u8]) {
    reply.send_response(code);
    reply.send_header("Content-Type", kind);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

/// The local server of the list update check (HTTP/1.0): /test.html (the page), /tick and /probe.js (what the page
/// asks for), and /lists/<id>.txt (the lists). Stopped when dropped.
pub struct ListServer {
    server: http::Server,
    pub port: u16,
    state: Arc<Mutex<ListState>>,
}

impl ListServer {
    /// Serving `lists` from now on.
    pub fn start(lists: Lists) -> Result<ListServer> {
        let state = Arc::new(Mutex::new(ListState {
            lists,
            ..ListState::default()
        }));
        let shared = state.clone();
        // a BaseHTTPRequestHandler with do_GET alone, answering in HTTP/1.0; it never reads a body
        let handling = http::Handling {
            protocol: http::Protocol::Http10,
            methods: Some(&["GET"]),
            read_body: false,
            ..http::Handling::default()
        };
        let server = http::Server::start_handling(0, handling, move |request, reply| {
            // urlsplit's ValueError: Python's handler raised, its server closed the connection unanswered
            let split = match thoron_common::urllib::urlsplit(&request.path) {
                Ok(split) => split,
                Err(text) => return reply.fail(format!("ValueError: {text}")),
            };
            let (path, query) = (split.path.as_str(), split.query.as_str());
            let n = query_value(query, "n", "-1");
            if path == "/test.html" {
                send(reply, 200, "text/html; charset=utf-8", page().as_bytes());
            } else if path == "/tick" {
                match number(&n) {
                    Ok(n) => shared.lock().unwrap_or_else(|e| e.into_inner()).ticks.push(n),
                    Err(raised) => return reply.fail(raised),
                }
                send(reply, 200, "text/plain", b"ok");
            } else if path == "/probe.js" {
                match number(&n) {
                    Ok(n) => shared.lock().unwrap_or_else(|e| e.into_inner()).probes.push(n),
                    Err(raised) => return reply.fail(raised),
                }
                send(reply, 200, "text/javascript", b"window.__probe = 1;");
            } else if path.starts_with("/lists/") && path.ends_with(".txt") {
                let id = &path["/lists/".len()..path.len() - ".txt".len()];
                let text = {
                    let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
                    state.list_requests += 1;
                    state.requested.push(id.to_string());
                    state.lists.get(id).cloned()
                };
                match text {
                    None => send(reply, 404, "text/plain", b"not found"),
                    Some(text) => send(reply, 200, "text/plain; charset=utf-8", text.as_bytes()),
                }
            } else {
                send(reply, 404, "text/plain", b"not found");
            }
        })?;
        let port = server.port();
        Ok(ListServer { server, port, state })
    }

    /// What it serves and what it was asked, to read or change.
    pub fn state(&self) -> MutexGuard<'_, ListState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `made`: how many rounds of requests the page has made.
    pub fn made(&self) -> Int {
        self.state().made()
    }

    /// The `n` of every /probe.js the page asked for.
    pub fn probes(&self) -> Vec<Int> {
        self.state().probes.clone()
    }

    /// How many lists were asked for.
    pub fn list_requests(&self) -> usize {
        self.state().list_requests
    }

    /// The ids of the lists asked for, in order.
    pub fn requested(&self) -> Vec<String> {
        self.state().requested.clone()
    }

    /// The lists it serves.
    pub fn lists(&self) -> Lists {
        self.state().lists.clone()
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}
