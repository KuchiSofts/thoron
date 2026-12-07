// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-manage-check`: the check's verdicts (ROADMAP P5.81); the browser itself is driven
//! only by the check.

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::mail_manage_check::{A, B};

use super::Temp;
use crate::mail_manage_check::*;

fn state(accounts: &[Value], wanted: &[Value]) -> Value {
    json!({"accounts": accounts, "wanted": wanted})
}

fn mailbox(email: &str, unread: i64, problem: &str, watched: bool, more: &[(&str, Value)]) -> Value {
    let mut out = json!({"email": email, "unread": unread, "problem": problem, "watched": watched, "imap": true});
    for (k, v) in more {
        out[*k] = v.clone();
    }
    out
}

fn plain(email: &str) -> Value {
    mailbox(email, 3, "", true, &[])
}

fn emails(list: &[&str]) -> Vec<Value> {
    list.iter().map(|e| json!(e)).collect()
}

#[test]
fn test_the_order_that_is_asked_for() {
    assert!(order_problems(
        &emails(&[B, A]),
        &emails(&[A, B]),
        &emails(&[B, A]),
        &emails(&[B, RENAMED])
    )
    .is_empty());
}

#[test]
fn test_an_order_that_did_not_change() {
    let found = order_problems(
        &emails(&[A, B]),
        &emails(&[A, B]),
        &emails(&[B, A]),
        &emails(&[RENAMED, B]),
    );
    assert_eq!(found.len(), 2);
    assert!(found[0].contains("after the set"));
    assert!(found[1].contains("after the restart"));
    assert_eq!(
        found[0],
        "order: after the set the list is ['carol@example.com', 'dave@example.org'], not ['dave@example.org', \
         'carol@example.com']"
    );
}

#[test]
fn test_a_wrong_password_is_refused_and_changes_nothing() {
    assert!(refused_problems(&json!("sign-in"), &state(&[plain(A)], &[])).is_empty());
    assert!(!refused_problems(&json!(""), &state(&[plain(A)], &[])).is_empty());
    assert!(!refused_problems(&json!("sign-in"), &state(&[mailbox(A, 3, "sign-in", true, &[])], &[])).is_empty());
}

#[test]
fn test_a_new_password() {
    let before = state(&[mailbox(A, 3, "sign-in", true, &[])], &[]);
    let after = state(&[plain(A)], &[]);
    assert!(password_problems(&before, &json!(""), &after, "no secret here").is_empty());
    assert!(!password_problems(&state(&[plain(A)], &[]), &json!(""), &after, "").is_empty());
    assert!(!password_problems(&before, &json!(""), &after, &format!("... {NEW_PASSWORD} ...")).is_empty());
    let told = state(&[mailbox(A, 3, "", true, &[("note", json!(NEW_PASSWORD))])], &[]);
    assert!(!password_problems(&before, &json!(""), &told, "").is_empty());
}

#[test]
fn test_a_new_address_takes_the_rest_along() {
    let renamed = |watched: bool, problem: &str| mailbox(RENAMED, 3, problem, watched, &[]);
    let good = state(&[plain(B), renamed(false, "")], &[]);
    assert!(renamed_problems(&json!(""), &good).is_empty());
    // watched again
    assert!(!renamed_problems(&json!(""), &state(&[plain(B), renamed(true, "")], &[])).is_empty());
    // place lost
    assert!(!renamed_problems(&json!(""), &state(&[renamed(false, ""), plain(B)], &[])).is_empty());
    assert!(!renamed_problems(&json!(""), &state(&[plain(B), renamed(false, "sign-in")], &[])).is_empty());
    assert!(!renamed_problems(&json!(""), &state(&[plain(B), plain(A), renamed(false, "")], &[])).is_empty());
}

#[test]
fn test_only_the_mail_page() {
    let good = state(
        &[mailbox(
            RENAMED,
            3,
            "",
            true,
            &[("server", json!({"webmail": WEBMAIL}))],
        )],
        &[],
    );
    assert!(webmail_problems(&json!(""), &good).unwrap().is_empty());
    assert!(!webmail_problems(&json!("sign-in"), &good).unwrap().is_empty());
    let other = state(
        &[mailbox(RENAMED, 3, "", true, &[("server", json!({"webmail": ""}))])],
        &[],
    );
    assert_eq!(
        webmail_problems(&json!(""), &other).unwrap(),
        ["webmail: the mail page is {'webmail': ''}"]
    );
}

fn answers() -> Map {
    json!({"imported": 2, "renamed": "", "taken": "exists", "app": ""})
        .as_object()
        .unwrap()
        .clone()
}

fn backup() -> String {
    thoron_qa::py::compact(&json!({"accounts": [{"email": erin_w(), "host": "imap.gmail.com"}]}))
}

fn wanted(erin: &[(&str, Value)]) -> Value {
    let mut first = json!({"email": erin_w(), "alias": "Erin W", "password": true});
    for (k, v) in erin {
        first[*k] = v.clone();
    }
    state(
        &[],
        &[first, json!({"email": fay(), "alias": "Fay", "password": false})],
    )
}

#[test]
fn test_an_edited_account_of_the_list() {
    assert!(list_problems(&answers(), &wanted(&[]), &backup()).unwrap().is_empty());
}

#[test]
fn test_what_is_wrong() {
    let mut taken = answers();
    taken.insert("taken".into(), json!(""));
    assert_eq!(
        list_problems(&taken, &wanted(&[]), &backup()).unwrap(),
        ["list: taken is '', not 'exists'"]
    );
    assert!(
        !list_problems(&answers(), &wanted(&[("password", json!(false))]), &backup())
            .unwrap()
            .is_empty()
    );
    assert!(
        !list_problems(&answers(), &wanted(&[("alias", json!("Erin"))]), &backup())
            .unwrap()
            .is_empty()
    );
    assert!(!list_problems(
        &answers(),
        &wanted(&[]),
        &thoron_qa::py::compact(&json!({"accounts": []}))
    )
    .unwrap()
    .is_empty());
    assert!(
        !list_problems(&answers(), &wanted(&[("note", json!(LIST_PASSWORD))]), &backup())
            .unwrap()
            .is_empty()
    );
}

fn text() -> String {
    thoron_qa::py::compact(
        &json!({"format": "thoron-m-notifier-backup", "accounts": [{"email": B}, {"email": RENAMED}],
           "settings": {"accountOrder": [B, RENAMED, erin_w_dotless()]}}),
    )
}

fn sealed() -> String {
    thoron_qa::py::compact(&json!({"format": "thoron-m-notifier-backup", "sealed": true, "data": "AAAA"}))
}

fn saved_answer() -> Value {
    json!({"error": "", "name": "saved.json"})
}

#[test]
fn test_a_whole_backup() {
    let said = "Saved, with the passwords sealed. File: saved.json. Mailboxes: 3; Google accounts: 2.";
    assert!(saved_problems(&saved_answer(), &text(), said, &sealed())
        .unwrap()
        .is_empty());
}

#[test]
fn test_an_empty_file_or_a_wrong_one() {
    assert_eq!(
        saved_problems(&saved_answer(), "", "saved.json", &sealed()).unwrap(),
        ["saved: the file is not a backup (0 bytes)"]
    );
    assert!(
        !saved_problems(&json!({"error": "write", "name": ""}), &text(), "saved.json", &sealed())
            .unwrap()
            .is_empty()
    );
    let mut reordered: Value = thoron_common::pyjson::loads(&text()).unwrap();
    reordered["settings"]["accountOrder"] = json!([RENAMED, B]);
    assert!(!saved_problems(
        &saved_answer(),
        &thoron_qa::py::compact(&reordered),
        "saved.json",
        &sealed()
    )
    .unwrap()
    .is_empty());
    assert!(!saved_problems(&saved_answer(), &text(), "", &sealed())
        .unwrap()
        .is_empty());
    // not sealed
    assert!(!saved_problems(&saved_answer(), &text(), "saved.json", &text())
        .unwrap()
        .is_empty());
}

#[test]
fn test_a_file_that_cannot_be_written() {
    let folder = Temp::new("manage-unwritable");
    let target = folder.path().join("no-such-folder").join("saved.json");
    assert!(
        unwritable_problems(&json!({"error": "write", "name": "saved.json"}), &target)
            .unwrap()
            .is_empty()
    );
    assert!(
        !unwritable_problems(&json!({"error": "", "name": "saved.json"}), &target)
            .unwrap()
            .is_empty()
    );
    std::fs::create_dir(target.parent().unwrap()).unwrap();
    std::fs::write(&target, "").unwrap();
    assert!(
        !unwritable_problems(&json!({"error": "write", "name": "saved.json"}), &target)
            .unwrap()
            .is_empty()
    );
}
