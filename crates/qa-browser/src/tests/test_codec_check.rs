// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser codec-check`: the parts of the check that do not need a browser.

use serde_json::{json, Map, Value};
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
    let all = Value::Array(found.into_iter().map(Value::Object).collect());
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
    assert_eq!(cc::decoder_of(&events), wanted);
    assert_eq!(cc::decoder_of(&[]), Map::new());
}

fn with(changes: Value) -> Map<String, Value> {
    let mut good = json!({"total": 301, "dropped": 2, "bright": 127, "error": ""});
    for (k, v) in changes.as_object().unwrap() {
        good[k] = v.clone();
    }
    good.as_object().unwrap().clone()
}

#[test]
fn test_what_a_clip_must_do() {
    let good = with(json!({}));
    assert_eq!(cc::clip_problems("x", Some(&good), 5.0, 1.0), Vec::<String>::new());
    assert!(cc::clip_problems("x", Some(&with(json!({"dropped": 30}))), 5.0, 1.0)[0].contains("dropped"));
    assert!(cc::clip_problems("x", Some(&with(json!({"bright": 0.5}))), 5.0, 1.0)[0].contains("black"));
    assert!(cc::clip_problems("x", Some(&with(json!({"total": 40}))), 5.0, 1.0)[0].contains("frames in"));
    assert!(cc::clip_problems("x", Some(&with(json!({"error": "4 unsupported"}))), 5.0, 1.0)[0].contains("failed"));
    assert!(cc::clip_problems("x", None, 5.0, 1.0)[0].contains("could not be read"));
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
