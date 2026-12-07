// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The parts the checks stand on: queries read as parse_qs reads them, `html.unescape`, the HTTPS address, the PNG
//! file, paths as pathlib prints them, and the signing of the resources.

use std::io::Read;

use thoron_common::pyjson::{json, Value};
use thoron_qa::py;

use super::golden;
use crate::{common, html, https, pngfile};

#[test]
fn test_queries_are_read_as_parse_qs_reads_them() {
    let split = |target: &str| common::split_target(target).unwrap();
    assert_eq!(split("/a/b?r=1&n=2#x"), ("/a/b".into(), "r=1&n=2".into()));
    assert_eq!(split("/a"), ("/a".into(), String::new()));
    assert_eq!(
        common::split_target("http://[x]/a"),
        Err("'x' does not appear to be an IPv4 or IPv6 address".to_string())
    );
    assert_eq!(common::query_values("r=a+b&r=%41&n=&x", "r"), ["a b", "A"]);
    assert!(common::query_values("n=", "n").is_empty());
    assert_eq!(py::unquote_plus("%e2%82%ac%zz+"), "\u{20ac}%zz ");
}

#[test]
fn test_character_references_are_replaced_as_python_does() {
    let texts = [
        "&amp;&AMP&ampx&notit;&notin;&#X41&#x110000;&#xd800;&#0;&#13;&#128;&#65;x&#;&#x;&",
        "&lt;&LT&gt&quot;&apos;&nbsp;&Tab;&NewLine;&ThinSpace;&zwnj;&unknownname;&a&#99999999999999999999;",
        "&acirc&acirc;&acE;&ngE;",
    ];
    let out: Vec<Value> = texts.iter().map(|t| json!(html::unescape(t))).collect();
    assert_eq!(py::dumps(&Value::List(out)), golden::UNESCAPE);
    assert_eq!(html::unescape("no reference"), "no reference");
}

#[test]
fn test_https_addresses_are_taken_apart() {
    assert_eq!(
        https::split_https("https://a.example/").unwrap(),
        ("a.example".to_string(), 443, "/".to_string())
    );
    assert_eq!(
        https::split_https("https://a.example:8443?q#f").unwrap(),
        ("a.example".to_string(), 8443, "/?q".to_string())
    );
    assert!(https::split_https("http://a.example/").is_err());
}

#[test]
fn test_the_png_holds_the_picture() {
    let png = pngfile::encode(2, 1, &[255, 0, 0, 0, 0, 255]);
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 1]);
    let idat = png.windows(4).position(|w| w == b"IDAT").unwrap();
    let length = u32::from_be_bytes(png[idat - 4..idat].try_into().unwrap()) as usize;
    let mut raw = Vec::new();
    flate2::read::ZlibDecoder::new(&png[idat + 4..idat + 4 + length])
        .read_to_end(&mut raw)
        .unwrap();
    assert_eq!(raw, [0, 255, 0, 0, 0, 0, 255]);
    assert!(png.ends_with(&[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82]));
}

#[test]
fn test_paths_are_printed_as_pathlib_prints_them() {
    if cfg!(windows) {
        assert_eq!(common::pure_path("tools/qa//sites/./x.txt"), "tools\\qa\\sites\\x.txt");
        assert_eq!(common::pure_path("C:/a/"), "C:\\a");
        assert_eq!(common::join("out/", "a.png"), "out\\a.png");
        assert_eq!(common::join("C:\\", "a.png"), "C:\\a.png");
    } else {
        assert_eq!(common::pure_path("tools/qa//sites/./x.txt"), "tools/qa/sites/x.txt");
        assert_eq!(common::join("out/", "a.png"), "out/a.png");
    }
    assert_eq!(common::pure_path(""), ".");
    assert_eq!(common::join(".", "a.png"), "a.png");
    assert_eq!(common::name_of("tools/qa/sites/top.txt"), "top.txt");
    assert_eq!(common::first(&[1, 2, 3], 0), [1, 2, 3]);
    assert_eq!(common::first(&[1, 2, 3], 2), [1, 2]);
    assert_eq!(common::first(&[1, 2, 3], -1), [1, 2]);
    assert_eq!(common::first(&[1, 2, 3], -9), Vec::<i32>::new());
}

#[test]
fn test_page_answers_are_read_as_json_loads_reads_them() {
    assert_eq!(common::loads_or(&Value::Null, "{}").unwrap(), json!({}));
    assert_eq!(common::loads_or(&json!(""), "null").unwrap(), Value::Null);
    assert_eq!(common::loads_or(&json!("[1]"), "{}").unwrap(), json!([1]));
    assert!(common::loads_or(&json!(5), "{}").is_err());
}

#[test]
fn a_typeerror_is_caught_only_where_python_names_it() {
    // the Python backup check's run catches (OSError, RuntimeError, ValueError, KeyError): a TypeError there
    // ends the check with its traceback, it does not pass it
    let type_error = thoron_qa::Error::Type("the JSON object must be str, bytes or bytearray, not NoneType".into());
    assert!(common::caught(&type_error));
    assert!(!common::caught_key(&type_error));
    assert!(common::caught_key(&thoron_qa::Error::key("a")));
}
