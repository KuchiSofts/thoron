// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-fakes-check`: Thoron adblock, a blocked request that the page's own scriptlet
//! would answer, checked end to end and offline (ROADMAP P5.72): the page's own call answered in the page, a worker's
//! call answered by the network the same way, a call no scriptlet answers refused. The whole text is
//! [`crate::texts::FAKES_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::adblock_syntax_check::launch;
use thoron_qa::error::Result;
use thoron_qa::http::{Protocol, Responder, Server};
use thoron_qa::py;

use crate::common::{self, eval_value, open_tab};
use crate::Options;

pub const PAGE_HOST: &str = "fakes-check.test";
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub const BUILD_S: f64 = 5.0;
pub const SETTLE_S: f64 = 2.5;
pub const MY_FILTERS: &str = concat!(
    "||fakes-check.test/api/log^\n",
    "||fakes-check.test/api/plain^\n",
    "fakes-check.test##+js(no-xhr-if, method:POST url:/api/log)\n",
);
pub const PAGE: &str = "<!doctype html><title>Thoron fakes check</title><p>fakes</p>";
pub const WORKER: &str = concat!(
    "onmessage = (e) => { const x = new XMLHttpRequest(); x.open('POST', e.data);",
    " x.onloadend = () => postMessage({status: x.status, text: x.responseText}); x.send('w=1'); };",
);
/// The page's own call, then the worker's two.
pub const CALLS: &str = r#"(async () => {
  const call = (url) => new Promise((done) => { const x = new XMLHttpRequest(); x.open('POST', url);
    x.onloadend = () => done({status: x.status, text: x.responseText}); x.send('p=1'); });
  const worker = new Worker('/worker.js');
  const inWorker = (url) => new Promise((done) => { worker.onmessage = (e) => done(e.data);
    worker.postMessage(url); });
  const out = {page: await call('/api/log?from=page'), worker: await inWorker('/api/log?from=worker'),
               plain: await inWorker('/api/plain?from=worker')};
  worker.terminate();
  return JSON.stringify(out);
})()"#;
/// What each step must get, and the address the server must never be asked for.
pub const WANT: [(&str, i64, &str); 3] = [
    ("page", 200, "/api/log?from=page"),
    ("worker", 200, "/api/log?from=worker"),
    ("plain", 0, "/api/plain?from=worker"),
];

/// `step_problems()`: `seen` is what each call got; `asked` the addresses the server was asked for.
pub fn step_problems(seen: &Value, asked: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for (step, status, path) in WANT {
        let got = common::pget_object(seen, step)?;
        let wrong_status = !py::eq_of(common::pget(&got, "status")?, &json!(status));
        if wrong_status || (status == 200 && !py::eq_of(common::pget(&got, "text")?, &json!(""))) {
            let empty = if status != 0 { " with an empty answer" } else { "" };
            out.push(format!("{step}: got {}, not status {status}{empty}", py::repr(&got)));
        }
        if asked.iter().any(|a| a == path) {
            out.push(format!("{step}: the request for {path} reached the server"));
        }
    }
    Ok(out)
}

fn answer(reply: &mut Responder, body: &str, kind: &str) {
    reply.send_response(200);
    reply.send_header("Content-Type", kind);
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_ok() {
        let _ = reply.write(body.as_bytes());
    }
}

fn fakes_server() -> Result<(Server, Arc<Mutex<Vec<String>>>)> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let shared = asked.clone();
    let server = Server::start_methods(Protocol::Http11, &["GET", "POST"], move |request, reply| {
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(request.path.clone());
        if request.method == "POST" {
            answer(reply, "real", "text/plain");
        } else if request.path.starts_with("/worker.js") {
            answer(reply, WORKER, "text/javascript");
        } else {
            answer(reply, PAGE, "text/html; charset=utf-8");
        }
    })?;
    Ok((server, asked))
}

/// `run()`: My filters typed and saved, then the three calls; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("fakes-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let (server, asked) = fakes_server()?;
    let mut proc = launch(browser, &profile, server.port(), &[PAGE_HOST], true, &[])?;
    let mut port = None;
    let mut tabs = Vec::new();
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        tabs.push(open_tab(devtools, SETTINGS_URL)?);
        py::sleep(2.0);
        // typed, as a person would: the input event enables Save
        eval_value(
            &mut tabs[0],
            &format!(
                "(() => {{ const box = document.getElementById('my-filters'); \
                 box.value = {}; box.dispatchEvent(new Event('input')); \
                 document.getElementById('save-filters').click(); return 1; }})()",
                common::quoted(MY_FILTERS)
            ),
        )?;
        py::sleep(BUILD_S);
        tabs.push(open_tab(devtools, &format!("http://{PAGE_HOST}/page.html"))?);
        py::sleep(SETTLE_S);
        let seen = common::loads_or(&eval_value(&mut tabs[1], CALLS)?, "{}")?;
        let found = step_problems(&seen, &asked.lock().unwrap_or_else(|e| e.into_inner()))?;
        for (step, _, _) in WANT {
            let mine: Vec<&String> = found.iter().filter(|f| f.starts_with(&format!("{step}:"))).collect();
            let verdict = if mine.is_empty() { "PASS" } else { "FAIL" };
            let _ = writeln!(out, "{verdict}  {step}: {}", py::str_of(common::pget(&seen, step)?));
        }
        problems.extend(found);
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
    let _ = writeln!(out, "{}", common::summary("FAKES", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
