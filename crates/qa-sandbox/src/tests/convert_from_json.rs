// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! What the logon reads where the scripts used ConvertFrom-Json, as Windows PowerShell 5.1 read it (measured): the
//! values serde_json could not hold (integers past 64 bits, lone surrogates, NaN and Infinity) are read, a number
//! with a fraction keeps its digits, and nesting past JavaScriptSerializer's RecursionLimit (102) is refused.

use thoron_common::netfx;
use thoron_common::powershell::{convert_from_json, Ps, JSON_RECURSION_LIMIT};

use super::fake_system::FakeSystem;
use crate::logon::answer_value;
use crate::sandbox_first_run_check::value_of;
use crate::sandbox_import_tabs_check::read_sources;
use crate::sandbox_portable_passphrase_check::expected;

/// A Runtime.evaluate answer whose value is `value`, as DevTools sends it (the value three levels down).
fn answer(value: &str) -> String {
    format!(r#"{{"id":1,"result":{{"result":{{"type":"object","value":{value}}}}}}}"#)
}

/// `n` lists inside each other around `inner`.
fn nested(n: usize, inner: &str) -> String {
    "[".repeat(n) + inner + &"]".repeat(n)
}

#[test]
fn test_an_integer_past_64_bits_is_a_double() {
    assert_eq!(
        answer_value(&answer("123456789012345678901234567890")),
        Ps::Double(1.2345678901234568e29)
    );
    assert_eq!(answer_value(&answer("-9223372036854775808")), Ps::Int(i64::MIN));
}

#[test]
fn test_a_fraction_is_a_decimal_with_every_digit() {
    let read = |text: &str| answer_value(&answer(text));
    assert_eq!(read("1.50"), Ps::Decimal(netfx::parse_decimal("1.50").unwrap()));
    assert_eq!(read("1.50").text(), "1.50");
    assert_eq!(read("123456789.123456789").text(), "123456789.123456789");
    assert_eq!(
        read("79228162514264337593543950335").text(),
        "79228162514264337593543950335"
    );
    assert_eq!(read("1e20"), Ps::Double(1e20));
    assert_eq!(
        read("1e400"),
        Ps::Str(answer("1e400")),
        "past a double ConvertFrom-Json throws"
    );
}

#[test]
fn test_a_lone_surrogate_is_u_fffd_as_powershell_held_it() {
    // serde_json refused it, and the whole answer came back as the text
    assert_eq!(answer_value(&answer(r#""a\ud800b""#)), Ps::Str("a\u{fffd}b".into()));
    assert_eq!(
        answer_value(&answer(r#"{"\udc80": 1}"#)),
        Ps::Object(vec![("\u{fffd}".into(), Ps::Int(1))])
    );
}

#[test]
fn test_nan_and_infinity_are_doubles() {
    match answer_value(&answer("NaN")) {
        Ps::Double(x) => assert!(x.is_nan()),
        other => panic!("{other:?}"),
    }
    assert_eq!(answer_value(&answer("Infinity")), Ps::Double(f64::INFINITY));
    assert_eq!(answer_value(&answer("-Infinity")), Ps::Double(f64::NEG_INFINITY));
}

#[test]
fn test_nesting_stops_where_convertfrom_json_stopped() {
    let limit = JSON_RECURSION_LIMIT;
    assert!(convert_from_json(&nested(limit, "")).is_ok());
    assert!(convert_from_json(&nested(limit - 1, "1")).is_ok());
    assert!(convert_from_json(&(r#"{"a":"#.repeat(limit - 1) + "1" + &"}".repeat(limit - 1))).is_ok());
    let deep = nested(limit, "1");
    // the place named is where the too deep value starts
    assert_eq!(
        convert_from_json(&deep),
        Err(format!("RecursionLimit exceeded. (102): {deep}"))
    );
    let spaced = "[ ".repeat(limit) + "1" + &"]".repeat(limit);
    assert_eq!(
        convert_from_json(&spaced),
        Err(format!("RecursionLimit exceeded. (204): {spaced}"))
    );
    assert!(convert_from_json(&nested(limit + 1, "")).is_err());
    assert!(convert_from_json(&(r#"{"a":"#.repeat(limit) + "1" + &"}".repeat(limit))).is_err());
    // as deep as Python reads: refused at once, never held
    assert!(convert_from_json(&nested(thoron_common::json::MOST_DEPTH, "")).is_err());
    // in an answer the value is three levels down: past that, the answer is its text, as when ConvertFrom-Json threw
    assert!(matches!(answer_value(&answer(&nested(limit - 3, ""))), Ps::List(_)));
    let refused = answer(&nested(limit - 2, ""));
    assert_eq!(answer_value(&refused), Ps::Str(refused.clone()));
}

#[test]
fn test_text_that_is_not_json_is_still_the_answer() {
    assert_eq!(answer_value("not json"), Ps::Str("not json".into()));
    assert_eq!(answer_value("  "), Ps::Null);
}

#[test]
fn test_the_first_run_reads_as_convertfrom_json() {
    assert_eq!(
        value_of(&answer("123456789012345678901234567890")),
        Some(Ps::Double(1.2345678901234568e29))
    );
    assert_eq!(value_of(&answer(r#""\ud800""#)), Some(Ps::Str("\u{fffd}".into())));
    assert!(matches!(value_of(&answer("NaN")), Some(Ps::Double(x)) if x.is_nan()));
    assert!(matches!(
        value_of(&answer(&nested(JSON_RECURSION_LIMIT - 3, ""))),
        Some(Ps::List(_))
    ));
    assert_eq!(value_of(&answer(&nested(JSON_RECURSION_LIMIT - 2, ""))), None);
    assert_eq!(value_of("nope"), None);
}

#[test]
fn test_the_sources_are_read_as_convertfrom_json() {
    let system = FakeSystem::sandbox();
    let path = r"C:\ThoronTest\in\sources.json";
    system.put(
        path,
        br#"[{"name": "a\ud800", "n": 123456789012345678901234567890, "x": NaN, "d": 1.50}]"#,
    );
    let sources = read_sources(&system).unwrap().unwrap();
    assert_eq!(sources.len(), 1);
    let first = &sources[0];
    // a key is found whatever its case, as $s.Name finds it
    assert_eq!(first.get("NAME"), Some(&Ps::Str("a\u{fffd}".into())));
    assert_eq!(first.get("n"), Some(&Ps::Double(1.2345678901234568e29)));
    assert!(matches!(first.get("x"), Some(Ps::Double(x)) if x.is_nan()));
    assert_eq!(first.get("d").map(Ps::text), Some("1.50".into()));
    system.put(path, br#"[{"name": "a", "Name": "b"}]"#);
    assert_eq!(
        read_sources(&system),
        Err(
            "Cannot convert the JSON string because a dictionary that was converted from the string contains the \
             duplicated keys 'name' and 'Name'."
                .into()
        )
    );
    system.put(path, nested(JSON_RECURSION_LIMIT, "").as_bytes());
    assert_eq!(read_sources(&system).unwrap().map(|s| s.len()), Some(1));
    system.put(path, nested(JSON_RECURSION_LIMIT + 1, "").as_bytes());
    assert!(read_sources(&system).is_err());
    system.put(path, b"null");
    assert_eq!(read_sources(&system), Ok(Some(Vec::new())));
}

#[test]
fn test_the_expected_settings_are_texts_as_powershell_makes_them() {
    let system = FakeSystem::sandbox();
    let path = r"C:\ThoronTest\in\expect.json";
    // past 64 bits: a [decimal] while it fits (every digit), a [double] past it (measured)
    system.put(
        path,
        br#"{"passphrase": "p\ud800", "port": 79228162514264337593543950335}"#,
    );
    assert_eq!(
        expected(&system, path),
        Ok(("p\u{fffd}".into(), "79228162514264337593543950335".into()))
    );
    system.put(path, br#"{"passphrase": "p", "port": 123456789012345678901234567890}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "1.23456789012346E+29".into())));
    system.put(path, br#"{"passphrase": "p", "port": 79228162514264337593543950336}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "7.92281625142643E+28".into())));
    system.put(path, br#"{"passphrase": "p", "port": NaN}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "NaN".into())));
    system.put(path, br#"{"passphrase": "p", "port": 1e20}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "1E+20".into())));
    system.put(path, br#"{"passphrase": "p", "port": -0}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "0".into())));
    system.put(path, br#"{"passphrase": "p", "port": 8080.0}"#);
    assert_eq!(expected(&system, path), Ok(("p".into(), "8080.0".into())));
    system.put(path, br#"{"passphrase": 1.50, "port": 1e400}"#);
    assert_eq!(expected(&system, path), Err("Invalid JSON primitive: 1e400.".into()));
}
