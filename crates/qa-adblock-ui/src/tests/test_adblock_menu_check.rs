// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-menu-check`: native ad blocking, the toolbar menu and the element picker:
//! the offline check (ROADMAP P5.31).

use thoron_common::pyjson::{json, Value};

use crate::adblock_menu_check as mc;

/// `dict(base, **changes)`.
fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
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

fn good_menu() -> Value {
    json!({"site": mc::PAGE_HOST, "power": "true", "pageCount": 1, "sites": [["ads.example", 1]],
           "share": "(25%)", "domains": "1 of 2"})
}

#[test]
fn test_the_menu_must_name_the_site_and_count_the_ad() {
    let good = good_menu();
    assert_eq!(mc::menu_problems(&good, "ads.example").unwrap(), Vec::<String>::new());
    let found = mc::menu_problems(&with(&good, json!({"pageCount": 0, "sites": []})), "ads.example").unwrap();
    assert_eq!(found.len(), 2);
    let found = mc::menu_problems(&with(&good, json!({"site": "other.test"})), "ads.example").unwrap();
    assert!(found[0].contains("names"));
    let found = mc::menu_problems(&with(&good, json!({"share": "", "domains": "2 of 2"})), "ads.example").unwrap();
    assert_eq!(found.len(), 2);
}

#[test]
fn test_each_switch_has_its_effect_and_only_while_on() {
    let on = json!({"fonts": {"font": false}, "media": {"sound": "error"}, "cosmetic": {"generic": "shown"},
                    "power": {"ad": true}, "3p-script": {"3p-script": false}, "3p-frame": {"3p-frame": false}});
    let off = json!({"fonts": {"font": true}, "media": {"sound": "loaded"}, "cosmetic": {"generic": "hidden"},
                     "power": {"ad": false}, "3p-script": {"3p-script": true}, "3p-frame": {"3p-frame": true}});
    for name in &on
        .as_object()
        .unwrap()
        .keys()
        .map(|k| k.to_string_lossy())
        .collect::<Vec<_>>()
    {
        assert_eq!(
            mc::switch_problems(name, true, &on[name]).unwrap(),
            Vec::<String>::new(),
            "{name}"
        );
        assert_eq!(
            mc::switch_problems(name, false, &off[name]).unwrap(),
            Vec::<String>::new(),
            "{name}"
        );
        assert!(
            !mc::switch_problems(name, true, &off[name]).unwrap().is_empty(),
            "{name}"
        );
        assert!(
            !mc::switch_problems(name, false, &on[name]).unwrap().is_empty(),
            "{name}"
        );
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
        mc::collapse_problems(&json!({"box": 0, "frame": 0})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        mc::collapse_problems(&json!({"box": 300, "frame": 0})).unwrap().len(),
        1
    );
    assert_eq!(mc::collapse_problems(&json!({})).unwrap().len(), 2);
}

#[test]
fn test_the_zapper_must_take_the_element_out() {
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": true, "locked": false})).unwrap(),
        Vec::<String>::new()
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": false, "kept": true, "locked": false}))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": false, "locked": false}))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        mc::zapper_problems(&json!({"zapped": true, "kept": true, "locked": true}))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_texts_the_problems_name_are_pythons() {
    let found = mc::menu_problems(&json!({"site": null, "share": "x", "domains": "3 of 2"}), "ads.example").unwrap();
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
        mc::collapse_problems(&json!({"box": 300})).unwrap(),
        [
            "the blocked ad image still takes 300 px",
            "the blocked ad frame still takes None px"
        ]
    );
    assert_eq!(
        mc::switch_problems("power", true, &json!({"ad": false})).unwrap(),
        ["with blocking off for the site, the ad host was not asked for"]
    );
    assert_eq!(
        mc::switch_problems("media", false, &json!({})).unwrap(),
        ["with Large media off, the sound is None"]
    );
}

/// What the menu and the page never give, judged as Python 3.12 judged it (its words recorded).
#[test]
fn test_answers_of_another_shape_end_as_python_ended() {
    use crate::adblock_menu_check::{menu_problems, PAGE_HOST};
    use thoron_common::pyjson::json;
    let line = |menu: thoron_common::pyjson::Value| menu_problems(&menu, PAGE_HOST).map_err(|e| e.line());
    assert_eq!(
        line(json!({"sites": 5})),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(
        line(json!({"sites": [["a"]]})),
        Err("ValueError: not enough values to unpack (expected 2, got 1)".into())
    );
    assert_eq!(
        line(json!({"sites": [[1, 2, 3]]})),
        Err("ValueError: too many values to unpack (expected 2)".into())
    );
    assert_eq!(
        line(json!([1])),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    // a text of two characters unpacks as a pair, a dict's keys are its items
    assert_eq!(line(json!({"sites": ["ab"]})).unwrap().len(), 5);
    assert_eq!(line(json!({"sites": {"ab": 1}})).unwrap().len(), 5);
    // Python's isdigit and int() take any Unicode decimal digits
    let fine = |d: &str| {
        !line(json!({"domains": d}))
            .unwrap()
            .iter()
            .any(|p| p.contains("domains connected"))
    };
    assert!(fine("\u{ff11} of \u{ff12}"));
    assert!(fine("1 of 2"));
    assert!(!fine("2 of 2"));
}
