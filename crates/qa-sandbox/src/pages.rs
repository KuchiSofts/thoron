// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The pages of thoron-qa's `session_golden::PageServer` (/p/<name>, titled "Thoron session test <name>"), served
//! inside the Sandbox: `thoron-qa-sandbox-inside serve-pages <port>...` serves them on each port for two hours
//! (`--seconds` for less), as the page server script the Python checks wrote into the Sandbox did with Python's own
//! files. The import checks open a browser on them, so that its session holds pages that can be told apart.

use std::io::Write;

use thoron_qa::session_golden::PageServer;

use crate::shared::Inside;

/// How long the pages are served when nothing else is said: the Python page server's `time.sleep(7200)`.
pub const SECONDS: f64 = 7200.0;

/// What runs inside the Sandbox: `serve-pages`.
pub const INSIDE: &[Inside] = &[("serve-pages", serve_pages)];

/// `serve-pages <port>... [--seconds <s>]`: the named pages on 127.0.0.1 at each port, until the time is up.
pub fn serve_pages(argv: &[String]) -> u8 {
    serve_pages_to(argv, &mut std::io::stderr())
}

/// [`serve_pages`] with its mistakes written to `err`.
pub fn serve_pages_to(argv: &[String], err: &mut dyn Write) -> u8 {
    let mut ports = Vec::new();
    let mut seconds = SECONDS;
    let mut words = argv.iter();
    while let Some(word) = words.next() {
        if word == "--seconds" {
            match words.next().and_then(|s| thoron_common::python::float(s)) {
                Some(value) if value >= 0.0 => seconds = value,
                _ => return usage(err),
            }
        } else {
            match word.parse::<u16>() {
                Ok(port) => ports.push(port),
                Err(_) => return usage(err),
            }
        }
    }
    if ports.is_empty() {
        return usage(err);
    }
    let mut servers = Vec::new();
    for port in ports {
        match PageServer::start(port) {
            Ok(server) => servers.push(server),
            Err(e) => {
                let _ = writeln!(err, "{}: {e}", e.kind());
                return 1;
            }
        }
    }
    thoron_qa::py::sleep(seconds);
    for server in &mut servers {
        server.shutdown();
    }
    0
}

fn usage(err: &mut dyn Write) -> u8 {
    let _ = writeln!(
        err,
        "usage: thoron-qa-sandbox-inside serve-pages <port>... [--seconds <s>]"
    );
    2
}
