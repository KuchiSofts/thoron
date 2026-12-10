// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Values written the way Python 3.12 writes them (each expected text is what Python printed).

use thoron_common::pyjson::{json, Value};

use crate::py::*;

#[test]
fn test_sum_is_compensated_as_in_312() {
    // sum([0.1] * 10) is 1.0 in Python 3.12 (0.9999999999999999 before it)
    assert_eq!(sum(vec![0.1; 10]), 1.0);
    assert_eq!(sum([1e100, 1.0, -1e100, 1.0]), 2.0);
    assert_eq!(sum([1.0, 0.5, 0.25, 0.25]), 2.0);
}

#[test]
fn test_dumps_is_json_dumps() {
    let value = json!({"a": 1, "b": [1.0, "\u{e9}\u{1f600}", null, true], "c": {}, "d": [], "e": "x\"\\\n\u{7f}"});
    assert_eq!(
        dumps(&value),
        r#"{"a": 1, "b": [1.0, "\u00e9\ud83d\ude00", null, true], "c": {}, "d": [], "e": "x\"\\\n\u007f"}"#
    );
    assert_eq!(
        dumps_indent(&json!({"a": [1, {"b": 2.5}], "c": []}), 2),
        "{\n  \"a\": [\n    1,\n    {\n      \"b\": 2.5\n    }\n  ],\n  \"c\": []\n}"
    );
    assert_eq!(dumps_indent(&json!({"a": 1}), 1), "{\n \"a\": 1\n}");
}

#[test]
fn test_repr_and_str_of_loaded_values() {
    let value = json!({"code": -32000, "message": "it's", "data": [1.5, null, false]});
    assert_eq!(
        repr(&value),
        r#"{'code': -32000, 'message': "it's", 'data': [1.5, None, False]}"#
    );
    assert_eq!(str(&json!("text")), "text");
    assert_eq!(str(&json!(["158.0.8127.3010", "1"])), "['158.0.8127.3010', '1']");
    assert_eq!(str_of(None), "None");
}

#[test]
fn test_what_serde_json_could_not_hold_reads_and_writes_as_python_does() {
    // integers past 64 bits keep every digit
    let long = loads("[123456789012345678901234567890, -98765432109876543210]").unwrap();
    assert_eq!(dumps(&long), "[123456789012345678901234567890, -98765432109876543210]");
    assert_eq!(repr(&long), "[123456789012345678901234567890, -98765432109876543210]");
    assert!(eq(&long[0], &loads("123456789012345678901234567890").unwrap()));
    // a lone surrogate: json.dumps writes it as \ud800, repr as Python shows it
    let lone = loads(r#""a\ud800""#).unwrap();
    assert_eq!(dumps(&lone), r#""a\ud800""#);
    assert_eq!(repr(&lone), r"'a\ud800'");
    // json.loads of a str that holds the surrogate itself (a value read from JSON)
    let inner = thoron_common::pyjson::Text::from_code_points([0x22, 0xd800, 0x22]);
    assert_eq!(dumps(&loads_text(&inner).unwrap()), r#""\ud800""#);
    // NaN and Infinity
    let odd = loads("[NaN, Infinity, -Infinity]").unwrap();
    assert_eq!(dumps(&odd), "[NaN, Infinity, -Infinity]");
    assert_eq!(repr(&odd), "[nan, inf, -inf]");
    assert!(truthy(&odd[0]));
    // nesting deeper than 128 reads; past Python's own limit it is a RecursionError
    let deep = "[".repeat(500) + &"]".repeat(500);
    assert_eq!(compact(&loads(&deep).unwrap()), deep);
    let too_deep = "[".repeat(3000) + &"]".repeat(3000);
    assert!(loads(&too_deep).is_err());
}

#[test]
fn test_eq_and_truth_are_pythons() {
    assert!(eq(&json!(0), &json!(false)));
    assert!(eq(&json!(1.0), &json!(1)));
    assert!(eq(&json!(true), &json!(1)));
    assert!(!eq(&json!("0"), &json!(0)));
    assert!(eq(&json!({"a": [1, 2], "b": null}), &json!({"b": null, "a": [1.0, 2]})));
    assert!(eq_of(None, &json!(null)));
    assert!(!truthy(&json!(0.0)));
    assert!(!truthy(&json!("")));
    assert!(truthy(&json!("0")));
    assert!(!truthy(&json!({})));
}

#[test]
fn test_gmtime_and_unquote_are_python_s() {
    use crate::py::{gmtime, Tm};
    let tm = |year, month, day, hour, minute, second| Tm {
        year,
        month,
        day,
        hour,
        minute,
        second,
    };
    assert_eq!(gmtime(0.0), tm(1970, 1, 1, 0, 0, 0));
    assert_eq!(gmtime(1794823200.9), tm(2026, 11, 16, 10, 0, 0));
    // a fraction is dropped toward the past, as time.gmtime() floors it
    assert_eq!(gmtime(-0.5), tm(1969, 12, 31, 23, 59, 59));
    assert_eq!(unquote("caf%C3%A9 %FF"), "caf\u{e9} \u{fffd}");
}

/// `value.get(key)` and `value[:n]` on what a page gave, with Python 3.12's own errors (recorded).
#[test]
fn test_get_and_a_slice_of_a_page_s_value_fail_as_python_failed() {
    use crate::py::{get_of, slice_to};
    use thoron_common::pyjson::{json, Value};
    let line = |r: crate::error::Result<Value>| r.map_err(|e| e.line());
    assert_eq!(line(slice_to(&json!("abcdef"), 3)), Ok(json!("abc")));
    assert_eq!(line(slice_to(&json!([1, 2, 3, 4]), 3)), Ok(json!([1, 2, 3])));
    assert_eq!(
        line(slice_to(&json!(true), 3)),
        Err("TypeError: 'bool' object is not subscriptable".into())
    );
    assert_eq!(
        line(slice_to(&json!(5), 3)),
        Err("TypeError: 'int' object is not subscriptable".into())
    );
    assert_eq!(
        line(slice_to(&json!(2.5), 3)),
        Err("TypeError: 'float' object is not subscriptable".into())
    );
    assert_eq!(
        line(slice_to(&Value::Null, 3)),
        Err("TypeError: 'NoneType' object is not subscriptable".into())
    );
    assert_eq!(
        line(slice_to(&json!({"a": 1}), 3)),
        Err("KeyError: slice(None, 3, None)".into())
    );
    assert_eq!(get_of(&json!({"x": 1}), "x").unwrap(), Some(&json!(1)));
    assert_eq!(get_of(&json!({}), "x").unwrap(), None);
    for (v, name) in [
        (json!([1]), "list"),
        (json!("a"), "str"),
        (json!(true), "bool"),
        (Value::Null, "NoneType"),
    ] {
        let e = get_of(&v, "x").unwrap_err().line();
        assert_eq!(e, format!("AttributeError: '{name}' object has no attribute 'get'"));
    }
}

/// How the Python checks read a page's answer: `reply.get("result", {}).get("value")`, `json.loads(...)` of it and
/// `... or default`, with Python 3.12's own errors (recorded) for what a real browser never sends.
#[test]
fn test_a_page_s_answer_is_read_as_python_read_it() {
    use crate::py::{loads_of, or_else, result_value};
    use thoron_common::pyjson::{json, Value};
    let line = |r: crate::error::Result<Value>| r.map_err(|e| e.line());
    assert_eq!(
        line(result_value(&json!({"result": {"type": "string", "value": "x"}}))),
        Ok(json!("x"))
    );
    assert_eq!(
        line(result_value(&json!({"result": {"type": "undefined"}}))),
        Ok(Value::Null)
    );
    assert_eq!(line(result_value(&json!({}))), Ok(Value::Null));
    assert_eq!(
        line(result_value(&json!({"result": [1]}))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(result_value(&json!("x"))),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(line(loads_of(&json!("[1, 2]"))), Ok(json!([1, 2])));
    for (v, name) in [
        (json!(1), "int"),
        (json!(2.5), "float"),
        (json!(true), "bool"),
        (Value::Null, "NoneType"),
        (json!([1]), "list"),
        (json!({"a": 1}), "dict"),
    ] {
        assert_eq!(
            line(loads_of(&v)),
            Err(format!(
                "TypeError: the JSON object must be str, bytes or bytearray, not {name}"
            ))
        );
    }
    assert_eq!(
        line(loads_of(&json!(""))),
        Err("json.decoder.JSONDecodeError: Expecting value: line 1 column 1 (char 0)".into())
    );
    assert_eq!(or_else(json!(""), json!("null")), json!("null"));
    assert_eq!(or_else(json!(0), json!("d")), json!("d"));
    assert_eq!(or_else(json!([1]), json!("d")), json!([1]));
}

/// `value[index]` as Python 3.12 answered each case (its words recorded).
#[test]
fn subscript_is_pythons() {
    let at = |v: Value, i: Value| subscript(&v, &i).map_err(|e| e.line());
    let list = || json!([1, 2, 3]);
    assert_eq!(at(list(), json!(1)), Ok(json!(2)));
    assert_eq!(at(list(), json!(-1)), Ok(json!(3)));
    assert_eq!(at(list(), json!(3)), Err("IndexError: list index out of range".into()));
    assert_eq!(at(list(), json!(true)), Ok(json!(2)));
    assert_eq!(
        at(list(), json!(2.0)),
        Err("TypeError: list indices must be integers or slices, not float".into())
    );
    assert_eq!(
        at(list(), json!("a")),
        Err("TypeError: list indices must be integers or slices, not str".into())
    );
    assert_eq!(
        at(list(), json!(null)),
        Err("TypeError: list indices must be integers or slices, not NoneType".into())
    );
    assert_eq!(at(json!("abc"), json!(-1)), Ok(json!("c")));
    assert_eq!(
        at(json!("abc"), json!(5)),
        Err("IndexError: string index out of range".into())
    );
    assert_eq!(
        at(json!("abc"), json!(1.0)),
        Err("TypeError: string indices must be integers, not 'float'".into())
    );
    assert_eq!(at(json!({"a": 1}), json!("a")), Ok(json!(1)));
    assert_eq!(at(json!({"a": 1}), json!(0)), Err("KeyError: 0".into()));
    assert_eq!(
        at(json!({"a": 1}), json!([1])),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(at(json!({"a": 1}), json!("b")), Err("KeyError: 'b'".into()));
    assert_eq!(
        at(json!(5), json!(0)),
        Err("TypeError: 'int' object is not subscriptable".into())
    );
    assert_eq!(
        at(json!(null), json!(0)),
        Err("TypeError: 'NoneType' object is not subscriptable".into())
    );
}
