// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_site_switch_check.py, but for the setting tests thoron-qa has already; and the
//! ad test page of tools/build/mv2_check.py this check loads.

use serde_json::{json, Value};

use crate::site_switch::*;

#[test]
fn test_settings_page_says_what_the_switch_does() {
    let text = "Ads and trackers\nAds and many trackers are blocked before they load\nBlock ads and trackers\n";
    assert!(label_problems(text).is_empty());
}

#[test]
fn test_upstream_intrusive_ads_wording_is_a_problem() {
    let text = "Intrusive ads\nAds are blocked on sites known to show intrusive or misleading ads\n";
    let found = label_problems(text);
    assert!(!found.is_empty());
    assert!(found.iter().any(|p| p.contains("Intrusive ads")));
}

const LOG: &str = concat!(
    "[1:2:1109/1.0:VERBOSE1:components\\thoron_adblock\\blocked_count.cc:30] ",
    "Thoron native ad blocking: blocked on this page: 1\n",
    "noise\n",
    "[1:2:1109/1.1:VERBOSE1:blocked_count.cc:30] Thoron native ad blocking: blocked on this page: 10\n",
);

#[test]
fn test_the_highest_page_count_is_read_from_the_log() {
    assert_eq!(blocked_count(LOG), 10);
    assert_eq!(blocked_count("nothing here"), 0);
}

#[test]
fn test_the_badge_count_must_cover_every_blocked_request() {
    let run = json!({"ok": true, "page": {"attempts": 10, "loaded": 0, "errors": 10}});
    assert!(count_problems(&run, 10).is_empty());
    assert!(!count_problems(&run, 3).is_empty());
    assert!(!count_problems(&run, 0).is_empty());
}

#[test]
fn test_requests_answered_with_a_stand_in_count_as_blocked() {
    let run = json!({"ok": true, "page": {"attempts": 10, "loaded": 0, "errors": 2, "stand_ins": 8}});
    assert!(count_problems(&run, 10).is_empty());
    assert!(!count_problems(&run, 5).is_empty());
}

fn run_result(loaded: i64, errors: i64) -> Value {
    json!({"ok": true, "page": {"attempts": 10, "loaded": loaded, "errors": errors}})
}

#[test]
fn test_blocked_and_allowed_runs() {
    assert!(problems("none", &run_result(0, 10)).unwrap().is_empty());
    assert!(!problems("none", &run_result(10, 0)).unwrap().is_empty());
    for mode in ["site", "everywhere", "restart"] {
        assert!(problems(mode, &run_result(10, 0)).unwrap().is_empty(), "{mode}");
        assert!(!problems(mode, &run_result(0, 10)).unwrap().is_empty(), "{mode}");
    }
}

#[test]
fn test_a_run_without_a_page_result_fails() {
    let found = problems("site", &json!({"ok": false, "error": "timed out"})).unwrap();
    assert_eq!(found, vec!["the run failed: timed out"]);
}

#[test]
fn test_the_browser_logs_the_count_only_when_asked() {
    let args = launch_command(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("p"),
        8080,
        true,
    );
    assert!(args.contains(&"--vmodule=blocked_count=1".to_string()));
    assert!(args.contains(&format!(
        "--host-resolver-rules=MAP {} 127.0.0.1:8080, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        crate::mv2::AD_HOST
    )));
    assert_eq!(args.last().unwrap(), "about:blank");
    let quiet = launch_command(
        std::path::Path::new("thoron.exe"),
        std::path::Path::new("p"),
        8080,
        false,
    );
    assert!(!quiet.iter().any(|a| a.starts_with("--enable-logging")));
}

#[test]
fn test_the_ad_test_page_asks_the_ad_host_ten_times() {
    let page = crate::mv2::page();
    assert!(page.contains("const ATTEMPTS = 10;"));
    assert!(page.contains("s.src = 'http://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js?n=' + n++;"));
    assert!(page.contains("}, 2000);\nsetTimeout(addFrame, 14000);"));
    assert!(page.contains("<img src=\"/hold?ms=26000\" alt=\"\">"));
    assert!(!page.contains("%("));
}

#[test]
fn the_ad_test_server_records_what_arrives() {
    let server = crate::mv2::TestServer::start().unwrap();
    let base = format!("http://127.0.0.1:{}", server.port());
    let post = |body: &[u8]| thoron_qa::http::fetch("POST", &format!("{base}/result"), Some(body), &[], 10.0).unwrap();
    let script = thoron_qa::http::get(&format!("{base}/pagead/js/adsbygoogle.js?n=3"), 10.0).unwrap();
    assert_eq!(script, b"window.__thoronAd = 1;");
    assert_eq!(server.ad_requests(), 1);
    assert_eq!(post(b"{\"attempts\": 10}").status, 200);
    assert_eq!(server.posted(), Some(json!({"attempts": 10})));
    // a page's text that is not JSON is refused, and what came before stays
    assert_eq!(post(b"not json").status, 400);
    assert_eq!(server.posted(), Some(json!({"attempts": 10})));
}
