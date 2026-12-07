// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-portable portable-passphrase-check` (a portable copy locked with a passphrase, ROADMAP P4.9)
//! that other checks use: the passphrase page, the made-up passphrase and the key file's name, a local page that
//! sets a cookie and shows the cookies it gets, and one start of the browser driven through DevTools.

use std::path::Path;

use thoron_common::pyjson::{json, Value};

use crate::adblock_site_switch_check::{close_browser, devtools_port, open};
use crate::cdp::WebSocket;
use crate::error::{Error, Result};
use crate::files;
use crate::http;
use crate::process::Process;
use crate::py;

/// The page where a portable copy's passphrase is set, changed and taken off.
pub const PAGE_URL: &str = "chrome://thoron-portable/";

/// The made-up passphrase of the test copy.
pub const PASSPHRASE: &str = "violet harbour lantern seven";

/// The file in the copy's folder that holds its key, locked with the passphrase.
pub const KEY_FILE: &str = "Thoron Portable Key";

/// A local page that sets a cookie (/set) and shows the cookies it gets (/get); stopped when dropped.
pub struct CookieServer {
    server: http::Server,
    /// The cookie's value, new for each server (`secrets.token_hex(12)`).
    pub value: String,
    pub port: u16,
}

impl CookieServer {
    /// Serving from now on.
    pub fn start() -> Result<CookieServer> {
        let mut random = [0u8; 12];
        files::urandom(&mut random)?;
        let value: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let cookie = format!("thoronportable={value}; Max-Age=864000; Path=/");
        // a socketserver.ThreadingTCPServer: no SO_REUSEADDR
        let server = http::Server::start_without_reuse(move |request, reply| {
            if http::unsupported(request, reply, &["GET"]) {
                return;
            }
            let body = if request.path == "/get" {
                request.header("Cookie").unwrap_or("").as_bytes().to_vec()
            } else {
                b"set".to_vec()
            };
            reply.send_response(200);
            if request.path == "/set" {
                reply.send_header("Set-Cookie", &cookie);
            }
            reply.send_header("Content-Type", "text/plain");
            reply.send_header("Content-Length", &body.len().to_string());
            if reply.end_headers().is_ok() {
                let _ = reply.write(&body);
            }
        })?;
        let port = server.port();
        Ok(CookieServer { server, value, port })
    }

    /// The address of `path` on the server.
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// Stops serving (dropping it does too).
    pub fn close(&mut self) {
        self.server.shutdown();
    }
}

/// One start of the browser, once it runs: DevTools on a tab.
pub struct Session {
    pub proc: Process,
    pub port: u16,
    pub ws: Option<WebSocket>,
}

impl Session {
    /// The browser `proc` started on `user_data`, once its DevTools port is there.
    pub fn new(proc: Process, user_data: &Path) -> Result<Session> {
        let port = devtools_port(user_data)?;
        Ok(Session { proc, port, ws: None })
    }

    /// `go(url, settle)`: `url` opened in a new tab, which the session drives from now on; then `settle` seconds
    /// (the check's default is 2.5).
    pub fn go(&mut self, url: &str, settle: f64) -> Result<()> {
        if let Some(ws) = self.ws.take() {
            ws.close();
        }
        let target = open(self.port, url)?;
        let ws_url = target
            .get("webSocketDebuggerUrl")
            .map(py::str)
            .ok_or_else(|| Error::key("webSocketDebuggerUrl"))?;
        self.ws = Some(WebSocket::new(&ws_url)?);
        py::sleep(settle);
        Ok(())
    }

    /// `run(expression)`: `expression` evaluated in the tab, promises awaited; its value (None when it has none).
    pub fn run(&mut self, expression: &str) -> Result<Value> {
        let ws = self
            .ws
            .as_mut()
            .ok_or_else(|| Error::Runtime("'NoneType' object has no attribute 'call'".into()))?;
        let reply = ws.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
        )?;
        Ok(reply
            .get("result")
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(Value::Null))
    }

    /// `body(url)`: the text of the page at `url`.
    pub fn body(&mut self, url: &str) -> Result<String> {
        self.go(url, 1.5)?;
        let value = self.run("document.body.innerText")?;
        Ok(if py::truthy(&value) {
            py::str(&value)
        } else {
            String::new()
        })
    }

    /// `wait_text(element, want, timeout)`: the text of the element with id `element`, read every half second
    /// until it holds `want` or `timeout` seconds have passed (the check's default is 90); the last text read.
    pub fn wait_text(&mut self, element: &str, want: &str, timeout: f64) -> Result<String> {
        let end = py::monotonic() + timeout;
        let mut text = String::new();
        let expression = format!("document.getElementById({}).textContent", py::dumps(&json!(element)));
        while py::monotonic() < end {
            let value = self.run(&expression)?;
            text = if py::truthy(&value) {
                py::str(&value)
            } else {
                String::new()
            };
            if text.contains(want) {
                return Ok(text);
            }
            py::sleep(0.5);
        }
        Ok(text)
    }

    /// `page(script)`: `script` run in the tab as the body of a function.
    pub fn page(&mut self, script: &str) -> Result<()> {
        self.run(&format!("(() => {{{script}}})()")).map(|_| ())
    }

    /// `close()`: the tab's connection closed and the browser closed normally.
    pub fn close(&mut self) -> Result<()> {
        if let Some(ws) = self.ws.take() {
            ws.close();
        }
        close_browser(self.port, &mut self.proc)
    }
}
