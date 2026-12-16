// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-browser cookie-persistence-check`: sign-ins survive restarts and updates, cookies and site storage
//! checked end to end and offline (ROADMAP P5.9).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::Server;
use thoron_qa::{files, py};

use crate::util;

/// The module's docstring: the help of `thoron-qa-browser cookie-persistence-check`.
pub const DOC: &str = r#"Sign-ins survive restarts and updates: cookies and site storage, checked end to end and offline (ROADMAP P5.9).

Upstream reports random logouts and lost sessions. A sign-in is a cookie the site set to last, so this is what
is checked: a local site (a made-up name that the browser is told is 127.0.0.1; every other name fails, so
nothing leaves the PC) sets a cookie that lasts a year, a cookie for the session only, and an item of local
storage. The cookies are kept encrypted by the browser, so a key that is lost or changed shows here as a
logout. Steps, all on one throwaway profile:

    set       the older build opens the site, which sets the three
    restart   the older build starts again: the lasting cookie and the storage are there; the session cookie
              is gone, as a browser closed and opened again ends its session
    update    the newer build opens the same profile, as after an update: the lasting cookie and the storage
              are there, read back as they were written
    again     the newer build starts once more: still there

    thoron-qa-browser cookie-persistence-check --older <older thoron.exe> --newer <newer thoron.exe>
        --work <scratch dir>
Exit status 0 only when every step passes.
"#;

pub const HOST: &str = "signin.test";
pub const LASTING: &str = "keep=made-up-session-7f3a";
pub const SESSION: &str = "only=this-session";
pub const STORED: (&str, &str) = ("account", "made-up-user");
pub const PAGE: &str = "<!doctype html><title>site</title><p>site";

/// What the page is asked: its cookies and the stored item (`STORED.0` written as JSON).
pub const READ: &str = r#"JSON.stringify({cookie: document.cookie, stored: localStorage.getItem("account")})"#;

/// Sets the cookies at /set; every request's Cookie header is kept, in order.
pub struct Site {
    server: Server,
    pub port: u16,
    pub sent: Arc<Mutex<Vec<String>>>,
}

impl Site {
    pub fn new() -> Result<Site> {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let kept = sent.clone();
        let server = Server::start(move |request, reply| {
            if request.method != "GET" {
                let _ = reply.send_error(501, Some(&format!("Unsupported method ('{}')", request.method)));
                return;
            }
            kept.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(request.header("Cookie").unwrap_or("").to_string());
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html");
            if request.path.starts_with("/set") {
                reply.send_header(
                    "Set-Cookie",
                    &format!("{LASTING}; Max-Age=31536000; Path=/; SameSite=Lax"),
                );
                reply.send_header("Set-Cookie", &format!("{SESSION}; Path=/; SameSite=Lax"));
            }
            reply.send_header("Content-Length", &PAGE.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(PAGE.as_bytes());
            }
        })?;
        let port = server.port();
        Ok(Site { server, port, sent })
    }

    fn clear(&self) {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn last(&self) -> String {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .cloned()
            .unwrap_or_default()
    }
}

/// What is wrong after one step: `seen` is what the page saw, `sent` the Cookie header the site got.
pub fn kept_problems(step: &str, seen: &Value, sent: &str, session_wanted: bool) -> Result<Vec<String>> {
    let repr = thoron_common::python::repr;
    let mut out = Vec::new();
    // `LASTING not in sent or LASTING not in (seen.get("cookie") or "")`
    let gone = !sent.contains(LASTING) || {
        let cookie = py::or_else(py::get_of(seen, "cookie")?.cloned().unwrap_or(Value::Null), json!(""));
        !py::in_of(LASTING, &cookie)?
    };
    if gone {
        out.push(format!(
            "{step}: the lasting cookie is gone (sent {}): a sign-in would be lost",
            repr(sent)
        ));
    }
    let stored = py::get_of(seen, "stored")?;
    if !py::eq_of(stored, &json!(STORED.1)) {
        out.push(format!(
            "{step}: the site's storage holds {}, not {}",
            py::repr_of(stored),
            repr(STORED.1)
        ));
    }
    if !session_wanted && sent.contains(SESSION) {
        out.push(format!("{step}: the session cookie outlived the session"));
    }
    if session_wanted && !sent.contains(SESSION) {
        out.push(format!("{step}: the session cookie is missing while the session lasts"));
    }
    Ok(out)
}

/// One start of `browser` on the profile: the site at `path` (with `store`: the storage written too); what the
/// page saw and the last Cookie header the site got.
fn visit(browser: &Path, profile: &Path, path: &str, store: bool, site: &Site) -> Result<(Value, String)> {
    let port_file = profile.join("DevToolsActivePort");
    match std::fs::remove_file(&port_file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        _ => {}
    }
    let args = vec![
        util::text(browser),
        "--headless=new".into(),
        format!("--user-data-dir={}", util::text(profile)),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!(
            "--host-resolver-rules=MAP {HOST} 127.0.0.1:{}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            site.port
        ),
        // plain http test sites: no HTTPS-First (Thoron turns it on by default, S.21)
        format!(
            "--disable-features={}",
            thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST
        ),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    let mut proc = util::start(&args)?;
    let mut devtools = None;
    let visited = (|| -> Result<(Value, String)> {
        let found = devtools_port(profile)?;
        devtools = Some(found);
        let mut ws = util::open_tab(found, "about:blank")?;
        let seen = (|| -> Result<Value> {
            site.clear();
            ws.call("Page.navigate", json!({"url": format!("http://{HOST}{path}")}))?;
            py::sleep(2.5);
            if store {
                let set = format!(
                    "localStorage.setItem({}, {}); 1",
                    py::dumps(&json!(STORED.0)),
                    py::dumps(&json!(STORED.1))
                );
                ws.call("Runtime.evaluate", json!({"expression": set}))?;
                // what the session cookie looks like while the session lasts
                ws.call("Page.navigate", json!({"url": format!("http://{HOST}/read")}))?;
                py::sleep(2.0);
            }
            let reply = util::evaluate(&mut ws, READ)?;
            // `json.loads(reply["result"].get("value") or "{}")`
            let result = py::subscript(&reply, &json!("result"))?;
            util::loads_or(py::get_of(&result, "value")?.unwrap_or(&Value::Null), "{}")
        })();
        ws.close();
        let seen = seen?;
        let sent = site.last();
        // cookies are written to disk a moment after they change
        py::sleep(1.5);
        Ok((seen, sent))
    })();
    util::close_or_stop(devtools, &mut proc, profile)?;
    visited
}

/// The four steps; their problems.
pub fn run(older: &Path, newer: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("cookies-", work)?;
    let mut problems = Vec::new();
    // `f"... storage {seen.get('stored')!r}, {len((seen.get('cookie') or '').split(';')) if seen.get('cookie') else 0}
    // cookie(s) visible"`: the `.get`s run first, then the split on what the cookie is
    let mut step = |name: &str, found: Vec<String>, seen: &Value| -> Result<()> {
        let stored = py::repr_of(py::get_of(seen, "stored")?);
        let count = match py::get_of(seen, "cookie")?.filter(|c| py::truthy(c)) {
            Some(cookie) => py::text_for(cookie, "split")?.split(';').count(),
            None => 0,
        };
        let _ = writeln!(
            out,
            "{}  {name}: storage {stored}, {count} cookie(s) visible",
            if found.is_empty() { "PASS" } else { "FAIL" }
        );
        problems.extend(found);
        Ok(())
    };
    let ran = (|| -> Result<()> {
        let mut site = Site::new()?;
        let steps = (|| -> Result<()> {
            let (seen, sent) = visit(older, &profile, "/set", true, &site)?;
            step("set", kept_problems("set", &seen, &sent, true)?, &seen)?;
            let (seen, sent) = visit(older, &profile, "/read", false, &site)?;
            step("restart", kept_problems("restart", &seen, &sent, false)?, &seen)?;
            let (seen, sent) = visit(newer, &profile, "/read", false, &site)?;
            step("update", kept_problems("update", &seen, &sent, false)?, &seen)?;
            let (seen, sent) = visit(newer, &profile, "/read", false, &site)?;
            step("again", kept_problems("again", &seen, &sent, false)?, &seen)?;
            Ok(())
        })();
        site.server.shutdown();
        steps
    })();
    let uncaught = match ran {
        Err(e) if util::caught(&e) => {
            problems.push(format!("the run failed: {e}"));
            None
        }
        Err(e) => Some(e),
        Ok(()) => None,
    };
    files::rmtree(&profile);
    match uncaught {
        Some(e) => Err(e),
        None => Ok(problems),
    }
}

/// The command line.
pub struct Options {
    pub older: PathBuf,
    pub newer: PathBuf,
    pub work: PathBuf,
}

/// `main()` once the command line is read; the exit code.
pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let resolve = thoron_common::paths::resolve;
    let problems = match std::fs::create_dir_all(&a.work)
        .map_err(Error::from)
        .and_then(|()| run(&resolve(&a.older), &resolve(&a.newer), &a.work, out))
    {
        Ok(problems) => problems,
        Err(e) => return util::complain(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "COOKIE CHECK: PASSED");
        0
    } else {
        let _ = writeln!(out, "COOKIE CHECK: FAILED ({} problem(s))", problems.len());
        1
    }
}
