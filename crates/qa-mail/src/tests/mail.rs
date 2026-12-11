// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-check` and `mail-imap-check`: the checks' verdicts (the feeds made up, the
//! mail server and the date as IMAP writes it are tested with thoron-qa).

use thoron_common::pyjson::{json, Map, Value};

use super::with;
use crate::mail_check as mc;
use crate::mail_imap_check as mi;

fn account(email: &str, unread: i64, latest: Value, new: i64, watched: bool) -> Value {
    json!({"email": email, "unread": unread, "latest": latest, "new": new, "watched": watched})
}

fn good() -> Value {
    json!({"accounts": [account("alice@example.com", 3, json!([{"from": "Sender 1", "link": "https://mail.google.com/x"},
                                                              {"from": "Sender 2", "link": "https://mail.google.com/y"}]),
                                0, true),
                        account("bob@example.com", 0, json!([]), 0, true)],
           "total": 3, "totalNew": 0, "problem": "", "choices": mc::DEFAULT_CHOICES.clone(), "notify": false})
}

#[test]
fn test_accounts() {
    let good = good();
    assert!(mc::accounts_problems(&good).unwrap().is_empty());
    let one = with(&good, &[("accounts", json!([good["accounts"][0].clone()]))]);
    assert!(mc::accounts_problems(&one).unwrap()[0].contains("found"));
    assert!(!mc::accounts_problems(&with(&good, &[("total", json!(5))]))
        .unwrap()
        .is_empty());
    assert!(mc::accounts_problems(&with(&good, &[("totalNew", json!(2))])).unwrap()[0].contains("first look"));
    let both = with(&good, &[("choices", mc::choices_with(&[("place", "both")]))]);
    assert!(mc::accounts_problems(&both).unwrap()[0].contains("settings"));
}

#[test]
fn test_new() {
    let mut state = json!({"accounts": [account("alice@example.com", 4, json!([{"isNew": true}, {}, {}]), 1, true)],
                           "totalNew": 1});
    assert!(mc::new_problems(&state).unwrap().is_empty());
    assert!(!mc::new_problems(&good()).unwrap().is_empty());
    assert!(!mc::new_problems(&with(&state, &[("totalNew", json!(0))]))
        .unwrap()
        .is_empty());
    state["accounts"][0]["latest"][1]["isNew"] = json!(true);
    assert!(!mc::new_problems(&state).unwrap().is_empty());
}

#[test]
fn test_notices_are_off_until_asked_for() {
    assert!(mc::accounts_problems(&with(&good(), &[("notify", json!(true))])).unwrap()[0].contains("notices"));
}

#[test]
fn test_alerts() {
    let first = json!({"sounds": 1, "notices": 0});
    let (quiet, loud) = (json!({"sounds": 1, "notices": 0}), json!({"sounds": 1, "notices": 1}));
    assert!(mc::alerts_problems(&first, &quiet, &loud).unwrap().is_empty());
    assert!(!mc::alerts_problems(&json!({"sounds": 0, "notices": 1}), &quiet, &loud)
        .unwrap()
        .is_empty());
    assert!(
        !mc::alerts_problems(&first, &quiet, &json!({"sounds": 2, "notices": 1}))
            .unwrap()
            .is_empty()
    );
    assert!(
        !mc::alerts_problems(&first, &quiet, &json!({"sounds": 1, "notices": 0}))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_which() {
    let state =
        |unread: i64, latest: Value| json!({"accounts": [account("alice@example.com", unread, latest, 0, true)]});
    let spam = json!([{"subject": "Winner", "spam": true}, {"subject": "Prize", "spam": true}, {"subject": "Hello"}]);
    assert!(mc::which_problems(
        &state(1, json!([])),
        &state(7, spam.clone()),
        &state(5, json!([])),
        &state(5, json!([{"subject": "Hello"}]))
    )
    .unwrap()
    .is_empty());
    assert_eq!(
        mc::which_problems(
            &state(5, json!([])),
            &state(5, json!([])),
            &state(1, json!([])),
            &state(7, spam)
        )
        .unwrap()
        .len(),
        4
    );
}

#[test]
fn test_seen() {
    let seen = json!({"accounts": [account("alice@example.com", 4, json!([{}, {}, {}]), 0, true)], "totalNew": 0});
    assert!(mc::seen_problems(&seen).unwrap().is_empty());
    assert!(!mc::seen_problems(&with(&seen, &[("totalNew", json!(1))]))
        .unwrap()
        .is_empty());
    let three = json!({"accounts": [account("alice@example.com", 3, json!([]), 0, true)], "totalNew": 0});
    assert!(!mc::seen_problems(&three).unwrap().is_empty());
}

#[test]
fn test_settings() {
    let changed = json!({"choices": mc::choices_with(&[("place", "address"), ("count", "unread")])});
    let unwatched = json!({"accounts": [account("alice@example.com", 4, json!([]), 0, false)], "total": 0,
                           "totalNew": 0});
    let back = json!({"choices": mc::DEFAULT_CHOICES.clone(), "total": 4});
    assert!(mc::settings_problems(&changed, &changed, &unwatched, &back)
        .unwrap()
        .is_empty());
    let plain = json!({"choices": mc::DEFAULT_CHOICES.clone()});
    assert!(!mc::settings_problems(&plain, &changed, &unwatched, &back)
        .unwrap()
        .is_empty());
    let nowhere = json!({"choices": with(&changed["choices"], &[("place", json!("nowhere"))])});
    assert!(!mc::settings_problems(&changed, &nowhere, &unwatched, &back)
        .unwrap()
        .is_empty());
    assert!(
        !mc::settings_problems(&changed, &changed, &with(&unwatched, &[("total", json!(4))]), &back)
            .unwrap()
            .is_empty()
    );
    assert!(
        !mc::settings_problems(&changed, &changed, &unwatched, &with(&back, &[("total", json!(0))]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_links() {
    let mut state = json!({"accounts": [account("alice@example.com", 1, json!([{"subject": "Elsewhere", "link": ""}]),
                                                0, true)]});
    assert!(mc::links_problems(&state).unwrap().is_empty());
    state["accounts"][0]["latest"][0]["link"] = json!("https://ads.example.test/x");
    assert!(!mc::links_problems(&state).unwrap().is_empty());
}

#[test]
fn test_out_and_broken() {
    assert!(mc::out_problems(&json!({"accounts": [], "problem": "signed-out"}))
        .unwrap()
        .is_empty());
    assert!(!mc::out_problems(&good()).unwrap().is_empty());
    assert!(mc::broken_problems(&json!({"accounts": []}), &good())
        .unwrap()
        .is_empty());
    assert_eq!(mc::broken_problems(&good(), &json!({"accounts": []})).unwrap().len(), 2);
}

#[test]
fn test_the_messages_are_python_s() {
    let state = json!({"accounts": [account("alice@example.com", 2, json!([{"from": "x"}]), 1, true)], "total": 2,
                       "totalNew": 1, "choices": {"place": "both"}, "notify": null});
    assert_eq!(
        mc::accounts_problems(&state).unwrap(),
        [
            "accounts: found [('alice@example.com', 2, 1)], not [('alice@example.com', 3, 2), ('bob@example.com', 0, 0)]",
            "accounts: the total is 2, not 3",
            "accounts: the first message reads {'from': 'x'}",
            "accounts: mail there at the first look counts as new (1)",
            "accounts: the settings are {'place': 'both'}, not {'sound': 'on', 'count': 'new', 'open': 'reuse', \
             'messages': 'off', 'which': 'inbox', 'place': 'toolbar', 'toolbar-position': 'extensions', \
             'address-position': 'icons'}",
            "accounts: notices are None before anyone asked for them",
        ]
    );
    assert_eq!(
        mc::new_problems(
            &json!({"accounts": [account("alice@example.com", 4, json!([{"isNew": true}, {"isNew": 1}, {}]),
                                                       1, true)], "totalNew": 1})
        )
        .unwrap(),
        ["new: 1 new (1 in all), marked [True, True, False], not 1 and [True, False, False]"]
    );
    assert_eq!(
        mc::out_problems(&json!({"accounts": [{"email": "a"}], "problem": "offline"})).unwrap(),
        ["out: without a sign-in: 1 account(s), problem 'offline'"]
    );
    // an account without an address is the KeyError Python's check stops at
    assert!(matches!(
        mc::seen_problems(&json!({"accounts": [{"unread": 1}]})),
        Err(thoron_qa::error::Error::Key(_))
    ));
}

fn mailbox(unread: i64, new: i64, problem: &str, latest: Option<Value>) -> Value {
    json!({"imap": true, "email": mi::EMAIL, "unread": unread, "new": new, "problem": problem,
           "latest": latest.unwrap_or_else(|| json!([
               {"from": "Dana \u{2713}", "fromEmail": "dana@example.com", "subject": "Caf\u{e9} plans"},
               {"from": "Eli", "fromEmail": "eli@example.org", "subject": "Pr\u{e9}sentation"},
               {"from": "", "fromEmail": "frank@example.net", "subject": "Plain subject"}]))})
}

fn boxes(found: &[Value]) -> Value {
    json!({"accounts": found})
}

#[test]
fn test_refused() {
    assert!(mi::refused_problems(&json!("sign-in"), &boxes(&[])).unwrap().is_empty());
    assert!(!mi::refused_problems(&json!(""), &boxes(&[])).unwrap().is_empty());
    assert!(
        !mi::refused_problems(&json!("sign-in"), &boxes(&[mailbox(3, 0, "", None)]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_added() {
    let state = |found: Value| json!({"accounts": [found], "problem": ""});
    assert!(mi::added_problems(&json!(""), &state(mailbox(3, 0, "", None)))
        .unwrap()
        .is_empty());
    assert!(!mi::added_problems(&json!("offline"), &boxes(&[])).unwrap().is_empty());
    assert!(!mi::added_problems(&json!(""), &state(mailbox(2, 0, "", None)))
        .unwrap()
        .is_empty());
    assert!(
        !mi::added_problems(&json!(""), &state(mailbox(3, 0, "", Some(json!([])))))
            .unwrap()
            .is_empty()
    );
    assert!(!mi::added_problems(&json!(""), &state(mailbox(3, 3, "", None)))
        .unwrap()
        .is_empty());
    assert_eq!(
        mi::added_problems(
            &json!(""),
            &state(mailbox(3, 0, "", Some(json!([{"from": "Eli", "subject": "x"}]))))
        )
        .unwrap(),
        [
            "added: its messages read [('Eli', None, 'x')], not [('', 'frank@example.net', 'Plain subject'), \
          ('Dana \u{2713}', 'dana@example.com', 'Caf\u{e9} plans'), ('Eli', 'eli@example.org', 'Pr\u{e9}sentation')]"
        ]
    );
}

#[test]
fn test_secret() {
    assert!(mi::secret_problems("{}", "{}").is_empty());
    assert_eq!(mi::secret_problems(mi::PASSWORD, mi::PASSWORD).len(), 2);
}

#[test]
fn test_new_seen_restart() {
    let after = json!({"sounds": 1, "accounts": [mailbox(4, 1, "", None)]});
    assert!(mi::new_problems(&json!({"sounds": 0}), &after).unwrap().is_empty());
    let quiet = json!({"sounds": 0, "accounts": [mailbox(3, 0, "", None)]});
    assert_eq!(mi::new_problems(&json!({"sounds": 0}), &quiet).unwrap().len(), 2);
    assert!(mi::seen_problems(&boxes(&[mailbox(4, 0, "", None)]))
        .unwrap()
        .is_empty());
    assert!(!mi::seen_problems(&boxes(&[mailbox(4, 1, "", None)]))
        .unwrap()
        .is_empty());
    assert!(mi::restart_problems(&boxes(&[mailbox(4, 0, "", None)]))
        .unwrap()
        .is_empty());
    assert_eq!(
        mi::restart_problems(&boxes(&[])).unwrap(),
        ["restart: after a restart the mailbox is None"]
    );
    assert_eq!(
        mi::restart_problems(&boxes(&[mailbox(4, 0, "sign-in", None)])).unwrap(),
        ["restart: after a restart the mailbox is (4, 'sign-in')"]
    );
}

#[test]
fn test_backup() {
    let sealed = thoron_qa::py::compact(&json!({"sealed": true, "data": "AAAA"}));
    let bare = thoron_qa::py::compact(&json!({"sealed": false, "accounts": [{"email": mi::EMAIL}]}));
    let plain =
        thoron_qa::py::compact(&json!({"sealed": false, "accounts": [{"email": mi::EMAIL, "password": mi::PASSWORD}]}));
    let answers = json!({"removed": false, "wrong": "wrong", "none": "passphrase", "changed": "wrong", "bare": "",
                         "bare_boxes": 0, "right": "", "right_boxes": 1});
    let answers: Map = answers.as_object().unwrap().clone();
    let back = boxes(&[mailbox(4, 0, "", None)]);
    assert!(mi::backup_problems(&sealed, &bare, &plain, &answers, &back)
        .unwrap()
        .is_empty());
    assert!(!mi::backup_problems(&plain, &bare, &plain, &answers, &back)
        .unwrap()
        .is_empty());
    assert!(!mi::backup_problems(&sealed, &plain, &plain, &answers, &back)
        .unwrap()
        .is_empty());
    assert!(!mi::backup_problems(&sealed, &bare, &bare, &answers, &back)
        .unwrap()
        .is_empty());
    let mut wrong = answers.clone();
    wrong.insert("wrong".into(), json!(""));
    assert_eq!(
        mi::backup_problems(&sealed, &bare, &plain, &wrong, &back).unwrap(),
        ["backup: wrong is '', not 'wrong'"]
    );
    assert!(!mi::backup_problems(&sealed, &bare, &plain, &answers, &boxes(&[]))
        .unwrap()
        .is_empty());
    assert_eq!(
        mi::backup_problems("not json", &bare, &plain, &answers, &back).unwrap(),
        ["backup: an export is not JSON"]
    );
}

#[test]
fn test_a_sealed_backup_is_changed_at_its_end() {
    let sealed = json!(thoron_qa::py::compact(&json!({"sealed": true, "data": "QUJDREVGR0g="})));
    assert_eq!(
        mi::changed_backup(&sealed).unwrap(),
        "{\"sealed\": true, \"data\": \"QUJDREAAAAAA\"}"
    );
    let ends = json!(thoron_qa::py::compact(&json!({"data": "xxAAAAAA"})));
    assert_eq!(mi::changed_backup(&ends).unwrap(), "{\"data\": \"xxBBBBBB\"}");
}

#[test]
fn test_lists_compare_as_python_compares_them_at_any_depth() {
    use crate::common::lt;
    assert!(lt(&json!([1, [2, "a"]]), &json!([1, [2, "b"]])).unwrap());
    assert!(!lt(&json!([1, 2]), &json!([1, 2])).unwrap());
    assert!(lt(&json!([1]), &json!([1, 0])).unwrap());
    assert!(lt(&json!([[1], "x"]), &json!([[1], 2])).is_err());
    // as deep as pyjson reads, on the 1 MB stack of a Windows program's main thread
    let depth = thoron_common::json::MOST_DEPTH;
    let deep = |inner: &str| thoron_common::pyjson::loads(&("[".repeat(depth - 1) + inner + &"]".repeat(depth - 1)));
    let (a, b) = (deep("1").unwrap(), deep("2").unwrap());
    let less = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || lt(&a, &b).unwrap())
        .unwrap()
        .join()
        .unwrap();
    assert!(less);
}

/// What the menu never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_mail_check_answers_of_another_shape_end_as_python_ended() {
    use crate::mail_check as mc;
    use thoron_common::pyjson::json;
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(mc::accounts_problems(&json!([1]))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
    assert_eq!(
        line(mc::accounts_problems(&json!({"accounts": "ab"}))),
        err("TypeError: string indices must be integers, not 'str'")
    );
    assert_eq!(mc::accounts_problems(&json!({"accounts": {}})).unwrap().len(), 5);
    assert_eq!(
        mc::accounts_problems(&json!({"accounts": [], "totalNew": 1, "notify": false}))
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        line(mc::accounts_problems(
            &json!({"accounts": [{"email": "a", "unread": 1, "latest": [{"from": "Sender 1", "link": 5}]}]})
        )),
        err("AttributeError: 'int' object has no attribute 'startswith'")
    );
    assert_eq!(
        line(mc::alerts_problems(&json!({}), &json!({"notices": "x"}), &json!({}))),
        err("TypeError: unsupported operand type(s) for -: 'int' and 'str'")
    );
    assert_eq!(
        mc::alerts_problems(&json!({}), &json!({"sounds": 1}), &json!({"sounds": 2, "notices": "x"})).unwrap(),
        [
            "alerts: as it comes, new mail made None sound(s) and None notice(s), not 1 and 0",
            "alerts: with the notice on and the sound off, sounds went from 1 to 2 and notices from None to x"
        ]
    );
    assert_eq!(
        line(mc::new_problems(&json!({"accounts": "ab"}))),
        err("TypeError: string indices must be integers, not 'str'")
    );
    assert_eq!(
        line(mc::new_problems(&json!({"accounts": {"a": 1}}))),
        err("KeyError: 0")
    );
    assert_eq!(
        line(mc::seen_problems(&json!({"accounts": ["x"]}))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        line(mc::settings_problems(
            &json!({}),
            &json!({}),
            &json!({"accounts": "ab"}),
            &json!({})
        )),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    let everything =
        json!({"accounts": [{"email": "alice@example.com", "unread": 7, "latest": [{"spam": 1}, {"spam": 1}]}]});
    assert_eq!(
        line(mc::which_problems(&json!({}), &everything, &json!({}), &json!({}))),
        err("TypeError: '<' not supported between instances of 'NoneType' and 'NoneType'")
    );
    assert_eq!(
        line(mc::links_problems(&json!({"accounts": [{"latest": "ab"}]}))),
        err("AttributeError: 'str' object has no attribute 'get'")
    );
    assert_eq!(
        line(mc::out_problems(&json!({"accounts": 5}))),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        line(mc::broken_problems(&json!([]), &json!({}))),
        err("AttributeError: 'list' object has no attribute 'get'")
    );
}

/// A mail state the page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_an_imap_state_of_another_shape_ends_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    fn no_get<T>(t: &str) -> Result<T, String> {
        Err(format!("AttributeError: '{t}' object has no attribute 'get'"))
    }
    let sign_in = json!("sign-in");
    assert_eq!(line(mi::refused_problems(&sign_in, &json!([]))), no_get("list"));
    assert_eq!(
        line(mi::refused_problems(&sign_in, &json!({"accounts": 5}))),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        line(mi::refused_problems(&sign_in, &json!({"accounts": ["x"]}))),
        no_get("str")
    );
    assert_eq!(line(mi::seen_problems(&json!({"accounts": "ab"}))), no_get("str"));
    let with_latest = |latest: Value| json!({"accounts": [{"imap": true, "email": mi::EMAIL, "unread": 3, "problem": "", "latest": latest}]});
    assert_eq!(
        line(mi::added_problems(&json!(""), &with_latest(json!(5)))),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        line(mi::added_problems(&json!(""), &with_latest(json!(["m"])))),
        no_get("str")
    );
}

/// A sound count that is no number is Python 3.12's TypeError, naming both sides (its words recorded).
#[test]
fn test_a_sound_count_of_another_type_ends_as_python_ended() {
    assert_eq!(
        mi::new_problems(&json!({"sounds": null}), &json!({"sounds": 1})).map_err(|e| e.line()),
        Err("TypeError: unsupported operand type(s) for -: 'int' and 'NoneType'".to_string())
    );
}

/// Exports of another shape end the backup step as Python 3.12 ended it (its words recorded): `.get`, then
/// `.get("accounts", [{}])[0].get(...)`.
#[test]
fn test_exports_of_another_shape_end_as_python_ended() {
    let ok = r#"{"sealed": true}"#;
    let ended = |s: &str, b: &str, p: &str| {
        mi::backup_problems(s, b, p, &Map::new(), &json!({}))
            .map(|_| ())
            .map_err(|e| e.line())
    };
    assert_eq!(
        ended("[1]", ok, ok),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(ok, r#"{"accounts": "x"}"#, ok),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        ended(ok, r#"{"accounts": ""}"#, ok),
        Err("IndexError: string index out of range".into())
    );
    assert_eq!(ended(ok, r#"{"accounts": {}}"#, ok), Err("KeyError: 0".into()));
    assert_eq!(
        ended(ok, r#"{"accounts": [5]}"#, ok),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    let bare = format!(r#"{{"sealed": false, "accounts": [{{"email": "{}"}}]}}"#, mi::EMAIL);
    assert_eq!(
        ended(ok, &bare, r#"{"accounts": 5}"#),
        Err("TypeError: 'int' object is not subscriptable".into())
    );
}
