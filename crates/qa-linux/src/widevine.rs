// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-linux widevine-check`: Widevine is not shipped and still works when a site needs it (ROADMAP P2.6).
//! ONLINE, unlike the other checks: run it on purpose. Its whole description, its help, is [`DOC`]. It runs on Windows
//! and inside the Linux package check's test machines.

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_common::pyjson::{json, Value};
use thoron_qa::adblock_site_switch_check::{close_browser, devtools_port, open};
use thoron_qa::bench;
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::files;
use thoron_qa::http::Server;
use thoron_qa::process::Process;
use thoron_qa::py;

use crate::cli;
use crate::machine;

pub use crate::texts::{
    WIDEVINE_ASK as ASK, WIDEVINE_DOC as DOC, WIDEVINE_KEYS as KEYS, WIDEVINE_PLAYER_PAGE as PLAYER_PAGE,
    WIDEVINE_PLAYING as PLAYING, WIDEVINE_VERSION as VERSION,
};

pub const COMPONENTS_URL: &str = "chrome://components/";
/// The component updater's id of the Widevine module.
pub const WIDEVINE_ID: &str = "oimompecagnajdejgnnjijobebaeigek";
pub const FETCH_S: u64 = 240;
// The last step plays the Shaka Player project's Widevine test stream on a local page, with its public test
// licence server (the project's demo page no longer passes a licence server for a stream given by address).
// The player comes from cdnjs, pinned to one version and checked against its SHA-384.
pub const PLAYER_JS: &str = "https://cdnjs.cloudflare.com/ajax/libs/shaka-player/4.11.0/shaka-player.compiled.js";
pub const PLAYER_SRI: &str = "sha384-XNcTTgbNeIx0wra+jzL4dD/FGK837OUayKB78VdFn9O+dFXDUdGLjcCQWpYahICo";
pub const STREAM: &str = "https://storage.googleapis.com/shaka-demo-assets/angel-one-widevine/dash.mpd";
pub const LICENCE: &str = "https://cwip-shaka-proxy.appspot.com/no_auth";

/// `found.get("version") not in ("0.0.0.0", "")` (a found that is not a dict raises AttributeError).
fn has_version(found: &Value) -> Result<bool> {
    let version = py::get_of(found, "version")?;
    Ok(!matches!(version, Some(Value::Str(s)) if s == "0.0.0.0" || s.is_empty()))
}

pub fn absent_problems(found: &Value) -> Result<Vec<String>> {
    if found.is_null() {
        return Ok(vec![
            "absent: the browser does not list a Widevine component at all (support is off)".into(),
        ]);
    }
    if has_version(found)? {
        return Ok(vec![format!(
            "absent: a fresh profile already has Widevine {}",
            py::str_of(py::get_of(found, "version")?)
        )]);
    }
    Ok(Vec::new())
}

/// `not found or found.get("version") in ("0.0.0.0", "", None)`.
pub fn fetched_problems(found: &Value) -> Result<Vec<String>> {
    let missing = !py::truthy(found) || {
        let version = py::get_of(found, "version")?;
        matches!(version, None | Some(Value::Null)) || !has_version(found)?
    };
    if missing {
        return Ok(vec![format!(
            "fetched: the module was not installed ({})",
            py::str(found)
        )]);
    }
    Ok(Vec::new())
}

pub fn keys_problems(found: &Value) -> Result<Vec<String>> {
    if !py::truthy_of(py::get_of(found, "access")?) {
        return Ok(vec![format!(
            "keys: no Widevine for the page: {}",
            py::str_of(py::get_of(found, "error")?)
        )]);
    }
    if !py::truthy_of(py::get_of(found, "message")?) {
        return Ok(vec!["keys: the module made no licence request".into()]);
    }
    Ok(Vec::new())
}

/// `[s["time"] for s in samples if s]`.
fn times(samples: &[Value]) -> Result<Vec<Value>> {
    samples
        .iter()
        .filter(|s| py::truthy(s))
        .map(|s| py::index_of(s, "time").cloned())
        .collect()
}

/// `max(times) - min(times)`.
fn spread(times: &[Value]) -> Result<f64> {
    py::minus(&py::extreme(times, true)?, &py::extreme(times, false)?)
}

pub fn plays_problems(samples: &[Value]) -> Result<Vec<String>> {
    let found = times(samples)?;
    if found.is_empty() {
        return Ok(vec!["plays: the page shows no video".into()]);
    }
    // `[s["error"] for s in samples if s and s.get("error")]`
    let mut errors = Vec::new();
    for s in samples.iter().filter(|s| py::truthy(s)) {
        if py::truthy_of(py::get_of(s, "error")?) {
            errors.push(py::str(py::index_of(s, "error")?));
        }
    }
    if let Some(last) = errors.last() {
        return Ok(vec![format!("plays: the video failed: {last}")]);
    }
    if spread(&found)? < 2.0 {
        let low = py::extreme(&found, false)?.as_f64().unwrap_or_default();
        let high = py::extreme(&found, true)?.as_f64().unwrap_or_default();
        return Ok(vec![format!(
            "plays: the stream's time did not move on ({low:.1} s to {high:.1} s)"
        )]);
    }
    Ok(Vec::new())
}

/// A local page (a secure context) for the page's own requests: a BaseHTTPRequestHandler with do_GET alone.
pub fn local() -> Result<Server> {
    let handling = thoron_qa::http::Handling {
        methods: Some(&["GET"]),
        read_body: false,
        ..thoron_qa::http::Handling::default()
    };
    Ok(Server::start_handling(0, handling, |request, reply| {
        let body: Vec<u8> = if request.path == "/play" {
            PLAYER_PAGE.as_bytes().to_vec()
        } else {
            b"<!doctype html><title>widevine check</title><p>page".to_vec()
        };
        reply.send_response(200);
        reply.send_header("Content-Type", "text/html; charset=utf-8");
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(&body);
        }
    })?)
}

fn launch(browser: &Path, profile: &Path, visible: bool) -> Result<Process> {
    // no --disable-component-update and no --disable-background-networking: the module comes that way;
    // a protected stream may need a real window
    let window = if visible {
        "--window-position=40,40"
    } else {
        "--headless=new"
    };
    let args = vec![
        browser.display().to_string(),
        window.into(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-default-apps".into(),
        "--mute-audio".into(),
        "--autoplay-policy=no-user-gesture-required".into(),
        "--window-size=1280,800".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ];
    bench::spawn(&args, false)
}

/// `json.loads(reply.get("result", {}).get("value") or "null")`.
fn eval(ws: &mut WebSocket, expression: &str) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
    )?;
    py::loads_of(&py::or_else(py::result_value(&reply)?, json!("null")))
}

fn socket(port: u16, url: &str) -> Result<WebSocket> {
    let target = open(port, url)?;
    let ws = target
        .get("webSocketDebuggerUrl")
        .map(py::str)
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::new(&ws)
}

fn keys(port: u16, local_port: u16) -> Result<Value> {
    let mut page = socket(port, &format!("http://127.0.0.1:{local_port}/"))?;
    py::sleep(1.5);
    let got = eval(&mut page, KEYS);
    page.close();
    let got = got?;
    Ok(if py::truthy(&got) { got } else { json!({}) })
}

/// Whether the check's `except (OSError, RuntimeError, ValueError, KeyError, TypeError)` catches it.
fn caught(e: &Error) -> bool {
    e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_) | Error::Type(_))
}

/// Every step on a throwaway profile; what failed.
pub fn run(browser: &Path, work: &Path, playback: bool, visible: bool, out: &mut dyn Write) -> Result<Vec<String>> {
    let profile = files::mkdtemp("widevine-", work)?;
    let mut problems: Vec<String> = Vec::new();
    let mut local = local()?;
    let local_port = local.port();
    let mut proc = launch(browser, &profile, visible)?;
    let mut port: Option<u16> = None;
    let done = (|| -> Result<()> {
        let mut report = |step: &str, found: Vec<String>, detail: String| {
            let _ = writeln!(
                out,
                "{}  {step}: {detail}",
                if found.is_empty() { "PASS" } else { "FAIL" }
            );
            problems.extend(found);
        };
        port = Some(devtools_port(&profile)?);
        let devtools = port.unwrap_or_default();
        let mut components = socket(devtools, COMPONENTS_URL)?;
        py::sleep(3.0);
        let first = eval(&mut components, VERSION)?;
        report("absent", absent_problems(&first)?, py::str(&first));
        if first.is_null() {
            return Ok(());
        }
        eval(&mut components, ASK)?;
        let mut found = first;
        for _ in 0..FETCH_S / 3 {
            py::sleep(3.0);
            found = eval(&mut components, VERSION)?;
            if py::truthy(&found) && has_version(&found)? {
                break;
            }
        }
        report("fetched", fetched_problems(&found)?, py::str(&found));
        components.close();
        if !fetched_problems(&found)?.is_empty() {
            return Ok(());
        }
        let mut got = keys(devtools, local_port)?;
        let mut restarted = false;
        let mut devtools = devtools;
        if !keys_problems(&got)?.is_empty() {
            // the running browser may only load a new module after a restart
            close_browser(devtools, &mut proc)?;
            port = None;
            let _ = std::fs::remove_file(profile.join("DevToolsActivePort"));
            proc = launch(browser, &profile, visible)?;
            devtools = devtools_port(&profile)?;
            port = Some(devtools);
            py::sleep(3.0);
            got = keys(devtools, local_port)?;
            restarted = true;
        }
        let after = if restarted { " (after a restart)" } else { "" };
        report("keys", keys_problems(&got)?, format!("{}{after}", py::str(&got)));
        if playback {
            let mut demo = socket(devtools, &format!("http://127.0.0.1:{local_port}/play"))?;
            let mut samples = Vec::new();
            for _ in 0..15 {
                py::sleep(3.0);
                samples.push(eval(&mut demo, PLAYING)?);
                let seen = times(&samples)?;
                if !seen.is_empty() && spread(&seen)? >= 2.0 {
                    break;
                }
            }
            demo.close();
            let last = samples
                .iter()
                .rev()
                .find(|s| py::truthy(s))
                .cloned()
                .unwrap_or(Value::Null);
            report("plays", plays_problems(&samples)?, py::str(&last));
        }
        Ok(())
    })();
    let ended = match port {
        Some(devtools) => close_browser(devtools, &mut proc),
        None => {
            bench::stop(&mut proc, &profile);
            Ok(())
        }
    };
    files::rmtree(&profile);
    local.shutdown();
    match done {
        Err(e) if caught(&e) => problems.push(format!("the run failed: {e}")),
        Err(e) => return Err(e),
        Ok(()) => {}
    }
    ended?;
    Ok(problems)
}

/// The command line.
pub struct Options {
    pub browser: PathBuf,
    pub work: PathBuf,
    pub playback: bool,
    pub visible: bool,
}

pub fn main(a: &Options, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(e) = std::fs::create_dir_all(&a.work) {
        return machine::stopped(err, &e.into());
    }
    let problems = match run(&machine::resolve(&a.browser), &a.work, a.playback, a.visible, out) {
        Ok(problems) => problems,
        Err(e) => return machine::stopped(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "{problem}");
    }
    machine::verdict(out, "WIDEVINE CHECK", problems.len())
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--no-playback", Kind::Flag).help("leave out the demo stream (the last step)"),
        Opt::new("--visible", Kind::Flag).help("a real window on the screen, not a headless browser"),
    ];
    let prog = format!("{} widevine-check", cli::PROGRAM);
    let a = match cli::parse(&prog, DOC, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let options = Options {
        browser: PathBuf::from(a.get("--browser").unwrap_or_default()),
        work: PathBuf::from(a.get("--work").unwrap_or_default()),
        playback: !a.flag("--no-playback"),
        visible: a.flag("--visible"),
    };
    main(&options, out, err)
}
