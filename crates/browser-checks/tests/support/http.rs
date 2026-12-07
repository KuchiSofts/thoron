// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! A small HTTP client for the tests and the stand-in browsers: one request to the local server, as urllib sends
//! it (HTTP/1.1, "Connection: close"), and its status and body.

#![allow(dead_code)]

use std::io::{self, Read, Write};
use std::net::TcpStream;

/// `method url` with `body`: the status code and the body of the answer.
pub fn request(method: &str, url: &str, body: Option<&[u8]>) -> io::Result<(u16, Vec<u8>)> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not an http URL"))?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    let mut stream = TcpStream::connect(host)?;
    let mut head = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: test\r\nConnection: close\r\n");
    if let Some(body) = body {
        head.push_str(&format!(
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    if let Some(body) = body {
        stream.write_all(body)?;
    }
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    let split = answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no end of the headers"))?;
    let status = String::from_utf8_lossy(&answer[..split])
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no status"))?;
    Ok((status, answer[split + 4..].to_vec()))
}

/// GET `url`: its body, or an error for a status that is not 2xx (as urlopen raises HTTPError).
pub fn get(url: &str) -> io::Result<Vec<u8>> {
    match request("GET", url, None)? {
        (200..=299, body) => Ok(body),
        (status, _) => Err(io::Error::other(format!("HTTP Error {status}"))),
    }
}

/// Raw bytes sent to `127.0.0.1:port`, and all the server answered before it closed.
pub fn raw(port: u16, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.write_all(bytes)?;
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer)?;
    Ok(answer)
}
