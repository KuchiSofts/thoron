// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-mail mail-check` (Thoron M-Notifier, Thoron's mail notifier, ROADMAP P5.75, P5.76) that the
//! other mail checks use: the notifier's page and its state, Gmail's feed of unread mail made up, and a local
//! server that stands in for Gmail's feeds.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::error::Result;
use crate::http::{self, Protocol};
use crate::py;

/// The notifier's own page (its menu).
pub const MENU_URL: &str = "chrome://mail-notifier.top-chrome/";

/// The label of the Primary category of Gmail's inbox, as its feed's address names it.
pub const PRIMARY: &str = "^sq_ig_i_personal";

/// The page's whole state, as JSON (sent to the notifier's page).
pub const GET_STATE: &str = "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise('getMailState'))\
                             .then((s) => JSON.stringify(s))";

/// `now_utc()`: a time a moment from now, as Gmail's feed writes it: mail that came after the first look.
pub fn now_utc() -> String {
    let t = py::gmtime(py::time() + 2.0);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// `entry(n, subject, link, when)`: one mail of a feed; an empty `link` or `when` is made up from `n`.
pub fn entry(n: i64, subject: &str, link: &str, when: &str) -> String {
    let link = if link.is_empty() {
        format!("http://mail.google.com/mail/u/0?account_id=a&amp;message_id={n}&amp;view=conv&amp;extsrc=atom")
    } else {
        link.to_string()
    };
    let when = if when.is_empty() {
        format!("2026-11-15T10:0{n}:00Z")
    } else {
        when.to_string()
    };
    format!(
        "<entry><title>{subject}</title><summary>Snippet {n}</summary>\
         <link rel=\"alternate\" href=\"{link}\" type=\"text/html\" />\
         <modified>{when}</modified><issued>{when}</issued>\
         <id>tag:gmail.google.com,2004:{}</id>\
         <author><name>Sender {n}</name><email>sender{n}@example.com</email></author></entry>",
        1000 + n
    )
}

/// `feed(email, count, entries)`: Gmail's feed of an inbox with `count` unread mails and these entries.
pub fn feed(email: &str, count: i64, entries: &[String]) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><feed version=\"0.3\" xmlns=\"http://purl.org/atom/ns#\">\
         <title>Gmail - Inbox for {email}</title><tagline>New messages in your Gmail Inbox</tagline>\
         <fullcount>{count}</fullcount>{}</feed>",
        entries.concat()
    )
}

/// What each account index answers, changed by the steps: (status, body).
#[derive(Debug, Default)]
pub struct GmailState {
    pub answers: HashMap<i64, (u16, String)>,
    /// The feeds of one label of an account: (index, label) to answer; a label not here is not known (404).
    pub labels: HashMap<(i64, String), (u16, String)>,
}

/// A stand-in for Gmail's feeds (/mail/u/<index>/feed/atom[/<label>]), HTTP/1.1 on 127.0.0.1; stopped when
/// dropped.
pub struct Gmail {
    server: http::Server,
    pub port: u16,
    state: Arc<Mutex<GmailState>>,
}

/// The answer of a feed's address; None where the Python handler failed (nothing is answered).
fn answer(state: &GmailState, path: &str) -> std::result::Result<(u16, String), String> {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() >= 6 && parts[1..3] == ["mail", "u"] && parts[4..6] == ["feed", "atom"] {
        // int(parts[3]) if parts[3].isdigit() else -1: a digit int() refuses (a superscript) raises ValueError, and
        // an int past 64 bits is the index of no account
        let index = if thoron_common::python::isdigit(parts[3]) {
            let n = thoron_common::pyint::int_str(parts[3]).map_err(|text| format!("ValueError: {text}"))?;
            n.to_i64()
        } else {
            Some(-1)
        };
        if parts.len() > 6 && !parts[6].is_empty() {
            let label = index.and_then(|index| state.labels.get(&(index, py::unquote(parts[6]))));
            return Ok(label.cloned().unwrap_or((404, "no such label".into())));
        }
        let account = index.and_then(|index| state.answers.get(&index));
        return Ok(account.cloned().unwrap_or((401, "sign in".into())));
    }
    Ok((404, "no".into()))
}

impl Gmail {
    /// Serving from now on, with no account signed in.
    pub fn start() -> Result<Gmail> {
        let state: Arc<Mutex<GmailState>> = Arc::default();
        let shared = state.clone();
        // a BaseHTTPRequestHandler with protocol_version "HTTP/1.1" and do_GET alone, which reads no body
        let handling = http::Handling {
            protocol: Protocol::Http11,
            methods: Some(&["GET"]),
            read_body: false,
            ..http::Handling::default()
        };
        let server = http::Server::start_handling(0, handling, move |request, reply| {
            let (status, body) = match answer(&shared.lock().unwrap_or_else(|e| e.into_inner()), &request.path) {
                Ok(answer) => answer,
                Err(raised) => return reply.fail(raised),
            };
            reply.send_response(status);
            reply.send_header(
                "Content-Type",
                if status == 200 {
                    "application/atom+xml"
                } else {
                    "text/plain"
                },
            );
            reply.send_header("Content-Length", &body.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(body.as_bytes());
            }
        })?;
        let port = server.port();
        Ok(Gmail { server, port, state })
    }

    /// What it answers, to read or change.
    pub fn state(&self) -> MutexGuard<'_, GmailState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}
