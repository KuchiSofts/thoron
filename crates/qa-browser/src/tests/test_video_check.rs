// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser video-check`: the video check's own judgement; playing the clips needs a build and
//! ffmpeg.

use thoron_common::pyjson::{json, Map, Value};

use crate::video_check as vc;

fn results(items: Value) -> Map {
    items.as_object().unwrap().clone()
}

#[test]
fn test_a_clip_that_plays_to_its_end_and_drops_little_passes() {
    let found = vc::problems(&results(json!({
        "a.mp4": {"how": "ended", "frames": 240, "dropped": 1},
        "tone.mp3": {"how": "ended", "frames": null, "dropped": null}
    })))
    .unwrap();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn test_an_error_a_stall_and_dropped_frames_fail() {
    let found = vc::problems(&results(json!({
        "a.mp4": {"how": "error", "error": "DEMUXER_ERROR_NO_SUPPORTED_STREAMS"},
        "b.webm": {"how": "timeout", "error": ""},
        "c.mp4": {"how": "ended", "frames": 240, "dropped": 12}
    })))
    .unwrap();
    assert_eq!(found.len(), 3);
    assert!(found[0].contains("DEMUXER_ERROR_NO_SUPPORTED_STREAMS"));
    assert!(found[2].contains("dropped 12 of 240 frames (5.0 %)"), "{}", found[2]);
}

#[test]
fn test_every_format_the_page_promises_is_in_the_check() {
    let names: Vec<&str> = vc::CLIPS
        .iter()
        .map(|(n, ..)| *n)
        .chain(vc::AUDIO.iter().map(|(n, ..)| *n))
        .chain(vc::FOUR_K.iter().map(|(n, ..)| *n))
        .collect();
    for part in [
        "h264",
        "hevc",
        "hevc10",
        "av1",
        "vp9",
        "vp9-10bit",
        "vp8",
        ".mp3",
        ".flac",
        "opus",
        "vorbis",
        ".m4a",
        ".wav",
        "4k60",
    ] {
        assert!(names.iter().any(|n| n.contains(part)), "{part}");
    }
    let clips: Vec<&str> = vc::CLIPS.iter().map(|(n, ..)| *n).collect();
    assert!(vc::MSE.iter().all(|m| clips.contains(m)));
}

/// A clip's answer the page's own script never gives, printed and judged as Python 3.12 did (its words recorded).
#[test]
fn test_an_answer_of_another_shape_fails_as_python_failed() {
    let line = |r: Value| vc::line("a.mp4", &r).map_err(|e| e.line());
    assert_eq!(
        line(json!("ok")),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(json!({"how": "ended", "powerEfficient": [1]})),
        Err("TypeError: unhashable type: 'list'".into())
    );
    assert_eq!(
        line(json!({"how": "ended", "powerEfficient": "x"})),
        Err("KeyError: 'x'".into())
    );
    assert_eq!(
        line(json!({"how": [1]})),
        Err("TypeError: unsupported format string passed to list.__format__".into())
    );
    assert_eq!(
        line(json!({"how": 1})).unwrap(),
        format!("{:22} {:>9} {:16} {:4} ", "a.mp4", "1", "", "")
    );
    let judged = |r: Value| vc::problems(&results(json!({"a.mp4": r}))).map_err(|e| e.line());
    assert_eq!(
        judged(json!(1.5)),
        Err("AttributeError: 'float' object has no attribute 'get'".into())
    );
    assert_eq!(
        judged(json!({"how": "ended", "frames": "x", "dropped": 2})),
        Err("TypeError: unsupported operand type(s) for /: 'int' and 'str'".into())
    );
    assert_eq!(
        judged(json!({"how": "ended", "frames": 5, "dropped": {"a": 1}})),
        Err("TypeError: unsupported operand type(s) for *: 'int' and 'dict'".into())
    );
}
