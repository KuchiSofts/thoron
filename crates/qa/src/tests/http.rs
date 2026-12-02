// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Local HTTP: the client against the server, as urlopen and BaseHTTPRequestHandler talk.

use std::io::Write;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::json;

use crate::error::Error;
use crate::http::*;

#[test]
fn test_urls_are_taken_apart() {
    assert_eq!(
        parse_url("http://127.0.0.1:9222/json/new?chrome://settings/").unwrap(),
        Url {
            host: "127.0.0.1".into(),
            port: 9222,
            target: "/json/new?chrome://settings/".into()
        }
    );
    assert_eq!(parse_url("http://a.example?x=1").unwrap().target, "/?x=1");
    assert_eq!(parse_url("http://a.example").unwrap().port, 80);
    assert!(matches!(parse_url("ftp://a.example/"), Err(Error::Value(_))));
}

#[test]
fn test_the_date_is_email_utils_formatdate() {
    assert_eq!(http_date(UNIX_EPOCH), "Thu, 01 Jan 1970 00:00:00 GMT");
    assert_eq!(
        http_date(UNIX_EPOCH + Duration::from_secs(1_796_301_296)),
        "Thu, 03 Dec 2026 12:34:56 GMT"
    );
}

#[test]
fn test_get_put_and_the_request_the_server_sees() {
    let server = Server::start(|request, reply| {
        let body = json!({"method": request.method, "path": request.path, "length": request.header("content-length")});
        let _ = reply.send(
            200,
            &[("Content-Type", "application/json")],
            crate::py::dumps(&body).as_bytes(),
        );
    })
    .unwrap();
    let base = server.base();
    assert!(base.starts_with("http://127.0.0.1:"));
    let got = get_json(&format!("{base}/json/version"), 5.0).unwrap();
    assert_eq!(got, json!({"method": "GET", "path": "/json/version", "length": null}));
    let put = put_json(&format!("{base}/json/new?chrome://settings/"), 5.0).unwrap();
    assert_eq!(
        put,
        json!({"method": "PUT", "path": "/json/new?chrome://settings/", "length": "0"})
    );
}

#[test]
fn test_an_error_status_is_an_os_error_and_the_answer_is_still_there() {
    let server = Server::start(|_, reply| {
        let _ = reply.send_error(404, None);
    })
    .unwrap();
    let url = format!("{}/missing", server.base());
    match get(&url, 5.0) {
        Err(Error::Os(text)) => assert_eq!(text, "HTTP Error 404: Not Found"),
        other => panic!("{other:?}"),
    }
    let reply = fetch("GET", &url, None, &[], 5.0).unwrap();
    assert_eq!(reply.status, 404);
    assert!(String::from_utf8_lossy(&reply.body).contains("<p>Error code: 404</p>"));
    assert_eq!(reply.header("content-type"), Some("text/html;charset=utf-8"));
}

#[test]
fn test_a_chunked_answer_and_early_hints_are_read() {
    let server = Server::start(|_, reply| {
        let stream = reply.stream();
        let _ = stream.write_all(b"HTTP/1.1 103 Early Hints\r\nLink: </a.css>; rel=preload\r\n\r\n");
        let _ =
            stream.write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n");
    })
    .unwrap();
    assert_eq!(get(&format!("{}/", server.base()), 5.0).unwrap(), b"abcde");
}

#[test]
fn test_a_post_body_reaches_the_handler() {
    let server = Server::start(|request, reply| {
        let _ = reply.send(200, &[], &request.body);
    })
    .unwrap();
    let reply = fetch(
        "POST",
        &format!("{}/result", server.base()),
        Some(b"{\"ok\": 1}"),
        &[],
        5.0,
    )
    .unwrap();
    assert_eq!(reply.body, b"{\"ok\": 1}");
    assert_eq!(reply.header("Server"), Some("BaseHTTP/0.6 thoron-qa"));
}

#[test]
fn test_nothing_listens_after_shutdown() {
    let mut server = Server::start(|_, reply| {
        let _ = reply.send(200, &[], b"x");
    })
    .unwrap();
    let url = format!("{}/", server.base());
    assert_eq!(get(&url, 5.0).unwrap(), b"x");
    server.shutdown();
    assert!(get(&url, 2.0).unwrap_err().is_os());
}
