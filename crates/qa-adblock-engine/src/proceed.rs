// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-proceed-check`: native ad blocking, opening a page strict blocking stopped, as
//! uBlock Origin's "Proceed", checked end to end and offline (ROADMAP P5.49): the choice made in the shield's menu
//! (open it now, always on this site) with the hosts of the badware list's first `$doc` and `$all` rules. The whole
//! text is [`crate::texts::PROCEED_DOC`].

use std::io::Write;
use std::path::Path;

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::{http, py};

use crate::common::{self, eval_value};
use crate::strict::{host, page_hosts, strict_server, PLAIN_HOST};
use crate::Options;

pub const MENU_URL: &str = "chrome://adblock-menu.top-chrome/";
pub const BLOCKED_TITLE: &str = "Thoron blocked this page";
pub const SETTLE_S: f64 = 3.0;

/// `step_problems()`: whether the page is blocked or open, the menu offers to open it, and the switch
/// "no-strict" is saved for its host, as the step wants.
pub fn step_problems(step: &str, title: &Value, offered: &Value, switches: &Value, host: &str) -> Result<Vec<String>> {
    let want_open = step == "now" || step == "always";
    let mut out = Vec::new();
    let blocked = py::eq(title, &json!(BLOCKED_TITLE));
    if blocked == want_open {
        out.push(format!(
            "{step}: the page is {} ({})",
            if blocked { "blocked" } else { "open" },
            py::repr(title)
        ));
    }
    // `offered is not (not want_open)`: only a real true or false counts
    if !matches!(offered, Value::Bool(b) if *b == !want_open) {
        let does = if py::truthy(offered) {
            "offers"
        } else {
            "does not offer"
        };
        out.push(format!("{step}: the menu {does} to open it"));
    }
    // `"no-strict" in switches.get(host, [])`
    let saved = common::pcontains(common::pget(switches, host)?.unwrap_or(&json!([])), &json!("no-strict"))?;
    if saved != (step == "always") {
        let state = if saved { "saved" } else { "not saved" };
        out.push(format!("{step}: the switch no-strict is {state} for {host}"));
    }
    Ok(out)
}

/// `run()`: the steps blocked, now, other and always on one profile; the problems.
pub fn run(browser: &Path, work: &Path, hosts: &[(String, String)], out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("proceed-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut server_hosts = vec![("host".to_string(), host(hosts, "doc").to_string())];
    server_hosts.extend(hosts.iter().cloned());
    let server = strict_server(&server_hosts)?;
    let mut names: Vec<&str> = hosts.iter().map(|(_, h)| h.as_str()).collect();
    names.push(PLAIN_HOST);
    let mut proc = launch(browser, &profile, server.port, &names, true, &[])?;
    let mut port = None;
    let mut tabs: Vec<WebSocket> = Vec::new();
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        py::sleep(3.0);
        let target = open(devtools, "about:blank")?;
        tabs.push(common::connect(&target)?);
        tabs.push(common::connect(&open(devtools, MENU_URL)?)?);
        let target_id = target
            .get("id")
            .map(py::str)
            .ok_or_else(|| thoron_qa::Error::key("id"))?;
        let (page, menu) = tabs.split_at_mut(1);
        let (page, menu) = (&mut page[0], &mut menu[0]);

        let show = |page: &mut WebSocket, url: Option<&str>| -> Result<()> {
            if let Some(url) = url {
                page.call("Page.navigate", json!({"url": url}))?;
            }
            http::get(&format!("http://127.0.0.1:{devtools}/json/activate/{target_id}"), 10.0)?;
            py::sleep(SETTLE_S);
            Ok(())
        };
        let switches = || -> Value {
            let file = profile.join("Thoron Adblock").join("site-switches.json");
            match common::read_text(&file).and_then(|text| py::loads(&text)) {
                Ok(data) if data.is_object() => data,
                _ => json!({}),
            }
        };
        let mut look = |page: &mut WebSocket, menu: &mut WebSocket, step: &str, host: &str| -> Result<()> {
            // `title = _eval(page, "document.title") or ""`: the page's value as it came
            let title = py::or_else(eval_value(page, "document.title")?, json!(""));
            let offered = eval_value(menu, "!document.getElementById('blocked-box').hidden")?;
            let found = step_problems(step, &title, &offered, &switches(), host)?;
            let _ = writeln!(
                out,
                "{}  {step}: {host}: {}, offered {}",
                common::verdict(&found),
                py::repr(&title),
                py::str(&offered)
            );
            problems.extend(found);
            Ok(())
        };

        let (doc, all) = (host(hosts, "doc"), host(hosts, "all"));
        show(page, Some(&format!("http://{doc}/page")))?;
        look(page, menu, "blocked", doc)?;
        eval_value(menu, "document.getElementById('open-once').click(); 1")?;
        show(page, None)?;
        look(page, menu, "now", doc)?;
        show(page, Some(&format!("http://{all}/page")))?;
        look(page, menu, "other", all)?;
        eval_value(menu, "document.getElementById('open-always').click(); 1")?;
        show(page, None)?;
        py::sleep(1.0);
        look(page, menu, "always", all)?;
        Ok(())
    })();
    if let Err(e) = &ran {
        if common::caught_all(e) {
            problems.push(format!("the run failed: {e}"));
        }
    }
    for ws in tabs {
        ws.close();
    }
    common::finish(port, &mut proc, &profile)?;
    drop(server);
    match ran {
        Err(e) if !common::caught_all(&e) => Err(e),
        _ => Ok(problems),
    }
}

/// `main()`: the hosts of the lists, the run, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let lists_file = common::lists_file(a.lists.as_deref(), &a.browser);
    let hosts = match common::read_text(&lists_file) {
        Ok(text) => page_hosts(&text),
        Err(e) => return common::ended(err, e.into()),
    };
    let has = |kind: &str| hosts.iter().any(|(k, _)| k == kind);
    if !has("doc") || !has("all") {
        let _ = writeln!(
            out,
            "PROCEED CHECK: FAILED (the badware list has no $doc or no $all rule for a host: {})",
            crate::strict::hosts_repr(&hosts)
        );
        return 1;
    }
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let problems = match run(&thoron_common::paths::resolve(&a.browser), &a.work, &hosts, out) {
        Ok(problems) => problems,
        Err(e) => return common::ended(err, e.into()),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("PROCEED", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
