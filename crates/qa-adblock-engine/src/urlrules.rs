// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-urlrules-check`: native ad blocking, uBlock Origin's dynamic URL filtering in My
//! rules, checked end to end and offline (ROADMAP P5.60): block, allow over a host's block, noop, the logger's "Why?",
//! and rules that are not rules named. The whole text is [`crate::texts::URLRULES_DOC`].

use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Server};
use thoron_qa::py;

use crate::common::{self, eval_checked, open_tab};
use crate::Options;

pub const PAGE_HOST: &str = "page-host.test";
pub const LIB_HOST: &str = "lib-host.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const SETTLE_S: f64 = 3.0;
pub const KEEP: &str = "http://lib-host.test/lib/keep.js";
pub const DROP: &str = "http://lib-host.test/extra/more.js";
/// Each step: its rules, and the one script that must be asked for.
pub const STEPS: [(&str, &str, &str); 3] = [
    ("block", "* http://lib-host.test/extra/ * block\n", "/lib/keep.js"),
    (
        "allow",
        "* lib-host.test * block\npage-host.test http://lib-host.test/lib/ * allow\n",
        "/lib/keep.js",
    ),
    (
        "noop",
        "* lib-host.test * block\n* http://lib-host.test/extra/ * noop\n",
        "/extra/more.js",
    ),
];
pub const BAD: &str = "* ftp://lib-host.test/ * block\n* http://lib-host.test/ nosuchtype block\n";
pub const PAGE: &str = concat!(
    "<!doctype html><title>Thoron URL rules check</title>",
    "<script src=\"http://lib-host.test/lib/keep.js\"></script>",
    "<script src=\"http://lib-host.test/extra/more.js\"></script>",
);

fn sorted_list(set: &BTreeSet<String>) -> String {
    py::repr(&json!(set.iter().collect::<Vec<_>>()))
}

/// `step_problems()`: the scripts asked for must be the ones wanted.
pub fn step_problems(step: &str, asked: &BTreeSet<String>, want: &BTreeSet<String>) -> Vec<String> {
    if asked == want {
        Vec::new()
    } else {
        vec![format!(
            "{step}: the scripts asked for are {}, not {}",
            sorted_list(asked),
            sorted_list(want)
        )]
    }
}

/// `why_problems()`: the logger's "Why?" must name the address rule.
pub fn why_problems(answer: &Value) -> Result<Vec<String>> {
    let want = "* http://lib-host.test/extra/ * block";
    let rule = common::pget(answer, "myRule")?;
    Ok(if py::eq_of(rule, &json!(want)) {
        Vec::new()
    } else {
        vec![format!(
            "why: the rule named is {}, not {}",
            py::repr_of(rule),
            common::repr(want)
        )]
    })
}

/// `bad_problems()`: every line that is not a rule must be named.
pub fn bad_problems(problems: &Value) -> Result<Vec<String>> {
    // `sorted(problems) == sorted(BAD.splitlines())`: Python's sort, with its errors
    let named = Value::List(py::sorted(problems)?);
    let want: Vec<Value> = py::splitlines(BAD).into_iter().map(|l| json!(l)).collect();
    Ok(if py::eq(&named, &Value::List(py::sorted(&Value::List(want))?)) {
        Vec::new()
    } else {
        vec![format!("problems: named {}", py::str(problems))]
    })
}

fn rules_server() -> Result<(Server, Arc<Mutex<BTreeSet<String>>>)> {
    let asked = Arc::new(Mutex::new(BTreeSet::new()));
    let shared = asked.clone();
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let name = common::host_of(request);
        let path = request.path.split('?').next().unwrap_or("").to_string();
        let (body, ctype): (&[u8], &str) = if name == LIB_HOST {
            shared.lock().unwrap_or_else(|e| e.into_inner()).insert(path);
            (b"window.loaded = (window.loaded || 0) + 1;", "text/javascript")
        } else {
            (PAGE.as_bytes(), "text/html; charset=utf-8")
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

/// What `ask()` runs in the settings page: its own handler called, the answer as JSON text.
pub fn ask_expression(args: &[Value]) -> String {
    let call: Vec<String> = args.iter().map(py::dumps).collect();
    format!(
        "(async () => {{ const {{sendWithPromise}} = await import(\
         'chrome://resources/js/cr.js'); return JSON.stringify(await sendWithPromise({})); }})()",
        call.join(", ")
    )
}

/// `ask()`: a call of the settings page's own handler; its answer.
pub fn ask(ws: &mut WebSocket, args: &[Value]) -> Result<Value> {
    common::loads_or(&eval_checked(ws, &ask_expression(args))?, "null")
}

/// `run()`: every step on one profile; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let profile = common::mkdtemp("urlrules-", work)?;
    let (server, asked) = rules_server()?;
    let mut proc = launch(browser, &profile, server.port(), &[PAGE_HOST, LIB_HOST], true, &[])?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let mut report = |step: &str, found: Vec<String>, seen: String| {
            let _ = writeln!(out, "{}  {step}: {seen}", common::verdict(&found));
            problems.extend(found);
        };
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let mut settings = open_tab(devtools, SETTINGS_URL)?;
        let mut page = open_tab(devtools, "about:blank")?;
        let steps = (|| -> Result<()> {
            py::sleep(SETTLE_S);
            for (step, rules, want) in STEPS {
                ask(&mut settings, &[json!("setMyRules"), json!(rules)])?;
                py::sleep(1.0);
                asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
                page.call("Page.navigate", json!({"url": format!("http://{PAGE_HOST}/page.html")}))?;
                py::sleep(SETTLE_S);
                let seen = asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let want: BTreeSet<String> = [want.to_string()].into();
                report(step, step_problems(step, &seen, &want), sorted_list(&seen));
                if step == "block" {
                    let answer = ask(
                        &mut settings,
                        &[
                            json!("explainRequest"),
                            json!(DROP),
                            json!("script"),
                            json!(format!("http://{PAGE_HOST}/page.html")),
                        ],
                    )?;
                    let answer = py::or_else(answer, json!({}));
                    let found = why_problems(&answer)?;
                    report("why", found, py::str_of(common::pget(&answer, "myRule")?));
                }
            }
            let found = ask(&mut settings, &[json!("setMyRules"), json!(BAD)])?;
            let found = py::or_else(found, json!([]));
            report("problems", bad_problems(&found)?, py::str(&found));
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

/// `main()`: the run, the problems and the verdict; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return common::ended(err, e.into());
    }
    let problems = match run(&thoron_common::paths::resolve(&a.browser), &a.work, out) {
        Ok(problems) => problems,
        Err(e) => return common::ended(err, e.into()),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    let _ = writeln!(out, "{}", common::summary("URL RULES", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
