// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser page-load`: page loads of real sites, recorded once and replayed from this PC, so the
//! network never decides the result (ROADMAP Q.11).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine;
use thoron_common::pyjson::{self, json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::{Pump, WebSocket};
use thoron_qa::error::{Error, Result};
use thoron_qa::setting::Setting;
use thoron_qa::{files, http, py};

use crate::online_bench::KEEP_RENDERING;
use crate::util;

/// The help of `thoron-qa-browser page-load`.
pub const DOC: &str = r#"Page loads of real sites (ROADMAP Q.11): first contentful paint, largest contentful paint and the load event,
in a real window, for every page of a fixed list, in each browser given.

    record    loads every page once and keeps every response the browser gets (bodies and headers) in an
              archive folder; the only step that uses the network. It says of each page what the site answered,
              its title and its largest paint, and ends with 1 when a page is not one to measure: the site did
              not answer 200, or answered something else first (a replay gives the first answer), nothing
              large was painted, or the title is a bot check's. A request the recording browser blocks is not
              in the archive, so a replay refuses it: record with --setting <file> to change that browser
              (Thoron adblock off, for one), or with another browser
    run       loads every page --runs times in each browser: a cold load (cache and cookies cleared first) and
              then a repeat visit; every request is answered from the archive and a request the archive does
              not hold is refused, and every other host name is made unreachable
              (--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1), so the network is never used and a
              prefetch or prerender that bypasses DevTools fails instead of reaching the site. The result says
              "network": "blocked". With --online the live sites are loaded instead (the browser's own cache
              then works for the repeat visit, the network decides part of the time, and the result says
              "network": "online"). A run without the network field reads as not blocked.
              A load whose page was hidden at any moment (the window minimised, the screen locked) is a failed
              load and is said so: a hidden page paints nothing.
              A load that did not report a paint is not counted as one of 0 ms: the page's median is of the loads
              that did, and a page without any is left out of the browser's median and shown as - in the report.
              The JSON records how many samples each page supplied for each median, including zero when
              none were usable. The report lists pages with fewer cold LCP samples than requested.
              A replay that showed another page is marked rejected and supplies no measurement.
              A replayed page whose title is a bot check's, or not the title it had when recorded, is not
              measured either, and that is said.
              A setting under test (ROADMAP Q.12): --setting <label>=<file> starts the browser of that label
              with the switches of a file of tools/qa/settings and its preferences written into the new
              profile first. Give the same program twice, under two labels, to load the pages with and
              without it in one run; the result and the report name the setting of each browser, and the
              release gate refuses a run whose first browser has one
              With --follow-link each line of --sites holds a page and the page it links to: the run loads the
              first page, clicks the link as a person does, waits for the next page, then goes back. The next
              page is measured from the click to what the browser showed: a prerendered page counts from when it
              was shown. Going back is measured from the back to the page shown again, from the back-forward
              cache or loaded again. The result names the mode ("navigation": "follow-link") and counts the
              pages prerendered, prefetched and restored, and the reasons the cache was not used. Every replay
              makes every name unreachable, so a prefetch, and a prerender that starts from one (DevTools sees
              neither), fails instead of reaching the site: measure them with --online. A next page that is
              not the one listed (an error page, or another page in a replay) is not measured. The release gate
              and compare take no such run yet.
    compare   the release gate's rule for two runs of one's own: exit 1 when the new run's median largest
              contentful paint of cold loads is more than --limit percent slower than the previous run's, both
              taken over the pages the previous run measured, or when the new run did not measure one of them,
              or when the two browsers compared were not measured with the same setting under test, or when
              the two runs were not measured with the same network setting (a replay blocks every other host
              name, --online does not, and a run without the network field counts as not blocked; run the
              previous release again with the same tools).
              When either run records sample counts, the new run needs at least as many cold LCP samples
              for each page as the previous run measured. If the previous run has no counts, the new run
              needs the number of loads the previous run requested. Two older runs compare as before.
              A release is held to it after it is out, by
              thoron-release follow-up record --page-load <run.json>, against the run of the release before in
              docs/perf/page-load-baseline.json. That run is read by its first browser, so give the release's
              own browser first

The answers are given through the browser's DevTools (the Fetch domain of the browser itself, so every frame
and worker is covered); they never pass through the HTTP cache, so a repeat visit in a replayed run measures
the browser's memory caches only. Every browser runs the same way, so the numbers compare.

An archive holds other sites' pages: keep it out of the repository. Run nothing else on the PC meanwhile.
    thoron-qa-browser page-load record --browser <exe> --sites tools/qa/page_load_sites.txt --archive <dir>
        --work <scratch dir> [--follow-link]
    thoron-qa-browser page-load run --browser Thoron=<exe> --browser Chrome=<exe> --sites <file>
        --archive <dir> --work <scratch dir> [--runs 10] [--online] [--json <file>] [--report <file.md>]
        [--setting <label>=tools/qa/settings/<name>.json] [--follow-link]
    thoron-qa-browser page-load compare --new <run.json> --previous <run.json> [--browser <label>] [--limit 5]
"#;

/// What the page keeps of its paints, set up before any of the page's own scripts runs.
pub const OBSERVER: &str = "(() => { const r = window.__thoronLoad = {fcp: 0, lcp: 0, hidden: \
document.visibilityState !== 'visible'}; document.addEventListener('visibilitychange', () => { if \
(document.visibilityState !== 'visible') r.hidden = true; }, true); window.addEventListener('pageshow', \
(e) => { if (e.persisted) r.restored = performance.timeOrigin + performance.now(); }, true); \
try { new PerformanceObserver(\
(l) => { for (const e of l.getEntries()) { if (e.name === 'first-contentful-paint') r.fcp = e.startTime; } })\
.observe({type: 'paint', buffered: true}); new PerformanceObserver((l) => { const es = l.getEntries(); if (es.length) \
r.lcp = es[es.length - 1].startTime; }).observe({type: 'largest-contentful-paint', buffered: true}); } catch (e) {} })()";

/// What a recorded page says of itself, as JSON text: its title and the status of its document.
pub const PAGE: &str = "(() => { const n = performance.getEntriesByType('navigation')[0]; return JSON.stringify(\
{title: document.title, status: (n && n.responseStatus) || 0}); })()";

/// Words in the title of a page that asks whether the visitor is a person, lower case.
pub const BOT_CHECK_TITLES: [&str; 11] = [
    "just a moment",
    "attention required",
    "access denied",
    "prove your humanity",
    "are you a robot",
    "robot check",
    "captcha",
    "verify you are human",
    "confirm you are human",
    "are you human",
    "pardon our interruption",
];

/// The words of a bot check in a title, when it has some.
fn bot_check(title: &str) -> Option<&'static str> {
    let lower = title.to_lowercase();
    BOT_CHECK_TITLES.iter().find(|words| lower.contains(**words)).copied()
}

/// Why a recorded page is not the page a person gets, so its load says nothing about the browser: the site did
/// not answer 200, or answered the page's address with something else first (`first`: a challenge that the
/// browser passed while recording, and the answer a replay gives), the page painted nothing large, or its title
/// is a bot check's. Empty: nothing against it.
pub fn weak_page(first: Option<i64>, status: i64, lcp: f64, title: &str) -> Vec<String> {
    let mut why = Vec::new();
    if status != 200 {
        why.push(format!("the site answered {status}, not 200"));
    } else if let Some(first) = first.filter(|s| *s != 200 && !(300..400).contains(s)) {
        why.push(format!(
            "the site first answered {first} and then the page: a replay gives the first answer"
        ));
    }
    if lcp <= 0.0 {
        why.push("it reported no largest contentful paint".into());
    }
    if let Some(words) = bot_check(title) {
        why.push(format!("its title says \"{words}\""));
    }
    why
}

/// Why the page a replay shows is not the recorded one: its title is a bot check's, or not the title the page
/// had when it was recorded (`recorded`; None: the archive does not say). None: nothing against it.
pub fn other_page(recorded: Option<&str>, shown: &str) -> Option<String> {
    if let Some(words) = bot_check(shown) {
        return Some(format!("its title says \"{words}\""));
    }
    match recorded {
        Some(recorded) if recorded != shown => Some(format!(
            "its title is \"{shown}\", the recorded page's was \"{recorded}\""
        )),
        _ => None,
    }
}

/// What a load measured, as JSON text: the two paints and the end of the load event, in milliseconds.
pub const READ: &str = "(() => { const r = window.__thoronLoad || {}; const n = performance.getEntriesByType(\
'navigation')[0]; return JSON.stringify({fcp: r.fcp || 0, lcp: r.lcp || 0, load: n ? n.loadEventEnd : 0, hidden: (r.hidden || \
document.visibilityState !== 'visible') ? 1 : 0}); })()";

/// The metrics, in the order the reports give them.
pub const METRICS: [&str; 3] = ["fcp", "lcp", "load"];

/// The headers that describe the bytes on the wire: the archive keeps the decoded body, so they are left out.
const WIRE_HEADERS: [&str; 3] = ["content-encoding", "content-length", "transfer-encoding"];

/// The longest a load may take.
const LOAD_SECONDS: f64 = 60.0;

/// One response the browser got.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub method: String,
    pub url: String,
    pub status: i64,
    pub headers: Vec<(String, String)>,
    /// The file of its body in the archive (None: no body, such as a redirect).
    pub body: Option<String>,
}

/// The recorded responses of the pages: `index.json` and one file per body, and in `pages.json` the title
/// each page had.
pub struct Archive {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    /// The title of each recorded page, by its address: what a replay of it has to show.
    pub titles: BTreeMap<String, String>,
    /// The setting under test of the recording browser (`page-load record --setting`), kept in `pages.json`.
    pub setting: Option<Value>,
    by_key: HashMap<(String, String), usize>,
    by_plain: HashMap<(String, String), usize>,
}

/// An address without its fragment.
pub fn without_fragment(url: &str) -> &str {
    url.split('#').next().unwrap_or(url)
}

/// An address without its query and fragment: what a page that adds a time or a random number to a request
/// (`?t=1734...`) is still matched by.
pub fn plain(url: &str) -> &str {
    without_fragment(url).split('?').next().unwrap_or(url)
}

/// The headers worth keeping: every one but those of the bytes on the wire.
pub fn kept_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(name, _)| !WIRE_HEADERS.contains(&name.to_ascii_lowercase().as_str()))
        .cloned()
        .collect()
}

impl Archive {
    /// A new archive for `page-load record`, which keeps the recording browser's setting under test.
    pub fn recorded_with(dir: &Path, setting: &Setting) -> Archive {
        Archive {
            setting: setting.record(),
            ..Archive::new(dir)
        }
    }

    pub fn new(dir: &Path) -> Archive {
        Archive {
            dir: dir.to_path_buf(),
            entries: Vec::new(),
            titles: BTreeMap::new(),
            setting: None,
            by_key: HashMap::new(),
            by_plain: HashMap::new(),
        }
    }

    /// The archive in `dir`; [`Error::Runtime`] when it has none.
    pub fn load(dir: &Path) -> Result<Archive> {
        let index = dir.join("index.json");
        let text = std::fs::read_to_string(&index)
            .map_err(|e| Error::Runtime(format!("{}: no archive here ({e})", index.display())))?;
        let value = pyjson::loads(&text).map_err(|e| Error::Runtime(format!("{}: {e}", index.display())))?;
        let mut archive = Archive::new(dir);
        for item in value.as_list().unwrap_or_default() {
            let text_of = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or("").to_string();
            let headers = item
                .get("headers")
                .and_then(Value::as_list)
                .unwrap_or_default()
                .iter()
                .filter_map(|pair| {
                    let pair = pair.as_list()?;
                    Some((pair.first()?.as_str()?.to_string(), pair.get(1)?.as_str()?.to_string()))
                })
                .collect();
            archive.push(Entry {
                method: text_of("method"),
                url: text_of("url"),
                status: item.get("status").and_then(number).unwrap_or(0.0) as i64,
                headers,
                body: item.get("body").and_then(Value::as_str).map(str::to_string),
            });
        }
        // an archive made before titles were kept has no such file
        if let Ok(text) = std::fs::read_to_string(dir.join("pages.json")) {
            let pages = pyjson::loads(&text)
                .map_err(|e| Error::Runtime(format!("{}: {e}", dir.join("pages.json").display())))?;
            for (url, title) in pages.as_map().unwrap_or_default().iter() {
                if let Some(title) = title.as_str() {
                    archive.titles.insert(url.to_string(), title.to_string());
                }
            }
            archive.setting = pages.get("setting").filter(|s| s.is_object()).cloned();
        }
        Ok(archive)
    }

    fn push(&mut self, entry: Entry) {
        let at = self.entries.len();
        let key = (entry.method.clone(), without_fragment(&entry.url).to_string());
        self.by_key.entry(key).or_insert(at);
        self.by_plain
            .entry((entry.method.clone(), plain(&entry.url).to_string()))
            .or_insert(at);
        self.entries.push(entry);
    }

    /// Keeps a response; its body goes to a file of its own. The first response of an address is the one a
    /// replay gives.
    pub fn add(
        &mut self,
        method: &str,
        url: &str,
        status: i64,
        headers: &[(String, String)],
        body: Option<&[u8]>,
    ) -> Result<()> {
        let body = match body {
            Some(data) => {
                let name = format!("{}.bin", self.entries.len());
                std::fs::create_dir_all(self.dir.join("bodies"))?;
                std::fs::write(self.dir.join("bodies").join(&name), data)?;
                Some(name)
            }
            None => None,
        };
        self.push(Entry {
            method: method.to_string(),
            url: url.to_string(),
            status,
            headers: kept_headers(headers),
            body,
        });
        Ok(())
    }

    /// The response for a request: the same address, else the same address without its query.
    pub fn find(&self, method: &str, url: &str) -> Option<&Entry> {
        let exact = (method.to_string(), without_fragment(url).to_string());
        let loose = (method.to_string(), plain(url).to_string());
        self.by_key
            .get(&exact)
            .or_else(|| self.by_plain.get(&loose))
            .map(|at| &self.entries[*at])
    }

    /// What the site first answered a page's address with: the answer a replay gives.
    pub fn first_status(&self, url: &str) -> Option<i64> {
        self.find("GET", url).map(|entry| entry.status)
    }

    /// The body of a response.
    pub fn body(&self, entry: &Entry) -> Result<Vec<u8>> {
        match &entry.body {
            Some(name) => Ok(std::fs::read(self.dir.join("bodies").join(name))?),
            None => Ok(Vec::new()),
        }
    }

    /// Writes `index.json` and `pages.json`.
    pub fn save(&self) -> Result<()> {
        let items: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let headers: Vec<Value> = e.headers.iter().map(|(n, v)| json!([n, v])).collect();
                let mut item = Map::new();
                item.insert("method".into(), json!(e.method));
                item.insert("url".into(), json!(e.url));
                item.insert("status".into(), json!(e.status));
                item.insert("headers".into(), Value::List(headers));
                item.insert("body".into(), e.body.as_ref().map(|b| json!(b)).unwrap_or(Value::Null));
                Value::Map(item)
            })
            .collect();
        std::fs::create_dir_all(&self.dir)?;
        files::write_text(
            &self.dir.join("index.json"),
            &format!("{}\n", py::dumps_indent(&Value::List(items), 1)),
        )?;
        let mut pages = Map::new();
        for (url, title) in &self.titles {
            pages.insert(url.as_str().into(), json!(title));
        }
        if let Some(setting) = &self.setting {
            pages.insert("setting".into(), setting.clone());
        }
        files::write_text(
            &self.dir.join("pages.json"),
            &format!("{}\n", py::dumps_indent(&Value::Map(pages), 1)),
        )?;
        Ok(())
    }
}

/// A number of a JSON value.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Int(text) => text.parse().ok(),
        Value::Float(f) => Some(*f),
        _ => None,
    }
}

/// The pages of a list: one address per line; empty lines and lines that start with # are left out.
pub fn read_sites(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// The pages a recording of links loads: both addresses of each pair, each once, in the order first seen.
pub fn link_pages(pairs: &[(String, String)]) -> Vec<String> {
    let mut pages = Vec::new();
    for (page, next) in pairs {
        if !pages.contains(page) {
            pages.push(page.clone());
        }
        if !pages.contains(next) {
            pages.push(next.clone());
        }
    }
    pages
}

/// The pages of a follow-link list: each line holds a page and the page it links to, separated by white space;
/// empty lines and lines that start with # are left out. The next page keeps no fragment; a first page that was
/// already on an earlier line, and a line whose two pages are one address, are refused. Errors name the line.
pub fn read_links(text: &str) -> std::result::Result<Vec<(String, String)>, String> {
    let mut links = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() != 2 {
            return Err(format!("line {number}: write a page and the page it links to"));
        }
        let page = parts[0].to_string();
        let next = without_fragment(parts[1]).to_string();
        if without_fragment(&page) == next {
            return Err(format!(
                "line {number}: the page and the page it links to are the same address"
            ));
        }
        if seen.iter().any(|address| address == without_fragment(&page)) {
            return Err(format!("line {number}: {page} is on an earlier line already"));
        }
        seen.push(without_fragment(&page).to_string());
        links.push((page, next));
    }
    Ok(links)
}

/// The first next page of `links` that `titles` does not hold: one a replay cannot follow.
pub fn unrecorded_next<'a>(links: &'a [(String, String)], titles: &BTreeMap<String, String>) -> Option<&'a str> {
    links
        .iter()
        .map(|(_, next)| next.as_str())
        .find(|next| !titles.contains_key(*next))
}

/// How long the pointer rests on the link before the click.
pub const HOVER_SECONDS: f64 = 0.5;

/// How long the button is held, as a person holds it. A link opens when it is let go, and a "conservative"
/// speculation rule (the one WordPress sites have) starts its prefetch when it goes down.
pub const PRESS_SECONDS: f64 = 0.1;

/// The script that finds the first visible link to `next`, scrolls it to the middle of the window, and returns
/// JSON text `{x, y}` of its middle, `{"newTab": true}` when the only links to it open a new tab, or `""` when
/// there is no such link.
pub fn link_target(next: &str) -> String {
    let address = py::dumps(&json!(next));
    format!(
        "(() => {{ let newTab = false; for (const a of document.querySelectorAll('a[href]')) {{ if (!(a instanceof \
         HTMLAnchorElement)) continue; const r = a.getBoundingClientRect(); if (r.width <= 0 || r.height <= 0) \
         continue; if (a.href.split('#')[0] !== {address}) continue; const target = (a.target || '').toLowerCase(); \
         if (target && target !== '_self') {{ newTab = true; continue; }} a.scrollIntoView({{block: 'center', \
         behavior: 'instant'}}); const b = a.getBoundingClientRect(); return JSON.stringify({{x: b.left + b.width \
         / 2, y: b.top + b.height / 2}}); }} if (newTab) return JSON.stringify({{newTab: true}}); return ''; }})()"
    )
}

/// The time of the browser's clock that every page shares, in milliseconds.
pub const NOW: &str = "performance.timeOrigin + performance.now()";

/// What the next page says of itself, as JSON text, without depending on `OBSERVER`.
pub const NEXT_READ: &str = "(() => { const n = performance.getEntriesByType('navigation')[0] || {}; const \
p = performance.getEntriesByName('first-contentful-paint')[0]; let lcp = 0; try { const o = new \
PerformanceObserver(() => {}); o.observe({type: 'largest-contentful-paint', buffered: true}); const es = \
o.takeRecords(); if (es.length) lcp = es[es.length - 1].startTime; o.disconnect(); } catch (e) {} return \
JSON.stringify({origin: performance.timeOrigin, activation: n.activationStart || 0, fcp: p ? p.startTime : 0, \
lcp: lcp, load: n.loadEventEnd || 0, delivery: n.deliveryType || '', hidden: document.visibilityState !== \
'visible' ? 1 : 0, href: location.href, title: document.title}); })()";

/// What the next page measured from the click: paints and load event in milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Next {
    pub fcp: f64,
    pub lcp: f64,
    pub load: f64,
    pub prerendered: bool,
    pub prefetched: bool,
    pub href: String,
    pub title: String,
}

/// Whether `href` is the page at `wanted`, compared without its fragment.
pub fn is_page(href: &str, wanted: &str) -> bool {
    without_fragment(href) == without_fragment(wanted)
}

/// The measurement the next page gave (`NEXT_READ`'s JSON text) from the time of the click, in milliseconds.
pub fn next_of(clicked_at: f64, text: &str) -> Option<Next> {
    let value = pyjson::loads(text).ok()?;
    let get = |key: &str| value.get(key).and_then(number).unwrap_or(0.0);
    if get("hidden") > 0.0 || get("load") <= 0.0 {
        return None;
    }
    let (origin, activation) = (get("origin"), get("activation"));
    let since = |raw: f64| {
        if raw > 0.0 {
            origin + raw.max(activation) - clicked_at
        } else {
            0.0
        }
    };
    let delivery = value.get("delivery").and_then(Value::as_str).unwrap_or("");
    let href = value.get("href").and_then(Value::as_str).unwrap_or("").to_string();
    let title = value.get("title").and_then(Value::as_str).unwrap_or("").to_string();
    Some(Next {
        fcp: since(get("fcp")),
        lcp: since(get("lcp")),
        load: since(get("load")),
        prerendered: activation > 0.0,
        prefetched: delivery == "navigational-prefetch",
        href,
        title,
    })
}

/// Goes back from the next page, giving the browser's time first so the answer comes back before the page goes.
pub const BACK_GO: &str = "(() => { const t = performance.timeOrigin + performance.now(); setTimeout(() => \
history.back(), 0); return t; })()";

/// What the previous page says of itself after going back, as JSON text.
pub const BACK_READ: &str = "(() => { const n = performance.getEntriesByType('navigation')[0] || {}; const \
p = performance.getEntriesByName('first-contentful-paint')[0]; return JSON.stringify({origin: \
performance.timeOrigin, restored: (window.__thoronLoad || {}).restored || 0, fcp: p ? p.startTime : 0, load: \
n.loadEventEnd || 0, type: n.type || '', hidden: document.visibilityState !== 'visible' ? 1 : 0}); })()";

/// What going back measured: the time from the back to the page shown again, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Back {
    pub shown: f64,
    pub restored: bool,
}

/// The measurement the previous page gave (`BACK_READ`'s JSON text) from the time of going back, in
/// milliseconds.
pub fn back_of(back_at: f64, text: &str) -> Option<Back> {
    let value = pyjson::loads(text).ok()?;
    let get = |key: &str| value.get(key).and_then(number).unwrap_or(0.0);
    if get("hidden") > 0.0 {
        return None;
    }
    let restored = get("restored");
    if restored > 0.0 && restored > back_at {
        return Some(Back {
            shown: restored - back_at,
            restored: true,
        });
    }
    let kind = value.get("type").and_then(Value::as_str).unwrap_or("");
    let (fcp, load) = (get("fcp"), get("load"));
    if kind == "back_forward" && fcp > 0.0 && load > 0.0 {
        return Some(Back {
            shown: get("origin") + fcp - back_at,
            restored: false,
        });
    }
    None
}

/// The reasons the back-forward cache was not used, each once, in order.
pub fn not_restored(events: &[Value]) -> Vec<String> {
    let mut reasons = Vec::new();
    for event in events {
        if event.get("method").and_then(Value::as_str) != Some("Page.backForwardCacheNotUsed") {
            continue;
        }
        let items = event
            .get("params")
            .and_then(|params| params.get("notRestoredExplanations"))
            .and_then(Value::as_list)
            .unwrap_or_default();
        for item in items {
            let Some(reason) = item.get("reason").and_then(Value::as_str) else {
                continue;
            };
            if !reasons.iter().any(|kept| kept == reason) {
                reasons.push(reason.to_string());
            }
        }
    }
    reasons
}

/// The first target of type `page` with no subtype, showing `url` without its fragment when one is given, else
/// any address.
pub fn shown_page(targets: &Value, url: Option<&str>) -> Option<String> {
    let wanted = url.map(without_fragment);
    for target in targets.get("targetInfos").and_then(Value::as_list)? {
        if target.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        if target
            .get("subtype")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            continue;
        }
        if let Some(wanted) = wanted {
            let shown = target.get("url").and_then(Value::as_str).unwrap_or("");
            if without_fragment(shown) != wanted {
                continue;
            }
        }
        return target.get("targetId").and_then(Value::as_str).map(str::to_string);
    }
    None
}

/// The `(targetId, sessionId, type)` of the targets still attached, in the order they were attached.
pub fn attached(events: &[Value]) -> Vec<(String, String, String)> {
    let mut live: Vec<(String, String, String)> = Vec::new();
    for event in events {
        match event.get("method").and_then(Value::as_str) {
            Some("Target.attachedToTarget") => {
                let Some(params) = event.get("params") else {
                    continue;
                };
                let Some(info) = params.get("targetInfo") else {
                    continue;
                };
                let target = info.get("targetId").and_then(Value::as_str);
                let kind = info.get("type").and_then(Value::as_str);
                let session = params.get("sessionId").and_then(Value::as_str);
                if let (Some(target), Some(session), Some(kind)) = (target, session, kind) {
                    live.push((target.to_string(), session.to_string(), kind.to_string()));
                }
            }
            Some("Target.detachedFromTarget") => {
                let session = event
                    .get("params")
                    .and_then(|params| params.get("sessionId"))
                    .and_then(Value::as_str);
                if let Some(session) = session {
                    live.retain(|(_, kept, _)| kept != session);
                }
            }
            _ => {}
        }
    }
    live
}

/// The headers DevTools gives (`[{name, value}]`) as pairs.
fn header_pairs(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_list)
        .unwrap_or_default()
        .iter()
        .filter_map(|h| {
            Some((
                h.get("name")?.as_str()?.to_string(),
                h.get("value")?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// Recording or replaying.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Record,
    Replay,
}

/// Answers every request the browser holds, until `stop` is set: a recording keeps the response and lets it
/// go on; a replay gives the archive's response or refuses the request (counted in `missing`).
fn serve(
    mut pump: Pump,
    mode: Mode,
    archive: Arc<Mutex<Archive>>,
    stop: Arc<AtomicBool>,
    missing: Arc<AtomicUsize>,
) -> Result<()> {
    let stage = if mode == Mode::Record { "Response" } else { "Request" };
    pump.call(
        "Fetch.enable",
        json!({"patterns": [{"urlPattern": "*", "requestStage": stage}]}),
        10.0,
    )?;
    while !stop.load(Ordering::SeqCst) {
        if !pump.pump_some(0.05)? {
            break;
        }
        let events: Vec<Value> = std::mem::take(&mut pump.events);
        for event in events {
            if event.get("method").and_then(Value::as_str) != Some("Fetch.requestPaused") {
                continue;
            }
            let params = event.get("params").cloned().unwrap_or(Value::Null);
            let id = params
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let request = params.get("request").cloned().unwrap_or(Value::Null);
            let url = request.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            let method = request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .to_string();
            let answer = match mode {
                Mode::Record => record_one(&mut pump, &params, &id, &method, &url, &archive),
                Mode::Replay => replay_one(&mut pump, &id, &method, &url, &archive, &missing),
            };
            // a request the page gave up on meanwhile has no one to answer: that is no failure
            if let Err(Error::Runtime(text)) = &answer {
                if !text.contains("Invalid InterceptionId") && !text.contains("no answer") {
                    eprintln!("page-load: {url}: {text}");
                }
            }
        }
    }
    pump.close();
    Ok(())
}

fn record_one(
    pump: &mut Pump,
    params: &Value,
    id: &str,
    method: &str,
    url: &str,
    archive: &Mutex<Archive>,
) -> Result<()> {
    if let Some(status) = params.get("responseStatusCode").and_then(number) {
        let headers = header_pairs(params.get("responseHeaders"));
        let status = status as i64;
        let body = if (300..400).contains(&status) || status == 204 {
            None
        } else {
            let got = pump.call("Fetch.getResponseBody", json!({"requestId": id}), 30.0);
            Some(match got {
                Ok(reply) => {
                    let text = reply.get("body").and_then(Value::as_str).unwrap_or("");
                    if reply.get("base64Encoded") == Some(&Value::Bool(true)) {
                        base64::engine::general_purpose::STANDARD
                            .decode(text)
                            .unwrap_or_default()
                    } else {
                        text.as_bytes().to_vec()
                    }
                }
                Err(_) => Vec::new(),
            })
        };
        if url.starts_with("http") {
            archive
                .lock()
                .map_err(|_| Error::Runtime("the archive is broken".into()))?
                .add(method, url, status, &headers, body.as_deref())?;
        }
    }
    pump.call("Fetch.continueRequest", json!({"requestId": id}), 10.0)?;
    Ok(())
}

fn replay_one(
    pump: &mut Pump,
    id: &str,
    method: &str,
    url: &str,
    archive: &Mutex<Archive>,
    missing: &AtomicUsize,
) -> Result<()> {
    let found = {
        let archive = archive
            .lock()
            .map_err(|_| Error::Runtime("the archive is broken".into()))?;
        archive
            .find(method, url)
            .cloned()
            .map(|e| archive.body(&e).map(|body| (e, body)))
    };
    match found {
        Some(Ok((entry, body))) => {
            let headers: Vec<Value> = entry
                .headers
                .iter()
                .map(|(n, v)| json!({"name": n, "value": v}))
                .collect();
            let mut params = Map::new();
            params.insert("requestId".into(), json!(id));
            params.insert("responseCode".into(), json!(entry.status));
            params.insert("responseHeaders".into(), Value::List(headers));
            if !body.is_empty() {
                params.insert(
                    "body".into(),
                    json!(base64::engine::general_purpose::STANDARD.encode(&body)),
                );
            }
            match pump.call("Fetch.fulfillRequest", Value::Map(params), 10.0) {
                // an answer the browser does not take (a status it does not know): the request is refused like
                // one the recording lacks, and not left waiting for ever
                Err(Error::Runtime(text)) if text.contains("Invalid http status") => refuse(pump, id, missing)?,
                other => {
                    other?;
                }
            }
        }
        Some(Err(e)) => return Err(e),
        None => refuse(pump, id, missing)?,
    }
    Ok(())
}

/// Refuses a request a replay has no answer for, and counts it.
fn refuse(pump: &mut Pump, id: &str, missing: &AtomicUsize) -> Result<()> {
    missing.fetch_add(1, Ordering::SeqCst);
    pump.call(
        "Fetch.failRequest",
        json!({"requestId": id, "errorReason": "ConnectionRefused"}),
        10.0,
    )?;
    Ok(())
}

/// What one load measured, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    pub fcp: f64,
    pub lcp: f64,
    pub load: f64,
    /// The page was not visible at some moment of the load (its window was minimised or the screen was locked):
    /// a hidden page paints nothing, so it reports no paint.
    pub hidden: bool,
}

impl Load {
    pub fn get(&self, metric: &str) -> f64 {
        match metric {
            "fcp" => self.fcp,
            "lcp" => self.lcp,
            _ => self.load,
        }
    }
}

/// The measurement a page gave (`READ`'s JSON text).
pub fn load_of(text: &str) -> Option<Load> {
    let value = pyjson::loads(text).ok()?;
    let get = |key: &str| value.get(key).and_then(number).unwrap_or(0.0);
    Some(Load {
        fcp: get("fcp"),
        lcp: get("lcp"),
        load: get("load"),
        hidden: get("hidden") > 0.0,
    })
}

/// The origin of an address (`https://example.com`), when it is one of the web's.
pub fn origin_of(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    if host.is_empty() {
        return None;
    }
    Some(&url[..url.len() - rest.len() + host.len()])
}

/// Loads `url` in the tab and waits for its load event and two quiet seconds after it (a late largest paint is
/// still counted). `cold`: a first visit, so the cache, the cookies and what the site kept in the browser (its
/// local storage, databases and service workers) are cleared first. Without the last, a later load of a page
/// that keeps its scripts there asks for other things than the recording holds.
fn load_page(ws: &mut WebSocket, url: &str, cold: bool) -> Result<Load> {
    // the tab still shows the load before: for a later run, this page where its redirects ended
    let shown = util::evaluate(ws, "location.origin")
        .ok()
        .and_then(|v| util::result_value(&v).ok())
        .and_then(|v| v.as_str().map(str::to_string));
    ws.call("Page.navigate", json!({"url": "about:blank"}))?;
    if cold {
        ws.call("Network.clearBrowserCache", json!({}))?;
        ws.call("Network.clearBrowserCookies", json!({}))?;
        let mut origins = vec![origin_of(url)];
        origins.push(shown.as_deref().and_then(origin_of).filter(|o| Some(*o) != origins[0]));
        for origin in origins.into_iter().flatten() {
            ws.call(
                "Storage.clearDataForOrigin",
                json!({"origin": origin, "storageTypes": "all"}),
            )?;
        }
    }
    py::sleep(0.5);
    ws.call("Page.navigate", json!({"url": url}))?;
    let end = py::monotonic() + LOAD_SECONDS;
    let mut loaded_at = None;
    while py::monotonic() < end {
        py::sleep(0.25);
        let got = util::evaluate(ws, READ);
        let Some(load) = got
            .ok()
            .and_then(|v| util::result_value(&v).ok())
            .and_then(|v| v.as_str().and_then(load_of))
        else {
            continue;
        };
        if load.load > 0.0 {
            let at = *loaded_at.get_or_insert_with(py::monotonic);
            if py::monotonic() - at >= 2.0 {
                return match not_shown(url, &load) {
                    Some(why) => Err(Error::Runtime(why)),
                    None => Ok(load),
                };
            }
        }
    }
    Err(Error::Runtime(format!(
        "{url} did not finish loading in {LOAD_SECONDS} seconds"
    )))
}

/// Why a finished load is no measurement: the page was hidden while it loaded. Chromium paints nothing for a
/// hidden page, so its paints would be missing for a reason that has nothing to do with the browser's speed.
pub fn not_shown(url: &str, load: &Load) -> Option<String> {
    load.hidden.then(|| {
        format!(
            "{url} was hidden while it loaded (its window was minimised or the screen was locked): a hidden page \
             reports no paint, so this load is not counted"
        )
    })
}

/// The title of the page in the tab and the status its document came with (0: not said).
fn page_said(ws: &mut WebSocket) -> (String, i64) {
    let page = util::evaluate(ws, PAGE)
        .ok()
        .and_then(|v| util::result_value(&v).ok())
        .and_then(|v| v.as_str().and_then(|text| pyjson::loads(text).ok()));
    let title = page
        .as_ref()
        .and_then(|p| p.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let status = page
        .as_ref()
        .and_then(|p| p.get("status"))
        .and_then(number)
        .unwrap_or(0.0) as i64;
    (title, status)
}

/// What a replay's page shows when its title is not the recorded one; None when it is the recorded page.
fn replay_page(ws: &mut WebSocket, archive: &Option<Arc<Mutex<Archive>>>, url: &str) -> Option<String> {
    let recorded = archive
        .as_ref()
        .and_then(|kept| kept.lock().ok())
        .and_then(|kept| kept.titles.get(url).cloned());
    other_page(recorded.as_deref(), &page_said(ws).0)
}

/// The browser's own DevTools connection (not a tab's): its Fetch domain sees every frame's and worker's requests.
fn browser_connection(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    WebSocket::of_value(version.get("webSocketDebuggerUrl").unwrap_or(&Value::Null), 30.0)
}

/// Calls `method` on the connection's own target while a flat session is set, then puts the session back.
fn root_call(ws: &mut WebSocket, method: &str, params: Value) -> Result<Value> {
    let session = ws.session.take();
    let answer = ws.call(method, params);
    ws.session = session;
    answer
}

/// The connection that follows links: attached to the tab so prerendering is allowed, with the session of the
/// tab's first page. Events are kept so the newer page targets can be found.
fn follow_connection(port: u16) -> Result<WebSocket> {
    let mut ws = browser_connection(port)?;
    ws.keep_events = true;
    let tabs = ws.call("Target.getTargets", json!({"filter": [{"type": "tab"}]}))?;
    let tab = tabs
        .get("targetInfos")
        .and_then(Value::as_list)
        .and_then(|list| {
            list.iter()
                .find(|t| t.get("type").and_then(Value::as_str) == Some("tab"))
        })
        .and_then(|t| t.get("targetId"))
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Runtime("no tab target to follow links in".into()))?
        .to_string();
    let attached_tab = ws.call("Target.attachToTarget", json!({"targetId": tab, "flatten": true}))?;
    let tab_session = attached_tab
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Runtime("the tab gave no session".into()))?
        .to_string();
    ws.session = Some(tab_session);
    ws.call(
        "Target.setAutoAttach",
        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
    )?;
    let end = py::monotonic() + 10.0;
    loop {
        let page = attached(&ws.events)
            .into_iter()
            .find(|(_, _, kind)| kind == "page")
            .map(|(_, session, _)| session);
        if let Some(session) = page {
            ws.session = Some(session);
            return Ok(ws);
        }
        if py::monotonic() >= end {
            return Err(Error::Runtime("no page target to follow links in".into()));
        }
        let _ = root_call(&mut ws, "Target.getTargets", json!({}))?;
        py::sleep(0.05);
    }
}

/// The session of the page target now showing `url`, or of any page target when no address is given.
fn session_at(ws: &mut WebSocket, url: Option<&str>) -> Result<Option<String>> {
    let targets = root_call(ws, "Target.getTargets", json!({}))?;
    let Some(target_id) = shown_page(&targets, url) else {
        return Ok(None);
    };
    Ok(attached(&ws.events)
        .into_iter()
        .find(|(target, _, _)| *target == target_id)
        .map(|(_, session, _)| session))
}

/// The command line of a browser of a page-load run, before its setting.
pub fn browser_args(browser: &Path, profile: &Path, block_network: bool) -> Vec<String> {
    let mut args = vec![
        util::text(browser),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-extensions".into(),
    ];
    args.extend(KEEP_RENDERING.iter().map(|s| s.to_string()));
    args.extend([
        "--window-position=40,40".into(),
        "--window-size=1280,900".into(),
        "--remote-debugging-port=0".into(),
    ]);
    if block_network {
        // prefetches bypass DevTools: with no name to resolve, one fails instead of reaching the site
        args.push("--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into());
    }
    args.push("about:blank".into());
    args
}

/// What stops a browser of a run before anything starts: a flags file it would read
/// ([`thoron_qa::setting::refuse_flags_files`]), or a setting that would give it a switch twice.
pub fn check_browser(browser: &Path, setting: &Setting, block_network: bool) -> Result<()> {
    thoron_qa::setting::refuse_flags_files(browser)?;
    setting
        .args(&browser_args(browser, Path::new("profile"), block_network))
        .map(|_| ())
}

fn with_browser<T>(
    browser: &Path,
    work: &Path,
    setting: &Setting,
    mode: Option<(Mode, Arc<Mutex<Archive>>)>,
    missing: Arc<AtomicUsize>,
    follow: bool,
    body: impl FnOnce(&mut WebSocket) -> Result<T>,
) -> Result<T> {
    std::fs::create_dir_all(work)?;
    let profile = files::mkdtemp("page-load-", work)?;
    let block_network = matches!(&mode, Some((Mode::Replay, _)));
    let args = setting
        .write_prefs(&profile, "Default")
        .and_then(|()| setting.args(&browser_args(browser, &profile, block_network)));
    let args = match args {
        Ok(args) => args,
        Err(e) => {
            files::rmtree(&profile);
            return Err(e);
        }
    };
    let mut proc = util::start(&args)?;
    let mut port = None;
    let result = (|| -> Result<T> {
        let found = devtools_port(&profile)?;
        port = Some(found);
        let stop = Arc::new(AtomicBool::new(false));
        let server = match mode {
            Some((mode, archive)) => {
                let pump = browser_connection(found)?.into_pump()?;
                let (stop, missing) = (stop.clone(), missing.clone());
                Some(std::thread::spawn(move || serve(pump, mode, archive, stop, missing)))
            }
            None => None,
        };
        // the serving thread has to have asked for the requests before the first load
        py::sleep(1.0);
        let mut ws = if follow {
            follow_connection(found)?
        } else {
            util::first_page(found)?
        };
        ws.call("Page.enable", json!({}))?;
        ws.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": OBSERVER}))?;
        let out = body(&mut ws);
        ws.close();
        stop.store(true, Ordering::SeqCst);
        if let Some(server) = server {
            let _ = server.join();
        }
        out
    })();
    util::close_or_stop(port, &mut proc, &profile)?;
    files::rmtree(&profile);
    result
}

/// The command line of `record`.
pub struct RecordOptions {
    pub browser: PathBuf,
    pub sites: Vec<String>,
    pub archive: PathBuf,
    pub work: PathBuf,
    /// A setting under test for the recording browser (Thoron adblock off keeps the trackers' answers too).
    pub setting: Setting,
}

/// `record`: every page loaded once, every response kept.
pub fn record(a: &RecordOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = check_browser(&a.browser, &a.setting, false) {
        return util::complain(err, &e);
    }
    let archive = Arc::new(Mutex::new(Archive::recorded_with(&a.archive, &a.setting)));
    let missing = Arc::new(AtomicUsize::new(0));
    let done = with_browser(
        &a.browser,
        &a.work,
        &a.setting,
        Some((Mode::Record, archive.clone())),
        missing,
        false,
        |ws| {
            let mut weak = 0;
            for url in &a.sites {
                match load_page(ws, url, true) {
                    Ok(load) => {
                        let (title, status) = page_said(ws);
                        let first = match archive.lock() {
                            Ok(mut kept) => {
                                kept.titles.insert(url.clone(), title.clone());
                                kept.first_status(url)
                            }
                            Err(_) => None,
                        };
                        let _ = writeln!(
                            out,
                            "recorded {url}: status {status}, largest contentful paint {:.0} ms, \"{title}\"",
                            load.lcp
                        );
                        let why = weak_page(first, status, load.lcp, &title);
                        if !why.is_empty() {
                            weak += 1;
                            let _ = writeln!(err, "not a page to measure: {url}: {}", why.join("; "));
                        }
                    }
                    Err(Error::Runtime(text)) => {
                        weak += 1;
                        let _ = writeln!(err, "{text}");
                    }
                    Err(e) => return Err(e),
                }
                let _ = out.flush();
            }
            Ok(weak)
        },
    );
    let weak = match done {
        Ok(weak) => weak,
        Err(e) => return util::complain(err, &e),
    };
    let archive = match archive.lock() {
        Ok(archive) => archive,
        Err(_) => return util::complain(err, &Error::Runtime("the archive is broken".into())),
    };
    if let Err(e) = archive.save() {
        return util::complain(err, &e);
    }
    let _ = writeln!(
        out,
        "page-load: {} responses of {} pages in {}",
        archive.entries.len(),
        a.sites.len(),
        a.archive.display()
    );
    if weak > 0 {
        let _ = writeln!(
            err,
            "page-load: {weak} page(s) are not pages to measure (above): take them out of the list or put others \
             in their place, and record again"
        );
        return 1;
    }
    0
}

/// The command line of `run`.
pub struct RunOptions {
    /// (label, program), in the order given.
    pub browsers: Vec<(String, PathBuf)>,
    pub sites: Vec<String>,
    pub archive: Option<PathBuf>,
    pub work: PathBuf,
    pub runs: usize,
    pub json: Option<PathBuf>,
    pub report: Option<PathBuf>,
    /// (label, setting under test) of the browsers that have one.
    pub settings: Vec<(String, Setting)>,
    /// The next page of each of `sites`, when the run follows links and goes back.
    pub next_pages: Option<Vec<String>>,
}

/// The navigation a run measured: follow a link to the next page and go back.
pub const FOLLOW_LINK: &str = "follow-link";

/// Zero means the page did not report this event. Keep the sample count even when there is no median.
fn add_median(m: &mut Map, metric: &str, times: impl Iterator<Item = f64>) {
    let values: Vec<f64> = times.filter(|v| v.is_finite() && *v > 0.0).collect();
    m.insert(format!("{metric}_samples").as_str().into(), json!(values.len()));
    if !values.is_empty() {
        m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
    }
}

/// Each paint and the load event can have a different number of usable samples on the same page.
pub fn medians(loads: &[Load]) -> Map {
    let mut m = Map::new();
    for metric in METRICS {
        add_median(&mut m, metric, loads.iter().map(|l| l.get(metric)));
    }
    m
}

/// The summary of a browser: for each kind of load and metric, the median over the pages of their medians. A
/// page that did not report the metric is not among them.
pub fn summary(sites: &Map) -> Map {
    let mut out = Map::new();
    for kind in ["cold", "warm"] {
        let mut m = Map::new();
        for metric in METRICS {
            let values: Vec<f64> = sites
                .iter()
                .filter_map(|(_, site)| site.get(kind)?.get(metric).and_then(number))
                .filter(|v| *v > 0.0)
                .collect();
            if !values.is_empty() {
                m.insert(metric.into(), json!(py::round(py::median(&values), 1)));
            }
        }
        out.insert(kind.into(), Value::Map(m));
    }
    let mut next = Map::new();
    for metric in METRICS {
        let values: Vec<f64> = sites
            .iter()
            .filter_map(|(_, site)| site.get("next")?.get(metric).and_then(number))
            .filter(|v| *v > 0.0)
            .collect();
        if !values.is_empty() {
            next.insert(metric.into(), json!(py::round(py::median(&values), 1)));
        }
    }
    if !next.is_empty() {
        out.insert("next".into(), Value::Map(next));
    }
    let backs: Vec<f64> = sites
        .iter()
        .filter_map(|(_, site)| site.get("back")?.get("shown").and_then(number))
        .filter(|v| *v > 0.0)
        .collect();
    if !backs.is_empty() {
        let mut back = Map::new();
        back.insert("shown".into(), json!(py::round(py::median(&backs), 1)));
        out.insert("back".into(), Value::Map(back));
    }
    out
}

/// One browser of a run, as the result keeps it: the build that was measured, the summary of its pages, the
/// requests the recording lacked, and every page.
pub fn browser_entry(build: &str, sites: Map, missing: usize) -> Map {
    let mut b = Map::new();
    b.insert("version".into(), json!(build));
    b.insert("summary".into(), Value::Map(summary(&sites)));
    b.insert("missing_responses".into(), json!(missing));
    b.insert("sites".into(), Value::Map(sites));
    b
}

/// The result of a run: how it was made (a replay blocks every other host name; `--online` does not), and its
/// browsers in the order they were given. The first one is the browser a release's follow-up reads, so the
/// release's own browser goes first.
pub fn results_of(replayed: bool, runs: usize, pages: usize, browsers: Map, navigation: Option<&str>) -> Value {
    let mut results = Map::new();
    results.insert("mode".into(), json!(if replayed { "replay" } else { "online" }));
    results.insert("network".into(), json!(if replayed { "blocked" } else { "online" }));
    if let Some(navigation) = navigation {
        results.insert("navigation".into(), json!(navigation));
    }
    results.insert("runs".into(), json!(runs));
    results.insert("pages".into(), json!(pages));
    results.insert("browsers".into(), Value::Map(browsers));
    Value::Map(results)
}

/// The text a page gave by evaluating `expression`; None when the page threw or gave no text.
fn page_text(ws: &mut WebSocket, expression: &str) -> Option<String> {
    util::evaluate(ws, expression)
        .ok()
        .and_then(|v| util::result_value(&v).ok())
        .and_then(|v| v.as_str().map(str::to_string))
}

/// The number a page gave by evaluating `expression`, or a runtime error when it gave none.
fn page_number(ws: &mut WebSocket, expression: &str) -> Result<f64> {
    let value = util::evaluate(ws, expression)?;
    let value = util::result_value(&value)?;
    number(&value).ok_or_else(|| Error::Runtime("the page gave no number".into()))
}

/// Makes `session` the target of calls, setting up the page observer the first time the session is used.
fn ready_session(ws: &mut WebSocket, session: String, ready: &mut HashSet<String>) -> Result<()> {
    ws.session = Some(session.clone());
    if ready.insert(session) {
        ws.call("Page.enable", json!({}))?;
        ws.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": OBSERVER}))?;
    }
    Ok(())
}

/// What one click of a follow-link step gave: its measurements, or a page that is not the recorded one.
enum FollowOutcome {
    Measured(Next, Back, Vec<String>),
    OtherPage(String),
}

/// Clicks the link to `next` on the page showing `url`, waits for the next page, goes back, and measures both
/// steps.
fn follow_link(
    ws: &mut WebSocket,
    url: &str,
    next: &str,
    ready: &mut HashSet<String>,
    recorded_next: Option<&str>,
) -> Result<FollowOutcome> {
    ws.events.retain(|event| {
        matches!(
            event.get("method").and_then(Value::as_str),
            Some("Target.attachedToTarget" | "Target.detachedFromTarget")
        )
    });
    let Some(target) = page_text(ws, &link_target(next))
        .filter(|text| !text.is_empty())
        .and_then(|text| pyjson::loads(&text).ok())
    else {
        return Err(Error::Runtime(format!("no link to {next} on {url}")));
    };
    if target.get("newTab") == Some(&Value::Bool(true)) {
        return Err(Error::Runtime(format!("the link to {next} on {url} opens a new tab")));
    }
    let (Some(x), Some(y)) = (target.get("x").and_then(number), target.get("y").and_then(number)) else {
        return Err(Error::Runtime(format!("no link to {next} on {url}")));
    };
    ws.call(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseMoved", "x": x, "y": y}),
    )?;
    py::sleep(HOVER_SECONDS);
    ws.call(
        "Input.dispatchMouseEvent",
        json!({"type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1}),
    )?;
    py::sleep(PRESS_SECONDS);
    let clicked_at = page_number(ws, NOW)?;
    ws.call(
        "Input.dispatchMouseEvent",
        json!({"type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1}),
    )?;
    let end = py::monotonic() + LOAD_SECONDS;
    let mut loaded_at = None;
    let mut seen = None;
    let mut session = None;
    let mut last_href = String::new();
    while py::monotonic() < end {
        py::sleep(0.25);
        let Some(found) = session_at(ws, None)? else {
            continue;
        };
        ready_session(ws, found.clone(), ready)?;
        let Some(text) = page_text(ws, NEXT_READ) else {
            continue;
        };
        if let Some(href) = pyjson::loads(&text)
            .ok()
            .and_then(|value| value.get("href").and_then(Value::as_str).map(str::to_string))
        {
            last_href = href;
        }
        let Some(measured) = next_of(clicked_at, &text) else {
            continue;
        };
        if !is_page(&measured.href, next) {
            continue;
        }
        let at = *loaded_at.get_or_insert_with(py::monotonic);
        if py::monotonic() - at >= 2.0 {
            seen = Some(measured);
            session = Some(found);
            break;
        }
    }
    let (Some(next_load), Some(session)) = (seen, session) else {
        return Err(Error::Runtime(format!(
            "{next} was not shown in {LOAD_SECONDS} seconds (the tab showed {last_href})"
        )));
    };
    if let Some(recorded) = recorded_next {
        if let Some(why) = other_page(Some(recorded), &next_load.title) {
            return Ok(FollowOutcome::OtherPage(why));
        }
    }
    ready_session(ws, session, ready)?;
    let events_before = ws.events.len();
    let back_at = page_number(ws, BACK_GO)?;
    let end = py::monotonic() + LOAD_SECONDS;
    let mut back = None;
    while py::monotonic() < end {
        py::sleep(0.1);
        let Some(found) = session_at(ws, Some(url))? else {
            continue;
        };
        ready_session(ws, found, ready)?;
        let Some(text) = page_text(ws, BACK_READ) else {
            continue;
        };
        if let Some(measured) = back_of(back_at, &text) {
            back = Some(measured);
            break;
        }
    }
    let Some(back) = back else {
        return Err(Error::Runtime(format!(
            "{url} was not shown again in {LOAD_SECONDS} seconds"
        )));
    };
    let reasons = not_restored(ws.events.get(events_before..).unwrap_or(&[]));
    Ok(FollowOutcome::Measured(next_load, back, reasons))
}

/// `run`: every page --runs times, cold and then again, in each browser.
pub fn run(a: &RunOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let base = Setting::default();
    let setting_of = |label: &str| a.settings.iter().find(|(l, _)| l == label).map_or(&base, |(_, s)| s);
    let follow = a.next_pages.is_some();
    let block_network = a.archive.is_some();
    for (label, program) in &a.browsers {
        if let Err(e) = check_browser(program, setting_of(label), block_network) {
            let _ = writeln!(err, "{label}:");
            return util::complain(err, &e);
        }
    }
    let archive = match &a.archive {
        Some(dir) => match Archive::load(dir) {
            Ok(archive) => {
                if let Some(record) = &archive.setting {
                    let _ = writeln!(
                        out,
                        "the archive was recorded with the setting under test {}",
                        Setting::of_record(record).said()
                    );
                }
                Some(Arc::new(Mutex::new(archive)))
            }
            Err(e) => return util::complain(err, &e),
        },
        None => None,
    };
    if let (Some(next_pages), Some(archive)) = (&a.next_pages, &archive) {
        let links: Vec<(String, String)> = a.sites.iter().cloned().zip(next_pages.iter().cloned()).collect();
        let titles = match archive.lock() {
            Ok(kept) => kept.titles.clone(),
            Err(_) => return util::complain(err, &Error::Runtime("the archive is broken".into())),
        };
        if let Some(next) = unrecorded_next(&links, &titles) {
            let e = Error::Runtime(format!(
                "{next} was not recorded in the archive: record the pages with page-load record --follow-link"
            ));
            return util::complain(err, &e);
        }
    }
    let mut browsers = Map::new();
    for (label, program) in &a.browsers {
        let missing = Arc::new(AtomicUsize::new(0));
        let mode = archive.as_ref().map(|archive| (Mode::Replay, archive.clone()));
        let setting = setting_of(label);
        let measured = with_browser(program, &a.work, setting, mode, missing.clone(), follow, |ws| {
            let mut ready: HashSet<String> = ws.session.iter().cloned().collect();
            let mut sites = Map::new();
            for (index, url) in a.sites.iter().enumerate() {
                let mut site = Map::new();
                let mut other = None;
                if let Some(next_pages) = &a.next_pages {
                    let Some(next) = next_pages.get(index) else {
                        return Err(Error::Runtime(format!("no next page given for {url}")));
                    };
                    let (mut cold, mut next_loads, mut backs) = (Vec::new(), Vec::new(), Vec::new());
                    let (mut prerendered, mut prefetched, mut restored, mut failed) = (0, 0, 0, 0);
                    let mut reasons: Vec<String> = Vec::new();
                    let mut look = archive.is_some();
                    let mut redirect_said = false;
                    let recorded_next = archive
                        .as_ref()
                        .and_then(|kept| kept.lock().ok())
                        .and_then(|kept| kept.titles.get(next).cloned());
                    'runs: for _ in 0..a.runs {
                        if let Some(session) = session_at(ws, None)? {
                            ready_session(ws, session, &mut ready)?;
                        }
                        let page_origin = origin_of(url);
                        if let Some(next_origin) = origin_of(next).filter(|origin| Some(*origin) != page_origin) {
                            ws.call(
                                "Storage.clearDataForOrigin",
                                json!({"origin": next_origin, "storageTypes": "all"}),
                            )?;
                        }
                        let load = match load_page(ws, url, true) {
                            Ok(load) => load,
                            Err(Error::Runtime(text)) => {
                                failed += 1;
                                let _ = writeln!(err, "{label}: {text}");
                                continue;
                            }
                            Err(e) => return Err(e),
                        };
                        if look {
                            look = false;
                            other = replay_page(ws, &archive, url);
                            if other.is_some() {
                                break 'runs;
                            }
                        }
                        let shown = page_text(ws, "location.href").unwrap_or_else(|| url.clone());
                        if shown != *url && !redirect_said {
                            let _ = writeln!(err, "{label}: {url} is shown as {shown}");
                            redirect_said = true;
                        }
                        match follow_link(ws, &shown, next, &mut ready, recorded_next.as_deref()) {
                            Ok(FollowOutcome::Measured(next_load, back, why)) => {
                                cold.push(load);
                                next_loads.push(Load {
                                    fcp: next_load.fcp,
                                    lcp: next_load.lcp,
                                    load: next_load.load,
                                    hidden: false,
                                });
                                backs.push(back.shown);
                                if next_load.prerendered {
                                    prerendered += 1;
                                }
                                if next_load.prefetched {
                                    prefetched += 1;
                                }
                                if back.restored {
                                    restored += 1;
                                }
                                for reason in why {
                                    if !reasons.contains(&reason) {
                                        reasons.push(reason);
                                    }
                                }
                            }
                            Ok(FollowOutcome::OtherPage(why)) => {
                                other = Some(why);
                                break 'runs;
                            }
                            Err(Error::Runtime(text)) => {
                                failed += 1;
                                let _ = writeln!(err, "{label}: {text}");
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    site.insert("next_page".into(), json!(next));
                    if let Some(why) = &other {
                        let _ = writeln!(err, "{label}: {url}: the replay shows another page: {why}");
                        site.insert("other_page".into(), json!(why));
                    } else {
                        site.insert("cold".into(), Value::Map(medians(&cold)));
                        site.insert("next".into(), Value::Map(medians(&next_loads)));
                        let mut back = Map::new();
                        add_median(&mut back, "shown", backs.into_iter());
                        site.insert("back".into(), Value::Map(back));
                    }
                    site.insert("prerendered".into(), json!(prerendered));
                    site.insert("prefetched".into(), json!(prefetched));
                    site.insert("restored".into(), json!(restored));
                    site.insert(
                        "not_restored".into(),
                        Value::List(reasons.iter().map(|reason| json!(reason)).collect()),
                    );
                    site.insert("failed".into(), json!(failed));
                } else {
                    let (mut cold, mut warm, mut failed) = (Vec::new(), Vec::new(), 0);
                    // a replay has to show the recorded page: looked at once, after the first load
                    let mut look = archive.is_some();
                    'loads: for _ in 0..a.runs {
                        for (is_cold, into) in [(true, &mut cold), (false, &mut warm)] {
                            match load_page(ws, url, is_cold) {
                                Ok(load) => {
                                    if look {
                                        look = false;
                                        other = replay_page(ws, &archive, url);
                                        if other.is_some() {
                                            break 'loads;
                                        }
                                    }
                                    into.push(load)
                                }
                                Err(Error::Runtime(text)) => {
                                    failed += 1;
                                    let _ = writeln!(err, "{label}: {text}");
                                }
                                Err(e) => return Err(e),
                            }
                        }
                    }
                    if let Some(why) = &other {
                        let _ = writeln!(err, "{label}: {url}: the replay shows another page: {why}");
                        site.insert("other_page".into(), json!(why));
                    } else {
                        site.insert("cold".into(), Value::Map(medians(&cold)));
                        site.insert("warm".into(), Value::Map(medians(&warm)));
                    }
                    site.insert("failed".into(), json!(failed));
                }
                match site.get("cold").and_then(|c| c.get("lcp")).and_then(number) {
                    Some(lcp) => {
                        let _ = writeln!(out, "{label}: {url}: cold LCP {lcp} ms");
                    }
                    None if other.is_some() => {
                        let _ = writeln!(out, "{label}: {url}: not measured, the replay shows another page");
                    }
                    None => {
                        let _ = writeln!(out, "{label}: {url}: no cold LCP reported");
                    }
                }
                let _ = out.flush();
                sites.insert(url.as_str().into(), Value::Map(site));
            }
            Ok(sites)
        });
        let sites = match measured {
            Ok(sites) => sites,
            Err(e) => return util::complain(err, &e),
        };
        // the build that was measured, read from the browser itself (as thoron-qa bench does): the follow-up of a
        // release takes a run only for the build it names
        let build = thoron_qa::bench::build_of(program);
        let mut entry = browser_entry(&build, sites, missing.load(Ordering::SeqCst));
        if let Some(record) = setting.record() {
            entry.insert("setting".into(), record);
        }
        browsers.insert(label.as_str().into(), Value::Map(entry));
    }
    let results = results_of(
        a.archive.is_some(),
        a.runs,
        a.sites.len(),
        browsers,
        a.next_pages.as_ref().map(|_| FOLLOW_LINK),
    );
    if let Some(path) = &a.json {
        if let Err(e) = files::write_text(path, &format!("{}\n", py::dumps_indent(&results, 1))) {
            return util::complain(err, &e.into());
        }
    }
    let report = report_of(&results);
    if let Some(path) = &a.report {
        if let Err(e) = files::write_text(path, &report) {
            return util::complain(err, &e.into());
        }
    }
    let _ = write!(out, "{report}");
    0
}

/// The Markdown report of a run: one row per browser, then the cold largest contentful paint of every page.
pub fn report_of(results: &Value) -> String {
    let mode = results.get("mode").and_then(Value::as_str).unwrap_or("");
    let navigation = results.get("navigation").and_then(Value::as_str);
    let runs = results.get("runs").and_then(number).unwrap_or(0.0);
    let pages = results.get("pages").and_then(number).unwrap_or(0.0);
    let browsers = results.get("browsers").and_then(Value::as_map).unwrap_or_default();
    let how = match navigation {
        Some(nav) => format!(", {nav}: followed a link to the next page and went back"),
        None => String::new(),
    };
    let mut text = format!(
        "Page loads ({mode}{how}), {pages} pages, {runs} runs requested per page. Medians are in milliseconds. \
         Lower is better. Each paint median includes only the loads that reported that paint.\n\n\
         | Browser | Cold FCP | Cold LCP | Cold load | Repeat FCP | Repeat LCP | Repeat load | Pages with a cold LCP \
         | Missing responses |\n\
         |---|---:|---:|---:|---:|---:|---:|---:|---:|\n"
    );
    let cold_value = |b: &Value, url: &str, key: &str| {
        b.get("sites")
            .and_then(|sites| sites.get(url))
            .and_then(|site| site.get("cold"))
            .and_then(|cold| cold.get(key))
            .and_then(number)
    };
    let cold_lcp_of = |b: &Value, url: &str| cold_value(b, url, "lcp").filter(|lcp| *lcp > 0.0);
    // every page of the run, in the order of the first browser that has it
    let mut urls: Vec<String> = Vec::new();
    for (_, b) in browsers.iter() {
        for (url, _) in b.get("sites").and_then(Value::as_map).unwrap_or_default().iter() {
            let url = url.to_string_lossy();
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    for (label, b) in browsers.iter() {
        let cell = |kind: &str, metric: &str| {
            b.get("summary")
                .and_then(|s| s.get(kind))
                .and_then(|k| k.get(metric))
                .and_then(number)
                .map(|v| format!("{v:.0}"))
                .unwrap_or_else(|| "-".into())
        };
        let missing = b.get("missing_responses").and_then(number).unwrap_or(0.0);
        let measured = urls.iter().filter(|url| cold_lcp_of(b, url).is_some()).count();
        text.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {} | {measured} of {} | {missing} |\n",
            label.to_string_lossy(),
            cell("cold", "fcp"),
            cell("cold", "lcp"),
            cell("cold", "load"),
            cell("warm", "fcp"),
            cell("warm", "lcp"),
            cell("warm", "load"),
            urls.len(),
        ));
    }
    if navigation.is_some() {
        text.push_str(
            "\n| Browser | Next FCP | Next LCP | Next load | Back shown | Prerendered | Prefetched | Restored |\n\
             |---|---:|---:|---:|---:|---:|---:|---:|\n",
        );
        let total = pages * runs;
        for (label, b) in browsers.iter() {
            let cell = |kind: &str, metric: &str| {
                b.get("summary")
                    .and_then(|s| s.get(kind))
                    .and_then(|k| k.get(metric))
                    .and_then(number)
                    .map(|v| format!("{v:.0}"))
                    .unwrap_or_else(|| "-".into())
            };
            let count = |key: &str| -> f64 {
                b.get("sites")
                    .and_then(Value::as_map)
                    .map(|sites| {
                        sites
                            .iter()
                            .filter_map(|(_, site)| site.get(key).and_then(number))
                            .sum()
                    })
                    .unwrap_or(0.0)
            };
            text.push_str(&format!(
                "| {} | {} | {} | {} | {} | {:.0} of {:.0} | {:.0} of {:.0} | {:.0} of {:.0} |\n",
                label.to_string_lossy(),
                cell("next", "fcp"),
                cell("next", "lcp"),
                cell("next", "load"),
                cell("back", "shown"),
                count("prerendered"),
                total,
                count("prefetched"),
                total,
                count("restored"),
                total,
            ));
        }
    }
    for (label, b) in browsers.iter() {
        if let Some(setting) = b.get("setting") {
            let said = Setting::of_record(setting).said();
            text.push_str(&format!(
                "\n{} ran with the setting under test {said}.\n",
                label.to_string_lossy()
            ));
        }
    }
    if urls.is_empty() {
        return text;
    }
    text.push_str("\nCold largest contentful paint of each page, in milliseconds (-: none reported, rejected: replay showed another page).\n\n| Page |");
    for (label, _) in browsers.iter() {
        text.push_str(&format!(" {} |", label.to_string_lossy()));
    }
    text.push_str("\n|---|");
    text.push_str(&"---:|".repeat(browsers.len()));
    text.push('\n');
    let mut short = String::new();
    for url in &urls {
        text.push_str(&format!("| {url} |"));
        for (label, b) in browsers.iter() {
            if b.get("sites")
                .and_then(|sites| sites.get(url))
                .and_then(|site| site.get("other_page"))
                .is_some()
            {
                text.push_str(" rejected |");
                continue;
            }
            match cold_lcp_of(b, url) {
                Some(lcp) => text.push_str(&format!(" {lcp:.0} |")),
                None => text.push_str(" - |"),
            }
            if let Some(n) = cold_value(b, url, "lcp_samples").filter(|n| *n < runs) {
                short.push_str(&format!("| {url} | {} | {n}/{runs} |\n", label.to_string_lossy()));
            }
        }
        text.push('\n');
    }
    if !short.is_empty() {
        text.push_str("\nCold LCP shortfalls\n\n| Page | Browser | Used/requested |\n|---|---|---:|\n");
        text.push_str(&short);
    }
    text
}

// The 5 % rule itself is the release gate's (ROADMAP Q.11): `compare` here is its command line for two runs.
pub use thoron_release::page_load_gate::{cold_lcp, compare};
