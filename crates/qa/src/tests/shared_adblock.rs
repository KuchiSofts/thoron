// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the ad blocking checks' shared parts, from the tests of `thoron-qa-adblock-engine
//! adblock-earlyhints-check` (the ad host), `thoron-qa-adblock-ui adblock-menu-check` (a generic rule, the WAV
//! file), `thoron-qa-adblock-lists adblock-proof` (a quiet browser), `thoron-qa-adblock-engine adblock-strict-check`
//! (the badware list's page rules) and `thoron-adblock-update-check` (the lists split), under the same names; and
//! the servers, as BaseHTTPRequestHandler answers.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use indexmap::IndexMap;

use crate::adblock_earlyhints_check::ad_host;
use crate::adblock_menu_check::{generic_class, wav_bytes, MEDIA_LIMIT};
use crate::adblock_proof::quiet;
use crate::adblock_strict_check::{page_hosts, Server as StrictServer, PLAIN_HOST};
use crate::adblock_trust_check::{Server as TrustServer, PAGE};
use crate::adblock_update_check::{page, split_lists, ListServer, INTERVAL_MS, PROBE_HOST};
use crate::http;
use thoron_common::pyint::Int;

const EARLY_LISTS: &str = "! thoron-list: easylist
||xxxads.example^
||ads.example/path^
||track.example^$image
||ads.example^
||second.example^
! thoron-list: ublock-filters
||other.example^
";

const MENU_LISTS: &str = "! thoron-list: easylist
||xxxads.example^
||ads.example^
##.adsbygoogle
##.promo-card
";

const STRICT_LISTS: &str = "! thoron-list: easylist
||early.example^$doc
! thoron-list: ublock-badware
||bad.example^$script
||malware.example^$doc
||second.example^$document
||harm.example^$all
";

const BUNDLED: &str = "! thoron-list: easylist\n[Adblock Plus 2.0]\n||ads.example^\n||more.example^\n\
                       ! thoron-list: ublock-filters\n||ub.example^\n";

#[test]
fn test_the_first_plain_host_rule_of_easylist_is_the_ad_host() {
    assert_eq!(ad_host(EARLY_LISTS).as_deref(), Some("ads.example"));
    assert_eq!(ad_host("! thoron-list: easylist\n||x.example^$script\n"), None);
}

// from qa-adblock-lists, which had a copy of ad_host
#[test]
fn test_the_ad_host_is_easylists_first_plain_host_rule() {
    let lists = "! thoron-list: other\n||first.example^\n! thoron-list: easylist\n||ads.example/x^\n\
                 ||porn-ads.example^\n  ||ads2.example^  \n||ads3.example^\n";
    assert_eq!(ad_host(lists).as_deref(), Some("ads2.example"));
    assert_eq!(ad_host("! thoron-list: easylist\n##.ad\n"), None);
}

// from qa-adblock-ui, which had a copy of ad_host
#[test]
fn test_the_ad_host_is_the_first_plain_host_rule_of_easylist() {
    let text = "! thoron-list: ublock-filters\n||early.example^\n! thoron-list: easylist\n||ads.example^$script\n\
                ||porn-ads.example^\n||plain.example^\n||later.example^\n";
    assert_eq!(ad_host(text).as_deref(), Some("plain.example"));
    assert_eq!(ad_host("! thoron-list: easyprivacy\n||t.example^\n"), None);
}

#[test]
fn test_the_ad_host_and_a_generic_rule_come_from_easylist() {
    assert_eq!(ad_host(MENU_LISTS).as_deref(), Some("ads.example"));
    assert_eq!(generic_class(MENU_LISTS).as_deref(), Some("adsbygoogle"));
    assert_eq!(generic_class("! thoron-list: easylist\n##.x:has(y)\n"), None);
}

#[test]
fn test_the_sound_is_a_real_wav_larger_than_the_media_limit() {
    let data = wav_bytes(2.0, 22050);
    assert_eq!(&data[..4], b"RIFF");
    assert_eq!(&data[8..16], b"WAVEfmt ");
    let size = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    assert_eq!(size, data.len() - 8);
    assert!(data.len() > MEDIA_LIMIT);
    // struct.pack("<IHHIIHH", 16, 1, 1, rate, rate * 2, 2, 16), then the data's size
    assert_eq!(
        &data[16..36],
        &[16, 0, 0, 0, 1, 0, 1, 0, 0x22, 0x56, 0, 0, 0x44, 0xac, 0, 0, 2, 0, 16, 0]
    );
    assert_eq!(&data[36..40], b"data");
    assert_eq!(data.len(), 44 + 2 * 44100);
}

#[test]
fn test_quiet_needs_three_small_steps_in_a_row() {
    assert!(!quiet(&[1.0, 1.05, 1.1], 3, 0.15));
    assert!(quiet(&[1.0, 3.0, 3.05, 3.1, 3.12], 3, 0.15));
    assert!(!quiet(&[1.0, 1.05, 1.1, 2.0], 3, 0.15));
}

#[test]
fn test_the_first_doc_and_all_rules_of_the_badware_list() {
    let found = page_hosts(STRICT_LISTS);
    let want: IndexMap<String, String> = [("doc", "malware.example"), ("all", "harm.example")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    assert_eq!(found, want);
    assert!(page_hosts("! thoron-list: easylist\n||x.example^$doc\n").is_empty());
}

#[test]
fn test_lists_are_split_at_their_markers() {
    let lists = split_lists(BUNDLED);
    let mut ids: Vec<&String> = lists.keys().collect();
    ids.sort();
    assert_eq!(ids, ["easylist", "ublock-filters"]);
    assert_eq!(
        lists["easylist"],
        "[Adblock Plus 2.0]\n||ads.example^\n||more.example^\n"
    );
    assert!(!lists["ublock-filters"].contains("thoron-list"));
}

#[test]
fn test_text_before_the_first_marker_is_ignored() {
    let lists = split_lists("junk\n! thoron-list: a\nx\n");
    assert_eq!(lists.len(), 1);
    assert_eq!(lists["a"], "x\n");
    // the line ends are kept as they are, and a list named again starts over
    let again = split_lists("! thoron-list: a\r\nx\r\n! thoron-list: b\ny\n! thoron-list: a\nz");
    assert_eq!(again.keys().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!((again["a"].as_str(), again["b"].as_str()), ("z", "y\n"));
}

// from qa-adblock-ui, which had a copy of split_lists
#[test]
fn test_split_lists_keeps_each_lists_text_by_its_id() {
    let text = "! thoron-list: easylist\n||a.example^\n! comment\n! thoron-list: easyprivacy\r\n||b.example^\n";
    let lists = split_lists(text);
    assert_eq!(
        lists.clone().into_iter().collect::<Vec<_>>(),
        [
            ("easylist".to_string(), "||a.example^\n! comment\n".to_string()),
            ("easyprivacy".to_string(), "||b.example^\n".to_string())
        ]
    );
    assert_eq!(lists.get("easyprivacy").map(String::as_str), Some("||b.example^\n"));
    assert_eq!(lists.get("nothing").map(String::as_str), None);
    // lines before the first list belong to none; a list named twice keeps only its last text, in its place
    let lists = split_lists("x\n! thoron-list: a\n1\n! thoron-list: b\n2\n! thoron-list: a\n3");
    assert_eq!(
        lists.into_iter().collect::<Vec<_>>(),
        [("a".to_string(), "3".to_string()), ("b".to_string(), "2\n".to_string())]
    );
}

// from qa-adblock-ui, which had a copy of splitlines_keepends
#[test]
fn lines_keep_their_ends_as_splitlines_keepends() {
    use crate::adblock_update_check::splitlines_keepends;
    assert_eq!(splitlines_keepends("a\r\nb\rc\nd"), ["a\r\n", "b\r", "c\n", "d"]);
    assert_eq!(splitlines_keepends(""), Vec::<&str>::new());
}

/// One request with the Host header `host`: the answer's status line, headers and body.
fn ask(port: u16, method: &str, host: &str, path: &str) -> (String, Vec<String>, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader.read_line(&mut status).unwrap();
    let mut headers = Vec::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line.trim().is_empty() {
            break;
        }
        headers.push(line.trim_end().to_string());
    }
    let mut body = Vec::new();
    reader.read_to_end(&mut body).unwrap();
    (status.trim_end().to_string(), headers, body)
}

#[test]
fn test_the_strict_server_answers_each_host_and_records_what_was_asked() {
    let hosts: IndexMap<String, String> = [("host", "ads.example"), ("doc", "malware.example")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let server = StrictServer::start(&hosts).unwrap();
    let (status, headers, body) = ask(server.port, "GET", &format!("127.0.0.1:{}", server.port), "/warm.html");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(body, crate::adblock_cosmetic_check::WARM_HTML.as_bytes());
    assert!(headers.contains(&"Cache-Control: no-store".to_string()));
    let (status, headers, body) = ask(server.port, "GET", PLAIN_HOST, "/go?x=1");
    assert_eq!(status, "HTTP/1.1 302 Found");
    assert!(headers.contains(&"Location: http://ads.example/page".to_string()));
    assert!(body.is_empty());
    let (status, _, body) = ask(server.port, "GET", "malware.example:80", "/page");
    assert_eq!(
        (status.as_str(), body.as_slice()),
        (
            "HTTP/1.1 200 OK",
            b"<!doctype html><title>plain</title><p>a page</p>".as_slice()
        )
    );
    ask(server.port, "GET", "malware.example", "/favicon.ico");
    ask(server.port, "GET", "elsewhere.example", "/x");
    let asked: Vec<(String, String)> = server.asked().into_iter().collect();
    assert_eq!(
        asked,
        [
            ("malware.example".to_string(), "/page".to_string()),
            (PLAIN_HOST.to_string(), "/go".to_string())
        ]
    );
    let (status, _, _) = ask(server.port, "POST", PLAIN_HOST, "/go");
    assert_eq!(status, "HTTP/1.1 501 Unsupported method ('POST')");
}

#[test]
fn test_the_trust_server_answers_every_page_with_its_one_page() {
    let server = TrustServer::start().unwrap();
    let (status, headers, body) = ask(server.port, "GET", "a.example", "/anything");
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert_eq!(body, PAGE.as_bytes());
    assert!(headers.contains(&"Content-Type: text/html; charset=utf-8".to_string()));
}

// from qa-adblock-lists, which had a copy of the trust check's server
#[test]
fn test_the_server_answers_every_page_and_keeps_the_connection() {
    use std::io::{BufRead, BufReader, Read, Write};
    let server = TrustServer::start().unwrap();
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
        assert_eq!(body, PAGE.as_bytes());
    }
}

#[test]
fn test_the_list_server_serves_the_lists_and_counts_the_page_s_requests() {
    let lists = split_lists(BUNDLED);
    let server = ListServer::start(lists).unwrap();
    let base = format!("http://127.0.0.1:{}", server.port);
    let page_text = String::from_utf8(http::get(&format!("{base}/test.html"), 5.0).unwrap()).unwrap();
    assert_eq!(page_text, page());
    assert!(page_text.contains(&format!("http://{PROBE_HOST}/probe.js?n=")));
    assert!(page_text.contains(&format!("}}, {INTERVAL_MS});")));
    assert_eq!(server.made(), Int::from(0i64));
    assert_eq!(http::get(&format!("{base}/tick?n=4"), 5.0).unwrap(), b"ok");
    http::get(&format!("{base}/tick?n=x"), 5.0).unwrap();
    http::get(&format!("{base}/tick?n="), 5.0).unwrap();
    assert_eq!(
        http::get(&format!("{base}/probe.js?a=1&n=7"), 5.0).unwrap(),
        b"window.__probe = 1;"
    );
    assert_eq!(server.made(), Int::from(5i64));
    assert_eq!(
        http::get(&format!("{base}/lists/easylist.txt"), 5.0).unwrap(),
        b"[Adblock Plus 2.0]\n||ads.example^\n||more.example^\n"
    );
    let missing = http::fetch("GET", &format!("{base}/lists/none.txt"), None, &[], 5.0).unwrap();
    assert_eq!(
        (missing.status, missing.body.as_slice()),
        (404, b"not found".as_slice())
    );
    let state = server.state();
    assert_eq!(state.ticks, [4i64, -1, -1].map(Int::from));
    assert_eq!(state.probes, [Int::from(7i64)]);
    assert_eq!(state.list_requests, 2);
    assert_eq!(state.requested, ["easylist", "none"]);
}
