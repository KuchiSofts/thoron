// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-advanced-check`: native ad blocking, the last of uBlock Origin's
//! settings: the offline check (ROADMAP P5.46).

use std::path::Path;

use thoron_common::pyjson::json;

use crate::adblock_advanced_check as ac;

#[test]
fn test_each_step_as_wanted() {
    assert_eq!(ac::autoupdate_problems(0, &json!(false), 3), Vec::<String>::new());
    assert_eq!(
        ac::grid_problems(&[json!(true), json!(false), json!(true)]),
        Vec::<String>::new()
    );
    assert_eq!(
        ac::media_problems(&json!("error"), &json!("loaded")),
        Vec::<String>::new()
    );
    assert_eq!(
        ac::saved_problems(&json!({"auto-update": false, "media-kb": 200})).unwrap(),
        Vec::<String>::new()
    );
}

#[test]
fn test_what_differs_is_named() {
    assert_eq!(ac::autoupdate_problems(2, &json!(true), 0).len(), 3);
    assert_eq!(ac::grid_problems(&[json!(true), json!(true), json!(true)]).len(), 1);
    assert_eq!(ac::media_problems(&json!("loaded"), &json!("error")).len(), 2);
    assert_eq!(ac::saved_problems(&json!({"auto-update": true})).unwrap().len(), 2);
}

#[test]
fn test_the_sound_is_between_the_two_sizes() {
    assert!(50 < ac::sound_kb() && ac::sound_kb() < 200, "{}", ac::sound_kb());
    assert!(ac::page_html().contains("src=\"/sound.wav\""));
}

#[test]
fn the_texts_are_pythons() {
    assert_eq!(
        ac::grid_problems(&[json!(true), json!(null)]),
        ["grid: the menu's grid was shown [True, None], not [True, False, True]"]
    );
    assert_eq!(
        ac::autoupdate_problems(1, &json!(null), 0),
        [
            "autoupdate: 1 list(s) downloaded on their own with auto-update off",
            "autoupdate: the setting reads None, not off",
            "autoupdate: \"Update now\" downloaded nothing"
        ]
    );
    assert_eq!(
        ac::media_problems(&json!("loaded"), &json!("error")),
        [
            "media: at 50 kB the 86 kB sound is 'loaded', not blocked",
            "media: at 200 kB the 86 kB sound is 'error', not loaded"
        ]
    );
    let args = ac::launch_command(Path::new("b.exe"), Path::new("p"), 8123);
    assert!(args.contains(&"--thoron-adblock-lists-url-for-testing=http://127.0.0.1:8123/lists/".to_string()));
    assert!(args.contains(
        &"--host-resolver-rules=MAP advanced-check.test 127.0.0.1:8123, MAP * ~NOTFOUND, EXCLUDE 127.0.0.1".to_string()
    ));
}

/// An options.json that holds no object ends the check as Python 3.12 ended it (its words recorded).
#[test]
fn test_options_of_another_shape_end_as_python_ended() {
    assert_eq!(
        ac::saved_problems(&json!([])).map_err(|e| e.line()),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
}
