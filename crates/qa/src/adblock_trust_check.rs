// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of tools/qa/adblock_trust_check.py (native ad blocking, "Allow custom filters requiring trust" for My
//! filters, ROADMAP P5.48) that other checks use: the local server with its one plain page.

use crate::error::Result;
use crate::http::{self, Protocol};

/// The page the server answers every GET with.
pub const PAGE: &str = "<!doctype html><title>Thoron trust check</title><p>trust</p>";

/// A local server (HTTP/1.1) that answers every GET with [`PAGE`]; stopped when dropped.
pub struct Server {
    server: http::Server,
    pub port: u16,
}

impl Server {
    /// Serving from now on.
    pub fn start() -> Result<Server> {
        let server = http::Server::start_with(0, Protocol::Http11, |request, reply| {
            if http::unsupported(request, reply, &["GET"]) {
                return;
            }
            let body = PAGE.as_bytes();
            reply.send_response(200);
            reply.send_header("Content-Type", "text/html; charset=utf-8");
            reply.send_header("Content-Length", &body.len().to_string());
            reply.send_header("Cache-Control", "no-store");
            if reply.end_headers().is_ok() {
                let _ = reply.write(body);
            }
        })?;
        let port = server.port();
        Ok(Server { server, port })
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}
