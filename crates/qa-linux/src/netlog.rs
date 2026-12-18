// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux netlog-hosts`: which outside hosts a fresh profile contacts on its own, what asks for each and when
//! (ROADMAP S.10, S.15). Its whole description, its help, is [`DOC`]. The reading of a log (`digest`) and the
//! preferences a profile starts with are thoron-qa's ([`thoron_qa::netlog_hosts`]); the capture, the counts, the report
//! and the command line are here. It runs on Windows and inside the Linux package check's test machines.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Map, Text, Value};
use thoron_qa::bench::{self, Pages, PingServer};
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::netlog_hosts::{annotation_hash, clean, digest, seed_prefs, LOCAL_NETWORK};
use thoron_qa::process::Process;
use thoron_qa::py;

use crate::cli;
use crate::machine::{self, repr};

pub use crate::texts::NETLOG_DOC as DOC;

/// The component updater's downloads stay in the browser, where the log sees them.
pub const OWN_DOWNLOADS: &str = "--component-updater=disable-background-downloads";

fn regex(pattern: &str, slot: &'static OnceLock<Regex>) -> &'static Regex {
    slot.get_or_init(|| Regex::new(pattern).expect("a fixed pattern"))
}

/// Every annotation of a Chromium checkout's tools/traffic_annotation/summary/annotations.xml, with the file that
/// defines it.
pub fn load_annotations(xml_text: &str) -> HashMap<i64, String> {
    static ITEM: OnceLock<Regex> = OnceLock::new();
    let item = regex(r#"<item id="([^"]+)"[^>]*?(?:file_path="([^"]*)")?\s*/?>"#, &ITEM);
    item.captures_iter(xml_text)
        .map(|c| {
            let name = c[1].to_string();
            let path = c.get(2).map(|m| m.as_str()).unwrap_or("");
            let shown = if path.is_empty() {
                name.clone()
            } else {
                format!("{name} ({path})")
            };
            (annotation_hash(&name), shown)
        })
        .collect()
}

/// `text[:n]`, by characters.
fn chars_head(text: &str, n: usize) -> &str {
    machine::head(text, n)
}

/// The build version the network log's own header names (its constants' clientInfo), or None.
///
/// The header's clientInfo; its other fields may hold braces ("cl" names a branch like 8127@{#1825}) and quoted
/// text (the command line, its quotes escaped), so the version is the first unescaped "version" key after it,
/// within 20000 characters of it.
pub fn build_of(log_text: &str) -> Option<String> {
    static HEAD: OnceLock<Regex> = OnceLock::new();
    static VERSION: OnceLock<Regex> = OnceLock::new();
    let head = regex(r#""clientInfo"\s*:\s*\{"#, &HEAD);
    let version = regex(r#"[,{]"version"\s*:\s*"(\d+(?:\.\d+){3})""#, &VERSION);
    let text = chars_head(log_text, 200_000);
    let mut from = 0;
    while let Some(start) = head.find_at(text, from) {
        let rest = &text[start.end()..];
        if let Some(found) = version.captures(rest) {
            let at = found.get(0).map(|m| m.start()).unwrap_or(0);
            if rest[..at].chars().count() <= 20_000 {
                return Some(found[1].to_string());
            }
        }
        // the next place "clientInfo" starts
        from = start.start() + text[start.start()..].chars().next().map(char::len_utf8).unwrap_or(1);
    }
    None
}

/// Every host other than the local machine that appears in the log, with how often.
pub fn hosts(log_text: &str) -> Map {
    static URL: OnceLock<Regex> = OnceLock::new();
    static HOST: OnceLock<Regex> = OnceLock::new();
    static PAIR: OnceLock<Regex> = OnceLock::new();
    let patterns = [
        regex(
            r#""(?:url|original_url|location)"\s*:\s*"(?:https?|wss?)://([^/:"?#]+)"#,
            &URL,
        ),
        regex(r#""host"\s*:\s*"([^"]+)""#, &HOST),
        regex(r#""host_port_pair"\s*:\s*"([^":]+)"#, &PAIR),
    ];
    let mut found = Map::new();
    for rx in patterns {
        for c in rx.captures_iter(log_text) {
            let h = clean(&c[1]);
            if h.contains('.') || h == LOCAL_NETWORK {
                let n = found.get(&h).and_then(Value::as_i64).unwrap_or(0);
                found.insert(h.into(), json!(n + 1));
            }
        }
    }
    found
}

fn component_parts(path: &Path) -> Vec<String> {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect()
}

/// The components a profile holds: each folder of the user data directory with a versioned manifest.
pub fn arrived(user_data: &Path) -> Map {
    let mut manifests = Vec::new();
    for first in std::fs::read_dir(user_data).into_iter().flatten().flatten() {
        if !first.path().is_dir() {
            continue;
        }
        for second in std::fs::read_dir(first.path()).into_iter().flatten().flatten() {
            let manifest = second.path().join("manifest.json");
            if second.path().is_dir() && manifest.exists() {
                manifests.push(manifest);
            }
        }
    }
    manifests.sort_by_key(|p| component_parts(p));
    let mut found = Map::new();
    for manifest in manifests {
        let Ok(text) = files::read_text_lossy(&manifest) else {
            continue;
        };
        let Ok(data) = py::loads(&text) else {
            continue;
        };
        if data.is_object() && py::truthy_of(data.get("version")) {
            let name = manifest
                .parent()
                .and_then(Path::parent)
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            found.insert(name.into(), json!(py::str_of(data.get("version"))));
        }
    }
    found
}

/// How the browser is started: headless and past the first run (the default), or (visible) as a person's first
/// start, in a real window with the first-run page.
pub fn start_args(profile: &Path, visible: bool) -> Vec<String> {
    let data = format!("--user-data-dir={}", profile.display());
    if visible {
        return vec![data, "--window-position=40,40".into(), "--window-size=1100,750".into()];
    }
    vec![
        "--headless=new".into(),
        data,
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
    ]
}

/// What the capture does that tests replace: starting and stopping the browser, and the pauses.
#[allow(clippy::type_complexity)]
pub struct Hooks {
    /// `bench._launch(browser, profile, args)`.
    pub launch: Box<dyn Fn(&Path, &Path, &[String]) -> Result<Process>>,
    /// A visible start: the whole command line.
    pub spawn: Box<dyn Fn(&[String]) -> Result<Process>>,
    /// `bench._stop(proc, profile)`.
    pub stop: Box<dyn Fn(&mut Process, &Path)>,
    pub sleep: Box<dyn Fn(f64)>,
}

impl Default for Hooks {
    fn default() -> Hooks {
        Hooks {
            launch: Box::new(|browser, profile, args| bench::launch(browser, profile, args, false)),
            spawn: Box::new(|args| bench::spawn(args, !cfg!(windows))),
            stop: Box::new(bench::stop),
            sleep: Box::new(py::sleep),
        }
    }
}

/// What one capture is asked to do.
#[derive(Clone, Debug, Default)]
pub struct Capture {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub seconds: f64,
    pub switches: Vec<String>,
    pub prefs: Map,
    pub names: Option<HashMap<i64, String>>,
    pub keep_log: bool,
    pub page: Option<String>,
    pub visible: bool,
    pub again: bool,
}

#[allow(clippy::too_many_arguments)]
fn one(
    hooks: &Hooks,
    browser: &Path,
    profile: &Path,
    log: &Path,
    seconds: f64,
    extra: &[String],
    visible: bool,
    names: Option<&HashMap<i64, String>>,
    keep_log: bool,
    err: &mut dyn Write,
) -> Result<Value> {
    let launched = py::time();
    let mut args = vec![
        format!("--log-net-log={}", log.display()),
        "--net-log-capture-mode=Default".into(),
        OWN_DOWNLOADS.into(),
    ];
    args.extend(extra.iter().cloned());
    let mut proc = if visible {
        let mut line = vec![browser.display().to_string()];
        line.extend(start_args(profile, true));
        line.extend(args);
        (hooks.spawn)(&line)?
    } else {
        (hooks.launch)(browser, profile, &args)?
    };
    (hooks.sleep)(seconds);
    let held = arrived(profile);
    (hooks.stop)(&mut proc, profile);
    (hooks.sleep)(2.0);
    let text = if log.is_file() {
        files::read_text_lossy(log)?
    } else {
        String::new()
    };
    if keep_log {
        let _ = writeln!(err, "netlog_hosts: raw log kept (never commit it): {}", log.display());
    } else {
        let _ = std::fs::remove_file(log);
    }
    if text.is_empty() {
        return Err(Error::Runtime("the browser wrote no network log".into()));
    }
    let mut run = Map::new();
    run.insert("hosts".into(), Value::Map(hosts(&text)));
    run.insert("build".into(), build_of(&text).map(Value::from).unwrap_or(Value::Null));
    if let Some(parts) = digest(&text, names, Some(launched))?.into_object() {
        run.extend(parts);
    }
    run.insert("arrived".into(), Value::Map(held));
    Ok(Value::Map(run))
}

/// One fresh profile; with `again` also a later start of the same profile, under "again".
pub fn capture(hooks: &Hooks, c: &Capture, err: &mut dyn Write) -> Result<Value> {
    std::fs::create_dir_all(&c.work)?;
    let profile = files::mkdtemp("netlog-", &c.work)?;
    let done = (|| -> Result<Value> {
        if !c.prefs.is_empty() {
            seed_prefs(&profile, &c.prefs)?;
        }
        let mut server = PingServer::new()?;
        let mut extra = c.switches.clone();
        extra.push(c.page.clone().unwrap_or_else(|| server.url("page")));
        let name = profile
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let parent = profile.parent().unwrap_or(&c.work).to_path_buf();
        let names = c.names.as_ref();
        let result = one(
            hooks,
            &c.browser,
            &profile,
            &parent.join(format!("{name}.json")),
            c.seconds,
            &extra,
            c.visible,
            names,
            c.keep_log,
            err,
        );
        let mut result = match result {
            Ok(result) => result,
            Err(e) => {
                server.shutdown();
                return Err(e);
            }
        };
        if c.again {
            let later = one(
                hooks,
                &c.browser,
                &profile,
                &parent.join(format!("{name}-again.json")),
                c.seconds,
                &extra,
                c.visible,
                names,
                c.keep_log,
                err,
            );
            match later {
                Ok(later) => {
                    if let Value::Map(map) = &mut result {
                        map.insert("again".into(), later);
                    }
                }
                Err(e) => {
                    server.shutdown();
                    return Err(e);
                }
            }
        }
        server.shutdown();
        Ok(result)
    })();
    for _ in 0..10 {
        // a file still held a moment after the stop: try again
        files::rmtree(&profile);
        if !profile.exists() {
            break;
        }
        (hooks.sleep)(1.0);
    }
    done
}

fn number(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(0.0)
}

fn count(map: &mut Map, key: &str) {
    let n = map.get(key).and_then(Value::as_i64).unwrap_or(0);
    map.insert(key.to_string().into(), json!(n + 1));
}

/// Per host over all runs: in how many runs, requests per run, when first, who asked, for what, answers.
pub fn by_host(runs: &[Value]) -> Map {
    struct Host {
        runs: BTreeSet<usize>,
        requests: BTreeMap<usize, i64>,
        first: BTreeMap<usize, f64>,
        asked_by: Map,
        paths: Map,
        answers: Map,
    }
    let mut order: Vec<String> = Vec::new();
    let mut table: HashMap<String, Host> = HashMap::new();
    for (index, run) in runs.iter().enumerate() {
        for r in run.get("requests").and_then(Value::as_array).into_iter().flatten() {
            let host = py::str_of(r.get("host"));
            let h = table.entry(host.clone()).or_insert_with(|| {
                order.push(host.clone());
                Host {
                    runs: BTreeSet::new(),
                    requests: BTreeMap::new(),
                    first: BTreeMap::new(),
                    asked_by: Map::new(),
                    paths: Map::new(),
                    answers: Map::new(),
                }
            });
            h.runs.insert(index);
            *h.requests.entry(index).or_insert(0) += 1;
            let at = number(r.get("at"));
            let first = h.first.get(&index).copied().unwrap_or(at);
            h.first.insert(index, first.min(at));
            count(&mut h.asked_by, &py::str_of(r.get("asked_by")));
            count(
                &mut h.paths,
                &format!("{} {}", py::str_of(r.get("method")), py::str_of(r.get("path"))),
            );
            let answer = r.get("answer").filter(|a| py::truthy(a)).map(py::str);
            let answer = answer.unwrap_or_else(|| {
                if py::truthy_of(r.get("sent")) {
                    "no answer".into()
                } else {
                    "not sent".into()
                }
            });
            count(&mut h.answers, &answer);
        }
    }
    let mut out = Map::new();
    for host in order {
        let h = &table[&host];
        let first: Vec<Value> = h.runs.iter().map(|i| json!(h.first[i])).collect();
        out.insert(
            host.clone().into(),
            json!({"runs": h.runs.len(), "requests": h.runs.iter().map(|i| h.requests[i]).collect::<Vec<_>>(),
                   "first": first, "asked_by": h.asked_by, "paths": h.paths, "answers": h.answers}),
        );
    }
    out
}

fn span(values: &[f64]) -> String {
    let low = thoron_common::python::min(values).unwrap_or(f64::INFINITY);
    let high = thoron_common::python::max(values).unwrap_or(f64::NEG_INFINITY);
    if low == high {
        py::format_g(low)
    } else {
        format!("{} to {}", py::format_g(low), py::format_g(high))
    }
}

fn top(counted: &Map, most: usize) -> String {
    let mut ranked: Vec<(&Text, i64)> = counted
        .iter()
        .map(|(name, n)| (name, n.as_i64().unwrap_or(0)))
        .collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let shown: Vec<String> = ranked
        .iter()
        .take(most)
        .map(|(name, n)| format!("`{name}` ({n})"))
        .collect();
    let more = if ranked.len() > most {
        format!(", {} more", ranked.len() - most)
    } else {
        String::new()
    };
    shown.join(", ") + &more
}

/// The hosts of a measurement as a table, most mentioned first.
pub fn to_markdown(found: &Map, label: &str, seconds: f64, page: &str) -> String {
    let mut out = vec![
        format!("# Hosts contacted by a fresh {label} profile"),
        String::new(),
        format!(
            "Measured with `thoron-qa-linux netlog-hosts`: headless, throwaway profile, {page}, {} s, no user action.",
            py::format_g(seconds)
        ),
        String::new(),
        "| Host | Log entries |".into(),
        "|---|---|".into(),
    ];
    let mut rows: Vec<(&Text, i64)> = found.iter().map(|(h, n)| (h, n.as_i64().unwrap_or(0))).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    out.extend(rows.iter().map(|(h, n)| format!("| {h} | {n} |")));
    if found.is_empty() {
        out.push("| (none) | 0 |".into());
    }
    out.join("\n") + "\n"
}

fn floats(values: Option<&Value>) -> Vec<f64> {
    values
        .and_then(Value::as_array)
        .map(|v| v.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_default()
}

/// The requests of all runs by host, the names only looked up, the connections opened ahead, and what arrived
/// in the profile.
pub fn detail_markdown(runs: &[Value]) -> String {
    let count = runs.len();
    let mut out = vec![
        "## Requests".to_string(),
        String::new(),
        "Times are seconds after the browser was started; counts are requests in a run.".into(),
        String::new(),
        format!("| Host | In runs (of {count}) | Requests | First at | Asked by | Asked for | Answers |"),
        "|---|---|---|---|---|---|---|".into(),
    ];
    let table = by_host(runs);
    let mut hosts: Vec<(&Text, &Value)> = table.iter().map(|(k, v)| (k, v)).collect();
    // key=lambda kv: (statistics.median(kv[1]["first"]), kv[0]): the tuples compared as Python compares them
    thoron_common::pysort::sort_by_key(
        &mut hosts,
        |(host, h)| (py::median(&floats(h.get("first"))), *host),
        |a, b| if a.0 == b.0 { a.1 < b.1 } else { a.0 < b.0 },
        false,
    );
    let empty = Map::new();
    let map_of = |h: &Value, key: &str| h.get(key).and_then(Value::as_object).cloned().unwrap_or(empty.clone());
    for (host, h) in hosts {
        out.push(format!(
            "| {host} | {} | {} | {} | {} | {} | {} |",
            py::str_of(h.get("runs")),
            span(&floats(h.get("requests"))),
            span(&floats(h.get("first"))),
            top(&map_of(h, "asked_by"), 3),
            top(&map_of(h, "paths"), 3),
            top(&map_of(h, "answers"), 3)
        ));
    }
    if table.is_empty() {
        out.push("| (none) | 0 | 0 | | | | |".into());
    }
    let mut looked: BTreeMap<String, usize> = BTreeMap::new();
    for run in runs {
        for host in run
            .get("lookups")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(h, _)| h)
        {
            *looked.entry(host.to_string_lossy()).or_insert(0) += 1;
        }
    }
    if !looked.is_empty() {
        let shown: Vec<String> = looked
            .iter()
            .map(|(h, n)| format!("`{h}` (in {n} of {count})"))
            .collect();
        out.push(String::new());
        out.push(format!("Looked up without a request: {}", shown.join(", ")));
    }
    let mut ahead: BTreeMap<String, BTreeMap<usize, Vec<f64>>> = BTreeMap::new();
    for (index, run) in runs.iter().enumerate() {
        for opened in run.get("preconnects").and_then(Value::as_array).into_iter().flatten() {
            ahead
                .entry(py::str_of(opened.get("host")))
                .or_default()
                .entry(index)
                .or_default()
                .push(number(opened.get("at")));
        }
    }
    if !ahead.is_empty() {
        let shown: Vec<String> = ahead
            .iter()
            .map(|(host, per)| {
                let counts: Vec<f64> = per.values().map(|t| t.len() as f64).collect();
                let firsts: Vec<f64> = per
                    .values()
                    .map(|t| thoron_common::python::min(t).unwrap_or(f64::INFINITY))
                    .collect();
                format!(
                    "`{host}` (in {} of {count}, {} a run, first at {})",
                    per.len(),
                    span(&counts),
                    span(&firsts)
                )
            })
            .collect();
        out.push(String::new());
        out.push(format!(
            "Connected to before any request (preconnect): {}",
            shown.join(", ")
        ));
    }
    let mut held: BTreeMap<String, usize> = BTreeMap::new();
    for run in runs {
        for name in run
            .get("arrived")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(n, _)| n)
        {
            *held.entry(name.to_string_lossy()).or_insert(0) += 1;
        }
    }
    if !held.is_empty() {
        let shown: Vec<String> = held
            .iter()
            .map(|(name, n)| format!("{name} (in {n} of {count})"))
            .collect();
        out.push(String::new());
        out.push(format!("Components in the profile at the end: {}", shown.join(", ")));
    }
    out.join("\n") + "\n"
}

/// Which of the named hosts a run contacted or mentioned in its log.
pub fn contacted(runs: &[Value], names: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    for run in runs {
        for host in run
            .get("hosts")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(h, _)| h)
        {
            seen.insert(host.to_string_lossy());
        }
        for r in run.get("requests").and_then(Value::as_array).into_iter().flatten() {
            seen.insert(py::str_of(r.get("host")));
        }
    }
    let wanted: BTreeSet<String> = names.iter().map(|n| n.to_lowercase()).collect();
    seen.intersection(&wanted).cloned().collect()
}

/// `--pref NAME=VALUE`: the name and the value (JSON when it reads as JSON, the text otherwise); the error text
/// when it is not NAME=VALUE.
pub fn pref(text: &str) -> std::result::Result<(String, Value), String> {
    match text.split_once('=') {
        Some((name, value)) if !name.is_empty() => {
            Ok((name.to_string(), py::loads(value).unwrap_or_else(|_| json!(value))))
        }
        _ => Err(format!("{} is not NAME=VALUE", repr(text))),
    }
}

/// `type=_pref` for argparse: an ArgumentTypeError with [`pref`]'s text.
fn pref_type(text: &str) -> std::result::Result<(), Option<String>> {
    pref(text).map(|_| ()).map_err(Some)
}

fn add_hosts(into: &mut Map, from: Option<&Value>) {
    for (h, n) in from.and_then(Value::as_object).into_iter().flatten() {
        let have = into.get(h).and_then(Value::as_i64).unwrap_or(0);
        into.insert(h.clone(), json!(have + n.as_i64().unwrap_or(0)));
    }
}

fn opts() -> Vec<Opt> {
    vec![
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text).required(),
        Opt::new("--seconds", Kind::Float),
        Opt::new("--runs", Kind::Int).help("how many fresh profiles to measure, one after another"),
        Opt::new("--label", Kind::Text),
        Opt::new("--switch", Kind::List)
            .metavar("SWITCH")
            .help("one more browser switch, written --switch=--name=value; may be repeated"),
        Opt::new("--pref", Kind::List)
            .typed("_pref", pref_type)
            .metavar("NAME=VALUE")
            .help("a preference the profile starts with (VALUE as JSON); may be repeated"),
        Opt::new("--annotations", Kind::Text).help("a Chromium checkout's annotations.xml, to name every caller"),
        Opt::new("--page", Kind::Text).help("the page to open instead of the local one, for example chrome://newtab/"),
        Opt::new("--absent", Kind::List)
            .metavar("HOST")
            .help("a host that must not be contacted; may be repeated"),
        Opt::new("--keep-log", Kind::Flag).help("keep the raw logs in --work (never commit them)"),
        Opt::new("--visible", Kind::Flag)
            .help("a person's first start: a real window with the first-run page (not headless)"),
        Opt::new("--again", Kind::Flag).help("also a later start of the same profile, measured on its own"),
        Opt::new("--md", Kind::Text),
        Opt::new("--json", Kind::Text)
            .help("what was measured, run by run, with the SHA-256 of the browser binary that ran (binary_sha256)"),
    ]
}

/// `main(argv)` with the capture `capture` does: the exit code.
pub fn main_with(
    argv: &[String],
    capture: &mut dyn FnMut(&Capture, &mut dyn Write) -> Result<Value>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let opts = opts();
    let prog = format!("{} netlog-hosts", cli::PROGRAM);
    let a = match cli::parse(&prog, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    // type=_pref: argparse checked each one as it read it
    let mut prefs = Map::new();
    for (name, value) in a.list("--pref").iter().filter_map(|text| pref(text).ok()) {
        prefs.insert(name.into(), value);
    }
    let seconds = a.float("--seconds").unwrap_or(120.0);
    let label = a.get("--label").unwrap_or("browser").to_string();
    let switches = a.list("--switch");
    let page = a.get("--page").map(String::from);
    let visible = a.flag("--visible");
    let runs = (|| -> Result<Vec<Value>> {
        let names = match a.get("--annotations") {
            Some(path) => Some(load_annotations(&files::read_text_lossy_py(Path::new(path))?)),
            None => None,
        };
        let job = Capture {
            browser: PathBuf::from(a.get("--browser").unwrap_or_default()),
            work: PathBuf::from(a.get("--work").unwrap_or_default()),
            seconds,
            switches: switches.clone(),
            prefs: prefs.clone(),
            names,
            keep_log: a.flag("--keep-log"),
            page: page.clone(),
            visible,
            again: a.flag("--again"),
        };
        (0..a.int("--runs").unwrap_or(1).max(1))
            .map(|_| capture(&job, err))
            .collect()
    })();
    let runs = match runs {
        Ok(runs) => runs,
        Err(e) if e.is_runtime() || e.is_os() || matches!(e, Error::Expired(_)) => {
            let _ = writeln!(err, "netlog_hosts: {e}");
            return 1;
        }
        Err(e) => return machine::stopped(err, &e),
    };
    let mut found = Map::new();
    for run in &runs {
        add_hosts(&mut found, run.get("hosts"));
    }
    let mut opened = match &page {
        Some(page) => format!("the page `{page}`"),
        None => "one local page".to_string(),
    };
    if visible {
        opened.push_str(", in a real window as a person's first start (the first-run page)");
    }
    let mut md = to_markdown(&found, &label, seconds, &opened) + "\n" + &detail_markdown(&runs);
    let later: Vec<Value> = runs.iter().filter_map(|run| run.get("again").cloned()).collect();
    if !later.is_empty() {
        let mut found_later = Map::new();
        for run in &later {
            add_hosts(&mut found_later, run.get("hosts"));
        }
        md += &("\n## A later start of the same profile\n\n".to_string()
            + &to_markdown(&found_later, &format!("{label} (later start)"), seconds, &opened)
            + "\n"
            + &detail_markdown(&later));
    }
    let written = (|| -> Result<()> {
        if let Some(path) = a.get("--md") {
            let path = Path::new(path);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            files::write_text_newline(path, &md, "\n")?;
        }
        if let Some(path) = a.get("--json") {
            let path = Path::new(path);
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let builds: BTreeSet<String> = runs
                .iter()
                .map(|run| {
                    run.get("build")
                        .filter(|b| py::truthy(b))
                        .map(py::str)
                        .unwrap_or_else(|| "unknown".into())
                })
                .collect();
            let builds: Vec<String> = builds.into_iter().collect();
            let build = if builds.len() == 1 {
                json!(builds[0])
            } else {
                json!(builds)
            };
            // the binary that was measured (ROADMAP Q.16): the release takes the report only for its own
            let binary = thoron_qa::binary::binary_sha256(Path::new(a.get("--browser").unwrap_or_default()), None);
            let saved = json!({"label": label, "build": build, "binary_sha256": binary, "seconds": seconds,
                               "switches": switches, "prefs": prefs, "page": page, "runs": runs});
            files::write_text(path, &(py::dumps_indent(&saved, 1) + "\n"))?;
        }
        Ok(())
    })();
    if let Err(e) = written {
        return machine::stopped(err, &e);
    }
    let _ = writeln!(out, "{md}");
    let still = contacted(&runs, &a.list("--absent"));
    if !still.is_empty() {
        let _ = writeln!(err, "netlog_hosts: contacted although --absent: {}", still.join(", "));
        return 1;
    }
    0
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let hooks = Hooks::default();
    main_with(argv, &mut |job, err| capture(&hooks, job, err), out, err)
}
