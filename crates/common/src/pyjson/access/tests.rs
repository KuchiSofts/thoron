// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `json!`, indexing and the serde_json-shaped reading of values, with what Python would have: dict order, `==`
//! between numbers, and the values serde_json could not hold (long integers, lone surrogates, NaN, deep nesting).

use std::collections::BTreeMap;

use crate::py_json as json;
use crate::pyjson::{dumps, loads, Map, Style, Text, Value};

fn text(value: &Value) -> String {
    dumps(value, Style::default())
}

#[test]
fn json_makes_every_kind_of_value() {
    assert_eq!(json!(null), Value::Null);
    assert_eq!(text(&json!(true)), "true");
    assert_eq!(text(&json!(-3)), "-3");
    assert_eq!(text(&json!(1.5)), "1.5");
    assert_eq!(text(&json!("a\u{e9}")), "\"a\\u00e9\"");
    assert_eq!(text(&json!([])), "[]");
    assert_eq!(text(&json!({})), "{}");
    let value = json!({
        "list": [1, null, [true, {}], {"a": "b"},],
        "n": null,
        "nested": {"x": [], "y": {"z": 1.0}},
    });
    assert_eq!(
        text(&value),
        "{\"list\": [1, null, [true, {}], {\"a\": \"b\"}], \"n\": null, \"nested\": {\"x\": [], \"y\": {\"z\": 1.0}}}"
    );
}

#[test]
fn json_takes_expressions_by_reference_and_keys_of_every_form() {
    let name = String::from("tab");
    let names = vec![String::from("a"), String::from("b")];
    let count: usize = 2;
    let missing: Option<i64> = None;
    let sorted: BTreeMap<&str, i32> = [("b", 2), ("a", 1)].into_iter().collect();
    let key = "computed";
    let value = json!({
        "name": name,
        "names": names,
        "count": count + 1,
        "missing": missing,
        "sorted": sorted,
        key: count > 1,
        (format!("{key}-2")): &name,
        "pair": ("x", 1),
    });
    // nothing was moved into the value
    assert_eq!(name, "tab");
    assert_eq!(names.len(), 2);
    assert_eq!(
        text(&value),
        "{\"name\": \"tab\", \"names\": [\"a\", \"b\"], \"count\": 3, \"missing\": null, \"sorted\": {\"a\": 1, \"b\": \
         2}, \"computed\": true, \"computed-2\": \"tab\", \"pair\": [\"x\", 1]}"
    );
}

#[test]
fn a_key_given_twice_keeps_its_first_place_and_its_last_value_as_a_dict_literal_does() {
    // Python: {"a": 1, "b": 2, "a": 3} == {'a': 3, 'b': 2}, a first
    assert_eq!(text(&json!({"a": 1, "b": 2, "a": 3})), "{\"a\": 3, \"b\": 2}");
}

#[test]
fn indexing_reads_null_where_nothing_is_and_writes_where_python_assigns() {
    let mut value = json!({"a": {"b": [10, 20]}});
    assert_eq!(value["a"]["b"][1], 20);
    assert!(value["a"]["c"].is_null());
    assert!(value["a"]["b"][5].is_null());
    assert!(value["a"]["b"]["x"].is_null());
    assert!(value[0].is_null());
    let key = String::from("b");
    assert_eq!(value["a"][&key][0], 10);
    assert_eq!(value["a"][key.as_str()][0], 10);
    // d["new"] = ... comes last; d["a"] = ... keeps its place
    value["new"] = json!(1);
    value["a"] = json!("replaced");
    assert_eq!(text(&value), "{\"a\": \"replaced\", \"new\": 1}");
    // a list's place is written where it is
    let mut list = json!([1, 2]);
    list[1] = json!(null);
    assert_eq!(text(&list), "[1, null]");
    // a null written into becomes an object
    let mut empty = Value::Null;
    empty["k"]["j"] = json!(true);
    assert_eq!(text(&empty), "{\"k\": {\"j\": true}}");
}

#[test]
#[should_panic(expected = "IndexError")]
fn writing_past_the_end_of_a_list_panics_as_python_raises() {
    let mut list = json!([1]);
    list[3] = json!(2);
}

#[test]
#[should_panic(expected = "does not support item assignment")]
fn writing_a_key_into_a_string_panics_as_python_raises() {
    let mut value = json!("text");
    value["k"] = json!(1);
}

#[test]
fn a_map_is_a_dict_its_removed_key_moves_nothing() {
    let mut map = Map::new();
    for (i, key) in ["a", "b", "c", "d"].into_iter().enumerate() {
        assert!(map.insert(key.into(), json!(i)).is_none());
    }
    // replacing keeps the place; removing keeps the order of the rest (serde_json's swap_remove did not)
    assert_eq!(map.insert("b".into(), json!("B")), Some(json!(1)));
    assert_eq!(map.remove("a"), Some(json!(0)));
    assert_eq!(map.remove("zz"), None);
    let keys: Vec<String> = map.keys().map(Text::to_string_lossy).collect();
    assert_eq!(keys, ["b", "c", "d"]);
    assert!(map.contains_key("c") && !map.contains_key("a"));
    assert_eq!(map["d"], 3);
    *map.entry("c").or_insert(json!(0)) = json!("C");
    map.entry("e").or_insert_with(|| json!([]));
    map.entry("f").or_default();
    map.retain(|k, _| k != "d");
    assert_eq!(
        text(&Value::from(map.clone())),
        "{\"b\": \"B\", \"c\": \"C\", \"e\": [], \"f\": null}"
    );
    // update() and dict(): a key that is there keeps its place
    map.extend([(String::from("b"), json!(2)), (String::from("g"), json!(7))]);
    assert_eq!(map.len(), 5);
    assert_eq!(map.get("b"), Some(&json!(2)));
    assert_eq!(
        map.as_slice().last().map(|(k, _)| k.to_string_lossy()),
        Some("g".into())
    );
    let collected: Map = [("x", json!(1)), ("y", json!(2)), ("x", json!(3))]
        .into_iter()
        .collect();
    assert_eq!(text(&Value::Map(collected)), "{\"x\": 3, \"y\": 2}");
}

#[test]
fn dicts_and_numbers_compare_as_python_compares_them() {
    // order does not count between dicts; True == 1 == 1.0
    assert_eq!(json!({"a": 1, "b": [true]}), json!({"b": [1.0], "a": true}));
    let (one, other) = (
        json!({"a": 1}).as_object().cloned().unwrap(),
        json!({"a": 1.0}).as_object().cloned().unwrap(),
    );
    assert_eq!(one, other);
    assert_eq!(json!(1), 1.0);
    assert_eq!(json!(true), 1);
    assert_eq!(json!(0), false);
    assert_ne!(json!("1"), 1);
    assert_eq!(json!("x"), "x");
    assert_eq!("x", json!("x"));
    assert_eq!(json!("x"), String::from("x"));
    assert_ne!(json!(null), false);
}

#[test]
fn values_read_as_serde_json_read_them_where_it_could_hold_them() {
    let value = loads("{\"i\": -7, \"u\": 18446744073709551615, \"f\": 2.5, \"b\": false, \"s\": \"x\"}").unwrap();
    assert_eq!(value["i"].as_i64(), Some(-7));
    assert_eq!(value["u"].as_i64(), None);
    assert_eq!(value["u"].as_u64(), Some(u64::MAX));
    assert_eq!(value["i"].as_f64(), Some(-7.0));
    assert_eq!(value["f"].as_f64(), Some(2.5));
    assert!(value["f"].is_f64() && !value["i"].is_f64() && value["i"].is_i64() && value["u"].is_u64());
    assert!(value["f"].is_number() && !value["b"].is_number());
    assert_eq!(value["b"].as_bool(), Some(false));
    assert_eq!(value["b"].as_i64(), None);
    assert!(value["s"].is_string() && value.is_object() && json!([]).is_array() && value["b"].is_boolean());
    let mut taken = value.clone();
    assert_eq!(taken["s"].take(), "x");
    assert!(taken["s"].is_null());
    assert_eq!(value.get("s").and_then(Value::as_str), Some("x"));
    assert_eq!(json!([5, 6]).get(1), Some(&json!(6)));
}

// --- what serde_json could not hold ------------------------------------------------------------------------------

#[test]
fn integers_past_64_bits_stay_exact() {
    let digits = "123456789012345678901234567890";
    let value = loads(&format!("{{\"n\": {digits}, \"m\": -{digits}}}")).unwrap();
    assert_eq!(value["n"], Value::Int(digits.into()));
    assert_eq!(value["n"].as_i64(), None);
    assert_eq!(value["n"].as_f64(), Some(1.2345678901234568e29));
    assert_eq!(text(&value), format!("{{\"n\": {digits}, \"m\": -{digits}}}"));
    // and stay unequal to the float nearest them, as in Python
    assert_ne!(value["n"], json!(1.2345678901234568e29));
}

#[test]
fn a_lone_surrogate_stays_a_lone_surrogate() {
    let value = loads("[\"a\\ud800b\", \"\\udc00\"]").unwrap();
    assert!(value[0].is_string());
    assert_eq!(value[0].as_str(), None);
    assert_eq!(value[0].as_text().map(Text::repr), Some("'a\\ud800b'".into()));
    assert_eq!(text(&value), "[\"a\\ud800b\", \"\\udc00\"]");
    assert_ne!(value[0], "a\u{fffd}b");
}

#[test]
fn nan_and_the_infinities_are_read_and_written_as_python_does() {
    let value = loads("[NaN, Infinity, -Infinity]").unwrap();
    assert!(value[0].as_f64().is_some_and(f64::is_nan));
    assert_eq!(value[1].as_f64(), Some(f64::INFINITY));
    assert_eq!(text(&value), "[NaN, Infinity, -Infinity]");
    assert_eq!(text(&json!(f64::NAN)), "NaN");
    // NaN is not equal to itself, in a list too (Python compares items by identity first; these are new floats)
    assert_ne!(json!(f64::NAN), json!(f64::NAN));
}

#[test]
fn nesting_deeper_than_128_is_read_written_and_dropped() {
    let depth = 2000;
    let source = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let value = loads(&source).unwrap();
    assert_eq!(text(&value), source);
    let copy = value.clone();
    assert_eq!(copy, value);
    let mut deepest = &value;
    for _ in 1..depth {
        deepest = &deepest[0];
    }
    assert_eq!(deepest, &json!([]));
}
