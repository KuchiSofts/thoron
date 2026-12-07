// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-strict-check`: native ad blocking, strict blocking: a page the lists block is not
//! opened, checked end to end and offline (ROADMAP P5.37), with the hosts of EasyList's first plain host rule and of
//! uBlock Origin's badware list's first `$doc` and `$all` rules, in three modes (control, native, site-off). The
//! whole text is [`crate::texts::STRICT_DOC`]. [`PLAIN_HOST`], [`page_hosts`] and the server, which the proceed
//! check uses too, are thoron-qa's (`adblock_strict_check`).

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_strict_check::{self, Server as StrictServer};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::py;

use crate::common::{self, get, open_tab};
use crate::Options;
use thoron_qa::adblock_earlyhints_check::ad_host;

pub const MODES: [&str; 3] = ["control", "native", "site-off"];
pub use thoron_qa::adblock_strict_check::PLAIN_HOST;
pub const BLOCKED_TITLE: &str = "Thoron blocked this page";
pub const SETTLE_S: f64 = 2.5;

/// `page_hosts()`: the first `$doc` (or `$document`) and the first `$all` rule of uBlock Origin's badware list
/// that name a whole host and nothing more: {"doc": host, "all": host}, in the order they were found.
pub fn page_hosts(lists_text: &str) -> Vec<(String, String)> {
    adblock_strict_check::page_hosts(lists_text).into_iter().collect()
}

/// The host of `kind` in `hosts` ("" when there is none).
pub fn host<'a>(hosts: &'a [(String, String)], kind: &str) -> &'a str {
    hosts
        .iter()
        .find(|(k, _)| k == kind)
        .map(|(_, h)| h.as_str())
        .unwrap_or("")
}

/// `{'doc': ..., 'all': ...}` as Python prints the dict.
pub fn hosts_repr(hosts: &[(String, String)]) -> String {
    let parts: Vec<String> = hosts
        .iter()
        .map(|(k, h)| format!("{}: {}", common::repr(k), common::repr(h)))
        .collect();
    format!("{{{}}}", parts.join(", "))
}

/// `cases()`: the address of each page the check opens.
pub fn cases(hosts: &[(String, String)]) -> Vec<(&'static str, String)> {
    let onward = py::quote(&format!("http://{PLAIN_HOST}/landing"), "");
    vec![
        ("host", format!("http://{}/page", host(hosts, "host"))),
        ("doc", format!("http://{}/page", host(hosts, "doc"))),
        ("all", format!("http://{}/page", host(hosts, "all"))),
        ("plain", format!("http://{PLAIN_HOST}/page")),
        ("redirect", format!("http://{PLAIN_HOST}/go")),
        ("onward", format!("http://{}/click?url={onward}", host(hosts, "host"))),
    ]
}

/// `seen.get(kind, {}).get("title")`.
fn title(seen: &Value, kind: &str) -> Result<Option<Value>> {
    let page = common::pget(seen, kind)?.cloned().unwrap_or_else(|| json!({}));
    Ok(common::pget(&page, "title")?.cloned())
}

/// `{tuple(item) for item in seen.get("asked", [])}`: each item made a tuple (its items; a list among them cannot
/// be in a set), repeats once, in the order first met.
fn asked_set(seen: &Value) -> Result<Vec<Vec<Value>>> {
    let mut out: Vec<Vec<Value>> = Vec::new();
    for item in common::pitems(common::pget(seen, "asked")?.unwrap_or(&json!([])))? {
        let parts = common::pitems(&item)?;
        if let Some(p) = parts.iter().find(|p| matches!(p, Value::List(_) | Value::Map(_))) {
            return Err(Error::Type(format!("unhashable type: '{}'", p.type_name())));
        }
        if !out
            .iter()
            .any(|o| o.len() == parts.len() && o.iter().zip(&parts).all(|(a, b)| py::eq(a, b)))
        {
            out.push(parts);
        }
    }
    Ok(out)
}

/// `name, path` of a tuple: two items, or Python's ValueError for any other count.
fn pair(parts: &[Value]) -> Result<(&Value, &Value)> {
    match parts {
        [a, b] => Ok((a, b)),
        [] | [_] => Err(Error::Value(format!(
            "not enough values to unpack (expected 2, got {})",
            parts.len()
        ))),
        _ => Err(Error::Value("too many values to unpack (expected 2)".into())),
    }
}

/// `any(name == host for name, _ in asked)`: stops at the first name that is the host.
fn asked_host(asked: &[Vec<Value>], host: &str) -> Result<bool> {
    for parts in asked {
        if py::eq(pair(parts)?.0, &json!(host)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `native_problems()`: what is wrong with what the pages showed (`seen`: each page's title, text and links,
/// and under "asked" the (host, path) pairs the server was asked for) with blocking on.
pub fn native_problems(seen: &Value, hosts: &[(String, String)]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let asked = asked_set(seen)?;
    for kind in ["host", "doc", "all"] {
        let page = common::pget(seen, kind)?.cloned().unwrap_or_else(|| json!({}));
        let named = host(hosts, kind);
        let page_title = common::pget(&page, "title")?;
        if !py::eq_of(page_title, &json!(BLOCKED_TITLE)) {
            out.push(format!(
                "the {kind} page was opened (title {})",
                py::repr_of(page_title)
            ));
        // `hosts[kind] not in page.get("text", "")`
        } else if !py::in_of(named, common::pget(&page, "text")?.unwrap_or(&json!("")))? {
            out.push(format!("the blocked {kind} page does not name its site {named}"));
        }
        if asked_host(&asked, named)? {
            out.push(format!("the {kind} host was asked"));
        }
    }
    if !py::eq_of(title(seen, "plain")?.as_ref(), &json!("plain")) {
        out.push("the plain page did not open".into());
    }
    if !py::eq_of(title(seen, "redirect")?.as_ref(), &json!(BLOCKED_TITLE)) {
        out.push("a redirect to a blocked host was followed".into());
    }
    let onward = common::pget(seen, "onward")?.cloned().unwrap_or_else(|| json!({}));
    let landing = format!("http://{PLAIN_HOST}/landing");
    if !py::eq_of(common::pget(&onward, "title")?, &json!(BLOCKED_TITLE)) {
        out.push("the blocked redirector was opened".into());
    } else if !common::pcontains(common::pget(&onward, "links")?.unwrap_or(&json!([])), &json!(landing))? {
        out.push("the blocked redirector's page does not offer where it sends on to".into());
    // `(PLAIN_HOST, "/landing") not in asked`: a tuple compared with each, whatever its length
    } else if !asked
        .iter()
        .any(|parts| parts.len() == 2 && py::eq(&parts[0], &json!(PLAIN_HOST)) && py::eq(&parts[1], &json!("/landing")))
    {
        out.push("the link to where the redirector sends on to did not open it".into());
    }
    Ok(out)
}

/// `opened_problems()`: with blocking off (or ads allowed) every page of `kinds` opens.
pub fn opened_problems(seen: &Value, kinds: &[&str]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for kind in kinds {
        let t = title(seen, kind)?;
        if !py::eq_of(t.as_ref(), &json!("plain")) {
            out.push(format!(
                "the {kind} page was not opened (title {})",
                py::repr_of(t.as_ref())
            ));
        }
    }
    Ok(out)
}

/// `Server`: answers for every name used, writes down which (host, path) were asked; `/go` of the plain host
/// sends the browser to the page of the "host" host. thoron-qa's, started with this check's hosts.
pub fn strict_server(hosts: &[(String, String)]) -> Result<StrictServer> {
    StrictServer::start(&hosts.iter().cloned().collect())
}

pub const READ: &str = r#"JSON.stringify({title: document.title, text: document.body ? document.body.innerText : '',
  links: Array.from(document.querySelectorAll('a[href]')).map((a) => a.href)})"#;

/// `_visit()`: `url` opened in a new tab; the tab, and what it shows.
fn visit(port: u16, url: &str) -> Result<(WebSocket, Value)> {
    let mut ws = open_tab(port, "about:blank")?;
    ws.call("Page.navigate", json!({"url": url}))?;
    py::sleep(SETTLE_S);
    let reply = ws.call("Runtime.evaluate", json!({"expression": READ, "returnByValue": true}))?;
    let shown = common::loads_or(&common::value_of(&reply)?, "{}")?;
    Ok((ws, shown))
}

/// `_allow_ads_on()`: ads allowed on `host` the way the Settings page does it.
fn allow_ads_on(port: u16, host: &str) -> Result<()> {
    let mut ws = open_tab(port, "chrome://settings/content/ads")?;
    let called = (|| -> Result<()> {
        py::sleep(3.0);
        ws.call("Runtime.evaluate", json!({"expression": common::allow_call(host)}))?;
        py::sleep(1.0);
        Ok(())
    })();
    ws.close();
    called
}

/// `run_mode()`: the pages opened in one mode; a line for the mode, and the problems, each named with it.
pub fn run_mode(
    browser: &Path,
    work: &Path,
    hosts: &[(String, String)],
    mode: &str,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let profile = common::mkdtemp(&format!("strict-{mode}-"), work)?;
    let mut seen = Map::new();
    let urls = cases(hosts);
    let server = strict_server(hosts)?;
    let mut names: BTreeSet<String> = hosts.iter().map(|(_, h)| h.clone()).collect();
    names.insert(PLAIN_HOST.into());
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut proc = launch(browser, &profile, server.port, &refs, mode != "control", &[])?;
    let mut port = None;
    let ran = (|| -> Result<Vec<String>> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        if mode == "site-off" {
            allow_ads_on(devtools, host(hosts, "host"))?;
        }
        if mode != "control" {
            common::warm_up(devtools, server.port)?;
        }
        let kinds: &[&str] = if mode == "site-off" {
            &["host"]
        } else {
            &["host", "doc", "all", "plain", "redirect", "onward"]
        };
        for kind in kinds {
            let url = &urls.iter().find(|(k, _)| k == kind).ok_or_else(|| Error::key(kind))?.1;
            let (mut ws, shown) = visit(devtools, url)?;
            seen.insert(kind.to_string().into(), shown.clone());
            // `kind == "onward" and mode == "native" and seen[kind].get("links")`: the .get runs last
            let clicked = (|| -> Result<()> {
                if *kind == "onward" && mode == "native" && py::truthy_of(common::pget(&shown, "links")?) {
                    ws.call(
                        "Runtime.evaluate",
                        json!({"expression": "document.querySelector('a[href]').click(); 1", "userGesture": true}),
                    )?;
                    py::sleep(SETTLE_S);
                }
                Ok(())
            })();
            ws.close();
            clicked?;
        }
        let pairs: Vec<Value> = server.asked().iter().map(|(h, p)| json!([h, p])).collect();
        seen.insert("asked".into(), Value::List(pairs));
        let seen = Value::Map(seen.clone());
        if mode == "native" {
            native_problems(&seen, hosts)
        } else if mode == "site-off" {
            opened_problems(&seen, &["host"])
        } else {
            opened_problems(&seen, &["host", "doc", "all", "plain"])
        }
    })();
    let found = match ran {
        Ok(found) => found,
        Err(e) if common::caught(&e) || matches!(e, Error::Key(_)) => vec![format!("the run failed: {e}")],
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    };
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    let brief: Map = seen
        .iter()
        .filter(|(k, _)| *k != "asked")
        .map(|(k, v)| {
            let shown = if v.is_object() {
                get(v, "title").cloned().unwrap_or(Value::Null)
            } else {
                v.clone()
            };
            (k.clone(), shown)
        })
        .collect();
    let more = if found.is_empty() {
        String::new()
    } else {
        format!("; {}", found.join("; "))
    };
    let _ = writeln!(
        out,
        "{}  {mode}: {}{more}",
        common::verdict(&found),
        py::dumps(&Value::Map(brief))
    );
    Ok(found.into_iter().map(|p| format!("{mode}: {p}")).collect())
}

/// `main()`: the hosts of the lists, every mode, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let text = match common::read_text(&lists_file) {
        Ok(text) => text,
        Err(e) => return common::ended(err, e.into()),
    };
    let mut hosts = page_hosts(&text);
    let host = ad_host(&text);
    let kinds: BTreeSet<&str> = hosts.iter().map(|(k, _)| k.as_str()).collect();
    let Some(host) = host.filter(|_| kinds == BTreeSet::from(["doc", "all"])) else {
        let _ = writeln!(
            out,
            "STRICT CHECK: FAILED (the lists hold no plain host rule, or no $doc and $all rule for a host)"
        );
        return 1;
    };
    hosts.push(("host".into(), host));
    let _ = writeln!(out, "    hosts: {}", hosts_repr(&hosts));
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let browser = thoron_common::paths::resolve(&a.browser);
    let mut found = Vec::new();
    for mode in MODES {
        match run_mode(&browser, &a.work, &hosts, mode, out) {
            Ok(problems) => found.extend(problems),
            Err(e) => return common::ended(err, e.into()),
        }
    }
    for problem in &found {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("STRICT", &found));
    if found.is_empty() {
        0
    } else {
        1
    }
}
