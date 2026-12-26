// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-portable-bind-check`: its verdicts and its changes of a profile; the browser
//! itself is driven only by the check.

use thoron_common::pyjson::{json, Value};
use thoron_qa::mail_imap_check::ImapServer;
use thoron_qa::mail_manage_check::{A, B, PASSWORD_A};

use crate::mail_portable_bind_check::*;

fn server(logins: &[(&str, bool)], connections: usize) -> ImapServer {
    let server = ImapServer::start(A, PASSWORD_A, "", None).unwrap();
    {
        let mut state = server.state();
        state.logins = logins.iter().map(|(user, ok)| (user.to_string(), *ok)).collect();
        state.connections = connections;
    }
    server
}

fn state(problem: &str, unread: i64) -> Value {
    json!({"accounts": [{"email": A, "imap": true, "problem": problem, "unread": unread,
                         "server": {"host": HOST, "port": 993, "user": A}}]})
}

#[test]
fn test_asked() {
    let asked = |state: &Value, email: &str, host: &str, logins: &[(&str, bool)], connections: usize| {
        asked_problems("s", state, email, host, &server(logins, connections).state()).unwrap()
    };
    let waits = state("unconfirmed", 0);
    assert!(asked(&waits, A, HOST, &[], 0).is_empty());
    // another mailbox signed in to is not this one's
    assert!(asked(&waits, A, HOST, &[(B, true)], 1).is_empty());
    let sent = asked(&state("", 3), A, HOST, &[(A, true)], 1);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(sent[1].contains("a saved password was sent for carol@example.com"));
    // left out of the list (a secret that did not open) proves nothing
    assert_eq!(asked(&json!({"accounts": []}), A, HOST, &[], 0).len(), 1);
    assert_eq!(asked(&waits, A, OTHER_HOST, &[], 0).len(), 1);
    assert_eq!(asked(&waits, A, HOST, &[], 1).len(), 1);
}

#[test]
fn test_read() {
    let read =
        |state: &Value, logins: &[(&str, bool)]| read_problems("s", state, A, &server(logins, 1).state()).unwrap();
    assert!(read(&state("", 3), &[(A, true)]).is_empty());
    assert_eq!(read(&state("unconfirmed", 0), &[]).len(), 2);
    assert_eq!(read(&state("", 3), &[(A, true), (A, false)]).len(), 1);
}

#[test]
fn test_a_profile_changed() {
    let mut prefs = json!({"thoron_mail": {"google_accounts": [{"email": "erin@example.com", "secret": "c2VjcmV0"}]}});
    plant(&mut prefs).unwrap();
    let entry = kept(&prefs, PLANTED);
    assert_eq!(form(entry), "old");
    assert_eq!(entry["secret"], json!("c2VjcmV0"));
    assert_eq!(entry["host"], json!(PLANTED_HOST));
    change_host(&mut prefs, PLANTED, OTHER_HOST).unwrap();
    assert_eq!(kept(&prefs, PLANTED)["host"], json!(OTHER_HOST));
    assert!(change_host(&mut prefs, A, OTHER_HOST).is_err());
    assert_eq!(form(kept(&prefs, A)), "none");
    assert_eq!(form(&json!({"bound_secret": "x"})), "bound");
    assert!(plant(&mut json!({"thoron_mail": {"google_accounts": [{"email": "e@example.com"}]}})).is_err());
}

#[test]
fn test_backups() {
    let told = |error: &str| json!({"autoBackup": {"on": true, "error": error}});
    let (old, new) = (
        vec!["a.thoron".to_string()],
        vec!["b.thoron".to_string(), "a.thoron".to_string()],
    );
    assert!(written_problems("s", &json!(""), &old, &new, &told("")).is_empty());
    assert_eq!(
        written_problems("s", &json!("retype"), &old, &old, &told("retype")).len(),
        3
    );
    assert!(retype_problems("s", &json!("retype"), &old, &old, &told("retype")).is_empty());
    assert_eq!(retype_problems("s", &json!(""), &old, &new, &told("")).len(), 3);
}
