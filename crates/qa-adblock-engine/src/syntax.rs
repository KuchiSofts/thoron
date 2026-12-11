// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-syntax-check`: native ad blocking, the rest of the filter syntax, checked end to
//! end and offline (ROADMAP P5.22): procedural hide rules (`:shadow()` among them), `$removeparam`, `$csp`,
//! `$permissions` and `method=`, each with the first real rule of the bundled lists a page can be built for, in
//! four modes (control, native, frame, site-off), and the page-side runner for procedural rules on a fixture
//! page. The whole text is [`crate::texts::SYNTAX_DOC`]. What other checks share of it (the launch, a page
//! opened as written, the 1x1 GIF) is in thoron-qa.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use thoron_common::pyjson::{json, Map, Text, Value};
use thoron_qa::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::{evaluate, launch, navigate, GIF};
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Request, Responder, Server};
use thoron_qa::py;

use crate::common::{self, full, get, Stop};
use crate::Options;

pub const MODES: [&str; 4] = ["control", "native", "frame", "site-off"];
/// The removeparam rules that are used are for every site, so the page gets a name of its own.
pub const PARAM_HOST: &str = "param-check.test";
pub const RESULT_TIMEOUT_S: f64 = 60.0;
/// A page reports this long after it has loaded.
pub const REPORT_AFTER_MS: u32 = 2500;
pub const TAGS: [&str; 9] = ["div", "span", "a", "p", "section", "article", "aside", "li", "button"];
const SIMPLE: &str = r"(?:[a-z][a-z0-9]*)?(?:[.#][A-Za-z][A-Za-z0-9_-]*)+";
const HOST: &str = r"([a-z0-9.-]+)";
/// The kinds of procedural rules, in the order the lists are searched for them.
pub const RULE_KINDS: [&str; 6] = ["has-text", "upward", "remove", "remove-class", "remove-attr", "style"];
/// What the csp page tries is a worker; a policy that also limits scripts would stop the page's own script.
pub const CSP_NEEDS: &str = "worker-src 'none'";
/// The permissions rules that are used are for every site but those on the PC itself, so the page gets a name
/// of its own.
pub const PERMISSIONS_HOST: &str = "perm-check.test";
pub const CSP_NOT: [&str; 3] = ["script-src", "default-src", "sandbox"];
pub const IN_FRAMES: [&str; 7] = [
    "has-text",
    "upward",
    "remove",
    "remove-class",
    "remove-attr",
    "style",
    "shadow",
];

static RULES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        full(&format!(r"{HOST}##({SIMPLE}):has-text\(([A-Za-z][A-Za-z ]{{2,30}})\)")),
        full(&format!(r"{HOST}##({SIMPLE}):upward\(([1-4])\)")),
        full(&format!(r"{HOST}##({SIMPLE}):remove\(\)")),
        full(&format!(r"{HOST}##({SIMPLE}):remove-class\(([A-Za-z][A-Za-z0-9_-]*)\)")),
        full(&format!(r"{HOST}##({SIMPLE}):remove-attr\(([a-z][a-z0-9-]*)\)")),
        full(&format!(
            r"{HOST}##({SIMPLE}):style\((display|overflow|opacity|visibility|position): ?([a-z0-9.]+) !important;?\)"
        )),
    ]
});
static PARAM_RE: LazyLock<Regex> = LazyLock::new(|| full(r"\$removeparam=([A-Za-z_][A-Za-z0-9_]*)"));
static CSP_ADDRESS_RE: LazyLock<Regex> = LazyLock::new(|| full(r"\|\|([a-z0-9.-]+)\^\$csp=([^,]+)"));
static CSP_DOMAIN_RE: LazyLock<Regex> = LazyLock::new(|| full(r"\*?\$(?:doc,|document,)?csp=([^,]+),domain=(\S+)"));
static PERMISSIONS_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\*\$permissions=([a-z][a-z0-9-]*)=\(\),from=~[^,|]+(?:\|~[^,|]+)*"));
static METHOD_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"\|\|([a-z0-9.-]+)((?:/[a-z0-9._-]+)+)\$method=(?:post|POST)"));
static PERMISSIONS_KEPT_RE: LazyLock<Regex> =
    LazyLock::new(|| full(r"@@\|\|([a-z0-9.-]+)\^\$permissions=([a-z][a-z0-9-]*)=\(\)"));
/// host##outer:has(:shadow(inner)), with both parts made of compound selectors the page can be built from.
static SHADOW_RE: LazyLock<Regex> = LazyLock::new(|| full(r"([a-z0-9.-]+)##(.+?):has\(:shadow\((.+)\)\)"));
static COMPOUND: LazyLock<Regex> = LazyLock::new(|| {
    full(r#"([a-z][a-z0-9]*)?((?:#[A-Za-z_][\w-]*|\.[A-Za-z_][\w-]*|\[[a-z][a-z0-9-]*(?:[\^*]?="[^"]*")?\])*)"#)
});
static PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"#([A-Za-z_][\w-]*)|\.([A-Za-z_][\w-]*)|\[([a-z][a-z0-9-]*)(?:([\^*]?)="([^"]*)")?\]"#)
        .expect("a valid pattern")
});
static SIMPLE_RE: LazyLock<Regex> = LazyLock::new(|| full(r"([a-z][a-z0-9]*)?((?:[.#][A-Za-z][A-Za-z0-9_-]*)+)"));
static SIMPLE_PART: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"([.#])([A-Za-z][A-Za-z0-9_-]*)").expect("a valid pattern"));
static NAME_RE: LazyLock<Regex> = LazyLock::new(|| full(r"[a-z0-9.-]+"));

/// A value the style page starts from, other than the rule's.
pub fn style_start(property: &str) -> (&'static str, &'static str) {
    match property {
        "display" => ("inline", "block"),
        "overflow" => ("hidden", "scroll"),
        "opacity" => ("0.5", "0.25"),
        "visibility" => ("hidden", "collapse"),
        _ => ("absolute", "relative"),
    }
}

/// The element a simple selector describes.
#[derive(Clone, Debug, PartialEq)]
pub struct Simple {
    pub tag: String,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

/// `parse_simple()`: a selector made of an optional tag name, classes and at most one id, as the element it
/// describes.
pub fn parse_simple(selector: &str) -> Option<Simple> {
    let m = SIMPLE_RE.captures(selector)?;
    let tag = m.get(1).map(|t| t.as_str());
    if tag.is_some_and(|t| !TAGS.contains(&t)) {
        return None;
    }
    let mut ids = Vec::new();
    let mut classes = Vec::new();
    for part in SIMPLE_PART.captures_iter(&m[2]) {
        if &part[1] == "#" {
            ids.push(part[2].to_string());
        } else {
            classes.push(part[2].to_string());
        }
    }
    if ids.len() > 1 {
        return None;
    }
    Some(Simple {
        tag: tag.unwrap_or("div").to_string(),
        id: ids.pop(),
        classes,
    })
}

/// `element_html()`: the element a simple selector describes, marked with data-check so the page can find it
/// again; a ValueError for any other selector.
pub fn element_html(
    selector: &str,
    check: &str,
    text: &str,
    attrs: &[(&str, &str)],
    style: Option<&str>,
    close: bool,
) -> Result<String> {
    let e = parse_simple(selector).ok_or_else(|| Error::Value(selector.to_string()))?;
    let mut out = format!("<{}", e.tag);
    if let Some(id) = &e.id {
        out += &format!(" id=\"{id}\"");
    }
    if !e.classes.is_empty() {
        out += &format!(" class=\"{}\"", e.classes.join(" "));
    }
    out += &format!(" data-check=\"{check}\"");
    for (name, value) in attrs {
        out += &format!(" {name}=\"{value}\"");
    }
    if let Some(style) = style {
        out += &format!(" style=\"{style}\"");
    }
    out += &format!(">{text}");
    if close {
        out += &format!("</{}>", e.tag);
    }
    Ok(out)
}

/// `compound_html()`: the opening tag of an element that a compound selector (a tag, #id, .class, [name],
/// [name="v"], [name^="v"], [name*="v"]) describes, or None for any other selector.
pub fn compound_html(compound: &str, extra: &str) -> Option<String> {
    let m = COMPOUND.captures(compound)?;
    if compound.is_empty() {
        return None;
    }
    let tag = m.get(1).map(|t| t.as_str());
    if tag.is_some_and(|t| !TAGS.contains(&t) && !["ins", "iframe", "img"].contains(&t)) {
        return None;
    }
    let mut element_id: Option<String> = None;
    let mut classes = Vec::new();
    let mut attrs = Vec::new();
    for part in PART.captures_iter(&m[2]) {
        if let Some(id) = part.get(1) {
            element_id = Some(id.as_str().to_string());
        } else if let Some(class) = part.get(2) {
            classes.push(class.as_str().to_string());
        } else {
            let name = &part[3];
            let value = match part.get(5) {
                None => "1".to_string(),
                Some(v) => {
                    let how = part.get(4).map(|h| h.as_str()).unwrap_or("");
                    format!("{}{}", v.as_str(), if how == "^" { "1" } else { "" })
                }
            };
            if name == "id" {
                element_id = Some(value);
            } else {
                attrs.push(format!("{name}=\"{value}\""));
            }
        }
    }
    let mut out = vec![tag.unwrap_or("div").to_string()];
    if let Some(id) = element_id.filter(|id| !id.is_empty()) {
        out.push(format!("id=\"{id}\""));
    }
    if !classes.is_empty() {
        out.push(format!("class=\"{}\"", classes.join(" ")));
    }
    out.extend(attrs);
    if !extra.is_empty() {
        out.push(extra.to_string());
    }
    Some(format!("<{}>", out.join(" ")))
}

/// `chain_html()`: elements nested as a chain of compound selectors joined by " > " describes them.
pub fn chain_html(chain: &str) -> Option<String> {
    let opened: Vec<String> = chain
        .split(" > ")
        .map(|part| compound_html(part, ""))
        .collect::<Option<_>>()?;
    let closing: String = opened
        .iter()
        .rev()
        .map(|tag| {
            let name = tag[1..].split(' ').next().unwrap_or("");
            format!("</{}>", name.trim_end_matches('>'))
        })
        .collect();
    Some(opened.concat() + &closing)
}

fn fit(host: &str) -> bool {
    !NOT_FOR_REPORTS.iter().any(|word| host.contains(word))
}

fn csp_case(lines: &[&str]) -> Option<Value> {
    let mut by_domain: Option<Value> = None;
    for line in lines {
        if !line.contains(CSP_NEEDS)
            || line.starts_with('!')
            || line.starts_with("@@")
            || CSP_NOT.iter().any(|word| line.contains(word))
        {
            continue;
        }
        if let Some(m) = CSP_ADDRESS_RE.captures(line).filter(|m| fit(&m[1])) {
            return Some(json!({"host": &m[1], "policy": py::strip(&m[2]), "by_address": true}));
        }
        if by_domain.is_none() {
            if let Some(m) = CSP_DOMAIN_RE.captures(line) {
                let hosts: Vec<&str> = m[2].split('|').filter(|h| NAME_RE.is_match(h) && fit(h)).collect();
                if let Some(host) = hosts.first() {
                    by_domain = Some(json!({"host": host, "policy": py::strip(&m[1]), "by_address": false}));
                }
            }
        }
    }
    by_domain
}

/// `cases()`: the first usable rule of each kind in the lists. A kind without one is left out.
pub fn cases(lists_text: &str) -> Map {
    let lines = common::lines(lists_text);
    let mut out = Map::new();
    for line in &lines {
        for (kind, rule) in RULE_KINDS.iter().zip(RULES.iter()) {
            if out.contains_key(*kind) {
                continue;
            }
            let Some(m) = rule.captures(line) else { continue };
            if !fit(&m[1]) || parse_simple(&m[2]).is_none() {
                continue;
            }
            let mut case = Map::new();
            case.insert("host".into(), json!(&m[1]));
            case.insert("selector".into(), json!(&m[2]));
            match *kind {
                "has-text" => {
                    case.insert("text".into(), json!(&m[3]));
                }
                "upward" => {
                    case.insert("levels".into(), json!(py::int(&m[3]).unwrap_or(0)));
                }
                "remove-class" | "remove-attr" => {
                    case.insert("name".into(), json!(&m[3]));
                }
                "style" => {
                    let (first, second) = style_start(&m[3]);
                    let initial = if &m[4] == first { second } else { first };
                    case.insert("property".into(), json!(&m[3]));
                    case.insert("value".into(), json!(&m[4]));
                    case.insert("initial".into(), json!(initial));
                }
                _ => {}
            }
            out.insert(kind.to_string().into(), Value::Map(case));
        }
        if !out.contains_key("removeparam") {
            if let Some(m) = PARAM_RE.captures(line) {
                out.insert("removeparam".into(), json!({"host": PARAM_HOST, "name": &m[1]}));
            }
        }
        if !out.contains_key("method") {
            if let Some(m) = METHOD_RE.captures(line).filter(|m| fit(&m[1])) {
                out.insert("method".into(), json!({"host": &m[1], "path": &m[2], "method": "POST"}));
            }
        }
    }
    if let Some(csp) = csp_case(&lines) {
        out.insert("csp".into(), csp);
    }
    for line in &lines {
        if let Some(m) = SHADOW_RE.captures(line) {
            if fit(&m[1]) && compound_html(&m[2], "").is_some() && chain_html(&m[3]).is_some() {
                out.insert("shadow".into(), json!({"host": &m[1], "outer": &m[2], "inner": &m[3]}));
                break;
            }
        }
    }
    let features: Vec<String> = lines
        .iter()
        .filter_map(|line| PERMISSIONS_RE.captures(line).map(|m| m[1].to_string()))
        .collect();
    if !features.is_empty() {
        out.insert(
            "permissions".into(),
            json!({"host": PERMISSIONS_HOST, "features": features}),
        );
        for line in &lines {
            if let Some(m) = PERMISSIONS_KEPT_RE.captures(line) {
                if features.iter().any(|f| f == &m[2]) && fit(&m[1]) {
                    out.insert(
                        "permissions-kept".into(),
                        json!({"host": &m[1], "kept": &m[2], "features": features}),
                    );
                    break;
                }
            }
        }
    }
    out
}

fn text_of(case: &Value, key: &str) -> String {
    get(case, key).map(py::str).unwrap_or_default()
}

/// `hosts()`: the names of every case's site, sorted.
pub fn hosts(found: &Map) -> Vec<String> {
    let mut names: Vec<String> = found.values().map(|case| text_of(case, "host")).collect();
    names.sort();
    names.dedup();
    names
}

fn dirty(case: &Value) -> String {
    format!("{}=abc&keep=1", text_of(case, "name"))
}

/// `page_path()`: the address of a case's page on its site.
pub fn page_path(kind: &str, case: &Value) -> String {
    if kind == "removeparam" {
        format!("/clean.html?{}", dirty(case))
    } else {
        format!("/{kind}.html")
    }
}

fn dumps_text(text: &str) -> String {
    py::dumps(&json!(text))
}

fn dumps_option(text: Option<String>) -> String {
    py::dumps(&text.map(Value::from).unwrap_or(Value::Null))
}

/// `page_html()`: the page for one case. It reports to /result/<kind> a while after it has loaded.
pub fn page_html(kind: &str, case: &Value) -> Result<String> {
    let mut script = String::new();
    let body;
    let report;
    match kind {
        "has-text" => {
            let selector = text_of(case, "selector");
            body = element_html(&selector, "yes", &text_of(case, "text"), &[], None, true)?
                + &element_html(&selector, "no", "plain words", &[], None, true)?;
            report = "{yes: hidden(q('yes')), no: hidden(q('no'))}".to_string();
        }
        "upward" => {
            let n = get(case, "levels").and_then(Value::as_i64).unwrap_or(0);
            let levels: String = (1..=n + 1)
                .rev()
                .map(|level| format!("<div data-level=\"{level}\">"))
                .collect();
            body = levels
                + &element_html(&text_of(case, "selector"), "start", "ad", &[], None, true)?
                + &"</div>".repeat((n + 1).max(0) as usize);
            report = format!("{{target: hidden(level({n})), above: hidden(level({}))}}", n + 1);
        }
        "remove" => {
            body = element_html(&text_of(case, "selector"), "gone", "ad", &[], None, true)?;
            report = "{present: !!q('gone')}".to_string();
        }
        "remove-class" => {
            let mut selector = text_of(case, "selector");
            let name = text_of(case, "name");
            let classes = parse_simple(&selector)
                .ok_or_else(|| Error::Value(selector.clone()))?
                .classes;
            if !classes.contains(&name) {
                selector += &format!(".{name}");
            }
            body = element_html(&selector, "el", "link", &[], None, true)?;
            report = format!("{{has: q('el').classList.contains({})}}", dumps_text(&name));
        }
        "remove-attr" => {
            let name = text_of(case, "name");
            body = element_html(&text_of(case, "selector"), "el", "link", &[(&name, "x")], None, true)?;
            report = format!("{{has: q('el').hasAttribute({})}}", dumps_text(&name));
        }
        "style" => {
            let property = text_of(case, "property");
            let style = format!("{property}: {}", text_of(case, "initial"));
            body = element_html(&text_of(case, "selector"), "el", "text", &[], Some(&style), true)?;
            report = format!(
                "{{value: getComputedStyle(q('el')).getPropertyValue({})}}",
                dumps_text(&property)
            );
        }
        "removeparam" => {
            let dirty = dirty(case);
            body = format!(
                "<img src=\"/shape.gif?{dirty}\" width=\"1\" height=\"1\" alt=\"\">\
                 <iframe src=\"/inner.html?{dirty}\" width=\"100\" height=\"50\"></iframe>"
            );
            script = format!("fetch('/data.json?{dirty}').catch(() => {{}});");
            report = "{search: location.search}".to_string();
        }
        "csp" => {
            body = "<p>policy check</p>".to_string();
            script = "const violations = [];\
                      document.addEventListener('securitypolicyviolation', (e) => \
                      violations.push({directive: e.effectiveDirective, policy: e.originalPolicy}));\
                      let worker = 'started';\
                      try { new Worker('/worker.js'); } catch (e) { worker = 'refused'; }"
                .to_string();
            report = "{worker, violations}".to_string();
        }
        "shadow" => {
            body = "<p>shadow check</p>".to_string();
            let inner_chain = text_of(case, "inner");
            let inner = dumps_option(chain_html(&inner_chain));
            let plain = if inner_chain.contains(" > ") {
                let head = inner_chain.rsplit_once(" > ").map(|(h, _)| h).unwrap_or("");
                dumps_option(chain_html(head))
            } else {
                dumps_text("<p>plain</p>")
            };
            let outer = dumps_option(compound_html(&text_of(case, "outer"), "data-check=CHECK"));
            script = format!(
                "const make = (check, options, content) => {{\
                 const t = document.createElement('template');\
                 t.innerHTML = {outer}.replace('CHECK', JSON.stringify(check)) + '</div>';\
                 const host = t.content.firstElementChild; document.body.appendChild(host);\
                 host.attachShadow(options).innerHTML = content; }};\
                 make('open', {{mode: 'open'}}, {inner});\
                 make('closed', {{mode: 'closed'}}, {inner});\
                 make('plain', {{mode: 'open'}}, {plain});"
            );
            // the runner marks what a rule finds with an attribute of 12 small letters
            script += "const marked = (e) => !!e && e.getAttributeNames().some((n) => /^[a-z]{12}$/.test(n));";
            report = "{open: marked(q('open')), closed: marked(q('closed')), plain: marked(q('plain'))}".to_string();
        }
        "method" => {
            body = "<p>method check</p>".to_string();
            let path = text_of(case, "path");
            script = format!(
                "const sent = {{}};\
                 fetch('{path}', {{method: 'POST', body: 'x'}})\
                 .then(() => {{ sent.post = 'loaded'; }}, () => {{ sent.post = 'blocked'; }});\
                 fetch('{path}').then(() => {{ sent.get = 'loaded'; }}, () => {{ sent.get = 'blocked'; }});"
            );
            report = "sent".to_string();
        }
        "permissions" | "permissions-kept" => {
            body = "<p>features check</p>".to_string();
            // only a feature this browser has can be on or off
            let features = py::dumps(get(case, "features").unwrap_or(&Value::Null));
            script = format!(
                "const names = {features};\
                 const policy = document.featurePolicy;\
                 const known = policy ? names.filter((n) => policy.features().includes(n)) : [];\
                 const allowed = known.filter((n) => policy.allowsFeature(n));"
            );
            report = "{known, allowed}".to_string();
        }
        other => return Err(Error::Value(other.to_string())),
    }
    Ok(format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <title>Thoron syntax check, {kind}</title></head><body>{body}\
         <script>const hidden = (e) => !!e && getComputedStyle(e).display === 'none';\
         const q = (name) => document.querySelector('[data-check=' + JSON.stringify(name) + ']');\
         const level = (n) => document.querySelector('[data-level=' + JSON.stringify(String(n)) + ']');\
         {script}\
         addEventListener('load', () => setTimeout(() => \
         fetch('/result/{kind}', {{method: 'POST', body: JSON.stringify({report})}}), {REPORT_AFTER_MS}));\
         </script></body></html>"
    ))
}

/// `page_headers()`: headers the site itself sends with a case's page. The permissions page comes with a policy
/// of the site's own that keeps every feature for the site: the rules must win over it.
pub fn page_headers(kind: &str, case: &Value) -> Vec<(String, String)> {
    if kind == "permissions" {
        let features: Vec<String> = get(case, "features")
            .and_then(Value::as_array)
            .map(|list| list.iter().map(|f| format!("{}=(self)", py::str(f))).collect())
            .unwrap_or_default();
        return vec![("Permissions-Policy".into(), features.join(", "))];
    }
    Vec::new()
}

/// `framed()`: the kinds that are checked inside a frame of another site's page. A csp rule that goes by the
/// site of the page (`domain=`) does not apply there; removeparam brings a frame of its own.
pub fn framed(found: &Map) -> Vec<String> {
    let mut kinds: Vec<String> = IN_FRAMES
        .iter()
        .filter(|kind| found.contains_key(**kind))
        .map(|kind| kind.to_string())
        .collect();
    if found
        .get("csp")
        .is_some_and(|csp| py::truthy_of(get(csp, "by_address")))
    {
        kinds.push("csp".into());
    }
    kinds
}

/// `parent_html()`: the page on 127.0.0.1 with a frame for each kind that applies in a frame.
pub fn parent_html(found: &Map) -> String {
    let frames: String = framed(found)
        .iter()
        .map(|kind| {
            let case = &found[kind];
            format!(
                "<iframe src=\"http://{}{}\" width=\"300\" height=\"120\"></iframe>",
                text_of(case, "host"),
                page_path(kind, case)
            )
        })
        .collect();
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Thoron syntax check, frames</title></head>\
         <body>{frames}</body></html>"
    )
}

/// `judgeable()`: False for a case that the run with blocking off shows cannot be judged in this browser: its
/// page did not load, or the browser does not have the one feature an exception is about.
pub fn judgeable(kind: &str, case: &Value, control: Option<&Value>) -> Result<bool> {
    let Some(control) = control.filter(|c| c.is_object()) else {
        return Ok(false);
    };
    if kind == "permissions-kept" {
        let kept = get(case, "kept").cloned().unwrap_or(Value::Null);
        return value_in(&kept, &truthy_or_list(get(control, "known")));
    }
    Ok(true)
}

/// `item in container`: Python's `in` on what the page gave (the items are the check's own texts).
fn value_in(item: &Value, container: &Value) -> Result<bool> {
    match item {
        Value::Str(text) => py::in_of(&text.to_string_lossy(), container),
        other => Ok(common::contains_value(container, other)),
    }
}

/// `value or []`.
fn truthy_or_list(value: Option<&Value>) -> Value {
    match value {
        Some(v) if py::truthy(v) => v.clone(),
        _ => json!([]),
    }
}

fn policy(text: &str) -> String {
    py::split(&text.replace(';', " ; "))
        .join(" ")
        .trim_matches([' ', ';'])
        .to_string()
}

/// `problems()`: what is wrong with a case's result in a mode; a ValueError for a mode or kind that is not one.
pub fn problems(mode: &str, kind: &str, case: &Value, result: Option<&Value>) -> Result<Vec<String>> {
    if !MODES.contains(&mode) {
        return Err(Error::Value(mode.to_string()));
    }
    let Some(result) = result.filter(|r| r.is_object()) else {
        return Ok(vec!["the page gave no result".into()]);
    };
    let on = mode == "native" || mode == "frame";
    let off = "though blocking is off here";
    let truthy = |key: &str| py::truthy_of(get(result, key));
    let mut out = Vec::new();
    match kind {
        "has-text" => {
            if truthy("yes") != on {
                let state = if on {
                    "not hidden".to_string()
                } else {
                    format!("hidden {off}")
                };
                out.push(format!(
                    "the element with the text {} is {state}",
                    common::repr(&text_of(case, "text"))
                ));
            }
            if truthy("no") {
                out.push("the element without the text is hidden".into());
            }
        }
        "upward" => {
            if truthy("target") != on {
                let state = if on {
                    "not hidden".to_string()
                } else {
                    format!("hidden {off}")
                };
                out.push(format!(
                    "the ancestor {} levels up is {state}",
                    py::str_of(get(case, "levels"))
                ));
            }
            if truthy("above") {
                out.push("the ancestor one level further up is hidden too".into());
            }
        }
        "remove" => {
            if truthy("present") == on {
                out.push(if on {
                    "the element is still in the page".into()
                } else {
                    format!("the element was removed {off}")
                });
            }
        }
        "remove-class" | "remove-attr" => {
            let what = if kind == "remove-class" { "class" } else { "attribute" };
            let name = text_of(case, "name");
            if truthy("has") == on {
                out.push(if on {
                    format!("the {what} {name} is still there")
                } else {
                    format!("the {what} {name} was removed {off}")
                });
            }
        }
        "style" => {
            let want = text_of(case, if on { "value" } else { "initial" });
            if !py::eq_of(get(result, "value"), &json!(want)) {
                out.push(format!(
                    "{} is {}, not {}",
                    text_of(case, "property"),
                    py::repr_of(get(result, "value")),
                    common::repr(&want)
                ));
            }
        }
        "removeparam" => {
            let dirty = dirty(case);
            let clean = if on { "keep=1".to_string() } else { dirty.clone() };
            let seen = truthy_or_object(get(result, "seen"));
            for (path, want) in [
                ("/clean.html", &clean),
                ("/data.json", &clean),
                ("/inner.html", &clean),
                ("/shape.gif", &dirty),
            ] {
                if !py::eq_of(get(&seen, path), &json!(want)) {
                    out.push(format!(
                        "the server was asked for {path}?{}, not {path}?{want}",
                        py::str_of(get(&seen, path))
                    ));
                }
            }
            let wanted = format!("?{clean}");
            if !py::eq_of(get(result, "search"), &json!(wanted)) {
                out.push(format!(
                    "the page sees the address ending {}, not {}",
                    py::repr_of(get(result, "search")),
                    common::repr(&wanted)
                ));
            }
        }
        "csp" => {
            let violations = truthy_or_list(get(result, "violations"));
            let case_policy = policy(&py::str_of(get(case, "policy")));
            // the list `mine` is built whole: every violation is read with Python's get
            let mut mine = false;
            for v in py::iter_of(&violations)? {
                let directive = py::str(&common::pget(&v, "directive")?.cloned().unwrap_or_else(|| json!("")));
                if directive.starts_with("worker-src")
                    && policy(&py::str(&common::pget(&v, "policy")?.cloned().unwrap_or(Value::Null))) == case_policy
                {
                    mine = true;
                }
            }
            if on && !mine {
                out.push(format!(
                    "nothing was refused under the rule's policy {}: {}",
                    py::repr_of(get(case, "policy")),
                    py::repr(result)
                ));
            }
            if !on && (truthy("violations") || !py::eq_of(get(result, "worker"), &json!("started"))) {
                out.push(format!("the page is under a policy {off}: {}", py::repr(result)));
            }
        }
        "shadow" => {
            for which in ["open", "closed"] {
                if truthy(which) != on {
                    let state = if on {
                        "not marked".to_string()
                    } else {
                        format!("marked {off}")
                    };
                    out.push(format!("the widget whose shadow tree is {which} is {state}"));
                }
            }
            if truthy("plain") {
                out.push("the widget without the sponsored link is marked".into());
            }
        }
        "method" => {
            let want = if on { "blocked" } else { "loaded" };
            if !py::eq_of(get(result, "post"), &json!(want)) {
                out.push(if on {
                    "a request with POST was let through".into()
                } else {
                    format!("a request with POST was stopped {off}")
                });
            }
            if !py::eq_of(get(result, "get"), &json!("loaded")) {
                out.push("a request with GET was stopped".into());
            }
        }
        "permissions" | "permissions-kept" => {
            let known_list = truthy_or_list(get(result, "known"));
            let mut known: Vec<Value> = Vec::new();
            for feature in common::items(get(case, "features").unwrap_or(&Value::Null)) {
                if value_in(&feature, &known_list)? {
                    known.push(feature);
                }
            }
            let allowed = truthy_or_list(get(result, "allowed"));
            if known.is_empty() {
                out.push("the browser knows none of the features the rules name".into());
            }
            for feature in &known {
                let kept = on && py::eq_of(get(case, "kept"), feature);
                // `feature in allowed`, asked where Python's `and` asks it
                if on && !kept && value_in(feature, &allowed)? {
                    out.push(format!("{} is still allowed", py::str(feature)));
                } else if (kept || !on) && !value_in(feature, &allowed)? {
                    let why = if kept { "though the exception keeps it" } else { off };
                    out.push(format!("{} is switched off {why}", py::str(feature)));
                }
            }
        }
        other => return Err(Error::Value(other.to_string())),
    }
    Ok(out)
}

/// `value or {}`.
fn truthy_or_object(value: Option<&Value>) -> Value {
    match value {
        Some(v) if py::truthy(v) => v.clone(),
        _ => json!({}),
    }
}

// --- The runner battery: procedural.js on a fixture page, one hand-written rule per operator. ---

pub const RUNNER_HTML: &str = concat!(
    r#"<!doctype html><html><head><meta charset="utf-8"><title>Thoron procedural runner check</title>"#,
    r#"<style>#before1::before{content:"Ad ";}#bg{background-color:rgb(1, 2, 3);}</style></head><body>"#,
    r#"<div id="list"><div class="card" id="c1"><span class="label" id="lab1">Sponsored</span><p id="p1">buy</p></div>"#,
    r#"<div class="card" id="c2"><span class="label" id="lab2">News</span><p id="p2">read this long text here</p></div>"#,
    r#"<div class="card keep" id="c3"><span class="label" id="lab3">Sponsored</span></div></div>"#,
    r#"<div id="deep"><section id="s1"><div id="d1"><a id="a1" href="/out" data-ad="yes">Ad link</a></div></section></div>"#,
    r#"<p id="before1">text</p><p id="before2">text</p><div id="bg"></div>"#,
    r#"<div id="o-wrap"><div id="o-keep"><b id="o-inner">x</b></div><div id="o-other">y</div></div>"#,
    r#"<ul id="ul1"><li id="l1" class="locked" disabled-x="1">one</li><li id="l2">two</li></ul>"#,
    r#"<div id="rm">remove me</div>"#,
    r#"<h2 id="h2a">Sponsored</h2><div id="sib1">after heading</div><h2 id="h2b">Other</h2><div id="sib2">after other</div>"#,
    r#"<div id="sh-host"></div><script>document.getElementById("sh-host").attachShadow({mode: "open"}).innerHTML = "#,
    r#"'<p id="sh-target">in a shadow tree</p>';</script>"#,
    "</body></html>",
);

fn rule(mark: &str, selector: &str, tasks: Value) -> Value {
    json!({"s": selector, "t": tasks, "a": ["mark", mark]})
}

fn inner(selector: &str, tasks: Value) -> Value {
    json!({"s": selector, "t": tasks})
}

/// RUNNER_FILTERS: the battery's rules, as the engine sends them to the runner.
pub fn runner_filters() -> Value {
    json!([
        rule("m01", ".card", json!([["has-text", "Sponsored"]])),
        rule("m02", ".card", json!([["has-text", "/^news/i"]])),
        rule(
            "m03",
            ".card",
            json!([
                ["has", inner(".label", json!([["has-text", "Sponsored"]]))],
                ["spath", ":not(.keep)"]
            ])
        ),
        rule("m04", ".card", json!([["not", inner("p", json!([["min-text-length", "1"]]))]])),
        rule("m05", "#a1", json!([["upward", "2"]])),
        rule("m06", "#a1", json!([["upward", "#deep"]])),
        rule("m07", "a", json!([["matches-attr", "data-ad=yes"]])),
        rule("m08", "a", json!([["matches-attr", "/^data-/=/^y/"]])),
        rule("m09", "p", json!([["matches-css-before", "content: /Ad/"]])),
        rule("m10", "div", json!([["matches-css", "background-color: rgb(1, 2, 3)"]])),
        rule("m11", "#a1", json!([["xpath", ".."]])),
        rule("m12", "", json!([["xpath", "//b[@id='o-inner']"]])),
        rule("m13", "#o-keep", json!([["others", ""]])),
        rule("m14", "h2", json!([["has-text", "Sponsored"], ["spath", " + div"]])),
        rule("m15", "", json!([["matches-path", "/runner"], ["spath", " #l2"]])),
        rule("m16", "", json!([["matches-path", "/nowhere"], ["spath", " #l2"]])),
        rule("m17", "li", json!([["min-text-length", "3"]])),
        rule("m18", "div", json!([["matches-media", "(min-width: 1px)"], ["spath", "#bg"]])),
        rule("m19", "div", json!([["matches-media", "(max-width: 1px)"]])),
        rule("m20", "#l2", json!([["watch-attr", "class"], ["spath", ".late"]])),
        rule("m21", ".card", json!([["has", inner("> .label", json!([["has-text", "News"]]))]])),
        rule("m22", "#lab1", json!([["spath", " ~ p"]])),
        // an element in a shadow tree: the document's style sheets do not reach it, the runner styles it
        {"s": "#sh-host", "t": [["shadow", "p"]], "a": ["mark", "m23", "display:none!important"]},
        {"s": "#rm", "t": [], "a": ["remove"]},
        {"s": "#l1", "t": [], "a": ["remove-class", "locked"]},
        {"s": "#l1", "t": [], "a": ["remove-attr", "disabled-x"]},
    ])
}

/// RUNNER_EXPECT: mark -> the ids of the elements that must carry it, and no other.
pub fn runner_expect() -> Value {
    json!({
        "m01": ["c1", "c3"], "m02": ["c2"], "m03": ["c1"], "m04": ["c3"], "m05": ["s1"], "m06": ["deep"],
        "m07": ["a1"], "m08": ["a1"], "m09": ["before1"], "m10": ["bg"], "m11": ["d1"], "m12": ["o-inner"],
        "m14": ["sib1"], "m15": ["l2"], "m16": [], "m17": ["l1", "l2"], "m18": ["bg"], "m19": [], "m20": [],
        "m21": ["c2"], "m22": ["p1"], "m23": [],
    })
}

/// RUNNER_EXPECT_NOT_ONLY: "others" marks most of the page: what must and what must not carry the mark.
pub fn runner_expect_not_only() -> Value {
    json!({"m13": {"has": ["o-other", "list", "deep"], "not": ["o-keep", "o-inner", "o-wrap"]}})
}

/// RUNNER_STATE: what the actions leave.
pub fn runner_state() -> Value {
    json!({"removed": true, "class": "", "attribute": false, "shadow": "none"})
}

/// Then the page changes: an attribute that is watched, a new element, and text that no longer matches.
pub const RUNNER_CHANGE: &str = concat!(
    "document.getElementById('l2').className = 'late';",
    "const c4 = document.createElement('div'); c4.className = 'card'; c4.id = 'c4';",
    "c4.innerHTML = '<span class=\"label\">Sponsored</span>';",
    "document.getElementById('list').appendChild(c4);",
    "document.getElementById('lab1').textContent = 'News'; 'changed'",
);

/// RUNNER_EXPECT_LATER: the marks after the page changed.
pub fn runner_expect_later() -> Value {
    json!({"m01": ["c3", "c4"], "m02": ["c1", "c2"], "m03": ["c4"], "m04": ["c3", "c4"], "m20": ["l2"],
           "m21": ["c1", "c2"]})
}

/// `runner_code()`: procedural.js as the engine sends it: without its comment lines.
pub fn runner_code(source: &str) -> String {
    let kept: Vec<&str> = py::splitlines(source)
        .into_iter()
        .filter(|line| !line.trim_start_matches(py::is_space).starts_with("//"))
        .collect();
    py::strip(&kept.join("\n")).to_string()
}

/// `runner_problems()`: the marks that are not on the elements they must be on, mark by mark.
/// `set(value)`: Python's iteration, each item hashed, each kept once.
fn set_of(value: &Value) -> Result<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for item in py::iter_of(value)? {
        py::hashable(&item)?;
        if !py::contains(&out, &item) {
            out.push(item);
        }
    }
    Ok(out)
}

/// `got.get(mark) or []`: Python's get on the marks the page gave.
fn marked(got: &Value, mark: &str) -> Result<Value> {
    Ok(py::or_else(
        common::pget(got, mark)?.cloned().unwrap_or(Value::Null),
        json!([]),
    ))
}

pub fn runner_problems(expect: &Value, got: &Value) -> Result<Vec<String>> {
    let mut marks: Vec<(&Text, &Value)> = expect
        .as_object()
        .map(|m| m.iter().map(|(k, v)| (k, v)).collect())
        .unwrap_or_default();
    marks.sort_by(|a, b| a.0.cmp(b.0));
    let mut out = Vec::new();
    for (mark, ids) in marks {
        let found = marked(got, &mark.to_string_lossy())?;
        let (have, want) = (set_of(&found)?, set_of(ids)?);
        if have.len() != want.len() || !want.iter().all(|id| py::contains(&have, id)) {
            out.push(format!(
                "{mark}: marked {}, expected {}",
                py::str(&Value::List(py::sorted(&found)?)),
                py::str(&Value::List(py::sorted(ids)?))
            ));
        }
    }
    Ok(out)
}

/// `_collect_expression()`: the marks of the battery and the state its actions leave, as JSON text.
pub fn collect_expression() -> String {
    let marks: Vec<Value> = common::items(&runner_filters())
        .iter()
        .filter(|f| get(f, "a").and_then(|a| a.get(0)) == Some(&json!("mark")))
        .filter_map(|f| get(f, "a").and_then(|a| a.get(1)).cloned())
        .collect();
    format!(
        "JSON.stringify({{marks: Object.fromEntries({}.map((m) => [m, \
         Array.from(document.querySelectorAll('[' + m + ']')).map((e) => e.id || e.localName)])), \
         state: {{removed: !document.getElementById('rm'), class: document.getElementById('l1').className, \
         attribute: document.getElementById('l1').hasAttribute('disabled-x'), \
         shadow: getComputedStyle(document.getElementById('sh-host').shadowRoot\
         .getElementById('sh-target')).display}}}})",
        py::dumps(&Value::List(marks))
    )
}

#[derive(Default)]
struct Seen {
    results: Map,
    seen: Map,
}

fn send(reply: &mut Responder, code: u16, ctype: &str, body: &[u8], more: &[(String, String)]) {
    reply.send_response(code);
    reply.send_header("Content-Type", ctype);
    for (name, value) in more {
        reply.send_header(name, value);
    }
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

fn is_method_target(found: &Map, request: &Request) -> bool {
    let Some(case) = found.get("method") else {
        return false;
    };
    common::host_of(request) == text_of(case, "host") && request.path == text_of(case, "path")
}

fn handle(found: &Map, state: &Mutex<Seen>, request: &Request, reply: &mut Responder) {
    let html = "text/html; charset=utf-8";
    if request.method == "POST" {
        let Some(length) = common::content_length(request) else {
            reply.abort();
            return;
        };
        if is_method_target(found, request) && length <= 65536 {
            send(reply, 200, "text/plain", b"ok", &[]);
            return;
        }
        let kind = request.path.strip_prefix("/result/");
        let Some(kind) = kind.filter(|k| found.contains_key(*k) && length <= 65536) else {
            send(reply, 404, "text/plain", b"refused", &[]);
            return;
        };
        if let Some(data) = common::posted_json(request).filter(Value::is_object) {
            lock(state).results.insert(kind.to_string().into(), data);
        }
        send(reply, 200, "text/plain", b"ok", &[]);
        return;
    }
    let (path, query) = match common::urlsplit(&request.path) {
        Ok(split) => split,
        // urlsplit's ValueError: Python's handler raised
        Err(text) => return reply.fail(format!("ValueError: {text}")),
    };
    let host = common::host_of(request);
    if host == PARAM_HOST && found.contains_key("removeparam") {
        lock(state).seen.insert(path.clone().into(), json!(query));
        match path.as_str() {
            "/clean.html" => {
                let page = page_html("removeparam", &found["removeparam"]).unwrap_or_default();
                send(reply, 200, html, page.as_bytes(), &[]);
            }
            "/inner.html" => send(
                reply,
                200,
                html,
                b"<!doctype html><title>inner</title><p>inner</p>",
                &[],
            ),
            "/data.json" => send(reply, 200, "application/json", b"{}", &[]),
            "/shape.gif" => send(reply, 200, "image/gif", GIF, &[]),
            _ => send(reply, 404, "text/plain", b"not found", &[]),
        }
        return;
    }
    let kind = path.strip_prefix('/').unwrap_or(&path);
    let kind = kind.strip_suffix(".html").unwrap_or(kind);
    let page_case = found
        .get(kind)
        .filter(|case| path.ends_with(".html") && kind != "removeparam" && host == text_of(case, "host"));
    if let Some(case) = page_case {
        let page = page_html(kind, case).unwrap_or_default();
        send(reply, 200, html, page.as_bytes(), &page_headers(kind, case));
    } else if is_method_target(found, request) {
        send(reply, 200, "text/plain", b"ok", &[]);
    } else if path == "/worker.js" {
        send(reply, 200, "text/javascript", b"// a worker that does nothing\n", &[]);
    } else if path == "/parent.html" && host == "127.0.0.1" {
        send(reply, 200, html, parent_html(found).as_bytes(), &[]);
    } else if path == "/warm.html" && host == "127.0.0.1" {
        send(reply, 200, html, WARM_HTML.as_bytes(), &[]);
    } else if path == "/runner.html" && host == "127.0.0.1" {
        send(reply, 200, html, RUNNER_HTML.as_bytes(), &[]);
    } else {
        send(reply, 404, "text/plain", b"not found", &[]);
    }
}

fn lock(state: &Mutex<Seen>) -> std::sync::MutexGuard<'_, Seen> {
    state.lock().unwrap_or_else(|e| e.into_inner())
}

/// The page server of the cases: their pages under their sites' names, the results they post.
struct PageServer {
    server: Server,
    state: Arc<Mutex<Seen>>,
}

impl PageServer {
    fn start(found: &Map) -> Result<PageServer> {
        let state = Arc::new(Mutex::new(Seen::default()));
        let (found, shared) = (found.clone(), state.clone());
        let server = Server::start_methods(Protocol::Http10, &["GET", "POST"], move |request, reply| {
            handle(&found, &shared, request, reply)
        })?;
        Ok(PageServer { server, state })
    }
}

/// `run_mode()`: every case's page loaded in one mode; what was found.
pub fn run_mode(browser: &Path, work: &Path, found: &Map, mode: &str, err: &mut dyn Write) -> Result<Value> {
    let profile = common::mkdtemp(&format!("syntax-{mode}-"), work)?;
    let kinds: Vec<String> = if mode == "frame" {
        framed(found)
    } else {
        found.keys().map(Text::to_string_lossy).collect()
    };
    let names = hosts(found);
    let page_server = PageServer::start(found)?;
    let server_port = page_server.server.port();
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut proc = launch(browser, &profile, server_port, &refs, mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<Map> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            common::allow_ads(devtools, &names)?;
        }
        if mode != "control" {
            common::warm_up(devtools, server_port)?;
        }
        if mode == "frame" {
            open(devtools, &format!("http://127.0.0.1:{server_port}/parent.html"))?;
        } else {
            for kind in &kinds {
                let case = &found[kind];
                navigate(
                    devtools,
                    &format!("http://{}{}", text_of(case, "host"), page_path(kind, case)),
                )?;
            }
        }
        let deadline = py::monotonic() + RESULT_TIMEOUT_S;
        while lock(&page_server.state).results.len() < kinds.len() && py::monotonic() < deadline {
            py::sleep(0.2);
        }
        let state = lock(&page_server.state);
        let mut results = state.results.clone();
        if let Some(Value::Map(removeparam)) = results.get_mut("removeparam") {
            removeparam.insert("seen".into(), Value::Map(state.seen.clone()));
        }
        Ok(results)
    })();
    let results = match ran {
        Ok(results) => results,
        Err(e) if common::caught(&e) => {
            let _ = writeln!(err, "{mode}: {e}");
            Map::new()
        }
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(page_server);
    let mut found_problems = Map::new();
    for kind in &kinds {
        let p = problems(mode, kind, &found[kind], results.get(kind))?;
        if !p.is_empty() {
            found_problems.insert(kind.clone().into(), json!(p));
        }
    }
    Ok(json!({"mode": mode, "passed": found_problems.is_empty(), "problems": found_problems, "results": results}))
}

fn json_of(value: Value) -> Result<Value> {
    match &value {
        Value::Str(text) => py::loads_text(text),
        other => Err(Error::Type(format!(
            "the JSON object must be str, bytes or bytearray, not {}",
            common::type_name(other)
        ))),
    }
}

/// `run_runner()`: the battery: the runner on the fixture page, then again after the page has changed.
pub fn run_runner(browser: &Path, work: &Path, runner: &Path) -> Result<Value> {
    let code = runner_code(&common::read_text(runner)?);
    let profile = common::mkdtemp("syntax-runner-", work)?;
    let mut found_problems: Vec<String> = Vec::new();
    let page_server = PageServer::start(&Map::new())?;
    let server_port = page_server.server.port();
    let mut proc = launch(browser, &profile, server_port, &[], false, &[])?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let target = open(devtools, &format!("http://127.0.0.1:{server_port}/runner.html"))?;
        py::sleep(2.0);
        let mut ws = common::connect(&target)?;
        let battery = (|| -> Result<()> {
            evaluate(&mut ws, &format!("{code}({}); 'started'", py::dumps(&runner_filters())))?;
            py::sleep(1.0);
            let first = json_of(evaluate(&mut ws, &collect_expression())?)?;
            // `first["marks"]`: Python's indexing of what the page gave
            let marks = py::index_of(&first, "marks")?;
            found_problems.extend(runner_problems(&runner_expect(), marks)?);
            for (mark, want) in runner_expect_not_only().as_object().into_iter().flatten() {
                let got = set_of(&marked(marks, &mark.to_string_lossy())?)?;
                let has = common::items(get(want, "has").unwrap_or(&Value::Null));
                let not = common::items(get(want, "not").unwrap_or(&Value::Null));
                let all_there = has.iter().all(|id| py::contains(&got, id));
                let any_wrong = got.iter().any(|id| py::contains(&not, id));
                if !all_there || any_wrong {
                    found_problems.push(format!(
                        "{mark}: marked {}, expected {}",
                        py::str(&Value::List(py::sorted(&Value::List(got))?)),
                        py::repr(want)
                    ));
                }
            }
            let state = py::index_of(&first, "state")?;
            if !py::eq(state, &runner_state()) {
                found_problems.push(format!(
                    "actions: {}, expected {}",
                    py::str(state),
                    py::repr(&runner_state())
                ));
            }
            evaluate(&mut ws, RUNNER_CHANGE)?;
            py::sleep(1.5);
            let later = json_of(evaluate(&mut ws, &collect_expression())?)?;
            let marks = py::index_of(&later, "marks")?;
            found_problems.extend(
                runner_problems(&runner_expect_later(), marks)?
                    .into_iter()
                    .map(|p| format!("after the page changed, {p}")),
            );
            Ok(())
        })();
        ws.close();
        battery
    })();
    match ran {
        Ok(()) => {}
        // except (OSError, RuntimeError, ValueError, KeyError): a TypeError is not caught
        Err(e) if common::caught_key(&e) => found_problems.push(format!("the battery did not run: {e}")),
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    common::finish(port, &mut proc, &profile)?;
    drop(page_server);
    Ok(
        json!({"mode": "runner", "passed": found_problems.is_empty(), "problems": found_problems,
              "rules": common::items(&runner_filters()).len()}),
    )
}

/// `run_all()`: the cases, the battery, the control run, the cases it cannot judge left out, then the other
/// modes.
pub fn run_all(
    browser: &Path,
    work: &Path,
    lists_file: &Path,
    runner: Option<&Path>,
    err: &mut dyn Write,
) -> std::result::Result<Value, Stop> {
    let mut found = cases(&common::read_text(lists_file)?);
    if found.is_empty() {
        return Err(Stop::Exit(format!(
            "{} has no rule this check can build a page for",
            common::py_path(lists_file)
        )));
    }
    std::fs::create_dir_all(work)?;
    let mut out = Map::new();
    out.insert("cases".into(), Value::Map(found.clone()));
    let mut results = Vec::new();
    match runner {
        Some(runner) if runner.is_file() => results.push(run_runner(browser, work, runner)?),
        _ => {
            let shown = runner.map(common::py_path).unwrap_or_else(|| "None".into());
            out.insert(
                "runner_skipped".into(),
                json!(format!("procedural.js not found ({shown})")),
            );
        }
    }
    let mut control = run_mode(browser, work, &found, "control", err)?;
    // A name the browser will not load over plain http (it forces https for it) cannot be judged, nor an
    // exception for a feature this browser does not have: such cases are left out, by the run with blocking
    // off, and named in the output.
    let mut unusable: Vec<Text> = Vec::new();
    for (kind, case) in found.iter() {
        if !judgeable(
            &kind.to_string_lossy(),
            case,
            get(&control, "results").and_then(|r| r.get(kind)),
        )? {
            unusable.push(kind.clone());
        }
    }
    if !unusable.is_empty() {
        let left_out: Map = unusable.iter().map(|k| (k.clone(), found[k].clone())).collect();
        out.insert("left_out".into(), Value::Map(left_out));
        found.retain(|kind, _| !unusable.contains(kind));
        out.insert("cases".into(), Value::Map(found.clone()));
        control = run_mode(browser, work, &found, "control", err)?;
    }
    if found.is_empty() {
        return Err(Stop::Exit(
            "no case could be loaded at all, even with blocking off".into(),
        ));
    }
    results.push(control);
    for mode in MODES.iter().filter(|m| **m != "control") {
        results.push(run_mode(browser, work, &found, mode, err)?);
    }
    out.insert("results".into(), Value::List(results));
    // "results" comes right after "cases", as the Python dict has it
    let mut ordered = Map::new();
    for key in ["cases", "results", "runner_skipped", "left_out"] {
        if let Some(v) = out.remove(key) {
            ordered.insert(key.into(), v);
        }
    }
    Ok(Value::Map(ordered))
}

/// `main()`: the run, its JSON, and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let browser = thoron_common::paths::resolve(&a.browser);
    let runner: PathBuf = match &a.runner {
        Some(runner) => runner.clone(),
        None => match browser.ancestors().nth(3) {
            Some(tree) => tree.join("components").join("thoron_adblock").join("procedural.js"),
            None => return common::ended(err, Stop::Error(Error::Index("2".into()))),
        },
    };
    let lists = common::lists_file(a.lists.as_deref(), &browser);
    let result = match run_all(&browser, &a.work, &lists, Some(&runner), err) {
        Ok(result) => result,
        Err(stop) => return common::ended(err, stop),
    };
    let _ = writeln!(out, "{}", py::dumps_indent(&result, 2));
    let passed = common::items(get(&result, "results").unwrap_or(&Value::Null))
        .iter()
        .all(|r| py::truthy_of(get(r, "passed")));
    let ok = passed && get(&result, "runner_skipped").is_none();
    let _ = writeln!(out, "SYNTAX CHECK: {}", if ok { "PASSED" } else { "FAILED" });
    if ok {
        0
    } else {
        1
    }
}
