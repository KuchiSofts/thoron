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
    assert!(
        settings_problems(&[json!(menu)], &[json!(menu), json!(format!("{menu}#manage"))])
            .unwrap()
            .is_empty()
    );
    for tab in TABS {
        let address = json!(format!("{menu}#manage/{tab}"));
        assert!(settings_problems(&[json!(menu)], &[json!(menu), address.clone()])
            .unwrap()
            .is_empty());
        let before = [json!(menu), address];
        assert!(!settings_problems(&before, &before).unwrap().is_empty());
    }
    assert!(!settings_problems(&[json!(menu)], &[json!(menu)]).unwrap().is_empty());
}

#[test]
fn settings_can_reuse_a_tab_but_must_not_duplicate_it() {
    let menu = thoron_qa::mail_check::MENU_URL;
    let settings = json!(format!("{menu}#manage"));
    let alerts = json!(format!("{menu}#manage/alerts"));
    let before = [json!(menu), alerts.clone()];
    assert!(settings_problems(&[json!(menu)], std::slice::from_ref(&settings))
        .unwrap()
        .is_empty());
    assert!(settings_problems(&before, &[json!(menu), settings.clone()])
        .unwrap()
        .is_empty());
    for extra in [alerts, settings.clone()] {
        assert!(!settings_problems(&before, &[json!(menu), settings.clone(), extra])
            .unwrap()
            .is_empty());
    }
}

#[test]
fn settings_counts_only_page_targets() {
    let menu = thoron_qa::mail_check::MENU_URL;
    let settings = format!("{menu}#manage");
    let targets = json!([
        {"type": "page", "url": menu},
        {"type": "worker", "url": settings},
        {"url": settings},
        {"type": "page"}
    ]);
    let urls = page_urls(&targets).unwrap();
    assert_eq!(urls, [json!(menu)]);
    assert!(!settings_problems(&[json!(menu)], &urls).unwrap().is_empty());
}

#[test]
fn settings_rejects_lookalike_addresses_without_listing_other_tabs() {
    let menu = thoron_qa::mail_check::MENU_URL;
    for other in [
        json!("https://example.org/private#manage"),
        json!(format!("{menu}#manage-add")),
        json!(format!("{menu}#management")),
        json!(format!("{menu}#manage/private")),
        json!(format!("{menu}#manage/alerts/private")),
        json!(["#manage"]),
        json!({"#manage": true}),
        json!(5),
    ] {
        let found = settings_problems(&[json!(menu)], &[json!(menu), other]).unwrap();
        assert!(!found.is_empty());
        assert!(!found.join(" ").contains("private"));
    }
    let settings = json!(format!("{menu}#manage"));
    assert!(!settings_problems(&[], &[settings]).unwrap().is_empty());
}

#[test]
fn test_each_address_once() {
    let rows = |list: &[&str]| Value::List(list.iter().map(|e| json!(e)).collect::<Vec<_>>());
    assert!(
        list_problems(&rows(&[A, B, LISTED]), &json!(format!("{A}\n{B}\n{LISTED}")))
            .unwrap()
            .is_empty()
    );
    assert!(
        !list_problems(&rows(&[A, B, LISTED, A]), &json!(format!("{A}\n{B}\n{LISTED}")))
            .unwrap()
            .is_empty()
    );
    // shown twice
    assert_eq!(
        list_problems(&rows(&[A, B, LISTED]), &json!(format!("{A}\n{B}\n{LISTED}\n{A}"))).unwrap(),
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

/// Sound counts, the page's state and the list of another shape are judged as Python 3.12
/// judged them (its words recorded): a float count is subtracted, a text count is Python's TypeError.
#[test]
fn test_answers_of_another_shape_are_judged_as_python_judged() {
    let line = |r: Result<Vec<String>, thoron_qa::error::Error>| r.map_err(|e| e.line());
    let good = json!({"sounds": 2.0, "sound": {"accounts": {A: "off", B: "pop"}, "last": "pop", "held": 1.0,
                      "lastQuiet": "account"}});
    assert_eq!(
        line(own_problems(&json!({"sounds": 1, "sound": {}}), &good)),
        Ok(vec![])
    );
    assert_eq!(
        line(own_problems(
            &json!({"sounds": "1", "sound": {}}),
            &json!({"sounds": 2, "sound": {}})
        )),
        Err("TypeError: unsupported operand type(s) for -: 'int' and 'str'".into())
    );
    assert_eq!(
        line(own_problems(&json!({"sound": [1]}), &json!({}))),
        Err("AttributeError: 'list' object has no attribute 'get'".into())
    );
    assert_eq!(
        line(quiet_problems(
            &json!({"sound": {"held": 0}, "sounds": 1}),
            &json!({"sound": {"held": 2, "lastQuiet": "hours"}, "sounds": 1}),
            &json!({"sounds": 3.5})
        )),
        Ok(vec!["quiet: without quiet hours 2.5 sound(s), not 2".to_string()])
    );
    assert_eq!(
        line(quiet_problems(&json!({}), &json!({"sound": "x"}), &json!({}))),
        Err("AttributeError: 'str' object has no attribute 'get'".into())
    );
    let all = json!([A, B, LISTED]);
    assert_eq!(
        line(list_problems(&json!("abc"), &json!(A))),
        Ok(vec![
            "one list: the list holds abc, not each of ['carol@example.com', 'dave@example.org', 'erin@example.net'] \
             once"
                .to_string(),
            "one list: dave@example.org shows 0 times on the page, not once".to_string(),
            "one list: erin@example.net shows 0 times on the page, not once".to_string(),
        ])
    );
    assert_eq!(
        line(list_problems(&json!(5), &json!(""))),
        Err("TypeError: 'int' object is not iterable".into())
    );
    assert_eq!(line(list_problems(&all, &all)), Ok(vec![]));
    assert_eq!(
        line(list_problems(&all, &json!({}))),
        Err("AttributeError: 'dict' object has no attribute 'count'".into())
    );
}
