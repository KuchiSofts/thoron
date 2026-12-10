// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-settings-link-check`: Thoron adblock in the side menu of
//! chrome://settings: the offline check (ROADMAP P5.30).

use std::path::Path;

use thoron_common::pyjson::{json, Value};

use crate::adblock_settings_link_check as sl;

fn good() -> Value {
    json!({"shown": true, "text": "Thoron adblock", "href": "chrome://adblock", "target": "_blank", "icon": true})
}

fn with(changes: Value) -> Value {
    let mut out = good();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

#[test]
fn test_shown() {
    assert_eq!(sl::shown_problems(&good()).unwrap(), Vec::<String>::new());
    assert!(!sl::shown_problems(&Value::Null).unwrap().is_empty());
    assert!(!sl::shown_problems(&with(json!({"shown": false}))).unwrap().is_empty());
    assert!(!sl::shown_problems(&with(json!({"text": "Ads"}))).unwrap().is_empty());
    assert!(!sl::shown_problems(&with(json!({"target": null}))).unwrap().is_empty());
    assert!(!sl::shown_problems(&with(json!({"icon": false}))).unwrap().is_empty());
}

#[test]
fn test_opens() {
    assert_eq!(
        sl::opens_problems(&[json!("chrome://settings/"), json!("chrome://adblock/")]).unwrap(),
        Vec::<String>::new()
    );
    assert!(!sl::opens_problems(&[json!("chrome://settings/")]).unwrap().is_empty());
}

#[test]
fn test_hidden() {
    assert_eq!(sl::hidden_problems(&Value::Null).unwrap(), Vec::<String>::new());
    assert_eq!(
        sl::hidden_problems(&with(json!({"shown": false}))).unwrap(),
        Vec::<String>::new()
    );
    assert!(!sl::hidden_problems(&good()).unwrap().is_empty());
}

#[test]
fn test_the_entry_s_middle_is_found_for_the_click() {
    assert!(sl::FIND.contains("getBoundingClientRect"));
    assert!(!sl::FIND.contains("link.click()"));
}

#[test]
fn the_texts_are_pythons() {
    assert_eq!(
        sl::shown_problems(&with(json!({"text": "Ads", "target": null}))).unwrap(),
        [
            "shown: the entry reads 'Ads', not 'Thoron adblock'",
            "shown: the entry leads to 'chrome://adblock' (None), not chrome://adblock in a new tab"
        ]
    );
    assert_eq!(
        sl::opens_problems(&[json!("chrome://settings/")]).unwrap(),
        ["opens: no chrome://adblock tab after the click (['chrome://settings/'])"]
    );
    let args = sl::launch_command(Path::new("b"), Path::new("p"), false);
    assert!(args.contains(&"--disable-features=ThoronNativeAdblock".to_string()));
    assert!(args.contains(&"--window-size=1400,900".to_string()));
}

/// A tab's address that is no text ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_an_address_of_another_type_ends_as_python_ended() {
    let line = |urls: &[Value]| sl::opens_problems(urls).map_err(|e| e.line());
    assert_eq!(
        line(&[json!(5)]),
        Err("AttributeError: 'int' object has no attribute 'startswith'".into())
    );
    // `any` stops at the first that does
    assert_eq!(line(&[json!("chrome://adblock/"), json!(5)]), Ok(vec![]));
    assert_eq!(
        line(&[json!(null), json!("chrome://adblock/")]),
        Err("AttributeError: 'NoneType' object has no attribute 'startswith'".into())
    );
}
