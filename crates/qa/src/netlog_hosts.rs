// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-linux netlog-hosts` (which outside hosts a fresh profile contacts on its own, what asks for
//! each and when, ROADMAP S.10, S.15) that other checks use: the reading of a network log into its requests, the
//! names it only looked up and the connections it opened ahead (`digest`), and the preferences a profile starts
//! with (`seed_prefs`). What the reading prints is made to be published: queries are dropped, extension and
//! component ids are replaced by <id>, and an address of the local network is not shown.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::OnceLock;

use indexmap::IndexMap;
use regex::Regex;
use thoron_common::pyjson::{json, Map, Value};

use crate::error::{Error, Result};
use crate::files;
use crate::py;

/// The names of the local machine.
pub const LOCAL: [&str; 4] = ["127.0.0.1", "localhost", "::1", "[::1]"];

/// What an address of the local network is shown as.
pub const LOCAL_NETWORK: &str = "(local network address)";

/// What a name without a dot (other than "wpad") is shown as.
pub const SINGLE_LABEL: &str = "(single-label name)";

/// The events read besides a request's own: a name looked up, and the start of a connection.
pub const OTHER_EVENTS: [&str; 2] = ["HOST_RESOLVER_MANAGER_REQUEST", "HTTP_STREAM_JOB_CONTROLLER"];

/// The traffic annotations whose names are shown (Chromium's callers of the network, and Thoron's own two).
pub const ANNOTATION_NAMES: [&str; 29] = [
    "aim_eligibility_fetch",
    "blink_resource_loader",
    "certificate_verifier_url_loader",
    "chrome_variations_service",
    "cws_fetch_item_snippet",
    "dns_over_https",
    "domain_reliability_report_upload",
    "extension_crx_fetcher",
    "extension_manifest_fetcher",
    "gaia_auth_list_accounts",
    "gcm_checkin",
    "gcm_registration",
    "hintsfetcher_gethintsrequest",
    "intranet_redirect_detector",
    "logo_service",
    "metrics_report_uma",
    "network_time_component",
    "ntp_custom_background",
    "omnibox_suggest",
    "omnibox_zerosuggest",
    "one_google_bar_service",
    "optimization_guide_model",
    "optimization_guide_model_download",
    "safe_browsing_v4_get_hash",
    "safe_browsing_v4_update",
    "translate_url_fetcher",
    "update_client",
    "thoron_adblock_lists",
    "thoron_mail_feed",
];

/// `annotation_hash()`: the number Chromium's network log gives for a traffic annotation's name.
pub fn annotation_hash(name: &str) -> i64 {
    let mut value: i64 = 0;
    for byte in name.bytes() {
        value = (value * 31 + i64::from(byte)) % 138_003_713;
    }
    value
}

/// `ANNOTATIONS`: the name of each number, for the names of [`ANNOTATION_NAMES`].
pub fn annotations() -> &'static IndexMap<i64, String> {
    static TABLE: OnceLock<IndexMap<i64, String>> = OnceLock::new();
    TABLE.get_or_init(|| {
        ANNOTATION_NAMES
            .iter()
            .map(|name| (annotation_hash(name), name.to_string()))
            .collect()
    })
}

fn tail_re() -> &'static Regex {
    static TAIL: OnceLock<Regex> = OnceLock::new();
    TAIL.get_or_init(|| {
        Regex::new(r#""source":\{"id":\d+,"start_time":"\d+","type":(\d+)\},"time":"\d+","type":(\d+)\}$"#)
            .expect("a valid pattern")
    })
}

fn request_url_re() -> &'static Regex {
    static URL: OnceLock<Regex> = OnceLock::new();
    URL.get_or_init(|| Regex::new(r"^(?:https?|wss?)://([^/?#]*)([^?#]*)").expect("a valid pattern"))
}

fn scheme_re() -> &'static Regex {
    static SCHEME: OnceLock<Regex> = OnceLock::new();
    SCHEME.get_or_init(|| Regex::new(r"^[a-z][a-z0-9+.-]*://").expect("a valid pattern"))
}

/// `[a-z0-9]` without regard to case, as Python's `re` reads it (four letters outside ASCII fold into it).
fn alnum_ci(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '\u{130}' | '\u{131}' | '\u{17f}' | '\u{212a}')
}

/// `[a-p]` without regard to case, as Python's `re` reads it.
fn a_to_p_ci(c: char) -> bool {
    matches!(c.to_ascii_lowercase(), 'a'..='p') || matches!(c, '\u{130}' | '\u{131}' | '\u{212a}')
}

/// `_ID.sub(replacement, text)`, `_ID` being `(?i)(?<![a-z0-9])[a-p]{32}(?:_[0-9_]+)?(?![a-z0-9])`: an extension's
/// or component's id (32 letters a to p), with a version after it, replaced.
pub fn sub_ids(text: &str, replacement: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let free_after = |at: usize| at >= chars.len() || !alnum_ci(chars[at]);
    let digit_or_bar = |c: char| c.is_ascii_digit() || c == '_';
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let fits = (i == 0 || !alnum_ci(chars[i - 1]))
            && i + 32 <= chars.len()
            && chars[i..i + 32].iter().all(|c| a_to_p_ci(*c));
        let mut end = None;
        if fits {
            let j = i + 32;
            // (?:_[0-9_]+)? greedy, given back one at a time until what follows is not a letter or digit
            if j + 1 < chars.len() && chars[j] == '_' && digit_or_bar(chars[j + 1]) {
                let mut k = j + 1;
                while k < chars.len() && digit_or_bar(chars[k]) {
                    k += 1;
                }
                end = (j + 2..=k).rev().find(|e| free_after(*e));
            }
            if end.is_none() && free_after(j) {
                end = Some(j);
            }
        }
        match end {
            Some(e) => {
                out.push_str(replacement);
                i = e;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// `ipaddress.ip_address(text)`: an IPv4 or IPv6 address (IPv6 with a zone after `%`); None for anything else.
fn ip_address(text: &str) -> Option<IpAddr> {
    if let Ok(v4) = text.parse::<Ipv4Addr>() {
        return Some(IpAddr::V4(v4));
    }
    let (address, zone) = match text.split_once('%') {
        Some((address, zone)) => (address, Some(zone)),
        None => (text, None),
    };
    if zone.is_some_and(|zone| zone.is_empty() || zone.contains('%')) {
        return None;
    }
    address.parse::<Ipv6Addr>().ok().map(IpAddr::V6)
}

fn v4_in(address: Ipv4Addr, network: [u8; 4], prefix: u32) -> bool {
    let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
    u32::from(address) & mask == u32::from(Ipv4Addr::from(network)) & mask
}

fn v6_in(address: Ipv6Addr, network: &str, prefix: u32) -> bool {
    let network: Ipv6Addr = network.parse().unwrap_or(Ipv6Addr::UNSPECIFIED);
    let mask = if prefix == 0 { 0 } else { u128::MAX << (128 - prefix) };
    u128::from(address) & mask == u128::from(network) & mask
}

/// `IPv4Address.is_private` of Python 3.12.
fn v4_private(a: Ipv4Addr) -> bool {
    const PRIVATE: [([u8; 4], u32); 14] = [
        ([0, 0, 0, 0], 8),
        ([10, 0, 0, 0], 8),
        ([127, 0, 0, 0], 8),
        ([169, 254, 0, 0], 16),
        ([172, 16, 0, 0], 12),
        ([192, 0, 0, 0], 24),
        ([192, 0, 0, 170], 31),
        ([192, 0, 2, 0], 24),
        ([192, 168, 0, 0], 16),
        ([198, 18, 0, 0], 15),
        ([198, 51, 100, 0], 24),
        ([203, 0, 113, 0], 24),
        ([240, 0, 0, 0], 4),
        ([255, 255, 255, 255], 32),
    ];
    const EXCEPTIONS: [([u8; 4], u32); 2] = [([192, 0, 0, 9], 32), ([192, 0, 0, 10], 32)];
    PRIVATE.iter().any(|(n, p)| v4_in(a, *n, *p)) && !EXCEPTIONS.iter().any(|(n, p)| v4_in(a, *n, *p))
}

/// `IPv6Address.is_private` of Python 3.12 (an IPv4-mapped address as its IPv4 address).
fn v6_private(a: Ipv6Addr) -> bool {
    const PRIVATE: [(&str, u32); 11] = [
        ("::1", 128),
        ("::", 128),
        ("::ffff:0:0", 96),
        ("64:ff9b:1::", 48),
        ("100::", 64),
        ("2001::", 23),
        ("2001:db8::", 32),
        ("2002::", 16),
        ("3fff::", 20),
        ("fc00::", 7),
        ("fe80::", 10),
    ];
    const EXCEPTIONS: [(&str, u32); 6] = [
        ("2001:1::1", 128),
        ("2001:1::2", 128),
        ("2001:3::", 32),
        ("2001:4:112::", 48),
        ("2001:20::", 28),
        ("2001:30::", 28),
    ];
    PRIVATE.iter().any(|(n, p)| v6_in(a, n, *p)) && !EXCEPTIONS.iter().any(|(n, p)| v6_in(a, n, *p))
}

/// The IPv4 address an IPv6 address maps (::ffff:a.b.c.d), as `ipv4_mapped` gives it.
fn mapped(a: Ipv6Addr) -> Option<Ipv4Addr> {
    let n = u128::from(a);
    (n >> 32 == 0xffff).then(|| Ipv4Addr::from((n & 0xffff_ffff) as u32))
}

/// `_clean()`: "https://host:443" and "host:443" are "host"; empty for the local machine; an address of the local
/// network is [`LOCAL_NETWORK`].
pub fn clean(host: &str) -> String {
    let lower = host.to_lowercase();
    let without_scheme = scheme_re().replace(&lower, "");
    let mut host = without_scheme.split('/').next().unwrap_or("").to_string();
    if let Some(rest) = host.strip_prefix('[') {
        // "[::1]:443"
        host = rest.split(']').next().unwrap_or("").to_string();
    } else if host.matches(':').count() == 1 {
        host = host.split(':').next().unwrap_or("").to_string();
    }
    let host = host.trim_matches('.').to_string();
    if host.is_empty() || LOCAL.contains(&host.as_str()) {
        return String::new();
    }
    let Some(address) = ip_address(&host) else {
        return host;
    };
    let (loopback, unspecified, private, link_local) = match address {
        IpAddr::V4(a) => (
            a.is_loopback(),
            a.is_unspecified(),
            v4_private(a),
            v4_in(a, [169, 254, 0, 0], 16),
        ),
        IpAddr::V6(a) => match mapped(a) {
            Some(v4) => (
                v4.is_loopback(),
                v4.is_unspecified(),
                v4_private(v4),
                v4_in(v4, [169, 254, 0, 0], 16),
            ),
            None => (
                a.is_loopback(),
                a.is_unspecified(),
                v6_private(a),
                v6_in(a, "fe80::", 10),
            ),
        },
    };
    if loopback || unspecified {
        return String::new();
    }
    if private || link_local {
        LOCAL_NETWORK.to_string()
    } else {
        host
    }
}

/// `path_shown()`: a request's path as it can be published: ids gone, long opaque parts shortened.
pub fn path_shown(path: &str) -> String {
    let parts: Vec<String> = path
        .split('/')
        .map(|part| sub_ids(part, "<id>"))
        .map(|part| {
            if part.chars().count() <= 48 {
                part
            } else {
                "<...>".to_string()
            }
        })
        .collect();
    let shown = parts.join("/");
    if shown.is_empty() {
        "/".into()
    } else {
        shown
    }
}

/// `_url_parts()`: the host (empty for the local machine and for what is not a web address) and the path of an
/// address (`str(url or "")`).
pub fn url_parts(url: Option<&Value>) -> (String, String) {
    let text = match url {
        Some(value) if py::truthy(value) => py::str(value),
        _ => String::new(),
    };
    match request_url_re().captures(&text) {
        Some(m) => {
            let authority = &m[1];
            let host = authority.rsplit('@').next().unwrap_or(authority);
            (clean(host), m[2].to_string())
        }
        None => (String::new(), String::new()),
    }
}

/// A value as a key of a Python dict: numbers and booleans by value (1 == 1.0 == True), texts, None; None for a
/// list or an object (Python cannot hash those).
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
enum Key {
    Null,
    Int(i128),
    Float(u64),
    Text(thoron_common::pyjson::Text),
}

fn key(value: &Value) -> Option<Key> {
    match value {
        Value::Null => Some(Key::Null),
        Value::Bool(b) => Some(Key::Int(i128::from(*b))),
        // an int past 128 bits is taken as the float nearest it
        Value::Int(digits) => Some(match digits.parse::<i128>() {
            Ok(i) => Key::Int(i),
            Err(_) => Key::Float(digits.parse::<f64>().unwrap_or(f64::NAN).to_bits()),
        }),
        Value::Float(x) => {
            let x = *x;
            if x.is_finite() && x.fract() == 0.0 && x.abs() < 1.7e38 {
                Some(Key::Int(x as i128))
            } else {
                Some(Key::Float(x.to_bits()))
            }
        }
        Value::Str(s) => Some(Key::Text(s.clone())),
        Value::List(_) | Value::Map(_) => None,
    }
}

fn object(value: Option<&Value>) -> Map {
    match value {
        Some(Value::Map(map)) => map.clone(),
        _ => Map::new(),
    }
}

/// A value used as a dict's key: Python's TypeError for one that does not hash.
fn key_of(value: &Value) -> Result<Key> {
    key(value).ok_or_else(|| Error::Type(format!("unhashable type: '{}'", value.type_name())))
}

/// `constants.get(name, {})`, with Python's get on the log's constants.
fn constant(constants: &Value, name: &str) -> Result<Value> {
    Ok(py::get_of(constants, name)?.cloned().unwrap_or_else(|| json!({})))
}

/// `{v: k for k, v in constants.get(name, {}).items()}` of a table of the log's constants.
fn names_of(constants: &Value, name: &str) -> Result<HashMap<Key, String>> {
    let table = constant(constants, name)?;
    let Value::Map(pairs) = &table else {
        return Err(Error::Attribute(format!(
            "'{}' object has no attribute 'items'",
            table.type_name()
        )));
    };
    let mut out = HashMap::new();
    for (k, v) in pairs.iter() {
        out.insert(key_of(v)?, k.to_string_lossy());
    }
    Ok(out)
}

/// `events()`: the log's constants, then its events one by one. Events that are neither a request's, a name
/// look-up nor the start of a connection are skipped unparsed (most of a log is QUIC packets); a line cut off
/// mid-way is skipped.
pub struct Events<'a> {
    pub constants: Value,
    lines: std::vec::IntoIter<&'a str>,
    wanted_source: Option<Value>,
    wanted_types: Vec<Value>,
    first: bool,
}

/// The log's constants and its events (see [`Events`]).
pub fn events(log_text: &str) -> Events<'_> {
    let start = log_text.find("\"events\"").unwrap_or(0);
    let head = format!(
        "{}}}",
        log_text[..start].trim_end_matches(py::is_space).trim_end_matches(',')
    );
    // `json.loads(...).get("constants", {})`: what the log holds there, of any type
    let constants = match py::loads(&head) {
        Ok(top) => top.get("constants").cloned().unwrap_or_else(|| json!({})),
        _ => json!({}),
    };
    Events {
        constants,
        lines: py::splitlines(&log_text[start..]).into_iter(),
        wanted_source: None,
        wanted_types: Vec::new(),
        first: true,
    }
}

impl Events<'_> {
    /// What the generator does once it is resumed after its constants: the request source and the other event
    /// types it parses, read with Python's get (the types must hash: they make a set).
    pub fn begin(&mut self) -> Result<()> {
        // None (missing, or null) leaves every line to be parsed
        self.wanted_source = py::get_of(&constant(&self.constants, "logSourceType")?, "URL_REQUEST")?
            .filter(|v| !v.is_null())
            .cloned();
        let types = constant(&self.constants, "logEventTypes")?;
        let mut wanted = Vec::new();
        for name in OTHER_EVENTS {
            let t = py::get_of(&types, name)?.cloned().unwrap_or(Value::Null);
            key_of(&t)?;
            wanted.push(t);
        }
        self.wanted_types = wanted;
        Ok(())
    }
}

impl Iterator for Events<'_> {
    type Item = Map;

    fn next(&mut self) -> Option<Map> {
        for line in self.lines.by_ref() {
            let mut line = py::strip(line).trim_end_matches(',');
            if let Some(rest) = line.strip_suffix(']') {
                line = rest;
            }
            if !line.starts_with('{') {
                continue;
            }
            if let (Some(wanted), false) = (&self.wanted_source, self.first) {
                if let Some(tail) = tail_re().captures(line) {
                    let source = tail[1].parse::<i64>().ok();
                    let kind = tail[2].parse::<i64>().ok();
                    if let (Some(source), Some(kind)) = (source, kind) {
                        let other_source = !py::eq(&json!(source), wanted);
                        let other_kind = !self.wanted_types.iter().any(|t| py::eq(&json!(kind), t));
                        if other_source && other_kind {
                            continue;
                        }
                    }
                }
            }
            let Some(event) = py::loads(line).ok().and_then(Value::into_object) else {
                continue;
            };
            if event.get("source").is_some_and(Value::is_object) && event.contains_key("type") {
                self.first = false;
                return Some(event);
            }
        }
        None
    }
}

/// `int(x)` of a log's value: a text as Python reads it, a number cut to its whole part; None where Python raises
/// the TypeError or ValueError the parser skips an event for, and Python's OverflowError (not caught there) for an
/// infinite float.
fn int_of(value: &Value) -> Result<Option<i64>> {
    Ok(match value {
        Value::Str(s) => s.as_str().and_then(py::int),
        Value::Bool(b) => Some(i64::from(*b)),
        // an int past 64 bits is held to the range of i64
        Value::Int(_) => value.int_value(),
        Value::Float(x) if x.is_infinite() => {
            return Err(Error::Overflow("cannot convert float infinity to integer".into()))
        }
        Value::Float(x) => x.is_finite().then(|| x.trunc() as i64),
        _ => None,
    })
}

/// `float(x)` of a log's value; None where Python raises.
fn float_of(value: &Value) -> Option<f64> {
    match value {
        Value::Str(s) => s.as_str().and_then(thoron_common::python::float),
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Int(_) | Value::Float(_) => value.as_f64(),
        _ => None,
    }
}

/// The time an event's ticks start from: the first event's ticks, or the launch.
#[derive(Clone, Copy)]
enum Zero {
    Ticks(i64),
    Float(f64),
}

impl Zero {
    /// `round((ticks - zero) / 1000, 1)`.
    fn seconds(self, ticks: i64) -> f64 {
        let elapsed = match self {
            Zero::Ticks(zero) => (i128::from(ticks) - i128::from(zero)) as f64,
            Zero::Float(zero) => ticks as f64 - zero,
        };
        py::round(elapsed / 1000.0, 1)
    }
}

struct Source {
    annotation: Value,
    request: Option<usize>,
}

/// `digest(log_text, names, launched)`: the requests of a log, the names it only looked up and the connections it
/// opened ahead of a request, as {"requests": [...], "lookups": {...}, "preconnects": [...]}. `names` adds
/// annotation names to [`annotations`]; `launched` is when the browser was started (seconds since 1970): without
/// it, times count from the log's first event.
pub fn digest(log_text: &str, names: Option<&HashMap<i64, String>>, launched: Option<f64>) -> Result<Value> {
    let mut known: HashMap<Key, String> = annotations()
        .iter()
        .map(|(n, name)| (Key::Int(i128::from(*n)), name.clone()))
        .collect();
    for (n, name) in names.into_iter().flatten() {
        known.insert(Key::Int(i128::from(*n)), name.clone());
    }
    let mut stream = events(log_text);
    let constants = stream.constants.clone();
    // the tables, in Python's order, each with Python's errors for a log of another shape
    let type_name = names_of(&constants, "logEventTypes")?;
    let source_name = names_of(&constants, "logSourceType")?;
    let error_name = names_of(&constants, "netError")?;
    let begin = py::get_of(&constant(&constants, "logEventPhase")?, "PHASE_BEGIN")?
        .cloned()
        .unwrap_or(json!(1));
    stream.begin()?;
    let mut zero: Option<Zero> = None;
    let mut state: HashMap<Option<Key>, Source> = HashMap::new();
    let mut requests: Vec<Map> = Vec::new();
    let mut looked: IndexMap<String, i64> = IndexMap::new();
    let mut ahead: Vec<Value> = Vec::new();
    let empty = String::new();
    for event in stream.by_ref() {
        let Some(ticks) = int_of(event.get("time").unwrap_or(&json!(0)))? else {
            continue;
        };
        let zero = *zero.get_or_insert_with(
            || match (launched, constants.get("timeTickOffset").and_then(float_of)) {
                (Some(launched), Some(offset)) => Zero::Float(launched * 1000.0 - offset),
                _ => Zero::Ticks(ticks),
            },
        );
        // `type_name.get(event["type"], "")`
        let kind = match event.get("type") {
            Some(t) => type_name.get(&key_of(t)?).unwrap_or(&empty),
            None => &empty,
        };
        let params = object(event.get("params"));
        let is_begin = py::eq_of(event.get("phase"), &begin);
        if kind == "HOST_RESOLVER_MANAGER_REQUEST" {
            if let (true, Some(Value::Str(host))) = (is_begin, params.get("host")) {
                let host = clean(&host.to_string_lossy());
                if !host.is_empty() {
                    let shown = if host.contains('.') || host == "wpad" || host == LOCAL_NETWORK {
                        host
                    } else {
                        SINGLE_LABEL.to_string()
                    };
                    *looked.entry(shown).or_insert(0) += 1;
                }
            }
            continue;
        }
        if kind == "HTTP_STREAM_JOB_CONTROLLER" {
            if is_begin && matches!(params.get("is_preconnect"), Some(Value::Bool(true))) {
                let host = url_parts(params.get("url")).0;
                if !host.is_empty() {
                    ahead.push(json!({"host": host, "at": zero.seconds(ticks)}));
                }
            }
            continue;
        }
        let source = object(event.get("source"));
        // `source_name.get(event["source"].get("type"))`
        let source_type = source_name.get(&key_of(source.get("type").unwrap_or(&Value::Null))?);
        if source_type.map(String::as_str) != Some("URL_REQUEST") {
            continue;
        }
        let id = Some(key_of(source.get("id").unwrap_or(&Value::Null))?);
        let mine = state.entry(id).or_insert(Source {
            annotation: Value::Null,
            request: None,
        });
        if kind == "REQUEST_ALIVE" && is_begin {
            mine.annotation = params.get("traffic_annotation").cloned().unwrap_or(Value::Null);
        } else if kind == "URL_REQUEST_START_JOB" && is_begin {
            // a redirect starts the next job
            mine.request = None;
            let (host, path) = url_parts(params.get("url"));
            if !host.is_empty() {
                let number = &mine.annotation;
                // `names.get(number, f"annotation {number}")`
                let asked_by = known
                    .get(&key_of(number)?)
                    .cloned()
                    .unwrap_or_else(|| format!("annotation {}", py::str(number)));
                let method = params.get("method").map(py::str).unwrap_or_default();
                let initiator = sub_ids(&params.get("initiator").map(py::str).unwrap_or_default(), "<id>");
                let request = json!({"host": host, "at": zero.seconds(ticks), "asked_by": asked_by,
                                     "method": method, "path": path_shown(&path), "initiator": initiator,
                                     "sent": false, "answer": ""});
                if let Some(request) = request.into_object() {
                    requests.push(request);
                }
                mine.request = Some(requests.len() - 1);
            }
        } else if let Some(index) = mine.request {
            let request = &mut requests[index];
            if kind.ends_with("SEND_REQUEST_HEADERS") {
                request.insert("sent".into(), Value::Bool(true));
            } else if kind == "HTTP_TRANSACTION_READ_RESPONSE_HEADERS" && py::truthy_of(params.get("headers")) {
                // `str(params["headers"][0]).split(" ")`
                let first = py::str(&py::subscript(
                    params.get("headers").unwrap_or(&Value::Null),
                    &json!(0),
                )?);
                let status: Vec<&str> = first.split(' ').collect();
                let answer = if status.len() > 1 { status[1] } else { status[0] };
                request.insert("answer".into(), json!(answer));
            } else if py::truthy_of(params.get("net_error")) && !py::truthy_of(request.get("answer")) {
                let error = params.get("net_error").cloned().unwrap_or(Value::Null);
                let name = error_name
                    .get(&key_of(&error)?)
                    .cloned()
                    .unwrap_or_else(|| py::str(&error));
                request.insert("answer".into(), json!(name));
            }
        }
    }
    let asked: Vec<String> = requests
        .iter()
        .map(|r| r.get("host").map(py::str).unwrap_or_default())
        .collect();
    let lookups: Map = looked
        .into_iter()
        .filter(|(host, _)| !asked.contains(host))
        .map(|(host, n)| (host, json!(n)))
        .collect();
    Ok(json!({"requests": requests, "lookups": lookups, "preconnects": ahead}))
}

/// `seed_prefs(profile, prefs)`: preferences a profile starts with ("a.b.c" names a value inside dictionaries), as
/// a changed default would give them: written before the browser first runs.
pub fn seed_prefs(profile: &Path, prefs: &Map) -> Result<()> {
    let mut tree = Map::new();
    for (name, value) in prefs {
        let parts = name.split(".");
        let Some((last, parents)) = parts.split_last() else {
            continue;
        };
        let mut node = &mut tree;
        for part in parents {
            let child = node.entry(part).or_insert_with(|| Value::Map(Map::new()));
            node = match child {
                Value::Map(map) => map,
                other => {
                    return Err(Error::Value(format!(
                        "{} names a value inside {}, which is not a dictionary",
                        name.repr(),
                        py::repr(other)
                    )))
                }
            };
        }
        node.insert(last.clone(), value.clone());
    }
    let folder = profile.join("Default");
    std::fs::create_dir_all(&folder)?;
    files::write_text(&folder.join("Preferences"), &py::dumps(&Value::Map(tree)))?;
    Ok(())
}
