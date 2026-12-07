// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail mail-settings-check`: the check's verdicts (ROADMAP P5.82); the browser itself is
//! driven only by the check.

use thoron_common::pyjson::{json, Map, Value};

use super::with;
use crate::mail_settings_check::*;

fn sound(more: &[(&str, Value)]) -> Value {
    let mut out = json!({"names": MADE, "name": "bell", "volume": 40, "held": 0, "last": "", "lastQuiet": ""});
    for (k, v) in more {
        out[*k] = v.clone();
    }
    out
}

fn good_tabs() -> Value {
    let mut out = json!({"tabs": TABS});
    for name in TABS {
        out[name] = json!([format!("tab-{name}")]);
    }
    out["address"] = json!("#manage/backup");
    out["reloaded"] = json!(["tab-alerts"]);
    out
}

#[test]
fn test_five_tabs_each_with_its_part() {
    assert!(tabs_problems(&good_tabs()).is_empty());
}

#[test]
fn test_what_is_wrong() {
    let good = good_tabs();
    assert_eq!(
        tabs_problems(&with(&good, &[("counting", json!(["tab-counting", "tab-display"]))])),
        ["tabs: with counting chosen, the parts shown are ['tab-counting', 'tab-display']"]
    );
    assert_eq!(
        tabs_problems(&with(&good, &[("address", json!("#manage"))])),
        ["tabs: the address does not keep the tab: '#manage'"]
    );
    assert!(!tabs_problems(&with(&good, &[("reloaded", json!(["tab-accounts"]))])).is_empty());
    assert!(!tabs_problems(&with(&good, &[("tabs", json!(TABS[..4]))])).is_empty());
}

#[test]
fn test_the_settings_button_opens_the_page() {
    let menu = "chrome://mail-notifier.top-chrome/";
    assert!(settings_problems(&[json!(menu)], &[json!(menu), json!(format!("{menu}#manage"))]).is_empty());
    assert_eq!(
        settings_problems(&[json!(menu)], &[json!(menu)]),
        ["settings: the menu's Settings button opened no page (tabs: ['chrome://mail-notifier.top-chrome/'])"]
    );
}

#[test]
fn test_each_address_once() {
    let rows = |list: &[&str]| list.iter().map(|e| json!(e)).collect::<Vec<_>>();
    assert!(list_problems(&rows(&[A, B, LISTED]), &format!("{A}\n{B}\n{LISTED}"))
        .unwrap()
        .is_empty());
    assert!(
        !list_problems(&rows(&[A, B, LISTED, A]), &format!("{A}\n{B}\n{LISTED}"))
            .unwrap()
            .is_empty()
    );
    // shown twice
    assert_eq!(
        list_problems(&rows(&[A, B, LISTED]), &format!("{A}\n{B}\n{LISTED}\n{A}")).unwrap(),
        ["one list: carol@example.com shows 2 times on the page, not once"]
    );
}

fn heard() -> Map {
    std::iter::once("system")
        .chain(MADE)
        .map(|n| (n.to_string(), json!(n)))
        .collect()
}

#[test]
fn test_every_sound_plays_and_the_choice_is_kept() {
    let state = json!({"sound": sound(&[])});
    assert!(sounds_problems(&state, &heard(), &sound(&[])).unwrap().is_empty());
    let fewer = json!({"sound": sound(&[("names", json!(MADE[..9]))])});
    assert!(!sounds_problems(&fewer, &heard(), &sound(&[])).unwrap().is_empty());
    let mut other = heard();
    other.insert("pop".into(), json!("system"));
    assert_eq!(
        sounds_problems(&state, &other, &sound(&[])).unwrap(),
        ["sounds: asked to play pop, the last sound was 'system'"]
    );
    assert_eq!(
        sounds_problems(&state, &heard(), &sound(&[("volume", json!(70))])).unwrap(),
        ["sounds: the sound chosen is kept as ('bell', 70), not ('bell', 40)"]
    );
}

#[test]
fn test_an_account_with_no_sound_stays_quiet() {
    let before = json!({"sounds": 3, "sound": sound(&[("held", json!(1))])});
    let after = json!({"sounds": 4, "sound": sound(&[("held", json!(2)), ("last", json!("pop")),
                                                      ("lastQuiet", json!("account")),
                                                      ("accounts", json!({A: "off", B: "pop"}))])});
    assert!(own_problems(&before, &after).unwrap().is_empty());
    assert!(!own_problems(&before, &with(&after, &[("sounds", json!(5))]))
        .unwrap()
        .is_empty());
    let unheld = json!({"sounds": 4, "sound": sound(&[("held", json!(1)), ("last", json!("pop")),
                                                       ("accounts", json!({A: "off", B: "pop"}))])});
    assert_eq!(
        own_problems(&before, &unheld).unwrap(),
        ["own sound: 0 sound(s) held, for ''; not one, for the account"]
    );
}

#[test]
fn test_quiet_hours() {
    let before = json!({"sounds": 4, "notices": 2, "sound": sound(&[("held", json!(2))])});
    let during =
        json!({"sounds": 4, "notices": 2, "sound": sound(&[("held", json!(4)), ("lastQuiet", json!("hours"))])});
    let after = json!({"sounds": 6, "notices": 4, "sound": sound(&[("held", json!(4))])});
    assert!(quiet_problems(&before, &during, &after).unwrap().is_empty());
    assert!(
        !quiet_problems(&before, &with(&during, &[("sounds", json!(5))]), &after)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        quiet_problems(&before, &with(&during, &[("notices", json!(3))]), &after).unwrap(),
        ["quiet: in quiet hours a notice was shown"]
    );
    assert!(
        !quiet_problems(&before, &during, &with(&after, &[("sounds", json!(4))]))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_the_backup_holds_the_sound() {
    let good = json!({"settings": {"sound": {"name": "bell", "volume": 40, "accounts": {A: "off", B: "pop"},
                                             "quietFullscreen": true, "quietInFront": true, "quietFrom": -1,
                                             "quietTo": -1}}});
    assert!(backup_problems(&thoron_qa::py::compact(&good)).unwrap().is_empty());
    let mut partial = good.clone();
    partial["settings"]["sound"].as_object_mut().unwrap().remove("quietTo");
    assert_eq!(
        backup_problems(&thoron_qa::py::compact(&partial)).unwrap(),
        ["backup: the quiet rules are not in it (['accounts', 'name', 'quietFrom', 'quietFullscreen', 'quietInFront', \
          'volume'])"]
    );
    assert_eq!(backup_problems("not json").unwrap(), ["backup: the backup is not JSON"]);
}

#[test]
fn test_the_tabs_script_is_the_python_check_s() {
    assert_eq!(
        crate::texts::TAB_SCRIPT,
        "(async () => {\n  const shown = () => [...document.querySelectorAll('#page .panel')].filter((p) => \
         !p.hidden).map((p) => p.id);\n  const tabs = [...document.querySelectorAll('#tabs [role=tab]')];\n  const out \
         = {tabs: tabs.map((tab) => tab.dataset.tab)};\n  for (const tab of tabs) {\n    tab.click();\n    await new \
         Promise((done) => setTimeout(done, 150));\n    out[tab.dataset.tab] = shown();\n  }\n  out.address = \
         location.hash;\n  return JSON.stringify(out);\n})()"
    );
}
