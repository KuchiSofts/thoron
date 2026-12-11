// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of Thoron adblock's import of uBlock Origin's own backup (ROADMAP P5.1), which
//! `thoron-qa-adblock-lists adblock-backup-check` checks: the judgement of the browser check, and the page script's
//! table of uBlock Origin's list names, read from the published source.

use std::collections::BTreeSet;
use std::path::PathBuf;

use regex::Regex;
use thoron_common::pyjson::{json, Value};

use crate::adblock_backup_check as bc;

fn patch() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../source/overlay/other/ks-native-adblock-engine.patch")
}

/// settings_page.js as the published patch adds it.
fn page_script() -> String {
    let text = thoron_qa::files::read_text(&patch()).unwrap();
    let start = text
        .find("+++ b/components/thoron_adblock/settings_page.js")
        .expect("the page script in the patch");
    let end = text[start..]
        .find("\ndiff --git ")
        .map(|i| start + i)
        .unwrap_or(text.len());
    let body: Vec<&str> = thoron_qa::py::splitlines(&text[start..end])
        .into_iter()
        .skip(1)
        .collect();
    body.iter()
        .filter(|line| line.starts_with('+'))
        .map(|line| &line[1..])
        .collect::<Vec<_>>()
        .join("\n")
}

fn brought_over() -> Value {
    let backup = bc::ubo_backup();
    json!({"settings": {"prefetch": true, "default-fonts": true, "badge": false, "media-kb": 80, "theme": "dark"},
           "myFilters": backup["userFilters"], "disabled": ["easyprivacy"], "allowed": [bc::UBO_TRUSTED],
           "switches": {bc::UBO_POPUPS: ["popups"]}})
}

const MESSAGE: &str =
    "The backup of uBlock Origin was brought over. Not brought over: the list XYZ-0 (add it from the \
                       list of lists, if it is there); 1 advanced setting(s) of uBlock Origin.";

// JudgementTests

#[test]
fn test_what_came_over() {
    assert!(bc::ublock_problems(&brought_over(), &json!(MESSAGE))
        .unwrap()
        .is_empty());
}

#[test]
fn test_each_part_that_differs_is_named() {
    let mut got = brought_over();
    got["disabled"] = json!(["easyprivacy", "phishing-1"]);
    assert!(bc::ublock_problems(&got, &json!(MESSAGE)).unwrap()[0].contains("phishing"));
    let mut got = brought_over();
    got["allowed"] = json!([bc::UBO_TRUSTED, "chrome-extension-scheme"]);
    assert!(bc::ublock_problems(&got, &json!(MESSAGE)).unwrap()[0].contains("own entries"));
    let mut got = brought_over();
    got["settings"]["media-kb"] = json!(50);
    assert!(bc::ublock_problems(&got, &json!(MESSAGE)).unwrap()[0].contains("media-kb"));
    assert!(
        bc::ublock_problems(&brought_over(), &json!("The backup of uBlock Origin was brought over.")).unwrap()[0]
            .contains("not named")
    );
    assert!(bc::ublock_problems(&brought_over(), &json!("This file is not a backup")).unwrap()[0].contains("said"));
}

#[test]
fn test_the_backup_has_the_fields_ublock_origin_writes() {
    let backup = bc::ubo_backup();
    for field in [
        "timeStamp",
        "version",
        "userSettings",
        "selectedFilterLists",
        "hiddenSettings",
        "whitelist",
        "dynamicFilteringString",
        "urlFilteringString",
        "hostnameSwitchesString",
        "userFilters",
    ] {
        assert!(backup.get(field).is_some(), "{field}");
    }
}

// ListNameTests: only where the published source is

#[test]
fn test_every_optional_list_name_finds_its_list_in_the_catalog() {
    if !patch().is_file() {
        return;
    }
    let script = page_script();
    let table = &script[script.find("const UBO_OPTIONAL = {").expect("the table")..];
    let table = &table[..table.find("};").expect("its end")];
    let names = Regex::new(r#"(?m)^\s*'[a-z0-9_-]+': (?:'([^']+)'|"([^"]+)"),$"#).unwrap();
    let titles: Vec<String> = names
        .captures_iter(table)
        .map(|m| {
            m.get(1)
                .or(m.get(2))
                .map(|t| t.as_str().to_string())
                .unwrap_or_default()
        })
        .collect();
    assert!(titles.len() > 15);
    let catalog: BTreeSet<String> = Regex::new(r#""title": "([^"]+)""#)
        .unwrap()
        .captures_iter(&script)
        .map(|m| m[1].to_string())
        .collect();
    for title in titles {
        assert!(catalog.contains(&title), "{title}");
    }
}

#[test]
fn test_the_built_in_lists_are_the_ones_the_browser_has() {
    if !patch().is_file() {
        return;
    }
    let script = page_script();
    let built_in = Regex::new(r"const UBO_BUILT_IN = \[([^\]]+)\]")
        .unwrap()
        .captures(&script)
        .expect("the built-in lists")[1]
        .to_string();
    let mut found: Vec<String> = Regex::new(r"'([a-z0-9-]+)'")
        .unwrap()
        .captures_iter(&built_in)
        .map(|m| m[1].to_string())
        .collect();
    found.sort();
    let mut want = vec![
        "easylist",
        "easyprivacy",
        "ublock-filters",
        "ublock-privacy",
        "ublock-badware",
        "ublock-quick-fixes",
        "ublock-unbreak",
        "urlhaus-1",
    ];
    want.sort();
    assert_eq!(found, want);
    assert!(script.contains("const THORON_ONLY = new Set(['phishing-1']);"));
}
