// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the checks share: Python's ways of printing and reading what the page gave.

use std::path::Path;

use thoron_common::pyjson::json;

use crate::shared::*;
use thoron_qa::error::Error;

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
        Error::Type("the JSON object must be str, bytes or bytearray, not int".into())
    );
    assert_eq!(
        loads(&json!(null)).unwrap_err(),
        Error::Type("the JSON object must be str, bytes or bytearray, not NoneType".into())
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
    assert!(is_in("a", &json!(["a", "b"])).unwrap());
    assert!(is_in("ell", &json!("hello")).unwrap());
    assert_eq!(
        is_in("a", &json!(null)).map_err(|e| e.line()),
        Err("TypeError: argument of type 'NoneType' is not iterable".into())
    );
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

#[test]
fn a_typeerror_is_caught_only_where_python_names_it() {
    // except (OSError, RuntimeError, ValueError, KeyError, TypeError) against the same without TypeError (the
    // popup check's run, the Python settings check's Browser._wait)
    let type_error = Error::Type("argument of type 'bool' is not iterable".into());
    assert!(caught(&type_error));
    assert!(!caught_key(&type_error));
    assert!(caught_key(&Error::key("a")) && caught_key(&Error::Value("x".into())));
    let mut calls = 0;
    let waited = crate::adblock_settings_check::wait(
        || {
            calls += 1;
            Err(Error::Type(
                "the JSON object must be str, bytes or bytearray, not NoneType".into(),
            ))
        },
        5.0,
    );
    assert_eq!(calls, 1);
    assert_eq!(waited.unwrap_err().kind(), "TypeError");
}
