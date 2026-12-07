// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-power-check`: native ad blocking, its own switch for every site: the
//! offline check (ROADMAP P5.70).

use thoron_common::pyjson::{json, Value};

use crate::adblock_power_check as pc;

fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    for (k, v) in changes.as_object().unwrap() {
        out[k] = v.clone();
    }
    out
}

#[test]
fn test_page() {
    assert_eq!(
        pc::page_problems("on", &json!({"banner": "none", "asked": 0}), true),
        Vec::<String>::new()
    );
    assert_eq!(
        pc::page_problems("off", &json!({"banner": "block", "asked": 1}), false),
        Vec::<String>::new()
    );
    assert_eq!(
        pc::page_problems("on", &json!({"banner": "block", "asked": 1}), true).len(),
        2
    );
    assert_eq!(
        pc::page_problems("off", &json!({"banner": "none", "asked": 0}), false).len(),
        2
    );
    assert_eq!(
        pc::page_problems("off", &json!({"banner": "none", "asked": 0}), false)[0],
        "off: the image was not asked for, blocking is still on ({'banner': 'none', 'asked': 0})"
    );
}

#[test]
fn test_settings() {
    let on = json!({"blocking": true, "state": "Thoron adblock is on for every site."});
    assert_eq!(
        pc::settings_problems("back", &on, true, "Thoron adblock is on"),
        Vec::<String>::new()
    );
    assert_eq!(
        pc::settings_problems("off", &on, false, "Thoron adblock is off").len(),
        2
    );
    // a missing answer is not "on"
    assert_eq!(pc::settings_problems("kept", &json!({}), true, "").len(), 1);
    assert_eq!(
        pc::settings_problems("kept", &json!({}), true, ""),
        ["kept: chrome://adblock has blocking None, not True"]
    );
}

#[test]
fn test_menu() {
    let on = json!({"pill": "On", "pressed": "true", "pause": true, "state": ""});
    assert_eq!(pc::menu_problems("menu", &on, true, false), Vec::<String>::new());
    assert_eq!(
        pc::menu_problems("menu", &with(&on, json!({"pause": false})), true, true),
        Vec::<String>::new()
    );
    let off = json!({"pill": "Off", "pressed": "false", "pause": true,
                     "state": "Thoron adblock is off for every site."});
    assert_eq!(pc::menu_problems("menu", &off, false, false), Vec::<String>::new());
    assert_eq!(
        pc::menu_problems(
            "menu",
            &with(&off, json!({"state": "Blocking is on for this site."})),
            false,
            false
        )
        .len(),
        1
    );
    assert_eq!(pc::menu_problems("menu", &off, true, false).len(), 1);
    assert_eq!(
        pc::menu_problems("menu", &off, true, false),
        ["menu: the menu's switch shows 'Off' (false)"]
    );
}

#[test]
fn test_while() {
    assert_eq!(
        pc::while_problems(Some(&json!(1_000_060_000i64)), 1_000_000_000.0),
        Vec::<String>::new()
    );
    assert_eq!(pc::while_problems(Some(&json!(-1)), 1_000_000_000.0).len(), 1);
    assert_eq!(
        pc::while_problems(Some(&json!(1_000_000_000i64 + 600_000)), 1_000_000_000.0).len(),
        1
    );
    assert_eq!(pc::while_problems(None, 1_000_000_000.0).len(), 1);
    assert_eq!(
        pc::while_problems(None, 1_000_000_000.0),
        ["while: it comes back on at None, not about a minute from now"]
    );
}

#[test]
fn test_the_page_has_what_the_rules_name() {
    assert!(pc::PAGE.contains(&format!("http://{}/ad.png", pc::AD_HOST)));
    assert!(pc::PAGE.contains("class=\"banner\""));
    assert!(pc::FILTERS.contains(&format!("||{}^", pc::AD_HOST)));
    assert!(pc::PNG.starts_with(b"\x89PNG"));
    let hex: String = pc::PNG.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "89504e470d0a1a0a0000000d4948445200000001000000010806000000\
         1f15c4890000000d4944415478da63f8ffff3f0005fe02fea7d6a5ff0000000049454e44ae426082"
    );
}

#[test]
fn the_message_script_is_the_python_checks() {
    assert_eq!(
        pc::call_script("setBlocking", &json!([false, 1])),
        "(async () => { const {sendWithPromise} = await import('chrome://resources/js/cr.js'); \
         return JSON.stringify(await sendWithPromise(\"setBlocking\", ...[false, 1])); })()"
    );
}
