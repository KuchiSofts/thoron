// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of `thoron-qa-adblock-lists adblock-trust-check` (native ad blocking, "Allow custom filters requiring
//! trust" for My filters, ROADMAP P5.48) that other checks use: the local server with its one plain page.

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
        Server::start_with(Vec::new())
    }

    /// [`Server::start`], but a GET of one of `extra`'s paths gets that file instead: `(path, content type, body)`
    /// (a check's own files, such as a web app's manifest and icon).
    pub fn start_with(extra: Vec<(String, String, Vec<u8>)>) -> Result<Server> {
        // do_GET alone, and the body (a GET has none) left unread, as the Python handler leaves it
        let handling = http::Handling {
            protocol: Protocol::Http11,
            methods: Some(&["GET"]),
            read_body: false,
            ..http::Handling::default()
        };
        let server = http::Server::start_handling(0, handling, move |request, reply| {
            let file = extra.iter().find(|(path, _, _)| *path == request.path);
            let (kind, body) = match file {
                Some((_, kind, body)) => (kind.as_str(), body.as_slice()),
                None => ("text/html; charset=utf-8", PAGE.as_bytes()),
            };
            reply.send_response(200);
            reply.send_header("Content-Type", kind);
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
