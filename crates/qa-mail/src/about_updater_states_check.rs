// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/about_updater_states_check.py: every state of the About page's update line, in a running Thoron
//! (ROADMAP P3.9, P3.20, P4.3). Windows only. The whole text is [`crate::texts::ABOUT_UPDATER_STATES_DOC`].
//!
//! The portable package is made by thoron-release's `portable build`; github.com is a local HTTPS server (Windows'
//! TLS, a certificate made for the run) that may be reached only through a local CONNECT proxy; the manifests are
//! signed with thoron-update-manifest. What other checks share of it (the test key, the lines looked for, a
//! package's entry, `signed`, `certificate`) is in thoron-qa.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};
use thoron_common::{sha256, tls};
use thoron_qa::about_updater_check::READ_STATUS;
use thoron_qa::about_updater_states_check::{
    bump, certificate, checking, entry, relaunch, signed, test_key, updating, GH_REPO, THORON_VERSION, VARIANT,
};
use thoron_qa::adblock_site_switch_check::{devtools_port, open};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::mail_imap_check::loads_or;
use thoron_qa::{bench, files, http, process, py};
use thoron_release::zip;
use thoron_update_manifest as mf;

use crate::common::{at, ended, get, get_none, list, texts, tuple};

/// The other published test key: a manifest signed with it cannot be verified.
pub fn other_key() -> [u8; 32] {
    sha256::digest(b"thoron-update test vectors: another key for tests only")
}

/// Where the updater asks for the manifest.
pub fn manifest_path() -> String {
    format!("/{GH_REPO}/releases/latest/download/update.json")
}

/// The words of each case's line (any case; Python's re.I also takes the two Turkish i's for "i").
pub const CASES: [(&str, &str); 5] = [
    ("up to date", "up to date"),
    ("error", "could not update: the update manifest could not be fetched"),
    ("cannot verify", "cannot verify updates"),
    ("no package", "is out, but not yet for this kind of computer"),
    ("needs installer", "needs its own installer"),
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
}

/// github.com on 127.0.0.1, over HTTPS: the manifest and its signature of the case, and the packages by name;
/// stopped when dropped.
pub struct Server {
    server: http::Server,
    pub port: u16,
    served: Arc<Mutex<Served>>,
}

/// A request's method, path, version and headers.
type Request = (String, String, String, Vec<(String, String)>);

/// A request's line and headers, read; None when the connection ended.
fn read_request(reader: &mut impl BufRead) -> Option<Request> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let request_line = line.trim_end_matches(['\r', '\n']).to_string();
    let words: Vec<&str> = request_line.split_whitespace().collect();
    let (method, path, version) = match words.as_slice() {
        [m, p, v] if v.starts_with("HTTP/") => (m.to_string(), p.to_string(), v.to_string()),
        [m, p] if *m == "GET" => (m.to_string(), p.to_string(), "HTTP/0.9".to_string()),
        _ => return None,
    };
    let mut headers = Vec::new();
    loop {
        line.clear();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let text = line.trim_end_matches(['\r', '\n']);
        if text.is_empty() {
            break;
        }
        if let Some((k, v)) = text.split_once(':') {
            headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    Some((method, path, version, headers))
}

/// The status line and the headers `send_response` starts an answer with.
fn head(status: u16, headers: &[(&str, String)]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} {}\r\n", http::reason(status));
    out.push_str("Server: BaseHTTP/0.6 thoron-qa\r\n");
    out.push_str(&format!("Date: {}\r\n", http::http_date(std::time::SystemTime::now())));
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.into_bytes()
}

/// One request answered: 404 for what is not a release's file; the manifest after its delay; a package at its
/// rate. False when the connection broke.
fn answer(stream: &mut dyn Write, path: &str, served: &Mutex<Served>) -> bool {
    let name = path.rsplit('/').next().unwrap_or("").to_string();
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
        return stream
            .write_all(&head(404, &[("Content-Length", "0".into())]))
            .and_then(|_| stream.flush())
            .is_ok();
    };
    if name == "update.json" && delay != 0.0 {
        py::sleep(delay);
    }
    let size = match &body {
        Body::Bytes(bytes) => bytes.len() as u64,
        Body::File(path) => match std::fs::metadata(path) {
            Ok(meta) => meta.len(),
            Err(_) => return false,
        },
    };
    let headers = [
        ("Content-Type", "application/octet-stream".to_string()),
        ("Content-Length", size.to_string()),
        ("Cache-Control", "no-store".to_string()),
    ];
    if stream.write_all(&head(200, &headers)).is_err() {
        return false;
    }
    let sent = match body {
        Body::Bytes(bytes) => stream.write_all(&bytes),
        Body::File(path) => (|| -> std::io::Result<()> {
            let mut file = std::fs::File::open(path)?;
            let mut block = vec![0u8; 1 << 20];
            loop {
                let n = file.read(&mut block)?;
                if n == 0 {
                    return Ok(());
                }
                stream.write_all(&block[..n])?;
                if rate != 0 {
                    py::sleep(n as f64 / rate as f64);
                }
            }
        })(),
    };
    sent.and_then(|_| stream.flush()).is_ok()
}

/// Whether a request's version is HTTP/1.1 or later.
fn at_least_1_1(version: &str) -> bool {
    version
        .strip_prefix("HTTP/")
        .and_then(|v| v.split_once('.'))
        .and_then(|(major, minor)| Some((major.parse::<u32>().ok()?, minor.parse::<u32>().ok()?)))
        .is_some_and(|v| v >= (1, 1))
}

/// What `send_error(501)` answers a method the handler has no `do_<METHOD>` for.
fn unsupported(method: &str) -> Vec<u8> {
    let message = format!("Unsupported method ({})", thoron_common::python::repr(method));
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let body = format!(
        "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
         <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
         <p>Error code: 501</p>\n        <p>Message: {}.</p>\n        <p>Error code explanation: 501 - {}.</p>\n    \
         </body>\n</html>\n",
        escape(&message),
        escape(http::explanation(501))
    );
    let mut out = format!("HTTP/1.1 501 {message}\r\n").into_bytes();
    out.extend_from_slice(b"Server: BaseHTTP/0.6 thoron-qa\r\n");
    out.extend_from_slice(format!("Date: {}\r\n", http::http_date(std::time::SystemTime::now())).as_bytes());
    out.extend_from_slice(b"Connection: close\r\nContent-Type: text/html;charset=utf-8\r\n");
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes());
    out
}

/// One connection: the TLS handshake, then requests as `BaseHTTPRequestHandler` with HTTP/1.1 takes them.
fn serve(stream: TcpStream, server: &tls::Server, served: &Mutex<Served>) {
    let Ok(secure) = server.accept(stream) else { return };
    let mut reader = BufReader::new(secure);
    while let Some((method, path, version, headers)) = read_request(&mut reader) {
        let mut close = !at_least_1_1(&version);
        match headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("connection"))
            .map(|(_, v)| v.to_ascii_lowercase())
            .as_deref()
        {
            Some("close") => close = true,
            Some("keep-alive") => close = false,
            _ => {}
        }
        if method != "GET" {
            let _ = reader.get_mut().write_all(&unsupported(&method));
            let _ = reader.get_mut().flush();
            break;
        }
        if !answer(reader.get_mut(), &path, served) || close {
            break;
        }
    }
    let _ = reader.get_mut().get_ref().shutdown(Shutdown::Write);
}

impl Server {
    /// Serving from now on, on 127.0.0.1 and a free port, with `certificate`.
    pub fn start(certificate: &tls::Certificate) -> Result<Server> {
        let tls = tls::Server::new(certificate)?;
        let served: Arc<Mutex<Served>> = Arc::default();
        let shared = served.clone();
        let server = http::Server::start_tcp(0, move |stream| serve(stream, &tls, &shared))?;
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
    let mut zin = zip::Reader::open(source).map_err(zip_error)?;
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

/// `copy_portable(base, folder)`: a fresh copy of the portable folder, without its profile.
pub fn copy_portable(base: &Path, folder: &Path) -> Result<PathBuf> {
    copytree_without_user_data(base, folder)?;
    Ok(folder.to_path_buf())
}

/// The PowerShell command `browsers_in` runs.
pub fn browsers_script(folder: &Path) -> String {
    format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ExecutablePath -like '{}\\*' }} | \
         ForEach-Object {{ $_.ProcessId }}",
        folder.display()
    )
}

/// `browsers_in(folder)`: the ids of the processes running a program inside `folder`.
pub fn browsers_in(folder: &Path) -> Result<Vec<u64>> {
    let output = process::run(
        Command::new("powershell").args(["-NoProfile", "-Command", &browsers_script(folder)]),
        None,
    )?;
    Ok(py::split(&output.text())
        .into_iter()
        .filter(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit()))
        .filter_map(|x| x.parse().ok())
        .collect())
}

/// `close(devtools, folder)`: the browser closed through DevTools, waited for up to 30 s, and what still runs in
/// the copy's folder ended.
pub fn close_copy(devtools: Option<u16>, folder: &Path) -> Result<()> {
    if let Some(port) = devtools {
        let tried = (|| -> Result<()> {
            let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
            let mut ws = WebSocket::new(&py::str(at(&version, "webSocketDebuggerUrl")?))?;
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
        let mut ws = WebSocket::new(&py::str(at(&target, "webSocketDebuggerUrl")?))?;
        let read = (|| -> Result<()> {
            let started = py::monotonic();
            ws.call("Page.navigate", json!({"url": "chrome://settings/help"}))?;
            while py::monotonic() - started < seconds {
                let reply = ws.call(
                    "Runtime.evaluate",
                    json!({"expression": READ_STATUS, "returnByValue": true}),
                )?;
                let status = loads_or(get_none(at(&reply, "result")?, "value"), "{}")?;
                let text = if py::truthy(get_none(&status, "shown")) {
                    py::str(get(&status, "text").unwrap_or(&json!("")))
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
pub fn run(
    chrome_bin: &Path,
    launcher: &Path,
    updater: &Path,
    work: &Path,
    key: &[u8; 32],
    through_proxy: bool,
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

    let mut case_run = |name: &str, manifest: Option<(Vec<u8>, Vec<u8>)>, words: &str, seconds: f64| -> Result<()> {
        {
            let mut served = server.served();
            served.files = HashMap::new();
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

    let avx2 = packages(VARIANT, "portable", entry(&package, &format!("v{THORON_VERSION}"))?);
    case_run(
        "up to date",
        Some(signed(&version, &avx2, None, key, THORON_VERSION)?),
        case("up to date"),
        40.0,
    )?;
    case_run("error", None, case("error"), 40.0)?;
    case_run(
        "cannot verify",
        Some(signed(&version, &avx2, None, &other, THORON_VERSION)?),
        case("cannot verify"),
        40.0,
    )?;
    let sse4 = packages("win-x64-sse4", "portable", entry(&newer_package, "v0.1.2")?);
    case_run(
        "no package",
        Some(signed(&newer, &sse4, Some(&version), key, "0.1.2")?),
        case("no package"),
        40.0,
    )?;
    let installer_only = packages(VARIANT, "installed", entry(&newer_package, "v0.1.3")?);
    case_run(
        "needs installer",
        Some(signed(&newest, &installer_only, Some(&newer), key, "0.1.3")?),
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
    if let Some(proxy) = proxy.as_mut() {
        proxy.shutdown();
    }
    server.shutdown();
    if problems.is_empty() {
        files::rmtree(&root);
    }
    Ok(problems)
}

/// The command line of the check, as read.
pub struct Args {
    pub chrome_bin: PathBuf,
    pub launcher: PathBuf,
    pub updater: PathBuf,
    pub work: PathBuf,
    pub through_proxy: bool,
    pub manifest_key: Option<PathBuf>,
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
