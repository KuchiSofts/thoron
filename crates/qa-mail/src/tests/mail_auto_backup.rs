// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-auto-backup-check`: the check's verdicts (ROADMAP P5.77); the browser itself is
//! driven only by the check.

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::mail_manage_check::{A, B, PASSWORD_A};
use thoron_qa::py;

use super::Temp;
use crate::mail_auto_backup_check::*;

const FIRST: &str = "thoron-m-notifier-auto-2026-11-19-101500.json";
const SECOND: &str = "thoron-m-notifier-auto-2026-11-19-101503.json";
const THIRD: &str = "thoron-m-notifier-auto-2026-11-19-101506.thoron";

fn backup(order: [&str; 2], passwords: bool, sealed: bool) -> String {
    let boxes: Vec<Value> = [A, B]
        .iter()
        .map(|e| {
            let mut b = json!({"email": e, "host": "imap.example.com"});
            if passwords {
                b["password"] = json!("x");
            }
            b
        })
        .collect();
    thoron_qa::py::compact(
        &json!({"format": "thoron-m-notifier-backup", "version": 1, "sealed": sealed, "accounts": boxes,
           "settings": {"accountOrder": order}}),
    )
}

fn plain() -> String {
    backup([A, B], false, false)
}

fn told(name: &str, more: &[(&str, Value)]) -> Value {
    let mut auto = json!({"on": true, "name": name, "error": "", "last": 1.0});
    for (k, v) in more {
        auto[*k] = v.clone();
    }
    json!({"autoBackup": auto})
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn test_only_its_own_names() {
    let folder = Temp::new("auto-names");
    let root = folder.path();
    for name in [FIRST, THIRD]
        .into_iter()
        .chain(OTHERS)
        .chain(["thoron-m-notifier-auto-2026-11-19-1015.json"])
    {
        std::fs::write(root.join(name), "x").unwrap();
    }
    assert_eq!(own_files(root), [THIRD, FIRST]);
}

#[test]
fn test_a_folder_that_is_not_there() {
    assert!(own_files(&std::env::temp_dir().join("no-such-folder-of-the-check")).is_empty());
}

#[test]
fn test_a_backup_without_passwords() {
    assert!(plain_problems(FIRST, &plain(), &told(FIRST, &[])).unwrap().is_empty());
}

#[test]
fn test_no_file_came() {
    assert_eq!(
        plain_problems("", "", &told(FIRST, &[])).unwrap(),
        ["plain: no backup came into the folder by itself ('')"]
    );
}

#[test]
fn test_a_password_in_a_plain_file() {
    assert!(!plain_problems(FIRST, &backup([A, B], true, false), &told(FIRST, &[]))
        .unwrap()
        .is_empty());
    assert!(!plain_problems(FIRST, &(plain() + PASSWORD_A), &told(FIRST, &[]))
        .unwrap()
        .is_empty());
}

#[test]
fn test_the_page_is_told_another_file() {
    assert!(!plain_problems(FIRST, &plain(), &told(SECOND, &[])).unwrap().is_empty());
    assert!(
        !plain_problems(FIRST, &plain(), &told(FIRST, &[("error", json!("write"))]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_one_new_file_with_the_new_order() {
    assert!(changed_problems(
        &names(&[FIRST]),
        &names(&[SECOND, FIRST]),
        &backup([B, A], false, false)
    )
    .unwrap()
    .is_empty());
}

#[test]
fn test_no_new_file_or_the_old_order() {
    assert!(
        !changed_problems(&names(&[FIRST]), &names(&[FIRST]), &backup([B, A], false, false))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        changed_problems(&names(&[FIRST]), &names(&[SECOND, FIRST]), &plain()).unwrap(),
        ["changed: the new file's order is ['carol@example.com', 'dave@example.org']"]
    );
}

fn good() -> Map {
    json!({"short": "short", "kept": "", "opened": "", "wrong": "wrong"})
        .as_object()
        .unwrap()
        .clone()
}

fn sealed_text() -> String {
    thoron_qa::py::compact(&json!({"format": "thoron-m-notifier-backup", "sealed": true, "data": "c2VhbGVk"}))
}

#[test]
fn test_a_sealed_file() {
    assert!(sealed_problems(&good(), THIRD, &sealed_text(), "{}", "{}")
        .unwrap()
        .is_empty());
}

#[test]
fn test_what_a_sealed_file_must_not_show() {
    assert!(!sealed_problems(&good(), THIRD, &(sealed_text() + A), "{}", "{}")
        .unwrap()
        .is_empty());
    assert!(!sealed_problems(&good(), THIRD, &sealed_text(), PASSPHRASE, "{}")
        .unwrap()
        .is_empty());
    assert!(!sealed_problems(&good(), THIRD, &sealed_text(), "{}", PASSPHRASE)
        .unwrap()
        .is_empty());
    assert!(!sealed_problems(&good(), FIRST, &plain(), "{}", "{}")
        .unwrap()
        .is_empty());
}

#[test]
fn test_a_wrong_passphrase_that_opens_it() {
    let mut answers = good();
    answers.insert("wrong".into(), json!(""));
    assert_eq!(
        sealed_problems(&answers, THIRD, &sealed_text(), "{}", "{}").unwrap(),
        ["sealed: wrong was answered '', not 'wrong'"]
    );
}

#[test]
fn test_kept() {
    let others: Vec<(&str, bool)> = OTHERS.iter().map(|n| (*n, true)).collect();
    assert!(kept_problems(&names(&[THIRD, SECOND, FIRST]), &others).is_empty());
    assert!(!kept_problems(&names(&[THIRD, SECOND]), &others).is_empty());
    let touched: Vec<(&str, bool)> = OTHERS.iter().map(|n| (*n, *n != "notes.txt")).collect();
    assert_eq!(
        kept_problems(&names(&[THIRD, SECOND, FIRST]), &touched),
        ["kept: the person's file notes.txt was touched"]
    );
}

#[test]
fn test_restart() {
    assert!(restart_problems(
        &names(&[SECOND, FIRST]),
        &names(&[SECOND, FIRST]),
        &names(&[THIRD, FIRST])
    )
    .is_empty());
    assert!(!restart_problems(
        &names(&[SECOND, FIRST]),
        &names(&[THIRD, SECOND, FIRST]),
        &names(&[THIRD, FIRST])
    )
    .is_empty());
    assert!(!restart_problems(&names(&[SECOND, FIRST]), &names(&[SECOND, FIRST]), &names(&[FIRST])).is_empty());
}

#[test]
fn test_gone() {
    let state = json!({"autoBackup": {"error": "folder", "name": FIRST}});
    assert!(
        gone_problems(&state, "The folder is not there any more", &json!("folder"))
            .unwrap()
            .is_empty()
    );
    assert!(
        !gone_problems(&json!({"autoBackup": {"error": ""}}), "x", &json!("folder"))
            .unwrap()
            .is_empty()
    );
    assert!(!gone_problems(&state, "", &json!("folder")).unwrap().is_empty());
    assert!(!gone_problems(&state, "x", &json!("")).unwrap().is_empty());
}

#[test]
fn test_now() {
    assert!(
        now_problems("", &names(&[SECOND, FIRST]), &names(&[THIRD, SECOND, FIRST]), "Saved.")
            .unwrap()
            .is_empty()
    );
    let newer = "thoron-m-notifier-auto-2026-11-19-101509.json";
    assert!(now_problems(
        "",
        &names(&[THIRD, SECOND, FIRST]),
        &names(&[newer, THIRD, SECOND]),
        "Saved."
    )
    .unwrap()
    .is_empty());
    assert!(!now_problems("folder", &names(&[FIRST]), &names(&[FIRST]), "x")
        .unwrap()
        .is_empty());
    assert!(!now_problems("", &names(&[FIRST]), &names(&[FIRST]), "")
        .unwrap()
        .is_empty());
}

#[test]
fn test_the_scripts_are_the_python_check_s() {
    assert_eq!(
        set_keep_script(3),
        "(() => { const s = document.getElementById('auto-keep'); s.value = '3'; \
         s.dispatchEvent(new Event('change')); return 1; })()"
    );
    let folder = Temp::new("auto-args");
    assert_eq!(
        auto_args(folder.path()),
        [
            "--thoron-mail-auto-backup-seconds-for-testing=3".to_string(),
            format!(
                "--thoron-mail-auto-backup-folder-for-testing={}",
                folder.path().display()
            )
        ]
    );
}

/// A backup or a page state of another shape ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_a_backup_or_state_of_another_shape_ends_as_python_ended() {
    let plain = |accounts: Value, state: Value| {
        let text = py::dumps(&json!({"format": "thoron-m-notifier-backup", "accounts": accounts}));
        plain_problems(FIRST, &text, &state).map_err(|e| e.line())
    };
    let no_get = |t: &str| Err(format!("AttributeError: '{t}' object has no attribute 'get'"));
    assert_eq!(plain(json!(["x"]), json!({})), no_get("str"));
    assert_eq!(plain(json!("ab"), json!({})), no_get("str"));
    assert_eq!(
        plain(json!(5), json!({})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(plain(json!([{"email": "a"}]), json!([1])), no_get("list"));
    assert_eq!(plain(json!([{"email": "a"}]), json!({"autoBackup": 3})), no_get("int"));
    let gone = |state: Value| gone_problems(&state, "s", &json!("folder")).map_err(|e| e.line());
    assert_eq!(gone(json!([1])), no_get("list"));
    assert_eq!(gone(json!({"autoBackup": "x"})), no_get("str"));
}
