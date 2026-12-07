// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser video-check`: the video check's own judgement; playing the clips needs a build and
//! ffmpeg.

use serde_json::{json, Map, Value};

use crate::video_check as vc;

fn results(items: Value) -> Map<String, Value> {
    items.as_object().unwrap().clone()
}

#[test]
fn test_a_clip_that_plays_to_its_end_and_drops_little_passes() {
    let found = vc::problems(&results(json!({
        "a.mp4": {"how": "ended", "frames": 240, "dropped": 1},
        "tone.mp3": {"how": "ended", "frames": null, "dropped": null}
    })));
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn test_an_error_a_stall_and_dropped_frames_fail() {
    let found = vc::problems(&results(json!({
        "a.mp4": {"how": "error", "error": "DEMUXER_ERROR_NO_SUPPORTED_STREAMS"},
        "b.webm": {"how": "timeout", "error": ""},
        "c.mp4": {"how": "ended", "frames": 240, "dropped": 12}
    })));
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
