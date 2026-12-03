// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `python3 -m http.server [port] --bind <address>`: the files of the current folder over HTTP, as the AppArmor
//! check's test machine serves the packages and the tools to the VM inside it (it ran Python's module there):
//! Python's `SimpleHTTPRequestHandler` ([`thoron_qa::static_files`]: folder listings, a folder's index.html, the
//! move to a folder's address with its `/`, If-Modified-Since, Python's error pages, the types of `mimetypes`
//! with the system's mime.types), each request answered on a thread of its own and written down on the error
//! stream as Python's server writes it.

use std::io::Write;
use std::path::{Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::http::{Handling, Server};
use thoron_qa::{py, static_files};

use crate::cli;

/// How `python3 -m http.server` answers: a `SimpleHTTPRequestHandler`, which logs.
const HANDLING: Handling = Handling {
    log: true,
    ..static_files::SIMPLE
};

/// Serves `root` on `address`:`port` until the program is ended.
pub fn serve(root: &Path, address: &str, port: u16, out: &mut dyn Write) -> std::io::Result<()> {
    let directory = root.to_path_buf();
    let server = Server::start_handling_at(address, port, HANDLING, move |request, reply| {
        let head_only = request.method == "HEAD";
        static_files::serve(
            &request.path,
            &directory,
            &static_files::EXTENSIONS,
            head_only,
            &request.headers,
            reply,
        );
    })?;
    // test(): the address as a URL shows it ("[::]" for one of IPv6)
    let shown = if address.contains(':') {
        format!("[{address}]")
    } else {
        address.to_string()
    };
    let port = server.port();
    // Python's print() reaches a terminal at once; into a file or a pipe it waits in a buffer that the end by a
    // signal (as the check ends the server) throws away, so the line is never there
    if std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        let _ = writeln!(
            out,
            "Serving HTTP on {address} port {port} (http://{shown}:{port}/) ..."
        );
        let _ = out.flush();
    }
    loop {
        std::thread::park();
    }
}

pub fn cli(argv: &[String], out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    // the port comes first, as `python3 -m http.server 18099 --bind 0.0.0.0` has it
    let (port, rest) = match argv.first() {
        Some(first) if !first.starts_with('-') => (first.clone(), &argv[1..]),
        _ => ("8000".to_string(), argv),
    };
    let opts = [
        Opt::new("--bind", Kind::Text).help("the address to listen on (default: every address)"),
        Opt::new("--directory", Kind::Text).help("the folder to serve (default: the current one)"),
    ];
    let prog = format!("{} http-server [port]", cli::PROGRAM);
    let description = "The files of a folder over HTTP (python3 -m http.server), as the AppArmor check's test machine \
                       serves them to the VM inside it.";
    let a = match cli::parse(&prog, description, &opts, rest, out, err) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let Some(port) = py::int(&port).and_then(|p| u16::try_from(p).ok()) else {
        let usage = thoron_common::pyargs::usage(&prog, &opts, None);
        let text = format!("argument port: invalid int value: {}", crate::machine::repr(&port));
        return cli::error(&usage, &prog, &text, err);
    };
    let root = match a.get("--directory") {
        Some(folder) => PathBuf::from(folder),
        None => std::env::current_dir().unwrap_or_default(),
    };
    // no --bind: every address, of IPv6 and IPv4 (Python binds "::" then)
    match serve(&root, a.get("--bind").unwrap_or("::"), port, out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
            1
        }
    }
}
