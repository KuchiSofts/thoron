// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_trust_check.py: native ad blocking, trust for My filters: the offline check (ROADMAP
//! P5.48).

use serde_json::json;

use super::{golden, repr};
use crate::adblock_trust_check as tc;

// StepTests

#[test]
fn test_each_step_as_wanted() {
    assert!(tc::step_problems("off", false, &json!({"plain": "yes", "trusted": null})).is_empty());
    assert!(tc::step_problems("on", true, &json!({"plain": "yes", "trusted": "yes"})).is_empty());
}

#[test]
fn test_what_differs_is_named() {
    assert_eq!(
        tc::step_problems("off", false, &json!({"plain": null, "trusted": "yes"})).len(),
        2
    );
    assert_eq!(
        tc::step_problems("on", true, &json!({"plain": "yes", "trusted": null})).len(),
        1
    );
}

#[test]
fn test_the_filters() {
    assert!(tc::MY_FILTERS.contains(&format!(
        "{}##+js(trusted-set-local-storage-item, thoron-trusted, yes)",
        tc::PAGE_HOST
    )));
    assert!(tc::MY_FILTERS.contains(&format!(
        "{}##+js(set-local-storage-item, thoron-plain, yes)",
        tc::PAGE_HOST
    )));
}

#[test]
fn test_the_texts_are_the_python_checks() {
    assert_eq!(
        repr(&tc::step_problems(
            "off",
            false,
            &json!({"plain": null, "trusted": "yes"})
        )),
        golden::TRUST_STEP
    );
}

#[test]
fn test_the_server_answers_every_page_and_keeps_the_connection() {
    use std::io::{BufRead, BufReader, Read, Write};
    let server = tc::Server::start().unwrap();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    // two requests on one connection, as a browser sends them to an HTTP/1.1 server
    for path in ["/page.html", "/other"] {
        write!(stream, "GET {path} HTTP/1.1\r\nHost: trust-check.test\r\n\r\n").unwrap();
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line, "HTTP/1.1 200 OK\r\n");
        let mut length = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(n) = line.strip_prefix("Content-Length: ") {
                length = n.trim().parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        assert_eq!(body, tc::PAGE.as_bytes());
    }
}
