// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

#![doc = include_str!("doc/session_golden.txt")]

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::SystemTime;

use serde_json::{json, Value};
use thoron_common::pyjson::{self as spyjson, Style};
use thoron_qa::cdp::WebSocket;
use thoron_qa::error::{Error, Result};
use thoron_qa::http::{self, Server};
use thoron_qa::process::Process;
use thoron_qa::{files, py};
use thoron_sessions::{self as sessions, Pickle, PickleWriter};

use crate::scripts;
use crate::util;

pub const PORT: u16 = 47615;
pub const TITLE: &str = "Thoron session test ";
/// The browser writes its session a few seconds after a change.
pub const SAVE_WAIT_S: f64 = 4.0;
/// Where the copies put every window: off the screen, the same on every PC.
pub const BOUNDS: [i32; 4] = [-4000, -4000, 800, 600];
pub const NOTES: &str = "Notes \u{e9}\u{fc}";

/// `json.dumps(EXTENSION)`: the test extension's manifest.
pub fn extension_manifest() -> String {
    py::dumps(
        &json!({"manifest_version": 3, "name": "Thoron session test", "version": "1",
                      "permissions": ["tabs", "tabGroups"], "background": {"service_worker": "bg.js"}}),
    )
}

/// `NAME_RE.match(path)`: `^/p/([a-z0-9-]{1,40})$` (a line end before the end is let through, as `$` does).
pub fn page_name(path: &str) -> Option<&str> {
    let name = path.strip_prefix("/p/")?;
    let name = name.strip_suffix('\n').unwrap_or(name);
    let ok = (1..=40).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    ok.then_some(name)
}

pub fn page(name: &str) -> Vec<u8> {
    format!("<!doctype html><meta charset='utf-8'><title>{TITLE}{name}</title><p>{name}</p>").into_bytes()
}

/// Python's answer to a method its handler does not have.
fn unsupported(request: &http::Request, reply: &mut http::Responder) {
    let message = format!("Unsupported method ({})", thoron_common::python::repr(&request.method));
    let _ = reply.send_error(501, Some(&message));
}

/// Serves /p/<name> on 127.0.0.1 with the title "Thoron session test <name>" (HTTP/1.1, as the Python server
/// answered).
pub struct PageServer {
    server: Server,
    pub port: u16,
    pub base: String,
}

impl PageServer {
    pub fn new(port: u16) -> Result<PageServer> {
        let server = Server::start_on(port, |request, reply| {
            if request.method != "GET" {
                return unsupported(request, reply);
            }
            let name = page_name(&request.path);
            let body = name.map_or_else(|| b"not found".to_vec(), page);
            let status = if name.is_some() { 200 } else { 404 };
            let head = format!(
                "HTTP/1.1 {status} {}\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: {}\r\nContent-Type: {}\r\n\
                 Content-Length: {}\r\nCache-Control: no-store\r\n\r\n",
                http::reason(status),
                http::http_date(SystemTime::now()),
                if name.is_some() {
                    "text/html; charset=utf-8"
                } else {
                    "text/plain"
                },
                body.len()
            );
            // a browser that closes drops its connections; nothing to report
            let stream = reply.stream();
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(&body));
        })?;
        let port = server.port();
        Ok(PageServer {
            server,
            port,
            base: format!("http://127.0.0.1:{port}/p/"),
        })
    }

    pub fn close(mut self) {
        self.server.shutdown();
    }
}

pub fn browser_args(browser: &Path, profile: &Path, extension: Option<&Path>, urls: &[String]) -> Vec<String> {
    let mut args: Vec<String> = vec![
        browser.display().to_string(),
        format!("--user-data-dir={}", profile.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        "--disable-background-networking".into(),
        "--disable-component-update".into(),
        "--disable-default-apps".into(),
        "--disable-sync".into(),
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".into(),
        "--window-position=-4000,-4000".into(),
        "--window-size=800,600".into(),
        "--remote-debugging-address=127.0.0.1".into(),
        "--remote-debugging-port=0".into(),
    ];
    if let Some(extension) = extension {
        // Google Chrome 137 and later ignore --load-extension unless this feature is turned off
        args.push(format!("--load-extension={}", extension.display()));
        args.push("--disable-features=DisableLoadExtensionCommandLineSwitch".into());
    }
    args.extend(urls.iter().cloned());
    args
}

pub fn launch(args: &[String]) -> Result<Process> {
    let mut command = Command::new(&args[0]);
    command.args(&args[1..]).stdout(Stdio::null()).stderr(Stdio::null());
    Process::spawn(&mut command)
}

/// A browser these tools started and may have to wait for, or stop.
pub trait Started {
    fn pid(&self) -> u32;
    /// `proc.wait(timeout=...)`: its exit status; [`Error::Expired`] while it still runs.
    fn wait(&mut self, timeout: f64) -> Result<i64>;
}

impl Started for Process {
    fn pid(&self) -> u32 {
        Process::pid(self)
    }

    fn wait(&mut self, timeout: f64) -> Result<i64> {
        self.wait_timeout(timeout)
    }
}

pub use pipe::PipeBrowser;

#[cfg(windows)]
mod pipe {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};

    use serde_json::{json, Value};
    use thoron_qa::error::{Error, Result};
    use thoron_qa::py;

    type Handle = *mut c_void;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        descriptor: *mut c_void,
        inherit: i32,
    }

    #[repr(C)]
    struct StartupInfo {
        cb: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        x: u32,
        y: u32,
        x_size: u32,
        y_size: u32,
        x_chars: u32,
        y_chars: u32,
        fill: u32,
        flags: u32,
        show: u16,
        reserved2_size: u16,
        reserved2: *mut u8,
        stdin: Handle,
        stdout: Handle,
        stderr: Handle,
    }

    #[repr(C)]
    struct ProcessInformation {
        process: Handle,
        thread: Handle,
        pid: u32,
        tid: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreatePipe(read: *mut Handle, write: *mut Handle, attributes: *mut SecurityAttributes, size: u32) -> i32;
        fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
        fn GetExitCodeProcess(handle: Handle, code: *mut u32) -> i32;
        fn CreateProcessW(
            application: *const u16,
            command_line: *mut u16,
            process_attributes: *mut c_void,
            thread_attributes: *mut c_void,
            inherit: i32,
            flags: u32,
            environment: *mut c_void,
            directory: *const u16,
            startup: *mut StartupInfo,
            information: *mut ProcessInformation,
        ) -> i32;
    }

    const HANDLE_FLAG_INHERIT: u32 = 1;
    const STARTF_USESTDHANDLES: u32 = 0x100;

    fn os_error(what: &str) -> Error {
        let e = std::io::Error::last_os_error();
        Error::Os(format!("[WinError {}] {what}", e.raw_os_error().unwrap_or(0)))
    }

    fn pipe() -> Result<(Handle, Handle)> {
        let mut sa = SecurityAttributes {
            length: std::mem::size_of::<SecurityAttributes>() as u32,
            descriptor: std::ptr::null_mut(),
            inherit: 1,
        };
        let (mut read, mut write): (Handle, Handle) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: the places for the two handles and the attributes are valid for the call.
        if unsafe { CreatePipe(&mut read, &mut write, &mut sa, 1 << 20) } == 0 {
            return Err(os_error("CreatePipe failed"));
        }
        Ok((read, write))
    }

    /// A browser started with `--remote-debugging-pipe` on Windows: DevTools messages go through two anonymous
    /// pipes that the browser's C runtime opens as its file descriptors 3 (it reads) and 4 (it writes), handed
    /// over the way the C runtime takes them from its parent (STARTUPINFO.lpReserved2). Google Chrome loads an
    /// unpacked extension only for such a client (`Extensions.loadUnpacked`).
    pub struct PipeBrowser {
        process: Handle,
        pub pid: u32,
        out: Option<File>,
        input: Option<File>,
        null: Option<File>,
        buf: Vec<u8>,
        next: i64,
    }

    impl PipeBrowser {
        pub fn new(args: &[String]) -> Result<PipeBrowser> {
            let (to_child_read, to_child_write) = pipe()?;
            let (from_child_read, from_child_write) = pipe()?;
            // SAFETY: handles just made; only the browser's ends stay inheritable.
            unsafe {
                SetHandleInformation(to_child_write, HANDLE_FLAG_INHERIT, 0);
                SetHandleInformation(from_child_read, HANDLE_FLAG_INHERIT, 0);
            }
            let (count, fopen_pipe) = (5i32, 0x01u8 | 0x08);
            let mut block = count.to_le_bytes().to_vec();
            block.extend([0, 0, 0, fopen_pipe, fopen_pipe]);
            for handle in [-1i64, -1, -1, to_child_read as i64, from_child_write as i64] {
                block.extend(handle.to_le_bytes());
            }
            // the browser's console output goes nowhere
            let null = std::fs::OpenOptions::new().read(true).write(true).open("NUL")?;
            let null_handle = null.as_raw_handle() as Handle;
            // SAFETY: a handle this process owns, made inheritable for the browser's standard streams.
            unsafe { SetHandleInformation(null_handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
            // SAFETY: a zeroed STARTUPINFOW is valid; the fields set below point to `block`, which outlives the
            // call.
            let mut si: StartupInfo = unsafe { std::mem::zeroed() };
            si.cb = std::mem::size_of::<StartupInfo>() as u32;
            si.flags = STARTF_USESTDHANDLES;
            si.stdin = null_handle;
            si.stdout = null_handle;
            si.stderr = null_handle;
            si.reserved2_size = block.len() as u16;
            si.reserved2 = block.as_mut_ptr();
            let mut pi = ProcessInformation {
                process: std::ptr::null_mut(),
                thread: std::ptr::null_mut(),
                pid: 0,
                tid: 0,
            };
            let mut line: Vec<u16> = crate::util::list2cmdline(args).encode_utf16().chain([0]).collect();
            // SAFETY: a NUL-terminated, writable command line; the structures are valid; handles are inherited
            // as set above.
            let created = unsafe {
                CreateProcessW(
                    std::ptr::null(),
                    line.as_mut_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    1,
                    0,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    &mut si,
                    &mut pi,
                )
            };
            // SAFETY: the browser's ends were handed over (or the start failed): this process closes its copies.
            unsafe {
                CloseHandle(to_child_read);
                CloseHandle(from_child_write);
            }
            if created == 0 {
                let e = os_error("CreateProcessW failed");
                // SAFETY: this process's own ends, closed once.
                unsafe {
                    CloseHandle(to_child_write);
                    CloseHandle(from_child_read);
                }
                return Err(e);
            }
            // SAFETY: the thread handle CreateProcessW gave, closed once; the pipe ends become files that own them.
            let (out, input) = unsafe {
                CloseHandle(pi.thread);
                (
                    File::from_raw_handle(to_child_write as _),
                    File::from_raw_handle(from_child_read as _),
                )
            };
            Ok(PipeBrowser {
                process: pi.process,
                pid: pi.pid,
                out: Some(out),
                input: Some(input),
                null: Some(null),
                buf: Vec::new(),
                next: 0,
            })
        }

        /// A DevTools call on the pipe: its result, or a RuntimeError with DevTools' error.
        pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
            self.next += 1;
            let params = if params.is_null() { json!({}) } else { params };
            let mut message = py::dumps(&json!({"id": self.next, "method": method, "params": params})).into_bytes();
            message.push(0);
            let out = self
                .out
                .as_mut()
                .ok_or_else(|| Error::Os("the pipe is closed".into()))?;
            out.write_all(&message)?;
            loop {
                while !self.buf.contains(&0) {
                    let mut chunk = vec![0u8; 1 << 16];
                    let input = self
                        .input
                        .as_mut()
                        .ok_or_else(|| Error::Os("the pipe is closed".into()))?;
                    let n = input.read(&mut chunk).unwrap_or(0);
                    if n == 0 {
                        return Err(Error::Connection("the browser closed its DevTools pipe".into()));
                    }
                    self.buf.extend_from_slice(&chunk[..n]);
                }
                let end = self.buf.iter().position(|b| *b == 0).unwrap_or(self.buf.len());
                let raw: Vec<u8> = self.buf.drain(..=end).collect();
                let message = py::loads_bytes(&raw[..raw.len() - 1])?;
                if message.get("id").is_some_and(|id| py::eq(id, &json!(self.next))) {
                    if let Some(error) = message.get("error") {
                        return Err(Error::Runtime(format!("{method}: {}", py::repr(error))));
                    }
                    return Ok(message.get("result").cloned().unwrap_or_else(|| json!({})));
                }
            }
        }

        pub fn close_pipes(&mut self) {
            self.out = None;
            self.input = None;
            self.null = None;
            if !self.process.is_null() {
                // SAFETY: the process handle CreateProcessW gave, closed once.
                unsafe { CloseHandle(self.process) };
                self.process = std::ptr::null_mut();
            }
        }
    }

    impl super::Started for PipeBrowser {
        fn pid(&self) -> u32 {
            self.pid
        }

        fn wait(&mut self, timeout: f64) -> Result<i64> {
            // SAFETY: the process handle is open until close_pipes().
            if self.process.is_null() || unsafe { WaitForSingleObject(self.process, (timeout * 1000.0) as u32) } != 0 {
                return Err(Error::Expired(format!(
                    "Command 'browser' timed out after {} seconds",
                    py::num(timeout)
                )));
            }
            let mut code = 0u32;
            // SAFETY: an open process handle and a place for its exit code.
            unsafe { GetExitCodeProcess(self.process, &mut code) };
            Ok(i64::from(code))
        }
    }

    impl Drop for PipeBrowser {
        fn drop(&mut self) {
            self.close_pipes();
        }
    }
}

#[cfg(not(windows))]
mod pipe {
    use serde_json::Value;
    use thoron_qa::error::{Error, Result};

    /// The pipe browser is Windows' only (the golden files are made there).
    pub struct PipeBrowser {
        pub pid: u32,
    }

    impl PipeBrowser {
        pub fn new(_args: &[String]) -> Result<PipeBrowser> {
            Err(Error::Os("only on Windows".into()))
        }

        pub fn call(&mut self, _method: &str, _params: Value) -> Result<Value> {
            Err(Error::Os("only on Windows".into()))
        }

        pub fn close_pipes(&mut self) {}
    }

    impl super::Started for PipeBrowser {
        fn pid(&self) -> u32 {
            self.pid
        }

        fn wait(&mut self, _timeout: f64) -> Result<i64> {
            Ok(0)
        }
    }
}

pub fn devtools_port(profile: &Path, limit: f64) -> Result<u16> {
    let port_file = profile.join("DevToolsActivePort");
    let end = py::monotonic() + limit;
    while py::monotonic() < end {
        if let Ok(text) = files::read_text(&port_file) {
            if let Some(first) = py::splitlines(&text).first() {
                let digits = py::strip(first);
                if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                    if let Some(port) = py::int(first).and_then(|p| u16::try_from(p).ok()) {
                        return Ok(port);
                    }
                }
            }
        }
        py::sleep(0.2);
    }
    Err(Error::Runtime("DevTools did not start".into()))
}

pub fn targets(port: u16) -> Result<Vec<Value>> {
    let listing = http::get_json(&format!("http://127.0.0.1:{port}/json/list"), 10.0)?;
    Ok(listing.as_array().cloned().unwrap_or_default())
}

pub fn browser_socket(port: u16) -> Result<WebSocket> {
    let version = http::get_json(&format!("http://127.0.0.1:{port}/json/version"), 10.0)?;
    let url = version
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::with_timeout(&py::str(url), 60.0)
}

/// A normal exit through DevTools, so the browser writes its session; true when it exited by itself.
pub fn close_browser(port: Option<u16>, proc: &mut dyn Started) -> bool {
    if let Some(port) = port {
        let closed = (|| -> Result<()> {
            let mut ws = browser_socket(port)?;
            let called = ws.call("Browser.close", Value::Null);
            ws.close();
            match called {
                Err(e) if !e.is_os() => return Err(e),
                _ => {}
            }
            proc.wait(60.0)?;
            py::sleep(1.0);
            Ok(())
        })();
        if closed.is_ok() {
            return true;
        }
    }
    // only this run's own browser (started here, with its own profile) is ever stopped
    let _ = thoron_qa::process::run(
        Command::new("taskkill").args(["/T", "/F", "/PID", &proc.pid().to_string()]),
        None,
    );
    let _ = proc.wait(20.0);
    py::sleep(1.0);
    false
}

pub fn evaluate(ws: &mut WebSocket, expression: &str, gesture: bool) -> Result<Value> {
    let reply = ws.call(
        "Runtime.evaluate",
        json!({"expression": expression, "awaitPromise": true, "returnByValue": true, "userGesture": gesture}),
    )?;
    if let Some(detail) = reply.get("exceptionDetails") {
        let description = detail
            .get("exception")
            .filter(|e| py::truthy(e))
            .and_then(|e| e.get("description"))
            .filter(|d| py::truthy(d));
        let text = description.or_else(|| detail.get("text"));
        return Err(Error::Runtime(format!("the script failed: {}", py::str_of(text))));
    }
    Ok(reply
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

fn text_of(target: &Value, key: &str) -> String {
    target.get(key).map(py::str).unwrap_or_default()
}

pub fn page_socket(port: u16, url: &str) -> Result<WebSocket> {
    let target = targets(port)?
        .into_iter()
        .find(|t| {
            t.get("type").map(py::str).as_deref() == Some("page") && t.get("url").map(py::str).as_deref() == Some(url)
        })
        .ok_or_else(|| Error::Runtime(format!("no tab shows {url}")))?;
    let address = target
        .get("webSocketDebuggerUrl")
        .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
    WebSocket::with_timeout(&py::str(address), 60.0)
}

pub fn wait_url(ws: &mut WebSocket, url: &str, limit: f64) -> Result<()> {
    let end = py::monotonic() + limit;
    while py::monotonic() < end {
        let state = evaluate(ws, "document.readyState + ' ' + location.href", false)?;
        if py::eq(&state, &json!(format!("complete {url}"))) {
            py::sleep(0.25);
            return Ok(());
        }
        py::sleep(0.1);
    }
    Err(Error::Runtime(format!("not loaded: {url}")))
}

pub fn wait_target(port: u16, url: &str, limit: f64) -> Result<()> {
    let end = py::monotonic() + limit;
    while py::monotonic() < end {
        if targets(port)?
            .iter()
            .any(|t| text_of(t, "type") == "page" && t.get("url").map(py::str).as_deref() == Some(url))
        {
            let mut ws = page_socket(port, url)?;
            let loaded = wait_url(&mut ws, url, 15.0);
            ws.close();
            return loaded;
        }
        py::sleep(0.2);
    }
    Err(Error::Runtime(format!("no tab shows {url}")))
}

/// In the tab showing `url`, open each of `names` in turn (each one a page of its history).
pub fn navigate(port: u16, url: &str, names: &[&str], base: &str) -> Result<()> {
    let mut ws = page_socket(port, url)?;
    let done = (|| -> Result<()> {
        for name in names {
            ws.call("Page.navigate", json!({"url": format!("{base}{name}")}))?;
            wait_url(&mut ws, &format!("{base}{name}"), 15.0)?;
        }
        Ok(())
    })();
    ws.close();
    done
}

/// Take the tab showing `url` back one page, as the Back button does (chrome.tabs.goBack skips pages that were
/// opened without a person's gesture).
pub fn go_back(port: u16, url: &str) -> Result<()> {
    let mut ws = page_socket(port, url)?;
    let done = (|| -> Result<()> {
        let history = ws.call("Page.getNavigationHistory", Value::Null)?;
        let entries = history.get("entries").ok_or_else(|| Error::key("entries"))?;
        let current = history
            .get("currentIndex")
            .and_then(Value::as_i64)
            .ok_or_else(|| Error::key("currentIndex"))?;
        let list = entries.as_array().cloned().unwrap_or_default();
        let index = current - 1;
        let at = if index < 0 { list.len() as i64 + index } else { index };
        let entry = usize::try_from(at)
            .ok()
            .and_then(|i| list.get(i))
            .ok_or_else(|| Error::Index("list index out of range".into()))?;
        let id = entry.get("id").cloned().ok_or_else(|| Error::key("id"))?;
        ws.call("Page.navigateToHistoryEntry", json!({"entryId": id}))?;
        wait_url(&mut ws, &text_of(entry, "url"), 15.0)
    })();
    ws.close();
    done
}

/// The test extension's service worker, or None when the browser did not load the extension.
pub fn find_worker(port: u16, limit: f64) -> Result<Option<Value>> {
    let end = py::monotonic() + limit;
    while py::monotonic() < end {
        let worker = targets(port)?.into_iter().find(|t| {
            let url = text_of(t, "url");
            text_of(t, "type") == "service_worker" && url.starts_with("chrome-extension://") && url.ends_with("/bg.js")
        });
        if worker.is_some() {
            return Ok(worker);
        }
        py::sleep(0.5);
    }
    Ok(None)
}

/// Build the session: windows, tabs and history through DevTools; pin and groups through the extension.
pub fn build(port: u16, base: &str, worker: Option<&Value>) -> Result<()> {
    let mut browser = browser_socket(port)?;
    let mut extension = match worker {
        None => None,
        Some(worker) => {
            let address = worker
                .get("webSocketDebuggerUrl")
                .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
            match WebSocket::with_timeout(&py::str(address), 180.0) {
                Ok(ws) => Some(ws),
                Err(e) => {
                    browser.close();
                    return Err(e);
                }
            }
        }
    };
    let built = (|| -> Result<()> {
        let base_js = py::dumps(&json!(base));
        let notes_js = py::dumps(&json!(NOTES));
        let mut run = |script: &str, done: &str| -> Result<()> {
            let script = script.replace("__BASE__", &base_js).replace("__NOTES__", &notes_js);
            if let Some(extension) = extension.as_mut() {
                if !py::eq(&evaluate(extension, &script, false)?, &json!(done)) {
                    return Err(Error::Runtime("the test extension did not do its part".into()));
                }
            }
            Ok(())
        };
        let new_tab = |browser: &mut WebSocket, names: &[&str], more: Value| -> Result<Value> {
            let mut params = json!({"url": format!("{base}{}", names[0]), "background": true});
            if let (Some(map), Some(more)) = (params.as_object_mut(), more.as_object()) {
                for (k, v) in more {
                    map.insert(k.clone(), v.clone());
                }
            }
            let created = browser.call("Target.createTarget", params)?;
            let tid = created.get("targetId").cloned().ok_or_else(|| Error::key("targetId"))?;
            wait_target(port, &format!("{base}{}", names[0]), 15.0)?;
            navigate(port, &format!("{base}{}", names[0]), &names[1..], base)?;
            Ok(tid)
        };
        wait_target(port, &format!("{base}pinned-1"), 15.0)?;
        navigate(port, &format!("{base}pinned-1"), &["pinned-2"], base)?;
        run(scripts::PIN_JS, "pinned")?;
        new_tab(&mut browser, &["work-a1", "work-a2", "work-a3"], json!({}))?;
        go_back(port, &format!("{base}work-a3"))?;
        new_tab(&mut browser, &["work-b1"], json!({}))?;
        new_tab(&mut browser, &["later-c1", "later-c2"], json!({}))?;
        let d = new_tab(&mut browser, &["plain-d1", "plain-d2", "plain-d3"], json!({}))?;
        browser.call("Target.activateTarget", json!({"targetId": d}))?;
        let x = new_tab(&mut browser, &["closed-x1", "closed-x2"], json!({}))?;
        py::sleep(0.5);
        browser.call("Target.closeTarget", json!({"targetId": x}))?;
        py::sleep(1.0);
        // the second window: off the screen, then a tab opened from its page (with a gesture, as a click would)
        let e = new_tab(
            &mut browser,
            &["notes-e1"],
            json!({"newWindow": true, "left": BOUNDS[0], "top": BOUNDS[1], "width": BOUNDS[2], "height": BOUNDS[3]}),
        )?;
        let mut ws = page_socket(port, &format!("{base}notes-e1"))?;
        let opened = evaluate(
            &mut ws,
            &format!(
                "window.open({}, '_blank'), 1",
                py::dumps(&json!(format!("{base}other-f1")))
            ),
            true,
        );
        ws.close();
        opened?;
        wait_target(port, &format!("{base}other-f1"), 15.0)?;
        navigate(port, &format!("{base}other-f1"), &["other-f2"], base)?;
        run(scripts::GROUPS_JS, "grouped")?;
        // move the first window and minimize the second, so the browser writes where they are
        let first = browser.call("Browser.getWindowForTarget", json!({"targetId": d}))?;
        let first = first.get("windowId").cloned().ok_or_else(|| Error::key("windowId"))?;
        browser.call(
            "Browser.setWindowBounds",
            json!({"windowId": first, "bounds": {"left": BOUNDS[0] + 10, "top": BOUNDS[1] + 10,
                                                 "width": BOUNDS[2], "height": BOUNDS[3]}}),
        )?;
        let second = browser.call("Browser.getWindowForTarget", json!({"targetId": e}))?;
        let second = second.get("windowId").cloned().ok_or_else(|| Error::key("windowId"))?;
        browser.call(
            "Browser.setWindowBounds",
            json!({"windowId": second, "bounds": {"windowState": "minimized"}}),
        )?;
        Ok(())
    })();
    browser.close();
    if let Some(extension) = extension {
        extension.close();
    }
    built
}

fn tab(base: &str, names: &[&str], current: Option<i64>, pinned: bool, group: Option<i64>, ext: bool) -> Value {
    json!({
        "pinned": pinned && ext,
        "group": if ext { group.map_or(Value::Null, |g| json!(g)) } else { Value::Null },
        "current": current.unwrap_or(names.len() as i64 - 1),
        "navigations": names.iter().map(|n| json!({"url": format!("{base}{n}"), "title": format!("{TITLE}{n}")}))
            .collect::<Vec<_>>(),
    })
}

/// The session the build makes, in the terms of `shape` (no ids, no bounds).
pub fn expected_plan(base: &str, with_extension: bool) -> Value {
    let e = with_extension;
    let first = vec![
        tab(base, &["pinned-1", "pinned-2"], None, true, None, e),
        tab(base, &["work-a1", "work-a2", "work-a3"], Some(1), false, Some(0), e),
        tab(base, &["work-b1"], None, false, Some(0), e),
        tab(base, &["later-c1", "later-c2"], None, false, Some(1), e),
        tab(base, &["plain-d1", "plain-d2", "plain-d3"], None, false, None, e),
    ];
    let second = vec![
        tab(base, &["notes-e1"], None, false, Some(0), e),
        tab(base, &["other-f1", "other-f2"], None, false, None, e),
    ];
    let groups1 = if e {
        json!([{"title": "Work", "color": "blue", "collapsed": false},
               {"title": "Later", "color": "red", "collapsed": true}])
    } else {
        json!([])
    };
    let groups2 = if e {
        json!([{"title": NOTES, "color": "green", "collapsed": false}])
    } else {
        json!([])
    };
    json!({
        "windows": [{"type": "normal", "show_state": "normal", "selected_tab": 4, "tabs": first, "groups": groups1},
                    {"type": "normal", "show_state": "minimized", "selected_tab": 1, "tabs": second,
                     "groups": groups2}],
        "active_window": 0,
        "closed_tabs": [tab(base, &["closed-x1", "closed-x2"], None, false, None, e)],
    })
}

fn get<'a>(v: &'a Value, key: &str) -> Result<&'a Value> {
    v.get(key).ok_or_else(|| Error::key(key))
}

fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

fn navigations(t: &Value) -> Result<Value> {
    let mut out = Vec::new();
    for n in list(get(t, "navigations")?) {
        out.push(json!({"url": get(&n, "url")?, "title": get(&n, "title")?}));
    }
    Ok(Value::Array(out))
}

fn tab_shape(t: &Value, ids: &[Value]) -> Result<Value> {
    let group = get(t, "group")?;
    let group = if group.is_null() {
        Value::Null
    } else {
        let index = ids
            .iter()
            .position(|id| py::eq(id, group))
            .ok_or_else(|| Error::Value(format!("{} is not in list", py::repr(group))))?;
        json!(index)
    };
    Ok(
        json!({"pinned": get(t, "pinned")?, "group": group, "current": get(t, "current")?,
              "navigations": navigations(t)?}),
    )
}

/// A reading in plain terms: group ids become their position in the window, ids and bounds are left out.
pub fn shape(session: &Value, closed: Option<&Value>) -> Result<Value> {
    let mut windows = Vec::new();
    for w in list(get(session, "windows")?) {
        let groups = list(get(&w, "groups")?);
        let ids: Vec<Value> = groups.iter().map(|g| get(g, "id").cloned()).collect::<Result<_>>()?;
        let mut tabs = Vec::new();
        for t in list(get(&w, "tabs")?) {
            tabs.push(tab_shape(&t, &ids)?);
        }
        let mut plain_groups = Vec::new();
        for g in &groups {
            plain_groups.push(json!({"title": get(g, "title")?, "color": get(g, "color")?,
                                     "collapsed": get(g, "collapsed")?}));
        }
        windows.push(json!({"type": get(&w, "type")?, "show_state": get(&w, "show_state")?,
                            "selected_tab": get(&w, "selected_tab")?, "tabs": tabs, "groups": plain_groups}));
    }
    let entries = closed
        .filter(|c| !c.is_null())
        .and_then(|c| c.get("entries"))
        .map(list)
        .unwrap_or_default();
    let mut closed_tabs = Vec::new();
    let mut closed_windows = Vec::new();
    for e in &entries {
        match get(e, "kind")?.as_str() {
            Some("tab") => closed_tabs.push(json!({"pinned": get(e, "pinned")?, "group": null,
                                                   "current": get(e, "current")?, "navigations": navigations(e)?})),
            Some("window") => {
                let mut tabs = Vec::new();
                for t in list(get(e, "tabs")?) {
                    let urls: Vec<Value> = list(get(&t, "navigations")?)
                        .iter()
                        .map(|n| get(n, "url").cloned())
                        .collect::<Result<_>>()?;
                    tabs.push(Value::Array(urls));
                }
                closed_windows.push(Value::Array(tabs));
            }
            _ => {}
        }
    }
    Ok(
        json!({"windows": windows, "active_window": get(session, "active_window")?, "closed_tabs": closed_tabs,
              "closed_windows": closed_windows}),
    )
}

/// A title the browser saved is the page's; an empty one is a page whose state was not synced yet.
pub fn titles_agree(want: &Value, got: &Value) -> bool {
    py::eq(got, &json!("")) || py::eq(got, want)
}

fn urls_of(t: &Value) -> Vec<Value> {
    list(&t["navigations"]).iter().map(|n| n["url"].clone()).collect()
}

/// Where the reading differs from the session that was built.
pub fn plan_problems(want: &Value, got: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let same_tabs = |problems: &mut Vec<String>, place: &str, wants: &[Value], gots: &[Value]| {
        if wants.len() != gots.len() {
            problems.push(format!("{place}: {} tabs, not {}", gots.len(), wants.len()));
            return;
        }
        for (i, (w, g)) in wants.iter().zip(gots).enumerate() {
            for key in ["pinned", "group", "current"] {
                if !py::eq(&w[key], &g[key]) {
                    problems.push(format!(
                        "{place} tab {i}: {key} is {}, not {}",
                        py::repr(&g[key]),
                        py::repr(&w[key])
                    ));
                }
            }
            let urls = urls_of(g);
            let want_urls = urls_of(w);
            if !py::eq(&Value::Array(urls.clone()), &Value::Array(want_urls)) {
                problems.push(format!("{place} tab {i}: history {}", py::repr(&Value::Array(urls))));
            } else if !list(&w["navigations"])
                .iter()
                .zip(list(&g["navigations"]))
                .all(|(a, b)| titles_agree(&a["title"], &b["title"]))
            {
                let titles: Vec<Value> = list(&g["navigations"]).iter().map(|n| n["title"].clone()).collect();
                problems.push(format!("{place} tab {i}: titles {}", py::repr(&Value::Array(titles))));
            }
        }
    };
    let (want_windows, got_windows) = (list(&want["windows"]), list(&got["windows"]));
    if want_windows.len() != got_windows.len() {
        return vec![format!("{} windows, not {}", got_windows.len(), want_windows.len())];
    }
    for (i, (w, g)) in want_windows.iter().zip(&got_windows).enumerate() {
        for key in ["type", "show_state", "selected_tab", "groups"] {
            if !py::eq(&w[key], &g[key]) {
                problems.push(format!(
                    "window {i}: {key} is {}, not {}",
                    py::repr(&g[key]),
                    py::repr(&w[key])
                ));
            }
        }
        same_tabs(
            &mut problems,
            &format!("window {i}"),
            &list(&w["tabs"]),
            &list(&g["tabs"]),
        );
    }
    if !py::eq(&want["active_window"], &got["active_window"]) {
        problems.push(format!(
            "the active window is {}, not {}",
            py::repr(&got["active_window"]),
            py::repr(&want["active_window"])
        ));
    }
    same_tabs(
        &mut problems,
        "recently closed",
        &list(&want["closed_tabs"]),
        &list(&got["closed_tabs"]),
    );
    let open_windows: Vec<Value> = got_windows
        .iter()
        .map(|w| Value::Array(list(&w["tabs"]).iter().map(|t| Value::Array(urls_of(t))).collect()))
        .collect();
    // the windows closed at the exit, if the browser lists them
    for listed in list(&got["closed_windows"]) {
        if !open_windows.iter().any(|w| py::eq(w, &listed)) {
            problems.push(format!(
                "a recently closed window that was not open: {}",
                py::repr(&listed)
            ));
        }
    }
    problems
}

fn i32s(payload: &[u8], n: usize) -> Vec<i32> {
    (0..n)
        .map(|i| {
            i32::from_le_bytes([
                payload[4 * i],
                payload[4 * i + 1],
                payload[4 * i + 2],
                payload[4 * i + 3],
            ])
        })
        .collect()
}

fn session_error(e: sessions::SessionError) -> Error {
    Error::Value(e.0)
}

/// A Session_ file with what describes the PC taken out: window bounds become BOUNDS (the show state stays), the
/// virtual desktop's id and the platform's session id become empty. Every other byte stays as written.
pub fn sanitize(data: &[u8]) -> Result<Vec<u8>> {
    sessions::rewrite(data, &mut |cid, payload| {
        if cid == sessions::S_WINDOW_BOUNDS3 && payload.len() == 24 {
            let v = i32s(&payload, 6);
            let mut out = Vec::new();
            for x in [v[0], BOUNDS[0], BOUNDS[1], BOUNDS[2], BOUNDS[3], v[5]] {
                out.extend(x.to_le_bytes());
            }
            return out;
        }
        if cid == sessions::S_WINDOW_BOUNDS2 && payload.len() == 24 {
            let v = i32s(&payload, 5);
            let mut out = Vec::new();
            for x in [v[0], BOUNDS[0], BOUNDS[1], BOUNDS[2], BOUNDS[3]] {
                out.extend(x.to_le_bytes());
            }
            out.extend([u8::from(payload[20] != 0), 0, 0, 0]);
            return out;
        }
        if cid == sessions::S_WORKSPACE2 {
            return match Pickle::new(&payload).int() {
                None => payload,
                Some(wid) => PickleWriter::new().int(wid).string("").done(),
            };
        }
        if cid == sessions::S_PLATFORM_ID {
            return PickleWriter::new().string("").done();
        }
        payload
    })
    .map_err(session_error)
}

/// A Tabs_ file with closed windows' bounds and virtual desktop ids made the same on every PC.
pub fn sanitize_closed(data: &[u8]) -> Result<Vec<u8>> {
    sessions::rewrite(data, &mut |cid, payload| {
        if cid != sessions::T_WINDOW {
            return payload;
        }
        let mut p = Pickle::new(&payload);
        let (a, b, c, d) = (p.int(), p.int(), p.int(), p.i64());
        let rest = [p.int(), p.int(), p.int(), p.int(), p.int()];
        let (Some(a), Some(b), Some(c), Some(d)) = (a, b, c, d) else {
            return payload;
        };
        if rest.iter().any(Option::is_none) || p.string().is_none() {
            return payload;
        }
        let window_type = p.int();
        let mut w = PickleWriter::new();
        w.int(a).int(b).int(c).i64(d);
        for v in BOUNDS {
            w.int(v);
        }
        w.int(rest[4].unwrap_or_default()).string("");
        if let Some(window_type) = window_type {
            w.int(window_type).raw(p.rest());
        }
        w.done()
    })
    .map_err(session_error)
}

/// A reading of the sessions crate as the checks handle it.
pub fn to_json(value: &spyjson::Value) -> Result<Value> {
    py::loads(&spyjson::dumps(
        value,
        Style::default().separators(",", ":").ensure_ascii(false),
    ))
}

/// The newest session files of the profile folder `found`, with what describes the PC taken out, copied to `out`
/// with their reading as `expected.json`; the reading and the problems found.
pub fn write_golden(found: &Path, out: &Path, built_with: &str) -> Result<(Option<Value>, Vec<String>)> {
    let session = sessions::newest_session(found);
    let closed = sessions::newest_closed(found);
    let Some(session_path) = session.path else {
        let notes: Vec<String> = session.notes.into_iter().chain(closed.notes).collect();
        return Ok((
            None,
            vec![format!("the browser wrote no session ({})", util::list(&notes))],
        ));
    };
    fs::create_dir_all(out)?;
    for old in util::iterdir(out)? {
        if old.starts_with("Session_") || old.starts_with("Tabs_") {
            fs::remove_file(out.join(old))?;
        }
    }
    let name = |p: &Path| p.file_name().unwrap_or_default().to_os_string();
    let clean = sanitize(&fs::read(&session_path)?)?;
    fs::write(out.join(name(&session_path)), &clean)?;
    let session_reading = sessions::read_session(&clean).map_err(session_error)?;
    let mut closed_value = spyjson::Value::Null;
    if let Some(tabs_path) = closed.path {
        let clean_tabs = sanitize_closed(&fs::read(&tabs_path)?)?;
        fs::write(out.join(name(&tabs_path)), &clean_tabs)?;
        closed_value = sessions::read_closed(&clean_tabs).map_err(session_error)?.to_value();
    }
    let reading = spyjson::Value::map(vec![
        ("session", session_reading.to_value()),
        ("closed", closed_value),
        ("built_with", spyjson::Value::str(built_with)),
    ]);
    let text = format!(
        "{}\n",
        spyjson::dumps(&reading, Style::default().indent(1).ensure_ascii(false))
    );
    files::write_text(&out.join("expected.json"), &text)?;
    Ok((Some(to_json(&reading)?), Vec::new()))
}

/// `repr()` of an exception: `RuntimeError('...')`.
pub fn exception_repr(e: &Error) -> String {
    format!("{}({})", e.kind(), thoron_common::python::repr(&e.to_string()))
}

/// Build the session in `browser`, copy its files to `out` and check them; the problems found. With
/// `devtools_only` the test extension is not used: for a browser whose tab groups are its own (Vivaldi's tab
/// stacks, Opera's tab islands), the session is windows, tabs and history only.
pub fn make(
    browser: &Path,
    work: &Path,
    out: &Path,
    port: u16,
    devtools_only: bool,
    say: &mut dyn Write,
) -> Result<Vec<String>> {
    fs::create_dir_all(work)?;
    let root = files::mkdtemp("golden-", work)?;
    let (profile, extension) = (root.join("profile"), root.join("extension"));
    fs::create_dir(&extension)?;
    files::write_text(&extension.join("manifest.json"), &extension_manifest())?;
    files::write_text(
        &extension.join("bg.js"),
        "// the golden-file script drives it through DevTools\n",
    )?;
    let mut problems = Vec::new();
    let server = PageServer::new(port)?;
    let base = server.base.clone();
    // the pipe as well as the port: Google Chrome loads the test extension only for a client on the pipe
    let mut args = browser_args(browser, &profile, Some(&extension), &[format!("{base}pinned-1")]);
    args.extend([
        "--remote-debugging-pipe".to_string(),
        "--enable-unsafe-extension-debugging".into(),
    ]);
    let mut proc = match PipeBrowser::new(&args) {
        Ok(proc) => proc,
        Err(e) => {
            server.close();
            return Err(e);
        }
    };
    let mut dt_port = None;
    let mut worker: Option<Value> = None;
    let built = (|| -> Result<()> {
        let port = devtools_port(&profile, 60.0)?;
        dt_port = Some(port);
        py::sleep(2.0);
        worker = if devtools_only { None } else { find_worker(port, 8.0)? };
        if devtools_only {
            let _ = writeln!(
                say,
                "note: built through DevTools alone, as asked: no pinned tab and no groups"
            );
        } else if worker.is_none() {
            let loaded = proc
                .call(
                    "Extensions.loadUnpacked",
                    json!({"path": extension.display().to_string()}),
                )
                .and_then(|_| find_worker(port, 20.0));
            match loaded {
                Ok(found) => {
                    worker = found;
                    let _ = writeln!(
                        say,
                        "note: the browser ignores --load-extension; the test extension was loaded through DevTools \
                         (Extensions.loadUnpacked on the pipe)"
                    );
                }
                Err(e) if e.is_runtime() || e.is_os() => {
                    let _ = writeln!(
                        say,
                        "note: the browser did not load the test extension ({e}); the session is built through \
                         DevTools alone, without a pinned tab and groups"
                    );
                }
                Err(e) => return Err(e),
            }
        }
        build(port, &base, worker.as_ref())?;
        py::sleep(SAVE_WAIT_S);
        Ok(())
    })();
    match built {
        Ok(()) => {}
        Err(e) if e.is_os() || e.is_runtime() || matches!(e, Error::Value(_) | Error::Key(_)) => {
            problems.push(format!("building the session failed: {}", exception_repr(&e)));
        }
        Err(e) => {
            close_browser(dt_port, &mut proc);
            proc.close_pipes();
            server.close();
            return Err(e);
        }
    }
    if !close_browser(dt_port, &mut proc) {
        problems.push("the browser did not close by itself, so its session may not be saved".into());
    }
    proc.close_pipes();
    server.close();
    if !problems.is_empty() {
        return Ok(problems);
    }
    let built_with = if worker.is_some() { "extension" } else { "devtools" };
    let (reading, mut problems) = write_golden(&profile.join("Default"), out, built_with)?;
    if let Some(reading) = reading {
        let shaped = shape(&reading["session"], Some(&reading["closed"]))?;
        problems.extend(plan_problems(&expected_plan(&base, worker.is_some()), &shaped));
    }
    if problems.is_empty() {
        files::rmtree(&root);
    }
    Ok(problems)
}

pub const PROG: &str = "thoron-qa-portable session-golden";

fn verdict(problems: &[String], out: &mut dyn Write) -> u8 {
    for problem in problems {
        let _ = writeln!(out, "{problem}");
    }
    if problems.is_empty() {
        let _ = writeln!(out, "SESSION GOLDEN: MADE");
        0
    } else {
        let _ = writeln!(out, "SESSION GOLDEN: FAILED ({} problem(s))", problems.len());
        1
    }
}

pub fn main(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    use thoron_qa::args::{Kind, Opt};
    let opts = [
        Opt::new("--browser", Kind::Text).required(),
        Opt::new("--work", Kind::Text)
            .required()
            .help("scratch folder for the throwaway profile"),
        Opt::new("--out", Kind::Text)
            .required()
            .help("folder for the golden files"),
        Opt::new("--port", Kind::Int).help("port of the local page server"),
        Opt::new("--devtools-only", Kind::Flag)
            .help("windows, tabs and history only, without the test extension's pinned tab and groups"),
        Opt::new("--from-profile", Kind::Text).help(
            "take the session a browser already wrote in this profile folder (for a browser whose tab groups are \
             its own: Vivaldi, Opera) instead of building one",
        ),
    ];
    let a = match crate::parse(PROG, crate::texts::SESSION_GOLDEN, &opts, argv, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let out_dir = crate::resolve(a.text("--out").unwrap_or_default());
    if let Some(profile) = a.text("--from-profile") {
        return match write_golden(&crate::resolve(profile), &out_dir, "the browser's own session") {
            Ok((_, problems)) => verdict(&problems, out),
            Err(e) => crate::crashed(&e, err),
        };
    }
    if !cfg!(windows) {
        let _ = writeln!(out, "SESSION GOLDEN: not on Windows, nothing made");
        return 0;
    }
    let port = a.int("--port", i64::from(PORT));
    let Ok(port) = u16::try_from(port) else {
        return crate::crashed(&Error::Os(format!("bind(): port must be 0-65535: {port}")), err);
    };
    let browser = crate::resolve(a.text("--browser").unwrap_or_default());
    let work = crate::resolve(a.text("--work").unwrap_or_default());
    match make(&browser, &work, &out_dir, port, a.flag("--devtools-only"), out) {
        Ok(problems) => verdict(&problems, out),
        Err(e) => crate::crashed(&e, err),
    }
}
