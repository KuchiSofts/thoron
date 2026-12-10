// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser codec-check`: the parts of the check that do not need a browser.

use thoron_common::pyjson::{json, Map, Value};
use thoron_qa::py;

use crate::codec_check as cc;

const GPU_TEXT: &str = concat!(
    "Sandboxed :trueGPU0                            :VENDOR= 0x10de, DEVICE=0x0001 [a card], SUBSYS=0x1, ",
    "REV=161, LUID={0,176604174}, DRIVER_VENDOR=NVIDIA, DRIVER_VERSION=32 *ACTIVE*GPU1                    ",
    "        :VENDOR= 0x1002, DEVICE=0x0002 [other], SUBSYS=0x2, REV=193, LUID={0,112457}, DRIVER_VERSION=32",
    "GPU2                            :VENDOR= 0x1414, DEVICE=0x008c [software], LUID={0,112334}, ",
    "DRIVER_VERSION=10Optimus                         :false"
);

#[test]
fn test_the_adapters_chrome_gpu_lists() {
    let found = cc::adapters(GPU_TEXT);
    let seen: Vec<(String, String, bool)> = found
        .iter()
        .map(|a| (py::str(&a["vendor"]), py::str(&a["luid"]), a["active"] == json!(true)))
        .collect();
    assert_eq!(
        seen,
        [
            ("NVIDIA".to_string(), "0,176604174".to_string(), true),
            ("AMD".to_string(), "0,112457".to_string(), false),
            ("Microsoft (software)".to_string(), "0,112334".to_string(), false),
        ]
    );
    // the model's name is never kept
    let all = Value::List(found.into_iter().map(Value::Map).collect());
    assert!(!py::repr(&all).contains("card"));
}

#[test]
fn test_the_decoder_from_the_media_domain() {
    let events = [
        json!({"method": "Media.playerPropertiesChanged", "params": {"properties": [
            {"name": "kVideoDecoderName", "value": "\"D3D11VideoDecoder\""},
            {"name": "kIsPlatformVideoDecoder", "value": "true"}]}}),
        json!({"method": "Page.loadEventFired", "params": {}}),
    ];
    let mut wanted = Map::new();
    wanted.insert("decoder".into(), json!("D3D11VideoDecoder"));
    wanted.insert("hardware".into(), json!(true));
    assert_eq!(cc::decoder_of(&events).unwrap(), wanted);
    assert_eq!(cc::decoder_of(&[]).unwrap(), Map::new());
}

fn with(changes: Value) -> Value {
    let mut good = json!({"total": 301, "dropped": 2, "bright": 127, "error": ""});
    for (k, v) in changes.as_object().unwrap() {
        good[k] = v.clone();
    }
    good
}

#[test]
fn test_what_a_clip_must_do() {
    let good = with(json!({}));
    let problems = |got: &Value| cc::clip_problems("x", got, 5.0, 1.0).unwrap();
    assert_eq!(problems(&good), Vec::<String>::new());
    assert!(problems(&with(json!({"dropped": 30})))[0].contains("dropped"));
    assert!(problems(&with(json!({"bright": 0.5})))[0].contains("black"));
    assert!(problems(&with(json!({"total": 40})))[0].contains("frames in"));
    assert!(problems(&with(json!({"error": "4 unsupported"})))[0].contains("failed"));
    assert!(problems(&Value::Null)[0].contains("could not be read"));
}

#[test]
fn test_the_clips_cover_the_codecs_of_the_reports() {
    let names: std::collections::BTreeSet<&str> = cc::MEDIA
        .iter()
        .map(|(pattern, ..)| pattern.split('-').next().unwrap())
        .collect();
    assert_eq!(names, ["h264", "hevc", "hevc10", "av1", "vp9"].into_iter().collect());
    let sizes: Vec<&str> = cc::SIZES.iter().map(|(size, _)| *size).collect();
    assert_eq!(sizes, ["1920x1080", "3840x2160"]);
}

/// What the page said of another shape ends as Python 3.12 ended it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    let shown = |r: Result<Value, thoron_qa::error::Error>| r.map(|v| thoron_qa::py::compact(&v)).map_err(|e| e.line());
    assert_eq!(
        shown(cc::clip_problems("x", &json!(0), 5.0, 1.0).map(|p| json!(p))),
        Ok("[\"x: the page could not be read\"]".into())
    );
    assert_eq!(
        shown(cc::clip_problems("x", &json!([]), 5.0, 1.0).map(|p| json!(p))),
        Ok("[\"x: the page could not be read\"]".into())
    );
    assert_eq!(
        shown(cc::clip_problems("x", &json!([1]), 5.0, 1.0).map(|p| json!(p))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(cc::clip_problems("x", &json!({"total": "a"}), 5.0, 1.0).map(|p| json!(p))),
        Err("TypeError: '<' not supported between instances of 'str' and 'float'".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301, "dropped": null, "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Err("TypeError: unsupported operand type(s) for *: 'NoneType' and 'int'".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301, "dropped": "x", "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Err("TypeError: unsupported operand type(s) for /: 'str' and 'int'".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301, "dropped": [1], "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Err("TypeError: unsupported operand type(s) for /: 'list' and 'int'".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301, "dropped": 2, "bright": null, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Err("TypeError: '<' not supported between instances of 'NoneType' and 'int'".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301, "dropped": 2, "bright": 127, "error": [1]}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Ok("[\"x: the video failed ([1])\"]".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 301.5, "dropped": true, "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Ok("[]".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": true, "dropped": 1, "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Ok("[\"x: True frames in 5 s, not about 300\",\"x: 1 of True frames dropped (100.0 %)\"]".into())
    );
    assert_eq!(
        shown(
            cc::clip_problems(
                "x",
                &json!({"total": 0, "dropped": 2, "bright": 127, "error": ""}),
                5.0,
                1.0
            )
            .map(|p| json!(p))
        ),
        Ok("[\"x: 0 frames in 5 s, not about 300\"]".into())
    );
    assert_eq!(
        shown(cc::clip_problems("x", &json!({"total": 290, "dropped": 9, "bright": 7.25}), 5.0, 1.0).map(|p| json!(p))),
        Ok("[\"x: 9 of 290 frames dropped (3.1 %)\",\"x: the picture is black (brightness 7.2)\"]".into())
    );
    assert_eq!(
        shown(
            cc::decoder_of(
                json!([{"method": "Media.playerPropertiesChanged", "params": []}])
                    .as_array()
                    .unwrap()
            )
            .map(Value::Map)
        ),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        shown(
            cc::decoder_of(
                json!([{"method": "Media.playerPropertiesChanged", "params": {"properties": 5}}])
                    .as_array()
                    .unwrap()
            )
            .map(Value::Map)
        ),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        shown(cc::decoder_of(json!([5]).as_array().unwrap()).map(Value::Map)),
        Err("AttributeError: 'int' object has no attribute 'get'".into())
    );
    assert_eq!(shown(cc::decoder_of(json!([{"method": "Media.playerPropertiesChanged", "params": {"properties": [{"name": "kVideoDecoderName", "value": null}, "x"]}}]).as_array().unwrap()).map(Value::Map)), Err("AttributeError: 'str' object has no attribute 'get'".into()));
}
