// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The local page server: answers as `BaseHTTPRequestHandler` writes them, a connection kept open for HTTP/1.1
//! and closed after one request for HTTP/1.0.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use crate::server::{self, Protocol, Server};

fn start(protocol: Protocol) -> Server {
    Server::start(protocol, |request, reply| {
        if request.method != "GET" {
            return reply.unsupported(&request.method);
        }
        let body = format!("{} {}", server::host_name(request), server::path_only(request));
        server::send(reply, 200, "text/plain", body.as_bytes(), true, &[]);
    })
    .unwrap()
}

/// One answer read from the connection: its status line, its headers and its body.
fn answer(reader: &mut BufReader<TcpStream>) -> (String, Vec<String>, String) {
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let status = line.trim_end().to_string();
    let mut headers = Vec::new();
    let mut length = 0;
    loop {
        line.clear();
        reader.read_line(&mut line).unwrap();
        let text = line.trim_end().to_string();
        if text.is_empty() {
            break;
        }
        if let Some(n) = text.strip_prefix("Content-Length: ") {
            length = n.parse().unwrap();
        }
        headers.push(text);
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (status, headers, String::from_utf8(body).unwrap())
}

fn connect(port: u16) -> (TcpStream, BufReader<TcpStream>) {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let reader = BufReader::new(stream.try_clone().unwrap());
    (stream, reader)
}

#[test]
fn http_1_1_keeps_the_connection_for_the_next_request() {
    let mut server = start(Protocol::Http11);
    let (mut stream, mut reader) = connect(server.port());
    stream
        .write_all(b"GET /one?x=1 HTTP/1.1\r\nHost: page.test:8080\r\n\r\n")
        .unwrap();
    let (status, headers, body) = answer(&mut reader);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(headers[0], "Server: BaseHTTP/0.6 thoron-qa");
    assert!(headers[1].starts_with("Date: "));
    assert_eq!(
        &headers[2..],
        [
            "Content-Type: text/plain",
            "Content-Length: 14",
            "Cache-Control: no-store"
        ]
    );
    assert_eq!(body, "page.test /one");
    stream
        .write_all(b"GET /two HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
        .unwrap();
    assert_eq!(answer(&mut reader).2, "127.0.0.1 /two");
    // a request that asks for the end of the connection ends it
    stream
        .write_all(b"GET /three HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .unwrap();
    assert_eq!(answer(&mut reader).2, "x /three");
    let mut rest = Vec::new();
    assert_eq!(reader.read_to_end(&mut rest).unwrap(), 0);
    server.shutdown();
}

#[test]
fn http_1_0_answers_one_request_a_connection() {
    let server = start(Protocol::Http10);
    let (mut stream, mut reader) = connect(server.port());
    stream.write_all(b"GET /a HTTP/1.1\r\nHost: h\r\n\r\n").unwrap();
    let (status, _, body) = answer(&mut reader);
    assert_eq!(status, "HTTP/1.0 200 OK");
    assert_eq!(body, "h /a");
    let mut rest = Vec::new();
    assert_eq!(reader.read_to_end(&mut rest).unwrap(), 0);
}

#[test]
fn a_method_without_its_handler_is_refused_as_python_refuses_it() {
    let server = start(Protocol::Http11);
    let (mut stream, mut reader) = connect(server.port());
    stream
        .write_all(b"POST /x HTTP/1.1\r\nHost: h\r\nContent-Length: 2\r\n\r\nok")
        .unwrap();
    let (status, headers, body) = answer(&mut reader);
    assert_eq!(status, "HTTP/1.1 501 Not Implemented");
    assert!(headers.contains(&"Connection: close".to_string()));
    assert!(body.contains("<p>Message: Unsupported method ('POST').</p>"));
    let mut rest = Vec::new();
    assert_eq!(reader.read_to_end(&mut rest).unwrap(), 0);
}

#[test]
fn the_client_of_thoron_qa_reads_its_answers() {
    let server = start(Protocol::Http11);
    let body = thoron_qa::http::get(&format!("http://127.0.0.1:{}/page.html?t=1", server.port()), 10.0).unwrap();
    assert_eq!(body, b"127.0.0.1 /page.html");
}
