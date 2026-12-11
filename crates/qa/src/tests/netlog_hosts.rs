// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-linux netlog-hosts` that cover what other checks use (`digest`, its parts and
//! `seed_prefs`), under the same names; the rest (hosts, reports, the command line) moves with the check. The
//! expected readings beyond the Python assertions were made by the Python module.

use std::collections::HashMap;

use thoron_common::pyjson::{json, Map, Value};

use crate::netlog_hosts::*;

const EXTENSION: &str = "abcdefghijklmnopabcdefghijklmnop";
const BEGIN: i64 = 1;
const END: i64 = 2;
const TICK_OFFSET: i64 = 1_000_000;

fn constants() -> Value {
    json!({"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_SEND_REQUEST_HEADERS": 3,
                             "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 4, "HOST_RESOLVER_MANAGER_REQUEST": 5,
                             "QUIC_SESSION_PACKET_SENT": 6, "HTTP_TRANSACTION_HTTP2_SEND_REQUEST_HEADERS": 7,
                             "HTTP_STREAM_JOB_CONTROLLER": 8},
           "logSourceType": {"URL_REQUEST": 1, "QUIC_SESSION": 2, "HOST_RESOLVER_IMPL_JOB": 3,
                             "HTTP_STREAM_JOB_CONTROLLER": 4},
           "logEventPhase": {"PHASE_BEGIN": 1, "PHASE_END": 2, "PHASE_NONE": 0},
           "netError": {"ERR_NAME_NOT_RESOLVED": -105}, "timeTickOffset": TICK_OFFSET})
}

/// One line of a network log, written the way the browser writes it.
fn event(kind: &str, source: i64, ticks: i64, phase: i64, source_type: &str, params: Value) -> String {
    let c = constants();
    let mut line = Map::new();
    if params.as_object().is_some_and(|p| !p.is_empty()) {
        line.insert("params".into(), params);
    }
    line.insert("phase".into(), json!(phase));
    line.insert(
        "source".into(),
        json!({"id": source, "start_time": ticks.to_string(), "type": c["logSourceType"][source_type]}),
    );
    line.insert("time".into(), json!(ticks.to_string()));
    line.insert("type".into(), c["logEventTypes"][kind].clone());
    crate::py::compact(&Value::Map(line))
}

fn request_event(kind: &str, source: i64, ticks: i64, phase: i64, params: Value) -> String {
    event(kind, source, ticks, phase, "URL_REQUEST", params)
}

fn log(lines: &[String], cut: bool) -> String {
    let text = format!(
        "{{\"constants\":{},\n\"events\": [\n{}",
        crate::py::compact(&constants()),
        lines.join(",\n")
    );
    text + if cut {
        ",\n{\"params\":{\"url\":\"https://cut.example/pa"
    } else {
        "],\n\"polledData\": {}}"
    }
}

fn lookup(host: &str, ticks: i64) -> String {
    event(
        "HOST_RESOLVER_MANAGER_REQUEST",
        50,
        ticks,
        BEGIN,
        "HOST_RESOLVER_IMPL_JOB",
        json!({"host": host}),
    )
}

fn connection(url: &str, ticks: i64, ahead: bool) -> String {
    event(
        "HTTP_STREAM_JOB_CONTROLLER",
        60,
        ticks,
        BEGIN,
        "HTTP_STREAM_JOB_CONTROLLER",
        json!({"is_preconnect": ahead, "url": url}),
    )
}

fn requests() -> Vec<String> {
    let sign_in = annotation_hash("gaia_auth_list_accounts");
    vec![
        lookup("wpad:80", 4000),
        request_event(
            "REQUEST_ALIVE",
            1,
            5000,
            BEGIN,
            json!({"traffic_annotation": sign_in, "url": "https://accounts.google.com/ListAccounts"}),
        ),
        request_event(
            "URL_REQUEST_START_JOB",
            1,
            5000,
            BEGIN,
            json!({"method": "POST", "initiator": "not an origin",
                   "url": "https://accounts.google.com/ListAccounts?gpsia=1&source=ChromiumBrowser"}),
        ),
        lookup("https://accounts.google.com:443", 5001),
        request_event(
            "HTTP_TRANSACTION_HTTP2_SEND_REQUEST_HEADERS",
            1,
            5010,
            0,
            json!({"headers": [":method: POST"]}),
        ),
        request_event(
            "HTTP_TRANSACTION_READ_RESPONSE_HEADERS",
            1,
            5100,
            0,
            json!({"headers": ["HTTP/1.1 200", "content-type: text/plain"]}),
        ),
        request_event(
            "REQUEST_ALIVE",
            2,
            5200,
            BEGIN,
            json!({"traffic_annotation": 424242, "url": "http://first.example/a"}),
        ),
        request_event(
            "URL_REQUEST_START_JOB",
            2,
            5200,
            BEGIN,
            json!({"method": "GET", "url": "http://first.example/a?x=1",
                   "initiator": format!("chrome-extension://{EXTENSION}")}),
        ),
        request_event(
            "HTTP_TRANSACTION_SEND_REQUEST_HEADERS",
            2,
            5210,
            0,
            json!({"headers": ["Host: first.example"]}),
        ),
        request_event(
            "HTTP_TRANSACTION_READ_RESPONSE_HEADERS",
            2,
            5300,
            0,
            json!({"headers": ["HTTP/1.1 302 Found"]}),
        ),
        request_event(
            "URL_REQUEST_START_JOB",
            2,
            5310,
            BEGIN,
            json!({"method": "GET",
                   "url": format!("https://second.example:8443/v2/items/{EXTENSION}:fetchItemSnippet")}),
        ),
        request_event("URL_REQUEST_START_JOB", 2, 5400, END, json!({"net_error": -105})),
        // most of a real log: skipped without being parsed, so it may even be broken inside
        r#"{"params":{broken,"phase":0,"source":{"id":9,"start_time":"5450","type":2},"time":"5450","type":6}"#
            .to_string(),
        request_event(
            "REQUEST_ALIVE",
            3,
            5500,
            BEGIN,
            json!({"traffic_annotation": 1, "url": "http://127.0.0.1:5555/page"}),
        ),
        request_event(
            "URL_REQUEST_START_JOB",
            3,
            5500,
            BEGIN,
            json!({"method": "GET", "url": "http://127.0.0.1:5555/page"}),
        ),
        lookup("http://127.0.0.1:5555", 5500),
        lookup("thispc", 5600),
        lookup("10.0.0.5:8009", 5700),
        connection("https://www.google.com/", 5800, true),
        lookup("https://www.google.com", 5800),
        // a request's own connection
        connection("https://accounts.google.com/ListAccounts", 5000, false),
        connection("http://127.0.0.1:5555/", 5900, true),
        connection("https://www.google.com/", 65800, true),
    ]
}

/// The log of test_netlog_hosts.LOG: no constants, cut off at its end.
const LOG: &str = "{\"constants\":{},\"events\":[\n\
{\"params\":{\"url\":\"https://update.googleapis.com/service/update2/json?cup2key=1\"},\"type\":2},\n\
{\"params\":{\"host\":\"clients2.google.com\",\"port\":443},\"type\":3},\n\
{\"params\":{\"url\":\"http://127.0.0.1:5555/page\"},\"type\":2},\n\
{\"params\":{\"host\":\"localhost\"},\"type\":3},\n\
{\"params\":{\"url\":\"chrome://newtab/\"},\"type\":2},\n\
{\"params\":{\"url\":\"https://update.googleapis.com/other\"},\"type\":2},\n\
{\"params\":{\"host_port_pair\":\"accounts.google.com:443\"}";

#[test]
fn test_the_log_lines_are_written_as_the_python_test_writes_them() {
    assert_eq!(
        requests()[3],
        r#"{"params":{"host":"https://accounts.google.com:443"},"phase":1,"source":{"id":50,"start_time":"5001","type":3},"time":"5001","type":5}"#
    );
}

#[test]
fn test_an_address_of_the_local_network_is_counted_but_not_shown() {
    // what nh.hosts() reads these with: an address of the local network is counted but not shown
    assert_eq!(clean("10.0.0.5:8009"), LOCAL_NETWORK);
    assert_eq!(clean("[fe80::1]:80"), LOCAL_NETWORK);
    assert_eq!(clean("[::1]:9222"), "");
    assert_eq!(clean("0.0.0.0"), "");
    assert_eq!(clean("93.184.216.34:443"), "93.184.216.34");
}

#[test]
fn test_hosts_are_cleaned_as_python_s_ipaddress_reads_them() {
    // read by the Python module (Python 3.12)
    let cases = [
        ("HTTPS://Accounts.Google.com:443/x", "accounts.google.com"),
        ("::ffff:10.0.0.1", LOCAL_NETWORK),
        ("::ffff:127.0.0.1", ""),
        ("fe80::1%25eth0", LOCAL_NETWORK),
        ("100.64.0.1", "100.64.0.1"),
        ("192.0.0.9", "192.0.0.9"),
        ("192.0.0.8", LOCAL_NETWORK),
        ("2001:db8::1", LOCAL_NETWORK),
        ("2001:4860::1", "2001:4860::1"),
        (".example.com.", "example.com"),
        ("010.0.0.1", "010.0.0.1"),
        ("localhost:80", ""),
        ("a:b:c", "a:b:c"),
    ];
    for (host, want) in cases {
        assert_eq!(clean(host), want, "{host}");
    }
}

#[test]
fn test_numbers_are_the_ones_the_browser_logs() {
    // read from a Thoron 158 log: the request for /time/1/current and the filter list downloads
    assert_eq!(annotation_hash("network_time_component"), 46188932);
    assert_eq!(annotation_hash("thoron_adblock_lists"), 117366115);
    assert_eq!(annotations()[&46188932], "network_time_component");
}

#[test]
fn test_requests_with_who_asked_when_and_the_answer() {
    let found = digest(&log(&requests(), false), None, None).unwrap();
    let found = found["requests"].as_array().unwrap();
    let hosts: Vec<&str> = found.iter().map(|r| r["host"].as_str().unwrap()).collect();
    assert_eq!(hosts, ["accounts.google.com", "first.example", "second.example"]);
    let (first, redirect, target) = (&found[0], &found[1], &found[2]);
    assert_eq!(
        first,
        &json!({"host": "accounts.google.com", "at": 1.0, "asked_by": "gaia_auth_list_accounts",
                "method": "POST", "path": "/ListAccounts", "initiator": "not an origin",
                "sent": true, "answer": "200"})
    );
    assert_eq!(
        (
            &redirect["asked_by"],
            &redirect["path"],
            &redirect["answer"],
            &redirect["sent"]
        ),
        (&json!("annotation 424242"), &json!("/a"), &json!("302"), &json!(true))
    );
    assert_eq!(redirect["initiator"], "chrome-extension://<id>");
    assert_eq!(
        (&target["path"], &target["answer"], &target["sent"], &target["at"]),
        (
            &json!("/v2/items/<id>:fetchItemSnippet"),
            &json!("ERR_NAME_NOT_RESOLVED"),
            &json!(false),
            &json!(1.3)
        )
    );
}

#[test]
fn test_the_whole_reading_is_the_python_module_s() {
    let want = r#"{"requests": [{"host": "accounts.google.com", "at": 1.0, "asked_by": "gaia_auth_list_accounts", "method": "POST", "path": "/ListAccounts", "initiator": "not an origin", "sent": true, "answer": "200"}, {"host": "first.example", "at": 1.2, "asked_by": "annotation 424242", "method": "GET", "path": "/a", "initiator": "chrome-extension://<id>", "sent": true, "answer": "302"}, {"host": "second.example", "at": 1.3, "asked_by": "annotation 424242", "method": "GET", "path": "/v2/items/<id>:fetchItemSnippet", "initiator": "", "sent": false, "answer": "ERR_NAME_NOT_RESOLVED"}], "lookups": {"wpad": 1, "(single-label name)": 1, "(local network address)": 1, "www.google.com": 1}, "preconnects": [{"host": "www.google.com", "at": 1.8}, {"host": "www.google.com", "at": 61.8}]}"#;
    assert_eq!(
        crate::py::dumps(&digest(&log(&requests(), false), None, None).unwrap()),
        want
    );
}

#[test]
fn test_times_count_from_the_launch_when_it_is_known() {
    // one second before the first event
    let launched = (TICK_OFFSET + 3000) as f64 / 1000.0;
    let found = digest(&log(&requests(), false), None, Some(launched)).unwrap();
    assert_eq!(found["requests"][0]["at"], json!(2.0));
    assert_eq!(found["preconnects"][1]["at"], json!(62.8));
}

#[test]
fn test_names_only_looked_up() {
    let found = digest(&log(&requests(), false), None, None).unwrap();
    let want = json!({"wpad": 1, SINGLE_LABEL: 1, LOCAL_NETWORK: 1, "www.google.com": 1});
    assert_eq!(found["lookups"], want);
    let order: Vec<String> = found["lookups"]
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.to_string())
        .collect();
    assert_eq!(order, ["wpad", SINGLE_LABEL, LOCAL_NETWORK, "www.google.com"]);
}

#[test]
fn test_connections_opened_before_any_request() {
    assert_eq!(
        digest(&log(&requests(), false), None, None).unwrap()["preconnects"],
        json!([{"host": "www.google.com", "at": 1.8}, {"host": "www.google.com", "at": 61.8}])
    );
}

#[test]
fn test_a_log_cut_off_loses_only_its_last_line() {
    let found = digest(&log(&requests(), true), None, None).unwrap();
    assert_eq!(found["requests"].as_array().unwrap().len(), 3);
}

#[test]
fn test_more_names_can_be_given() {
    let names = HashMap::from([(424242, "some_caller (a/file.cc)".to_string())]);
    let found = digest(&log(&requests(), false), Some(&names), None).unwrap();
    assert_eq!(found["requests"][1]["asked_by"], "some_caller (a/file.cc)");
}

#[test]
fn test_a_log_without_constants_has_no_requests() {
    let nothing = json!({"requests": [], "lookups": {}, "preconnects": []});
    assert_eq!(digest(LOG, None, None).unwrap(), nothing);
    assert_eq!(digest("", None, None).unwrap(), nothing);
}

#[test]
fn test_ids_and_opaque_parts_leave_a_path() {
    assert_eq!(
        path_shown(&format!(
            "/crx/blobs/{}/{}_6_42_1_0.crx",
            "A1b2".repeat(20),
            EXTENSION.to_uppercase()
        )),
        "/crx/blobs/<...>/<id>.crx"
    );
    assert_eq!(
        path_shown(&format!("/edgedl/diffgen-puffin/{EXTENSION}/1f2e")),
        "/edgedl/diffgen-puffin/<id>/1f2e"
    );
    assert_eq!(path_shown("/mail/u/0/feed/atom"), "/mail/u/0/feed/atom");
    assert_eq!(path_shown(""), "/");
}

#[test]
fn test_ids_are_found_as_python_s_re_finds_them() {
    // read by the Python module's pattern
    let cases = [
        ("id://AbcdefghijklmnopabcdefghijklmnoP_1_2x", "id://<id>_2x"),
        ("abcdefghijklmnopabcdefghijklmnop_12_", "<id>"),
        ("zabcdefghijklmnopabcdefghijklmnop", "zabcdefghijklmnopabcdefghijklmnop"),
        ("abcdefghijklmnopabcdefghijklmnop_1a", "<id>_1a"),
        ("abcdefghijklmnopabcdefghijklmnop_1_a", "<id>_a"),
        ("\u{130}bcdefghijklmnopabcdefghijklmnop.", "<id>."),
        (
            "abcdefghijklmnopabcdefghijklmnopabcdefghijklmnopabcdefghijklmnop",
            "abcdefghijklmnopabcdefghijklmnopabcdefghijklmnopabcdefghijklmnop",
        ),
    ];
    for (text, want) in cases {
        assert_eq!(sub_ids(text, "<id>"), want, "{text}");
    }
}

#[test]
fn test_nothing_of_the_log_that_names_the_pc_is_in_the_report() {
    // the reading's part of it (the hosts and the report move with the check)
    let text = crate::py::dumps(&digest(&log(&requests(), false), None, None).unwrap());
    for private in [EXTENSION, "10.0.0.5", "thispc", "gpsia", "x=1"] {
        assert!(!text.contains(private), "{private}");
    }
}

#[test]
fn test_preferences_a_profile_starts_with() {
    let tmp = super::Temp::new("netlog-prefs");
    let prefs: Map = json!({"signin.allowed_on_next_startup": false, "signin.allowed": false, "plain": 2})
        .into_object()
        .unwrap();
    seed_prefs(tmp.path(), &prefs).unwrap();
    let text = std::fs::read_to_string(tmp.path().join("Default").join("Preferences")).unwrap();
    let data: Value = crate::py::loads(&text).unwrap();
    assert_eq!(
        data,
        json!({"signin": {"allowed_on_next_startup": false, "allowed": false}, "plain": 2})
    );
    // json.dumps as Python writes it
    assert_eq!(
        text,
        r#"{"signin": {"allowed_on_next_startup": false, "allowed": false}, "plain": 2}"#
    );
}

// from qa-browser, which had a copy of seed_prefs
#[test]
fn preferences_are_seeded_as_a_tree() {
    let tmp = super::Temp::new("prefs");
    let prefs: Map = json!({
        "download.default_directory": "x",
        "download.prompt_for_download": false,
        "safebrowsing.enabled": false,
    })
    .into_object()
    .unwrap();
    seed_prefs(tmp.path(), &prefs).unwrap();
    let text = std::fs::read_to_string(tmp.path().join("Default").join("Preferences")).unwrap();
    assert_eq!(
        text,
        "{\"download\": {\"default_directory\": \"x\", \"prompt_for_download\": false}, \
         \"safebrowsing\": {\"enabled\": false}}"
    );
}

/// Logs of another shape end the parser as Python 3.12 ended it (its words recorded).
#[test]
fn logs_of_another_shape_end_as_python_ended() {
    let read = |text: &str| {
        digest(text, None, None)
            .map(|v| crate::py::compact(&v))
            .map_err(|e| e.line())
    };
    // constants null
    assert_eq!(
        read(
            r#"{"constants": null,
"events": [

]}"#
        ),
        Err("AttributeError: 'NoneType' object has no attribute 'get'".to_string())
    );
    // types list
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": [1], "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [

]}"#
        ),
        Err("AttributeError: 'list' object has no attribute 'items'".to_string())
    );
    // types unhashable
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"A": [1]}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [

]}"#
        ),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
    // phase int
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": 5, "netError": {"ERR_X": -2}},
"events": [

]}"#
        ),
        Err("AttributeError: 'int' object has no attribute 'get'".to_string())
    );
    // event type list
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": [1], "time": "1"}
]}"#
        ),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
    // source type list
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": [1]}, "type": 2, "time": "1"}
]}"#
        ),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
    // source id list
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": [7], "type": 1}, "type": 2, "time": "1"}
]}"#
        ),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
    // time inf
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": 2, "time": Infinity}
]}"#
        ),
        Err("OverflowError: cannot convert float infinity to integer".to_string())
    );
    // headers dict
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": 2, "phase": 1, "time": "5", "params": {"url": "https://a.example/x"}},
{"source": {"id": 7, "type": 1}, "type": 3, "phase": 1, "time": "6", "params": {"headers": {"a": 1}}}
]}"#
        ),
        Err("KeyError: 0".to_string())
    );
    // headers int
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": 2, "phase": 1, "time": "5", "params": {"url": "https://a.example/x"}},
{"source": {"id": 7, "type": 1}, "type": 3, "phase": 1, "time": "6", "params": {"headers": 5}}
]}"#
        ),
        Err("TypeError: 'int' object is not subscriptable".to_string())
    );
    // headers text
    assert_eq!(read(r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": 2, "phase": 1, "time": "5", "params": {"url": "https://a.example/x"}},
{"source": {"id": 7, "type": 1}, "type": 3, "phase": 1, "time": "6", "params": {"headers": "HTTP/1.1 200"}}
]}"#), Ok("{\"requests\":[{\"host\":\"a.example\",\"at\":0.0,\"asked_by\":\"annotation None\",\"method\":\"\",\"path\":\"/x\",\"initiator\":\"\",\"sent\":false,\"answer\":\"H\"}],\"lookups\":{},\"preconnects\":[]}".to_string()));
    // net_error list
    assert_eq!(
        read(
            r#"{"constants": {"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 3}, "logSourceType": {"URL_REQUEST": 1}, "logEventPhase": {"PHASE_BEGIN": 1}, "netError": {"ERR_X": -2}},
"events": [
{"source": {"id": 7, "type": 1}, "type": 2, "phase": 1, "time": "5", "params": {"url": "https://a.example/x"}},
{"source": {"id": 7, "type": 1}, "type": 1, "phase": 2, "time": "6", "params": {"net_error": [1]}}
]}"#
        ),
        Err("TypeError: unhashable type: 'list'".to_string())
    );
}
