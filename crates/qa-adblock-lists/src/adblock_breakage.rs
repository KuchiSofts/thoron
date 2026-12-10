// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-lists adblock-breakage`: native ad blocking, breakage on popular sites (ROADMAP P5.17; design
//! section 9). `list` picks the sites from a Tranco list (their home pages fetched over HTTPS); `run` loads them with
//! uBlock Origin alone, the native engine alone and both, and flags a site where the native configuration does worse
//! (twice in a row); `inner` finds one page beyond each home page; `time` measures load times on the real
//! network. Online, with throwaway profiles. The whole text and the command lines: [`crate::texts::BREAKAGE_DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use thoron_common::pyint::{Int, Num};
use thoron_common::pyjson::{json, Map, Text, Value};
use thoron_common::python;
use thoron_qa::adblock_site_switch_check::{devtools_port, open, settings_call};
use thoron_qa::cdp::{Pump, WebSocket};
use thoron_qa::error::{Error, Result};
use thoron_qa::{bench, http, py};

use crate::common::{self, float, get, items, number_of};
use crate::texts::BREAKAGE_INNER_LINK_JS as INNER_LINK_JS;
use thoron_qa::adblock_proof::settle;

pub const MODES: [&str; 3] = ["ubo", "native", "native+ubo"];
pub const REFERENCE: &str = "ubo";
pub const LOAD_TIMEOUT_S: f64 = 30.0;
pub const QUIET_AFTER_LOAD_S: f64 = 3.0;
/// Script errors beyond uBlock Origin's before a site is flagged.
pub const MORE_ERRORS: i64 = 2;
/// Flagged below this share of uBlock Origin's text.
pub const LESS_TEXT: f64 = 0.7;
/// Pages with less text than this are not compared on text.
pub const MIN_TEXT: i64 = 200;
/// The second-level parts under which a registrable name has three labels (a small, common subset of the public
/// suffix list; enough to tell first-party from third-party requests on these sites).
pub const TWO_PART_SUFFIXES: [&str; 27] = [
    "co.uk", "org.uk", "ac.uk", "gov.uk", "com.au", "net.au", "org.au", "co.jp", "ne.jp", "or.jp", "com.br", "com.cn",
    "com.tr", "co.in", "co.kr", "com.mx", "co.za", "com.tw", "com.hk", "com.sg", "co.nz", "com.ar", "com.ua", "co.il",
    "com.vn", "com.my", "co.id",
];
pub const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                              Chrome/158.0.0.0 Safari/537.36";
pub const MIN_PAGE_BYTES: usize = 20000;
/// Domains that pass the page rule but are not sites people visit, each with its reason.
pub const EXCLUDED: [(&str, &str); 1] = [(
    "astrumu.io",
    "its page names no product or company; ranked by traffic from software, not visits",
)];
pub const UBO_READY_TIMEOUT_S: f64 = 180.0;
/// The readiness page for uBlock Origin: one ad script and one tracker image on real hosts.
pub const PROBE: &[u8] = b"<!doctype html><title>probe</title>\
    <script src=\"https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js\"></script>\
    <img src=\"https://www.google-analytics.com/collect?v=1\" alt=\"\">";
pub const TEXT_LENGTH_JS: &str = "document.body ? document.body.innerText.length : 0";
/// The time from the start of the navigation to the end of the load event, in ms; 0 when there is none.
pub const LOAD_MS_JS: &str = "(() => { const n = performance.getEntriesByType('navigation')[0]; return n && \
                              n.loadEventEnd > 0 ? Math.round(n.loadEventEnd - n.startTime) : 0; })()";

/// The registrable part of a host name (an IP address as it is).
pub fn site_of(host: &str) -> String {
    let host = host.to_lowercase();
    let host = host.trim_end_matches('.');
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    let address = ADDRESS.get_or_init(|| Regex::new(r"^(?:[\d.]+|\[[0-9a-f:]+\])$").expect("a valid pattern"));
    if address.is_match(host) {
        return host.to_string();
    }
    let labels: Vec<&str> = host.split('.').collect();
    let last_two = labels[labels.len().saturating_sub(2)..].join(".");
    let n = if labels.len() >= 3 && TWO_PART_SUFFIXES.contains(&last_two.as_str()) {
        3
    } else {
        2
    };
    labels[labels.len().saturating_sub(n)..].join(".")
}

/// A Tranco CSV (`rank,domain`), the domains in rank order.
pub fn read_tranco(text: &str) -> Vec<String> {
    let mut rows: Vec<(i64, String)> = Vec::new();
    for line in py::splitlines(text) {
        if let Some((rank, domain)) = line.split_once(',') {
            let rank = py::strip(rank);
            if !rank.is_empty() && rank.chars().all(|c| c.is_ascii_digit()) {
                if let Some(rank) = py::int(rank) {
                    rows.push((rank, py::strip(domain).to_lowercase()));
                }
            }
        }
    }
    rows.sort();
    rows.into_iter().map(|(_, d)| d).collect()
}

/// The page's title, its character references replaced, without the white space around it.
pub fn page_title(body: &[u8]) -> String {
    static TITLE: OnceLock<regex::bytes::Regex> = OnceLock::new();
    let title = TITLE.get_or_init(|| regex::bytes::Regex::new(r"(?i-u)<title[^>]*>([^<]*)").expect("a valid pattern"));
    match title.captures(body) {
        Some(m) => py::strip(&crate::html::unescape(&String::from_utf8_lossy(&m[1]))).to_string(),
        None => String::new(),
    }
}

/// What a home page gave: (final address, status, content type, size, title).
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub url: String,
    pub status: i64,
    pub content_type: String,
    pub size: usize,
    pub title: String,
}

impl Answer {
    pub fn new(url: &str, status: i64, content_type: &str, size: usize, title: &str) -> Answer {
        Answer {
            url: url.into(),
            status,
            content_type: content_type.into(),
            size,
            title: title.into(),
        }
    }
}

/// The site's home page; None when it cannot be reached.
pub fn probe(domain: &str, timeout: f64) -> Option<Answer> {
    for url in [format!("https://{domain}/"), format!("https://www.{domain}/")] {
        match crate::https::get(&url, USER_AGENT, &["Accept: text/html"], timeout, 2_000_000) {
            Ok(r) if (200..300).contains(&r.status) => {
                return Some(Answer::new(
                    &r.url,
                    i64::from(r.status),
                    &r.content_type,
                    r.body.len(),
                    &page_title(&r.body),
                ));
            }
            // urllib's HTTPError: the status and type, no body
            Ok(r) => {
                let url = if r.url.is_empty() { url.clone() } else { r.url.clone() };
                return Some(Answer::new(&url, i64::from(r.status), &r.content_type, 0, ""));
            }
            Err(_) => continue,
        }
    }
    None
}

/// `urllib.parse.urlsplit(url)`: its host name (in lower case) and its path; a ValueError for an address it
/// refuses.
pub fn split_url(url: &str) -> Result<(Option<String>, String)> {
    let split = thoron_common::urllib::urlsplit(url).map_err(Error::Value)?;
    Ok((split.hostname(), split.path))
}

/// Whether `answer` is a real page on the same site as `domain`.
pub fn is_page(domain: &str, answer: Option<&Answer>) -> Result<bool> {
    let Some(a) = answer else { return Ok(false) };
    if EXCLUDED.iter().any(|(d, _)| *d == domain) {
        return Ok(false);
    }
    let host = split_url(&a.url)?.0.unwrap_or_default();
    Ok(a.status == 200
        && a.content_type.to_lowercase().contains("text/html")
        && site_of(&host) == site_of(domain)
        && a.size >= MIN_PAGE_BYTES
        && !a.title.is_empty())
}

/// The first `n` domains, in rank order, whose home page is a real page (probed `workers` at a time). Domains in
/// `exclude` are skipped (--exclude: a name the repository may not hold, for example).
pub fn pick_sites(
    domains: &[String],
    probe_fn: &(dyn Fn(&str) -> Option<Answer> + Sync),
    n: usize,
    workers: usize,
    exclude: &BTreeSet<String>,
) -> Result<Vec<String>> {
    let domains: Vec<&String> = domains.iter().filter(|d| !exclude.contains(*d)).collect();
    let (mut picked, mut start) = (Vec::new(), 0);
    while picked.len() < n && start < domains.len() {
        let batch = &domains[start..(start + workers * 2).min(domains.len())];
        start += batch.len();
        let answers: Vec<Mutex<Option<Answer>>> = batch.iter().map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..workers.min(batch.len()).max(1) {
                scope.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= batch.len() {
                        return;
                    }
                    let answer = probe_fn(batch[i]);
                    *answers[i].lock().unwrap_or_else(|p| p.into_inner()) = answer;
                });
            }
        });
        for (d, answer) in batch.iter().zip(answers) {
            let answer = answer.into_inner().unwrap_or_else(|p| p.into_inner());
            if picked.len() < n && is_page(d, answer.as_ref())? {
                picked.push((*d).clone());
            }
        }
    }
    Ok(picked)
}

/// The site list `list` writes.
pub fn site_list_text(sites: &[String], list_id: &str, date: &str, left_out: usize) -> String {
    let excluded: Vec<String> = EXCLUDED.iter().map(|(d, why)| format!("{d} ({why})")).collect();
    let mut lines = vec![
        format!(
            "# The first {} domains of the Tranco list {list_id} ({date}, https://tranco-list.eu/list/{list_id})",
            sites.len()
        ),
        format!(
            "# whose home page is a real page on the same site (HTML, at least {} KB, with a title),",
            MIN_PAGE_BYTES / 1000
        ),
        format!("# leaving out: {}.", excluded.join("; ")),
    ];
    if left_out > 0 {
        lines.push(format!(
            "# {left_out} more left out on request (--exclude), not named here."
        ));
    }
    lines.push("# Tranco: Le Pochat et al., NDSS 2019.".into());
    lines.push("# Picked by thoron-qa-adblock-lists adblock-breakage list.".into());
    lines.extend(sites.iter().cloned());
    lines.join("\n") + "\n"
}

/// The sites of a list: every line that is not empty or a comment.
pub fn read_site_list(text: &str) -> Vec<String> {
    py::splitlines(text)
        .into_iter()
        .filter(|line| !py::strip(line).is_empty() && !line.starts_with('#'))
        .map(|line| py::strip(line).to_string())
        .collect()
}

/// A list holds domains (their home page) or, from `inner`, full https addresses.
pub fn page_url(entry: &str) -> String {
    if entry.contains("://") {
        entry.to_string()
    } else {
        format!("https://{entry}/")
    }
}

/// The host of an entry of a list.
pub fn entry_host(entry: &str) -> Result<String> {
    Ok(split_url(&page_url(entry))?.0.unwrap_or_else(|| entry.to_string()))
}

/// The list `inner` writes: for each site, the page it found (sites without one are named).
pub fn inner_list_text(pages: &[(String, String)], source: &str) -> String {
    let mut lines = vec![
        format!("# One page beyond the home page of each site of {source}: the most article-like link of the home"),
        "# page that stays on the site, found with no blocker; the address without its query.".to_string(),
        "# Picked by thoron-qa-adblock-lists adblock-breakage inner.".to_string(),
    ];
    let mut missing: Vec<&str> = pages
        .iter()
        .filter(|(_, url)| url.is_empty())
        .map(|(site, _)| site.as_str())
        .collect();
    missing.sort();
    if !missing.is_empty() {
        lines.push(format!("# No such link on: {}.", missing.join(", ")));
    }
    lines.extend(
        pages
            .iter()
            .filter(|(_, url)| !url.is_empty())
            .map(|(_, url)| url.clone()),
    );
    lines.join("\n") + "\n"
}

/// The median of numbers (the middle one as it is, or the mean of the two middle ones); None for none.
pub fn median(values: &[Value]) -> Value {
    let mut sorted: Vec<&Value> = values.iter().collect();
    thoron_common::pysort::sort(&mut sorted, |a, b| python::num_lt(as_number(a), as_number(b)));
    if sorted.is_empty() {
        return Value::Null;
    }
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid].clone()
    } else {
        float(python::num_add(as_number(sorted[mid - 1]), as_number(sorted[mid])).as_f64() / 2.0)
    }
}

/// A load time as the Python number it was (0.0 for what is none).
fn as_number(value: &Value) -> python::Number {
    py::number(value).unwrap_or(python::Number::Float(0.0))
}

/// Python's `n / u` of two load times: two ints divided exactly and the quotient correctly rounded, as CPython's
/// `long_true_divide` does (past 2**53 too), else as floats.
fn ratio(n: &Value, u: &Value) -> Value {
    let num = |v: &Value| match as_number(v) {
        python::Number::Int(i) => Num::Int(Int::from(i)),
        python::Number::Float(x) => Num::Float(x),
    };
    num(n).true_div(&num(u)).map_or(Value::Null, float)
}

fn page_times<'a>(times: &'a Value, mode: &str) -> Option<&'a Map> {
    get(times, mode).and_then(Value::as_object)
}

/// Per round: pages where both loaded, the median load time of each, the median of the per-page ratio native /
/// uBlock Origin, and how many pages the native engine loaded faster.
pub fn timing_summary(times: &Value, rounds: i64) -> Vec<Value> {
    let empty = Map::new();
    let (ubo, native) = (
        page_times(times, "ubo").unwrap_or(&empty),
        page_times(times, "native").unwrap_or(&empty),
    );
    let pages: BTreeSet<&Text> = ubo.keys().filter(|p| native.contains_key(*p)).collect();
    let mut out = Vec::new();
    for r in 0..rounds.max(0) as usize {
        let mut pairs: Vec<(Value, Value)> = Vec::new();
        for page in &pages {
            let (a, b) = (items(ubo.get(*page)), items(native.get(*page)));
            if r < a.len() && r < b.len() && py::truthy(&a[r]) && py::truthy(&b[r]) {
                pairs.push((a[r].clone(), b[r].clone()));
            }
        }
        let ratios: Vec<Value> = pairs.iter().map(|(u, n)| ratio(n, u)).collect();
        let ubos: Vec<Value> = pairs.iter().map(|(u, _)| u.clone()).collect();
        let natives: Vec<Value> = pairs.iter().map(|(_, n)| n.clone()).collect();
        let faster = pairs
            .iter()
            .filter(|(u, n)| python::num_lt(as_number(n), as_number(u)))
            .count();
        out.push(json!({"round": r + 1, "pages": pairs.len(), "ubo_ms": median(&ubos),
                        "native_ms": median(&natives), "ratio": median(&ratios), "native_faster": faster}));
    }
    out
}

/// The load times' report as Markdown.
pub fn timing_markdown(summary: &[Value], source: &str, version: &str) -> String {
    let version = if version.is_empty() { "unknown version" } else { version };
    let mut lines = vec![
        format!("# Native ad blocking: load times on the real network ({version})"),
        String::new(),
        format!("Generated by `thoron-qa-adblock-lists adblock-breakage time` on {source}: uBlock Origin alone and the native"),
        "engine alone, each in its own throwaway profile, both open at once and taking turns page by page".into(),
        "(which goes first changes every page and every round). The time is from the start of the".into(),
        "navigation to the end of the load event; round 1 starts with empty caches. A ratio below 1 means".into(),
        "the native engine was faster.".into(),
        String::new(),
        "| Round | Pages | uBlock Origin, median ms | Native, median ms | Median ratio | Native faster on |".into(),
        "|---|---|---|---|---|---|".into(),
    ];
    for row in summary {
        let ratio = match get(row, "ratio") {
            Some(Value::Null) | None => "-".to_string(),
            Some(v) => format!("{:.3}", number_of(v).unwrap_or(0.0)),
        };
        let s = |k: &str| py::str_of(get(row, k));
        lines.push(format!(
            "| {} | {} | {} | {} | {ratio} | {} of {} |",
            s("round"),
            s("pages"),
            s("ubo_ms"),
            s("native_ms"),
            s("native_faster"),
            s("pages")
        ));
    }
    lines.join("\n") + "\n"
}

/// The path with ids and hashes (long digit or hex runs) replaced by *, so loads compare.
pub fn id_free(path: &str) -> String {
    static IDS: OnceLock<Regex> = OnceLock::new();
    let ids = IDS.get_or_init(|| Regex::new(r"(?i)[0-9a-f]{12,}|[0-9]{6,}").expect("a valid pattern"));
    ids.replace_all(path, "*").into_owned()
}

/// `e.get("params", {})`: Python's get, with its AttributeError for an event that is not a dict.
fn params(e: &Value) -> Result<Value> {
    Ok(common::pget(e, "params")?.cloned().unwrap_or_else(|| json!({})))
}

/// `e.get("method")`.
fn method(e: &Value) -> Result<Value> {
    Ok(common::pget(e, "method")?.cloned().unwrap_or(Value::Null))
}

/// `p.get("request", {}).get("url", "")`.
fn request_url(p: &Value) -> Result<Value> {
    let request = common::pget(p, "request")?.cloned().unwrap_or_else(|| json!({}));
    Ok(common::pget(&request, "url")?.cloned().unwrap_or_else(|| json!("")))
}

/// The host and path of `urllib.parse.urlsplit(url)` for what a browser gave as an address: a text is split, None
/// has no host, anything else is Python's error.
fn split_value(url: &Value) -> Result<(Option<String>, String)> {
    match url {
        Value::Str(text) => split_url(&text.to_string_lossy()),
        Value::Null => Ok((None, String::new())),
        Value::List(_) | Value::Map(_) => Err(Error::Type(format!("unhashable type: '{}'", url.type_name()))),
        other => Err(Error::Attribute(format!(
            "'{}' object has no attribute 'decode'",
            other.type_name()
        ))),
    }
}

/// One site's load as the events of its tab show it.
pub fn summarise(site: &str, events: &[Value], text_length: i64) -> Result<Map> {
    let mut urls: Vec<(Value, Value)> = Vec::new();
    let (mut blocked, mut first_party, mut exceptions, mut loaded) = (0, BTreeSet::new(), 0, false);
    for e in events {
        // `m, p = e.get("method"), e.get("params", {})`
        let m = method(e)?;
        let p = params(e)?;
        if py::eq(&m, &json!("Network.requestWillBeSent")) {
            // `urls[p.get("requestId")] = p.get("request", {}).get("url", "")`: the value first, then the key
            let url = request_url(&p)?;
            let id = py::hashable(common::pget(&p, "requestId")?.unwrap_or(&Value::Null))?.clone();
            match urls.iter_mut().find(|(k, _)| py::eq(k, &id)) {
                Some(slot) => slot.1 = url,
                None => urls.push((id, url)),
            }
        } else if py::eq(&m, &json!("Network.loadingFailed"))
            && py::eq_of(common::pget(&p, "errorText")?, &json!("net::ERR_BLOCKED_BY_CLIENT"))
        {
            blocked += 1;
            // `urlsplit(urls.get(p.get("requestId"), ""))`
            let id = py::hashable(common::pget(&p, "requestId")?.unwrap_or(&Value::Null))?.clone();
            let url = urls
                .iter()
                .find(|(k, _)| py::eq(k, &id))
                .map(|(_, u)| u.clone())
                .unwrap_or_else(|| json!(""));
            let (host, path) = split_value(&url)?;
            if let Some(host) = host.filter(|h| !h.is_empty()) {
                if site_of(&host) == site_of(site) {
                    first_party.insert(format!("{host}{}", id_free(&path)));
                }
            }
        } else if py::eq(&m, &json!("Runtime.exceptionThrown")) {
            exceptions += 1;
        } else if py::eq(&m, &json!("Page.loadEventFired")) {
            loaded = true;
        }
    }
    let mut out = Map::new();
    out.insert("loaded".into(), json!(loaded));
    out.insert("blocked".into(), json!(blocked));
    out.insert(
        "first_party_blocked".into(),
        json!(first_party.into_iter().collect::<Vec<_>>()),
    );
    out.insert("exceptions".into(), json!(exceptions));
    out.insert("text".into(), json!(text_length));
    out.insert("error".into(), Value::Null);
    Ok(out)
}

/// True when a request was blocked or sent to an extension's stand-in.
pub fn blocker_acted(events: &[Value]) -> Result<bool> {
    for e in events {
        let p = params(e)?;
        if py::eq(&method(e)?, &json!("Network.loadingFailed"))
            && py::eq_of(common::pget(&p, "errorText")?, &json!("net::ERR_BLOCKED_BY_CLIENT"))
        {
            return Ok(true);
        }
        if py::eq(&method(e)?, &json!("Network.requestWillBeSent"))
            && py::text_for(&request_url(&p)?, "startswith")?.starts_with("chrome-extension://")
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn int(value: &Value, name: &str) -> i64 {
    get(value, name).and_then(number_of).unwrap_or(0.0) as i64
}

/// Breakage flags of `candidate` against uBlock Origin alone; None when the reference itself failed.
pub fn compare(candidate: &Value, reference: &Value) -> Option<Vec<String>> {
    if py::truthy_of(get(reference, "error")) || !py::truthy_of(get(reference, "loaded")) {
        return None;
    }
    let (c, r) = (candidate, reference);
    if py::truthy_of(get(c, "error")) || !py::truthy_of(get(c, "loaded")) {
        let why = match get(c, "error") {
            Some(e) if py::truthy(e) => py::str(e),
            _ => "no load event".into(),
        };
        return Some(vec![format!("did not load ({why})")]);
    }
    let mut flags = Vec::new();
    let theirs: BTreeSet<String> = items(get(r, "first_party_blocked")).iter().map(py::str).collect();
    let new_fp: Vec<String> = items(get(c, "first_party_blocked"))
        .iter()
        .map(py::str)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|f| !theirs.contains(f))
        .collect();
    if !new_fp.is_empty() {
        let shown: Vec<&str> = new_fp.iter().take(5).map(String::as_str).collect();
        flags.push(format!("first-party requests blocked: {}", shown.join(", ")));
    }
    let (ce, re) = (int(c, "exceptions"), int(r, "exceptions"));
    if ce > re + MORE_ERRORS {
        flags.push(format!("more script errors ({ce} vs {re})"));
    }
    let (ct, rt) = (int(c, "text"), int(r, "text"));
    if rt >= MIN_TEXT && (ct as f64) < rt as f64 * LESS_TEXT {
        flags.push(format!("less text ({ct} vs {rt})"));
    }
    Some(flags)
}

/// Flags of the first run whose kind shows again in the second run.
pub fn confirmed(first: &[String], second: &[String]) -> Vec<String> {
    let kind = |f: &str| {
        f.split(" (")
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let again: BTreeSet<String> = second.iter().map(|f| kind(f)).collect();
    first.iter().filter(|f| again.contains(&kind(f))).cloned().collect()
}

/// One browser tab over DevTools, with a reader of its own so events are kept while waiting.
pub struct Tab {
    pub target: Value,
    pub port: u16,
    ws: Option<Pump>,
}

impl Tab {
    pub fn new(port: u16) -> Result<Tab> {
        let target = open(port, "about:blank")?;
        let ws = WebSocket::new(&common::ws_url(&target)?)?.into_pump()?;
        Ok(Tab {
            target,
            port,
            ws: Some(ws),
        })
    }

    pub fn events(&self) -> &[Value] {
        self.ws.as_ref().map(|w| w.events.as_slice()).unwrap_or(&[])
    }

    /// Collect messages for up to `seconds`; false when the connection closed.
    pub fn pump(&mut self, seconds: f64) -> Result<bool> {
        match self.ws.as_mut() {
            Some(w) => w.pump(seconds),
            None => Ok(false),
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        match self.ws.as_mut() {
            Some(w) => w.call(method, params, 15.0),
            None => Err(Error::Runtime(format!("{method}: no answer"))),
        }
    }

    /// `any(e["method"] == "Page.loadEventFired" for e in tab.events)`: Python's indexing of each event.
    fn loaded(&self) -> Result<bool> {
        for e in self.events() {
            if py::eq(common::item(e, "method")?, &json!("Page.loadEventFired")) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn close(mut self) {
        if let Some(ws) = self.ws.take() {
            ws.close();
        }
        if let Ok(id) = common::target_id(&self.target) {
            let _ = http::get(&format!("http://127.0.0.1:{}/json/close/{id}", self.port), 10.0);
        }
    }
}

/// `int(value or 0)` of a page's answer, 0 when the call failed (a RuntimeError) or the value is no number; an
/// OSError goes on.
fn int_answer(reply: Result<Value>) -> Result<i64> {
    let reply = match reply {
        Ok(reply) => reply,
        Err(e) if e.is_os() => return Err(e),
        Err(_) => return Ok(0),
    };
    // `.get("result", {}).get("value")` raises AttributeError, which the try does not catch
    Ok(match &common::result_value(&reply)? {
        Value::Str(s) => py::int(&s.to_string_lossy()).unwrap_or(0),
        other => number_of(other).map(|x| x.trunc() as i64).unwrap_or(0),
    })
}

/// `site`: a domain (its home page) or a full https address, loaded in a new tab.
pub fn load_site(port: u16, site: &str) -> Result<Value> {
    let mut tab = Tab::new(port)?;
    let loaded = (|| -> Result<Map> {
        for domain in ["Network", "Runtime", "Page"] {
            tab.call(&format!("{domain}.enable"), Value::Null)?;
        }
        // per tab, not --user-agent: that switch also changes what extensions see, and uBlock Origin then blocks
        // nothing (checked on 158)
        tab.call("Network.setUserAgentOverride", json!({"userAgent": USER_AGENT}))?;
        tab.call("Page.navigate", json!({"url": page_url(site)}))?;
        let end = py::monotonic() + LOAD_TIMEOUT_S;
        while py::monotonic() < end && !tab.loaded()? {
            if !tab.pump(0.5)? {
                break;
            }
        }
        let error = if tab.loaded()? {
            Value::Null
        } else {
            json!(format!("no load in {} s", py::num(LOAD_TIMEOUT_S)))
        };
        tab.pump(QUIET_AFTER_LOAD_S)?;
        let text = int_answer(tab.call(
            "Runtime.evaluate",
            json!({"expression": TEXT_LENGTH_JS, "returnByValue": true}),
        ))?;
        let load_ms = int_answer(tab.call(
            "Runtime.evaluate",
            json!({"expression": LOAD_MS_JS, "returnByValue": true}),
        ))?;
        let mut out = summarise(&entry_host(site)?, tab.events(), text)?;
        out.insert("error".into(), error);
        out.insert("load_ms".into(), json!(load_ms));
        Ok(out)
    })();
    tab.close();
    match loaded {
        Ok(out) => Ok(Value::Map(out)),
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_)) => {
            let error: String = e.to_string().chars().take(200).collect();
            Ok(
                json!({"loaded": false, "blocked": 0, "first_party_blocked": [], "exceptions": 0, "text": 0,
                      "error": error}),
            )
        }
        Err(e) => Err(e),
    }
}

/// The command line of a browser in `mode` ("none": no blocker at all).
pub fn launch_command(browser: &Path, profile: &Path, mode: &str, extension: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        // str(Path): the separators as pathlib writes them
        thoron_qa::files::py_path(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", thoron_qa::files::py_path(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-sync".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    // the browser reads only the last --disable-features: one switch for all; the native engine is on by
    // default (P5.24), so a configuration without it turns it off
    let mut disable = Vec::new();
    if mode.contains("ubo") {
        let extension = extension
            .map(thoron_qa::files::py_path)
            .unwrap_or_else(|| "None".into());
        args.push(format!("--load-extension={extension}"));
        disable.push("DisableLoadExtensionCommandLineSwitch");
    }
    if mode.contains("native") {
        args.push("--enable-features=ThoronNativeAdblock".into());
    } else {
        disable.push("ThoronNativeAdblock");
    }
    if !disable.is_empty() {
        args.push(format!("--disable-features={}", disable.join(",")));
    }
    args.push("about:blank".into());
    args
}

/// Serves the readiness page on 127.0.0.1 (HTTP/1.0).
pub fn probe_server() -> Result<http::Server> {
    Ok(common::start_server(http::Protocol::Http10, &["GET"], |_, reply| {
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html");
        reply.send_header("Content-Length", &PROBE.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(PROBE);
        }
    })?)
}

/// Waits until uBlock Origin blocks the probe page's ad requests; the seconds it took.
fn wait_ubo(port: u16, mode: &str) -> Result<f64> {
    let start = py::monotonic();
    if mode.contains("native") {
        // the native engine would block the probe first: allow ads on 127.0.0.1 (not a tested site)
        let mut tab = Tab::new(port)?;
        let done = (|| -> Result<()> {
            tab.call("Page.enable", Value::Null)?;
            tab.call("Page.navigate", json!({"url": "chrome://settings/content/ads"}))?;
            tab.pump(3.0)?;
            let allow = settings_call("site")?.unwrap_or_default();
            tab.call("Runtime.evaluate", json!({"expression": allow}))?;
            tab.pump(1.0)?;
            Ok(())
        })();
        tab.close();
        done?;
    }
    let server = probe_server()?;
    let mut n = 0;
    while py::monotonic() - start < UBO_READY_TIMEOUT_S {
        let mut tab = Tab::new(port)?;
        let acted = (|| -> Result<bool> {
            tab.call("Network.enable", Value::Null)?;
            tab.call("Page.enable", Value::Null)?;
            tab.call(
                "Page.navigate",
                json!({"url": format!("http://127.0.0.1:{}/?{n}", server.port())}),
            )?;
            tab.pump(3.0)?;
            blocker_acted(tab.events())
        })();
        tab.close();
        if acted? {
            return Ok(py::monotonic() - start);
        }
        n += 1;
    }
    Err(Error::Bench(format!(
        "{mode}: uBlock Origin did not start blocking within {} s",
        py::num(UBO_READY_TIMEOUT_S)
    )))
}

/// Every site loaded in a browser in `mode`; each line of progress given to `progress`.
pub fn run_mode(
    browser: &Path,
    work: &Path,
    mode: &str,
    extension: Option<&Path>,
    sites: &[String],
    progress: &mut dyn FnMut(&str),
) -> Result<Map> {
    let profile = common::mkdtemp("breakage-", work)?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, mode, extension), false)?;
    let mut out = Map::new();
    let done = (|| -> Result<()> {
        let port = devtools_port(&profile)?;
        if mode.contains("ubo") {
            let took = wait_ubo(port, mode)?;
            progress(&format!("{mode}: uBlock Origin blocking after {took:.0} s"));
        }
        // a new profile, uBlock Origin building its filters
        settle(&proc, 90.0)?;
        // warm-up, not counted
        load_site(port, "wikipedia.org")?;
        for (i, site) in sites.iter().enumerate() {
            let result = load_site(port, site)?;
            let shown: String = py::dumps(&result).chars().take(160).collect();
            out.insert(site.clone().into(), result);
            progress(&format!("{mode} {}/{} {site}: {shown}", i + 1, sites.len()));
        }
        Ok(())
    })();
    bench::stop(&mut proc, &profile);
    done.map(|_| out)
}

/// A flag as the public report shows it: first-party requests by host only. A site may send the browser to a
/// page for the PC's own country or language, and its paths could tell where that PC is.
pub fn public_flag(flag: &str) -> String {
    let head = "first-party requests blocked: ";
    let Some(rest) = flag.strip_prefix(head) else {
        return flag.to_string();
    };
    let hosts: BTreeSet<String> = rest
        .split(',')
        .filter(|item| !py::strip(item).is_empty())
        .map(|item| py::strip(item).split('/').next().unwrap_or("").to_string())
        .collect();
    format!("{head}{}", hosts.into_iter().collect::<Vec<_>>().join(", "))
}

/// A site of the report: its domain, never the address of an inner page (see [`public_flag`]).
pub fn public_name(entry: &str) -> Result<String> {
    let more = if entry.contains("://") {
        " (a page beyond the home page)"
    } else {
        ""
    };
    Ok(format!("{}{more}", entry_host(entry)?))
}

fn key<'a>(value: &'a Value, name: &str) -> Result<&'a Value> {
    get(value, name).ok_or_else(|| Error::key(name))
}

fn key_of<'a>(value: &'a Value, name: &Text) -> Result<&'a Value> {
    get(value, name).ok_or_else(|| Error::key_text(name))
}

/// The breakage report as Markdown.
pub fn to_markdown(results: &Value) -> Result<String> {
    let version = match get(results, "browser_version") {
        Some(v) if py::truthy(v) => py::str(v),
        _ => "unknown version".into(),
    };
    let mut lines = vec![
        format!("# Native ad blocking: breakage on popular sites ({version})"),
        String::new(),
        format!(
            "Generated by `thoron-qa-adblock-lists adblock-breakage` on the {} sites of {}, each loaded",
            py::str(key(results, "sites")?),
            py::str(key(results, "list")?)
        ),
        "in a new tab of a throwaway profile per configuration. A site is flagged when a configuration does worse"
            .into(),
        "than uBlock Origin alone, and only when a second load repeats it. Flags are leads to check by hand.".into(),
        String::new(),
    ];
    let flags = key(results, "flags")?.as_object().cloned().unwrap_or_default();
    let per_site = key(results, "per_site")?.as_object().cloned().unwrap_or_default();
    for (mode, site_flags) in &flags {
        let judged = key(results, "judged")?
            .get(mode)
            .map(py::str)
            .unwrap_or_else(|| "0".into());
        let site_flags = site_flags.as_object().cloned().unwrap_or_default();
        lines.extend([
            format!("## {mode} against uBlock Origin alone"),
            String::new(),
            format!(
                "{} of {judged} sites flagged (sites where uBlock Origin itself failed to load are not judged).",
                site_flags.len()
            ),
            String::new(),
        ]);
        if !site_flags.is_empty() {
            lines.push("| Site | Flags | Blocked (uBlock Origin / this) |".into());
            lines.push("|---|---|---|".into());
            let mut sorted: Vec<(&Text, &Value)> = site_flags.iter().map(|(k, v)| (k, v)).collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            for (site, fl) in sorted {
                let ps = per_site.get(site).ok_or_else(|| Error::key_text(site))?;
                let shown: Vec<String> = items(Some(fl)).iter().map(|f| public_flag(&py::str(f))).collect();
                lines.push(format!(
                    "| {} | {} | {} / {} |",
                    public_name(&site.to_string_lossy())?,
                    shown.join("; "),
                    py::str(key(key(ps, REFERENCE)?, "blocked")?),
                    py::str(key(key_of(ps, mode)?, "blocked")?)
                ));
            }
            lines.push(String::new());
        }
    }
    lines.extend([
        "## Requests blocked in all".to_string(),
        String::new(),
        "| Configuration | Blocked |".into(),
        "|---|---|".into(),
    ]);
    for m in items(get(results, "modes")) {
        let m = py::str(&m);
        let mut n = 0i64;
        for ps in per_site.values() {
            if let Some(entry) = get(ps, &m) {
                n += key(entry, "blocked")?.as_i64().unwrap_or(0);
            }
        }
        lines.push(format!("| {m} | {n} |"));
    }
    Ok(lines.join("\n") + "\n")
}

/// The commands and their arguments.
pub enum Command {
    List {
        tranco: String,
        list_id: String,
        date: String,
        n: i64,
        exclude: String,
        out: String,
    },
    Run {
        browser: PathBuf,
        extension: PathBuf,
        sites: String,
        work: PathBuf,
        modes: String,
        limit: i64,
        out: PathBuf,
        md: Option<PathBuf>,
    },
    Inner {
        browser: PathBuf,
        sites: String,
        work: PathBuf,
        limit: i64,
        out: String,
    },
    Time {
        browser: PathBuf,
        extension: PathBuf,
        sites: String,
        work: PathBuf,
        rounds: i64,
        limit: i64,
        out: PathBuf,
        md: Option<PathBuf>,
    },
}

fn cmd_list(
    tranco: &str,
    list_id: &str,
    date: &str,
    n: i64,
    exclude: &str,
    out_path: &str,
    out: &mut dyn Write,
) -> Result<u8> {
    let domains = read_tranco(&common::read_text(Path::new(tranco))?);
    let exclude: BTreeSet<String> = exclude
        .split(',')
        .filter(|d| !py::strip(d).is_empty())
        .map(|d| py::strip(d).to_lowercase())
        .collect();
    let sites = pick_sites(&domains, &|d| probe(d, 15.0), n.max(0) as usize, 16, &exclude)?;
    let left_out = exclude.iter().filter(|d| domains.contains(d)).count();
    common::write_lf(Path::new(out_path), &site_list_text(&sites, list_id, date, left_out))?;
    let _ = writeln!(out, "{} sites -> {out_path}", sites.len());
    Ok(if sites.len() as i64 == n { 0 } else { 1 })
}

/// The most article-like link of a site's home page (no blocker), "" when there is none.
fn find_inner(port: u16, site: &str) -> Result<String> {
    let mut tab = Tab::new(port)?;
    let found = (|| -> Result<String> {
        for domain in ["Runtime", "Page"] {
            tab.call(&format!("{domain}.enable"), Value::Null)?;
        }
        tab.call("Network.setUserAgentOverride", json!({"userAgent": USER_AGENT}))?;
        tab.call("Page.navigate", json!({"url": page_url(site)}))?;
        let end = py::monotonic() + LOAD_TIMEOUT_S;
        while py::monotonic() < end && !tab.loaded()? {
            if !tab.pump(0.5)? {
                break;
            }
        }
        tab.pump(QUIET_AFTER_LOAD_S)?;
        let reply = tab.call(
            "Runtime.evaluate",
            json!({"expression": INNER_LINK_JS, "returnByValue": true}),
        )?;
        let value = common::result_value(&reply)?;
        Ok(if py::truthy(&value) {
            py::str(&value)
        } else {
            String::new()
        })
    })();
    tab.close();
    match found {
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_)) => Ok(String::new()),
        other => other,
    }
}

fn cmd_inner(
    browser: &Path,
    sites_path: &str,
    work: &Path,
    limit: i64,
    out_path: &str,
    out: &mut dyn Write,
) -> Result<u8> {
    let sites = common::first(&read_site_list(&common::read_text(Path::new(sites_path))?), limit);
    common::make_work(work)?;
    let profile = common::mkdtemp("inner-", work)?;
    let mut proc = bench::spawn(&launch_command(browser, &profile, "none", None), false)?;
    let mut pages: Vec<(String, String)> = Vec::new();
    let done = (|| -> Result<()> {
        let port = devtools_port(&profile)?;
        for (i, site) in sites.iter().enumerate() {
            let page = find_inner(port, site)?;
            match pages.iter_mut().find(|(s, _)| s == site) {
                Some(slot) => slot.1 = page.clone(),
                None => pages.push((site.clone(), page.clone())),
            }
            let shown = if page.is_empty() { "(none)".to_string() } else { page };
            let _ = writeln!(out, "inner {}/{} {site}: {shown}", i + 1, sites.len());
            let _ = out.flush();
        }
        Ok(())
    })();
    bench::stop(&mut proc, &profile);
    done?;
    let out_file = common::pure_path(out_path);
    common::write_lf(
        Path::new(out_path),
        &inner_list_text(&pages, &common::name_of(sites_path)),
    )?;
    let found = pages.iter().filter(|(_, url)| !url.is_empty()).count();
    let _ = writeln!(out, "{found} of {} sites have an inner page -> {out_file}", sites.len());
    Ok(if found > 0 { 0 } else { 1 })
}

#[allow(clippy::too_many_arguments)]
fn cmd_time(
    browser: &Path,
    extension: &Path,
    sites_path: &str,
    work: &Path,
    rounds: i64,
    limit: i64,
    out_path: &Path,
    md: Option<&Path>,
    out: &mut dyn Write,
) -> Result<u8> {
    let pages = common::first(&read_site_list(&common::read_text(Path::new(sites_path))?), limit);
    common::make_work(work)?;
    let modes = ["ubo", "native"];
    let mut started: Vec<(&str, PathBuf, thoron_qa::process::Process)> = Vec::new();
    let mut ports: Vec<u16> = Vec::new();
    let mut times: Vec<Map> = modes
        .iter()
        .map(|_| pages.iter().map(|p| (p.clone(), json!([]))).collect())
        .collect();
    let done = (|| -> Result<()> {
        for m in modes {
            let profile = common::mkdtemp(&format!("time-{m}-"), work)?;
            let proc = bench::spawn(&launch_command(browser, &profile, m, Some(extension)), false)?;
            started.push((m, profile.clone(), proc));
            ports.push(devtools_port(&profile)?);
        }
        let took = wait_ubo(ports[0], "ubo")?;
        let _ = writeln!(out, "ubo: uBlock Origin blocking after {took:.0} s");
        let _ = out.flush();
        for (k, _) in modes.iter().enumerate() {
            settle(&started[k].2, 90.0)?;
            // warm-up, not counted
            load_site(ports[k], "wikipedia.org")?;
        }
        for r in 0..rounds.max(0) {
            for (i, page) in pages.iter().enumerate() {
                let order: Vec<usize> = if (i as i64 + r) % 2 == 0 {
                    vec![0, 1]
                } else {
                    vec![1, 0]
                };
                for k in order {
                    let got = load_site(ports[k], page)?;
                    let ok = py::truthy_of(get(&got, "loaded")) && !py::truthy_of(get(&got, "error"));
                    let value = if ok {
                        get(&got, "load_ms").cloned().unwrap_or(Value::Null)
                    } else {
                        Value::Null
                    };
                    if let Some(Value::List(list)) = times[k].get_mut(page) {
                        list.push(value);
                    }
                }
                let last = |k: usize| {
                    times[k]
                        .get(page)
                        .and_then(|l| l.as_array())
                        .and_then(|l| l.last())
                        .map(py::str)
                        .unwrap_or_else(|| "None".into())
                };
                let _ = writeln!(
                    out,
                    "time round {} {}/{} {}: ubo {} native {}",
                    r + 1,
                    i + 1,
                    pages.len(),
                    entry_host(page)?,
                    last(0),
                    last(1)
                );
                let _ = out.flush();
            }
        }
        Ok(())
    })();
    for (_, profile, proc) in started.iter_mut() {
        bench::stop(proc, profile);
    }
    done?;
    let times_value = json!({"ubo": times[0], "native": times[1]});
    let summary = timing_summary(&times_value, rounds);
    let version = common::browser_version(browser);
    let name = common::name_of(sites_path);
    let mut per_page = Map::new();
    for p in &pages {
        per_page.insert(
            p.clone().into(),
            json!({"ubo": times[0].get(p).cloned().unwrap_or(Value::Null),
                   "native": times[1].get(p).cloned().unwrap_or(Value::Null)}),
        );
    }
    let results = json!({"list": name, "browser_version": version, "rounds": rounds, "pages": per_page,
                         "summary": summary});
    common::make_parent(out_path)?;
    common::write_lf(out_path, &(py::dumps_indent(&results, 2) + "\n"))?;
    if let Some(md) = md {
        let source = format!("the {} pages of {name}", pages.len());
        common::write_lf(md, &timing_markdown(&summary, &source, &version))?;
    }
    let _ = writeln!(out, "TIME: {}", py::dumps(&Value::List(summary)));
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn cmd_run(
    browser: &Path,
    extension: &Path,
    sites_path: &str,
    work: &Path,
    modes_text: &str,
    limit: i64,
    out_path: &Path,
    md: Option<&Path>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<u8> {
    let sites = common::first(&read_site_list(&common::read_text(Path::new(sites_path))?), limit);
    common::make_work(work)?;
    let asked: Vec<&str> = modes_text.split(',').collect();
    let modes: Vec<&str> = MODES.iter().copied().filter(|m| asked.contains(m)).collect();
    if !modes.contains(&REFERENCE) {
        let _ = writeln!(err, "the uBlock Origin run is the reference and must be included");
        return Ok(1);
    }
    let mut progress = |line: &str| {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    };
    let mut per_mode: Vec<Map> = Vec::new();
    for m in &modes {
        per_mode.push(run_mode(browser, work, m, Some(extension), &sites, &mut progress)?);
    }
    let mut per_site = Map::new();
    for s in &sites {
        let mut entry = Map::new();
        for (k, m) in modes.iter().enumerate() {
            entry.insert(
                m.to_string().into(),
                per_mode[k].get(s).cloned().ok_or_else(|| Error::key(s))?,
            );
        }
        per_site.insert(s.clone().into(), Value::Map(entry));
    }
    let site = |s: &str, m: &str| per_site.get(s).and_then(|e| get(e, m)).cloned().unwrap_or(Value::Null);
    let (mut flags, mut judged) = (Map::new(), Map::new());
    for m in &modes {
        if *m == REFERENCE {
            continue;
        }
        let mut first: Vec<(String, Vec<String>)> = Vec::new();
        for s in &sites {
            if let Some(f) = compare(&site(s, m), &site(s, REFERENCE)).filter(|f| !f.is_empty()) {
                match first.iter_mut().find(|(k, _)| k == s) {
                    Some(slot) => slot.1 = f,
                    None => first.push((s.clone(), f)),
                }
            }
        }
        let count = sites
            .iter()
            .filter(|s| compare(&site(s, m), &site(s, REFERENCE)).is_some())
            .count();
        judged.insert(m.to_string().into(), json!(count));
        if !first.is_empty() {
            // load the flagged sites again in both configurations
            let names: Vec<String> = first.iter().map(|(s, _)| s.clone()).collect();
            let again_ref = run_mode(browser, work, REFERENCE, Some(extension), &names, &mut progress)?;
            let again = run_mode(browser, work, m, Some(extension), &names, &mut progress)?;
            let mut kept = Vec::new();
            for (s, f) in first {
                let a = again.get(&s).ok_or_else(|| Error::key(&s))?;
                let r = again_ref.get(&s).ok_or_else(|| Error::key(&s))?;
                let c = confirmed(&f, &compare(a, r).unwrap_or_default());
                if !c.is_empty() {
                    kept.push((s, c));
                }
            }
            first = kept;
        }
        let mut found = Map::new();
        for (s, f) in first {
            found.insert(s.into(), json!(f));
        }
        flags.insert(m.to_string().into(), Value::Map(found));
    }
    let version = common::browser_version(browser);
    let text = common::read_text(Path::new(sites_path))?;
    let list_line = py::splitlines(&text)
        .into_iter()
        .find(|l| l.contains("Tranco list"))
        .unwrap_or("")
        .to_string();
    static LIST: OnceLock<Regex> = OnceLock::new();
    let list_re = LIST.get_or_init(|| Regex::new(r"Tranco list (\S+)").expect("a valid pattern"));
    let list = match list_re.captures(&list_line) {
        Some(m) => format!("Tranco list {}", &m[1]),
        None => common::pure_path(sites_path),
    };
    let counts: Vec<String> = flags
        .iter()
        .map(|(k, v)| format!("{}: {}", k.repr(), v.as_object().map(|o| o.len()).unwrap_or(0)))
        .collect();
    let results = json!({"list": list, "browser_version": version, "sites": sites.len(), "modes": modes,
                         "per_site": per_site, "flags": flags, "judged": judged});
    common::make_parent(out_path)?;
    common::write_lf(out_path, &(py::dumps_indent(&results, 2) + "\n"))?;
    if let Some(md) = md {
        common::write_lf(md, &to_markdown(&results)?)?;
    }
    let _ = writeln!(out, "BREAKAGE: {{{}}} flagged", counts.join(", "));
    Ok(0)
}

/// `main()` after its command line: the exit status.
pub fn main(command: &Command, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let done = match command {
        Command::List {
            tranco,
            list_id,
            date,
            n,
            exclude,
            out: out_path,
        } => cmd_list(tranco, list_id, date, *n, exclude, out_path, out),
        Command::Run {
            browser,
            extension,
            sites,
            work,
            modes,
            limit,
            out: out_path,
            md,
        } => cmd_run(
            browser,
            extension,
            sites,
            work,
            modes,
            *limit,
            out_path,
            md.as_deref(),
            out,
            err,
        ),
        Command::Inner {
            browser,
            sites,
            work,
            limit,
            out: out_path,
        } => cmd_inner(browser, sites, work, *limit, out_path, out),
        Command::Time {
            browser,
            extension,
            sites,
            work,
            rounds,
            limit,
            out: out_path,
            md,
        } => cmd_time(
            browser,
            extension,
            sites,
            work,
            *rounds,
            *limit,
            out_path,
            md.as_deref(),
            out,
        ),
    };
    match done {
        Ok(code) => code,
        Err(e) => common::crashed(&e, err),
    }
}
