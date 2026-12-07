// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! ConvertTo-Json and Set-Content against what Windows PowerShell 5.1 wrote for the same values (recorded on
//! Windows 11 with `$value | ConvertTo-Json -Depth <n> | Set-Content -Encoding utf8`, the BOM and the last line end
//! taken off).

use crate::powershell::{convert_to_json, double_json, double_text, set_content_utf8, Ps};

fn list(items: impl IntoIterator<Item = Ps>) -> Ps {
    Ps::List(items.into_iter().collect())
}

fn object<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Ps)>) -> Ps {
    Ps::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

const FLAT_D3: &str = "{\r\n    \"done\":  false,\r\n    \"sse4-native-png\":  12345,\r\n    \"n\":  7\r\n}";
const NESTED_D5: &str = "{\r\n    \"obj\":  {\r\n                \"a\":  1,\r\n                \"b\":  {\r\n                          \"c\":  \"x\"\r\n                      }\r\n            },\r\n    \"list\":  [\r\n                 1,\r\n                 2\r\n             ],\r\n    \"after\":  true\r\n}";
const EMPTIES_D5: &str = "{\r\n    \"e\":  [\r\n\r\n          ],\r\n    \"m\":  {\r\n\r\n          },\r\n    \"s\":  \"\",\r\n    \"z\":  null\r\n}";
const LIST_OF_MAPS_D2: &str = "{\r\n    \"rows\":  [\r\n                 {\r\n                     \"a\":  1\r\n                 },\r\n                 {\r\n                     \"b\":  \"x y\"\r\n                 }\r\n             ]\r\n}";
const LIST_OF_MAPS_D5: &str = "{\r\n    \"rows\":  [\r\n                 {\r\n                     \"a\":  1\r\n                 },\r\n                 {\r\n                     \"b\":  [\r\n                               \"x\",\r\n                               \"y\"\r\n                           ]\r\n                 }\r\n             ]\r\n}";
const LIST_IN_LIST_D5: &str = "{\r\n    \"l\":  [\r\n              [\r\n                  1,\r\n                  2\r\n              ],\r\n              [\r\n\r\n              ],\r\n              \"z\"\r\n          ]\r\n}";
const STRINGS_D3: &str = "{\r\n    \"q\":  \"say \\\"hi\\\" \\\\ / \\u003cb\\u003e \\u0026 it\\u0027s\",\r\n    \"c\":  \"tab\\tnl\\ncr\\rbell\\u0007nul\\u0000\",\r\n    \"u\":  \"\u{e9}\u{2713} \u{4e2d} \\u2028 \\u0085 \u{7f} \u{1f600}\"\r\n}";
const NUMBERS_D3: &str = "{\r\n    \"d1\":  0.1,\r\n    \"d2\":  1E+20,\r\n    \"d3\":  1.5E-07,\r\n    \"d4\":  123456789012345,\r\n    \"d5\":  1E+15,\r\n    \"d6\":  -2.5,\r\n    \"d7\":  3,\r\n    \"i\":  9223372036854775807,\r\n    \"neg\":  -42,\r\n    \"big\":  1E+300\r\n}";
const DEEP_D2: &str = "{\r\n    \"a\":  {\r\n              \"b\":  {\r\n                        \"c\":  \"System.Collections.Specialized.OrderedDictionary\"\r\n                    }\r\n          }\r\n}";
const DEEP_D5: &str = "{\r\n    \"a\":  {\r\n              \"b\":  {\r\n                        \"c\":  {\r\n                                  \"d\":  1\r\n                              }\r\n                    }\r\n          }\r\n}";
const BOOLS_D3: &str = "{\r\n    \"t\":  true,\r\n    \"f\":  false,\r\n    \"list\":  [\r\n                 true,\r\n                 null,\r\n                 \"a\"\r\n             ]\r\n}";
const CUSTOM_D5: &str = "{\r\n    \"name\":  \"x\",\r\n    \"n\":  2,\r\n    \"sub\":  {\r\n                \"k\":  \"v\"\r\n            }\r\n}";
const KEY_ESCAPES_D3: &str = "{\r\n    \"a\\\"b\":  1,\r\n    \"c\\\\d\":  2,\r\n    \"e:f\":  3,\r\n    \"g,h\":  \"i,j\",\r\n    \"k{l\":  \"m[n]}\"\r\n}";
const ESCAPES2_D2: &str = "{\r\n    \"s\":  \"b\\bf\\fesc\\u001bus\\u001fps\\u2029sp \"\r\n}";
const DOUBLES2_D2: &str = "{\r\n    \"a\":  0.30000000000000004,\r\n    \"b\":  0.33333333333333331,\r\n    \"c\":  1E-05,\r\n    \"d\":  0.0001,\r\n    \"e\":  100,\r\n    \"f\":  1E+16,\r\n    \"g\":  NaN,\r\n    \"h\":  0,\r\n    \"i\":  0.66666666666666663,\r\n    \"j\":  123.456,\r\n    \"k\":  Infinity,\r\n    \"l\":  4.94065645841247E-324,\r\n    \"m\":  1.7976931348623157E+308\r\n}";
const INTS2_D2: &str =
    "{\r\n    \"a\":  5,\r\n    \"b\":  -9223372036854775807,\r\n    \"c\":  3,\r\n    \"d\":  4000000000\r\n}";
const DEEP_LIST_D1: &str = "{\r\n    \"a\":  [\r\n              \"1 2\",\r\n              \"x\"\r\n          ]\r\n}";
const DEEP_LIST_D2: &str = "{\r\n    \"a\":  [\r\n              [\r\n                  1,\r\n                  2\r\n              ],\r\n              \"x\"\r\n          ]\r\n}";
const DEEP_CUSTOM_D1: &str = "{\r\n    \"a\":  {\r\n              \"b\":  \"@{k=v; n=1}\"\r\n          }\r\n}";
const DEEP_MIXED_LIST_D1: &str = "{\r\n    \"a\":  {\r\n              \"b\":  \"1  True q r 2.5\"\r\n          }\r\n}";
const DEEP_MIXED_LIST_D2: &str = "{\r\n    \"a\":  {\r\n              \"b\":  [\r\n                        1,\r\n                        null,\r\n                        true,\r\n                        \"q r\",\r\n                        2.5\r\n                    ]\r\n          }\r\n}";

#[test]
fn test_maps_lists_and_their_layout_as_powershell_wrote_them() {
    let flat = Ps::ordered([
        ("done", false.into()),
        ("sse4-native-png", 12345.into()),
        ("n", 7.into()),
    ]);
    assert_eq!(convert_to_json(&flat, 3), FLAT_D3);

    let nested = Ps::ordered([
        (
            "obj",
            Ps::ordered([("a", 1.into()), ("b", Ps::ordered([("c", "x".into())]))]),
        ),
        ("list", list([1.into(), 2.into()])),
        ("after", true.into()),
    ]);
    assert_eq!(convert_to_json(&nested, 5), NESTED_D5);

    let empties = Ps::ordered([
        ("e", list([])),
        ("m", Ps::ordered(Vec::<(String, Ps)>::new())),
        ("s", "".into()),
        ("z", Ps::Null),
    ]);
    assert_eq!(convert_to_json(&empties, 5), EMPTIES_D5);

    let rows = Ps::ordered([(
        "rows",
        list([
            Ps::ordered([("a", 1.into())]),
            Ps::ordered([("b", list(["x".into(), "y".into()]))]),
        ]),
    )]);
    assert_eq!(convert_to_json(&rows, 2), LIST_OF_MAPS_D2);
    assert_eq!(convert_to_json(&rows, 5), LIST_OF_MAPS_D5);

    let lists = Ps::ordered([("l", list([list([1.into(), 2.into()]), list([]), "z".into()]))]);
    assert_eq!(convert_to_json(&lists, 5), LIST_IN_LIST_D5);

    let bools = Ps::ordered([
        ("t", true.into()),
        ("f", false.into()),
        ("list", list([true.into(), Ps::Null, "a".into()])),
    ]);
    assert_eq!(convert_to_json(&bools, 3), BOOLS_D3);

    let custom = object([
        ("name", "x".into()),
        ("n", 2.into()),
        ("sub", object([("k", "v".into())])),
    ]);
    assert_eq!(convert_to_json(&custom, 5), CUSTOM_D5);
}

#[test]
fn test_strings_and_keys_escaped_as_javascriptserializer_did() {
    let strings = Ps::ordered([
        ("q", "say \"hi\" \\ / <b> & it's".into()),
        ("c", "tab\tnl\ncr\rbell\u{7}nul\u{0}".into()),
        ("u", "\u{e9}\u{2713} \u{4e2d} \u{2028} \u{85} \u{7f} \u{1f600}".into()),
    ]);
    assert_eq!(convert_to_json(&strings, 3), STRINGS_D3);
    let more = Ps::ordered([("s", "b\u{8}f\u{c}esc\u{1b}us\u{1f}ps\u{2029}sp ".into())]);
    assert_eq!(convert_to_json(&more, 2), ESCAPES2_D2);
    // a key's escapes count in the column a nested value starts at
    let keys = Ps::ordered([
        ("a\"b", 1.into()),
        ("c\\d", 2.into()),
        ("e:f", 3.into()),
        ("g,h", "i,j".into()),
        ("k{l", "m[n]}".into()),
    ]);
    assert_eq!(convert_to_json(&keys, 3), KEY_ESCAPES_D3);
}

#[test]
fn test_numbers_as_dotnet_framework_wrote_them() {
    let numbers = Ps::ordered([
        ("d1", 0.1.into()),
        ("d2", 1e20.into()),
        ("d3", 1.5e-7.into()),
        ("d4", 123456789012345.0.into()),
        ("d5", 1e15.into()),
        ("d6", (-2.5).into()),
        ("d7", 3.0.into()),
        ("i", i64::MAX.into()),
        ("neg", (-42).into()),
        ("big", 1e300.into()),
    ]);
    assert_eq!(convert_to_json(&numbers, 3), NUMBERS_D3);
    let doubles = Ps::ordered([
        ("a", (0.1 + 0.2).into()),
        ("b", (1.0 / 3.0).into()),
        ("c", 1e-5.into()),
        ("d", 0.0001.into()),
        ("e", 100.0.into()),
        ("f", 1e16.into()),
        ("g", f64::NAN.into()),
        ("h", (-0.0).into()),
        ("i", (2.0 / 3.0).into()),
        ("j", 123.456.into()),
        ("k", f64::INFINITY.into()),
        ("l", 5e-324.into()),
        ("m", f64::MAX.into()),
    ]);
    assert_eq!(convert_to_json(&doubles, 2), DOUBLES2_D2);
    let ints = Ps::ordered([
        ("a", 5.into()),
        ("b", (-9223372036854775807).into()),
        ("c", 3.into()),
        ("d", 4000000000.into()),
    ]);
    assert_eq!(convert_to_json(&ints, 2), INTS2_D2);
    // as text, a double has 15 digits ("$x")
    assert_eq!(double_text(1.0 / 3.0), "0.333333333333333");
    assert_eq!(double_json(1.0 / 3.0), "0.33333333333333331");
    assert_eq!(double_text(2.5), "2.5");
}

#[test]
fn test_what_is_deeper_than_the_depth_is_written_as_its_text() {
    let deep = Ps::ordered([(
        "a",
        Ps::ordered([("b", Ps::ordered([("c", Ps::ordered([("d", 1.into())]))]))]),
    )]);
    assert_eq!(convert_to_json(&deep, 2), DEEP_D2);
    assert_eq!(convert_to_json(&deep, 5), DEEP_D5);

    let lists = Ps::ordered([("a", list([list([1.into(), 2.into()]), "x".into()]))]);
    assert_eq!(convert_to_json(&lists, 1), DEEP_LIST_D1);
    assert_eq!(convert_to_json(&lists, 2), DEEP_LIST_D2);

    let custom = Ps::ordered([("a", Ps::ordered([("b", object([("k", "v".into()), ("n", 1.into())]))]))]);
    assert_eq!(convert_to_json(&custom, 1), DEEP_CUSTOM_D1);
    // an object's text does not write its properties as text in turn (recorded with PowerShell 5.1)
    let holding = object([
        ("a", object([("c", 1.into())])),
        ("b", Ps::ordered([("d", 1.into())])),
        ("c", true.into()),
        ("d", Ps::Null),
        ("e", 1.5.into()),
        ("f", list([])),
        ("g", list([list([1.into(), 2.into()])])),
    ]);
    assert_eq!(
        holding.text(),
        "@{a=; b=System.Collections.Specialized.OrderedDictionary; c=True; d=; e=1.5; f=System.Object[]; \
         g=System.Object[]}"
    );
    let custom = object([("x", object([("y", object([("a", list([1.into(), 2.into()]))]))]))]);
    assert_eq!(
        convert_to_json(&custom, 1),
        "{\r\n    \"x\":  {\r\n              \"y\":  \"@{a=System.Object[]}\"\r\n          }\r\n}"
    );

    let mixed = Ps::ordered([(
        "a",
        Ps::ordered([("b", list([1.into(), Ps::Null, true.into(), "q r".into(), 2.5.into()]))]),
    )]);
    assert_eq!(convert_to_json(&mixed, 1), DEEP_MIXED_LIST_D1);
    assert_eq!(convert_to_json(&mixed, 2), DEEP_MIXED_LIST_D2);
}

#[test]
fn test_an_empty_object_past_the_depth_is_an_empty_text() {
    // ConvertTo-Json ('{"a":{"b":{}}}' | ConvertFrom-Json) -Depth 1 -Compress: {"a":{"b":""}} (measured)
    let value = object([("a", object([("b", object(Vec::<(String, Ps)>::new()))]))]);
    assert_eq!(
        convert_to_json(&value, 1),
        "{\r\n    \"a\":  {\r\n              \"b\":  \"\"\r\n          }\r\n}"
    );
    assert_eq!(object(Vec::<(String, Ps)>::new()).text(), "");
    // an [ordered] map is its type all the same
    let ordered = Ps::ordered([("a", Ps::ordered([("b", Ps::ordered(Vec::<(String, Ps)>::new()))]))]);
    assert!(convert_to_json(&ordered, 1).contains("\"System.Collections.Specialized.OrderedDictionary\""));
    // "$list": an item that is an object is nothing, one that is a list its type
    let items = list([
        1.into(),
        object([("a", 1.into())]),
        list([2.into(), 3.into()]),
        "x".into(),
        object(Vec::<(String, Ps)>::new()),
    ]);
    assert_eq!(items.text(), "1  System.Object[] x ");
}

#[test]
fn test_the_type_field_is_written_first() {
    // [pscustomobject][ordered]@{a=1; __type=2; b=3} | ConvertTo-Json -Compress: {"__type":2,"a":1,"b":3}
    let value = object([("a", 1.into()), ("__type", 2.into()), ("b", 3.into())]);
    assert_eq!(
        convert_to_json(&value, 2),
        "{\r\n    \"__type\":  2,\r\n    \"a\":  1,\r\n    \"b\":  3\r\n}"
    );
    let ordered = Ps::ordered([("a", 1.into()), ("__type", Ps::Null)]);
    assert!(convert_to_json(&ordered, 2).starts_with("{\r\n    \"__type\":  null,"));
    // only a key spelled so
    let other = object([("a", 1.into()), ("__TYPE", 2.into())]);
    assert!(convert_to_json(&other, 2).starts_with("{\r\n    \"a\":  1,"));
}

#[test]
fn test_keys_are_found_whatever_their_case_and_keep_their_place() {
    let mut map = Ps::ordered([("done", false.into()), ("reached", "start".into())]);
    map.set("Done", true.into());
    map.set("new", 1.into());
    assert_eq!(
        map,
        Ps::Ordered(vec![
            ("done".into(), true.into()),
            ("reached".into(), "start".into()),
            ("new".into(), 1.into())
        ])
    );
    assert_eq!(map.get("REACHED"), Some(&Ps::from("start")));
    assert_eq!(map.get("missing"), None);
}

#[test]
fn test_set_content_writes_a_bom_and_a_line_end() {
    let dir = std::env::temp_dir().join(format!("thoron-ps-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("results.json");
    std::fs::write(&file, "an older, longer text").unwrap();
    set_content_utf8(&file, "{\r\n    \"done\":  true\r\n}").unwrap();
    assert_eq!(
        std::fs::read(&file).unwrap(),
        b"\xef\xbb\xbf{\r\n    \"done\":  true\r\n}\r\n"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
