// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the shared parts of `thoron-qa-adblock-engine adblock-site-switch-check`, `adblock-syntax-check`
//! and `adblock-cosmetic-check`, from the Python checks' tests.

use std::path::Path;

use thoron_common::pyjson::json;

use crate::adblock_cosmetic_check::*;
use crate::adblock_site_switch_check::*;
use crate::adblock_syntax_check::*;
use crate::cdp::evaluate_reply;
use crate::error::Error;
use crate::py;

fn args_of(js: &str) -> thoron_common::pyjson::Value {
    py::loads(&js[js.find('[').unwrap()..=js.rfind(']').unwrap()]).unwrap()
}

#[test]
fn test_site_mode_allows_ads_on_the_test_host_through_the_settings_handler() {
    let js = settings_call("site").unwrap().unwrap();
    assert!(js.starts_with("chrome.send('setCategoryPermissionForPattern', "));
    assert_eq!(args_of(&js), json!([SITE_PATTERN, "", "ads", "allow", false]));
    assert_eq!(
        js,
        r#"chrome.send('setCategoryPermissionForPattern', ["127.0.0.1", "", "ads", "allow", false])"#
    );
}

#[test]
fn test_everywhere_mode_sets_the_default() {
    let js = settings_call("everywhere").unwrap().unwrap();
    assert_eq!(args_of(&js), json!(["ads", "allow"]));
    assert!(js.contains("setDefaultValueForContentType"));
}

#[test]
fn test_none_and_restart_change_nothing() {
    assert_eq!(settings_call("none").unwrap(), None);
    assert_eq!(settings_call("restart").unwrap(), None);
    assert_eq!(settings_call("other").unwrap_err(), Error::Value("other".into()));
}

#[test]
fn test_the_site_pattern_covers_every_port_of_the_test_host() {
    // the restart run gets a new server port, so the choice must not be tied to one
    assert_eq!(SITE_PATTERN, "127.0.0.1");
}

#[test]
fn test_the_warm_up_page_reports_nothing_and_frames_nothing() {
    assert!(!WARM_HTML.contains("/result"));
    assert!(!WARM_HTML.contains("iframe"));
    assert!(!WARM_HTML.contains("script"));
}

#[test]
fn test_both_https_first_features_are_off_for_the_plain_http_test_page() {
    assert!(NO_HTTPS_FIRST.split(',').any(|f| f == "HttpsUpgrades"));
    assert!(NO_HTTPS_FIRST
        .split(',')
        .any(|f| f == "HttpsFirstBalancedModeAutoEnable"));
}

#[test]
fn test_a_value_comes_back_from_the_page_and_an_exception_is_an_error() {
    assert_eq!(
        evaluate_reply(json!({"result": {"type": "string", "value": "ok"}})).unwrap(),
        json!("ok")
    );
    assert_eq!(
        evaluate_reply(json!({"result": {"type": "undefined"}})).unwrap(),
        json!(null)
    );
    let thrown = evaluate_reply(json!({"result": {"type": "object"}, "exceptionDetails": {"text": "Uncaught"}}));
    assert_eq!(thrown.unwrap_err(), Error::Runtime("the page threw: Uncaught ".into()));
    let thrown =
        evaluate_reply(json!({"exceptionDetails": {"text": "Uncaught", "exception": {"description": "Error: x"}}}));
    assert_eq!(
        thrown.unwrap_err(),
        Error::Runtime("the page threw: Uncaught Error: x".into())
    );
}

#[test]
fn test_the_gif_is_a_1x1_gif() {
    let hex = "47494638396101000100800000000000ffffff21f90401000000002c00000000010001000002024401003b";
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    assert_eq!(GIF, bytes.as_slice());
}

#[test]
fn test_the_test_browser_maps_its_hosts_and_switches_the_engine() {
    let args = launch_command(
        Path::new("thoron.exe"),
        Path::new("p"),
        8080,
        &["a.example", "b.example"],
        true,
        &["X"],
    );
    assert_eq!(args[0], "thoron.exe");
    assert!(args.contains(&"--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable".to_string()));
    assert!(args.contains(
        &"--host-resolver-rules=MAP a.example 127.0.0.1:8080, MAP b.example 127.0.0.1:8080, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1"
            .to_string()
    ));
    assert!(args.contains(&"--enable-features=X,ThoronNativeAdblock".to_string()));
    assert_eq!(args.last().unwrap(), "about:blank");
    let off = launch_command(
        Path::new("thoron.exe"),
        Path::new("p"),
        8080,
        &["a.example"],
        false,
        &[],
    );
    assert!(off.contains(
        &"--disable-features=HttpsUpgrades,HttpsFirstBalancedModeAutoEnable,ThoronNativeAdblock".to_string()
    ));
    assert!(!off.iter().any(|a| a.starts_with("--enable-features")));
}

#[test]
fn test_the_port_file_is_waited_for_and_read() {
    let tmp = super::Temp::new("adblock-port");
    std::fs::write(tmp.path().join("DevToolsActivePort"), "9333\n/devtools/browser/x\n").unwrap();
    assert_eq!(devtools_port(tmp.path()).unwrap(), 9333);
}

#[test]
fn test_hosts_not_fit_for_a_report_are_named() {
    assert!(NOT_FOR_REPORTS.contains(&"pirate"));
    assert_eq!(NOT_FOR_REPORTS.len(), 18);
}
