// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Local HTTP: the client against the server, as urlopen and BaseHTTPRequestHandler talk.

use std::io::Write;
use std::time::{Duration, UNIX_EPOCH};

use thoron_common::pyjson::json;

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

/// Each request's answer on one connection: its status line and body (by its Content-Length).
fn answers(port: u16, requests: &[&str]) -> Vec<(String, Vec<u8>)> {
    use std::io::{BufRead, BufReader, Read};
    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);
    let mut out = Vec::new();
    for request in requests {
        writer.write_all(request.as_bytes()).unwrap();
        let mut status = String::new();
        if reader.read_line(&mut status).unwrap_or(0) == 0 {
            break;
        }
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
        }
        let mut body = vec![0u8; length];
        reader.read_exact(&mut body).unwrap();
        out.push((status.trim_end().to_string(), body));
    }
    out
}

#[test]
fn test_an_http_1_1_server_keeps_the_connection_for_the_next_request() {
    let server = Server::start_with(0, Protocol::Http11, |request, reply| {
        let _ = reply.send(200, &[], request.path.as_bytes());
    })
    .unwrap();
    let got = answers(
        server.port(),
        &[
            "GET /a HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET /b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
            "GET /c HTTP/1.1\r\nHost: x\r\n\r\n",
        ],
    );
    assert_eq!(
        got,
        [
            ("HTTP/1.1 200 OK".to_string(), b"/a".to_vec()),
            ("HTTP/1.1 200 OK".to_string(), b"/b".to_vec())
        ]
    );
    // an HTTP/1.0 request, and an HTTP/1.0 server, close it after one answer
    let got = answers(
        server.port(),
        &["GET /d HTTP/1.0\r\n\r\n", "GET /e HTTP/1.1\r\nHost: x\r\n\r\n"],
    );
    assert_eq!(got, [("HTTP/1.1 200 OK".to_string(), b"/d".to_vec())]);
    let plain = Server::start(|request, reply| {
        let _ = reply.send(200, &[], request.path.as_bytes());
    })
    .unwrap();
    let got = answers(
        plain.port(),
        &[
            "GET /f HTTP/1.1\r\nHost: x\r\n\r\n",
            "GET /g HTTP/1.1\r\nHost: x\r\n\r\n",
        ],
    );
    assert_eq!(got, [("HTTP/1.0 200 OK".to_string(), b"/f".to_vec())]);
}

#[test]
fn test_a_method_without_a_handler_is_not_implemented() {
    let server = Server::start_with(0, Protocol::Http11, |request, reply| {
        if unsupported(request, reply, &["GET"]) {
            return;
        }
        let _ = reply.send(200, &[], b"ok");
    })
    .unwrap();
    let url = format!("{}/x", server.base());
    let reply = fetch("POST", &url, Some(b"{}"), &[], 5.0).unwrap();
    assert_eq!(
        (reply.status, reply.reason.as_str()),
        (501, "Unsupported method ('POST')")
    );
    assert_eq!(reply.header("Connection"), Some("close"));
    let body = String::from_utf8(reply.body).unwrap();
    assert!(body.contains("<p>Message: Unsupported method ('POST').</p>"));
    assert!(body.contains("<p>Error code explanation: 501 - Server does not support this operation.</p>"));
    assert_eq!(get(&url, 5.0).unwrap(), b"ok");
}

// The tests of the servers that qa-adblock-engine, qa-adblock-ui and qa-adblock-lists had of their own, kept
// here with the one server.

/// Writes `requests`, ends the sending side, and reads all that comes back (qa-adblock-engine's tests).
fn exchange(port: u16, requests: &str) -> String {
    use std::io::Read;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(requests.as_bytes()).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();
    let mut out = String::new();
    let _ = stream.read_to_string(&mut out);
    out
}

/// Writes `request` and reads all that comes back until the server closes the connection (qa-adblock-lists'
/// tests).
fn exchange_to_end(port: u16, request: &str) -> String {
    use std::io::Read;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

fn answering(protocol: Protocol) -> Server {
    Server::start_methods(protocol, &["GET", "POST"], |request, reply| {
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

/// The page server of qa-adblock-ui's tests: GET only, the host's name and the path answered.
fn page_server(protocol: Protocol) -> Server {
    Server::start_methods(protocol, &["GET"], |request, reply| {
        let host = request.header("Host").unwrap_or("").split(':').next().unwrap_or("");
        let body = format!("{host} {}", request.path.split('?').next().unwrap_or(""));
        reply.send_response(200);
        reply.send_header("Content-Type", "text/plain");
        reply.send_header("Content-Length", &body.len().to_string());
        reply.send_header("Cache-Control", "no-store");
        if reply.end_headers().is_ok() {
            let _ = reply.write(body.as_bytes());
        }
    })
    .unwrap()
}

/// One answer read from the connection: its status line, its headers and its body.
fn answer(reader: &mut std::io::BufReader<std::net::TcpStream>) -> (String, Vec<String>, String) {
    use std::io::{BufRead, Read};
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

fn connect(port: u16) -> (std::net::TcpStream, std::io::BufReader<std::net::TcpStream>) {
    let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let reader = std::io::BufReader::new(stream.try_clone().unwrap());
    (stream, reader)
}

#[test]
fn http_1_1_keeps_the_connection_for_the_next_request() {
    use std::io::Read;
    let mut server = page_server(Protocol::Http11);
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
    use std::io::Read;
    let server = page_server(Protocol::Http10);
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
    use std::io::Read;
    let server = page_server(Protocol::Http11);
    let (mut stream, mut reader) = connect(server.port());
    stream
        .write_all(b"POST /x HTTP/1.1\r\nHost: h\r\nContent-Length: 2\r\n\r\nok")
        .unwrap();
    let (status, headers, body) = answer(&mut reader);
    // Python puts the message in the status line (qa-adblock-ui's own server put the reason there)
    assert_eq!(status, "HTTP/1.1 501 Unsupported method ('POST')");
    assert!(headers.contains(&"Connection: close".to_string()));
    assert!(body.contains("<p>Message: Unsupported method ('POST').</p>"));
    let mut rest = Vec::new();
    assert_eq!(reader.read_to_end(&mut rest).unwrap(), 0);
}

#[test]
fn the_client_of_thoron_qa_reads_its_answers() {
    let server = page_server(Protocol::Http11);
    let body = get(&format!("http://127.0.0.1:{}/page.html?t=1", server.port()), 10.0).unwrap();
    assert_eq!(body, b"127.0.0.1 /page.html");
}

/// A server whose handler reads the body itself, as qa-adblock-lists' servers are.
fn unread(protocol: Protocol, handler: impl Fn(&Request, &mut Responder) + Send + Sync + 'static) -> Server {
    let handling = Handling {
        protocol,
        methods: Some(&["GET"]),
        read_body: false,
        ..Handling::default()
    };
    Server::start_handling(0, handling, handler).unwrap()
}

#[test]
fn test_the_server_answers_as_pythons_does() {
    let server = unread(Protocol::Http11, |request, reply| {
        let body = format!("{} {}", request.method, request.path);
        reply.send_response(200);
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(body.as_bytes());
        }
    });
    let port = server.port();
    // a kept connection: two answers, then the client's "close"
    let answer = exchange_to_end(
        port,
        "GET /a HTTP/1.1\r\nHost: x\r\n\r\nGET //b?c HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\nServer: "), "{answer}");
    assert!(answer.contains("GET /a") && answer.contains("GET /b?c"), "{answer}");
    // a method the handler has not: 501, and the connection closed
    let answer = exchange_to_end(port, "PUT / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(
        answer.starts_with("HTTP/1.1 501 Unsupported method ('PUT')\r\n"),
        "{answer}"
    );
    assert!(answer.contains("Connection: close\r\n"));
    // HTTP/1.0 asks for one answer only
    let answer = exchange_to_end(port, "GET /one HTTP/1.0\r\n\r\nGET /two HTTP/1.0\r\n\r\n");
    assert!(answer.contains("GET /one") && !answer.contains("GET /two"));
    // a request line of one word is HTTP/0.9: the error page comes without a status line
    let answer = exchange_to_end(port, "nonsense\r\n\r\n");
    assert!(answer.starts_with("<!DOCTYPE HTML>"), "{answer}");
    assert!(
        answer.contains("<p>Message: Bad request syntax ('nonsense').</p>"),
        "{answer}"
    );
    // so is a version Python refuses (it has not taken the version yet)
    let answer = exchange_to_end(port, "GET / HTTP/2.0\r\n\r\n");
    assert!(answer.starts_with("<!DOCTYPE HTML>"), "{answer}");
    assert!(answer.contains("<p>Error code: 505</p>"), "{answer}");
}

#[test]
fn test_an_http_1_0_server_answers_one_request_a_connection() {
    let server = unread(Protocol::Http10, |_, reply| {
        reply.send_response(200);
        if reply.end_headers().is_ok() {
            let _ = reply.write(b"page");
        }
    });
    let answer = exchange_to_end(server.port(), "GET / HTTP/1.1\r\nHost: x\r\n\r\nGET / HTTP/1.1\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.0 200 OK\r\n"));
    assert_eq!(answer.matches("HTTP/1.0 200").count(), 1);
    assert!(answer.ends_with("\r\n\r\npage"));
}

#[test]
fn test_headers_are_read_as_the_email_parser_reads_them() {
    let server = Server::start(|request, reply| {
        let seen: Vec<String> = request.headers.iter().map(|(k, v)| format!("{k}={v:?}")).collect();
        let _ = reply.send(200, &[], seen.join("|").as_bytes());
    })
    .unwrap();
    // a folded line goes on the header before it with its line end; white space after a value stays; a line
    // that is no header ends them (what follows it is not read as one)
    let out = exchange_to_end(
        server.port(),
        "GET / HTTP/1.0\r\nA:  one \r\n two\r\n\tthree\r\nB:\r\n x\r\n:no name\r\nC: c\r\nnot a header\r\nD: d\r\n\r\n",
    );
    let body = out.split("\r\n\r\n").nth(1).unwrap();
    assert_eq!(body, r#"A="one \r\n two\r\n\tthree"|B="x"|C="c""#);
}

#[test]
fn test_lines_too_long_and_too_many_headers_are_refused_as_python_refuses_them() {
    let server = Server::start(|_, reply| {
        let _ = reply.send(200, &[], b"ok");
    })
    .unwrap();
    let long = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(65536));
    let out = exchange(server.port(), &long);
    assert!(
        out.starts_with("HTTP/1.0 414 Request-URI Too Long\r\n"),
        "{}",
        &out[..40]
    );
    assert!(out.contains("<p>Error code explanation: 414 - URI is too long.</p>"));
    let out = exchange(
        server.port(),
        &format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(65536)),
    );
    assert!(out.starts_with("HTTP/1.0 431 Line too long\r\n"), "{}", &out[..40]);
    assert!(out.contains("<p>Error code explanation: 431 - got more than 65536 bytes when reading header line.</p>"));
    // 99 headers and the empty line are as many as Python reads
    let headers = |n: usize| (0..n).map(|i| format!("H{i}: v\r\n")).collect::<String>();
    let out = exchange_to_end(server.port(), &format!("GET / HTTP/1.1\r\n{}\r\n", headers(99)));
    assert!(out.starts_with("HTTP/1.0 200 OK\r\n"), "{}", &out[..40]);
    let out = exchange_to_end(server.port(), &format!("GET / HTTP/1.1\r\n{}\r\n", headers(100)));
    assert!(out.starts_with("HTTP/1.0 431 Too many headers\r\n"), "{}", &out[..40]);
    assert!(out.contains("<p>Error code explanation: 431 - got more than 100 headers.</p>"));
}

#[test]
fn test_a_head_request_gets_no_error_page_and_a_version_is_checked_as_python_checks_it() {
    let server = Server::start_methods(Protocol::Http11, &["GET"], |_, reply| {
        let _ = reply.send(200, &[], b"ok");
    })
    .unwrap();
    let out = exchange_to_end(server.port(), "HEAD / HTTP/1.1\r\n\r\n");
    assert!(out.starts_with("HTTP/1.1 501 Unsupported method ('HEAD')\r\n"), "{out}");
    assert!(out.ends_with("\r\n\r\n"), "{out}");
    let out = exchange_to_end(server.port(), "GET / HTTP/1.x\r\n\r\n");
    assert!(out.starts_with("<!DOCTYPE HTML>"), "{out}");
    assert!(
        out.contains("<p>Message: Bad request version ('HTTP/1.x').</p>"),
        "{out}"
    );
    let out = exchange_to_end(server.port(), "GET / HTTP/02.0\r\n\r\n");
    assert!(out.contains("<p>Message: Invalid HTTP version (02.0).</p>"), "{out}");
    let out = exchange_to_end(server.port(), "GET / x HTTP/1.1\r\n\r\n");
    assert!(
        out.starts_with("HTTP/1.1 400 Bad request syntax ('GET / x HTTP/1.1')\r\n"),
        "{out}"
    );
}

#[test]
fn test_a_body_left_to_the_handler_and_100_continue() {
    let server = unread(Protocol::Http11, |request, reply| {
        let length = request.header("Content-Length").and_then(crate::py::int).unwrap_or(0);
        let body = reply.read_body(length as usize).unwrap();
        let _ = reply.send(200, &[], &body);
    });
    let out = exchange_to_end(
        server.port(),
        "GET /a HTTP/1.1\r\nExpect: 100-continue\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi",
    );
    assert!(
        out.starts_with("HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\n"),
        "{out}"
    );
    assert!(out.ends_with("\r\n\r\nhi"), "{out}");
}

#[test]
fn test_a_head_is_written_as_latin_1_and_a_handler_that_gave_up_sends_nothing() {
    let server = Server::start(|request, reply| {
        if request.path == "/given-up" {
            reply.send_response(200);
            reply.abort();
            assert!(reply.end_headers().is_err());
            return;
        }
        let _ = reply.send(200, &[("X-Name", "caf\u{e9}")], b"ok");
    })
    .unwrap();
    use std::io::Read;
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port())).unwrap();
    stream.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
    let mut out = Vec::new();
    stream.read_to_end(&mut out).unwrap();
    assert!(out.windows(14).any(|w| w == b"X-Name: caf\xe9\r\n"));
    assert_eq!(exchange_to_end(server.port(), "GET /given-up HTTP/1.0\r\n\r\n"), "");
}

#[test]
fn test_what_a_handler_raised_is_reported_as_socketserver_reports_it() {
    let client: std::net::SocketAddr = "127.0.0.1:50123".parse().unwrap();
    let dashes = "-".repeat(40);
    assert_eq!(
        error_report(client, "ValueError: 'x' does not appear to be an IPv4 or IPv6 address"),
        format!(
            "{dashes}\nException occurred during processing of request from ('127.0.0.1', 50123)\nValueError: 'x' does \
             not appear to be an IPv4 or IPv6 address\n{dashes}\n"
        )
    );
    let reset = if cfg!(windows) {
        std::io::Error::from_raw_os_error(10054)
    } else {
        std::io::Error::from_raw_os_error(104)
    };
    let want = if cfg!(windows) {
        "ConnectionResetError: [WinError 10054] An existing connection was forcibly closed by the remote host"
    } else {
        "ConnectionResetError: [Errno 104] Connection reset by peer"
    };
    assert_eq!(raised_by(&reset), want);
    // the handler that raised sends nothing, and the connection ends
    let server = Server::start(|_, reply| {
        reply.send_response(200);
        reply.fail("KeyError: 'host'");
        assert!(reply.end_headers().is_err());
    })
    .unwrap();
    assert_eq!(exchange_to_end(server.port(), "GET / HTTP/1.0\r\n\r\n"), "");
}

#[test]
fn the_servers_set_reuse_address_as_their_python_classes_did() {
    // a port another server with SO_REUSEADDR listens on: on Windows a server with it too still binds it (as a
    // second HTTPServer did there), one without it does not; on Linux neither does
    let taken = thoron_common::net::tcp_server(std::net::SocketAddr::from(([127, 0, 0, 1], 0)), true).unwrap();
    let port = taken.local_addr().unwrap().port();
    let plain = Server::start_tcp_reuse("127.0.0.1", port, false, |_| {});
    assert_eq!(plain.err().map(|e| e.kind()), Some(std::io::ErrorKind::AddrInUse));
    let reusing = Server::start_tcp_at("127.0.0.1", port, |_| {});
    assert_eq!(reusing.is_ok(), cfg!(windows));
    // the other socket closed first, so the server's own stop reaches it
    drop(taken);
    drop(reusing);
    // the plain ThreadingTCPServer still answers as the others do
    let server = Server::start_without_reuse(|_, reply| {
        reply.send_response(200);
        let _ = reply.end_headers();
    })
    .unwrap();
    assert!(exchange_to_end(server.port(), "GET / HTTP/1.0\r\n\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
}

/// A connection whose `n`th write fails as a reset one does; it reads what the other end sent.
struct FailingWrite {
    stream: std::net::TcpStream,
    writes: usize,
    fail_at: usize,
}

fn reset() -> std::io::Error {
    std::io::Error::from_raw_os_error(if cfg!(windows) { 10054 } else { 104 })
}

impl std::io::Read for FailingWrite {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        std::io::Read::read(&mut self.stream, buf)
    }
}

impl std::io::Write for FailingWrite {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.writes += 1;
        if self.writes == self.fail_at {
            return Err(reset());
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Conn for FailingWrite {
    fn tcp(&self) -> &std::net::TcpStream {
        &self.stream
    }
}

/// Two requests on one kept connection whose first body fails to go out (its handler lets the error go when
/// `catch`): what the client got, and what the server reported.
fn failed_body(catch: bool, quiet: bool) -> (String, String, std::net::SocketAddr) {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (stream, peer) = listener.accept().unwrap();
    client
        .write_all(b"GET /1 HTTP/1.1\r\nHost: a\r\n\r\nGET /2 HTTP/1.1\r\nHost: a\r\n\r\n")
        .unwrap();
    client.shutdown(std::net::Shutdown::Write).unwrap();
    let handling = Handling {
        protocol: Protocol::Http11,
        quiet_errors: quiet,
        ..Handling::default()
    };
    let handler = move |_: &Request, reply: &mut Responder| {
        reply.send_response(200);
        reply.send_header("Content-Length", "4");
        if reply.end_headers().is_ok() && reply.write(b"BODY").is_err() && catch {
            reply.caught();
        }
    };
    // the first head is the first write, its body the second
    let conn = FailingWrite {
        stream,
        writes: 0,
        fail_at: 2,
    };
    let mut report = Vec::new();
    serve_connection_reporting(Box::new(conn), handling, &handler, &mut report);
    let mut answered = String::new();
    client.read_to_string(&mut answered).unwrap();
    (answered, String::from_utf8(report).unwrap(), peer)
}

#[test]
fn a_failed_write_is_reported_and_ends_the_connection_unless_the_handler_catches_it() {
    // BaseHTTPRequestHandler: wfile.write raised, handle_error() reported it, and the connection was closed
    let (answered, report, client) = failed_body(false, false);
    assert_eq!(answered.matches("HTTP/1.1 200 OK\r\n").count(), 1, "{answered}");
    assert!(!answered.contains("BODY"));
    assert_eq!(report, error_report(client, &raised_by(&reset())));
    // `except OSError: pass`: nothing reported, and the kept connection's next request is answered
    let (answered, report, _) = failed_body(true, false);
    assert_eq!(answered.matches("HTTP/1.1 200 OK\r\n").count(), 2, "{answered}");
    assert!(answered.ends_with("\r\n\r\nBODY"), "{answered}");
    assert_eq!(report, "");
    // a server whose handle_error() does nothing: the connection ends without a word
    let (answered, report, _) = failed_body(false, true);
    assert_eq!(answered.matches("HTTP/1.1 200 OK\r\n").count(), 1, "{answered}");
    assert_eq!(report, "");
}
