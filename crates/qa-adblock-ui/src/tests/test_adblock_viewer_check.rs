// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-viewer-check`: native ad blocking, the list viewer: the offline check
//! (ROADMAP P5.55).

use thoron_common::pyjson::{json, Value};

use crate::adblock_viewer_check as vc;

fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

#[test]
fn test_builtin() {
    let seen = json!({"open": true, "title": "EasyList", "rules": 60000, "count": "61,234 lines",
                      "about": "Expires: 6 days (update frequency)  |  Last modified: x"});
    assert_eq!(vc::builtin_problems(&seen).unwrap(), Vec::<String>::new());
    assert_eq!(vc::builtin_problems(&json!({"open": false})).unwrap().len(), 1);
    assert_eq!(
        vc::builtin_problems(&with(&seen, json!({"rules": 3, "count": "Loading...", "about": ""})))
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        vc::builtin_problems(&with(&seen, json!({"more": true}))).unwrap().len(),
        1
    );
}

#[test]
fn test_find() {
    let seen = json!({"count": "120 of 61,234 lines", "every": true});
    assert_eq!(
        vc::find_problems(&seen, &json!("61,234 lines")).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        vc::find_problems(&with(&seen, json!({"every": false})), &json!("61,234 lines"))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        vc::find_problems(
            &with(&seen, json!({"count": "0 of 61,234 lines"})),
            &json!("61,234 lines")
        )
        .unwrap()
        .len(),
        1
    );
    assert_eq!(vc::find_problems(&seen, &json!("5 lines")).unwrap().len(), 1);
    assert_eq!(
        vc::find_problems(&json!({"count": "61,234 lines"}), &json!("61,234 lines"))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_added() {
    let seen = json!({"open": true, "title": "Viewer check", "text": vc::LIST_TEXT.trim_end_matches('\n'),
                      "about": "Expires: 2 days  |  Homepage: https://lists.example/"});
    assert_eq!(vc::added_problems(&seen).unwrap(), Vec::<String>::new());
    assert_eq!(
        vc::added_problems(&with(&seen, json!({"text": "", "about": ""})))
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn test_next() {
    let now = 1_000_000.0;
    assert_eq!(
        vc::next_problems(
            &json!({"next": now + 2.0 * 86400.0 + 30.0, "shown": "Next check: Nov 16, 07:10"}),
            now
        )
        .unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        vc::next_problems(&json!({"next": now + 4.0 * 86400.0, "shown": ""}), now)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(vc::next_problems(&json!({}), now).unwrap().len(), 2);
    assert_eq!(
        vc::next_problems(&json!({}), now).unwrap()[0],
        "next: the list is looked for again at None, not 2 days on (1172800.0)"
    );
}

#[test]
fn test_refused() {
    assert_eq!(
        vc::refused_problems(&[Value::Null, Value::Null, Value::Null]),
        Vec::<String>::new()
    );
    assert_eq!(vc::refused_problems(&[Value::Null, json!("x"), Value::Null]).len(), 1);
    assert_eq!(
        vc::refused_problems(&[Value::Null, json!("x"), Value::Null]),
        ["refused: the answers are [None, 'x', None]"]
    );
}

#[test]
fn test_scripts() {
    assert!(vc::view("easylist").contains("\"easylist\""));
    assert!(vc::read_viewer("doubleclick").contains("\"doubleclick\""));
    assert!(vc::list_url(8123).ends_with("/lists/viewer.txt"));
    assert_eq!(
        vc::ask("x"),
        "(async () => { const {sendWithPromise} = await import('chrome://resources/js/cr.js');\n  return x; })()"
    );
}

/// What the viewer never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    assert_eq!(
        line(vc::find_problems(&json!([1]), &json!(""))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(vc::find_problems(&json!({"count": 5}), &json!(""))),
        Err("TypeError: expected string or bytes-like object, got 'int'".into())
    );
    // a total that is not a text is never the count's (Python's ==)
    assert_eq!(
        vc::find_problems(&json!({"count": "1 of 5 lines", "every": true}), &json!(5))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        line(vc::added_problems(&json!("x"))),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(vc::added_problems(&json!({"open": true, "about": 5}))),
        Err("TypeError: argument of type 'int' is not iterable".into())
    );
    assert_eq!(
        line(vc::next_problems(&json!([1]), 0.0)),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
}
