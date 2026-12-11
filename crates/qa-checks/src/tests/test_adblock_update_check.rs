// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Native ad-blocking list updates: the offline end-to-end check (ROADMAP P5.15).
//! The Python tests of `thoron-adblock-update-check`, and the list server.

use super::json;
use crate::adblock_update_check as uc;
use crate::adblock_update_check::{list, Lists};
use std::io::{Read, Write};
use thoron_common::pyint::Int;
use thoron_common::pyjson::Value;

const BUNDLED: &str = "! thoron-list: easylist\n[Adblock Plus 2.0]\n||ads.example^\n||more.example^\n\
                       ! thoron-list: ublock-filters\n||ub.example^\n";

fn lists(pairs: &[(&str, &str)]) -> Lists {
    pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn bundled() -> Lists {
    uc::split_lists(BUNDLED)
}

fn sorted_ids(lists: &Lists) -> Vec<&str> {
    let mut ids: Vec<&str> = lists.iter().map(|(k, _)| k.as_str()).collect();
    ids.sort_unstable();
    ids
}

fn problems(scenario: &str, state: &Value, blocked: bool, requests: usize) -> Vec<String> {
    uc::problems(scenario, Some(state), blocked, requests, true, &[]).unwrap()
}

#[test]
fn test_lists_are_split_at_their_markers() {
    let found = uc::split_lists(BUNDLED);
    assert_eq!(sorted_ids(&found), ["easylist", "ublock-filters"]);
    assert_eq!(
        list(&found, "easylist"),
        Some("[Adblock Plus 2.0]\n||ads.example^\n||more.example^\n")
    );
    assert!(!list(&found, "ublock-filters").unwrap().contains("thoron-list"));
}

#[test]
fn test_text_before_the_first_marker_is_ignored() {
    assert_eq!(uc::split_lists("junk\n! thoron-list: a\nx\n"), lists(&[("a", "x\n")]));
}

#[test]
fn test_good_update_adds_the_probe_rule_to_easylist_only() {
    let served = uc::served_lists(&bundled(), "good").unwrap();
    assert!(list(&served, "easylist").unwrap().contains(uc::PROBE_RULE));
    assert!(list(&served, "easylist")
        .unwrap()
        .starts_with(list(&bundled(), "easylist").unwrap()));
    assert_eq!(list(&served, "ublock-filters"), list(&bundled(), "ublock-filters"));
}

#[test]
fn test_shrunk_easylist_keeps_far_less_than_half() {
    let served = uc::served_lists(&bundled(), "shrunk").unwrap();
    assert_eq!(crate::py::strip(list(&served, "easylist").unwrap()), uc::PROBE_RULE);
}

#[test]
fn test_allow_all_list_holds_the_probe_rule_and_an_allow_everything_rule() {
    let served = uc::served_lists(&bundled(), "allow-all").unwrap();
    assert!(list(&served, "easylist").unwrap().contains(uc::PROBE_RULE));
    assert!(list(&served, "easylist").unwrap().contains("\n@@*\n"));
}

#[test]
fn test_web_page_instead_of_a_list() {
    let served = uc::served_lists(&bundled(), "web-page").unwrap();
    assert!(crate::py::lstrip(list(&served, "easylist").unwrap()).starts_with('<'));
}

#[test]
fn test_unblocks_drops_every_probe_rule_from_every_list() {
    let bundled = lists(&[
        ("easylist", "||ads.example^\n||google-analytics.com^\n/analytics.js\n"),
        ("ublock-filters", "||doubleclick.net^\n||ub.example^\n"),
    ]);
    let served = uc::served_lists(&bundled, "unblocks").unwrap();
    assert_eq!(
        list(&served, "easylist").unwrap(),
        format!("||ads.example^\n{}\n", uc::PROBE_RULE)
    );
    assert_eq!(list(&served, "ublock-filters"), Some("||ub.example^\n"));
}

#[test]
fn test_interrupted_serves_a_valid_easylist_that_takes_long_to_read() {
    let served = uc::served_lists(&bundled(), "interrupted").unwrap();
    let easylist = list(&served, "easylist").unwrap();
    let lines = crate::py::splitlines(easylist, false);
    assert!(lines.contains(&uc::PROBE_RULE));
    assert!(lines.len() >= uc::FILLER_RULES);
    assert!(easylist.len() < 20 * 1024 * 1024); // the browser's size limit
    assert!(!easylist.contains("@@"));
    assert_eq!(list(&served, "ublock-filters"), list(&bundled(), "ublock-filters"));
}

#[test]
fn test_after_an_interrupted_update_a_good_update_is_on_offer() {
    assert_eq!(
        uc::served_lists(&bundled(), "after-interrupt").unwrap(),
        uc::served_lists(&bundled(), "good").unwrap()
    );
}

#[test]
fn test_restart_serves_nothing() {
    assert_eq!(uc::served_lists(&bundled(), "restart").unwrap(), Lists::new());
}

#[test]
fn test_as_the_browser_reads_it() {
    assert_eq!(
        uc::update_hours("! Title: x\n! Expires: 6 days (update frequency)\n"),
        144
    );
    assert_eq!(uc::update_hours("! expires: 36 hours\n"), 36);
    assert_eq!(uc::update_hours("! Expires: 8h\n"), 12);
    assert_eq!(uc::update_hours("! Expires: 90 days\n"), 336);
    assert_eq!(uc::update_hours("! Expires: soon\n"), 96);
    assert_eq!(uc::update_hours("||a^\n"), 96);
    assert_eq!(
        uc::update_hours(&format!("{}! Expires: 1 day\n", "||a^\n".repeat(200))),
        96
    );
}

#[test]
fn test_times() {
    let served = lists(&[("easylist", "! Expires: 1 day\n||a^\n"), ("easyprivacy", "||b^\n")]);
    let mut state = json(
        r#"{"last_check": 1000.0, "lists": {"easylist": {"next": 87400.0}, "easyprivacy": {"next": 346600.0},
            "my-filters": {}}}"#,
    );
    assert_eq!(uc::times_problems(Some(&state), &served).unwrap(), Vec::<String>::new());
    let easylist = state.get_mut("lists").unwrap();
    easylist
        .get_mut("easylist")
        .unwrap()
        .set("next", Value::Float(346600.0));
    let found = uc::times_problems(Some(&state), &served).unwrap();
    assert_eq!(
        found,
        ["easylist is looked for again at 346600.0, not at 87400.0 as its Expires line says"]
    );
    // a time of the check that is no number: Python's TypeError for its `+` (recorded from Python 3.12)
    let ended = |checked: &str| {
        let state = json(&format!(
            r#"{{"last_check": {checked}, "lists": {{"easylist": {{"next": 1}}}}}}"#
        ));
        uc::times_problems(Some(&state), &served).map_err(|e| e.0)
    };
    assert_eq!(
        ended(r#""a""#),
        Err(r#"TypeError: can only concatenate str (not "int") to str"#.into())
    );
    assert_eq!(
        ended("[1]"),
        Err(r#"TypeError: can only concatenate list (not "int") to list"#.into())
    );
    assert_eq!(
        ended("null"),
        Err("TypeError: unsupported operand type(s) for +: 'NoneType' and 'int'".into())
    );
    assert_eq!(
        ended("{}"),
        Err("TypeError: unsupported operand type(s) for +: 'dict' and 'int'".into())
    );
}

#[test]
fn test_only_the_due_list_is_downloaded() {
    let mut state = json(r#"{"lists": {"easylist": {"note": "unchanged", "next": 4000000000}}}"#);
    let easylist = ["easylist".to_string()];
    let both = ["easylist".to_string(), "easyprivacy".to_string()];
    assert_eq!(
        uc::problems("due-one", Some(&state), true, 1, true, &easylist).unwrap(),
        Vec::<String>::new()
    );
    let found = uc::problems("due-one", Some(&state), true, 2, true, &both).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(
        found[0],
        "the lists downloaded were ['easylist', 'easyprivacy'], not only easylist, whose time had come"
    );
    assert_eq!(
        uc::problems("due-one", Some(&state), true, 0, true, &[]).unwrap().len(),
        1
    );
    let record = state.get_mut("lists").unwrap();
    record.get_mut("easylist").unwrap().set("next", Value::int(5));
    let found = uc::problems("due-one", Some(&state), true, 1, true, &easylist).unwrap();
    assert_eq!(found, ["easylist is not looked for again later: 5"]);
}

#[test]
fn test_due_one_offers_the_good_lists() {
    let bundled = lists(&[("easylist", "||a^\n"), ("easyprivacy", "||b^\n")]);
    assert_eq!(
        uc::served_lists(&bundled, "due-one").unwrap(),
        uc::served_lists(&bundled, "good").unwrap()
    );
}

fn state(note: &str) -> Value {
    crate::dict! {
        "version" => "1",
        "engine" => true,
        "lists" => crate::dict! {"easylist" => crate::dict! {"note" => note}},
        "result" => format!("easylist: {note}\n"),
    }
}

#[test]
fn test_good_update_must_block_the_probe_afterwards() {
    assert_eq!(problems("good", &state("updated"), true, 8), Vec::<String>::new());
    assert!(!problems("good", &state("updated"), false, 8).is_empty());
    let kept = problems("good", &state("kept: download failed"), true, 8);
    assert_eq!(kept, ["easylist was not updated: 'kept: download failed'"]);
}

#[test]
fn test_refused_lists_keep_the_previous_engine() {
    for (scenario, reason) in [
        ("shrunk", "shrank from"),
        ("allow-all", "allows every request"),
        ("web-page", "a web page"),
    ] {
        let ok = state(&format!("kept: {reason} x"));
        assert_eq!(problems(scenario, &ok, false, 8), Vec::<String>::new(), "{scenario}");
        assert!(!problems(scenario, &ok, true, 8).is_empty(), "{scenario}");
        assert!(
            !problems(scenario, &state("updated"), false, 8).is_empty(),
            "{scenario}"
        );
    }
}

#[test]
fn test_an_update_that_unblocks_probes_is_refused_whole() {
    let mut refused = state("updated");
    refused.set(
        "result",
        Value::str("all kept: the new engine no longer blocks https://x/\n"),
    );
    assert_eq!(problems("unblocks", &refused, false, 8), Vec::<String>::new());
    assert!(!problems("unblocks", &refused, true, 8).is_empty());
    assert!(!problems("unblocks", &state("updated"), false, 8).is_empty());
}

#[test]
fn test_restart_uses_the_saved_engine_without_downloading() {
    assert_eq!(problems("restart", &state("updated"), true, 0), Vec::<String>::new());
    assert!(!problems("restart", &state("updated"), true, 8).is_empty());
    assert!(!problems("restart", &state("updated"), false, 0).is_empty());
}

fn interrupted() -> Value {
    crate::dict! {
        "version" => "1",
        "engine" => false,
        "lists" => Value::Map(Default::default()),
        "last_check" => 1.0,
        "result" => format!("{}\n", uc::INTERRUPTED),
    }
}

#[test]
fn test_interrupted_update_must_leave_its_record() {
    assert_eq!(problems("interrupted", &interrupted(), false, 8), Vec::<String>::new());
    // the update finished before the browser was stopped: nothing was tested
    let found = problems("interrupted", &state("updated"), false, 8);
    assert_eq!(
        found,
        [
            "the browser was not stopped while it read the new lists, or the check was not on record yet: \
          'easylist: updated\\n'"
        ]
    );
    assert!(!problems("interrupted", &interrupted(), false, 0).is_empty());
}

#[test]
fn test_after_an_interrupted_update_nothing_is_downloaded_and_the_old_engine_stays() {
    let after = |state: &Value, blocked, requests, alive| {
        uc::problems("after-interrupt", Some(state), blocked, requests, alive, &[]).unwrap()
    };
    assert_eq!(after(&interrupted(), false, 0, true), Vec::<String>::new());
    assert!(!after(&interrupted(), false, 8, true).is_empty());
    assert!(!after(&state("updated"), true, 8, true).is_empty());
    assert!(!after(&interrupted(), false, 0, false).is_empty());
}

#[test]
fn test_no_state_file_is_a_failure() {
    let found = uc::problems("good", None, true, 8, true, &[]).unwrap();
    assert_eq!(found, ["no state file: the update check did not run"]);
}

#[test]
fn test_probe_is_blocked_when_the_last_attempts_never_arrived() {
    // attempts 0..9 were made; the server saw 0..5 (before the update), so 6..9 were blocked
    let ints = |values: &[i64]| values.iter().map(|v| Int::from(*v)).collect::<Vec<_>>();
    assert!(uc::probe_blocked(&ints(&[0, 1, 2, 3, 4, 5]), &Int::from(10i64), 3));
    assert!(!uc::probe_blocked(&ints(&[0, 1, 2, 3, 9]), &Int::from(10i64), 3));
    assert!(!uc::probe_blocked(&[], &Int::from(2i64), 3)); // too few attempts to tell
                                                           // past 64 bits the attempts compare exactly, as Python's ints do
    let made = Int::from_decimal("100000000000000000000000000000").unwrap();
    let late = Int::from_decimal("99999999999999999999999999998").unwrap();
    assert!(!uc::probe_blocked(std::slice::from_ref(&late), &made, 3));
    assert!(uc::probe_blocked(&ints(&[5]), &made, 3));
}

fn get(port: u16, target: &str) -> String {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        stream,
        "GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: keep-alive\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

#[test]
fn the_list_server_hands_out_the_lists_and_counts_what_the_page_asks_for() {
    let server = uc::ListServer::start(lists(&[("easylist", "||a^\n")])).unwrap();
    let page = get(server.port, "/test.html");
    // BaseHTTPRequestHandler's send_response: the server's name and the date after the status line
    assert!(
        page.starts_with("HTTP/1.0 200 OK\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: "),
        "{page}"
    );
    assert!(
        page.contains(" GMT\r\nContent-Type: text/html; charset=utf-8\r\n"),
        "{page}"
    );
    assert!(page.contains("s.src = \"http://update-probe.test/probe.js?n=\" + i;"));
    assert!(page.contains("}, 1000);"));
    assert!(get(server.port, "/tick?n=4").ends_with("\r\n\r\nok"));
    get(server.port, "/tick?n=x");
    get(server.port, "/probe.js?n=2&n=3");
    let list_text = get(server.port, "/lists/easylist.txt");
    assert!(
        list_text.contains("Content-Length: 5\r\nCache-Control: no-store\r\n\r\n||a^\n"),
        "{list_text}"
    );
    assert!(get(server.port, "/lists/other.txt").starts_with("HTTP/1.0 404 Not Found\r\n"));
    assert!(get(server.port, "/elsewhere").starts_with("HTTP/1.0 404 Not Found\r\n"));
    assert_eq!(server.made(), Int::from(5i64));
    assert_eq!(server.probes(), [Int::from(2i64)]);
    assert_eq!(
        (server.list_requests(), server.requested()),
        (2, vec!["easylist".to_string(), "other".to_string()])
    );
}

#[test]
fn the_list_server_answers_another_method_as_python_does() {
    // Python's BaseHTTPRequestHandler without a do_POST: send_error(501, "Unsupported method ('POST')")
    let server = uc::ListServer::start(lists(&[("easylist", "||a^\n")])).unwrap();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    write!(
        stream,
        "POST /test.html HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let page = "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
                <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
                <p>Error code: 501</p>\n        <p>Message: Unsupported method ('POST').</p>\n        \
                <p>Error code explanation: 501 - Server does not support this operation.</p>\n    </body>\n</html>\n";
    assert!(
        response.starts_with("HTTP/1.0 501 Unsupported method ('POST')\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: "),
        "{response}"
    );
    assert!(
        response.ends_with(&format!(
            " GMT\r\nConnection: close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        )),
        "{response}"
    );
    assert_eq!(server.list_requests(), 0);
}

/// What the list server sends back for `request` (the Date header's value left out).
fn raw(port: u16, request: &[u8]) -> String {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(request).unwrap();
    let _ = stream.shutdown(std::net::Shutdown::Write);
    let mut response = Vec::new();
    let mut buffer = [0u8; 4096];
    // a reset after the answer (Windows, on data the server did not read) ends it too
    while let Ok(n) = stream.read(&mut buffer) {
        if n == 0 {
            break;
        }
        response.extend_from_slice(&buffer[..n]);
    }
    let response = String::from_utf8_lossy(&response).into_owned();
    match response.find("Date: ") {
        Some(at) => {
            let end = at + response[at..].find("\r\n").unwrap_or(0);
            format!("{}Date: X{}", &response[..at], &response[end..])
        }
        None => response,
    }
}

/// Python's error page (`BaseHTTPRequestHandler.error_message_format`).
fn error_page(code: u16, message: &str, explain: &str) -> String {
    format!(
        "<!DOCTYPE HTML>\n<html lang=\"en\">\n    <head>\n        <meta charset=\"utf-8\">\n        \
         <title>Error response</title>\n    </head>\n    <body>\n        <h1>Error response</h1>\n        \
         <p>Error code: {code}</p>\n        <p>Message: {message}.</p>\n        <p>Error code explanation: {code} - \
         {explain}.</p>\n    </body>\n</html>\n"
    )
}

#[test]
fn the_list_server_answers_requests_it_cannot_read_as_python_does() {
    // Python 3.12.8's http.server with this handler, the same bytes sent (its Server header names Python)
    let server = uc::ListServer::start(lists(&[("easylist", "||a^\n")])).unwrap();
    let bad = "Bad request syntax or unsupported method";
    // an error before the request's version is known is an HTTP/0.9 answer: the page alone
    assert_eq!(
        raw(server.port, b"GARBAGE\r\n"),
        error_page(400, "Bad request syntax ('GARBAGE')", bad)
    );
    assert_eq!(
        raw(server.port, b"GET /tick HTTP/2.0\r\n"),
        error_page(505, "Invalid HTTP version (2.0)", "Cannot fulfill request")
    );
    assert_eq!(
        raw(server.port, b"PUT /tick?n=7\r\n"),
        error_page(400, "Bad HTTP/0.9 request type ('PUT')", bad)
    );
    // an HTTP/0.9 GET is answered with the body alone
    assert_eq!(raw(server.port, b"GET /tick?n=7\r\n"), "ok");
    assert_eq!(raw(server.port, b"\r\n"), "");
    let page = error_page(
        501,
        "Unsupported method ('get')",
        "Server does not support this operation",
    );
    assert_eq!(
        raw(server.port, b"get /tick HTTP/1.0\r\n\r\n"),
        format!(
            "HTTP/1.0 501 Unsupported method ('get')\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: X\r\nConnection: \
             close\r\nContent-Type: text/html;charset=utf-8\r\nContent-Length: {}\r\n\r\n{page}",
            page.len()
        )
    );
    let ok = "HTTP/1.0 200 OK\r\nServer: BaseHTTP/0.6 thoron-qa\r\nDate: X\r\nContent-Type: text/plain\r\n\
              Content-Length: 2\r\nCache-Control: no-store\r\n\r\nok";
    assert_eq!(raw(server.port, b"GET /tick HTTP/1.0\r\nHost\r\n\r\n"), ok);
    assert_eq!(raw(server.port, b"GET /tick?n=9 HTTP/01.1\r\n\r\n"), ok);
    assert_eq!(server.made(), Int::from(10i64));
}

#[test]
fn the_list_server_reads_n_as_python_s_int_does() {
    // int(n) if n.isdigit() else -1: digits of any script, of any size (as Python 3.12.8 reads them)
    use thoron_qa::adblock_update_check::number;
    let server = uc::ListServer::start(lists(&[("easylist", "||a^\n")])).unwrap();
    let huge = "123456789012345678901234567890";
    assert!(get(server.port, &format!("/tick?n={huge}")).ends_with("ok"));
    // Arabic-Indic 4 and 2, percent-encoded as a browser sends them
    assert!(get(server.port, "/probe.js?n=%D9%A4%D9%A2").ends_with("window.__probe = 1;"));
    assert_eq!(
        server.made(),
        Int::from_decimal("123456789012345678901234567891").unwrap()
    );
    assert_eq!(server.probes(), [Int::from(42i64)]);
    // a superscript is a digit to isdigit() and none to int(): the handler raises ValueError, nothing is answered
    assert_eq!(get(server.port, "/tick?n=%C2%B2"), "");
    assert_eq!(get(server.port, &format!("/probe.js?n={}", "1".repeat(4301))), "");
    assert_eq!(server.probes(), [Int::from(42i64)]);
    assert_eq!(
        number("\u{b2}"),
        Err("ValueError: invalid literal for int() with base 10: '\u{b2}'".to_string())
    );
    assert!(number(&"1".repeat(4301))
        .unwrap_err()
        .starts_with("ValueError: Exceeds the limit (4300 digits) for integer string conversion: value has 4301"));
    assert_eq!(number("-1"), Ok(Int::from(-1i64)));
    assert_eq!(number(""), Ok(Int::from(-1i64)));
}

/// A refused list's note that is not a text ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_note_of_another_kind_ends_as_python_ended() {
    let ended = |note: Value| {
        let state = crate::dict! {"lists" => crate::dict! {"easylist" => crate::dict! {"note" => note}}};
        uc::problems("shrunk", Some(&state), false, 8, true, &[]).map_err(|e| e.0)
    };
    assert_eq!(
        ended(Value::from(5)),
        Err("AttributeError: 'int' object has no attribute 'startswith'".into())
    );
    assert_eq!(
        ended(Value::Null),
        Err("AttributeError: 'NoneType' object has no attribute 'startswith'".into())
    );
    assert_eq!(
        ended(Value::List(vec![])),
        Err("AttributeError: 'list' object has no attribute 'startswith'".into())
    );
}
