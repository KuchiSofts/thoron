// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-mail about-updater-states-check`: every state of the About page's update line, in a running Thoron
//! (ROADMAP P3.9, P3.20, P4.3). Windows only. The whole text is [`crate::texts::ABOUT_UPDATER_STATES_DOC`].
//!
//! The portable package is made by thoron-release's `portable build`; github.com is a local HTTPS server (Windows'
//! TLS, a certificate made for the run) that may be reached only through a local CONNECT proxy; the manifests are
//! signed with thoron-update-manifest. What other checks share of it (the test key, the lines looked for, a
//! package's entry, `signed`, `certificate`) is in thoron-qa.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use regex::Regex;
use thoron_common::pyjson::{json, Value};
use thoron_common::{sha256, tls};
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{
    bump, certificate, checking, entry, relaunch, signed, test_key, updating, GH_REPO, THORON_VERSION, VARIANT,
};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_imap_check::loads_or;
use thoron_qa::{bench, files, http, process, py, win32_process};
use thoron_release::zip;
use thoron_update_manifest as mf;

use crate::common::{at, ended, list, texts, tuple};

/// The other published test key: a manifest signed with it cannot be verified.
pub fn other_key() -> [u8; 32] {
    sha256::digest(b"thoron-update test vectors: another key for tests only")
}

/// Where the updater asks for the manifest.
pub fn manifest_path() -> String {
    format!("/{GH_REPO}/releases/latest/download/update.json")
}

/// The words of each case's line (any case; Python's re.I also takes the two Turkish i's for "i").
pub const CASES: [(&str, &str); 6] = [
    ("up to date", "up to date"),
    ("no release", "up to date"),
    ("error", "update server isn't available right now (HTTP 503)"),
    ("cannot verify", "couldn't verify the update information"),
    ("no package", "is available, but not yet for this type of computer"),
    ("needs installer", "is available and needs its own installer"),
];

/// A case's pattern, compiled as Python's `re.compile(words, re.I)`.
pub fn pattern(words: &str) -> Regex {
    let mut source = String::from("(?i)");
    for c in words.chars() {
        match c {
            'i' | 'I' => source.push_str("[i\u{130}\u{131}]"),
            other => source.push_str(&regex::escape(&other.to_string())),
        }
    }
    Regex::new(&source).expect("a valid pattern")
}

/// The words of a case.
pub fn case(name: &str) -> &'static str {
    CASES.iter().find(|(n, _)| *n == name).map(|(_, w)| *w).unwrap_or("")
}

// --- the server ----------------------------------------------------------------------------------------------

/// What the server serves: a release's files by name (bytes, or a file read as it is sent).
#[derive(Clone, Debug)]
pub enum Body {
    Bytes(Vec<u8>),
    File(PathBuf),
}

/// What [`Server`] serves, changed by the cases.
#[derive(Default)]
pub struct Served {
    pub files: HashMap<String, Body>,
    /// Seconds the manifest waits before it is sent.
    pub manifest_delay: f64,
    /// Bytes a second a package is sent at; 0 is as fast as it goes.
    pub package_rate: u64,
    /// The status the manifest is answered with in place of the file (a server error); 0: none.
    pub manifest_status: u16,
    /// The name of each file asked for, in order (ROADMAP P3.26: whether a look happened, and whether it
    /// downloaded).
    pub requested: Vec<String>,
}

/// github.com on 127.0.0.1, over HTTPS: the manifest and its signature of the case, and the packages by name;
/// stopped when dropped.
pub struct Server {
    server: http::Server,
    pub port: u16,
    served: Arc<Mutex<Served>>,
}

/// `do_GET()`: 404 for what is not a release's file; the manifest after its delay, or the case's server error
/// in its place; a package at its rate. The handler's other errors end the connection without an answer (the
/// server's handle_error is silent).
fn answer(request: &http::Request, reply: &mut http::Responder, served: &Mutex<Served>) {
    let path = &request.path;
    let name = path.rsplit('/').next().unwrap_or("").to_string();
    let failing = {
        let mut s = served.lock().unwrap_or_else(|e| e.into_inner());
        s.requested.push(name.clone());
        if name == "update.json" {
            s.manifest_status
        } else {
            0
        }
    };
    if failing != 0 {
        reply.send_response(failing);
        reply.send_header("Content-Length", "0");
        let _ = reply.end_headers();
        return;
    }
    let (body, delay, rate) = {
        let s = served.lock().unwrap_or_else(|e| e.into_inner());
        let body = if path.starts_with(&format!("/{GH_REPO}/releases/")) {
            s.files.get(&name).cloned()
        } else {
            None
        };
        (body, s.manifest_delay, s.package_rate)
    };
    let Some(body) = body else {
        reply.send_response(404);
        reply.send_header("Content-Length", "0");
        let _ = reply.end_headers();
        return;
    };
    if name == "update.json" && delay != 0.0 {
        py::sleep(delay);
    }
    let size = match &body {
        Body::Bytes(bytes) => bytes.len() as u64,
        Body::File(path) => match std::fs::metadata(path) {
            Ok(meta) => meta.len(),
            Err(_) => return reply.abort(),
        },
    };
    reply.send_response(200);
    reply.send_header("Content-Type", "application/octet-stream");
    reply.send_header("Content-Length", &size.to_string());
    reply.send_header("Cache-Control", "no-store");
    if reply.end_headers().is_err() {
        return;
    }
    // except (ConnectionError, OSError): pass
    match body {
        Body::Bytes(bytes) => {
            if reply.write(&bytes).is_err() {
                reply.caught();
            }
        }
        Body::File(path) => {
            let Ok(mut file) = std::fs::File::open(path) else {
                return;
            };
            let mut block = vec![0u8; 1 << 20];
            loop {
                let n = match file.read(&mut block) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                if reply.write(&block[..n]).is_err() {
                    reply.caught();
                    break;
                }
                if rate != 0 {
                    py::sleep(n as f64 / rate as f64);
                }
            }
        }
    }
}

/// How the server answers: a `BaseHTTPRequestHandler` with HTTP/1.1 and `do_GET` alone, which reads no body.
const HANDLING: http::Handling = http::Handling {
    protocol: http::Protocol::Http11,
    methods: Some(&["GET"]),
    read_body: false,
    server: http::SERVER,
    log: false,
    // the server's handle_error() is overridden to do nothing
    quiet_errors: true,
};

impl Server {
    /// Serving from now on, on 127.0.0.1 and a free port, with `certificate`.
    pub fn start(certificate: &tls::Certificate) -> Result<Server> {
        let tls = tls::Server::new(certificate)?;
        let served: Arc<Mutex<Served>> = Arc::default();
        let shared = served.clone();
        // the listening socket wrapped in TLS: each connection's handshake, then its requests
        let server = http::Server::start_tcp(0, move |stream| {
            if let Ok(secure) = tls.accept(stream) {
                let served = shared.clone();
                let handler =
                    move |request: &http::Request, reply: &mut http::Responder| answer(request, reply, &served);
                http::serve_connection(Box::new(secure), HANDLING, &handler);
            }
        })?;
        let port = server.port();
        Ok(Server { server, port, served })
    }

    /// What it serves, to read or change.
    pub fn served(&self) -> MutexGuard<'_, Served> {
        self.served.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

/// An HTTP proxy on 127.0.0.1 that tunnels CONNECT github.com:443 to the local github.com and refuses every other
/// request; `tunnels` lists each CONNECT it was asked for. Stopped when dropped.
pub struct ConnectProxy {
    server: http::Server,
    pub port: u16,
    tunnels: Arc<Mutex<Vec<String>>>,
}

fn millis_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Bytes carried from `from` to `to` until either side ends, or nothing came either way for 60 s.
fn relay(mut from: TcpStream, mut to: TcpStream, last: Arc<AtomicU64>) {
    let _ = from.set_read_timeout(Some(Duration::from_secs(1)));
    let mut buffer = vec![0u8; 65536];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                last.store(millis_now(), Ordering::SeqCst);
                if to.write_all(&buffer[..n]).is_err() {
                    break;
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if millis_now().saturating_sub(last.load(Ordering::SeqCst)) >= 60_000 {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    let _ = from.shutdown(Shutdown::Both);
    let _ = to.shutdown(Shutdown::Both);
}

fn tunnel(mut client: TcpStream, github_port: u16, tunnels: &Mutex<Vec<String>>) {
    let mut head: Vec<u8> = Vec::new();
    let mut block = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 16384 {
        match client.read(&mut block) {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&block[..n]),
        }
    }
    let end = head.windows(2).position(|w| w == b"\r\n").unwrap_or(head.len());
    let line: String = head[..end].iter().map(|b| *b as char).collect();
    let parts = py::split(&line);
    if parts.len() != 3 || parts[0] != "CONNECT" {
        let _ = client.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    tunnels
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(parts[1].to_string());
    if parts[1] != "github.com:443" {
        let _ = client.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let Ok(mut upstream) = TcpStream::connect(("127.0.0.1", github_port)) else {
        return;
    };
    if client
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .is_err()
    {
        return;
    }
    let Some(at) = head.windows(4).position(|w| w == b"\r\n\r\n") else {
        return;
    };
    let rest = &head[at + 4..];
    if !rest.is_empty() && upstream.write_all(rest).is_err() {
        return;
    }
    let last = Arc::new(AtomicU64::new(millis_now()));
    let (Ok(client_out), Ok(upstream_in)) = (client.try_clone(), upstream.try_clone()) else {
        return;
    };
    let back = {
        let last = last.clone();
        std::thread::spawn(move || relay(upstream_in, client_out, last))
    };
    relay(client, upstream, last);
    let _ = back.join();
}

impl ConnectProxy {
    pub fn start(github_port: u16) -> Result<ConnectProxy> {
        let tunnels: Arc<Mutex<Vec<String>>> = Arc::default();
        let shared = tunnels.clone();
        let server = http::Server::start_tcp(0, move |stream| tunnel(stream, github_port, &shared))?;
        let port = server.port();
        Ok(ConnectProxy { server, port, tunnels })
    }

    /// Each CONNECT it was asked for, in order.
    pub fn tunnels(&self) -> Vec<String> {
        self.tunnels.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}

// --- the manifests ---------------------------------------------------------------------------------------------

fn zip_error(e: zip::ZipError) -> Error {
    match e {
        zip::ZipError::Os(text) => Error::Os(text),
        other => Error::Value(format!("{other:?}")),
    }
}

/// `renamed_package(source, version, newer, target)`: the portable package of `source` with its version folder
/// named `newer` (stored, not compressed).
pub fn renamed_package(source: &Path, version: &str, newer: &str, target: &Path) -> Result<PathBuf> {
    let old = format!("ThoronPortable/Application/{version}/");
    let new = format!("ThoronPortable/Application/{newer}/");
    let mut zin = zip::open(source).map_err(zip_error)?;
    let mut zout = zip::Writer::create(target, false)?;
    for info in zin.infos.clone() {
        let data = zin.read(&info, None).map_err(zip_error)?;
        let mut info = info;
        if let Some(rest) = info.filename.strip_prefix(&old) {
            info.filename = format!("{new}{rest}");
        }
        info.compress_type = 0;
        zout.writestr(info, &data)?;
    }
    zout.close()?;
    Ok(target.to_path_buf())
}

// --- one case -------------------------------------------------------------------------------------------------

/// `shutil.copytree(source, dest, ignore=shutil.ignore_patterns("User Data"))`.
fn copytree_without_user_data(source: &Path, dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    let mut entries: Vec<std::fs::DirEntry> = std::fs::read_dir(source)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name();
        let shown = name.to_string_lossy();
        let skipped = if cfg!(windows) {
            shown.eq_ignore_ascii_case("User Data")
        } else {
            shown == "User Data"
        };
        if skipped {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            copytree_without_user_data(&path, &dest.join(&name))?;
        } else {
            files::copy2(&path, &dest.join(&name))?;
        }
    }
    Ok(())
}

/// `copy_portable(base, folder)`: a fresh copy of the portable folder, without its profile; its update folder holds
/// a take-up record with a share of 0 (ROADMAP P3.29), so an automatic look installs at once, as the cases expect. A
/// case of the staged take-up writes its own share ([`seed_take_up_share`]).
pub fn copy_portable(base: &Path, folder: &Path) -> Result<PathBuf> {
    copytree_without_user_data(base, folder)?;
    seed_take_up_share(folder, 0.0)?;
    Ok(folder.to_path_buf())
}

/// The copy's share of the staged take-up (ROADMAP P3.29), written before its first start as the take-up record
/// in its update folder, the one the browser and the daily task share: a record that names no release yet, so the
/// first release seen keeps the share. 0 installs at once, 1 waits the whole limit. A build without the take-up
/// ignores it.
pub fn seed_take_up_share(copy: &Path, share: f64) -> Result<()> {
    let update = copy.join("Application").join("Update");
    std::fs::create_dir_all(&update)?;
    std::fs::write(update.join("take-up"), format!("share {share}\n"))?;
    Ok(())
}

/// The record of the last verified look (ROADMAP P3.32) in the copy's update folder, dated `days_ago`, written
/// before the copy starts, as a copy that has not verified a manifest since then has it.
pub fn back_date_last_verified(copy: &Path, days_ago: u64) -> Result<()> {
    let update = copy.join("Application").join("Update");
    std::fs::create_dir_all(&update)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    std::fs::write(
        update.join("last-verified"),
        format!("verified {}\n", now.saturating_sub(days_ago * 86400)),
    )?;
    Ok(())
}

/// Whether a program's path (Win32_Process's ExecutablePath) lies inside `folder`: it starts with the folder and
/// a `\`, compared without regard to case (as `-like '<folder>\*'` compared it, the folder's text taken as it is).
pub fn runs_inside(executable_path: Option<&str>, folder: &Path) -> bool {
    let prefix = format!("{}\\", folder.display());
    executable_path.is_some_and(|path| win32_process::starts_with_ignore_case(path, &prefix))
}

/// `browsers_in(folder)`: the ids of the processes running a program inside `folder`, in WMI's order. When WMI
/// cannot list them there are none, as the PowerShell that found them printed none then.
pub fn browsers_in(folder: &Path) -> Result<Vec<u64>> {
    match win32_process::list(None) {
        Ok(found) => Ok(found
            .iter()
            .filter(|p| runs_inside(p.executable_path.as_deref(), folder))
            .map(|p| u64::from(p.process_id))
            .collect()),
        Err(win32_process::Error::Failed(_)) => Ok(Vec::new()),
        // elsewhere it ends as it did when no PowerShell could be started for it
        Err(win32_process::Error::NotWindows) => Err(std::io::Error::from_raw_os_error(2).into()),
        Err(e) => Err(Error::Expired(e.to_string())),
    }
}

/// `close(devtools, folder)`: the browser closed through DevTools, waited for up to 30 s, and what still runs in
/// the copy's folder ended.
pub fn close_copy(devtools: Option<u16>, folder: &Path) -> Result<()> {
    if let Some(port) = devtools {
        let tried = (|| -> Result<()> {
            let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
            let mut ws = WebSocket::of_target(&version, 30.0)?;
            let called = ws.call("Browser.close", Value::Null);
            ws.close();
            match called {
                Err(e) if !e.is_os() => Err(e),
                _ => Ok(()),
            }
        })();
        match tried {
            Err(e) if e.is_os() || matches!(e, Error::Value(_) | Error::Key(_)) => {}
            other => other?,
        }
    }
    let end = py::monotonic() + 30.0;
    while py::monotonic() < end && !browsers_in(folder)?.is_empty() {
        py::sleep(0.5);
    }
    for pid in browsers_in(folder)? {
        process::run(Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]), None)?;
    }
    Ok(())
}

/// `browser_args(copy, port, spki, proxy_port)`: github.com is the local server: mapped to it, or reached only
/// through the proxy (no direct route at all).
pub fn browser_args(copy: &Path, port: u16, spki: &str, proxy_port: Option<u16>) -> Vec<String> {
    let mut args = vec![
        copy.join("Thoron.exe").display().to_string(),
        "--headless=new".into(),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
    ];
    match proxy_port {
        Some(proxy) => args.extend([
            format!("--proxy-server=http://127.0.0.1:{proxy}"),
            "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_string(),
        ]),
        None => args.push(format!(
            "--host-resolver-rules=MAP github.com 127.0.0.1:{port}, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"
        )),
    }
    args.extend([
        format!("--ignore-certificate-errors-spki-list={spki}"),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
        "about:blank".into(),
    ]);
    args
}

/// The lines seen, as Python prints the list of (seconds, text).
pub fn seen_repr(seen: &[(f64, String)]) -> String {
    list(
        &seen
            .iter()
            .map(|(t, text)| tuple(&[py::float_repr(*t), thoron_common::python::repr(text)]))
            .collect::<Vec<_>>(),
    )
}

/// `watch(copy, port, spki, seconds, done, proxy_port)`: the copy started, the About page opened, and its update
/// line read every 0.3 s until `done(text)` or `seconds`; each new text with when it came.
pub fn watch(
    copy: &Path,
    port: u16,
    spki: &str,
    seconds: f64,
    done: &dyn Fn(&str) -> bool,
    proxy_port: Option<u16>,
) -> Result<Vec<(f64, String)>> {
    bench::spawn(&browser_args(copy, port, spki, proxy_port), false)?;
    let mut seen: Vec<(f64, String)> = Vec::new();
    let mut devtools = None;
    let looked = (|| -> Result<()> {
        let devtools_port = devtools_port(&copy.join("User Data"))?;
        devtools = Some(devtools_port);
        let target = open(devtools_port, "about:blank")?;
        let mut ws = WebSocket::of_target(&target, 30.0)?;
        let read = (|| -> Result<()> {
            let started = py::monotonic();
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            while py::monotonic() - started < seconds {
                let reply = ws.call(
                    "Runtime.evaluate",
                    json!({"expression": READ_STATUS, "returnByValue": true}),
                )?;
                let status = loads_or(
                    py::get_of(at(&reply, "result")?, "value")?.unwrap_or(&thoron_common::pyjson::NULL),
                    "{}",
                )?;
                // `status.get("text", "") if status.get("shown") else ""`; a text that is something else and true
                // reaches `pattern.search(text)`, Python's TypeError (a false one is no text)
                let text = if py::truthy_of(py::get_of(&status, "shown")?) {
                    py::get_of(&status, "text")?.cloned().unwrap_or_else(|| json!(""))
                } else {
                    json!("")
                };
                let text = if py::truthy(&text) {
                    py::text_for_re(&text)?
                } else {
                    String::new()
                };
                if !text.is_empty() && seen.last().is_none_or(|(_, last)| *last != text) {
                    seen.push((py::round(py::monotonic() - started, 1), text.clone()));
                }
                if !text.is_empty() && done(&text) {
                    break;
                }
                py::sleep(0.3);
            }
            Ok(())
        })();
        ws.close();
        read
    })();
    close_copy(devtools, copy)?;
    looked?;
    Ok(seen)
}

// --- the update modes (ROADMAP P3.26, P3.33) -----------------------------------------------------------------

/// Every element of the page, shadow roots included, as `all` (the start of the scripts below).
const FIND_ALL: &str = "const all = []; const walk = (root) => { for (const el of root.querySelectorAll('*')) \
                        { all.push(el); if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document);";

/// The About page's update mode switch set to `mode` as a person does (its change event): "set", or "no switch".
pub fn js_set_mode(mode: &str) -> String {
    format!(
        "(() => {{ {FIND_ALL} const s = all.find(el => el.id === 'thoronUpdateModeSelect'); \
         if (!s) return 'no switch'; s.value = {mode:?}; \
         s.dispatchEvent(new Event('change', {{bubbles: true}})); return 'set'; }})()"
    )
}

/// The switch's value, or "" when the page has none.
pub fn js_switch() -> String {
    format!(
        "(() => {{ {FIND_ALL} const s = all.find(el => el.id === 'thoronUpdateModeSelect'); \
         return s ? s.value : ''; }})()"
    )
}

/// The page's Check again button pressed: "pressed", or "hidden" when it is not shown.
pub fn js_press_check_again() -> String {
    format!(
        "(() => {{ {FIND_ALL} const b = all.find(el => el.id === 'checkAgain'); \
         if (!b || b.hidden || b.getBoundingClientRect().width === 0) return 'hidden'; \
         b.click(); return 'pressed'; }})()"
    )
}

/// The settings page shown on another section and back on About, in the same page (its own router), as a
/// person moves through the settings.
pub const JS_AWAY: &str = "(() => { history.pushState({}, '', '/appearance'); \
                           dispatchEvent(new PopStateEvent('popstate')); return 'away'; })()";
pub const JS_BACK: &str = "(() => { history.back(); return 'back'; })()";

/// The words each mode's line says.
pub const TELL_ONLY: &str = "updates are set to tell you only, so it isn't installed";
pub const OFF_NOT_LOOKED: &str = "updates are off, so thoron didn't look";
pub const OFF_TOLD: &str = "updates are off, so it isn't installed";
pub const CRITICAL: &str = "important security update. thoron 0.1.2";
/// The app menu's item of a release not installed (P3.33).
pub const MENU_ITEM: &str = "Thoron 0.1.2 is available";
/// The app menu button's short label for that release (P3.33).
pub const MENU_LABEL: &str = "Update";
/// How often the scheduled case reads the app menu before it says it found none.
pub const MENU_TRIES: u32 = 4;

/// Whether a button is the app menu's: its own name, or the short label of a badge on it (Chromium's
/// IDS_APP_MENU_BUTTON_ERROR, IDS_APP_MENU_BUTTON_ACTION_REQUIRED for a global error of low severity, such as an
/// extension added from outside, and IDS_APP_MENU_BUTTON_UPDATE for Thoron's release badge).
pub fn is_app_menu_button(name: &str) -> bool {
    name.contains("ustomize") || ["Error", "Action required", "Action Required", "Update"].contains(&name)
}

/// The ids of the processes running a program inside `folder`, or why they could not be listed (where
/// [`browsers_in`] gives none).
pub fn browsers_listed(folder: &Path) -> std::result::Result<Vec<u64>, String> {
    match win32_process::list(None) {
        Ok(found) => Ok(found
            .iter()
            .filter(|p| runs_inside(p.executable_path.as_deref(), folder))
            .map(|p| u64::from(p.process_id))
            .collect()),
        Err(e) => Err(e.to_string()),
    }
}
/// The words of a release a copy installs by itself once its turn comes, with a share of 1 (ROADMAP P3.29).
pub const TAKE_UP: &str = "it installs by itself within 48 hours";
/// The words of a copy newer than the release on offer, as a copy on a halted release is (P3.29).
pub const HALTED: &str = "this version of thoron is newer than the release thoron offers now";
/// The words of a look whose update address is blocked.
pub const BLOCKED: &str = "couldn't check for updates";
/// The line under the status (P3.32): the date of the last verified look, and the notice once that is overdue.
pub const NOTE_VERIFIED: &str = "update information last verified on ";
pub const NOTE_OVERDUE: &str = "hasn't been able to verify its update information since ";

/// The line under the update status (ROADMAP P3.32): its text when it is shown, else "".
pub fn js_note() -> String {
    format!(
        "(() => {{ {FIND_ALL} const n = all.find(el => el.id === 'thoronUpdateNote'); \
         return n && !n.hidden ? n.textContent.trim() : ''; }})()"
    )
}

/// What a read of update.log finds that it must not hold (ROADMAP P3.32): a line that is not a UTC time, a code
/// and `name=value` pairs of codes and numbers, or a path, a name or an address. What it found is named, never
/// quoted, so the user's or the computer's name is not printed either.
pub fn log_problems(log: &str, copy: &Path) -> Vec<String> {
    let line = Regex::new(r"^[0-9]{8}T[0-9]{6}Z [a-z0-9_]+( [a-z0-9_]+=[a-z0-9_.]+)*$").expect("a valid pattern");
    let mut problems = Vec::new();
    if log.trim().is_empty() {
        problems.push("the log is empty".to_string());
    }
    let bad = log.lines().filter(|l| !line.is_match(l)).count();
    if bad > 0 {
        problems.push(format!("{bad} line(s) of the log are not codes and numbers"));
    }
    let lower = log.to_lowercase();
    let words: [(String, &str); 6] = [
        ("http".into(), "an address"),
        ("github".into(), "an address"),
        ("127.0.0".into(), "an address"),
        ("\\".into(), "a path"),
        ("/".into(), "a path"),
        (copy.display().to_string().to_lowercase(), "the copy's path"),
    ];
    for (word, what) in words {
        if !word.is_empty() && lower.contains(&word) {
            problems.push(format!("the log holds {what}"));
        }
    }
    // A name is looked for as a whole word of the log.
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    for (var, what) in [("USERNAME", "the user's name"), ("COMPUTERNAME", "the computer's name")] {
        if let Ok(value) = std::env::var(var) {
            let value = value.to_lowercase();
            if !value.is_empty() && tokens.contains(&value.as_str()) {
                problems.push(format!("the log holds {what}"));
            }
        }
    }
    problems
}

/// A script's value as text ("" for none).
fn evaluate(ws: &mut WebSocket, expression: &str) -> Result<String> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "returnByValue": true}),
    )?;
    Ok(py::get_of(at(&reply, "result")?, "value")?
        .map(py::str)
        .unwrap_or_default())
}

/// The About page's update line now: its text when it is shown, else "".
fn update_line(ws: &mut WebSocket) -> Result<String> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": READ_STATUS, "returnByValue": true}),
    )?;
    let status = loads_or(
        py::get_of(at(&reply, "result")?, "value")?.unwrap_or(&thoron_common::pyjson::NULL),
        "{}",
    )?;
    let text = if py::truthy_of(py::get_of(&status, "shown")?) {
        py::get_of(&status, "text")?.cloned().unwrap_or_else(|| json!(""))
    } else {
        json!("")
    };
    if py::truthy(&text) {
        py::text_for_re(&text)
    } else {
        Ok(String::new())
    }
}

/// The line read every 0.3 s until it matches `words` or `seconds` pass; each new text with when it came.
fn wait_line(ws: &mut WebSocket, words: &str, seconds: f64) -> Result<Vec<(f64, String)>> {
    let found = pattern(words);
    let started = py::monotonic();
    let mut seen: Vec<(f64, String)> = Vec::new();
    while py::monotonic() - started < seconds {
        let text = update_line(ws)?;
        if !text.is_empty() && seen.last().is_none_or(|(_, last)| *last != text) {
            seen.push((py::round(py::monotonic() - started, 1), text.clone()));
        }
        if found.is_match(&text) {
            break;
        }
        py::sleep(0.3);
    }
    Ok(seen)
}

/// Whether the last line seen says `words`.
fn ends_with_words(seen: &[(f64, String)], words: &str) -> bool {
    let found = pattern(words);
    seen.last().is_some_and(|(_, text)| found.is_match(text))
}

/// The copy's update mode file, as the switch and `thoron_update --mode` write it.
fn mode_file(copy: &Path) -> PathBuf {
    copy.join("Application").join("update-mode")
}

/// The first line of the copy's `current`: the version that starts.
fn current_of(copy: &Path) -> Result<String> {
    let file = copy.join("Application").join("current");
    if !file.is_file() {
        return Ok(String::new());
    }
    let text = files::read_text(&file)?;
    Ok(py::strip(text.split('\n').next().unwrap_or("")).to_string())
}

/// What one mode case needs of the run.
pub struct ModeRun<'a> {
    pub base: &'a Path,
    pub root: &'a Path,
    pub port: u16,
    pub spki: &'a str,
    pub proxy_port: Option<u16>,
    pub version: &'a str,
    pub newer: &'a str,
    pub package: &'a str,
}

/// A fresh copy in `mode` ("" leaves the file out: automatic), started (headless unless `window`; with the
/// browser's own looks only when `schedule`), with DevTools on its first tab; what `body` finds, then the copy
/// closed.
fn with_copy<T>(
    run: &ModeRun,
    name: &str,
    mode: &str,
    window: bool,
    schedule: bool,
    body: impl FnOnce(&Path, &mut WebSocket) -> Result<T>,
) -> Result<T> {
    with_prepared_copy(run, name, mode, window, schedule, false, |_| Ok(()), body)
}

/// As [`with_copy`], with `prepare` run on the copy before it starts, and, when `blocked`, github.com not reached
/// at all (its name does not resolve, as an update address blocked on the way).
#[allow(clippy::too_many_arguments)]
fn with_prepared_copy<T>(
    run: &ModeRun,
    name: &str,
    mode: &str,
    window: bool,
    schedule: bool,
    blocked: bool,
    prepare: impl FnOnce(&Path) -> Result<()>,
    body: impl FnOnce(&Path, &mut WebSocket) -> Result<T>,
) -> Result<T> {
    let copy = copy_portable(run.base, &run.root.join(name))?;
    if !mode.is_empty() {
        std::fs::write(mode_file(&copy), format!("{mode}\n"))?;
    }
    prepare(&copy)?;
    let mut args = browser_args(&copy, run.port, run.spki, run.proxy_port);
    if window {
        args.retain(|a| a != "--headless=new");
    }
    if schedule {
        args.retain(|a| a != "--disable-background-networking");
    }
    if blocked {
        args.retain(|a| !a.starts_with("--host-resolver-rules=") && !a.starts_with("--proxy-server="));
        args.insert(
            1,
            "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_string(),
        );
    }
    bench::spawn(&args, false)?;
    let mut devtools = None;
    let result = (|| -> Result<T> {
        let port = devtools_port(&copy.join("User Data"))?;
        devtools = Some(port);
        let target = open(port, "about:blank")?;
        let mut ws = WebSocket::of_target(&target, 30.0)?;
        let found = body(&copy, &mut ws);
        ws.close();
        found
    })();
    close_copy(devtools, &copy)?;
    result
}

/// The files asked for since `from`, and whether the package is among them.
fn asked_since(server: &Server, from: usize, package: &str) -> (Vec<String>, bool) {
    let requested = server.served().requested.clone();
    let since: Vec<String> = requested.into_iter().skip(from).collect();
    let downloaded = since.iter().any(|n| n == package);
    (since, downloaded)
}

/// The mode cases (ROADMAP P3.26, P3.33), then the staged take-up, a halted release and an overdue look (P3.29,
/// P3.32), on portable copies; the problems found. A newer release with its package is served throughout (a
/// critical one, and a halt naming an older release, for their own cases).
#[allow(clippy::too_many_arguments)]
pub fn mode_cases(
    run: &ModeRun,
    server: &Server,
    release: &(Vec<u8>, Vec<u8>),
    critical: &(Vec<u8>, Vec<u8>),
    halted: &(Vec<u8>, Vec<u8>),
    package_body: Body,
    schedule: bool,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let mut problems: Vec<String> = Vec::new();
    let serve = |manifest: &(Vec<u8>, Vec<u8>)| {
        let mut served = server.served();
        served.manifest_delay = 0.0;
        served.package_rate = 0;
        served.manifest_status = 0;
        served.files = HashMap::from([
            ("update.json".to_string(), Body::Bytes(manifest.0.clone())),
            ("update.json.sig".to_string(), Body::Bytes(manifest.1.clone())),
            (run.package.to_string(), package_body.clone()),
        ]);
        served.requested.len()
    };
    let stays = |copy: &Path, name: &str, problems: &mut Vec<String>| -> Result<String> {
        let current = current_of(copy)?;
        if current != run.version || copy.join("Application").join(run.newer).exists() {
            problems.push(format!(
                "{name}: the copy changed its version (current {}, the newer folder {})",
                thoron_common::python::repr(&current),
                if copy.join("Application").join(run.newer).exists() {
                    "made"
                } else {
                    "absent"
                }
            ));
        }
        Ok(current)
    };

    // tell me: opening the page looks and only says so
    let from = serve(release);
    let (seen, switch, current) = with_copy(run, "mode-notify", "notify", false, false, |copy, ws| {
        ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
        let seen = wait_line(ws, TELL_ONLY, 40.0)?;
        let switch = evaluate(ws, &js_switch())?;
        py::sleep(3.0);
        Ok((seen, switch, current_of(copy)?))
    })?;
    let (asked, downloaded) = asked_since(server, from, run.package);
    let _ = writeln!(
        out,
        "mode notify: {}; switch {switch:?}; asked for {}; current {current}",
        seen_repr(&seen),
        texts(&asked)
    );
    if !ends_with_words(&seen, TELL_ONLY) {
        problems.push(format!(
            "mode notify: the line never said it only tells ({})",
            seen_repr(&seen)
        ));
    }
    if switch != "notify" {
        problems.push(format!("mode notify: the switch shows {switch:?}, not \"notify\""));
    }
    if !asked.iter().any(|n| n == "update.json") || downloaded {
        problems.push(format!(
            "mode notify: a look that only tells asked for {}",
            texts(&asked)
        ));
    }
    if current != run.version {
        problems.push(format!(
            "mode notify: the copy's current version is {current}, not {}",
            run.version
        ));
    }

    // off: opening the page, and coming back to it, asks nothing; the button looks and only tells
    let from = serve(release);
    let (opened, after_moving, told, pressed, asked_opened, current) =
        with_copy(run, "mode-off", "off", false, false, |copy, ws| {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            let opened = wait_line(ws, OFF_NOT_LOOKED, 20.0)?;
            py::sleep(2.0);
            evaluate(ws, JS_AWAY)?;
            py::sleep(2.0);
            evaluate(ws, JS_BACK)?;
            py::sleep(3.0);
            let after_moving = update_line(ws)?;
            let asked_opened = asked_since(server, from, run.package).0;
            let pressed = evaluate(ws, &js_press_check_again())?;
            let told = wait_line(ws, OFF_TOLD, 40.0)?;
            py::sleep(3.0);
            Ok((opened, after_moving, told, pressed, asked_opened, current_of(copy)?))
        })?;
    let (asked, downloaded) = asked_since(server, from, run.package);
    let _ = writeln!(
        out,
        "mode off: opened {}; after another section and back {:?}; asked for {} before the button; button \
         {pressed}; then {}; asked for {} in all; current {current}",
        seen_repr(&opened),
        after_moving,
        texts(&asked_opened),
        seen_repr(&told),
        texts(&asked)
    );
    if !ends_with_words(&opened, OFF_NOT_LOOKED) {
        problems.push(format!(
            "mode off: opening the page did not say it did not look ({})",
            seen_repr(&opened)
        ));
    }
    if !asked_opened.is_empty() {
        problems.push(format!(
            "mode off: opening the page, or coming back to it, asked for {}",
            texts(&asked_opened)
        ));
    }
    if pressed != "pressed" || !ends_with_words(&told, OFF_TOLD) {
        problems.push(format!(
            "mode off: the button ({pressed}) did not look and tell ({})",
            seen_repr(&told)
        ));
    }
    if downloaded {
        problems.push(format!("mode off: the look asked for the package ({})", texts(&asked)));
    }
    if current != run.version {
        problems.push(format!(
            "mode off: the copy's current version is {current}, not {}",
            run.version
        ));
    }

    // a critical release stands out
    let from = serve(critical);
    let seen = with_copy(run, "mode-critical", "notify", false, false, |copy, ws| {
        ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
        let seen = wait_line(ws, CRITICAL, 40.0)?;
        stays(copy, "critical", &mut problems)?;
        Ok(seen)
    })?;
    let (asked, downloaded) = asked_since(server, from, run.package);
    let _ = writeln!(out, "critical: {}; asked for {}", seen_repr(&seen), texts(&asked));
    if !ends_with_words(&seen, CRITICAL) {
        problems.push(format!("critical: the line does not stand out ({})", seen_repr(&seen)));
    }
    if downloaded {
        problems.push("critical: tell me downloaded the package".into());
    }

    // the switch writes the file; automatic then installs at once
    let from = serve(release);
    let (steps, seen, current) = with_copy(run, "mode-switch", "notify", false, false, |copy, ws| {
        ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
        let mut steps: Vec<String> = Vec::new();
        let first = wait_line(ws, TELL_ONLY, 40.0)?;
        steps.push(format!("opened {}", seen_repr(&first)));
        for mode in ["off", "notify", "auto"] {
            let set = evaluate(ws, &js_set_mode(mode))?;
            py::sleep(1.5);
            let kept = std::fs::read_to_string(mode_file(copy)).unwrap_or_default();
            steps.push(format!("{mode}: {set}, file {kept:?}"));
            if kept != format!("{mode}\n") {
                problems.push(format!("switch: choosing {mode} left the file {kept:?}"));
            }
            // the line follows the mode at once: off replaces what tell me said, tell me says so again
            let words = match mode {
                "off" => Some(OFF_NOT_LOOKED),
                "notify" => Some(TELL_ONLY),
                _ => None,
            };
            if let Some(words) = words {
                let line = wait_line(ws, words, 20.0)?;
                steps.push(format!("{mode} line {}", seen_repr(&line)));
                if !ends_with_words(&line, words) {
                    problems.push(format!("switch: after {mode} the line is {}", seen_repr(&line)));
                }
            }
        }
        let seen = wait_line(ws, "relaunch", 180.0)?;
        // an update installed and waiting for its relaunch still offers it with updates off
        if ends_with_words(&seen, "relaunch") {
            let set = evaluate(ws, &js_set_mode("off"))?;
            py::sleep(1.5);
            let line = update_line(ws)?;
            steps.push(format!("off after the install: {set}, line {line:?}"));
            if !pattern("relaunch").is_match(&line) {
                problems.push(format!("switch: off after the install hides the relaunch ({line:?})"));
            }
        }
        Ok((steps, seen, current_of(copy)?))
    })?;
    let (asked, downloaded) = asked_since(server, from, run.package);
    let _ = writeln!(
        out,
        "switch: {}; after automatic {}; asked for {}; current {current}",
        steps.join("; "),
        seen_repr(&seen),
        texts(&asked)
    );
    if !downloaded || current != run.newer {
        problems.push(format!(
            "switch: automatic did not install ({}, current {current})",
            seen_repr(&seen)
        ));
    }

    // P3.29: automatic waits the copy's share of the staged take-up (1: the whole limit) and says so, and the
    // button, the person asking, installs at once; P3.32: the line under the status says when a look verified
    let from = serve(release);
    let (waited, note, (asked_waiting, downloaded_waiting), pressed, installed, current) = with_prepared_copy(
        run,
        "take-up",
        "",
        false,
        false,
        false,
        |copy| seed_take_up_share(copy, 1.0),
        |copy, ws| {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            let waited = wait_line(ws, TAKE_UP, 40.0)?;
            py::sleep(3.0);
            let note = evaluate(ws, &js_note())?;
            let asked_waiting = asked_since(server, from, run.package);
            let pressed = evaluate(ws, &js_press_check_again())?;
            let installed = wait_line(ws, "relaunch", 180.0)?;
            Ok((waited, note, asked_waiting, pressed, installed, current_of(copy)?))
        },
    )?;
    let _ = writeln!(
        out,
        "take-up: opened {}; note {note:?}; asked for {} while it waited; button {pressed}; then {}; current \
         {current}",
        seen_repr(&waited),
        texts(&asked_waiting),
        seen_repr(&installed)
    );
    if !ends_with_words(&waited, TAKE_UP) {
        problems.push(format!(
            "take-up: the line never said it waits ({})",
            seen_repr(&waited)
        ));
    }
    if !pattern(NOTE_VERIFIED).is_match(&note) {
        problems.push(format!("take-up: the line under the status is {note:?}"));
    }
    if downloaded_waiting {
        problems.push("take-up: the package was downloaded while the copy waited its turn".into());
    }
    if pressed != "pressed" || !ends_with_words(&installed, "relaunch") || current != run.newer {
        problems.push(format!(
            "take-up: the button ({pressed}) did not install at once ({}, current {current})",
            seen_repr(&installed)
        ));
    }

    // P3.29: a copy on a halted release (the signed manifest names an older one) says it is newer than the release
    // on offer, stays and downloads nothing; the look counts as a verified one (P3.32)
    let from = serve(halted);
    let (seen, note, log, current) = with_copy(run, "halted", "", false, false, |copy, ws| {
        ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
        let seen = wait_line(ws, HALTED, 40.0)?;
        py::sleep(3.0);
        let note = evaluate(ws, &js_note())?;
        let log =
            std::fs::read_to_string(copy.join("Application").join("Update").join("update.log")).unwrap_or_default();
        Ok((seen, note, log, current_of(copy)?))
    })?;
    let (asked, downloaded) = asked_since(server, from, run.package);
    let _ = writeln!(
        out,
        "halted: {}; note {note:?}; asked for {}; current {current}; log {}",
        seen_repr(&seen),
        texts(&asked),
        texts(&log.lines().map(String::from).collect::<Vec<_>>())
    );
    if !ends_with_words(&seen, HALTED) {
        problems.push(format!(
            "halted: the line never said the version is newer than the one on offer ({})",
            seen_repr(&seen)
        ));
    }
    if !pattern(NOTE_VERIFIED).is_match(&note) {
        problems.push(format!(
            "halted: the look did not count as verified (the line under it is {note:?})"
        ));
    }
    if !log.contains(" manifest_verified ") || !log.contains(" reason=downgrade ") {
        problems.push("halted: the log does not name the verified manifest and the downgrade".into());
    }
    if downloaded || current != run.version {
        problems.push(format!(
            "halted: the copy downloaded or changed ({}, current {current})",
            texts(&asked)
        ));
    }

    // P3.32: no look verified a manifest for 20 days and the update address is blocked: the line says the look
    // failed, the line under it gives the notice, also with updates off (the record as the copy keeps it), and the
    // log names the failure and holds no path, name or address
    let found = with_prepared_copy(
        run,
        "overdue",
        "",
        false,
        false,
        true,
        |copy| back_date_last_verified(copy, 20),
        |copy, ws| {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            let seen = wait_line(ws, BLOCKED, 60.0)?;
            py::sleep(3.0);
            let note = evaluate(ws, &js_note())?;
            let set = evaluate(ws, &js_set_mode("off"))?;
            let off = wait_line(ws, OFF_NOT_LOOKED, 20.0)?;
            py::sleep(3.0);
            let off_note = evaluate(ws, &js_note())?;
            let log =
                std::fs::read_to_string(copy.join("Application").join("Update").join("update.log")).unwrap_or_default();
            Ok((seen, note, set, off, off_note, log, copy.to_path_buf()))
        },
    )?;
    let (seen, note, set, off, off_note, log, copy) = found;
    let _ = writeln!(
        out,
        "overdue: {}; note {note:?}; off {set}: {}; note {off_note:?}; log {}",
        seen_repr(&seen),
        seen_repr(&off),
        texts(&log.lines().map(String::from).collect::<Vec<_>>())
    );
    if !ends_with_words(&seen, BLOCKED) {
        problems.push(format!(
            "overdue: the look did not fail as blocked ({})",
            seen_repr(&seen)
        ));
    }
    if !pattern(NOTE_OVERDUE).is_match(&note) {
        problems.push(format!("overdue: no notice under the status ({note:?})"));
    }
    if !ends_with_words(&off, OFF_NOT_LOOKED) || !pattern(NOTE_OVERDUE).is_match(&off_note) {
        problems.push(format!(
            "overdue: with updates off the page lost the notice ({}, {off_note:?})",
            seen_repr(&off)
        ));
    }
    if !log.contains(" failed reason=network_error_105 ") {
        problems.push("overdue: the log does not name the failure (network_error_105)".into());
    }
    for found in log_problems(&log, &copy) {
        problems.push(format!("overdue: {found}"));
    }

    // P3.32: a copy started with updates off and a record 20 days old looks at nothing in that run; the About page
    // still gives the notice under its line, from the record
    let from = serve(release);
    let (seen, note) = with_prepared_copy(
        run,
        "off-overdue",
        "off",
        false,
        false,
        false,
        |copy| back_date_last_verified(copy, 20),
        |_copy, ws| {
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            let seen = wait_line(ws, OFF_NOT_LOOKED, 20.0)?;
            py::sleep(3.0);
            Ok((seen, evaluate(ws, &js_note())?))
        },
    )?;
    let (asked, _) = asked_since(server, from, run.package);
    let _ = writeln!(
        out,
        "off-overdue: {}; note {note:?}; asked for {}",
        seen_repr(&seen),
        texts(&asked)
    );
    if !ends_with_words(&seen, OFF_NOT_LOOKED) {
        problems.push(format!(
            "off-overdue: the page did not say updates are off ({})",
            seen_repr(&seen)
        ));
    }
    if !pattern(NOTE_OVERDUE).is_match(&note) {
        problems.push(format!(
            "off-overdue: no notice under the status after a start in off ({note:?})"
        ));
    }
    if !asked.is_empty() {
        problems.push(format!(
            "off-overdue: the copy asked for {} with updates off",
            texts(&asked)
        ));
    }

    if schedule {
        // tell me looks on the browser's own schedule (10 minutes after the start) and only tells: the app menu's
        // badge and item, in a window, with the About page never opened
        let from = serve(release);
        let found = with_copy(run, "mode-schedule", "notify", true, true, |copy, _ws| {
            let log = copy.join("Application").join("Update").join("update.log");
            let started = py::monotonic();
            let mut text = String::new();
            while py::monotonic() - started < 13.0 * 60.0 {
                text = std::fs::read_to_string(&log).unwrap_or_default();
                if text.contains("update_available") {
                    break;
                }
                py::sleep(5.0);
            }
            let minutes = py::round((py::monotonic() - started) / 60.0, 1);
            // the app menu, read up to four times; what was found and every error on the way are said, not
            // taken for an empty menu
            let mut menu: Vec<String> = Vec::new();
            let mut pressed_on = Vec::new();
            let mut notes: Vec<String> = Vec::new();
            for attempt in 1..=MENU_TRIES {
                match browsers_listed(copy) {
                    Err(e) => notes.push(format!("try {attempt}: the browser's processes were not listed ({e})")),
                    Ok(pids) => {
                        let count = pids.len();
                        for pid in pids {
                            let Ok(pid32) = u32::try_from(pid) else { continue };
                            if let Some(found) = app_menu(pid32, &mut pressed_on, &mut notes) {
                                menu = found;
                                break;
                            }
                        }
                        if menu.is_empty() {
                            notes.push(format!("try {attempt}: {count} browser process(es), no app menu read"));
                        }
                    }
                }
                if !menu.is_empty() || attempt == MENU_TRIES {
                    break;
                }
                py::sleep(5.0);
            }
            // a button pressed on several tries is named once
            pressed_on.dedup();
            let lines: Vec<String> = text
                .lines()
                .filter(|l| l.contains("look_started") || l.contains("update_available") || l.contains("installed"))
                .map(String::from)
                .collect();
            Ok((
                minutes,
                lines,
                (pressed_on, notes),
                menu,
                current_of(copy)?,
                copy.join("Application").join(run.newer).exists(),
            ))
        })?;
        let (minutes, lines, (pressed_on, notes), menu, current, newer_made) = found;
        let (asked, downloaded) = asked_since(server, from, run.package);
        let _ = writeln!(
            out,
            "schedule: after {minutes} min the log says {}; asked for {}; menu button {}; menu items {}; current \
             {current}; menu read {}",
            texts(&lines),
            texts(&asked),
            texts(&pressed_on),
            texts(&menu),
            texts(&notes)
        );
        if !lines.iter().any(|l| l.contains("update_available")) {
            problems.push("schedule: tell me did not look on its own".into());
        }
        if downloaded || current != run.version || newer_made {
            problems.push("schedule: tell me installed or downloaded".into());
        }
        // the badge's short label says "Update", not "Error" (browser_app_menu_button.cc)
        if !pressed_on.iter().any(|b| b == MENU_LABEL) {
            problems.push(format!(
                "schedule: the app menu button is not {MENU_LABEL:?} ({})",
                texts(&pressed_on)
            ));
        }
        if !menu.iter().any(|m| m == MENU_ITEM) {
            problems.push(format!(
                "schedule: the app menu has no {MENU_ITEM:?} ({})",
                texts(&menu)
            ));
        }
    }
    Ok(problems)
}

/// `made.stdout[-300:]`: the last 300 characters.
fn last300(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars[chars.len().saturating_sub(300)..].iter().collect()
}

/// The portable package made with thoron-release's `portable build`: None, or the refusal as the check words it.
fn build_portable(chrome_bin: &Path, launcher: &Path, updater: &Path, dist: &Path) -> Option<String> {
    let argv: Vec<String> = [
        "build",
        "--chrome-bin",
        &chrome_bin.display().to_string(),
        "--launcher",
        &launcher.display().to_string(),
        "--updater",
        &updater.display().to_string(),
        "--dist",
        &dist.display().to_string(),
        "--variant",
        VARIANT,
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = thoron_release::portable::main(&argv, &mut out, &mut err);
    if code == 0 {
        return None;
    }
    let text = |bytes: &[u8]| files::universal_newlines(&String::from_utf8_lossy(bytes));
    Some(format!(
        "the portable package could not be made: {} {}",
        last300(&text(&out)),
        last300(&text(&err))
    ))
}

/// The first folder of `chrome_bin` named as a version (`next(...)`).
fn version_of(chrome_bin: &Path) -> Result<String> {
    let folder = Regex::new(r"^\d+(\.\d+){3}$").expect("a valid pattern");
    for entry in std::fs::read_dir(chrome_bin)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().is_dir() && folder.is_match(&name) {
            return Ok(name);
        }
    }
    Err(Error::Value(format!(
        "StopIteration: no version folder in {}",
        chrome_bin.display()
    )))
}

/// The first `*-portable.zip` of `dist`.
fn portable_zip(dist: &Path) -> Result<PathBuf> {
    for entry in std::fs::read_dir(dist)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with("-portable.zip") {
            return Ok(entry.path());
        }
    }
    Err(Error::Value(format!(
        "StopIteration: no portable package in {}",
        dist.display()
    )))
}

/// `{VARIANT or another: {kind: {"full": entry}}}`.
fn packages(variant: &str, kind: &str, entry: Value) -> Value {
    json!({variant: {kind: {"full": entry}}})
}

/// `run(chrome_bin, launcher, updater, work, key, through_proxy)`: every case; the problems found.
#[allow(clippy::too_many_arguments)]
pub fn run(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    key: &[u8; 32],
    through_proxy: bool,
    modes: Modes,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let other = if *key == test_key() { other_key() } else { test_key() };
    std::fs::create_dir_all(work)?;
    let root = files::mkdtemp("about-states-", work)?;
    let version = version_of(chrome_bin)?;
    let (newer, newest) = (bump(&version, 1)?, bump(&version, 2)?);
    let dist = root.join("dist");
    if let Some(refused) = build_portable(chrome_bin, launcher, updater, &dist) {
        return Ok(vec![refused]);
    }
    let base = dist.join("ThoronPortable");
    let package = portable_zip(&dist)?;
    let newer_package = renamed_package(
        &package,
        &version,
        &newer,
        &root.join(format!("thoron-{newer}-{VARIANT}-portable.zip")),
    )?;
    let made = certificate(&root)?;
    let spki = made.spki.clone();
    let mut problems: Vec<String> = Vec::new();
    let mut server = Server::start(&made.certificate)?;
    let mut proxy = if through_proxy {
        Some(ConnectProxy::start(server.port)?)
    } else {
        None
    };
    let proxy_port = proxy.as_ref().map(|p| p.port);
    let file_name = |path: &Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };

    // `status`: the manifest's server error in place of the file (0: none).
    let mut case_run =
        |name: &str, manifest: Option<(Vec<u8>, Vec<u8>)>, status: u16, words: &str, seconds: f64| -> Result<()> {
            {
                let mut served = server.served();
                served.files = HashMap::new();
                served.manifest_status = status;
                if let Some((raw, sig)) = manifest {
                    served.files.insert("update.json".into(), Body::Bytes(raw));
                    served.files.insert("update.json.sig".into(), Body::Bytes(sig));
                }
            }
            let copy = copy_portable(&base, &root.join(name.replace(' ', "-")))?;
            let found = pattern(words);
            let seen = watch(
                &copy,
                server.port,
                &spki,
                seconds,
                &|text| found.is_match(text),
                proxy_port,
            )?;
            let _ = writeln!(out, "{name}: {}", seen_repr(&seen));
            if seen.last().is_none_or(|(_, text)| !found.is_match(text)) {
                problems.push(format!(
                    "{name}: the line never said {} (it said {})",
                    thoron_common::python::repr(words),
                    seen_repr(&seen)
                ));
            }
            for (_, text) in &seen {
                if text.contains("Chromium") {
                    problems.push(format!(
                        "{name}: the line names Chromium: {}",
                        thoron_common::python::repr(text)
                    ));
                }
            }
            Ok(())
        };

    if modes.only {
        drop(case_run);
        let problems = run_modes(
            &base,
            &root,
            &server,
            &spki,
            proxy_port,
            &version,
            &newer,
            &newer_package,
            key,
            modes,
            out,
        )?;
        if let Some(proxy) = proxy.as_mut() {
            proxy.shutdown();
        }
        server.shutdown();
        if problems.is_empty() {
            files::rmtree(&root);
        }
        return Ok(problems);
    }

    let avx2 = packages(VARIANT, "portable", entry(&package, &format!("v{THORON_VERSION}"))?);
    case_run(
        "up to date",
        Some(signed(&version, &avx2, None, key, THORON_VERSION)?),
        0,
        case("up to date"),
        40.0,
    )?;
    // no manifest yet (404) on a copy that never accepted one: nothing is newer
    case_run("no release", None, 0, case("no release"), 40.0)?;
    case_run("error", None, 503, case("error"), 40.0)?;
    case_run(
        "cannot verify",
        Some(signed(&version, &avx2, None, &other, THORON_VERSION)?),
        0,
        case("cannot verify"),
        40.0,
    )?;
    let sse4 = packages("win-x64-sse4", "portable", entry(&newer_package, "v0.1.2")?);
    case_run(
        "no package",
        Some(signed(&newer, &sse4, Some(&version), key, "0.1.2")?),
        0,
        case("no package"),
        40.0,
    )?;
    let installer_only = packages(VARIANT, "installed", entry(&newer_package, "v0.1.3")?);
    case_run(
        "needs installer",
        Some(signed(&newest, &installer_only, Some(&newer), key, "0.1.3")?),
        0,
        case("needs installer"),
        40.0,
    )?;

    // the update: the manifest after 3 s ("checking"), the package at about 40 MB a second ("updating")
    let newer_entry = packages(VARIANT, "portable", entry(&newer_package, "v0.1.2")?);
    let (raw, sig) = signed(&newer, &newer_entry, Some(&version), key, "0.1.2")?;
    {
        let mut served = server.served();
        served.manifest_delay = 3.0;
        served.package_rate = 40 * 1024 * 1024;
        served.files = HashMap::from([
            ("update.json".to_string(), Body::Bytes(raw)),
            ("update.json.sig".to_string(), Body::Bytes(sig)),
            (file_name(&newer_package), Body::File(newer_package.clone())),
        ]);
    }
    let copy = copy_portable(&base, &root.join("update"))?;
    let seen = watch(
        &copy,
        server.port,
        &spki,
        180.0,
        &|text| relaunch().is_match(text),
        proxy_port,
    )?;
    let _ = writeln!(out, "update: {}", seen_repr(&seen));
    let lines: Vec<String> = seen.iter().map(|(_, t)| t.clone()).collect();
    let percents: Vec<i64> = lines
        .iter()
        .filter_map(|t| updating().captures(t))
        .filter_map(|m| py::int(&m[1]))
        .collect();
    if !lines.iter().any(|t| checking().is_match(t)) {
        problems.push(format!("update: the line never said 'checking' ({})", texts(&lines)));
    }
    if percents.iter().max().is_none_or(|top| *top == 0) {
        problems.push(format!(
            "update: the line never showed the download's percentage ({})",
            texts(&lines)
        ));
    }
    if lines.last().is_none_or(|t| !relaunch().is_match(t)) {
        problems.push(format!(
            "update: the line never asked for a relaunch ({})",
            texts(&lines)
        ));
    }
    let mut named: Vec<&String> = lines.iter().filter(|t| t.contains("Chromium")).collect();
    named.sort();
    named.dedup();
    if let Some(first) = named.first() {
        problems.push(format!(
            "update: {} line(s) name Chromium, the first {}",
            named.len(),
            thoron_common::python::repr(first)
        ));
    }
    // `current` names the version that starts, then the one before it (for going back)
    let current_file = copy.join("Application").join("current");
    let current = if current_file.is_file() {
        let text = files::read_text(&current_file)?;
        py::strip(text.split('\n').next().unwrap_or("")).to_string()
    } else {
        String::new()
    };
    if current != newer || !copy.join("Application").join(&newer).is_dir() {
        problems.push(format!(
            "update: the copy's current version is {}, not {newer}",
            thoron_common::python::repr(&current)
        ));
    }
    let _ = writeln!(
        out,
        "update: percentages shown {}; the copy's current version: {current}",
        list(&percents.iter().map(|p| p.to_string()).collect::<Vec<_>>())
    );
    if let Some(proxy) = &proxy {
        let tunnels = proxy.tunnels();
        let mut others: Vec<&String> = tunnels.iter().filter(|t| *t != "github.com:443").collect();
        others.sort();
        others.dedup();
        let to_github = tunnels.iter().filter(|t| *t == "github.com:443").count();
        let refused = if others.is_empty() {
            String::new()
        } else {
            format!("; refused {}", texts(&others))
        };
        let _ = writeln!(out, "proxy: {to_github} tunnel(s) to github.com{refused}");
        if to_github == 0 {
            problems.push("proxy: the browser never asked it for github.com".into());
        }
    }
    problems.extend(run_modes(
        &base,
        &root,
        &server,
        &spki,
        proxy_port,
        &version,
        &newer,
        &newer_package,
        key,
        modes,
        out,
    )?);
    if let Some(proxy) = proxy.as_mut() {
        proxy.shutdown();
    }
    server.shutdown();
    if problems.is_empty() {
        files::rmtree(&root);
    }
    Ok(problems)
}

/// Which of the mode cases run (ROADMAP P3.26, P3.33).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    /// Only the mode cases, not the line's other states.
    pub only: bool,
    /// Also the look on the browser's schedule and the app menu's badge: about 11 minutes, in a window.
    pub schedule: bool,
}

/// The manifests of the mode cases (a newer release with its portable package, and the same release marked
/// critical), then the cases.
#[allow(clippy::too_many_arguments)]
fn run_modes(
    base: &Path,
    root: &Path,
    server: &Server,
    spki: &str,
    proxy_port: Option<u16>,
    version: &str,
    newer: &str,
    newer_package: &Path,
    key: &[u8; 32],
    modes: Modes,
    out: &mut dyn Write,
) -> Result<Vec<String>> {
    let newer_entry = packages(VARIANT, "portable", entry(newer_package, "v0.1.2")?);
    let release = signed(newer, &newer_entry, Some(version), key, "0.1.2")?;
    let critical = thoron_qa::about_updater_states_check::signed_release(
        newer,
        newer_entry.clone(),
        Some(version),
        key,
        "0.1.2",
        true,
    )?;
    // P3.29: a halt as `thoron-update-manifest halt` signs it: the last good release, older than the copy's
    let older = bump(version, -1)?;
    let halted = signed(&older, &newer_entry, Some(&older), key, "0.1.0")?;
    let package = newer_package
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let run = ModeRun {
        base,
        root,
        port: server.port,
        spki,
        proxy_port,
        version,
        newer,
        package: &package,
    };
    mode_cases(
        &run,
        server,
        &release,
        &critical,
        &halted,
        Body::File(newer_package.to_path_buf()),
        modes.schedule,
        out,
    )
}

/// The command line of the check, as read.
pub struct Args {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub updater: PathBuf,
    pub work: PathBuf,
    pub through_proxy: bool,
    pub manifest_key: Option<PathBuf>,
    pub modes: Modes,
}

/// What the tests change: whether this is Windows, and the run itself.
pub struct Hooks<'a> {
    pub windows: bool,
    #[allow(clippy::type_complexity)]
    pub run: &'a dyn Fn(&Args, &[u8; 32], &mut dyn Write) -> Result<Vec<String>>,
}

/// The Python class name of an error reading the key file (`type(exc).__name__`).
fn key_error_name(path: &Path) -> Option<&'static str> {
    match std::fs::read(path) {
        Ok(_) => None,
        Err(e) => Some(match e.kind() {
            std::io::ErrorKind::NotFound => "FileNotFoundError",
            std::io::ErrorKind::PermissionDenied => "PermissionError",
            _ if cfg!(unix) && e.raw_os_error() == Some(21) => "IsADirectoryError",
            _ => "OSError",
        }),
    }
}

/// The key to sign with: the test key, or the one in `--manifest-key`; Err: why it could not be read.
pub fn signing_key(manifest_key: Option<&Path>) -> std::result::Result<[u8; 32], &'static str> {
    let Some(path) = manifest_key else {
        return Ok(test_key());
    };
    if let Some(name) = key_error_name(path) {
        return Err(name);
    }
    mf::read_private_key(path).map_err(|e| match e {
        mf::Error::Os(_) => "OSError",
        _ => "ValueError",
    })
}

/// `main()` after the command line, with `hooks`.
pub fn main_with(hooks: &Hooks, a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if !hooks.windows {
        let _ = writeln!(out, "ABOUT UPDATER STATES CHECK: not on Windows, nothing to check");
        return 0;
    }
    let key = match signing_key(a.manifest_key.as_deref()) {
        Ok(key) => key,
        Err(name) => {
            let _ = writeln!(out, "ABOUT UPDATER STATES CHECK: the key could not be read ({name})");
            return 1;
        }
    };
    let problems = match (hooks.run)(a, &key, out) {
        Ok(problems) => problems,
        Err(e) => return ended(err, &e),
    };
    for problem in &problems {
        let _ = writeln!(out, "FAIL  {problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "ABOUT UPDATER STATES CHECK: PASSED");
        0
    } else {
        let _ = writeln!(
            out,
            "ABOUT UPDATER STATES CHECK: FAILED ({} problem(s))",
            problems.len()
        );
        1
    }
}

/// The run of [`main`]: every path resolved.
pub fn run_args(a: &Args, key: &[u8; 32], out: &mut dyn Write) -> Result<Vec<String>> {
    let resolve = thoron_common::paths::resolve;
    run(
        &resolve(&a.chrome_bin),
        &resolve(&a.launcher),
        &resolve(&a.updater),
        &resolve(&a.work),
        key,
        a.through_proxy,
        a.modes,
        out,
    )
}

/// `main()` after the command line.
pub fn main(a: &Args, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    main_with(
        &Hooks {
            windows: cfg!(windows),
            run: &run_args,
        },
        a,
        out,
        err,
    )
}

/// Opens the app menu of one browser process, by its button ("Customize and control Thoron", or the badge's short
/// label), and reads its items; `None` when this process shows no such button or the menu stays closed.
#[cfg(windows)]
fn app_menu(pid32: u32, pressed_on: &mut Vec<String>, notes: &mut Vec<String>) -> Option<Vec<String>> {
    let buttons = match thoron_qa::win::buttons(pid32) {
        Ok(buttons) => buttons,
        Err(e) => {
            notes.push(format!("process {pid32}: its buttons were not read ({e})"));
            return None;
        }
    };
    // the app menu's button: "Customize and control Thoron", or the short label of a badge on it
    let Some(button) = buttons.iter().find(|b| is_app_menu_button(&b.name)) else {
        if !buttons.is_empty() {
            notes.push(format!(
                "process {pid32}: none of {}",
                texts(&buttons.iter().map(|b| b.name.clone()).collect::<Vec<_>>())
            ));
        }
        return None;
    };
    pressed_on.push(button.name.clone());
    // a click on the button's middle, as a person gives it (UI Automation's Invoke opens no menu
    // that can be read); the press by UI Automation only when the click showed nothing
    if let Some(&window) = thoron_qa::win::browser_windows(pid32).first() {
        let (x, y) = ((button.x + button.w / 2) as i32, (button.y + button.h / 2) as i32);
        thoron_qa::win::click(window, x, y);
        match thoron_qa::win::menu_items(pid32) {
            Ok(menu) if !menu.is_empty() => {
                thoron_qa::win::click(window, x, y);
                return Some(menu);
            }
            Ok(_) => notes.push(format!("process {pid32}: a click on {:?} showed no menu", button.name)),
            Err(e) => notes.push(format!("process {pid32}: the menu was not read after a click ({e})")),
        }
    } else {
        notes.push(format!("process {pid32}: no browser window to click"));
    }
    match thoron_qa::win::press_button(pid32, &button.name, 4) {
        Ok(true) => {
            let menu = match thoron_qa::win::menu_items(pid32) {
                Ok(menu) => menu,
                Err(e) => {
                    notes.push(format!("process {pid32}: the menu was not read after a press ({e})"));
                    Vec::new()
                }
            };
            let _ = thoron_qa::win::press_button(pid32, &button.name, 2);
            (!menu.is_empty()).then_some(menu)
        }
        Ok(false) => {
            notes.push(format!("process {pid32}: {:?} was not pressed", button.name));
            None
        }
        Err(e) => {
            notes.push(format!("process {pid32}: {:?} was not pressed ({e})", button.name));
            None
        }
    }
}

/// The app menu is read by UI Automation, which only Windows has.
#[cfg(not(windows))]
fn app_menu(_pid32: u32, _pressed_on: &mut Vec<String>, _notes: &mut Vec<String>) -> Option<Vec<String>> {
    None
}
