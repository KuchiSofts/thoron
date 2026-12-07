// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-rules-check`: native ad blocking, "My rules" (uBlock Origin's dynamic filtering),
//! checked end to end and offline (ROADMAP P5.44): the rules saved on chrome://adblock as a person would, in the steps
//! none, rules, noop, switch and allow. The whole text is [`crate::texts::RULES_DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_cosmetic_check::WARM_HTML;
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Server};
use thoron_qa::py;

use crate::common::{self, eval_value, open_tab};
use crate::Options;
use thoron_qa::adblock_earlyhints_check::ad_host;

pub const PAGE_HOST: &str = "rules-check.test";
pub const OTHER_HOST: &str = "other-rules.test";
pub const SETTLE_S: f64 = 3.0;
pub const NOT_A_RULE: &str = "this is not a rule";

/// `page_html()`: an image of the ad host, one of the page's own site, a script written in the page and a script
/// of another site.
pub fn page_html(host: &str) -> String {
    format!(
        "<!doctype html><title>Thoron rules check</title>\
         <img src=\"http://{host}/ad.png\" alt=\"\"><img src=\"/own.png\" alt=\"\">\
         <script>window.inline = 'ran';</script>\
         <script src=\"http://{OTHER_HOST}/lib.js\"></script>"
    )
}

/// `rules_text()`: the rules typed into My rules.
pub fn rules_text(host: &str, noop: bool, allow: bool) -> String {
    let mut lines = vec![
        "# Thoron rules check".to_string(),
        "* * 3p-script block".into(),
        format!("{PAGE_HOST} {host} * allow"),
        format!("{PAGE_HOST} * inline-script block"),
        NOT_A_RULE.into(),
    ];
    if noop {
        lines.push(format!("{PAGE_HOST} * 3p-script noop"));
    }
    if allow {
        lines.push(format!("{PAGE_HOST} {OTHER_HOST} * allow"));
    }
    lines.join("\n") + "\n"
}

/// `problems_for()`: what a step saw that it should not have.
pub fn problems_for(step: &str, seen: &Value, host: &str) -> Result<Vec<String>> {
    let (other, ad, inline) = match step {
        "none" => (true, false, true),
        "rules" => (false, true, false),
        "noop" => (true, true, false),
        "switch" => (false, true, false),
        _ => (true, true, false),
    };
    let differs = |key: &str, want: bool| -> Result<bool> { Ok(!py::eq_of(common::pget(seen, key)?, &json!(want))) };
    let truthy = |key: &str| -> Result<bool> { Ok(py::truthy_of(common::pget(seen, key)?)) };
    let mut out = Vec::new();
    if differs("other", other)? {
        let what = if truthy("other")? { "asked for" } else { "not asked for" };
        out.push(format!("{step}: the other site's script was {what}"));
    }
    if differs("ad", ad)? {
        let what = if truthy("ad")? { "asked for" } else { "not asked for" };
        out.push(format!("{step}: the ad image of {host} was {what}"));
    }
    if differs("inline", inline)? {
        let what = if truthy("inline")? { "ran" } else { "did not run" };
        out.push(format!("{step}: the page's own script {what}"));
    }
    if !truthy("own")? {
        out.push(format!("{step}: the page's own image was not asked for"));
    }
    Ok(out)
}

/// The (host, path) pairs the server was asked for.
type Asked = Arc<Mutex<BTreeSet<(String, String)>>>;

fn rules_server(host: &str) -> Result<(Server, Asked)> {
    let asked = Arc::new(Mutex::new(BTreeSet::new()));
    let (host, shared) = (host.to_string(), asked.clone());
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let name = common::host_of(request);
        let path = request.path.split('?').next().unwrap_or("").to_string();
        let page;
        let (body, ctype): (&[u8], &str) = if name == "127.0.0.1" && path == "/warm.html" {
            (WARM_HTML.as_bytes(), "text/html; charset=utf-8")
        } else if name == PAGE_HOST && path == "/page.html" {
            page = page_html(&host);
            (page.as_bytes(), "text/html; charset=utf-8")
        } else {
            let script = path.ends_with(".js");
            shared.lock().unwrap_or_else(|e| e.into_inner()).insert((name, path));
            if script {
                (b"window.other = 'ran';", "text/javascript")
            } else {
                (b"\x89PNG\r\n", "image/png")
            }
        };
        reply.send_response(200);
        reply.send_header("Content-Type", ctype);
        reply.send_header("Content-Length", &body.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?;
    Ok((server, asked))
}

/// `run()`: every step on one profile; the problems.
pub fn run(browser: &Path, work: &Path, host: &str, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("rules-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let (server, asked) = rules_server(host)?;
    let server_port = server.port();
    let mut proc = launch(
        browser,
        &profile,
        server_port,
        &[PAGE_HOST, OTHER_HOST, host],
        true,
        &[],
    )?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        open(devtools, &format!("http://127.0.0.1:{server_port}/warm.html"))?;
        py::sleep(4.0);
        let mut settings = open_tab(devtools, "chrome://adblock/#rules")?;
        let mut page = open_tab(devtools, &format!("http://{PAGE_HOST}/page.html"))?;
        let steps = (|| -> Result<()> {
            for step in ["none", "rules", "noop", "switch", "allow"] {
                let mut named = Vec::new();
                if step == "switch" {
                    eval_value(
                        &mut settings,
                        "document.querySelector('[data-setting=\"default-3p-script\"]').click(); 1",
                    )?;
                    py::sleep(1.0);
                    let on = eval_value(
                        &mut settings,
                        "document.querySelector('[data-setting=\"default-3p-script\"]').checked",
                    )?;
                    if !py::truthy(&on) {
                        named.push("switch: the setting for third-party scripts did not turn on".to_string());
                    }
                }
                if step != "none" {
                    let text = rules_text(host, step != "rules", step == "allow");
                    eval_value(
                        &mut settings,
                        &format!(
                            "document.getElementById('my-rules').value = {};\
                             document.getElementById('save-rules').click(); 1",
                            common::quoted(&text)
                        ),
                    )?;
                    py::sleep(1.5);
                    // `message = _eval(...) or ""`, then `NOT_A_RULE not in message` on what the page gave
                    let message = py::or_else(
                        eval_value(&mut settings, "document.getElementById('message').textContent")?,
                        json!(""),
                    );
                    if !py::in_of(NOT_A_RULE, &message)? {
                        named.push(format!(
                            "{step}: the line that is not a rule was not named ({})",
                            py::repr(&message)
                        ));
                    }
                }
                asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
                page.call("Page.reload", json!({"ignoreCache": true}))?;
                py::sleep(SETTLE_S);
                let (other, ad, own) = {
                    let set = asked.lock().unwrap_or_else(|e| e.into_inner());
                    let has = |h: &str, p: &str| set.contains(&(h.to_string(), p.to_string()));
                    (
                        has(OTHER_HOST, "/lib.js"),
                        has(host, "/ad.png"),
                        has(PAGE_HOST, "/own.png"),
                    )
                };
                let inline = eval_value(&mut page, "window.inline === 'ran'")?;
                let seen = json!({"other": other, "ad": ad, "own": own, "inline": inline});
                let mut found = problems_for(step, &seen, host)?;
                found.extend(named);
                let _ = writeln!(out, "{}  {step}: {}", common::verdict(&found), py::repr(&seen));
                problems.extend(found);
            }
            Ok(())
        })();
        settings.close();
        page.close();
        steps
    })();
    match ran {
        Ok(()) => {}
        Err(e) if common::caught_all(&e) => problems.push(format!("the run failed: {e}")),
        Err(e) => {
            common::finish(port, &mut proc, &profile)?;
            return Err(e);
        }
    }
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    Ok(problems)
}

/// `main()`: the ad host of the lists, the run, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let host = match common::read_text(&lists_file) {
        Ok(text) => ad_host(&text),
        Err(e) => return common::ended(err, e.into()),
    };
    let Some(host) = host.filter(|h| !h.is_empty()) else {
        let _ = writeln!(out, "RULES CHECK: FAILED (EasyList holds no plain host rule)");
        return 1;
    };
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let problems = match run(&thoron_common::paths::resolve(&a.browser), &a.work, &host, out) {
        Ok(problems) => problems,
        Err(e) => return common::ended(err, e.into()),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("RULES", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
