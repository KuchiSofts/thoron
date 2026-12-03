// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Python's SimpleHTTPRequestHandler as `static_files` has it: what Python 3.12 gave for each case.

use std::io::{Read, Write};
use std::net::TcpStream;

use super::Temp;
use crate::http::{log_line, Server};
use crate::static_files::{self, if_modified_since, mimetypes_guess, parsedate_tz, splitext};

/// A date's text, its fields, its zone and the time If-Modified-Since takes it for.
type Case = (&'static str, Option<[i128; 6]>, Option<Option<i128>>, Option<i64>);

#[test]
fn test_dates_are_read_as_email_utils_reads_them() {
    let cases: [Case; 17] = [
        (
            "Thu, 01 Jan 2099 00:00:00 GMT",
            Some([2099, 1, 1, 0, 0, 0]),
            Some(Some(0)),
            Some(4070908800),
        ),
        (
            "Tue, 14 Nov 2023 22:13:20 GMT",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(0)),
            Some(1700000000),
        ),
        (
            "14 Nov 2023 22:13:20 +0000",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(0)),
            Some(1700000000),
        ),
        (
            "14 Nov 2023 22:13:20 -0000",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(None),
            Some(1700000000),
        ),
        (
            "Tuesday, 14-Nov-23 22:13:20 GMT",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(0)),
            Some(1700000000),
        ),
        (
            "Tue Nov 14 22:13:20 2023",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(None),
            Some(1700000000),
        ),
        (
            "14 Nov 2023 22:13 EST",
            Some([2023, 11, 14, 22, 13, 0]),
            Some(Some(-18000)),
            None,
        ),
        (
            "14 Nov 2023 22.13.20",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(None),
            Some(1700000000),
        ),
        (
            "Nov 14 2023 22:13:20 +0100",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(3600)),
            None,
        ),
        ("garbage", None, None, None),
        ("", None, None, None),
        (
            "31 Feb 2023 00:00:00 GMT",
            Some([2023, 2, 31, 0, 0, 0]),
            Some(Some(0)),
            None,
        ),
        (
            "14 Nov 2023 24:00:00 GMT",
            Some([2023, 11, 14, 24, 0, 0]),
            Some(Some(0)),
            None,
        ),
        (
            "14 Nov 99 01:02:03",
            Some([1999, 11, 14, 1, 2, 3]),
            Some(None),
            Some(942541323),
        ),
        (
            "14 Nov 68 01:02:03 UT",
            Some([2068, 11, 14, 1, 2, 3]),
            Some(Some(0)),
            Some(3120080523),
        ),
        (
            "14 nov 2023 22:13:20 +2500",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(90000)),
            None,
        ),
        (
            "14 Nov 2023, 22:13:20 GMT",
            Some([2023, 11, 14, 22, 13, 20]),
            Some(Some(0)),
            Some(1700000000),
        ),
    ];
    for (text, fields, zone, seconds) in cases {
        let parsed = parsedate_tz(text);
        assert_eq!(parsed.map(|p| [p.0, p.1, p.2, p.3, p.4, p.5]), fields, "{text}");
        assert_eq!(parsed.map(|p| p.6), zone, "{text}");
        assert_eq!(if_modified_since(text), seconds, "{text}");
    }
}

#[test]
fn test_types_are_those_of_mimetypes() {
    assert_eq!(splitext("a/.hidden"), ("a/.hidden".to_string(), String::new()));
    assert_eq!(splitext("x.tar.xz"), ("x.tar".to_string(), ".xz".to_string()));
    assert_eq!(mimetypes_guess("x.tgz").as_deref(), Some("application/x-tar"));
    assert_eq!(mimetypes_guess("x.tar.gz").as_deref(), Some("application/x-tar"));
    assert_eq!(mimetypes_guess("x.MP4").as_deref(), Some("video/mp4"));
    assert_eq!(mimetypes_guess("x.unknown"), None);
}

#[test]
fn test_a_file_not_newer_than_if_modified_since_is_not_sent_again() {
    let tmp = Temp::new("static-ims");
    std::fs::write(tmp.0.join("a.txt"), b"text").unwrap();
    let folder = tmp.0.clone();
    let mut server = Server::start_handling(0, static_files::SIMPLE, move |request, reply| {
        static_files::serve(
            &request.path,
            &folder,
            &static_files::EXTENSIONS,
            false,
            &request.headers,
            reply,
        );
    })
    .unwrap();
    let ask = |headers: &str| {
        let mut s = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        s.write_all(format!("GET /a.txt HTTP/1.0\r\n{headers}\r\n").as_bytes())
            .unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        out
    };
    assert!(ask("If-Modified-Since: Thu, 01 Jan 2099 00:00:00 GMT\r\n").starts_with("HTTP/1.0 304 Not Modified\r\n"));
    // a zone other than UTC, or an If-None-Match, and the file is sent
    assert!(ask("If-Modified-Since: Thu, 01 Jan 2099 00:00:00 +0100\r\n").starts_with("HTTP/1.0 200 OK\r\n"));
    assert!(
        ask("If-Modified-Since: Thu, 01 Jan 2099 00:00:00 GMT\r\nIf-None-Match: x\r\n")
            .starts_with("HTTP/1.0 200 OK\r\n")
    );
    assert!(ask("If-Modified-Since: Thu, 01 Jan 1970 00:00:00 GMT\r\n").ends_with("\r\n\r\ntext"));
    server.shutdown();
}

#[test]
fn test_log_lines_are_python_s() {
    assert_eq!(
        log_line(
            "127.0.0.1",
            "03/Dec/2026 14:05:09",
            "\"GET /a\\b\u{1}\u{85} HTTP/1.1\" 200 -"
        ),
        "127.0.0.1 - - [03/Dec/2026 14:05:09] \"GET /a\\\\b\\x01\\x85 HTTP/1.1\" 200 -\n"
    );
}
