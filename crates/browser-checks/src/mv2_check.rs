// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Manifest V2 ad-blocking check (ROADMAP P1.8, later the built-in uBlock Origin release gate).
//!
//! Runs the browser twice, each time with a fresh throwaway profile and the sandbox on: once without
//! the extension (control) and once with it (`--load-extension`). Both runs open a local test page,
//! fully offline: Chrome's host-resolver rules send the real ad host to a local server and make every
//! other host fail, and background networking and component updates are off. A request the extension
//! blocks never reaches the server. The page also holds an `#ad_banner` element for the generic
//! cosmetic filter `###ad_banner` in EasyList (it has no rule for the class `.ad_banner`).
//!
//! Verdict: works (network and cosmetic blocking), partial (one of them), fails (neither), or invalid
//! when a run cannot be trusted: it failed, the page did not make and finish all its attempts or never
//! checked the ad frame, the control saw no ads, or the control's last requests were blocked without
//! the extension (for example by an extension installed by default apps).
//! ```text
//!     thoron-browser-checks mv2-check --browser out\m158\chrome.exe --extension <unpacked uBO> --work <dir>
//! ```
//! Exit status 0 only for "works".

use crate::http;
use crate::system::{self, Ran};
use crate::value::{self, py_sum, Int, LoadError, Text, Value, MOST_DEPTH, MOST_DEPTH_IN_HANDLER};
use crate::Uncaught;
use regex::Regex;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use thoron_common::pyint;

/// The module's text, which `--help` shows.
pub const DOC: &str = "\
Manifest V2 ad-blocking check (ROADMAP P1.8, later the built-in uBlock Origin release gate).

Runs the browser twice, each time with a fresh throwaway profile and the sandbox on: once without
the extension (control) and once with it (`--load-extension`). Both runs open a local test page,
fully offline: Chrome's host-resolver rules send the real ad host to a local server and make every
other host fail, and background networking and component updates are off. A request the extension
blocks never reaches the server. The page also holds an `#ad_banner` element for the generic
cosmetic filter `###ad_banner` in EasyList (it has no rule for the class `.ad_banner`).

Verdict: works (network and cosmetic blocking), partial (one of them), fails (neither), or invalid
when a run cannot be trusted: it failed, the page did not make and finish all its attempts or never
checked the ad frame, the control saw no ads, or the control's last requests were blocked without
the extension (for example by an extension installed by default apps).
    thoron-browser-checks mv2-check --browser out\\m158\\chrome.exe --extension <unpacked uBO> --work <dir>
Exit status 0 only for \"works\".
";

/// EasyList: ||pagead2.googlesyndication.com^
pub const AD_HOST: &str = "pagead2.googlesyndication.com";
/// The test page has a host name of its own: element hiding is not applied on a bare IP address (both
/// uBlock Origin and Thoron's built-in blocker leave 127.0.0.1 alone), so a page there could never show it.
pub const PAGE_HOST: &str = "page.example.com";
pub const ATTEMPTS: i64 = 10;
pub const INTERVAL_MS: i64 = 2000;
/// The last attempts must all be blocked (the blocker may still be starting before).
pub const LATE_ATTEMPTS: i64 = 3;
pub const FRAME_FALLBACK_MS: i64 = 14000;
pub const HOLD_MS: i64 = 26000;
/// --bundled: the first start installs the built-in uBlock Origin.
pub const WARMUP_S: u64 = 45;
const GIF_HEX: &str = "47494638396101000100800000000000ffffff21f90401000000002c00000000010001000002024401003b";

/// A 1x1 GIF, which /hold answers with.
pub fn gif() -> Vec<u8> {
    (0..GIF_HEX.len())
        .step_by(2)
        .filter_map(|at| u8::from_str_radix(&GIF_HEX[at..at + 2], 16).ok())
        .collect()
}

fn result_re() -> &'static Regex {
    static RESULT_RE: OnceLock<Regex> = OnceLock::new();
    RESULT_RE
        .get_or_init(|| Regex::new(r#"(?s)<pre id="thoron-mv2-result">(.*?)</pre>"#).expect("the pattern is valid"))
}

/// The ad script our server returns sets window.__thoronAd; a blocker's stand-in script does not.
/// The ad element lives in a frame that is added only once blocking is seen (or after a fallback
/// delay), so the blocker is running when the frame's content scripts are injected.
pub const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8"><title>Thoron MV2 check</title>
<pre id="thoron-mv2-result"></pre>
<script>
const ATTEMPTS = %(attempts)d;
const r = {attempts: 0, loaded: 0, stand_ins: 0, errors: 0, frame: false, ad_element_hidden: false};
let frame = null;
function publish() {
  const doc = frame && frame.contentDocument;
  const el = doc && doc.getElementById('ad_banner');
  if (el) {
    r.frame = true;
    r.ad_element_hidden = el.offsetHeight === 0 || frame.contentWindow.getComputedStyle(el).display === 'none';
  }
  document.getElementById('thoron-mv2-result').textContent = JSON.stringify(r);
  fetch('/result', {method: 'POST', body: JSON.stringify(r), keepalive: true}).catch(() => {});
}
function addFrame() {
  if (frame) return;
  frame = document.createElement('iframe');
  frame.src = '/frame.html';
  frame.onload = () => setTimeout(publish, 1000);
  document.body.appendChild(frame);
}
let n = 0;
const timer = setInterval(() => {
  window.__thoronAd = 0;
  const s = document.createElement('script');
  s.src = 'http://%(host)s/pagead/js/adsbygoogle.js?n=' + n++;
  s.onload = () => {
    if (window.__thoronAd === 1) { r.loaded++; } else { r.stand_ins++; setTimeout(addFrame, 1000); }
    publish();
  };
  s.onerror = () => { r.errors++; setTimeout(addFrame, 1000); publish(); };
  r.attempts++;
  document.head.appendChild(s);
  if (n >= ATTEMPTS) clearInterval(timer);
}, %(interval)d);
setTimeout(addFrame, %(fallback)d);
addEventListener('load', publish);
publish();
</script>
<img src="/hold?ms=%(hold)d" alt="">
"#;
pub const FRAME: &str = r#"<!doctype html>
<meta charset="utf-8"><div class="ad_banner" id="ad_banner" style="height:40px">ad</div>
"#;

/// PAGE with its values filled in (`PAGE % {...}`).
pub fn page() -> String {
    PAGE.replace("%(host)s", AD_HOST)
        .replace("%(attempts)d", &ATTEMPTS.to_string())
        .replace("%(interval)d", &INTERVAL_MS.to_string())
        .replace("%(fallback)d", &FRAME_FALLBACK_MS.to_string())
        .replace("%(hold)d", &HOLD_MS.to_string())
}

#[derive(Default)]
pub(crate) struct Shared {
    pub(crate) ad_hits: Mutex<Vec<Int>>,
    /// The page's latest result (headed runs read it here).
    pub(crate) posted: Mutex<Option<Value>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Local HTTP server for the test page; records which ad requests actually arrive. It serves from the start (a
/// thread per request, as ThreadingHTTPServer) until it is dropped.
pub struct TestServer {
    pub port: u16,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    serving: Option<JoinHandle<()>>,
}

impl TestServer {
    pub fn start(_work_dir: &Path) -> Result<TestServer, Uncaught> {
        // a ThreadingHTTPServer's socket: SO_REUSEADDR, listen(5)
        let listener = thoron_common::net::tcp_server(SocketAddr::from(([127, 0, 0, 1], 0)), true)
            .map_err(|error| system::os_error(&error, None))?;
        let port = listener
            .local_addr()
            .map_err(|error| system::os_error(&error, None))?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|error| system::os_error(&error, None))?;
        let shared = Arc::new(Shared::default());
        let stop = Arc::new(AtomicBool::new(false));
        let serving = {
            let (shared, stop) = (shared.clone(), stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((stream, peer)) => {
                            let shared = shared.clone();
                            // JSON nested thousands deep is read and dropped here: a large stack
                            let _ = thread::Builder::new()
                                .stack_size(64 << 20)
                                .spawn(move || serve(stream, peer, &shared));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(20)),
                    }
                }
            })
        };
        Ok(TestServer {
            port,
            shared,
            stop,
            serving: Some(serving),
        })
    }

    /// The `n` of every ad request that arrived, in the order they came.
    pub fn ad_hits(&self) -> Vec<Int> {
        lock(&self.shared.ad_hits).clone()
    }

    pub fn ad_requests(&self) -> usize {
        lock(&self.shared.ad_hits).len()
    }

    /// The page's latest result.
    pub fn posted(&self) -> Option<Value> {
        lock(&self.shared.posted).clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(serving) = self.serving.take() {
            let _ = serving.join();
        }
    }
}

/// One connection: its request answered, then closed. What fails is reported on stderr as socketserver did.
fn serve(stream: TcpStream, peer: SocketAddr, shared: &Shared) {
    let _ = stream.set_nonblocking(false);
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut out = &stream;
    if let Err(Uncaught(error)) = handle(&mut reader, &mut out, shared) {
        let line = "-".repeat(40);
        let mut stderr = io::stderr().lock();
        let _ = write!(
            stderr,
            "{line}\nException occurred during processing of request from ('{}', {})\n{error}\n{line}\n",
            peer.ip(),
            peer.port()
        );
    }
    let _ = stream.shutdown(Shutdown::Write);
}

fn value_error(message: String) -> Uncaught {
    Uncaught(format!("ValueError: {message}"))
}

fn io_error(error: io::Error) -> Uncaught {
    system::os_error(&error, None)
}

/// `rfile.read(length)`: that many bytes or what comes before the connection closes; all of it for -1. None for
/// a length below -1, where Python's BufferedReader raises ValueError ("read length must be non-negative or -1").
fn read_body(reader: &mut impl BufRead, length: &Int) -> Result<Option<Vec<u8>>, Uncaught> {
    let mut body = Vec::new();
    if *length < Int::from(-1i64) {
        return Ok(None);
    }
    if length.is_negative() {
        reader.read_to_end(&mut body).map_err(io_error)?;
    } else {
        let length = length.to_i64().unwrap_or(0) as u64;
        reader.take(length).read_to_end(&mut body).map_err(io_error)?;
    }
    Ok(Some(body))
}

pub(crate) fn handle(reader: &mut impl BufRead, out: &mut impl Write, shared: &Shared) -> Result<(), Uncaught> {
    let Some(request) = http::read_request(reader, out).map_err(io_error)? else {
        return Ok(());
    };
    let version = request.version.as_str();
    if request.command == "POST" {
        let length = match request.header("Content-Length").filter(|value| !value.is_empty()) {
            Some(text) => pyint::int_str(&text).map_err(value_error)?,
            None => Int::from(0i64),
        };
        let most = Int::from(65536i64);
        if request.path != "/result" || length > most {
            let code = if length > most { 413 } else { 404 };
            return http::send(out, version, code, "text/plain", b"refused").map_err(io_error);
        }
        let Some(body) = read_body(reader, &length)? else {
            // the ValueError of the read is caught with the JSON's own
            return http::send(out, version, 400, "text/plain", b"bad result").map_err(io_error);
        };
        let data = match std::str::from_utf8(&body).map(|text| value::loads(text, MOST_DEPTH_IN_HANDLER)) {
            Ok(Ok(data)) => data,
            Ok(Err(LoadError::TooDeep(text))) => return Err(Uncaught(text)),
            Ok(Err(LoadError::Invalid)) | Err(_) => {
                return http::send(out, version, 400, "text/plain", b"bad result").map_err(io_error);
            }
        };
        if data.is_map() {
            *lock(&shared.posted) = Some(data);
        }
        return http::send(out, version, 200, "text/plain", b"ok").map_err(io_error);
    }
    let (path, query) = http::urlsplit(&request.path).map_err(value_error)?;
    let number = |name: &str, default: &str| {
        let text = http::query_value(&query, name).unwrap_or_else(|| default.to_string());
        pyint::int_str(&text).map_err(value_error)
    };
    match path.as_str() {
        "/test.html" => http::send(out, version, 200, "text/html; charset=utf-8", page().as_bytes()),
        "/frame.html" => http::send(out, version, 200, "text/html; charset=utf-8", FRAME.as_bytes()),
        "/pagead/js/adsbygoogle.js" => {
            let n = number("n", "-1")?;
            lock(&shared.ad_hits).push(n);
            http::send(out, version, 200, "text/javascript", b"window.__thoronAd = 1;")
        }
        "/hold" => {
            let ms = number("ms", "0")?.min(Int::from(60000i64));
            // min(ms, 60000) / 1000 as Python divides two ints (correctly rounded), then time.sleep
            let seconds = ms
                .true_div(&Int::from(1000i64))
                .map_err(|error| Uncaught(error.text().into()))?;
            if seconds < 0.0 {
                return Err(value_error("sleep length must be non-negative".into()));
            }
            thread::sleep(Duration::from_secs_f64(seconds));
            http::send(out, version, 200, "image/gif", &gif())
        }
        _ => http::send(out, version, 404, "text/plain", b"not found"),
    }
    .map_err(io_error)
}

/// How the browser shows its window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    /// A real window, off-screen, instead of headless.
    pub headed: bool,
    /// The browser's own built-in uBlock Origin instead of --load-extension.
    pub bundled: bool,
    /// Thoron's built-in blocker instead of an extension.
    pub native: bool,
    /// A normal window on the screen.
    pub visible: bool,
}

/// Headless; or a real window, off-screen so it does not disturb the person using the PC; or (visible) a
/// normal window on the screen, which is where an extension behaves as for a person.
pub fn window_mode(headed: bool, visible: bool) -> Vec<&'static str> {
    if visible {
        return vec!["--window-position=40,40", "--window-size=1024,768"];
    }
    if headed {
        vec!["--window-position=-32000,-32000", "--window-size=1024,768"]
    } else {
        vec!["--headless=new"]
    }
}

/// Thoron's built-in blocker is on by default (P5.72): it is switched off unless it is what is tested, so
/// the control blocks nothing and a new profile gets the bundled uBlock Origin (preinstalled_extensions.cc
/// installs it only while the built-in blocker is off).
pub fn native_switch(native: bool) -> Vec<&'static str> {
    if native {
        vec!["--enable-features=ThoronNativeAdblock"]
    } else {
        vec!["--disable-features=ThoronNativeAdblock"]
    }
}

fn arg(text: &str, path: &Path) -> OsString {
    let mut arg = OsString::from(text);
    arg.push(path.as_os_str());
    arg
}

pub fn browser_args(
    browser: &Path,
    profile: &Path,
    port: u16,
    extension: Option<&Path>,
    url: &str,
    mode: Mode,
) -> Vec<OsString> {
    // --disable-default-apps: the inherited default apps install uBlock Origin from the Web Store into
    // every new profile, which would put a blocker into the control run.
    // Fully offline: only the ad host (mapped to the local server) and 127.0.0.1 resolve.
    // headed: a real window, placed off-screen so it does not disturb the person using the PC
    let mut args: Vec<OsString> = vec![browser.as_os_str().to_owned()];
    args.extend(window_mode(mode.headed, mode.visible).into_iter().map(OsString::from));
    args.push(arg("--user-data-dir=", profile));
    args.push("--no-first-run".into());
    args.push("--no-default-browser-check".into());
    if !mode.bundled {
        args.push("--disable-default-apps".into());
    }
    args.push("--disable-background-networking".into());
    args.push("--disable-component-update".into());
    args.push(
        format!(
            "--host-resolver-rules=MAP {AD_HOST} 127.0.0.1:{port}, MAP {PAGE_HOST} 127.0.0.1:{port}, MAP * ~NOTFOUND, \
             EXCLUDE 127.0.0.1"
        )
        .into(),
    );
    // the test page is plain HTTP on a host name, which Chromium would otherwise try over HTTPS first
    let mut disabled = vec!["HttpsUpgrades", "HttpsFirstBalancedModeAutoEnable"];
    if !mode.native {
        disabled.push("ThoronNativeAdblock");
    }
    if let Some(extension) = extension {
        args.push(arg("--load-extension=", extension));
        disabled.push("DisableLoadExtensionCommandLineSwitch");
    }
    if mode.native {
        // Thoron's built-in engine, no extension
        args.push("--enable-features=ThoronNativeAdblock".into());
    }
    if !disabled.is_empty() {
        args.push(format!("--disable-features={}", disabled.join(",")).into());
    }
    if !(mode.headed || mode.visible) {
        args.push("--dump-dom".into());
    }
    args.push(url.into());
    args
}

/// The page's result in a DOM it printed: any JSON but null; None when there is none.
pub fn parse_result(dom: &str) -> Result<Option<Value>, Uncaught> {
    let Some(found) = result_re().captures(dom) else {
        return Ok(None);
    };
    match value::loads(&found[1], MOST_DEPTH) {
        Ok(Value::Null) | Err(LoadError::Invalid) => Ok(None),
        Ok(value) => Ok(Some(value)),
        Err(LoadError::TooDeep(text)) => Err(Uncaught(text)),
    }
}

/// Run a visible (off-screen) browser until the page reports its final result, then close it.
fn run_headed(
    args: &[OsString],
    server: &TestServer,
    timeout_s: &Int,
) -> Result<(Option<i64>, Option<Value>), Uncaught> {
    let mut child = system::start_quiet(args, &[], false)?;
    // the deadline is worked out before the part that closes the browser, as Python did
    let seconds = timeout_s
        .to_f64()
        .ok_or_else(|| Uncaught("OverflowError: int too large to convert to float".into()))?;
    let result = (|| -> Result<(Option<i64>, Option<Value>), Uncaught> {
        let start = Instant::now();
        // a limit too large for a Duration never comes
        let limit = Duration::try_from_secs_f64(seconds.max(0.0)).ok();
        loop {
            if seconds <= 0.0 || limit.is_some_and(|limit| start.elapsed() >= limit) {
                return Ok((None, server.posted()));
            }
            if let Some(r) = server.posted() {
                let attempts = r.get("attempts").is_some_and(|a| *a == Value::int(ATTEMPTS));
                let any = r.as_map().is_some_and(|pairs| !pairs.is_empty());
                if any && attempts && r.get("frame").is_some_and(Value::truthy) {
                    // let the last publish land
                    system::pause(3.0)?;
                    return Ok((Some(0), server.posted()));
                }
            }
            system::pause(0.5)?;
        }
    })();
    if cfg!(windows) {
        system::kill_tree(child.id())?;
    } else {
        let _ = child.kill();
    }
    system::wait_for(&mut child, 20)?;
    system::pause(2.0)?;
    result
}

fn int(value: usize) -> Value {
    Value::from(value)
}

/// The ad requests that arrived, sorted, and how many of them were of the last attempts.
fn hits(server: &TestServer) -> (Vec<Int>, usize) {
    let mut hits = server.ad_hits();
    hits.sort();
    let late = hits
        .iter()
        .filter(|n| **n >= Int::from(ATTEMPTS - LATE_ATTEMPTS))
        .count();
    (hits, late)
}

fn timed_out(timeout_s: &Int, server: &TestServer) -> Value {
    let mut result = Value::Map(Default::default());
    result.set("ok", Value::from(false));
    result.set("error", Value::from(format!("timed out after {timeout_s} s")));
    result.set("ad_requests", int(server.ad_requests()));
    result
}

pub fn run_once(
    browser: &Path,
    work_dir: &Path,
    extension: Option<&Path>,
    timeout_s: &Int,
    mode: Mode,
) -> Result<Value, Uncaught> {
    let mode = Mode {
        headed: mode.headed || mode.visible,
        ..mode
    };
    system::make_dirs(work_dir)?;
    let profile = system::mkdtemp("profile-", work_dir)?;
    let result = run_in(browser, work_dir, &profile, extension, timeout_s, mode);
    system::rmtree(&profile);
    result
}

fn run_in(
    browser: &Path,
    work_dir: &Path,
    profile: &Path,
    extension: Option<&Path>,
    timeout_s: &Int,
    mode: Mode,
) -> Result<Value, Uncaught> {
    let server = TestServer::start(work_dir)?;
    if mode.bundled {
        // warm-up start: the new profile installs the built-in uBlock Origin and builds its filters,
        // as on a person's first start; the test is the next start of the same profile
        // a normal first start (network on), so uBlock Origin fetches and builds its lists as it would
        // for a person; only the measured start below is offline
        let mut args: Vec<OsString> = vec![browser.as_os_str().to_owned()];
        args.extend(window_mode(mode.headed, mode.visible).into_iter().map(OsString::from));
        args.push(arg("--user-data-dir=", profile));
        args.push("--no-first-run".into());
        args.push("--no-default-browser-check".into());
        args.extend(native_switch(false).into_iter().map(OsString::from));
        args.push("about:blank".into());
        let mut warm = system::start_quiet(&args, &[], false)?;
        system::pause(WARMUP_S as f64)?;
        if cfg!(windows) {
            system::kill_tree(warm.id())?;
        } else {
            let _ = warm.kill();
        }
        if !system::wait_for(&mut warm, 30)? {
            return Err(system::timeout_expired(&args, 30));
        }
        system::pause(3.0)?;
    }
    let url = format!("http://{PAGE_HOST}/test.html");
    let args = browser_args(browser, profile, server.port, extension, &url, mode);
    if mode.headed {
        let (code, page) = run_headed(&args, &server, timeout_s)?;
        let Some(code) = code else {
            return Ok(timed_out(timeout_s, &server));
        };
        let (hits, late) = hits(&server);
        let mut result = Value::Map(Default::default());
        result.set("ok", Value::from(page.is_some()));
        result.set("exit_code", Value::from(code));
        result.set("ad_requests", int(hits.len()));
        result.set("ad_hits", Value::List(hits.iter().map(value::int_value).collect()));
        result.set("late_ad_requests", int(late));
        result.set("page", Value::from(page));
        return Ok(result);
    }
    let (code, stdout) = match system::run_captured(&args, &[], timeout_s)? {
        Ran::Done { code, stdout } => (code, stdout),
        Ran::TimedOut => return Ok(timed_out(timeout_s, &server)),
    };
    let page = parse_result(&stdout)?;
    let (hits, late) = hits(&server);
    let ok = code == 0 && page.is_some();
    let missing = page.is_none();
    let mut result = Value::Map(Default::default());
    result.set("ok", Value::from(ok));
    result.set("exit_code", Value::from(code));
    result.set("ad_requests", int(hits.len()));
    result.set("ad_hits", Value::List(hits.iter().map(value::int_value).collect()));
    result.set("late_ad_requests", int(late));
    result.set("page", Value::from(page));
    if !ok {
        result.set(
            "error",
            Value::from(if missing {
                "no result in the page".to_string()
            } else {
                format!("exit code {code}")
            }),
        );
    }
    Ok(result)
}

/// Text and values joined as an f-string joins them (a value as str() gives it).
fn text(parts: &[&dyn Fn(&mut Text)]) -> Text {
    let mut out = Text::new();
    for part in parts {
        part(&mut out);
    }
    out
}

/// Why a run cannot be trusted (empty list: it measured what it should).
pub fn run_problems(name: &str, run: &Value) -> Result<Vec<Text>, Uncaught> {
    if !value::get(run, "ok")?.is_some_and(Value::truthy) {
        let error = value::get(run, "error")?
            .cloned()
            .unwrap_or_else(|| Value::str("unknown error"));
        return Ok(vec![text(&[&|t| t.push_str(&format!("{name} run failed: ")), &|t| {
            t.push_text(&value::str_text(&error))
        }])]);
    }
    let page = value::index(run, "page")?;
    let mut problems = Vec::new();
    let attempts = value::get(page, "attempts")?.cloned().unwrap_or(Value::Null);
    if attempts != Value::int(ATTEMPTS) {
        problems.push(text(&[
            &|t| t.push_str(&format!("{name} run made ")),
            &|t| t.push_text(&value::str_text(&attempts)),
            &|t| t.push_str(&format!(" of {ATTEMPTS} attempts")),
        ]));
    }
    let mut items = Vec::new();
    for key in ["loaded", "stand_ins", "errors"] {
        items.push(value::get(page, key)?.cloned().unwrap_or(Value::int(0)));
    }
    let finished = py_sum(&items.iter().collect::<Vec<_>>())?;
    let attempts = value::get(page, "attempts")?.cloned().unwrap_or(Value::Null);
    if finished != attempts {
        problems.push(text(&[
            &|t| t.push_str(&format!("{name} run: only ")),
            &|t| t.push_text(&value::str_text(&finished)),
            &|t| t.push_str(" of "),
            &|t| t.push_text(&value::str_text(&attempts)),
            &|t| t.push_str(" attempts finished"),
        ]));
    }
    if !value::get(page, "frame")?.is_some_and(Value::truthy) {
        problems.push(format!("{name} run never checked the ad frame").into());
    }
    Ok(problems)
}

pub fn verdict(control: &Value, with_extension: &Value) -> Result<(String, Vec<Text>), Uncaught> {
    let mut problems = run_problems("control", control)?;
    problems.extend(run_problems("extension", with_extension)?);
    if !problems.is_empty() {
        return Ok(("invalid".into(), problems));
    }
    if *value::index(control, "ad_requests")? == Value::int(0)
        || value::get(value::index(control, "page")?, "ad_element_hidden")?.is_some_and(Value::truthy)
    {
        return Ok((
            "invalid".into(),
            vec!["the control run saw no ads, so the page tested nothing".into()],
        ));
    }
    let late = value::get(control, "late_ad_requests")?.cloned().unwrap_or(Value::Null);
    if late != Value::int(LATE_ATTEMPTS) {
        return Ok((
            "invalid".into(),
            vec![text(&[
                &|t| {
                    t.push_str(&format!(
                        "the control run's last {LATE_ATTEMPTS} ad requests did not all reach the server ("
                    ))
                },
                &|t| t.push_text(&value::str_text(&late)),
                &|t| t.push_str("): something blocked them without the extension"),
            ])],
        ));
    }
    let requests = value::index(with_extension, "ad_requests")?;
    let network = *value::get(with_extension, "late_ad_requests")?.unwrap_or(requests) == Value::int(0);
    let cosmetic = value::get(value::index(with_extension, "page")?, "ad_element_hidden")?.is_some_and(Value::truthy);
    let yes = |flag: bool| if flag { "yes" } else { "no" };
    let control_requests = value::index(control, "ad_requests")?;
    let reasons = vec![
        text(&[
            &|t| {
                t.push_str(&format!(
                    "network blocking: {} (ad requests reaching the server: ",
                    yes(network)
                ))
            },
            &|t| t.push_text(&value::str_text(requests)),
            &|t| t.push_str(" with the extension, "),
            &|t| t.push_text(&value::str_text(control_requests)),
            &|t| t.push_str(" without)"),
        ]),
        format!("cosmetic filtering: {}", yes(cosmetic)).into(),
    ];
    let verdict = if network && cosmetic {
        "works"
    } else if network || cosmetic {
        "partial"
    } else {
        "fails"
    };
    Ok((verdict.into(), reasons))
}

/// bundled: the second run tests the browser's own built-in uBlock Origin (default apps on) instead of
/// --load-extension, which newer Chromium ignores in a real window.
pub fn run_both(
    browser: &Path,
    extension: Option<&Path>,
    work_dir: &Path,
    timeout_s: &Int,
    mode: Mode,
) -> Result<Value, Uncaught> {
    let control_mode = Mode {
        headed: mode.headed,
        visible: mode.visible,
        ..Mode::default()
    };
    let control = run_once(browser, work_dir, None, timeout_s, control_mode)?;
    let extension = if mode.bundled || mode.native { None } else { extension };
    let with_ext = run_once(browser, work_dir, extension, timeout_s, mode)?;
    let (result, reasons) = verdict(&control, &with_ext)?;
    let mut report = Value::Map(Default::default());
    report.set("verdict", Value::from(result));
    report.set("reasons", Value::List(reasons.into_iter().map(Value::Str).collect()));
    report.set("control", control);
    report.set("with_extension", with_ext);
    Ok(report)
}

/// The program: the report as JSON, then "MV2 CHECK: <VERDICT>"; exit status 0 only for "works".
pub fn main(
    browser: &Path,
    extension: Option<&Path>,
    work: &Path,
    timeout: &Int,
    mode: Mode,
    say: &mut dyn FnMut(&str),
) -> Result<u8, Uncaught> {
    let report = run_both(browser, extension, work, timeout, mode)?;
    say(&format!("{}\n", value::dumps(&report)?));
    let verdict = match value::index(&report, "verdict")? {
        Value::Str(text) => text.to_string_lossy(),
        _ => String::new(),
    };
    say(&format!("MV2 CHECK: {}\n", verdict.to_uppercase()));
    Ok(if verdict == "works" { 0 } else { 1 })
}
