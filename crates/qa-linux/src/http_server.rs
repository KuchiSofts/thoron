// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `python3 -m http.server [port] --bind <address>`: the files of the current folder over HTTP, as the AppArmor
//! check's test machine serves the packages and the tools to the VM inside it (it ran Python's module there). Each
//! request is answered on a thread of its own and written down on the error stream, as Python's server does.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};

use thoron_common::pyargs::{Kind, Opt};
use thoron_qa::http::{http_date, reason};
use thoron_qa::py;

use crate::cli;

/// The file a request's path names under `root`, without its query; None for a path that leaves it.
pub fn file_of(root: &Path, path: &str) -> Option<PathBuf> {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let path = py::unquote(path);
    let mut out = root.to_path_buf();
    for part in Path::new(&path).components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::RootDir | Component::CurDir => {}
            _ => return None,
        }
    }
    Some(out)
}

/// The type a file is served as, by its ending (Python's `mimetypes` for the files the check serves).
pub fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "sh" => "application/x-sh",
        "tar" => "application/x-tar",
        "deb" => "application/vnd.debian.binary-package",
        "xz" => "application/x-xz",
        "html" | "htm" => "text/html",
        "txt" => "text/plain",
        "json" => "application/json",
        _ => "application/octet-stream",
    }
}

fn answer(stream: &mut TcpStream, root: &Path, err: &mut dyn Write) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
    }
    let request = line.trim_end().to_string();
    let parts: Vec<&str> = request.split(' ').collect();
    let (method, path) = (
        parts.first().copied().unwrap_or(""),
        parts.get(1).copied().unwrap_or("/"),
    );
    let peer = stream.peer_addr().map(|a| a.ip().to_string()).unwrap_or_default();
    let file = file_of(root, path).filter(|f| f.is_file());
    let status = match (method, &file) {
        ("GET" | "HEAD", Some(_)) => 200,
        ("GET" | "HEAD", None) => 404,
        _ => 501,
    };
    let _ = writeln!(err, "{peer} - - \"{request}\" {status} -");
    let date = http_date(std::time::SystemTime::now());
    if status != 200 {
        let body = format!("<html><body><h1>{status} {}</h1></body></html>\n", reason(status));
        write!(
            stream,
            "HTTP/1.0 {status} {}\r\nServer: SimpleHTTP/0.6\r\nDate: {date}\r\nConnection: close\r\n\
             Content-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n",
            reason(status),
            body.len()
        )?;
        if method != "HEAD" {
            stream.write_all(body.as_bytes())?;
        }
        return Ok(());
    }
    let file = file.unwrap_or_default();
    let mut data = File::open(&file)?;
    let size = data.metadata()?.len();
    write!(
        stream,
        "HTTP/1.0 200 OK\r\nServer: SimpleHTTP/0.6\r\nDate: {date}\r\nContent-type: {}\r\nContent-Length: {size}\r\n\r\n",
        content_type(&file)
    )?;
    if method == "GET" {
        io::copy(&mut data, stream)?;
    }
    stream.flush()
}

/// Serves `root` on `address`:`port` until the program is ended.
pub fn serve(root: &Path, address: &str, port: u16, out: &mut dyn Write) -> io::Result<()> {
    let listener = TcpListener::bind((address, port))?;
    let port = listener.local_addr()?.port();
    let _ = writeln!(
        out,
        "Serving HTTP on {address} port {port} (http://{address}:{port}/) ..."
    );
    let _ = out.flush();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let _ = answer(&mut stream, &root, &mut io::stderr());
        });
    }
    Ok(())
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
    match serve(&root, a.get("--bind").unwrap_or("0.0.0.0"), port, out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(err, "OSError: {}", thoron_qa::error::os_text(&e));
            1
        }
    }
}
