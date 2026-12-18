// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-linux netlog-hosts`: hosts a fresh profile contacts, what asks for each and when (ROADMAP
//! S.10, S.15), the Python tool's tests under the same names: the tests of what this crate does (hosts, the capture,
//! the reports, the command line); the reading of a log (`digest`) is tested with thoron-qa, where it is. The log lines
//! are written the way the Python test writes them.

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::error::Error;
use thoron_qa::netlog_hosts::{annotation_hash, annotations, digest, LOCAL_NETWORK};
use thoron_qa::process::Process;

use super::Temp;
use crate::netlog::*;

const EXTENSION: &str = "abcdefghijklmnopabcdefghijklmnop";
const BEGIN: i64 = 1;
const END: i64 = 2;

/// The log of test_netlog_hosts.LOG: no constants, cut off at its end (the browser was stopped).
const LOG: &str = "{\"constants\":{},\"events\":[\n\
{\"params\":{\"url\":\"https://update.googleapis.com/service/update2/json?cup2key=1\"},\"type\":2},\n\
{\"params\":{\"host\":\"clients2.google.com\",\"port\":443},\"type\":3},\n\
{\"params\":{\"url\":\"http://127.0.0.1:5555/page\"},\"type\":2},\n\
{\"params\":{\"host\":\"localhost\"},\"type\":3},\n\
{\"params\":{\"url\":\"chrome://newtab/\"},\"type\":2},\n\
{\"params\":{\"url\":\"https://update.googleapis.com/other\"},\"type\":2},\n\
{\"params\":{\"host_port_pair\":\"accounts.google.com:443\"}";

fn constants() -> Value {
    json!({"logEventTypes": {"REQUEST_ALIVE": 1, "URL_REQUEST_START_JOB": 2, "HTTP_TRANSACTION_SEND_REQUEST_HEADERS": 3,
                             "HTTP_TRANSACTION_READ_RESPONSE_HEADERS": 4, "HOST_RESOLVER_MANAGER_REQUEST": 5,
                             "QUIC_SESSION_PACKET_SENT": 6, "HTTP_TRANSACTION_HTTP2_SEND_REQUEST_HEADERS": 7,
                             "HTTP_STREAM_JOB_CONTROLLER": 8},
           "logSourceType": {"URL_REQUEST": 1, "QUIC_SESSION": 2, "HOST_RESOLVER_IMPL_JOB": 3,
                             "HTTP_STREAM_JOB_CONTROLLER": 4},
           "logEventPhase": {"PHASE_BEGIN": 1, "PHASE_END": 2, "PHASE_NONE": 0},
           "netError": {"ERR_NAME_NOT_RESOLVED": -105}, "timeTickOffset": 1_000_000})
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
    thoron_qa::py::compact(&Value::Map(line))
}

fn request(kind: &str, source: i64, ticks: i64, phase: i64, params: Value) -> String {
    event(kind, source, ticks, phase, "URL_REQUEST", params)
}

fn log(lines: &[String], cut: bool) -> String {
    let text = format!(
        "{{\"constants\":{},\n\"events\": [\n{}",
        thoron_qa::py::compact(&constants()),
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
        request(
            "REQUEST_ALIVE",
            1,
            5000,
            BEGIN,
            json!({"traffic_annotation": sign_in, "url": "https://accounts.google.com/ListAccounts"}),
        ),
        request(
            "URL_REQUEST_START_JOB",
            1,
            5000,
            BEGIN,
            json!({"method": "POST", "initiator": "not an origin",
                   "url": "https://accounts.google.com/ListAccounts?gpsia=1&source=ChromiumBrowser"}),
        ),
        lookup("https://accounts.google.com:443", 5001),
        request(
            "HTTP_TRANSACTION_HTTP2_SEND_REQUEST_HEADERS",
            1,
            5010,
            0,
            json!({"headers": [":method: POST"]}),
        ),
        request(
            "HTTP_TRANSACTION_READ_RESPONSE_HEADERS",
            1,
            5100,
            0,
            json!({"headers": ["HTTP/1.1 200", "content-type: text/plain"]}),
        ),
        request(
            "REQUEST_ALIVE",
            2,
            5200,
            BEGIN,
            json!({"traffic_annotation": 424242, "url": "http://first.example/a"}),
        ),
        request(
            "URL_REQUEST_START_JOB",
            2,
            5200,
            BEGIN,
            json!({"method": "GET", "url": "http://first.example/a?x=1",
                   "initiator": format!("chrome-extension://{EXTENSION}")}),
        ),
        request(
            "HTTP_TRANSACTION_SEND_REQUEST_HEADERS",
            2,
            5210,
            0,
            json!({"headers": ["Host: first.example"]}),
        ),
        request(
            "HTTP_TRANSACTION_READ_RESPONSE_HEADERS",
            2,
            5300,
            0,
            json!({"headers": ["HTTP/1.1 302 Found"]}),
        ),
        request(
            "URL_REQUEST_START_JOB",
            2,
            5310,
            BEGIN,
            json!({"method": "GET",
                   "url": format!("https://second.example:8443/v2/items/{EXTENSION}:fetchItemSnippet")}),
        ),
        request("URL_REQUEST_START_JOB", 2, 5400, END, json!({"net_error": -105})),
        // most of a real log: skipped without being parsed, so it may even be broken inside
        r#"{"params":{broken,"phase":0,"source":{"id":9,"start_time":"5450","type":2},"time":"5450","type":6}"#
            .to_string(),
        request(
            "REQUEST_ALIVE",
            3,
            5500,
            BEGIN,
            json!({"traffic_annotation": 1, "url": "http://127.0.0.1:5555/page"}),
        ),
        request(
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

fn map(value: Value) -> Map {
    value.as_object().cloned().unwrap()
}

// ----- HostsTests ---------------------------------------------------------------------------------------------

#[test]
fn test_the_build_is_read_from_the_logs_own_header() {
    // ROADMAP S.10: the release gate takes a report of its own build only
    let head = "{\"constants\":{\"clientInfo\":{\"cl\":\"abc-refs/branch-heads/8127@{#1825}\",\
                \"command_line\":\"\\\"thoron.exe\\\" --flag=\\\"version\\\":\\\"1.2.3.4\\\"\",\"name\":\"Thoron\",\
                \"version\":\"158.0.8127.6505\",\"version_mod\":\"\"},\"logEventTypes\":{}},\"events\":[";
    assert_eq!(build_of(head).as_deref(), Some("158.0.8127.6505"));
    assert_eq!(
        build_of("{\"constants\":{},\"events\":[{\"params\":{\"version\":\"1.2.3.4\"}}"),
        None
    );
}

#[test]
fn test_external_hosts_from_a_truncated_log() {
    assert_eq!(
        hosts(LOG),
        map(json!({"update.googleapis.com": 2, "clients2.google.com": 1, "accounts.google.com": 1}))
    );
}

#[test]
fn test_scheme_and_port_forms_are_one_host() {
    let text =
        "{\"params\":{\"host\":\"https://accounts.google.com\"}},{\"params\":{\"host\":\"accounts.google.com:443\"}},\
                {\"params\":{\"host\":\"http://127.0.0.1:34519\"}},\
                {\"params\":{\"host\":\"optimizationguide-pa.googleapis.com:443\"}}";
    assert_eq!(
        hosts(text),
        map(json!({"accounts.google.com": 2, "optimizationguide-pa.googleapis.com": 1}))
    );
}

#[test]
fn test_local_and_internal_are_ignored() {
    let found = hosts(LOG);
    for local in ["127.0.0.1", "localhost", "newtab"] {
        assert!(!found.contains_key(local));
    }
}

#[test]
fn test_an_address_of_the_local_network_is_counted_but_not_shown() {
    let text = "{\"params\":{\"url\":\"http://10.0.0.5:8009/setup\"}},{\"params\":{\"host\":\"[fe80::1]:80\"}},\
                {\"params\":{\"host\":\"[::1]:9222\"}},{\"params\":{\"host\":\"0.0.0.0\"}},\
                {\"params\":{\"host\":\"93.184.216.34:443\"}}";
    let mut want = Map::new();
    want.insert(LOCAL_NETWORK.into(), json!(2));
    want.insert("93.184.216.34".into(), json!(1));
    assert_eq!(hosts(text), want);
}

#[test]
fn test_markdown() {
    let md = to_markdown(
        &map(json!({"update.googleapis.com": 2})),
        "Thoron 158",
        120.0,
        "one local page",
    );
    assert!(md.contains("| update.googleapis.com | 2 |"));
    assert!(md.contains("120 s"));
}

// ----- AnnotationTests ----------------------------------------------------------------------------------------

#[test]
fn test_numbers_are_the_ones_the_browser_logs() {
    // read from a Thoron 158 log: the request for /time/1/current and the filter list downloads
    assert_eq!(annotation_hash("network_time_component"), 46188932);
    assert_eq!(annotation_hash("thoron_adblock_lists"), 117366115);
    assert_eq!(annotations()[&46188932], "network_time_component");
}

#[test]
fn test_table_of_a_chromium_checkout() {
    let xml = "<annotations>\n <item id=\"update_client\" added_in_milestone=\"120\" content_hash_code=\"0123abcd\" \
               os_list=\"linux,windows\" file_path=\"components/update_client/net/network_impl.cc\" />\n \
               <item id=\"old_one\" added_in_milestone=\"62\" type=\"partial\" />\n</annotations>";
    let names = load_annotations(xml);
    assert_eq!(
        names[&annotation_hash("update_client")],
        "update_client (components/update_client/net/network_impl.cc)"
    );
    assert_eq!(names[&annotation_hash("old_one")], "old_one");
}

// ----- PublishableTests ---------------------------------------------------------------------------------------

#[test]
fn test_nothing_of_the_log_that_names_the_pc_is_in_the_report() {
    let text = log(&requests(), false);
    let mut run = Map::new();
    run.insert("hosts".into(), Value::Map(hosts(&text)));
    if let Some(parts) = digest(&text, None, None).unwrap().into_object() {
        run.extend(parts);
    }
    run.insert("arrived".into(), json!({}));
    let run = Value::Map(run);
    let shown = thoron_qa::py::compact(&run) + &detail_markdown(&[run]);
    for private in [EXTENSION, "10.0.0.5", "thispc", "gpsia", "x=1"] {
        assert!(!shown.contains(private), "{private}");
    }
}

// ----- ProfileTests -------------------------------------------------------------------------------------------

#[test]
fn test_components_that_arrived() {
    let tmp = Temp::new("arrived");
    let root = tmp.path();
    for (folder, text) in [
        (
            "CertificateRevocation/10300",
            "{\"name\": \"crl-set\", \"version\": \"10300\"}",
        ),
        ("Broken/1", "{not json"),
        ("NoVersion/1", "{\"name\": \"x\"}"),
    ] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
        std::fs::write(root.join(folder).join("manifest.json"), text).unwrap();
    }
    std::fs::create_dir(root.join("Default")).unwrap();
    std::fs::write(root.join("Default").join("Preferences"), "{}").unwrap();
    assert_eq!(arrived(root), map(json!({"CertificateRevocation": "10300"})));
}

#[test]
fn test_preference_arguments() {
    assert_eq!(
        pref("signin.allowed=false").unwrap(),
        ("signin.allowed".into(), json!(false))
    );
    assert_eq!(pref("a.b=text").unwrap(), ("a.b".into(), json!("text")));
    assert_eq!(pref("no-value").unwrap_err(), "'no-value' is not NAME=VALUE");
}

// ----- CaptureTests -------------------------------------------------------------------------------------------

#[derive(Default)]
struct Seen {
    args: Vec<String>,
    prefs: Value,
    stopped: u32,
}

fn hooks(seen: Rc<RefCell<Seen>>, write_log: bool) -> Hooks {
    let launched = seen.clone();
    Hooks {
        launch: Box::new(move |_browser, profile, args| {
            let mut s = launched.borrow_mut();
            s.args = args.to_vec();
            s.prefs = std::fs::read_to_string(profile.join("Default").join("Preferences"))
                .ok()
                .and_then(|t| thoron_common::pyjson::loads(&t).ok())
                .unwrap_or(Value::Null);
            if write_log {
                let written = args.iter().find_map(|a| a.strip_prefix("--log-net-log=")).unwrap();
                std::fs::write(written, log(&requests(), false)).unwrap();
                let trials = profile.join("OriginTrials").join("1.0");
                std::fs::create_dir_all(&trials).unwrap();
                std::fs::write(trials.join("manifest.json"), "{\"version\": \"1.0\"}").unwrap();
            }
            Ok(Process::fake(4242))
        }),
        spawn: Box::new(|_| Ok(Process::fake(1))),
        // as when a file is still held: the folder is not gone yet
        stop: Box::new(move |proc, _profile| seen.borrow_mut().stopped = proc.pid()),
        sleep: Box::new(|_| {}),
    }
}

fn capture_with(work: &Path, more: impl FnOnce(&mut Capture)) -> (Value, Rc<RefCell<Seen>>) {
    let seen = Rc::new(RefCell::new(Seen::default()));
    let mut job = Capture {
        browser: "thoron.exe".into(),
        work: work.to_path_buf(),
        seconds: 5.0,
        switches: vec!["--disable-features=X".into()],
        prefs: map(json!({"a.b": 1})),
        ..Capture::default()
    };
    more(&mut job);
    let run = capture(&hooks(seen.clone(), true), &job, &mut Vec::new()).unwrap();
    (run, seen)
}

fn listing(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn test_a_run_reads_the_log_and_leaves_nothing_behind() {
    let tmp = Temp::new("capture");
    let work = tmp.path().join("work");
    let (run, seen) = capture_with(&work, |_| {});
    assert_eq!(listing(&work), Vec::<String>::new()); // no profile, no raw log
    let seen = seen.borrow();
    assert_eq!(seen.stopped, 4242);
    assert_eq!(seen.prefs, json!({"a": {"b": 1}}));
    assert!(seen.args.contains(&"--disable-features=X".to_string()));
    let at = |arg: &str| seen.args.iter().position(|a| a == arg).unwrap();
    assert!(at(OWN_DOWNLOADS) < at("--disable-features=X"));
    assert!(seen.args.last().unwrap().starts_with("http://127.0.0.1:"));
    assert_eq!(run["arrived"], json!({"OriginTrials": "1.0"}));
    assert_eq!(run["requests"].as_array().unwrap().len(), 3);
    assert_eq!(run["preconnects"].as_array().unwrap().len(), 2);
    assert_eq!(run["hosts"]["accounts.google.com"], json!(4)); // every mention in the log
}

#[test]
fn test_the_raw_log_is_kept_only_when_asked() {
    let tmp = Temp::new("keep-log");
    let work = tmp.path().join("work");
    capture_with(&work, |job| job.keep_log = true);
    let names = listing(&work);
    assert_eq!(names.len(), 1);
    assert!(names[0].ends_with(".json"));
}

#[test]
fn test_another_page_can_be_opened_instead_of_the_local_one() {
    let tmp = Temp::new("page");
    let (_, seen) = capture_with(&tmp.path().join("work"), |job| {
        job.page = Some("chrome://newtab/".into())
    });
    let seen = seen.borrow();
    assert_eq!(seen.args.last().unwrap(), "chrome://newtab/");
    assert!(!seen.args.iter().any(|a| a.starts_with("http://127.0.0.1")));
}

#[test]
fn test_a_later_start_of_the_same_profile_is_measured_on_its_own() {
    let tmp = Temp::new("again");
    let work = tmp.path().join("work");
    let (run, _) = capture_with(&work, |job| job.again = true);
    assert_eq!(listing(&work), Vec::<String>::new());
    assert!(run.get("again").is_some());
    assert_eq!(run["again"]["requests"].as_array().unwrap().len(), 3);
    assert!(run["again"].get("again").is_none());
}

#[test]
fn test_a_visible_start_is_a_persons_first_start() {
    let visible = start_args(Path::new("prof"), true);
    assert!(!visible.contains(&"--headless=new".to_string()));
    assert!(!visible.contains(&"--no-first-run".to_string())); // the first-run page is what is measured
    assert!(visible.contains(&"--user-data-dir=prof".to_string()));
    let headless = start_args(Path::new("prof"), false);
    assert!(headless.contains(&"--headless=new".to_string()));
    assert!(headless.contains(&"--no-first-run".to_string()));
}

#[test]
fn test_no_log_is_an_error() {
    let tmp = Temp::new("no-log");
    let seen = Rc::new(RefCell::new(Seen::default()));
    let job = Capture {
        browser: "thoron.exe".into(),
        work: tmp.path().join("work"),
        seconds: 5.0,
        ..Capture::default()
    };
    let got = capture(&hooks(seen, false), &job, &mut Vec::new());
    assert!(matches!(got, Err(Error::Runtime(_))));
}

// ----- ReportTests --------------------------------------------------------------------------------------------

type Asked<'a> = (&'a str, f64, &'a str, &'a str, &'a str);

fn run_of(requests: &[Asked], lookups: Value, arrived: Value, ahead: &[f64]) -> Value {
    let found: Vec<Value> = requests
        .iter()
        .map(|(host, at, by, path, answer)| {
            json!({"host": host, "at": at, "asked_by": by, "method": "GET", "path": path, "initiator": "",
                   "sent": true, "answer": answer})
        })
        .collect();
    let mut hosts = Map::new();
    for r in &found {
        hosts.insert(r["host"].as_str().unwrap().into(), json!(3));
    }
    let preconnects: Vec<Value> = ahead
        .iter()
        .map(|at| json!({"host": "www.google.com", "at": at}))
        .collect();
    json!({"hosts": hosts, "requests": found, "lookups": lookups, "preconnects": preconnects, "arrived": arrived})
}

fn runs() -> Vec<Value> {
    vec![
        run_of(
            &[
                (
                    "mail.google.com",
                    15.2,
                    "thoron_mail_feed",
                    "/mail/u/0/feed/atom",
                    "401",
                ),
                (
                    "mail.google.com",
                    135.2,
                    "thoron_mail_feed",
                    "/mail/u/0/feed/atom",
                    "401",
                ),
                ("www.google.com", 0.4, "aim_eligibility_fetch", "/async/folae", "200"),
            ],
            json!({"wpad": 7}),
            json!({"OriginTrials": "1.0"}),
            &[0.4, 0.6, 60.5],
        ),
        run_of(
            &[("mail.google.com", 15.6, "thoron_mail_feed", "/mail/u/0/feed/atom", "")],
            json!({}),
            json!({"OriginTrials": "1.0", "Crowd Deny": "2"}),
            &[],
        ),
    ]
}

#[test]
fn test_by_host_over_several_runs() {
    let table = by_host(&runs());
    assert_eq!(
        table["mail.google.com"],
        json!({"runs": 2, "requests": [2, 1], "first": [15.2, 15.6], "asked_by": {"thoron_mail_feed": 3},
               "paths": {"GET /mail/u/0/feed/atom": 3}, "answers": {"401": 2, "no answer": 1}})
    );
    assert_eq!(
        (&table["www.google.com"]["runs"], &table["www.google.com"]["requests"]),
        (&json!(1), &json!([1]))
    );
}

#[test]
fn test_markdown_of_the_requests() {
    let md = detail_markdown(&runs());
    assert!(md.contains(
        "| www.google.com | 1 | 1 | 0.4 | `aim_eligibility_fetch` (1) | `GET /async/folae` (1) | `200` (1) |"
    ));
    assert!(md.contains("| mail.google.com | 2 | 1 to 2 | 15.2 to 15.6 | `thoron_mail_feed` (3) |"));
    // in the order they are asked
    assert!(md.find("www.google.com").unwrap() < md.find("mail.google.com").unwrap());
    assert!(md.contains("Looked up without a request: `wpad` (in 1 of 2)"));
    assert!(md
        .contains("Connected to before any request (preconnect): `www.google.com` (in 1 of 2, 3 a run, first at 0.4)"));
    assert!(md.contains("Crowd Deny (in 1 of 2), OriginTrials (in 2 of 2)"));
    assert!(detail_markdown(&[run_of(&[], json!({}), json!({}), &[])]).contains("| (none) | 0 |"));
}

#[test]
fn test_hosts_that_had_to_stay_away() {
    assert_eq!(
        contacted(&runs(), &["WWW.google.com".into(), "accounts.google.com".into()]),
        ["www.google.com"]
    );
    assert_eq!(contacted(&runs(), &[]), Vec::<String>::new());
}

// ----- MainTests ----------------------------------------------------------------------------------------------

const ARGS: [&str; 11] = [
    "--browser",
    "thoron.exe",
    "--work",
    "work",
    "--seconds",
    "5",
    "--runs",
    "2",
    "--switch=--disable-features=AimServerEligibilityEnabled",
    "--pref",
    "signin.allowed=false",
];

fn main_of(extra: &[&str]) -> (u8, String, String, Vec<Capture>) {
    let argv: Vec<String> = ARGS.iter().chain(extra).map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut calls: Vec<Capture> = Vec::new();
    let mut next = runs().into_iter();
    let status = main_with(
        &argv,
        &mut |job, _| {
            calls.push(job.clone());
            Ok(next.next().unwrap())
        },
        &mut out,
        &mut err,
    );
    (
        status,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
        calls,
    )
}

#[test]
fn test_runs_switches_and_preferences_reach_the_browser() {
    let (status, text, _, calls) = main_of(&[]);
    assert_eq!(status, 0);
    assert_eq!(calls.len(), 2);
    let last = calls.last().unwrap();
    assert_eq!(
        (last.seconds, last.switches.clone(), last.prefs.clone()),
        (
            5.0,
            vec!["--disable-features=AimServerEligibilityEnabled".to_string()],
            map(json!({"signin.allowed": false}))
        )
    );
    assert!(text.contains("| mail.google.com | 6 |")); // log entries of both runs
    assert!(text.contains("## Requests"));
    assert!(text.contains("one local page"));
}

#[test]
fn test_the_report_names_the_page_that_was_opened() {
    let (status, text, _, calls) = main_of(&["--page", "chrome://newtab/"]);
    assert_eq!(
        (status, calls.last().unwrap().page.as_deref()),
        (0, Some("chrome://newtab/"))
    );
    assert!(text.contains("the page `chrome://newtab/`, 5 s"));
}

#[test]
fn test_a_host_that_must_be_absent_fails_the_run() {
    assert_eq!(main_of(&["--absent", "www.google.com"]).0, 1);
    assert_eq!(main_of(&["--absent", "optimizationguide-pa.googleapis.com"]).0, 0);
}

#[test]
fn test_the_measurement_is_written_run_by_run() {
    let tmp = Temp::new("main-json");
    let saved_to = tmp.path().join("out").join("hosts.json");
    let report = tmp.path().join("hosts.md");
    let (status, _, _, _) = main_of(&["--json", saved_to.to_str().unwrap(), "--md", report.to_str().unwrap()]);
    let saved: Value = thoron_common::pyjson::loads(&std::fs::read_to_string(&saved_to).unwrap()).unwrap();
    assert!(std::fs::read_to_string(&report)
        .unwrap()
        .starts_with("# Hosts contacted"));
    assert_eq!(status, 0);
    assert_eq!(
        (
            saved["runs"].as_array().unwrap().len(),
            &saved["seconds"],
            &saved["prefs"]
        ),
        (2, &json!(5.0), &json!({"signin.allowed": false}))
    );
    // the browser of ARGS is not there: the report says so with an empty hash, which the release refuses
    assert_eq!(saved["binary_sha256"], json!(""));
}

/// ROADMAP Q.16: the report names the binary it measured, by its SHA-256.
#[test]
fn test_the_measurement_names_the_binary_that_ran() {
    let tmp = Temp::new("main-binary");
    let program = tmp.path().join(if cfg!(windows) { "thoron.exe" } else { "thoron" });
    let binary = if cfg!(windows) {
        tmp.path().join("chrome.dll")
    } else {
        program.clone()
    };
    std::fs::write(&program, b"program").unwrap();
    std::fs::write(&binary, b"the browser").unwrap();
    let saved_to = tmp.path().join("hosts.json");
    let mut argv: Vec<String> = ARGS.iter().map(|s| s.to_string()).collect();
    let at = argv.iter().position(|a| a == "--browser").unwrap();
    argv[at + 1] = program.to_string_lossy().into_owned();
    argv.extend(["--json".to_string(), saved_to.to_string_lossy().into_owned()]);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = main_with(
        &argv,
        &mut |_, _| Ok(json!({"build": "158.0.8127.3000", "hosts": {}})),
        &mut out,
        &mut err,
    );
    assert_eq!(status, 0, "{}", String::from_utf8_lossy(&err));
    let saved: Value = thoron_common::pyjson::loads(&std::fs::read_to_string(&saved_to).unwrap()).unwrap();
    assert_eq!(
        saved["binary_sha256"],
        json!(thoron_qa::binary::bytes_sha256(b"the browser"))
    );
}

#[test]
fn test_a_browser_that_wrote_no_log_is_an_error() {
    let argv: Vec<String> = ARGS.iter().map(|s| s.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = main_with(
        &argv,
        &mut |_, _| Err(Error::Runtime("the browser wrote no network log".into())),
        &mut out,
        &mut err,
    );
    assert_eq!(status, 1);
    assert!(String::from_utf8(err).unwrap().contains("no network log"));
}

#[test]
fn test_a_preference_that_is_not_name_value_is_refused_as_argparse_refuses_it() {
    let argv: Vec<String> = ["--browser", "b", "--work", "w", "--pref", "no-value"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = main_with(&argv, &mut |_, _| unreachable!(), &mut out, &mut err);
    assert_eq!(status, 2);
    assert!(String::from_utf8(err)
        .unwrap()
        .ends_with("error: argument --pref: 'no-value' is not NAME=VALUE\n"));
}

/// An --annotations file that is not there stops the run with the words of Python's open(), and its name.
#[test]
fn test_annotations_that_are_not_there_are_named() {
    let argv: Vec<String> = [
        "--browser",
        "b",
        "--work",
        "w",
        "--annotations",
        "no-such-annotations.xml",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let status = main_with(&argv, &mut |_, _| unreachable!(), &mut out, &mut err);
    assert_eq!(status, 1);
    assert_eq!(
        String::from_utf8(err).unwrap(),
        "netlog_hosts: [Errno 2] No such file or directory: 'no-such-annotations.xml'\n"
    );
}
