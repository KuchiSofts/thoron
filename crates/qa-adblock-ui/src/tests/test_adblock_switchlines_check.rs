// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-adblock-ui adblock-switchlines-check`: native ad blocking, uBlock Origin's switch lines in
//! My rules: the offline check (ROADMAP P5.58).

use serde_json::{json, Map, Value};

use crate::adblock_switchlines_check as sc;

#[test]
fn test_apply() {
    let ok = "Your rules are saved and in use. 10 switch lines were applied to the sites and the settings.";
    assert_eq!(sc::apply_problems(ok, sc::RULES), Vec::<String>::new());
    assert_eq!(
        sc::apply_problems(
            "Your rules are saved and in use.",
            &format!("{}{}", sc::RULES, sc::SWITCHES)
        )
        .len(),
        2
    );
}

#[test]
fn test_sites() {
    let mut switches: Vec<Value> = sc::WANT_SWITCHES
        .iter()
        .map(|(h, n)| json!({"host": h, "names": n}))
        .collect();
    let settings = json!({"block-csp-reports": true, "default-cosmetic": true});
    let sites = json!({"switches": switches.clone(), "javascript": [sc::JS_HOST]});
    assert_eq!(sc::sites_problems(&sites, &settings), Vec::<String>::new());
    assert_eq!(
        sc::sites_problems(&json!({"switches": [], "javascript": []}), &json!({})).len(),
        8
    );
    switches.push(json!({"host": "behind-the-scene", "names": ["-media"]}));
    let sites = json!({"switches": switches, "javascript": [sc::JS_HOST]});
    assert_eq!(sc::sites_problems(&sites, &settings).len(), 1);
    assert_eq!(
        sc::sites_problems(&json!({"switches": [], "javascript": []}), &json!({}))[0],
        "sites: popup-site.test has None, not ['popups']"
    );
}

#[test]
fn test_unknown() {
    let message = "These lines are not rules and are not used: no-popups: * true (here only for one site at a \
                   time) | no-csp-reports: csp-site.test true (here for every site only)";
    assert_eq!(sc::unknown_problems(message), Vec::<String>::new());
    assert_eq!(sc::unknown_problems("Your rules are saved and in use.").len(), 1);
}

#[test]
fn test_script_and_menu() {
    let titles = |js: &str, sub: &str| -> Map<String, Value> {
        let mut map = Map::new();
        map.insert(sc::JS_HOST.into(), json!(js));
        map.insert(sc::SUB_HOST.into(), json!(sub));
        map
    };
    assert_eq!(sc::script_problems(&titles("still", "still")), Vec::<String>::new());
    assert_eq!(sc::script_problems(&titles("ran", "still")).len(), 1);
    assert_eq!(sc::menu_problems(&json!("ran")), Vec::<String>::new());
    assert_eq!(sc::menu_problems(&json!("still")).len(), 1);
}

#[test]
fn test_export() {
    let text = format!("{}{}\n", sc::RULES, sc::WANT_EXPORT.join("\n"));
    assert_eq!(sc::export_problems(&text), Vec::<String>::new());
    assert_eq!(sc::export_problems(sc::RULES).len(), sc::WANT_EXPORT.len());
    assert_eq!(
        sc::export_problems(&format!("{text}no-scripting: behind-the-scene false\n")).len(),
        1
    );
}

#[test]
fn test_the_text_is_as_ublock_origin_writes_it() {
    for line in sc::SWITCHES.lines() {
        let words: Vec<String> = line.replace(':', "").split_whitespace().map(String::from).collect();
        assert_eq!(words.len(), 3, "{line}");
        let (name, value) = (&words[0], &words[2]);
        assert!(
            name.starts_with("no-") && (value == "true" || value == "false"),
            "{line}"
        );
    }
}

#[test]
fn the_scripts_are_the_python_checks() {
    assert_eq!(
        sc::ask("'getSites'"),
        "(async () => { const {sendWithPromise} = await import('chrome://resources/js/cr.js');\n  \
         return JSON.stringify(await sendWithPromise('getSites')); })()"
    );
    assert_eq!(
        sc::save_script("a\n"),
        "(() => { const box = document.getElementById('my-rules'); box.value = \"a\\n\"; \
         document.getElementById('message').textContent = ''; document.getElementById('save-rules').click(); \
         return 1; })()"
    );
}
