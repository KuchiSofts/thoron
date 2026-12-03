// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks share: the helpers of other groups' checks (`ad_host`, `split_lists`, with the tests of
//! test_adblock_earlyhints_check.py and test_adblock_update_check.py that name them), and Python's ways of
//! printing and reading what the page gave.

use std::path::Path;

use serde_json::json;

use crate::shared::*;
use thoron_qa::error::Error;

#[test]
fn test_the_ad_host_is_the_first_plain_host_rule_of_easylist() {
    let text = "! thoron-list: ublock-filters\n||early.example^\n! thoron-list: easylist\n||ads.example^$script\n\
                ||porn-ads.example^\n||plain.example^\n||later.example^\n";
    assert_eq!(ad_host(text).as_deref(), Some("plain.example"));
    assert_eq!(ad_host("! thoron-list: easyprivacy\n||t.example^\n"), None);
}

#[test]
fn test_split_lists_keeps_each_lists_text_by_its_id() {
    let text = "! thoron-list: easylist\n||a.example^\n! comment\n! thoron-list: easyprivacy\r\n||b.example^\n";
    let lists = split_lists(text);
    assert_eq!(
        lists,
        [
            ("easylist".to_string(), "||a.example^\n! comment\n".to_string()),
            ("easyprivacy".to_string(), "||b.example^\n".to_string())
        ]
    );
    assert_eq!(list_of(&lists, "easyprivacy"), Some("||b.example^\n"));
    assert_eq!(list_of(&lists, "nothing"), None);
    // lines before the first list belong to none; a list named twice keeps only its last text, in its place
    let lists = split_lists("x\n! thoron-list: a\n1\n! thoron-list: b\n2\n! thoron-list: a\n3");
    assert_eq!(
        lists,
        [("a".to_string(), "3".to_string()), ("b".to_string(), "2\n".to_string())]
    );
}

#[test]
fn lines_keep_their_ends_as_splitlines_keepends() {
    assert_eq!(splitlines_keepends("a\r\nb\rc\nd"), ["a\r\n", "b\r", "c\n", "d"]);
    assert_eq!(splitlines_keepends(""), Vec::<&str>::new());
}

#[test]
fn values_print_as_python_prints_them() {
    assert_eq!(tuple(&[&json!("a"), &json!(1)]), "('a', 1)");
    assert_eq!(tuple(&[&json!(null)]), "(None,)");
    assert_eq!(list(&["1".into(), "'x'".into()]), "[1, 'x']");
    assert_eq!(str_list(&["a".into()]), "['a']");
    assert_eq!(head("Österreich und mehr", 10), "Österreich");
    assert_eq!(py_bool(true), "True");
}

#[test]
fn the_page_answer_is_read_as_json_loads_reads_it() {
    assert_eq!(loads_or(&json!(null), "{}").unwrap(), json!({}));
    assert_eq!(loads_or(&json!(""), "[]").unwrap(), json!([]));
    assert_eq!(loads_or(&json!("[1]"), "{}").unwrap(), json!([1]));
    assert_eq!(
        loads_or(&json!(3), "{}").unwrap_err(),
        Error::Value("the JSON object must be str, bytes or bytearray, not int".into())
    );
    assert_eq!(
        loads(&json!(null)).unwrap_err(),
        Error::Value("the JSON object must be str, bytes or bytearray, not NoneType".into())
    );
    assert_eq!(item(&json!({"a": 1}), "b").unwrap_err(), Error::Key("'b'".into()));
    assert!(dict(json!([])).is_err());
    assert!(caught(&Error::Key("'x'".into())));
    assert!(!caught(&Error::Expired("x".into())));
}

#[test]
fn identity_and_membership_are_pythons() {
    assert!(is_same(Some(&json!(true)), Some(&json!(true))));
    assert!(is_same(None, Some(&json!(null))));
    assert!(!is_same(Some(&json!(true)), Some(&json!(1))));
    assert!(is_in("a", &json!(["a", "b"])));
    assert!(is_in("ell", &json!("hello")));
    assert!(!is_in("a", &json!(null)));
    assert_eq!(number(Some(&json!(true))), Some(1.0));
    assert_eq!(number(Some(&json!("1"))), None);
}

#[test]
fn a_saved_file_is_found_by_its_pattern() {
    assert!(glob_match("thoron-logger-*.txt", "thoron-logger-2026-12-03.txt"));
    assert!(!glob_match("thoron-logger-*.txt", "thoron-logger-1.txt.crdownload"));
    assert!(glob_match("my-rules-*.txt", "my-rules-.txt"));
    assert!(!glob_match("my-rules-*.txt", "allowed-sites-1.txt"));
}

#[test]
fn paths_print_as_pathlib_prints_them() {
    if cfg!(windows) {
        assert_eq!(py_path(Path::new("C:/a//b/./c/")), "C:\\a\\b\\c");
        assert_eq!(py_path(Path::new("x/thoron.exe")), "x\\thoron.exe");
    } else {
        assert_eq!(py_path(Path::new("/a//b/./c/")), "/a/b/c");
    }
    assert_eq!(py_path(Path::new("")), ".");
}

#[test]
fn the_middle_of_a_box() {
    let rect = json!({"x": 8, "y": 10, "width": 300, "height": 80});
    assert_eq!(middle(&rect, None).unwrap(), (158.0, 50.0));
    assert_eq!(middle(&rect, Some(10.0)).unwrap(), (18.0, 50.0));
    assert!(middle(&json!({"x": 1}), None).is_err());
}
