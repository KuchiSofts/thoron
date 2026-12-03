// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Values written the way Python 3.12 writes them (each expected text is what Python printed).

use serde_json::json;

use crate::py::*;

#[test]
fn test_float_repr_is_pythons() {
    let cases = [
        (0.0, "0.0"),
        (-0.0, "-0.0"),
        (1.0, "1.0"),
        (252.0, "252.0"),
        (0.1, "0.1"),
        (100.5, "100.5"),
        (1e16, "1e+16"),
        (1.5e16, "1.5e+16"),
        (1234567890123456.0, "1234567890123456.0"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (1.25e-7, "1.25e-07"),
        (-2.5, "-2.5"),
        (1e100, "1e+100"),
        (123456789.125, "123456789.125"),
        (f64::INFINITY, "inf"),
    ];
    for (x, want) in cases {
        assert_eq!(float_repr(x), want, "{x:e}");
    }
}

#[test]
fn test_format_g_is_pythons() {
    let cases = [
        (900.0, "900"),
        (0.5, "0.5"),
        (1e6, "1e+06"),
        (123456.0, "123456"),
        (1234567.0, "1.23457e+06"),
        (0.0001, "0.0001"),
        (0.00001, "1e-05"),
        (60.0, "60"),
        (2.5, "2.5"),
        (999999.5, "1e+06"),
    ];
    for (x, want) in cases {
        assert_eq!(format_g(x), want, "{x}");
    }
}

#[test]
fn test_round_is_correctly_rounded_with_ties_to_even() {
    assert_eq!(round(0.25, 1), 0.2);
    assert_eq!(round(0.35, 1), 0.3); // 0.35 is a little below .35
    assert_eq!(round(2.675, 2), 2.67);
    assert_eq!(round(100.04999, 1), 100.0);
    assert_eq!(round(4.0000000001, 1), 4.0);
    assert_eq!(round(10.0 / 106.0 * 100.0, 1), 9.4);
}

#[test]
fn test_sum_is_compensated_as_in_312() {
    // sum([0.1] * 10) is 1.0 in Python 3.12 (0.9999999999999999 before it)
    assert_eq!(sum(vec![0.1; 10]), 1.0);
    assert_eq!(sum([1e100, 1.0, -1e100, 1.0]), 2.0);
    assert_eq!(sum([1.0, 0.5, 0.25, 0.25]), 2.0);
}

#[test]
fn test_median() {
    assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
    assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
}

#[test]
fn test_white_space_and_lines_are_strs() {
    assert_eq!(split(" a\x1cb\t c\u{a0}d "), vec!["a", "b", "c", "d"]);
    assert_eq!(strip("\x1f x \n"), "x");
    assert_eq!(splitlines("a\r\nb\rc\nd\x0be\u{2028}"), vec!["a", "b", "c", "d", "e"]);
    assert_eq!(splitlines("a\n\nb\n"), vec!["a", "", "b"]);
    assert_eq!(splitlines(""), Vec::<&str>::new());
}

#[test]
fn test_int_reads_as_python_does() {
    assert_eq!(int(" 9222\n"), Some(9222));
    assert_eq!(int("+5"), Some(5));
    assert_eq!(int("-5"), Some(-5));
    assert_eq!(int("1_000"), Some(1000));
    for bad in ["", "x", "1__0", "_1", "1.0", "0x10"] {
        assert_eq!(int(bad), None, "{bad}");
    }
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
fn test_quote_is_urllib_quote() {
    assert_eq!(
        quote("chrome://settings/help?a b", ":/"),
        "chrome://settings/help%3Fa%20b"
    );
    assert_eq!(
        quote("http://x.example/\u{e9}_.-~", ":/"),
        "http://x.example/%C3%A9_.-~"
    );
}

#[test]
fn test_gmtime_and_unquote_are_python_s() {
    use crate::py::{gmtime, unquote, unquote_plus, Tm};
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
    assert_eq!(gmtime(951_782_400.0), tm(2000, 2, 29, 0, 0, 0));
    assert_eq!(unquote("%5Esq_ig_i_personal+x"), "^sq_ig_i_personal+x");
    assert_eq!(unquote_plus("a+b%20c%zz%4"), "a b c%zz%4");
    assert_eq!(unquote("caf%C3%A9 %FF"), "caf\u{e9} \u{fffd}");
}
