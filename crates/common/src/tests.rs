// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! SHA-256, the JSON reader and Python's text.

use crate::json::{self, Json};
use crate::python::list as python_list;
use crate::sha256::{self, Sha256};
use crate::sqlite;

#[test]
fn sha256_gives_the_standard_s_digests() {
    // FIPS 180-4 examples (NIST CSRC), and the empty message
    let cases: [(&[u8], &str); 3] = [
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (b"", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
    ];
    for (data, want) in cases {
        assert_eq!(sha256::hex(&sha256::digest(data)), want);
        let mut portable = Sha256::portable();
        portable.update(data);
        assert_eq!(sha256::hex(&portable.finish()), want);
    }
    let mut million = Sha256::new();
    for _ in 0..1000 {
        million.update(&[b'a'; 1000]);
    }
    assert_eq!(
        sha256::hex(&million.finish()),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn sha256_s_two_ways_agree_on_every_length_and_split() {
    // the processor's SHA instructions (when this one has them) and the portable rounds
    let data: Vec<u8> = (0..4099u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    for length in (0..300).chain([1000, 4096, 4099]) {
        let part = &data[..length];
        let mut fast = Sha256::new();
        let mut portable = Sha256::portable();
        let split = length / 3;
        fast.update(&part[..split]);
        fast.update(&part[split..]);
        portable.update(part);
        assert_eq!(fast.finish(), portable.finish(), "length {length}");
    }
}

#[test]
fn json_reads_what_python_reads() {
    let truthy = |text: &str| Json::parse(text).map(|doc| doc.root().truthy());
    assert_eq!(truthy("NaN"), Some(true));
    assert_eq!(truthy("-Infinity"), Some(true));
    assert_eq!(truthy("-0"), Some(false));
    assert_eq!(truthy("0.0e5"), Some(false));
    assert_eq!(truthy("1e-400"), Some(false)); // too small for a float: 0.0
    assert_eq!(truthy("1e400"), Some(true));
    assert_eq!(truthy(r#""""#), Some(false));
    assert_eq!(truthy(r#""0""#), Some(true));
    assert_eq!(truthy(" [] "), Some(false));
    assert_eq!(truthy("{\"a\": 1}"), Some(true));
    // a repeated key: the last one counts, and it is one key
    let doc = Json::parse(r#"{"type": "folder", "type": "url"}"#).unwrap();
    assert!(doc.root().get("type").unwrap().is_text("url"));
    assert_eq!(doc.root().values().len(), 1);
    // escapes, a surrogate pair and a lone surrogate
    let doc = Json::parse(r#"{"k": "\u0075\u0072\u006c", "p": "\ud83d\ude00", "l": "\udc80x"}"#).unwrap();
    assert!(doc.root().get("k").unwrap().is_text("url"));
    assert!(doc.root().get("p").unwrap().is_text("\u{1F600}"));
    assert!(doc.root().get("l").unwrap().truthy());
    // what Python refuses
    for text in [
        "",
        "{",
        "[1,]",
        "{\"a\": 1,}",
        "{'a': 1}",
        "01",
        "1.",
        "\"a\nb\"",
        "\"\\x\"",
        "\"\\u12g4\"",
        "\u{feff}{}",
        "[1] 2",
        "nul",
        "{\"a\" 1}",
        "\"\\ud800\\u12g4\"",
    ] {
        assert!(Json::parse(text).is_none(), "{text:?}");
    }
    // an integer of 4300 digits is read, one of 4301 is not (Python's int limit); a float of any length is
    assert!(Json::parse(&"7".repeat(4300)).is_some());
    assert!(Json::parse(&"7".repeat(4301)).is_none());
    assert!(Json::parse(&format!("0.{}", "7".repeat(5000))).is_some());
    // nesting: as deep as Python 3.12 reads, and no deeper
    let nest = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
    assert!(Json::parse(&nest(json::MOST_DEPTH)).is_some());
    assert!(Json::parse(&nest(json::MOST_DEPTH + 1)).is_none());
}

#[test]
fn a_document_with_too_many_values_is_not_read() {
    let many = format!("[{}0]", "0,".repeat(json::MOST_NODES - 2));
    assert!(Json::parse(&many).is_some());
    let too_many = format!("[{}0]", "0,".repeat(json::MOST_NODES));
    assert!(Json::parse(&too_many).is_none());
}

#[test]
fn lists_are_printed_as_python_prints_them() {
    let items = ["Default/Login Data".to_string(), "it's".into(), "a\\b".into()];
    assert_eq!(python_list(&items), r#"['Default/Login Data', "it's", 'a\\b']"#);
    assert_eq!(python_list(&[]), "[]");
}

#[test]
fn the_system_s_sqlite_is_there() {
    // winsqlite3.dll on every Windows 10 and 11; libsqlite3.so.0 on the CI's Ubuntu
    assert!(sqlite::available());
}
