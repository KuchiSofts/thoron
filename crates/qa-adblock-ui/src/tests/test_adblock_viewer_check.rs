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
    assert_eq!(vc::find_problems(&seen, "61,234 lines"), Vec::<String>::new());
    assert_eq!(
        vc::find_problems(&with(&seen, json!({"every": false})), "61,234 lines").len(),
        1
    );
    assert_eq!(
        vc::find_problems(&with(&seen, json!({"count": "0 of 61,234 lines"})), "61,234 lines").len(),
        1
    );
    assert_eq!(vc::find_problems(&seen, "5 lines").len(), 1);
    assert_eq!(
        vc::find_problems(&json!({"count": "61,234 lines"}), "61,234 lines").len(),
        1
    );
}

#[test]
fn test_added() {
    let seen = json!({"open": true, "title": "Viewer check", "text": vc::LIST_TEXT.trim_end_matches('\n'),
                      "about": "Expires: 2 days  |  Homepage: https://lists.example/"});
    assert_eq!(vc::added_problems(&seen), Vec::<String>::new());
    assert_eq!(
        vc::added_problems(&with(&seen, json!({"text": "", "about": ""}))).len(),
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
        ),
        Vec::<String>::new()
    );
    assert_eq!(
        vc::next_problems(&json!({"next": now + 4.0 * 86400.0, "shown": ""}), now).len(),
        2
    );
    assert_eq!(vc::next_problems(&json!({}), now).len(), 2);
    assert_eq!(
        vc::next_problems(&json!({}), now)[0],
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
