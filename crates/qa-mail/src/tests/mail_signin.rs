// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-signin-check`: Thoron M-Notifier asks Gmail only with a Google sign-in (ROADMAP
//! S.15).

use thoron_common::base64;
use thoron_common::pyjson::json;

use crate::mail_signin_check::*;

fn raw(text: &str) -> Vec<u8> {
    base64::decode_text(text, true).unwrap()
}

#[test]
fn test_one_account() {
    // field 1 (an account) of 23 bytes: field 3 the address (13 bytes), field 10 the id (6 bytes)
    let mut want = b"\x0a\x17\x1a\x0d".to_vec();
    want.extend_from_slice(b"a@example.com");
    want.extend_from_slice(b"\x52\x06100000");
    assert_eq!(raw(&listed_accounts(&["a@example.com"])), want);
}

#[test]
fn test_several_and_none() {
    let both = raw(&listed_accounts(&["a@example.com", "b@example.org"]));
    assert_eq!(both.windows(9).filter(|w| w == b"@example.").count(), 2);
    assert!(both.windows(6).any(|w| w == b"100001"));
    assert_eq!(listed_accounts(&[]), "");
}

#[test]
fn test_a_long_field() {
    let long = format!("{}@example.com", "x".repeat(200));
    let bytes = raw(&listed_accounts(&[&long]));
    // lengths above 127 take two bytes
    let n = long.len() + 11;
    assert_eq!(bytes[..3], [0x0a, (n & 0x7f) as u8 | 0x80, (n >> 7) as u8]);
}

#[test]
fn test_into_the_preferences() {
    let before = json!({"gaia_cookie": {"other": 1}, "profile": {"name": "x"}});
    let after = with_list(&before, &["a@example.com"]).unwrap();
    assert_eq!(after["gaia_cookie"]["other"], json!(1));
    assert_eq!(
        after["gaia_cookie"]["last_list_accounts_binary_data"],
        json!(listed_accounts(&["a@example.com"]))
    );
    assert_eq!(after["profile"], json!({"name": "x"}));
    assert!(before["gaia_cookie"].get("last_list_accounts_binary_data").is_none());
    assert!(with_list(&json!({}), &["a@example.com"])
        .unwrap()
        .get("gaia_cookie")
        .is_some());
    // the keys keep their places, as a Python dict keeps them
    let keys: Vec<&thoron_common::pyjson::Text> = after.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["gaia_cookie", "profile"]);
}

#[test]
fn test_quiet() {
    assert!(quiet_problems(&json!({"problem": "signed-out", "accounts": []}))
        .unwrap()
        .is_empty());
    assert_eq!(
        quiet_problems(&json!({"problem": "offline", "accounts": []})).unwrap(),
        ["quiet: without a Google sign-in the look ended as 'offline' with 0 account(s): Gmail was asked"]
    );
    assert_eq!(
        quiet_problems(&json!({"problem": "", "accounts": [{"email": "a@example.com"}]}))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_asked() {
    assert!(asked_problems(&json!({"problem": "offline"})).unwrap().is_empty());
    assert_eq!(asked_problems(&json!({"problem": "signed-out"})).unwrap().len(), 1);
    assert_eq!(
        asked_problems(&json!({})).unwrap(),
        [
            "asked: with a Google account in the browser's list the look ended as None, not 'offline': Gmail was not \
          asked"
        ]
    );
}

#[test]
fn test_the_stand_ins_are_made_up() {
    assert!(ACCOUNT.ends_with("@example.com"));
    assert_eq!(set_cookie()["value"], json!("stand-in"));
}

/// What the menu never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_state_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(quiet_problems(&json!([]))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        line(quiet_problems(&json!({"problem": "signed-out", "accounts": 5}))),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        quiet_problems(&json!({"accounts": "ab"})).unwrap(),
        ["quiet: without a Google sign-in the look ended as None with 2 account(s): Gmail was asked"]
    );
    assert_eq!(
        line(asked_problems(&json!("x"))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
}
