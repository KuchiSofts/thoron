// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-portable session-golden` (golden session files made by a real browser, ROADMAP P3.15) that
//! other checks use: the local server whose pages are named by their address, so a restored tab can be told by
//! its title.

use std::sync::OnceLock;

use regex::Regex;

use crate::error::Result;
use crate::http::{self, Protocol};

/// How the title of every page starts; the page's name follows.
pub const TITLE: &str = "Thoron session test ";

/// `NAME_RE`: a page's address, /p/<name> (`$` lets a final line end through, as Python's does).
pub fn name_re() -> &'static Regex {
    static NAME: OnceLock<Regex> = OnceLock::new();
    NAME.get_or_init(|| Regex::new(r"^/p/([a-z0-9-]{1,40})\n?\z").expect("a valid pattern"))
}

/// `page()`: the page named `name`.
pub fn page(name: &str) -> Vec<u8> {
    format!("<!doctype html><meta charset='utf-8'><title>{TITLE}{name}</title><p>{name}</p>").into_bytes()
}

/// Serves /p/<name> on 127.0.0.1 (HTTP/1.1) with the title "Thoron session test <name>"; stopped when dropped.
pub struct PageServer {
    server: http::Server,
    pub port: u16,
    /// `http://127.0.0.1:<port>/p/`: a page's address is this and its name.
    pub base: String,
}

impl PageServer {
    /// Serving on `port` (0: a free one) from now on.
    pub fn start(port: u16) -> Result<PageServer> {
        // the server's handle_error() does nothing: a browser that closes drops its connections
        let handling = http::Handling {
            protocol: Protocol::Http11,
            quiet_errors: true,
            ..http::Handling::default()
        };
        let server = http::Server::start_handling(port, handling, |request, reply| {
            if http::unsupported(request, reply, &["GET"]) {
                return;
            }
            let name = name_re().captures(&request.path).map(|m| m[1].to_string());
            let body = name.as_deref().map(page).unwrap_or_else(|| b"not found".to_vec());
            reply.send_response(if name.is_some() { 200 } else { 404 });
            reply.send_header(
                "Content-Type",
                if name.is_some() {
                    "text/html; charset=utf-8"
                } else {
                    "text/plain"
                },
            );
            reply.send_header("Content-Length", &body.len().to_string());
            reply.send_header("Cache-Control", "no-store");
            if reply.end_headers().is_ok() {
                let _ = reply.write(&body);
            }
        })?;
        let port = server.port();
        Ok(PageServer {
            server,
            port,
            base: format!("http://127.0.0.1:{port}/p/"),
        })
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}
