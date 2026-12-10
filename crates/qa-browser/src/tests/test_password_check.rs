// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser password-check`: the parts of the check that do not need a browser.

use thoron_common::pyjson::json;

use crate::password_check as pc;

fn row(origin: &str, user: &str, value: Vec<u8>) -> (Option<String>, Option<String>, Vec<u8>) {
    (Some(origin.into()), Some(user.into()), value)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn test_listed() {
    let entries = [json!({"user": "a", "where": "[]"}), json!({"user": "b", "where": "[]"})];
    assert_eq!(
        pc::listed_problems("kept", Some(&entries), &["a", "b"]),
        Vec::<String>::new()
    );
    assert!(pc::listed_problems("kept", Some(&entries), &["a", "c"])[0].contains("c is not in"));
    assert!(pc::listed_problems("kept", None, &["a"])[0].contains("could not be read"));
}

#[test]
fn test_stored_encrypted_and_never_in_plain_text() {
    let secret = "made-up-secret-1";
    let good = [row(
        "http://127.0.0.1:1/login",
        "a",
        [b"v10".as_slice(), &b"\x8a\x13".repeat(12)].concat(),
    )];
    assert_eq!(pc::stored_problems(&good, &[("a", secret)]), Vec::<String>::new());
    let v20 = [row("u", "a", [b"v20".as_slice(), &[0u8; 30]].concat())];
    assert_eq!(pc::stored_problems(&v20, &[("a", secret)]), Vec::<String>::new());
    let plain = [row("u", "a", [b"v10".as_slice(), secret.as_bytes()].concat())];
    assert!(pc::stored_problems(&plain, &[("a", secret)])
        .join(" ")
        .contains("plain text"));
    let wide = [row("u", "a", utf16(secret))];
    let found = pc::stored_problems(&wide, &[("a", secret)]).join(" ");
    assert!(found.contains("plain text"));
    assert!(found.contains("not stored the way"));
    assert!(pc::stored_problems(&good, &[("a", secret), ("b", "x")])[0].contains("no row for b"));
}

#[test]
fn test_filled() {
    assert_eq!(
        pc::filled_problems(Some(&json!({"user": true, "pass": true}))).unwrap(),
        Vec::<String>::new()
    );
    assert!(!pc::filled_problems(Some(&json!({"user": true, "pass": false})))
        .unwrap()
        .is_empty());
    assert!(!pc::filled_problems(None).unwrap().is_empty());
}

#[test]
fn test_the_page_and_the_names_are_made_up() {
    assert!(pc::MANUAL_URL.starts_with("https://login.example.com"));
    let page = pc::LOGIN_PAGE;
    assert!(page.windows(15).any(|w| w == b"type=\"password\""));
    assert!(!page.windows(4).any(|w| w == b"http")); // the form posts to the local page only
}

/// A sign-in page answer of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_an_answer_of_another_shape_ends_as_python_ended() {
    assert_eq!(
        pc::filled_problems(Some(&json!([1]))).map_err(|e| e.line()),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    // a falsy answer is never asked for its fields
    assert_eq!(
        pc::filled_problems(Some(&json!([]))).unwrap(),
        ["filled: the sign-in page could not be read"]
    );
}
