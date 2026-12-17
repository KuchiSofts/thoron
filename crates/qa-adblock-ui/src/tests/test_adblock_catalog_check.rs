// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-catalog-check`: Thoron adblock, chrome://adblock's regional lists and
//! finding things there: the offline check (ROADMAP P5.73).

use thoron_common::pyjson::{json, Value};

use crate::adblock_catalog_check as cc;

fn de() -> Value {
    json!({"flags": [{"name": "Deutschland", "shapes": 4, "letters": ""}], "text": "EasyList Germany Deutschland https://x"})
}

fn at() -> Value {
    json!({"flags": [{"name": "Österreich", "shapes": 4, "letters": ""}], "text": "Liste AT Österreich https://y"})
}

fn with(base: Value, key: &str, value: Value) -> Value {
    let mut out = base;
    out[key] = value;
    out
}

fn catalog(regional: Vec<Value>, suggested: Option<Vec<Value>>, none: bool) -> Value {
    let mut seen = vec![json!({"group": cc::REGIONS, "lists": regional})];
    if let Some(suggested) = suggested {
        seen.insert(0, json!({"group": cc::SUGGESTED, "lists": suggested}));
    }
    seen.push(json!({"none": none}));
    Value::List(seen)
}

fn times(lists: &[Value], n: usize) -> Vec<Value> {
    (0..n).flat_map(|_| lists.iter().cloned()).collect()
}

#[test]
fn test_flags() {
    assert_eq!(
        cc::flags_problems(&catalog(times(&[de(), at()], 20), None, false)).unwrap(),
        Vec::<String>::new()
    );
    assert!(cc::flags_problems(&catalog(vec![de()], None, false)).unwrap()[0].contains("not all"));
    let bare = with(de(), "flags", json!([]));
    assert!(cc::flags_problems(&catalog(times(&[bare], 31), None, false))
        .unwrap()
        .iter()
        .any(|p| p.contains("without a flag")));
    let letters = with(de(), "flags", json!([{"name": "XX", "shapes": 1, "letters": "XX"}]));
    assert!(cc::flags_problems(&catalog(times(&[letters], 31), None, false))
        .unwrap()
        .iter()
        .any(|p| p.contains("by their letters")));
    let emoji = with(de(), "text", json!("\u{1F1E9}\u{1F1EA} EasyList Germany"));
    assert!(cc::flags_problems(&catalog(times(&[emoji], 31), None, false))
        .unwrap()
        .iter()
        .any(|p| p.contains("emoji")));
}

#[test]
fn test_suggest() {
    assert_eq!(
        cc::suggest_problems(&catalog(vec![de(), at()], Some(vec![de()]), false), "Deutschland").unwrap(),
        Vec::<String>::new()
    );
    assert!(
        cc::suggest_problems(&catalog(vec![de(), at()], None, false), "Deutschland").unwrap()[0].contains("no lists")
    );
    assert!(
        cc::suggest_problems(&catalog(vec![de(), at()], Some(vec![de(), at()]), false), "Deutschland").unwrap()[0]
            .contains("not one for")
    );
}

#[test]
fn test_find() {
    let empty = json!([{"none": true}]);
    assert_eq!(
        cc::find_problems(&catalog(vec![at()], None, false), &empty, "Österreich").unwrap(),
        Vec::<String>::new()
    );
    assert!(
        cc::find_problems(&catalog(vec![], None, true), &empty, "Österreich").unwrap()[0].contains("found no list")
    );
    assert!(
        cc::find_problems(&catalog(vec![at(), de()], None, false), &empty, "Österreich").unwrap()[0]
            .contains("do not name it")
    );
    assert!(cc::find_problems(
        &catalog(vec![at()], None, false),
        &catalog(vec![de()], None, false),
        "Österreich"
    )
    .unwrap()[0]
        .contains("nonsense"));
}

#[test]
fn test_setting() {
    let everything = json!({"shown": ["a", "b Menü", "c"], "headings": ["A", "B"], "none": false});
    let found = json!({"shown": ["b Menü"], "headings": ["B"], "none": false});
    let nothing = json!({"shown": [], "headings": [], "none": true});
    assert_eq!(
        cc::setting_problems(&found, &everything, &nothing, "Menü").unwrap(),
        Vec::<String>::new()
    );
    assert!(!cc::setting_problems(&everything, &everything, &nothing, "Menü")
        .unwrap()
        .is_empty());
    assert!(cc::setting_problems(&found, &everything, &found, "Menü").unwrap()[0].contains("nonsense"));
}

#[test]
fn test_preview() {
    // as chrome://adblock draws it: the toolbar's shield alone, by the menu and then after the extensions
    assert_eq!(
        cc::preview_problems(&json!({"menu": "bbb[iii]bbbSM", "extensions": "bbb[iii]bSbbM"})).unwrap(),
        Vec::<String>::new()
    );
    assert!(
        cc::preview_problems(&json!({"menu": "bbb[iii]Sbbbm", "extensions": "bbb[iii]bSbbM"})).unwrap()[0]
            .contains("next to the menu")
    );
    // a second shield in the address bar, the address bar's alone, none, and one left by the menu
    for default in ["bbb[iSii]bSbbM", "bbb[iSii]bbbM", "bbb[iii]bbbM", "bbb[iii]bbbSM"] {
        assert_eq!(
            cc::preview_problems(&json!({"menu": "bbb[iii]bbbSM", "extensions": default})).unwrap(),
            [format!(
                "preview: the default shows '{default}', not one shield, in the toolbar after the extensions"
            )]
        );
    }
}

#[test]
fn the_texts_are_pythons() {
    let found = cc::find_problems(
        &catalog(vec![at(), de()], None, false),
        &json!([{"none": true}]),
        "Österreich",
    )
    .unwrap();
    assert_eq!(
        found,
        ["find: typing 'Österreich' kept lists that do not name it: ['EasyList Germany Deutschland https://x']"]
    );
    assert_eq!(
        cc::type_into("catalog-find", "Österreich"),
        "(() => { const box = document.getElementById('catalog-find'); box.value = \"\\u00d6sterreich\"; \
         box.dispatchEvent(new Event('input')); return box.value; })()"
    );
}

/// What the page never gives, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_a_catalog_of_another_shape_ends_as_python_ended() {
    use crate::adblock_catalog_check::{REGIONS as R, SUGGESTED as S};
    let line = |r: thoron_qa::error::Result<Vec<String>>| r.map_err(|e| e.line());
    let err = |text: &str| -> std::result::Result<Vec<String>, String> { Err(text.into()) };
    assert_eq!(
        line(cc::flags_problems(&json!(5))),
        err("TypeError: 'int' object is not iterable")
    );
    assert_eq!(
        line(cc::flags_problems(&json!([{"group": [1], "lists": []}]))),
        err("TypeError: unhashable type: 'list'")
    );
    assert_eq!(
        line(cc::flags_problems(&json!([{"group": R}]))),
        err("KeyError: 'lists'")
    );
    assert_eq!(
        line(cc::flags_problems(&json!([{"group": R, "lists": 5}]))),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        line(cc::flags_problems(
            &json!([{"group": R, "lists": [{"flags": [{"letters": "", "shapes": "x"}], "text": "a"}]}])
        )),
        err("TypeError: '<' not supported between instances of 'str' and 'int'")
    );
    assert_eq!(
        line(cc::flags_problems(
            &json!([{"group": R, "lists": [{"flags": [], "text": ["ab"]}]}])
        )),
        err("TypeError: ord() expected a character, but string of length 2 found")
    );
    assert_eq!(
        line(cc::flags_problems(&json!(["group"]))),
        err("TypeError: string indices must be integers, not 'str'")
    );
    assert_eq!(
        line(cc::suggest_problems(
            &json!([{"group": S, "lists": [{"flags": 5}]}]),
            "Deutschland"
        )),
        err("TypeError: 'int' object is not iterable")
    );
    assert_eq!(
        line(cc::suggest_problems(
            &json!([{"group": S, "lists": [{"flags": [{"name": "X"}], "text": 7}]}]),
            "Deutschland"
        )),
        err("TypeError: 'int' object is not subscriptable")
    );
    assert_eq!(
        line(cc::find_problems(
            &json!([{"group": "g", "lists": [{"text": 5}]}]),
            &json!([]),
            "x"
        )),
        err("AttributeError: 'int' object has no attribute 'lower'")
    );
    // the first "none" is the one read, as next() reads it
    assert_eq!(
        cc::find_problems(&json!([]), &json!([{"none": 0}, {"none": true}]), "x").unwrap(),
        [
            "find: typing 'x' found no list",
            "find: typing nonsense kept lists, or did not say that no list matches"
        ]
    );
    assert_eq!(
        line(cc::setting_problems(
            &json!({"shown": "ab", "headings": []}),
            &json!({"shown": [], "headings": 5}),
            &json!({}),
            "m"
        )),
        err("TypeError: object of type 'int' has no len()")
    );
    assert_eq!(
        line(cc::setting_problems(
            &json!({"shown": [5]}),
            &json!({}),
            &json!({}),
            "m"
        )),
        err("AttributeError: 'int' object has no attribute 'lower'")
    );
    assert_eq!(
        line(cc::preview_problems(&json!({"menu": "SM", "extensions": ["S"]}))),
        err("AttributeError: 'list' object has no attribute 'endswith'")
    );
    assert_eq!(
        line(cc::preview_problems(&json!({"menu": 5}))),
        err("AttributeError: 'int' object has no attribute 'endswith'")
    );
    assert_eq!(
        cc::preview_problems(&json!({"menu": "SM", "extensions": ["S", "S"]})).unwrap(),
        ["preview: the default shows ['S', 'S'], not one shield, in the toolbar after the extensions"]
    );
}
