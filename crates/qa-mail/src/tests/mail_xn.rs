// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-xn-check`: Thoron M-Notifier reads X-notifier's file of accounts (ROADMAP P5.80).

use thoron_common::pyjson::{json, Value};
use thoron_qa::py;
use thoron_qa_checks::xn_file;

use crate::mail_xn_check::*;

const SAID: &str = "Read from X-notifier. Google accounts: 3; as mailboxes by app password: 1; left out (not mail): 2";

fn bare() -> String {
    format!("{BARE_USER}@{GMAIL}")
}

fn listed(counted: &[&str], password: bool, alias: &str) -> Vec<Value> {
    let bare = bare();
    vec![
        json!({"email": LISTED, "alias": alias, "counted": counted.contains(&LISTED), "password": password}),
        json!({"email": bare, "alias": "", "counted": counted.contains(&bare.as_str()), "password": password}),
        json!({"email": BOX, "alias": "", "counted": counted.contains(&BOX), "password": password}),
    ]
}

fn default_listed() -> Vec<Value> {
    listed(&[], true, LISTED_NAME)
}

fn state(wanted: Option<Vec<Value>>, boxes: &[(&str, &str)], google: usize) -> Value {
    let mut accounts: Vec<Value> = (0..google)
        .map(|i| json!({"email": format!("user{i}@example.com"), "imap": false}))
        .collect();
    accounts.extend(
        boxes
            .iter()
            .map(|(email, problem)| json!({"email": email, "imap": true, "problem": problem})),
    );
    json!({"wanted": wanted.unwrap_or_else(default_listed), "accounts": accounts})
}

fn plain_state() -> Value {
    state(None, &[(BOX, "")], 0)
}

#[test]
fn test_the_file_is_made_up_and_opens() {
    let got = xn_file::read(&the_file(), PASSPHRASE).unwrap().unwrap();
    let want: Vec<(String, String, String)> = ACCOUNTS
        .iter()
        .map(|(k, u, p)| (k.to_string(), u.to_string(), p.to_string()))
        .collect();
    assert_eq!(got.accounts, want);
    assert_eq!(ACCOUNTS.iter().filter(|a| a.0 == "gmail").count(), 3);
    for (_, user, _) in ACCOUNTS {
        assert!(!user.contains('@') || user.ends_with("@example.com"));
    }
    assert_eq!(xn_file::read(&the_file(), "not the passphrase").unwrap(), None);
    assert_eq!(APP_PASSWORD.replace(' ', "").len(), 16);
}

#[test]
fn test_wrong() {
    let said = "The passphrase does not open this file of X-notifier.";
    assert!(wrong_problems(&json!(said), &json!({"wanted": []})).unwrap().is_empty());
    assert_eq!(
        wrong_problems(&json!(""), &json!({"wanted": []})).unwrap(),
        ["wrong: with a wrong passphrase the page says ''"]
    );
    assert_eq!(
        wrong_problems(&json!(said), &plain_state()).unwrap(),
        [
            "wrong: accounts were taken all the same: ['alice@example.com', 'carol@example.com', 'BARE']"
                .replace("BARE", &bare())
        ]
    );
}

#[test]
fn test_read() {
    assert!(read_problems(&json!(SAID), &plain_state()).unwrap().is_empty());
    assert_eq!(
        read_problems(&json!(SAID.replace(": 3;", ": 2;")), &plain_state())
            .unwrap()
            .len(),
        1
    );
    let first = default_listed()[..1].to_vec();
    assert_eq!(
        read_problems(&json!(SAID), &state(Some(first), &[(BOX, "")], 0))
            .unwrap()
            .len(),
        1
    );
    let nameless = listed(&[], true, "");
    assert_eq!(
        read_problems(&json!(SAID), &state(Some(nameless), &[(BOX, "")], 0))
            .unwrap()
            .len(),
        1
    );
    let without = listed(&[], false, LISTED_NAME);
    assert_eq!(
        read_problems(&json!(SAID), &state(Some(without), &[(BOX, "")], 0))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        read_problems(&json!(SAID), &state(None, &[], 0)).unwrap(),
        ["read: the mailboxes are [], not ['carol@example.com']"]
    );
    assert_eq!(
        read_problems(&json!(SAID), &state(None, &[(BOX, "sign-in")], 0)).unwrap(),
        ["read: the mailbox by app password was not read: 'sign-in'"]
    );
}

#[test]
fn test_secret() {
    assert!(secret_problems("{}", &thoron_qa::py::compact(&plain_state())).is_empty());
    assert_eq!(secret_problems(&format!("x {}", PASSWORDS[0]), "{}").len(), 1);
    assert_eq!(secret_problems("{}", "abcdefghijklmnop").len(), 1);
}

#[test]
fn test_counted() {
    let counted = |list: &[&str]| state(Some(listed(list, true, LISTED_NAME)), &[(BOX, "")], 0);
    assert!(counted_problems(&counted(&[LISTED, BOX])).unwrap().is_empty());
    assert_eq!(counted_problems(&plain_state()).unwrap().len(), 2);
    assert_eq!(counted_problems(&counted(&[LISTED])).unwrap().len(), 1);
    let bare = bare();
    assert_eq!(
        counted_problems(&counted(&[LISTED, BOX, &bare])).unwrap(),
        [format!(
            "counted: {bare} is not signed in anywhere and is shown as counted"
        )]
    );
}

#[test]
fn test_many() {
    assert!(many_problems(&state(None, &[(BOX, "")], MANY)).unwrap().is_empty());
    assert_eq!(
        many_problems(&state(None, &[(BOX, "")], 10)).unwrap(),
        ["many: 10 of 12 Google accounts were found"]
    );
    const { assert!(MANY > 10) };
}

#[test]
fn test_sign_in() {
    let texts = |list: &[&str]| list.iter().map(|s| json!(s)).collect::<Vec<_>>();
    let before = texts(&["chrome://mail-notifier.top-chrome/#manage"]);
    let page = "https://accounts.google.com/AddSession?service=mail&continue=x&Email=alice%40example.com";
    let with = |more: &str| {
        let mut out = before.clone();
        out.push(json!(more));
        out
    };
    assert!(signin_problems(&before, &before, &with(page)).unwrap().is_empty());
    assert_eq!(
        signin_problems(&before, &before, &before).unwrap(),
        ["sign-in: Google's page with the address was not opened: []"]
    );
    assert_eq!(
        signin_problems(&before, &with("https://accounts.google.com/x"), &with(page))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        signin_problems(&before, &before, &with(&page.replace("alice", "eve")))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_kept() {
    assert!(kept_problems(&plain_state()).unwrap().is_empty());
    let without = state(Some(listed(&[], false, LISTED_NAME)), &[(BOX, "")], 0);
    assert_eq!(
        kept_problems(&without).unwrap(),
        [
            "kept: after a restart the list is [('alice@example.com', False), ('BARE', False), \
          ('carol@example.com', False)]"
                .replace("BARE", &bare())
        ]
    );
    assert_eq!(
        kept_problems(&state(Some(Vec::new()), &[(BOX, "")], 0)).unwrap().len(),
        1
    );
}

#[test]
fn test_backup() {
    let bare = json!(thoron_qa::py::compact(
        &json!({"google": [{"email": LISTED, "alias": "Work"}]})
    ));
    let plain = json!(thoron_qa::py::compact(
        &json!({"google": [{"email": LISTED, "alias": "Work", "password": PASSWORDS[0]}]})
    ));
    let sealed = json!("c2VhbGVk");
    // the first one removed
    let gone = state(Some(default_listed()[1..].to_vec()), &[(BOX, "")], 0);
    let ok = json!({"error": "", "accounts": 1});
    let no_error = json!({"error": ""});
    assert!(backup_problems(&bare, &plain, &sealed, &gone, &ok, &plain_state())
        .unwrap()
        .is_empty());
    assert_eq!(
        backup_problems(&plain, &plain, &sealed, &gone, &no_error, &plain_state())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        backup_problems(&bare, &bare, &sealed, &gone, &no_error, &plain_state())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        backup_problems(&bare, &plain, &plain, &gone, &no_error, &plain_state())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        backup_problems(&bare, &plain, &sealed, &plain_state(), &no_error, &plain_state())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        backup_problems(&bare, &plain, &sealed, &gone, &json!({"error": "bad"}), &plain_state()).unwrap(),
        ["backup: reading the backup said 'bad'"]
    );
    assert_eq!(
        backup_problems(&bare, &plain, &sealed, &gone, &no_error, &gone)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        backup_problems(&json!("no"), &plain, &sealed, &gone, &no_error, &plain_state()).unwrap(),
        ["backup: a backup is not JSON with the list of Google accounts"]
    );
}

/// An address that is a list makes the backup no list of accounts, as Python 3.12 said (its words recorded).
#[test]
fn test_a_backup_whose_address_is_a_list_is_not_the_list() {
    let b = json!(py::dumps(&json!({"google": [{"email": ["x"]}]})));
    assert_eq!(
        backup_problems(&b, &b, &json!(""), &json!("[]"), &json!(""), &json!("[]")).unwrap(),
        vec!["backup: a backup is not JSON with the list of Google accounts".to_string()]
    );
}

/// What the page said, its state and its open pages of another shape end the check as Python 3.12 ended it
/// (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map(|_| ()).map_err(|e| e.line());
    let no = |t: &str, m: &str| Err(format!("AttributeError: '{t}' object has no attribute '{m}'"));
    assert_eq!(line(wrong_problems(&json!(null), &json!({}))), no("NoneType", "lower"));
    assert_eq!(
        line(wrong_problems(&json!("passphrase"), &json!([1]))),
        no("list", "get")
    );
    assert_eq!(
        line(read_problems(&json!(5), &json!({}))),
        Err("TypeError: expected string or bytes-like object, got 'int'".into())
    );
    let wanted_of = |w: Value| wanted(&json!({"wanted": w})).map(|_| ()).map_err(|e| e.line());
    assert_eq!(
        wanted_of(json!([{"email": ["x"]}])),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(
        wanted_of(json!(["x"])),
        Err("TypeError: string indices must be integers, not 'str'".into())
    );
    assert_eq!(
        wanted_of(json!(5)),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        line(read_problems(&json!("3 1 2"), &json!({"accounts": ["x"]}))),
        no("str", "get")
    );
    assert_eq!(
        line(many_problems(&json!({"accounts": [{"imap": true}, 5]}))),
        no("int", "get")
    );
    let a = [json!("a")];
    assert_eq!(
        line(signin_problems(&a, &a, &[json!("a"), json!(5)])),
        no("int", "startswith")
    );
    assert_eq!(
        line(signin_problems(
            &a,
            &a,
            &[json!("a"), json!(["https://accounts.google.com/AddSession"])]
        )),
        no("list", "startswith")
    );
}
