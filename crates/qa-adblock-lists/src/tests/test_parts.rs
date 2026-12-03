// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts the checks stand on: the local server, `html.unescape`, the HTTPS address, the PNG file, the ad host,
//! paths as pathlib prints them, and the signing of the resources.

use std::io::{Read, Write};
use std::net::TcpStream;

use serde_json::{json, Value};
use thoron_qa::py;

use super::golden;
use crate::{adblock_earlyhints_check, adblock_resources, common, html, https, pngfile, server};

fn exchange(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).unwrap();
    String::from_utf8_lossy(&answer).into_owned()
}

#[test]
fn test_the_server_answers_as_pythons_does() {
    let server = server::Server::start("HTTP/1.1", &["GET"], |request, reply| {
        let body = format!("{} {}", request.method, request.path);
        reply.send_response(200);
        reply.send_header("Content-Length", &body.len().to_string());
        if reply.end_headers().is_ok() {
            let _ = reply.write(body.as_bytes());
        }
    })
    .unwrap();
    let port = server.port();
    // a kept connection: two answers, then the client's "close"
    let answer = exchange(
        port,
        "GET /a HTTP/1.1\r\nHost: x\r\n\r\nGET //b?c HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\nServer: "), "{answer}");
    assert!(answer.contains("GET /a") && answer.contains("GET /b?c"), "{answer}");
    // a method the handler has not: 501, and the connection closed
    let answer = exchange(port, "PUT / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert!(
        answer.starts_with("HTTP/1.1 501 Unsupported method ('PUT')\r\n"),
        "{answer}"
    );
    assert!(answer.contains("Connection: close\r\n"));
    // HTTP/1.0 asks for one answer only
    let answer = exchange(port, "GET /one HTTP/1.0\r\n\r\nGET /two HTTP/1.0\r\n\r\n");
    assert!(answer.contains("GET /one") && !answer.contains("GET /two"));
    // a request line of one word is HTTP/0.9: the error page comes without a status line
    let answer = exchange(port, "nonsense\r\n\r\n");
    assert!(answer.starts_with("<!DOCTYPE HTML>"), "{answer}");
    assert!(
        answer.contains("<p>Message: Bad request syntax ('nonsense').</p>"),
        "{answer}"
    );
    // so is a version Python refuses (it has not taken the version yet)
    let answer = exchange(port, "GET / HTTP/2.0\r\n\r\n");
    assert!(answer.starts_with("<!DOCTYPE HTML>"), "{answer}");
    assert!(answer.contains("<p>Error code: 505</p>"), "{answer}");
}

#[test]
fn test_an_http_1_0_server_answers_one_request_a_connection() {
    let server = server::Server::start("HTTP/1.0", &["GET"], |_, reply| {
        reply.send_response(200);
        if reply.end_headers().is_ok() {
            let _ = reply.write(b"page");
        }
    })
    .unwrap();
    let answer = exchange(server.port(), "GET / HTTP/1.1\r\nHost: x\r\n\r\nGET / HTTP/1.1\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.0 200 OK\r\n"));
    assert_eq!(answer.matches("HTTP/1.0 200").count(), 1);
    assert!(answer.ends_with("\r\n\r\npage"));
}

#[test]
fn test_queries_are_read_as_parse_qs_reads_them() {
    assert_eq!(server::split_target("/a/b?r=1&n=2#x"), ("/a/b", "r=1&n=2"));
    assert_eq!(server::split_target("/a"), ("/a", ""));
    assert_eq!(server::query_values("r=a+b&r=%41&n=&x", "r"), ["a b", "A"]);
    assert!(server::query_values("n=", "n").is_empty());
    assert_eq!(server::unquote_plus("%e2%82%ac%zz+"), "\u{20ac}%zz ");
}

#[test]
fn test_character_references_are_replaced_as_python_does() {
    let texts = [
        "&amp;&AMP&ampx&notit;&notin;&#X41&#x110000;&#xd800;&#0;&#13;&#128;&#65;x&#;&#x;&",
        "&lt;&LT&gt&quot;&apos;&nbsp;&Tab;&NewLine;&ThinSpace;&zwnj;&unknownname;&a&#99999999999999999999;",
        "&acirc&acirc;&acE;&ngE;",
    ];
    let out: Vec<Value> = texts.iter().map(|t| json!(html::unescape(t))).collect();
    assert_eq!(py::dumps(&Value::Array(out)), golden::UNESCAPE);
    assert_eq!(html::unescape("no reference"), "no reference");
}

#[test]
fn test_https_addresses_are_taken_apart() {
    assert_eq!(
        https::split_https("https://a.example/").unwrap(),
        ("a.example".to_string(), 443, "/".to_string())
    );
    assert_eq!(
        https::split_https("https://a.example:8443?q#f").unwrap(),
        ("a.example".to_string(), 8443, "/?q".to_string())
    );
    assert!(https::split_https("http://a.example/").is_err());
}

#[test]
fn test_the_png_holds_the_picture() {
    let png = pngfile::encode(2, 1, &[255, 0, 0, 0, 0, 255]);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
    let length = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&png[idat + 4..idat + 4 + length])
        .read_to_end(&mut raw)
        .unwrap();
    assert_eq!(raw, [0, 255, 0, 0, 0, 0, 255]);
    assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));
}

#[test]
fn test_the_ad_host_is_easylists_first_plain_host_rule() {
    let lists = "! thoron-list: other\n||first.example^\n! thoron-list: easylist\n||ads.example/x^\n\
                 ||porn-ads.example^\n  ||ads2.example^  \n||ads3.example^\n";
    assert_eq!(
        adblock_earlyhints_check::ad_host(lists).as_deref(),
        Some("ads2.example")
    );
    assert_eq!(
        adblock_earlyhints_check::ad_host("! thoron-list: easylist\n##.ad\n"),
        None
    );
}

#[test]
fn test_paths_are_printed_as_pathlib_prints_them() {
    if cfg!(windows) {
        assert_eq!(common::pure_path("tools/qa//sites/./x.txt"), "tools\\qa\\sites\\x.txt");
        assert_eq!(common::pure_path("C:/a/"), "C:\\a");
        assert_eq!(common::join("out/", "a.png"), "out\\a.png");
        assert_eq!(common::join("C:\\", "a.png"), "C:\\a.png");
    } else {
        assert_eq!(common::pure_path("tools/qa//sites/./x.txt"), "tools/qa/sites/x.txt");
        assert_eq!(common::join("out/", "a.png"), "out/a.png");
    }
    assert_eq!(common::pure_path(""), ".");
    assert_eq!(common::join(".", "a.png"), "a.png");
    assert_eq!(common::name_of("tools/qa/sites/top.txt"), "top.txt");
    assert_eq!(common::first(&[1, 2, 3], 0), [1, 2, 3]);
    assert_eq!(common::first(&[1, 2, 3], 2), [1, 2]);
    assert_eq!(common::first(&[1, 2, 3], -1), [1, 2]);
    assert_eq!(common::first(&[1, 2, 3], -9), Vec::<i32>::new());
}

#[test]
fn test_page_answers_are_read_as_json_loads_reads_them() {
    assert_eq!(common::loads_or(&Value::Null, "{}").unwrap(), json!({}));
    assert_eq!(common::loads_or(&json!(""), "null").unwrap(), Value::Null);
    assert_eq!(common::loads_or(&json!("[1]"), "{}").unwrap(), json!([1]));
    assert!(common::loads_or(&json!(5), "{}").is_err());
}

#[test]
fn test_a_signed_file_holds_only_as_signed() {
    let (private, public) = adblock_resources::keygen().unwrap();
    let resources = r#"[{"name": "a.js", "kind": {}, "content": "YQ=="}]"#;
    let signed = adblock_resources::sign(resources, "2026120100", &private).unwrap();
    assert!(signed.starts_with("thoron-adblock-resources 1\nserial: 2026120100\nsignature: "));
    assert_eq!(
        adblock_resources::verify(&signed, &public).as_deref(),
        Some("2026120100")
    );
    assert_eq!(
        adblock_resources::verify(&signed.replace("a.js", "b.js"), &public),
        None
    );
    assert_eq!(
        adblock_resources::verify(&signed.replace("2026120100", "2026120101"), &public),
        None
    );
    let (_, other) = adblock_resources::keygen().unwrap();
    assert_eq!(adblock_resources::verify(&signed, &other), None);
}
