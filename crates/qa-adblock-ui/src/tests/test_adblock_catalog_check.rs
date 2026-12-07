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
        cc::flags_problems(&catalog(times(&[de(), at()], 20), None, false)),
        Vec::<String>::new()
    );
    assert!(cc::flags_problems(&catalog(vec![de()], None, false))[0].contains("not all"));
    let bare = with(de(), "flags", json!([]));
    assert!(cc::flags_problems(&catalog(times(&[bare], 31), None, false))
        .iter()
        .any(|p| p.contains("without a flag")));
    let letters = with(de(), "flags", json!([{"name": "XX", "shapes": 1, "letters": "XX"}]));
    assert!(cc::flags_problems(&catalog(times(&[letters], 31), None, false))
        .iter()
        .any(|p| p.contains("by their letters")));
    let emoji = with(de(), "text", json!("\u{1F1E9}\u{1F1EA} EasyList Germany"));
    assert!(cc::flags_problems(&catalog(times(&[emoji], 31), None, false))
        .iter()
        .any(|p| p.contains("emoji")));
}

#[test]
fn test_suggest() {
    assert_eq!(
        cc::suggest_problems(&catalog(vec![de(), at()], Some(vec![de()]), false), "Deutschland"),
        Vec::<String>::new()
    );
    assert!(cc::suggest_problems(&catalog(vec![de(), at()], None, false), "Deutschland")[0].contains("no lists"));
    assert!(
        cc::suggest_problems(&catalog(vec![de(), at()], Some(vec![de(), at()]), false), "Deutschland")[0]
            .contains("not one for")
    );
}

#[test]
fn test_find() {
    let empty = json!([{"none": true}]);
    assert_eq!(
        cc::find_problems(&catalog(vec![at()], None, false), &empty, "Österreich"),
        Vec::<String>::new()
    );
    assert!(cc::find_problems(&catalog(vec![], None, true), &empty, "Österreich")[0].contains("found no list"));
    assert!(
        cc::find_problems(&catalog(vec![at(), de()], None, false), &empty, "Österreich")[0].contains("do not name it")
    );
    assert!(cc::find_problems(
        &catalog(vec![at()], None, false),
        &catalog(vec![de()], None, false),
        "Österreich"
    )[0]
    .contains("nonsense"));
}

#[test]
fn test_setting() {
    let everything = json!({"shown": ["a", "b Menü", "c"], "headings": ["A", "B"], "none": false});
    let found = json!({"shown": ["b Menü"], "headings": ["B"], "none": false});
    let nothing = json!({"shown": [], "headings": [], "none": true});
    assert_eq!(
        cc::setting_problems(&found, &everything, &nothing, "Menü"),
        Vec::<String>::new()
    );
    assert!(!cc::setting_problems(&everything, &everything, &nothing, "Menü").is_empty());
    assert!(cc::setting_problems(&found, &everything, &found, "Menü")[0].contains("nonsense"));
}

#[test]
fn test_preview() {
    assert_eq!(
        cc::preview_problems(&json!({"menu": "bbb[iii]bbbSM", "extensions": "bbb[iSii]bSbbM"})),
        Vec::<String>::new()
    );
    assert!(
        cc::preview_problems(&json!({"menu": "bbb[iii]Sbbbm", "extensions": "bbb[iSii]bSbbM"}))[0]
            .contains("next to the menu")
    );
    assert!(
        cc::preview_problems(&json!({"menu": "bbb[iii]bbbSM", "extensions": "bbb[iii]bSbbM"}))[0].contains("default")
    );
}

#[test]
fn the_texts_are_pythons() {
    let found = cc::find_problems(
        &catalog(vec![at(), de()], None, false),
        &json!([{"none": true}]),
        "Österreich",
    );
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
