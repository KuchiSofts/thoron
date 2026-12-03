// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The local web server (HTTP/1.0 and HTTP/1.1 as Python's answers) and what the checks share in common.rs.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use serde_json::json;

use crate::common::*;
use crate::server::{Protocol, Server};

fn exchange(port: u16, requests: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(requests.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

fn answering(protocol: Protocol) -> Server {
    Server::start(protocol, &["GET", "POST"], |request, reply| {
        let body = format!("{} {} {}", request.method, request.path, request.body.len());
        reply.send_response(200);
        reply.send_header("Content-Type", "text/plain");
        reply.send_header("Content-Length", &body.len().to_string());
        reply.end_headers().unwrap();
        reply.write(body.as_bytes()).unwrap();
    })
    .unwrap()
}

#[test]
fn an_http_10_server_answers_one_request_a_connection() {
    let server = answering(Protocol::Http10);
    let out = exchange(
        server.port(),
        "GET /a?b=1 HTTP/1.1\r\nHost: x\r\n\r\nGET /second HTTP/1.1\r\nHost: x\r\n\r\n",
    );
    assert!(out.starts_with("HTTP/1.0 200 OK\r\n"), "{out}");
    assert!(out.ends_with("GET /a?b=1 0"), "{out}");
    assert!(!out.contains("/second"));
}

#[test]
fn an_http_11_server_keeps_the_connection_for_the_next_request() {
    let server = answering(Protocol::Http11);
    let out = exchange(
        server.port(),
        "POST /r HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabcGET /second HTTP/1.1\r\nHost: x\r\n\r\n",
    );
    assert_eq!(out.matches("HTTP/1.1 200 OK\r\n").count(), 2, "{out}");
    assert!(out.contains("POST /r 3"), "{out}");
    assert!(out.ends_with("GET /second 0"), "{out}");
    // a request of HTTP/1.0 ends its connection
    let out = exchange(server.port(), "GET /a HTTP/1.0\r\n\r\nGET /b HTTP/1.0\r\n\r\n");
    assert_eq!(out.matches("HTTP/1.1 200 OK").count(), 1, "{out}");
}

#[test]
fn a_method_the_handler_has_not_is_refused_as_python_does() {
    let server = answering(Protocol::Http10);
    let out = exchange(server.port(), "PUT /x HTTP/1.1\r\n\r\n");
    assert!(out.starts_with("HTTP/1.0 501 Unsupported method ('PUT')\r\n"), "{out}");
    assert!(out.contains("Connection: close\r\n"));
    assert!(out.contains("<p>Error code explanation: 501 - Server does not support this operation.</p>"));
}

#[test]
fn early_hints_go_out_before_the_answer() {
    let server = Server::start(Protocol::Http11, &["GET"], |_, reply| {
        let hints = crate::earlyhints::early_hints("http://a.test/x.js", "http://b.test/y.css");
        reply.write(&hints).unwrap();
        reply.flush().unwrap();
        reply.send(200, &[("Content-Length", "2")], b"ok").unwrap();
    })
    .unwrap();
    let out = exchange(
        server.port(),
        "GET /page.html HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(
        out.starts_with("HTTP/1.1 103 Early Hints\r\nLink: <http://a.test/x.js>"),
        "{out}"
    );
    assert!(out.contains("\r\n\r\nHTTP/1.1 200 OK\r\n"), "{out}");
    assert!(out.ends_with("\r\n\r\nok"));
}

#[test]
fn a_websocket_handshake_is_answered_and_held_until_the_page_closes_it() {
    let out = {
        let server = Server::start(Protocol::Http10, &["GET"], |request, reply| {
            reply.send_response_message(101, Some("Switching Protocols"));
            reply.send_header("Upgrade", "websocket");
            let key = request.header("Sec-WebSocket-Key").unwrap_or("");
            reply.send_header("Sec-WebSocket-Accept", &crate::worker::websocket_accept(key));
            reply.end_headers().unwrap();
            reply.drain(10.0);
        })
        .unwrap();
        exchange(
            server.port(),
            "GET /s HTTP/1.1\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\nbytes",
        )
    };
    assert!(out.starts_with("HTTP/1.0 101 Switching Protocols\r\n"), "{out}");
    assert!(out.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
}

#[test]
fn addresses_are_split_as_urllib_splits_them() {
    assert_eq!(
        urlsplit("/clean.html?a=1&b=2"),
        ("/clean.html".into(), "a=1&b=2".into())
    );
    assert_eq!(urlsplit("/hop"), ("/hop".into(), String::new()));
    assert_eq!(urlsplit("/p?q#frag"), ("/p".into(), "q".into()));
    assert_eq!(
        urlsplit("http://with-hop.com/landed.js?from=x"),
        ("/landed.js".into(), "from=x".into())
    );
    assert_eq!(urlsplit("http://host.test"), (String::new(), String::new()));
}

#[test]
fn a_query_value_is_read_as_parse_qs_reads_it() {
    assert_eq!(query_value("to=far-script&x=1", "to").as_deref(), Some("far-script"));
    assert_eq!(
        query_value("to=http%3A%2F%2Fa.test%2F%3Fq%3D1+2", "to").as_deref(),
        Some("http://a.test/?q=1 2")
    );
    assert_eq!(query_value("to=&to=second", "to").as_deref(), Some("second"));
    assert_eq!(query_value("n=3", "to"), None);
    assert_eq!(unquote_plus("%e2%82%ac%zz%"), "\u{20ac}%zz%");
}

#[test]
fn the_pages_json_is_read_or_its_default_taken() {
    assert_eq!(loads_or(&json!(""), "{}").unwrap(), json!({}));
    assert_eq!(loads_or(&json!(null), "[]").unwrap(), json!([]));
    assert_eq!(loads_or(&json!("{\"a\": 1}"), "{}").unwrap(), json!({"a": 1}));
    let refused = loads_or(&json!(5), "{}").unwrap_err();
    assert_eq!(
        refused,
        thoron_qa::Error::Value("the JSON object must be str, bytes or bytearray, not int".into())
    );
}

#[test]
fn a_stop_ends_as_python_ends() {
    let mut err = Vec::new();
    assert_eq!(ended(&mut err, Stop::Exit("lists.txt has no rule".into())), 1);
    assert_eq!(String::from_utf8(err).unwrap(), "lists.txt has no rule\n");
    let mut err = Vec::new();
    assert_eq!(ended(&mut err, Stop::Error(thoron_qa::Error::Runtime("x".into()))), 1);
    assert_eq!(String::from_utf8(err).unwrap(), "RuntimeError: x\n");
}

#[test]
fn the_settings_call_allows_ads_on_one_site() {
    assert_eq!(
        allow_call("ads.example"),
        "chrome.send('setCategoryPermissionForPattern', [\"ads.example\", \"\", \"ads\", \"allow\", false])"
    );
    assert_eq!(summary("X", &[]), "X CHECK: PASSED");
    assert_eq!(
        summary("X", &["a".into(), "b".into()]),
        "X CHECK: FAILED (2 problem(s))"
    );
}
