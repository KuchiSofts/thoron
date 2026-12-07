// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts of `thoron-qa-adblock-engine adblock-strict-check` (native ad blocking, strict blocking: a page the lists
//! block is not opened, ROADMAP P5.37) that other checks use: the plain test host, the hosts of the badware list's page
//! rules, and the local server that stands in for those hosts and records what each was asked.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};

use indexmap::IndexMap;
use regex::Regex;

use crate::adblock_cosmetic_check::{NOT_FOR_REPORTS, WARM_HTML};
use crate::adblock_earlyhints_check::lines_by_list;
use crate::error::Result;
use crate::http::{self, Protocol, Responder};

/// A host no list blocks: its /go sends on to the blocked host.
pub const PLAIN_HOST: &str = "plain-strict.test";

/// `PAGE_RULE`: a rule that blocks a whole host's pages, `||host^$doc` (or `$document`, `$all`).
pub fn page_rule() -> &'static Regex {
    static RULE: OnceLock<Regex> = OnceLock::new();
    RULE.get_or_init(|| {
        Regex::new(r"^\|\|([a-z0-9-]+(?:\.[a-z0-9-]+)+)\^\$(doc|document|all)$").expect("a valid pattern")
    })
}

/// `page_hosts()`: the first `$doc` (or `$document`) and the first `$all` rule of uBlock Origin's badware list
/// that name a whole host and nothing more: {"doc": host, "all": host}, in the order they were found.
pub fn page_hosts(lists_text: &str) -> IndexMap<String, String> {
    let mut found = IndexMap::new();
    for (list, line) in lines_by_list(lists_text) {
        if list != "ublock-badware" {
            continue;
        }
        if let Some(m) = page_rule().captures(line) {
            let host = &m[1];
            if NOT_FOR_REPORTS.iter().any(|word| host.contains(word)) {
                continue;
            }
            let kind = if &m[2] == "all" { "all" } else { "doc" };
            found.entry(kind.to_string()).or_insert_with(|| host.to_string());
        }
    }
    found
}

fn send(reply: &mut Responder, status: u16, body: &[u8], headers: &[(&str, &str)]) {
    reply.send_response(status);
    reply.send_header("Content-Type", "text/html; charset=utf-8");
    reply.send_header("Content-Length", &body.len().to_string());
    reply.send_header("Cache-Control", "no-store");
    for (name, value) in headers {
        reply.send_header(name, value);
    }
    if reply.end_headers().is_ok() {
        let _ = reply.write(body);
    }
}

/// The local server for the test hosts (HTTP/1.1): the warm-up page on 127.0.0.1, a plain page on every host,
/// and on [`PLAIN_HOST`] /go a redirect to the blocked host (`hosts["host"]`). It records each (host, path) the
/// test hosts were asked for; stopped when dropped.
pub struct Server {
    server: http::Server,
    pub port: u16,
    asked: Arc<Mutex<BTreeSet<(String, String)>>>,
}

impl Server {
    /// Serving from now on; `hosts` are the check's hosts by role ("host" is the ad host).
    pub fn start(hosts: &IndexMap<String, String>) -> Result<Server> {
        let asked: Arc<Mutex<BTreeSet<(String, String)>>> = Arc::default();
        let mut names: BTreeSet<String> = hosts.values().cloned().collect();
        names.insert(PLAIN_HOST.to_string());
        let ad_host = hosts.get("host").cloned();
        let seen = asked.clone();
        let server = http::Server::start_with(0, Protocol::Http11, move |request, reply| {
            if http::unsupported(request, reply, &["GET"]) {
                return;
            }
            let host = request.header("Host").unwrap_or("");
            let name = host.split(':').next().unwrap_or("");
            let path = request.path.split('?').next().unwrap_or("");
            if name == "127.0.0.1" && path == "/warm.html" {
                send(reply, 200, WARM_HTML.as_bytes(), &[]);
                return;
            }
            if names.contains(name) && path != "/favicon.ico" {
                seen.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert((name.to_string(), path.to_string()));
            }
            if name == PLAIN_HOST && path == "/go" {
                // hosts["host"]: without it the handler raises KeyError and the connection closes unanswered
                match &ad_host {
                    Some(ad_host) => send(reply, 302, b"", &[("Location", &format!("http://{ad_host}/page"))]),
                    None => reply.fail("KeyError: 'host'"),
                }
            } else {
                send(reply, 200, b"<!doctype html><title>plain</title><p>a page</p>", &[]);
            }
        })?;
        let port = server.port();
        Ok(Server { server, port, asked })
    }

    /// Each (host, path) the test hosts were asked for (a favicon aside).
    pub fn asked(&self) -> BTreeSet<(String, String)> {
        self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Stops serving (dropping it does too).
    pub fn shutdown(&mut self) {
        self.server.shutdown();
    }
}
