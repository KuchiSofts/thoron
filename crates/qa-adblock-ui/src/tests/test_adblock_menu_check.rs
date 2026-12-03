// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_adblock_menu_check.py: native ad blocking, the toolbar menu and the element picker: the
//! offline check (ROADMAP P5.31).

use serde_json::{json, Value};

use crate::adblock_menu_check as mc;

const LISTS: &str = "! thoron-list: easylist
||xxxads.example^
||ads.example^
##.adsbygoogle
##.promo-card
";

/// `dict(base, **changes)`.
fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

#[test]
fn test_the_ad_host_and_a_generic_rule_come_from_easylist() {
    assert_eq!(mc::ad_host(LISTS).as_deref(), Some("ads.example"));
    assert_eq!(mc::generic_class(LISTS).as_deref(), Some("adsbygoogle"));
    assert_eq!(mc::generic_class("! thoron-list: easylist\n##.x:has(y)\n"), None);
}

#[test]
fn test_the_page_has_everything_the_steps_need() {
    let html = mc::page_html("ads.example", "adsbygoogle");
    for part in [
        "id=\"pick-target\"",
        "id=\"zap-me\"",
        "class=\"adsbygoogle\"",
        "http://ads.example/banner.gif",
        "/font.css",
        "/sound.wav",
        "window.report",
    ] {
        assert!(html.contains(part), "{part}");
    }
}

#[test]
fn test_the_sound_is_a_real_wav_larger_than_the_media_limit() {
    let data = mc::wav_bytes();
    assert_eq!(&data[..4], b"RIFF");
    assert_eq!(&data[8..16], b"WAVEfmt ");
    assert_eq!(
        u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize,
        data.len() - 8
    );
    assert!(data.len() > mc::MEDIA_LIMIT);
}

fn good_menu() -> Value {
    json!({"site": mc::PAGE_HOST, "power": "true", "pageCount": 1, "sites": [["ads.example", 1]],
           "share": "(25%)", "domains": "1 of 2"})
}

#[test]
fn test_the_menu_must_name_the_site_and_count_the_ad() {
    let good = good_menu();
    assert_eq!(mc::menu_problems(&good, "ads.example"), Vec::<String>::new());
    let found = mc::menu_problems(&with(&good, json!({"pageCount": 0, "sites": []})), "ads.example");
    assert_eq!(found.len(), 2);
    let found = mc::menu_problems(&with(&good, json!({"site": "other.test"})), "ads.example");
    assert!(found[0].contains("names"));
    let found = mc::menu_problems(&with(&good, json!({"share": "", "domains": "2 of 2"})), "ads.example");
    assert_eq!(found.len(), 2);
}

#[test]
fn test_each_switch_has_its_effect_and_only_while_on() {
    let on = json!({"fonts": {"font": false}, "media": {"sound": "error"}, "cosmetic": {"generic": "shown"},
                    "power": {"ad": true}, "3p-script": {"3p-script": false}, "3p-frame": {"3p-frame": false}});
    let off = json!({"fonts": {"font": true}, "media": {"sound": "loaded"}, "cosmetic": {"generic": "hidden"},
                     "power": {"ad": false}, "3p-script": {"3p-script": true}, "3p-frame": {"3p-frame": true}});
    for name in on.as_object().unwrap().keys() {
        assert_eq!(
            mc::switch_problems(name, true, &on[name]),
            Vec::<String>::new(),
            "{name}"
        );
        assert_eq!(
            mc::switch_problems(name, false, &off[name]),
            Vec::<String>::new(),
            "{name}"
        );
        assert!(!mc::switch_problems(name, true, &off[name]).is_empty(), "{name}");
        assert!(!mc::switch_problems(name, false, &on[name]).is_empty(), "{name}");
    }
}

#[test]
fn test_the_picker_must_add_a_rule_for_the_site_that_hides_the_element() {
    let mine = format!("! mine\n{}##.promo-card\n", mc::PAGE_HOST);
    assert_eq!(mc::picker_problems(&mine, &json!("hidden")), Vec::<String>::new());
    let found = mc::picker_problems("", &json!("shown"));
    assert_eq!(found.len(), 2);
    let found = mc::picker_problems("other.test##.promo-card\n", &json!("hidden"));
    assert!(found[0].contains("no rule"));
}

#[test]
fn test_blocked_ads_must_take_no_space() {
    assert_eq!(
        mc::collapse_problems(&json!({"box": 0, "frame": 0})),
        Vec::<String>::new()
    );
    assert_eq!(mc::collapse_problems(&json!({"box": 300, "frame": 0})).len(), 1);
    assert_eq!(mc::collapse_problems(&json!({})).len(), 2);
}

#[test]
fn test_the_zapper_must_take_the_element_out() {
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": true, "locked": false})),
        Vec::<String>::new()
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": false, "kept": true, "locked": false})).len(),
        1
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": false, "locked": false})).len(),
        1
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": true, "locked": true})).len(),
        1
    );
}

#[test]
fn the_texts_the_problems_name_are_pythons() {
    let found = mc::menu_problems(&json!({"site": null, "share": "x", "domains": "3 of 2"}), "ads.example");
    assert_eq!(
        found,
        [
            "the menu names None, not menu-check.test",
            "the menu counts nothing blocked on the page",
            "the menu does not list ads.example",
            "the menu shows no share blocked ('x')",
            "the menu's domains connected read '3 of 2'",
        ]
    );
    assert_eq!(
        mc::collapse_problems(&json!({"box": 300})),
        [
            "the blocked ad image still takes 300 px",
            "the blocked ad frame still takes None px"
        ]
    );
    assert_eq!(
        mc::switch_problems("power", true, &json!({"ad": false})),
        ["with blocking off for the site, the ad host was not asked for"]
    );
    assert_eq!(
        mc::switch_problems("media", false, &json!({})),
        ["with Large media off, the sound is None"]
    );
}
