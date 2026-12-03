// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Native ad-blocking list updates, checked end to end and offline (ROADMAP P5.15).
//!
//! Each scenario starts the browser headless on a fresh throwaway profile (sandbox on) with the
//! ThoronNativeAdblock feature and `--thoron-adblock-lists-url-for-testing`, which points the list updater at a
//! local server (the browser accepts only loopback addresses there). The server hands out the browser's own
//! bundled lists, changed per scenario, and a page that keeps loading a probe script from a test host that no
//! shipped list blocks. Host-resolver rules send that host to the local server and make every other host fail.
//!
//! ```text
//! good       easylist gains "||update-probe.test^": the update is used, and the probe is blocked
//! shrunk     easylist is cut to one rule: refused ("shrank"), the previous engine stays
//! allow-all  easylist gains "@@*" as well: refused, the previous engine stays
//! web-page   a sign-in page instead of easylist: refused, the previous engine stays
//! unblocks   every rule for the browser's known ad and tracker probes is dropped from every list: the
//!            whole update is refused, as the new engine would let known ads through
//! restart    the "good" profile starts again with no list server: the saved engine blocks the probe
//!            from the start, and no list is downloaded (the next check is not due)
//! due-one    (P5.56) after "good" each list is looked for again when its "! Expires:" line says; that
//!            profile starts again with only easylist's time passed: only easylist is downloaded
//! interrupted      easylist is valid but very long, and the browser is killed while it reads the new
//!                  lists, as a list that crashed the parser would do: the check must already be on record
//! after-interrupt  that profile starts again with a good update on offer: nothing is downloaded (or the
//!                  same crash would repeat at every start), the previous engine is in use, the browser
//!                  stays up
//! ```
//!
//! ```text
//! thoron-adblock-update-check --browser <out>\thoron.exe --work <scratch dir>
//! ```
//!
//! Exit status 0 only when every scenario passes. The Rust program of `tools/qa/adblock_update_check.py`, which
//! stays: other ad blocker checks import its list server and its list splitter.

use crate::py::{self, Crash};
use crate::values::{num, Num};
use crate::{crashed, stop};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use thoron_common::pyargs::{Opt, Parser};
use thoron_common::pyjson::{self, Style, Value};

pub const PROG: &str = "thoron-adblock-update-check";
pub const DOC: &str = r#"Native ad-blocking list updates, checked end to end and offline (ROADMAP P5.15).

Each scenario starts the browser headless on a fresh throwaway profile (sandbox on) with the
ThoronNativeAdblock feature and `--thoron-adblock-lists-url-for-testing`, which points the list updater
at a local server (the browser accepts only loopback addresses there). The server hands out the
browser's own bundled lists, changed per scenario, and a page that keeps loading a probe script from a
test host that no shipped list blocks. Host-resolver rules send that host to the local server and make
every other host fail.

    good       easylist gains "||update-probe.test^": the update is used, and the probe is blocked
    shrunk     easylist is cut to one rule: refused ("shrank"), the previous engine stays
    allow-all  easylist gains "@@*" as well: refused, the previous engine stays
    web-page   a sign-in page instead of easylist: refused, the previous engine stays
    unblocks   every rule for the browser's known ad and tracker probes is dropped from every list: the
               whole update is refused, as the new engine would let known ads through
    restart    the "good" profile starts again with no list server: the saved engine blocks the probe
               from the start, and no list is downloaded (the next check is not due)
    due-one    (P5.56) after "good" each list is looked for again when its "! Expires:" line says; that
               profile starts again with only easylist's time passed: only easylist is downloaded
    interrupted      easylist is valid but very long, and the browser is killed while it reads the new
                     lists, as a list that crashed the parser would do: the check must already be on record
    after-interrupt  that profile starts again with a good update on offer: nothing is downloaded (or the
                     same crash would repeat at every start), the previous engine is in use, the browser
                     stays up

    thoron-adblock-update-check --browser <out>\thoron.exe --work <scratch dir>
Exit status 0 only when every scenario passes.
"#;

pub const MARKER: &str = "! thoron-list: ";
pub const PROBE_HOST: &str = "update-probe.test";
pub const PROBE_RULE: &str = "||update-probe.test^";
pub const STORE_DIR: &str = "Thoron Adblock";
pub const SCENARIOS: [&str; 6] = ["good", "shrunk", "allow-all", "web-page", "unblocks", "interrupted"];
/// How the state's result starts while new lists are being read (list_store.cc).
pub const INTERRUPTED: &str = "interrupted:";
/// Enough extra rules that reading the lists takes seconds.
pub const FILLER_RULES: usize = 400_000;
/// Words of the browser's probe requests (list_store.cc): "unblocks" drops every rule holding one.
pub const PROBE_WORDS: [&str; 12] = [
    "googlesyndication",
    "adsbygoogle",
    "doubleclick",
    "gpt.js",
    "amazon-adsystem",
    "apstag",
    "google-analytics",
    "analytics.js",
    "facebook.net",
    "fbevents",
    "ads-twitter",
    "uwt.js",
];
pub const REFUSED: [(&str, &str); 3] = [
    ("shrunk", "shrank from"),
    ("allow-all", "allows every request"),
    ("web-page", "a web page"),
];
/// These final probe attempts decide whether the probe is blocked.
pub const LAST_ATTEMPTS: i64 = 5;
/// Keep the page running this long after the update check finished.
pub const AFTER_UPDATE_S: u64 = 9;
pub const RESTART_S: u64 = 14;
pub const INTERVAL_MS: u64 = 1000;
pub const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron list update check</title>
<script>
let n = 0;
setInterval(() => {
  const i = n++;
  fetch("/tick?n=" + i).catch(() => {});
  const s = document.createElement("script");
  s.src = "http://%(host)s/probe.js?n=" + i;
  document.head.appendChild(s);
}, %(interval)d);
</script>
"#;

/// Lists by id, in the order they came.
pub type Lists = Vec<(String, String)>;

/// The text of list `id`.
pub fn list<'a>(lists: &'a Lists, id: &str) -> Option<&'a str> {
    lists.iter().find(|(k, _)| k == id).map(|(_, v)| v.as_str())
}

fn set(lists: &mut Lists, id: &str, text: String) {
    match lists.iter_mut().find(|(k, _)| k == id) {
        Some(slot) => slot.1 = text,
        None => lists.push((id.to_string(), text)),
    }
}

/// The bundled lists file, by list id (its "! thoron-list: <id>" lines).
pub fn split_lists(text: &str) -> Lists {
    let mut lists: Lists = Vec::new();
    let mut current: Option<String> = None;
    for line in py::splitlines(text, true) {
        if let Some(rest) = line.strip_prefix(MARKER) {
            let id = py::strip(rest).to_string();
            set(&mut lists, &id, String::new());
            current = Some(id);
        } else if let Some(id) = &current {
            if let Some(slot) = lists.iter_mut().find(|(k, _)| k == id) {
                slot.1.push_str(line);
            }
        }
    }
    lists
}

/// What the list server hands out in `scenario`. Err: the exception Python raised (no easylist, or a scenario it
/// does not know).
pub fn served_lists(bundled: &Lists, scenario: &str) -> Result<Lists, Crash> {
    if scenario == "restart" {
        return Ok(Vec::new());
    }
    let mut served = bundled.clone();
    let scenario = if scenario == "due-one" { "good" } else { scenario };
    let easylist = list(bundled, "easylist")
        .ok_or_else(|| Crash("KeyError: 'easylist'".into()))?
        .trim_end_matches('\n');
    let text = match scenario {
        "good" | "after-interrupt" => format!("{easylist}\n{PROBE_RULE}\n"),
        "interrupted" => {
            let filler: Vec<String> = (0..FILLER_RULES).map(|i| format!("||f{i}.filler.test^")).collect();
            format!("{easylist}\n{PROBE_RULE}\n{}\n", filler.join("\n"))
        }
        "shrunk" => format!("{PROBE_RULE}\n"),
        "allow-all" => format!("{easylist}\n@@*\n{PROBE_RULE}\n"),
        "web-page" => "<!doctype html><html><body>Sign in to use this Wi-Fi</body></html>\n".to_string(),
        "unblocks" => {
            for (id, text) in bundled {
                let kept: String = py::splitlines(text, true)
                    .into_iter()
                    .filter(|line| !PROBE_WORDS.iter().any(|w| line.contains(w)))
                    .collect();
                set(&mut served, id, kept);
            }
            format!(
                "{}\n{PROBE_RULE}\n",
                list(&served, "easylist").unwrap_or("").trim_end_matches('\n')
            )
        }
        other => return Err(Crash(format!("ValueError: {other}"))),
    };
    set(&mut served, "easylist", text);
    Ok(served)
}

/// How often a list asks to be looked for, in hours, as the browser reads it (engine.rs, list_update_hours): its
/// first "! Expires:" line near the top; from 12 hours to 14 days; 4 days without.
pub fn update_hours(text: &str) -> i64 {
    for line in text.split('\n').take(100) {
        let line = py::strip(line);
        if py::prefix(line, 10).to_lowercase() != "! expires:" {
            continue;
        }
        let rest = py::lstrip(&line[py::prefix(line, 10).len()..]);
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let number = rest[..digits].trim_start_matches('0');
        // a number past 0xFFFFFFFF (ten digits or more) asks for the default
        let n: u64 = if number.len() > 10 {
            u64::MAX
        } else {
            number.parse().unwrap_or(0)
        };
        if !(1..=0xFFFF_FFFF).contains(&n) {
            return 96;
        }
        let unit = py::lstrip(&rest[digits..]).chars().next();
        let hours = if matches!(unit, Some('h' | 'H')) {
            n as i64
        } else {
            n as i64 * 24
        };
        return hours.clamp(12, 14 * 24);
    }
    96
}

fn no_attribute(value: &Value, attribute: &str) -> Crash {
    Crash(format!(
        "AttributeError: '{}' object has no attribute '{attribute}'",
        value.type_name()
    ))
}

/// `(value or {})` of an object, as a dict to read.
fn or_empty(value: Option<&Value>) -> Result<Option<&Value>, Crash> {
    match value {
        None => Ok(None),
        Some(v) if !v.truthy() => Ok(None),
        Some(d) if d.is_map() => Ok(Some(d)),
        Some(other) => Err(no_attribute(other, "get")),
    }
}

/// After a check that downloaded every list: each is looked for again when its "! Expires:" says.
pub fn times_problems(state: Option<&Value>, served: &Lists) -> Result<Vec<String>, Crash> {
    let Some(state) = state.filter(|state| state.is_map()) else {
        return Ok(Vec::new());
    };
    let checked = state.get("last_check");
    let mut out = Vec::new();
    let Some(lists) = or_empty(state.get("lists"))? else {
        return Ok(out);
    };
    for (id, record) in lists.as_map().unwrap_or_default() {
        let id = id.to_string_lossy();
        let Some(text) = list(served, &id) else { continue };
        let checked = checked.and_then(num).ok_or_else(|| {
            Crash(format!(
                "TypeError: unsupported operand type(s) for +: '{}' and 'int'",
                checked.map_or("NoneType", Value::type_name)
            ))
        })?;
        let want = checked.plus(Num::Int(i128::from(update_hours(text) * 3600)));
        let got = or_empty(Some(record))?.and_then(|r| r.get("next"));
        let close = got
            .and_then(num)
            .is_some_and(|g| g.minus(want).abs().f64() <= 5.0 || g.minus(want).abs().f64().is_nan());
        if !close {
            out.push(format!(
                "{id} is looked for again at {}, not at {} as its Expires line says",
                got.map_or("None".to_string(), Value::py_str),
                want.text()
            ));
        }
    }
    Ok(out)
}

/// True when the page made enough attempts and none of the last `last` reached the server.
pub fn probe_blocked(seen: &[i64], made: i64, last: i64) -> bool {
    if made < last {
        return false;
    }
    !seen.iter().any(|n| *n >= made - last)
}

/// `state.get("result", "")`, which must be text.
fn result_of(state: &Value) -> Result<String, Crash> {
    match state.get("result") {
        None => Ok(String::new()),
        Some(Value::Str(text)) => Ok(text.to_string_lossy()),
        Some(other) => Err(Crash(format!(
            "TypeError: argument of type '{}' is not iterable",
            other.type_name()
        ))),
    }
}

/// The problems of one scenario, from the state file, whether the probe was blocked, the list downloads, whether
/// the browser stayed up and the lists asked for.
pub fn problems(
    scenario: &str,
    state: Option<&Value>,
    probe_blocked: bool,
    list_requests: usize,
    alive: bool,
    requested: &[String],
) -> Result<Vec<String>, Crash> {
    let Some(state) = state.filter(|state| state.is_map()) else {
        return Ok(vec!["no state file: the update check did not run".to_string()]);
    };
    let easylist = or_empty(state.get("lists"))?.and_then(|lists| lists.get("easylist"));
    let empty = Value::str("");
    let note = or_empty(easylist)?.and_then(|e| e.get("note")).unwrap_or(&empty);
    let note_text = note.as_str().unwrap_or("");
    let mut out = Vec::new();
    let refused = REFUSED.iter().find(|(s, _)| *s == scenario).map(|(_, reason)| *reason);
    match scenario {
        "good" => {
            if *note != Value::str("updated") {
                out.push(format!("easylist was not updated: {}", note.repr()));
            }
            if !probe_blocked {
                out.push("the probe is not blocked after the update".to_string());
            }
            if list_requests == 0 {
                out.push("no list was downloaded".to_string());
            }
        }
        _ if refused.is_some() => {
            let reason = refused.unwrap_or_default();
            if !(note_text.starts_with("kept: ") && note_text.contains(reason)) {
                out.push(format!(
                    "easylist was not refused for the expected reason: {}",
                    note.repr()
                ));
            }
            if probe_blocked {
                out.push("the probe is blocked: the refused list was used".to_string());
            }
        }
        "unblocks" => {
            if !result_of(state)?.contains("all kept: the new engine no longer blocks") {
                out.push("an update that stops blocking known ads was not refused".to_string());
            }
            if probe_blocked {
                out.push("the probe is blocked: the refused update was used".to_string());
            }
        }
        "restart" => {
            if list_requests > 0 {
                out.push(format!(
                    "{list_requests} list downloads on restart, though no check was due"
                ));
            }
            if !probe_blocked {
                out.push("the saved engine was not used: the probe is not blocked".to_string());
            }
        }
        "due-one" => {
            let mut sorted = requested.to_vec();
            sorted.sort();
            if sorted != ["easylist"] {
                out.push(format!(
                    "the lists downloaded were {}, not only easylist, whose time had come",
                    thoron_common::python::list(&sorted)
                ));
            }
            if !probe_blocked {
                out.push("the saved engine was not used: the probe is not blocked".to_string());
            }
            let next = or_empty(easylist)?.and_then(|e| e.get("next"));
            let late = match next.and_then(num) {
                None => true,
                Some(n) => n.f64() < py::now(),
            };
            if late {
                out.push(format!(
                    "easylist is not looked for again later: {}",
                    next.map_or("None".to_string(), Value::py_str)
                ));
            }
        }
        "interrupted" => {
            let result = result_of(state)?;
            if !result.starts_with(INTERRUPTED) {
                out.push(format!(
                    "the browser was not stopped while it read the new lists, or the check was not on record yet: {}",
                    py::repr(py::prefix(&result, 80))
                ));
            }
            if list_requests == 0 {
                out.push("no list was downloaded".to_string());
            }
        }
        "after-interrupt" => {
            if !alive {
                out.push("the browser did not stay up".to_string());
            }
            if list_requests > 0 {
                out.push(format!(
                    "{list_requests} list downloads right after an interrupted update: a list that crashes the \
                     parser would crash the browser again at every start"
                ));
            }
            if !result_of(state)?.starts_with(INTERRUPTED) {
                out.push("the record of the interrupted check is gone".to_string());
            }
            if probe_blocked {
                out.push("the probe is blocked: lists from the interrupted update were used".to_string());
            }
        }
        other => return Err(Crash(format!("ValueError: {other}"))),
    }
    Ok(out)
}

/// What the list server saw.
#[derive(Debug, Default)]
struct Seen {
    list_requests: usize,
    requested: Vec<String>,
    ticks: Vec<i64>,
    probes: Vec<i64>,
}

/// The local server: the lists, the test page, its ticks and the probe script, on 127.0.0.1.
pub struct ListServer {
    pub port: u16,
    pub lists: Lists,
    seen: Arc<Mutex<Seen>>,
    stopping: Arc<AtomicBool>,
    accepting: Option<JoinHandle<()>>,
}

impl ListServer {
    pub fn start(lists: Lists) -> std::io::Result<ListServer> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let port = listener.local_addr()?.port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let stopping = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(lists.clone());
        let (seen2, stopping2) = (Arc::clone(&seen), Arc::clone(&stopping));
        let accepting = thread::spawn(move || {
            for stream in listener.incoming() {
                if stopping2.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (seen, lists) = (Arc::clone(&seen2), Arc::clone(&shared));
                thread::spawn(move || handle(stream, &lists, &seen));
            }
        });
        Ok(ListServer {
            port,
            lists,
            seen,
            stopping,
            accepting: Some(accepting),
        })
    }

    fn seen<T>(&self, read: impl FnOnce(&Seen) -> T) -> T {
        let seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        read(&seen)
    }

    /// How many attempts the page made: the highest tick seen, plus one.
    pub fn made(&self) -> i64 {
        self.seen(|s| s.ticks.iter().max().copied().unwrap_or(-1) + 1)
    }

    pub fn probes(&self) -> Vec<i64> {
        self.seen(|s| s.probes.clone())
    }

    pub fn list_requests(&self) -> usize {
        self.seen(|s| s.list_requests)
    }

    pub fn requested(&self) -> Vec<String> {
        self.seen(|s| s.requested.clone())
    }
}

impl Drop for ListServer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        // wakes the accepting thread, which then sees that it is to stop
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
    }
}

/// `urllib.parse.unquote`: %XX decoded, as UTF-8 with what is no UTF-8 replaced.
fn unquote(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            let hex = |d: u8| (d as char).to_digit(16).unwrap_or(0) as u8;
            out.push(hex(b[i + 1]) * 16 + hex(b[i + 2]));
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `parse_qs(query).get(name, [default])[0]`.
fn query_value(query: &str, name: &str) -> Option<String> {
    for pair in query.split('&') {
        let Some((key, value)) = pair.split_once('=') else {
            continue;
        };
        if value.is_empty() {
            continue;
        }
        if unquote(&key.replace('+', " ")) == name {
            return Some(unquote(&value.replace('+', " ")));
        }
    }
    None
}

fn number(n: &str) -> i64 {
    if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) {
        n.parse().unwrap_or(i64::MAX)
    } else {
        -1
    }
}

/// `email.utils.formatdate(usegmt=True)`: "Wed, 03 Dec 2026 10:00:00 GMT" (thoron-qa's http_date: this crate
/// cannot use thoron-qa, which needs thoron-release, which needs this crate).
fn http_date(time: std::time::SystemTime) -> String {
    let secs = time
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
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

fn handle(mut stream: TcpStream, lists: &Lists, seen: &Mutex<Seen>) {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && !head.windows(2).any(|w| w == b"\n\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
        if head.len() > 65536 {
            break;
        }
    }
    let head = String::from_utf8_lossy(&head);
    let line = head.lines().next().unwrap_or("");
    let mut words = line.split_whitespace();
    let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or("/"));
    // send_response(): the status line, then the server's name and the date, as BaseHTTPRequestHandler writes them
    let status = |code: u16, reason: &str| {
        format!(
            "HTTP/1.0 {code} {reason}\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: {}\r\n",
            http_date(std::time::SystemTime::now())
        )
    };
    let respond = |stream: &mut TcpStream, response: &[u8]| {
        let _ = stream.write_all(response);
        let _ = stream.flush();
        let _ = stream.shutdown(Shutdown::Write);
    };
    let send = |stream: &mut TcpStream, code: u16, ctype: &str, body: &[u8]| {
        let reason = if code == 200 { "OK" } else { "Not Found" };
        let mut response = format!(
            "{}Content-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\r\n",
            status(code, reason),
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        respond(stream, &response);
    };
    if method != "GET" {
        // no do_<method>: send_error(501, "Unsupported method (%r)"), its page left out for HEAD
        let message = format!("Unsupported method ({})", thoron_common::python::repr(method));
        let escaped = message.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        let page = format!(
            "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
             <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
             <p>Error code: 501</p>\n        <p>Message: {escaped}.</p>\n        <p>Error code explanation: \
             501 - Server does not support this operation.</p>\n    </body>\n</html>\n"
        );
        let mut response = format!(
            "{}Connection: close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n",
            status(501, &message),
            page.len()
        )
        .into_bytes();
        if method != "HEAD" {
            response.extend_from_slice(page.as_bytes());
        }
        respond(&mut stream, &response);
        return;
    }
    // urlsplit: the path before "?" (and "#"), the query after it
    let target = target.split('#').next().unwrap_or("");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let path = if path.starts_with("//") {
        format!("/{}", path.trim_start_matches('/'))
    } else {
        path.to_string()
    };
    let n = query_value(query, "n").unwrap_or_else(|| "-1".to_string());
    let seen = |change: &dyn Fn(&mut Seen)| {
        let mut seen = seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        change(&mut seen);
    };
    if path == "/test.html" {
        let page = PAGE
            .replace("%(host)s", PROBE_HOST)
            .replace("%(interval)d", &INTERVAL_MS.to_string());
        send(&mut stream, 200, "text/html; charset=utf-8", page.as_bytes());
    } else if path == "/tick" {
        seen(&|s| s.ticks.push(number(&n)));
        send(&mut stream, 200, "text/plain", b"ok");
    } else if path == "/probe.js" {
        seen(&|s| s.probes.push(number(&n)));
        send(&mut stream, 200, "text/javascript", b"window.__probe = 1;");
    } else if let Some(id) = path.strip_prefix("/lists/").and_then(|rest| rest.strip_suffix(".txt")) {
        let id = id.to_string();
        seen(&|s| {
            s.list_requests += 1;
            s.requested.push(id.clone());
        });
        match list(lists, &id) {
            None => send(&mut stream, 404, "text/plain", b"not found"),
            Some(text) => send(&mut stream, 200, "text/plain; charset=utf-8", text.as_bytes()),
        }
    } else {
        send(&mut stream, 404, "text/plain", b"not found");
    }
}

fn launch(browser: &Path, profile: &Path, port: u16) -> Result<Child, Crash> {
    let args = [
        "--headless=new".to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--enable-features=ThoronNativeAdblock".into(),
        format!("--thoron-adblock-lists-url-for-testing=http://127.0.0.1:{port}/lists/"),
        format!("--host-resolver-rules=MAP {PROBE_HOST} 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"),
        format!("http://127.0.0.1:{port}/test.html"),
    ];
    let mut command = Command::new(browser);
    command.args(args).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        extern "C" {
            fn setsid() -> i32;
        }
        // SAFETY: setsid only changes the child's own session; it is async-signal-safe, as pre_exec asks.
        unsafe {
            command.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }
    command
        .spawn()
        .map_err(|e| crate::process::not_started(browser.as_os_str(), &e))
}

fn stop_browser(child: &mut Child) {
    #[cfg(windows)]
    {
        let pid = child.id().to_string();
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn killpg(group: i32, signal: i32) -> i32;
        }
        const SIGKILL: i32 = 9;
        // SAFETY: signals the process group the browser leads (its own session, made at launch).
        unsafe {
            killpg(child.id() as i32, SIGKILL);
        }
    }
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        if !matches!(child.try_wait(), Ok(None)) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    thread::sleep(Duration::from_secs(2));
}

fn state_file(profile: &Path) -> PathBuf {
    profile.join(STORE_DIR).join("state.json")
}

fn read_state(profile: &Path) -> Option<Value> {
    let text = py::read_text(&state_file(profile)).ok()?;
    pyjson::loads(&text).ok()
}

/// Sets the time `list_id` is looked for again a minute back, as if that time had come.
fn make_due(profile: &Path, list_id: &str) -> Result<(), Crash> {
    let path = state_file(profile);
    let text = py::read_text(&path).map_err(|e| e.crash())?;
    let mut state = pyjson::loads(&text).map_err(|e| Crash(format!("{}: {e}", e.qualified_name())))?;
    let record = state
        .get_mut("lists")
        .and_then(|lists| lists.get_mut(list_id))
        .filter(|record| record.is_map())
        .ok_or_else(|| Crash(format!("KeyError: {}", py::repr(list_id))))?;
    record.set("next", Value::Float(py::now() - 60.0));
    py::write_text(&path, &pyjson::dumps(&state, Style::default()))
        .map_err(|e| py::ReadError::Os(py::os_error(&e, &path)).crash())
}

/// Whether the state is still what it was: none yet, or the one before the start.
fn unchanged(now: &Option<Value>, before: &Option<Value>) -> bool {
    match (now, before) {
        (None, _) => true,
        (Some(now), Some(before)) => now == before,
        (Some(_), None) => false,
    }
}

/// One scenario on `profile`: the browser started against the list server, stopped, and the verdict.
pub fn run_scenario(
    browser: &Path,
    profile: &Path,
    bundled: &Lists,
    scenario: &str,
    timeout_s: u64,
) -> Result<Value, Crash> {
    let server = ListServer::start(served_lists(bundled, scenario)?).map_err(|e| Crash(format!("OSError: {e}")))?;
    let before = read_state(profile);
    let mut child = launch(browser, profile, server.port)?;
    let mut alive = true;
    if ["restart", "after-interrupt", "due-one"].contains(&scenario) {
        thread::sleep(Duration::from_secs(RESTART_S));
        alive = matches!(child.try_wait(), Ok(None));
    } else {
        // "interrupted": stop the browser the moment the check is on record, while it reads the new lists
        let pause = Duration::from_millis(if scenario == "interrupted" { 20 } else { 500 });
        let deadline = Instant::now() + Duration::from_secs(timeout_s);
        while Instant::now() < deadline && unchanged(&read_state(profile), &before) {
            thread::sleep(pause);
        }
        if scenario != "interrupted" {
            thread::sleep(Duration::from_secs(AFTER_UPDATE_S));
        }
    }
    stop_browser(&mut child);
    let state = read_state(profile);
    let (probes, made, requests, requested) = (
        server.probes(),
        server.made(),
        server.list_requests(),
        server.requested(),
    );
    let blocked = probe_blocked(&probes, made, LAST_ATTEMPTS);
    let mut found = problems(scenario, state.as_ref(), blocked, requests, alive, &requested)?;
    if scenario == "good" {
        found.extend(times_problems(state.as_ref(), &server.lists)?);
    }
    let result = match &state {
        Some(d) if d.is_map() => d.get("result").cloned().unwrap_or(Value::str("")),
        Some(other) if other.truthy() => return Err(no_attribute(other, "get")),
        _ => Value::str(""),
    };
    Ok(crate::dict! {
        "scenario" => scenario,
        "passed" => found.is_empty(),
        "problems" => found.into_iter().map(Value::from).collect::<Vec<_>>(),
        "alive" => alive,
        "probe_attempts" => Value::int(made),
        "probes_seen" => probes.len(),
        "probe_blocked" => blocked,
        "list_requests" => requests,
        "requested" => requested.into_iter().map(Value::from).collect::<Vec<_>>(),
        "result" => result,
    })
}

/// Every scenario, each on a throwaway profile in `work`.
pub fn run_all(browser: &Path, work: &Path, lists_file: &Path) -> Result<Vec<Value>, Crash> {
    let bundled = split_lists(&py::read_text(lists_file).map_err(|e| e.crash())?);
    if list(&bundled, "easylist").is_none() {
        return Err(Crash(format!(
            "{} has no list markers; build the browser with the marked lists first",
            lists_file.display()
        )));
    }
    std::fs::create_dir_all(work).map_err(|e| py::ReadError::Os(py::os_error(&e, work)).crash())?;
    let mut results = Vec::new();
    for scenario in SCENARIOS {
        let profile = py::mkdtemp(&format!("update-{scenario}-"), Some(work))
            .map_err(|e| py::ReadError::Os(py::os_error(&e, work)).crash())?;
        let ran = (|| -> Result<(), Crash> {
            results.push(run_scenario(browser, &profile, &bundled, scenario, 120)?);
            if scenario == "good" {
                results.push(run_scenario(browser, &profile, &bundled, "restart", 120)?);
                make_due(&profile, "easylist")?;
                results.push(run_scenario(browser, &profile, &bundled, "due-one", 120)?);
            }
            if scenario == "interrupted" {
                results.push(run_scenario(browser, &profile, &bundled, "after-interrupt", 120)?);
            }
            Ok(())
        })();
        py::rmtree_quiet(&profile);
        ran?;
    }
    Ok(results)
}

/// The program: its command line, every scenario, the results and the verdict.
pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let parser = Parser::new(
        PROG,
        DOC,
        vec![
            Opt::value("--browser").required(),
            Opt::value("--work")
                .required()
                .help("scratch folder for the throwaway profiles"),
            Opt::value("--lists").help("bundled lists (default: thoron_adblock_lists.txt next to it)"),
        ],
    );
    let a = match parser.parse(argv) {
        Ok(a) => a,
        Err(exit) => return stop(exit.into(), out, err),
    };
    let browser = py::path(a.get("browser").unwrap_or_default());
    let lists_file = match a.get("lists") {
        Some(lists) => py::path(lists),
        None => browser
            .parent()
            .unwrap_or(Path::new(""))
            .join("thoron_adblock_lists.txt"),
    };
    let results = match run_all(&browser, &py::path(a.get("work").unwrap_or_default()), &lists_file) {
        Ok(results) => results,
        Err(crash) => return crashed(crash, err),
    };
    let ok = results.iter().all(|r| r.get("passed").is_some_and(Value::truthy));
    let _ = writeln!(
        out,
        "{}",
        pyjson::dumps(&Value::List(results), Style::default().indent(2))
    );
    let _ = writeln!(out, "LIST UPDATE CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    u8::from(!ok)
}
