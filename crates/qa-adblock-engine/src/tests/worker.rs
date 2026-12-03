// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_worker_check.py, and SHA-1 itself.

use serde_json::{json, Value};

use crate::worker::*;

const LISTS: &str = "! thoron-list: easylist
||ads.example^
/banner/*/img^
/track.js$third-party
/tools/pgout.js
/other/second.js
news.example##.ad
";
const PATH: &str = "/tools/pgout.js";

fn seen(ad: &[&str], page: Value) -> Value {
    let mut ad: Vec<&str> = ad.to_vec();
    ad.sort();
    json!({"ad": ad, "page": page})
}

fn blocked() -> (Value, Value) {
    let result = json!({"plainWorker": true, "moduleWorker": true, "registered": true, "blockedWorker": "failed",
                        "blockedShared": "failed", "plainSocket": "open", "adSocket": "failed"});
    (
        result,
        seen(&[], json!({"/plain-worker.js": [""], "/service.js": [""]})),
    )
}

fn untouched() -> (Value, Value) {
    let result = json!({"plainWorker": true, "moduleWorker": true, "registered": true, "blockedWorker": "ran",
                        "blockedShared": "ran", "plainSocket": "open", "adSocket": "open"});
    let log = seen(
        &["/ad-socket", "/prefetch.js", "/sw-import.js"],
        json!({"/plain-worker.js": [""], "/service.js": [""], PATH: ["kind=worker", "kind=shared"]}),
    );
    (result, log)
}

fn found(mode: &str, case: &(Value, Value)) -> Vec<String> {
    problems(mode, PATH, Some(&case.0), &case.1).unwrap()
}

#[test]
fn test_the_first_plain_rule_for_a_script_path_is_taken() {
    assert_eq!(blocked_path(LISTS).as_deref(), Some(PATH));
}

#[test]
fn test_rules_with_options_wildcards_or_hosts_are_not_plain() {
    assert_eq!(
        blocked_path("||ads.example^\n/track.js$third-party\n/a*b.js\n/x.js^\n"),
        None
    );
    assert_eq!(blocked_path(""), None);
}

#[test]
fn test_the_page_starts_every_kind_of_worker_and_a_prefetch() {
    let html = page_html(PATH);
    assert!(html.contains("new Worker('/plain-worker.js')"));
    assert!(html.contains("new Worker('/module-worker.js', {type: 'module'})"));
    assert!(html.contains(&format!("new Worker('{PATH}?kind=worker')")));
    assert!(html.contains(&format!("new SharedWorker('{PATH}?kind=shared')")));
    assert!(html.contains("serviceWorker.register('/service.js')"));
    assert!(html.contains(&format!("<link rel=\"prefetch\" href=\"http://{AD_HOST}/prefetch.js\"")));
    assert!(html.contains(&format!("new WebSocket('ws://{AD_HOST}/ad-socket')")));
    assert!(html.contains("new WebSocket('ws://' + location.host + '/plain-socket')"));
    assert!(html.contains("/result/page"));
}

#[test]
fn test_the_service_worker_imports_from_the_ad_host_and_survives_a_refusal() {
    let script = service_worker_js();
    assert!(script.contains(&format!("importScripts('http://{AD_HOST}/sw-import.js')")));
    assert!(script.contains("catch"));
}

#[test]
fn test_with_blocking_on_nothing_blocked_is_fetched() {
    assert!(found("native", &blocked()).is_empty());
    assert_eq!(found("native", &untouched()).len(), 5);
}

#[test]
fn test_with_blocking_off_everything_runs() {
    for mode in ["control", "site-off"] {
        assert!(found(mode, &untouched()).is_empty(), "{mode}");
        assert_eq!(found(mode, &blocked()).len(), 5, "{mode}");
    }
}

#[test]
fn test_each_kind_is_named() {
    let mut case = blocked();
    case.1["page"][PATH] = json!(["kind=shared"]);
    case.0["blockedShared"] = json!("ran");
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("shared worker"));
    let mut case = blocked();
    case.1["ad"] = json!(["/sw-import.js"]);
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("service worker"));
    let mut case = blocked();
    case.1["ad"] = json!(["/prefetch.js"]);
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("prefetch"));
}

#[test]
fn test_what_is_not_blocked_must_work_in_every_mode() {
    for (mode, mut case) in [("native", blocked()), ("control", untouched())] {
        case.0["plainWorker"] = json!(false);
        let found_now = found(mode, &case);
        assert_eq!(found_now.len(), 1, "{mode}");
        assert!(found_now[0].contains("plain worker"), "{mode}");
        case.0["plainWorker"] = json!(true);
        case.0["moduleWorker"] = json!(false);
        let found_now = found(mode, &case);
        assert_eq!(found_now.len(), 1, "{mode}");
        assert!(found_now[0].contains("module worker"), "{mode}");
        case.0["moduleWorker"] = json!(true);
        case.0["registered"] = json!(false);
        let found_now = found(mode, &case);
        assert_eq!(found_now.len(), 1, "{mode}");
        assert!(found_now[0].contains("service worker"), "{mode}");
    }
}

#[test]
fn test_a_socket_to_the_ad_host_is_named() {
    let mut case = blocked();
    case.1["ad"] = json!(["/ad-socket"]);
    case.0["adSocket"] = json!("open");
    let found_now = found("native", &case);
    assert_eq!(found_now.len(), 1);
    assert!(found_now[0].contains("WebSocket"));
}

#[test]
fn test_a_plain_socket_must_open_in_every_mode() {
    for (mode, mut case) in [("native", blocked()), ("control", untouched())] {
        case.0["plainSocket"] = json!("failed");
        let found_now = found(mode, &case);
        assert_eq!(found_now.len(), 1, "{mode}");
        assert!(found_now[0].contains("plain WebSocket"), "{mode}");
    }
}

#[test]
fn test_the_server_answers_a_websocket_handshake() {
    // RFC 6455, section 1.3: the example key and its accept value
    assert_eq!(
        websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

#[test]
fn test_no_result_is_a_problem() {
    assert_eq!(
        problems("native", PATH, None, &seen(&[], json!({}))).unwrap(),
        vec!["the page gave no result"]
    );
}

#[test]
fn test_an_unknown_mode_is_an_error() {
    let found = problems("other", PATH, Some(&json!({})), &seen(&[], json!({})));
    assert_eq!(found.unwrap_err(), thoron_qa::Error::Value("other".into()));
}

#[test]
fn sha1_gives_the_standard_digests() {
    let hex = |data: &[u8]| -> String { crate::sha1::digest(data).iter().map(|b| format!("{b:02x}")).collect() };
    // FIPS 180 examples: one block, two blocks, and a million letters
    assert_eq!(hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
    assert_eq!(hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    assert_eq!(
        hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
        "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
    );
    assert_eq!(hex(&vec![b'a'; 1_000_000]), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
}
