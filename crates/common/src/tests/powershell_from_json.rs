// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `ConvertFrom-Json` as Windows PowerShell 5.1 read each of these texts on Windows 11 (measured).

use crate::netfx::equals_ignore_case;
use crate::powershell::{convert_from_json, Ps, JSON_RECURSION_LIMIT};

fn read(text: &str) -> Ps {
    convert_from_json(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn names(value: &Ps) -> Vec<&str> {
    match value {
        Ps::Object(pairs) => pairs.iter().map(|(k, _)| k.as_str()).collect(),
        other => panic!("not an object: {other:?}"),
    }
}

fn duplicated(first: &str, second: &str) -> String {
    format!(
        "Cannot convert the JSON string because a dictionary that was converted from the string contains the \
         duplicated keys '{first}' and '{second}'."
    )
}

#[test]
fn numbers_are_int_long_decimal_or_double() {
    assert_eq!(read("0"), Ps::Int(0));
    assert_eq!(read("-0"), Ps::Int(0));
    assert_eq!(read("9223372036854775807"), Ps::Int(i64::MAX));
    assert_eq!(read("9223372036854775808").text(), "9223372036854775808");
    assert!(matches!(read("9223372036854775808"), Ps::Decimal(_)));
    assert_eq!(read("1.50").text(), "1.50");
    assert_eq!(read("-0.0").text(), "0.0");
    assert_eq!(
        read("0.00000000000000000000000000005").text(),
        "0.0000000000000000000000000000"
    );
    assert_eq!(read("79228162514264337593543950336"), Ps::Double(7.922816251426434e28));
    assert_eq!(read("1.5e3"), Ps::Double(1500.0));
    assert_eq!(read("-0e0").text(), "0");
    assert!(matches!(read("NaN"), Ps::Double(x) if x.is_nan()));
    assert_eq!(read("-Infinity"), Ps::Double(f64::NEG_INFINITY));
    assert_eq!(convert_from_json("1e400"), Err("Invalid JSON primitive: 1e400.".into()));
    assert_eq!(
        convert_from_json("[1, -1e400]"),
        Err("Invalid JSON primitive: -1e400.".into())
    );
}

#[test]
fn a_decimal_and_a_double_are_written_as_powershell_wrote_them() {
    let value =
        read(r#"{"a":1.50,"b":-0.0,"c":79228162514264337593543950335,"d":0.00000000000000000000000000001,"e":NaN}"#);
    assert_eq!(
        crate::powershell::convert_to_json(&value, 2).replace("\r\n", "\n"),
        "{\n    \"a\":  1.50,\n    \"b\":  0.0,\n    \"c\":  79228162514264337593543950335,\n    \"d\":  \
         0.0000000000000000000000000000,\n    \"e\":  NaN\n}"
    );
    assert_eq!(read("12345678901234567890").text(), "12345678901234567890");
}

#[test]
fn texts_spaces_and_lone_surrogates() {
    assert_eq!(read(""), Ps::Null);
    assert_eq!(read("  \r\n"), Ps::Null);
    assert_eq!(
        read(r#""a\ud800\udc00\ud800b\udfff""#),
        Ps::Str("a\u{10000}\u{fffd}b\u{fffd}".into())
    );
    assert_eq!(
        read(r#"{"\ud800": 1, "\ufffd": 2}"#),
        Ps::Object(vec![("\u{fffd}".into(), Ps::Int(2))])
    );
}

#[test]
fn a_key_written_twice_keeps_its_place_and_its_last_value() {
    let value = read(r#"{"a":1,"b":2,"a":3}"#);
    assert_eq!(names(&value), ["a", "b"]);
    assert_eq!(value.get("a"), Some(&Ps::Int(3)));
}

#[test]
fn keys_that_differ_only_in_case_are_refused_depth_first() {
    let refused = |text: &str| convert_from_json(text).unwrap_err();
    assert_eq!(refused(r#"{"a":1,"A":2}"#), duplicated("a", "A"));
    assert_eq!(refused(r#"{"x":{"id":1,"ID":2,"Id":3}}"#), duplicated("id", "ID"));
    assert_eq!(refused(r#"[1,{"b":1,"B":2}]"#), duplicated("b", "B"));
    assert_eq!(refused(r#"{"b":1,"a":{"x":1,"X":2},"B":2}"#), duplicated("x", "X"));
    assert_eq!(refused(r#"{"a":1,"__type":null,"A":2}"#), duplicated("a", "A"));
    assert_eq!(refused(r#"{"__TYPE":1,"__type":null}"#), duplicated("__TYPE", "__type"));
    assert_eq!(
        refused(&format!(r#"{{"{}":1,"{}":2}}"#, '\u{e9}', '\u{c9}')),
        duplicated("\u{e9}", "\u{c9}")
    );
    // a value JavaScriptSerializer cannot read is met first
    assert_eq!(refused(r#"{"a":1,"A":2,"z":1e400}"#), "Invalid JSON primitive: 1e400.");
    // the Kelvin sign is not K, ß is not SS, and the dotted I is only itself
    assert_eq!(names(&read("{\"k\":1,\"\u{212a}\":2}")), ["k", "\u{212a}"]);
    assert_eq!(names(&read("{\"\u{df}\":1,\"SS\":2}")), ["\u{df}", "SS"]);
    assert_eq!(names(&read("{\"i\":1,\"\u{130}\":2}")), ["i", "\u{130}"]);
}

#[test]
fn an_empty_key_is_refused_before_its_value_is_read() {
    let empty = "Cannot process argument because the value of argument \"name\" is not valid. Change the value of \
                 the \"name\" argument and run the operation again.";
    for text in [
        r#"{"":1}"#,
        r#"{"a":1,"":2}"#,
        r#"{"":{"a":1,"A":2}}"#,
        r#"{"a":{"":1},"b":1,"B":2}"#,
        r#"{"":[{"a":1,"A":2}]}"#,
        r#"[{"":1}]"#,
    ] {
        assert_eq!(convert_from_json(text), Err(empty.into()), "{text}");
    }
    assert_eq!(convert_from_json(r#"{"a":1,"A":2,"":3}"#), Err(duplicated("a", "A")));
}

#[test]
fn the_type_field_is_taken_away_kept_or_refused() {
    assert_eq!(names(&read(r#"{"__type":"x","a":1}"#)), ["a"]);
    assert_eq!(names(&read(r#"{"a":1,"__type":true,"b":2}"#)), ["a", "b"]);
    assert_eq!(names(&read(r#"{"a":1,"__type":1.50}"#)), ["a"]);
    assert_eq!(names(&read(r#"{"a":1,"__type":NaN}"#)), ["a"]);
    assert_eq!(
        names(&read(r#"{"a":1,"b":2,"__type":null,"c":3}"#)),
        ["a", "b", "__type", "c"]
    );
    assert_eq!(names(&read(r#"{"__TYPE":1,"a":1}"#)), ["__TYPE", "a"]);
    assert_eq!(names(&read(r#"{"__type":"q","__type":"r","a":1}"#)), ["a"]);
    assert_eq!(names(&read(r#"{"__type":"q","a":1,"b":2}"#)), ["a", "b"]);
    assert_eq!(
        convert_from_json(r#"{"b":0,"__type":{"a":1},"c":2}"#),
        Err("No parameterless constructor defined for type of 'System.String'.".into())
    );
    assert_eq!(
        convert_from_json(r#"{"__type":[1],"c":2}"#),
        Err("Type 'System.String' is not supported for deserialization of an array.".into())
    );
}

#[test]
fn the_recursion_limit_names_where_the_too_deep_value_starts() {
    let limit = JSON_RECURSION_LIMIT;
    let deep = |open: &str, inner: &str, close: &str, n: usize| open.repeat(n) + inner + &close.repeat(n);
    assert!(convert_from_json(&deep("[", "", "]", limit)).is_ok());
    for (text, index) in [
        (deep("[", "1", "]", limit), 102),
        (deep("[ ", "1", "]", limit), 204),
        (deep(r#"{"a":"#, "1", "}", limit), 510),
        // after a colon the value is entered before the spaces, in a list past them
        (deep(r#"{"a": "#, "1", "}", limit), 611),
        ("  ".to_string() + &deep("[", "", "]", limit + 1), 104),
        (format!("{{\"\u{1f600}\u{e9}\":{}}}", deep("[", "", "]", limit)), 108),
    ] {
        assert_eq!(
            convert_from_json(&text),
            Err(format!("RecursionLimit exceeded. ({index}): {text}")),
            "{index}"
        );
    }
}

#[test]
fn keys_compare_as_dot_net_s_ordinal_ignore_case() {
    assert!(equals_ignore_case("Profile", "pROFILE"));
    assert!(equals_ignore_case("\u{e9}t\u{e9}", "\u{c9}T\u{c9}"));
    assert!(equals_ignore_case("\u{3c3}", "\u{3a3}"));
    assert!(
        !equals_ignore_case("\u{3c2}", "\u{3a3}"),
        "final sigma is not upper cased"
    );
    assert!(
        !equals_ignore_case("\u{b5}", "\u{39c}"),
        "the micro sign is not upper cased"
    );
    assert!(
        !equals_ignore_case("\u{10428}", "\u{10400}"),
        "past U+FFFF each unit is itself"
    );
    assert!(!equals_ignore_case("a", "ab"));
}
