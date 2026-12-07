// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-adblock-engine adblock-cname-check`: Thoron adblock's CNAME uncloaking, checked end to end and offline
//! (ROADMAP P5.18): canonical names given by a switch the browser accepts only for answers from 127.0.0.1, My filters
//! naming the tracker, and the steps hidden, learned, kept, off and cost. The whole text is
//! [`crate::texts::CNAME_DOC`].

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex};

use base64::Engine;
use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::adblock_cosmetic_check::NO_HTTPS_FIRST;
use thoron_qa::adblock_site_switch_check::devtools_port;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{Protocol, Server};
use thoron_qa::process::Process;
use thoron_qa::{bench, py};

use crate::common::{self, eval_value, open_tab};
use crate::Options;

pub const SITE: &str = "example.com";
pub const PAGE: &str = "news.example.com";
pub const TRACKER: &str = "tracker.example.net";
/// Each host the page loads an image from, and its canonical name (what DNS would say).
pub const ALIASES: [(&str, &str); 4] = [
    ("metrics.example.com", TRACKER), // a tracker under the site's own name
    ("static.example.com", "example.com.edge.example.org"), // a content network no list names
    ("img.example.com", "ads.example.com"), // one of the site's own names (listed, but first-party)
    ("spared.example.com", TRACKER),  // the tracker, but an exception allows the host
];
pub const MY_FILTERS: &str = "||tracker.example.net^\n||ads.example.com^\n@@||spared.example.com^\n";
/// A host with no canonical name, for the cost step, and how many images of each host it takes.
pub const PLAIN: &str = "plain.example.com";
pub const COST_ROUNDS: u32 = 30;
pub const COST_MOST_MS: f64 = 15.0;
pub const SETTINGS_URL: &str = "chrome://adblock/";
pub static PNG: LazyLock<Vec<u8>> = LazyLock::new(|| {
    base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==")
        .unwrap_or_default()
});

/// `load_images()`: what the page runs: each image loaded one after the other; "loaded" or "blocked" for each.
pub fn load_images(paths: &Value) -> String {
    format!(
        "(async () => {{ const out = {{}}; for (const [id, url] of Object.entries({})) {{ \
         out[id] = await new Promise((done) => {{ const i = new Image(); \
         i.onload = () => done('loaded'); i.onerror = () => done('blocked'); i.src = url; }}); }} \
         return JSON.stringify(out); }})()",
        py::dumps(paths)
    )
}

/// `timed_images()`: what the page runs for the cost step: an image of each host in turn, each a new address;
/// the time each took, in ms.
pub fn timed_images(named: &str, plain: &str, rounds: u32) -> String {
    format!(
        "(async () => {{ const out = {{named: [], plain: []}}; \
         const one = (url) => new Promise((done) => {{ const t = performance.now(); const i = new Image(); \
         i.onload = i.onerror = () => done(performance.now() - t); i.src = url; }}); \
         for (let n = 0; n < {rounds}; n++) {{ \
         out.named.push(await one('http://{named}/c' + n + '.png')); \
         out.plain.push(await one('http://{plain}/c' + n + '.png')); }} \
         return JSON.stringify(out); }})()"
    )
}

/// `middle()`: the median, 0 for no values.
pub fn middle(values: &[f64]) -> f64 {
    thoron_common::python::median(values).unwrap_or(0.0)
}

/// `middle(values)` as Python ran it on what the page gave: the middle of `sorted(values)` (one item as it is, two
/// as their sum over 2: Python's `+` joins two texts or two lists, and `/` then refuses them).
fn middle_of(values: &Value) -> Result<Value> {
    let ordered = py::sorted(values)?;
    let n = ordered.len();
    if n == 0 {
        return Ok(json!(0.0));
    }
    if n % 2 == 1 {
        return Ok(ordered[n / 2].clone());
    }
    let (a, b) = (&ordered[n / 2 - 1], &ordered[n / 2]);
    let sum_kind = match (a, b) {
        (Value::Str(_), Value::Str(_)) => Some("str"),
        (Value::List(_), Value::List(_)) => Some("list"),
        _ => None,
    };
    if let Some(kind) = sum_kind {
        return Err(Error::Type(format!(
            "unsupported operand type(s) for /: '{kind}' and 'int'"
        )));
    }
    let x = py::minus(a, &json!(0)).map_err(|_| {
        Error::Type(format!(
            "unsupported operand type(s) for +: '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))
    })?;
    let y = py::minus(b, &json!(0)).map_err(|_| {
        Error::Type(format!(
            "unsupported operand type(s) for +: '{}' and '{}'",
            a.type_name(),
            b.type_name()
        ))
    })?;
    Ok(json!((x + y) / 2.0))
}

/// `cost_problems()`: an answer with a canonical name may take 15 ms more at most (the middle times).
pub fn cost_problems(times: &Value) -> Result<Vec<String>> {
    if !py::truthy_of(common::pget(times, "named")?) || !py::truthy_of(common::pget(times, "plain")?) {
        return Ok(vec!["cost: no times".into()]);
    }
    let named = middle_of(py::index_of(times, "named")?)?;
    let plain = middle_of(py::index_of(times, "plain")?)?;
    if py::minus(&named, &plain)? > COST_MOST_MS {
        let (n, p) = (py::minus(&named, &json!(0))?, py::minus(&plain, &json!(0))?);
        return Ok(vec![format!(
            "cost: an answer with a canonical name took {n:.1} ms, one without {p:.1} ms"
        )]);
    }
    Ok(Vec::new())
}

fn state(got: &Value, key: &str) -> Result<String> {
    Ok(py::str_of(common::pget(got, key)?))
}

/// `got.get(key) == want`: Python's AttributeError where what the page gave is not a dict.
fn is(got: &Value, key: &str, want: &str) -> Result<bool> {
    Ok(py::eq_of(common::pget(got, key)?, &json!(want)))
}

/// `hidden_problems()`: the tracker under the site's name is blocked, after its first request reached the server.
pub fn hidden_problems(got: &Value, seen: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !is(got, "metrics", "blocked")? {
        out.push(format!(
            "hidden: the tracker under the site's name {}, not blocked",
            state(got, "metrics")?
        ));
    }
    if !seen.iter().any(|s| s == "metrics.example.com/p1.png") {
        out.push(
            "hidden: its first request did not reach the server (it should: the name comes with the answer)".into(),
        );
    }
    Ok(out)
}

/// `learned_problems()`: the next request to that host is blocked before it leaves.
pub fn learned_problems(got: &Value, seen: &[String]) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !is(got, "again", "blocked")? {
        out.push(format!(
            "learned: the next request to the host {}, not blocked",
            state(got, "again")?
        ));
    }
    if seen.iter().any(|s| s == "metrics.example.com/p2.png") {
        out.push("learned: the next request to the host left the browser".into());
    }
    Ok(out)
}

/// `kept_problems()`: the hosts no rule stops for their canonical name all load.
pub fn kept_problems(got: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for name in ["static", "img", "spared"] {
        if !is(got, name, "loaded")? {
            out.push(format!("kept: {name} {}, not loaded", state(got, name)?));
        }
    }
    Ok(out)
}

/// `off_problems()`: with uncloaking off the hidden tracker loads, on again it is blocked.
pub fn off_problems(off: &Value, on: &Value) -> Result<Vec<String>> {
    let mut out = Vec::new();
    if !is(off, "metrics", "loaded")? {
        out.push(format!(
            "off: with uncloaking off the hidden tracker {}, not loaded",
            state(off, "metrics")?
        ));
    }
    if !is(on, "metrics", "blocked")? {
        out.push(format!(
            "off: on again, the hidden tracker {}, not blocked",
            state(on, "metrics")?
        ));
    }
    Ok(out)
}

/// The command line `_launch()` starts.
pub fn launch_command(browser: &Path, profile: &Path, port: u16) -> Vec<String> {
    let mut names = vec![PAGE];
    names.extend(ALIASES.iter().map(|(host, _)| *host));
    names.push(PLAIN);
    let mapping: Vec<String> = names
        .iter()
        .map(|name| format!("MAP {name} 127.0.0.1:{port}"))
        .collect();
    let cname: Vec<String> = ALIASES.iter().map(|(host, alias)| format!("{host}={alias}")).collect();
    vec![
        browser.display().to_string(),
        "--headless=new".into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        format!("--disable-features={NO_HTTPS_FIRST}"),
        "--enable-features=ThoronNativeAdblock".into(),
        format!(
            "--host-resolver-rules={}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
            mapping.join(", ")
        ),
        format!("--thoron-adblock-cname-for-testing={}", cname.join(",")),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]
}

fn launch(browser: &Path, profile: &Path, port: u16) -> Result<Process> {
    bench::spawn(&launch_command(browser, profile, port), false)
}

fn cname_server() -> Result<(Server, Arc<Mutex<Vec<String>>>)> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let shared = seen.clone();
    let server = Server::start_methods(Protocol::Http11, &["GET"], move |request, reply| {
        let host = common::host_of(request);
        shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(format!("{host}{}", request.path));
        let (body, kind): (&[u8], &str) = if host == PAGE {
            (b"<!doctype html><title>cname check</title><p>page</p>", "text/html")
        } else {
            (&PNG, "image/png")
        };
        reply.send_response(200);
        reply.send_header("Content-Type", kind);
        reply.send_header("Content-Length", &body.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_ok() {
            let _ = reply.write(body);
        }
    })?;
    Ok((server, seen))
}

fn setting(settings: &mut WebSocket, args: &[Value]) -> Result<()> {
    let call: Vec<String> = args.iter().map(py::dumps).collect();
    eval_value(
        settings,
        &format!(
            "import('chrome://resources/js/cr.js').then((cr) => cr.sendWithPromise({})).then(() => 'done')",
            call.join(", ")
        ),
    )?;
    py::sleep(1.0);
    Ok(())
}

fn paths(pairs: &[(&str, &str)]) -> Value {
    Value::Map(pairs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<Map>())
}

/// `run()`: every step on one profile; the problems.
pub fn run(browser: &Path, work: &Path, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = common::mkdtemp("cname-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let (server, seen) = cname_server()?;
    let mut proc = launch(browser, &profile, server.port())?;
    let mut port = None;
    let ran = (|| -> Result<()> {
        let devtools = devtools_port(&profile)?;
        port = Some(devtools);
        let mut settings = open_tab(devtools, SETTINGS_URL)?;
        py::sleep(3.0);
        setting(&mut settings, &[json!("setMyFilters"), json!(MY_FILTERS)])?;
        let mut page = open_tab(devtools, &format!("http://{PAGE}/"))?;
        py::sleep(2.0);
        let mut images =
            |paths: &Value| -> Result<Value> { common::loads_or(&eval_value(&mut page, &load_images(paths))?, "{}") };
        let seen_now = || seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut report = |name: &str, found: Vec<String>, detail: String| {
            let _ = writeln!(out, "{}  {name}: {detail}", common::verdict(&found));
            problems.extend(found);
        };
        let first = images(&paths(&[("metrics", "http://metrics.example.com/p1.png")]))?;
        report("hidden", hidden_problems(&first, &seen_now())?, py::repr(&first));
        let again = images(&paths(&[("again", "http://metrics.example.com/p2.png")]))?;
        report("learned", learned_problems(&again, &seen_now())?, py::repr(&again));
        let kept = images(&paths(&[
            ("static", "http://static.example.com/s.png"),
            ("img", "http://img.example.com/i.png"),
            ("spared", "http://spared.example.com/t.png"),
        ]))?;
        report("kept", kept_problems(&kept)?, py::repr(&kept));
        setting(
            &mut settings,
            &[json!("setSetting"), json!("cname-uncloak"), json!(false)],
        )?;
        let off = images(&paths(&[("metrics", "http://metrics.example.com/p3.png")]))?;
        setting(
            &mut settings,
            &[json!("setSetting"), json!("cname-uncloak"), json!(true)],
        )?;
        let on = images(&paths(&[("metrics", "http://metrics.example.com/p4.png")]))?;
        report(
            "off",
            off_problems(&off, &on)?,
            py::repr(&json!({"off": off, "on": on})),
        );
        drop(images);
        let times = common::loads_or(
            &eval_value(&mut page, &timed_images("static.example.com", PLAIN, COST_ROUNDS))?,
            "{}",
        )?;
        // `report("cost", cost_problems(times), f"middle {middle(times.get('named', [])):.1f} ms ...")`: the
        // problems first, then each middle in a .1f field (a number only)
        let found = cost_problems(&times)?;
        let field = |key: &str| -> Result<String> {
            let m = middle_of(common::pget(&times, key)?.unwrap_or(&json!([])))?;
            match m {
                Value::Int(_) | Value::Float(_) | Value::Bool(_) => Ok(format!("{:.1}", py::minus(&m, &json!(0))?)),
                Value::Str(_) => Err(Error::Value("Unknown format code 'f' for object of type 'str'".into())),
                other => Err(Error::Type(format!(
                    "unsupported format string passed to {}.__format__",
                    other.type_name()
                ))),
            }
        };
        let detail = format!(
            "middle {} ms with a canonical name, {} ms without",
            field("named")?,
            field("plain")?
        );
        report("cost", found, detail);
        page.close();
        settings.close();
        Ok(())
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
    let _ = writeln!(out, "{}", common::summary("CNAME", &problems));
    if problems.is_empty() {
        0
    } else {
        1
    }
}
