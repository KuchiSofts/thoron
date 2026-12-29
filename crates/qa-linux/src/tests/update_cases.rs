// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `linux-browser-update-check --badge` (ROADMAP P3.33), `--two-at-once` (P3.36) and
//! `--crashed-starts` (P3.30): the reading of the app menu, what the results say, and the scripts the machine
//! runs. None starts a machine or a browser.

use std::path::Path;
use std::sync::Mutex;

use thoron_common::pyjson::json;
use thoron_qa::about_updater_states_check::{bump, test_key};
use thoron_qa::way_back_page::{as_wanted, Act, Expected};
use thoron_release::portable_linux as pl;
use thoron_release::zip;
use thoron_update_manifest as mf;

use super::browser_update::VARIANT;
use super::{reader, Temp};
use crate::browser_update::*;
use crate::update_cases::*;

const OLDER: &str = "160.0.8195.4501";
const NEWER: &str = "160.0.8195.4502";
/// The sha256 of a version folder's files (`files-per-folder.txt`), and of another folder's.
const SAME: &str = "5e3c4a0b3d0f3c1e0b5a2f6e9d8c7b6a5f4e3d2c1b0a9f8e7d6c5b4a3f2e1d0c";
const OTHER: &str = "0f1e2d3c4b5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0";

/// The browser window's accessibility tree with the app menu open, as chrome://accessibility dumped it in a run of
/// `--badge` on Ubuntu 24.04 (`menu-tree.txt`, unedited).
const TREE: &str = include_str!("../../tests/data/menu-tree.txt");

#[test]
fn the_menu_and_its_button_are_read_from_the_accessibility_tree() {
    let items = menu_items(TREE);
    assert_eq!(items.len(), 21, "{items:?}");
    assert_eq!(
        items[..3],
        ["Thoron 0.1.2 is available", "New tab Ctrl+T", "New window Ctrl+N"]
    );
    assert_eq!(items[11], "Delete browsing data\u{2026} Ctrl+Shift+Del");
    assert_eq!(items[20], "Exit Ctrl+Shift+Q");
    // the submenus' own items and the zoom buttons are not the menu's items
    assert!(!items.iter().any(|i| i.starts_with("Make text")), "{items:?}");
    assert_eq!(button_name(TREE), "Update");
    // the menu is open in the tree; a tree without its host has it closed, and is pressed again
    assert!(menu_open(TREE));
    let closed: String = TREE.lines().filter(|l| !l.contains("MenuHostRootView")).collect();
    assert!(!menu_open(&closed));
    assert_eq!(menu_item(), "Thoron 0.1.2 is available");
    // a name ends where the next attribute begins, a name with spaces and signs included; no name, none
    assert_eq!(
        ax_name("id=1 menuItem name=Print… Ctrl+P name_from=attribute x=1"),
        Some("Print… Ctrl+P")
    );
    assert_eq!(
        ax_name("id=1 menuItem name=Delete browsing data… Ctrl+Shift+Del"),
        Some("Delete browsing data… Ctrl+Shift+Del")
    );
    assert_eq!(
        ax_name("id=9 window class_name=MenuHostRootView name_from=attributeExplicitlyEmpty"),
        None
    );
    assert_eq!(button_name("id=1 window class_name=BrowserRootView name=x\n"), "");
}

#[test]
fn the_button_is_found_and_its_label_read_in_ui_devtools() {
    let document = json!({"nodeId": 1, "nodeName": "root", "children": [
        {"nodeId": 2, "attributes": ["name", "BrowserWidget", "active", "true"], "children": [
            {"nodeId": 7, "attributes": ["class", "ToolbarView", "name", "ToolbarView"], "children": [
                {"nodeId": 9, "attributes": ["class", "BrowserAppMenuButton", "name", "BrowserAppMenuButton"]}]}]}]});
    assert_eq!(find_class(&document, APP_MENU_BUTTON), Some(9));
    assert_eq!(find_class(&document, "MenuItemView"), None);
    let styles = json!({"matchedCSSRules": [
        {"rule": {"style": {"cssProperties": [{"name": "LayoutInsets", "value": "7,7,7,7"},
                                              {"name": "Text", "value": "Update"}]}}},
        {"rule": {"style": {"cssProperties": [{"name": "Text", "value": "not this one"}]}}}]});
    assert_eq!(property(&styles, "Text").as_deref(), Some("Update"));
    assert_eq!(property(&styles, "Title"), None);
    assert_eq!(property(&json!({}), "Text"), None);
}

/// The About page's line of the `.deb` copy in the runs of `--badge`.
const ABOUT_LINE: &str = "Thoron 0.1.2 (160.0.8195.4502) is available: this copy was installed by your system's \
                          package manager, which also updates it.\nLearn more";

/// The About page's line after the last verified look is 20 days old and the stand-in is gone.
const ABOUT_BLOCKED: &str = "Thoron couldn't check for updates. Check your internet connection and try again.\n\
                             Learn more";

/// The note under the status after the last verified look is 20 days old, and the app menu's overdue notice.
const OVERDUE_NOTE: &str = "Thoron hasn't been able to verify its update information since December 1, 2026, so it \
                            may be missing security fixes.";
const OVERDUE_ITEM: &str = "Updates not verified since December 1, 2026";
const OVERDUE_NAME: &str = "Thoron (Updates not verified since December 1, 2026)";

/// The results of a `.deb` copy that showed the badge and installed nothing, then showed the overdue notice after
/// its record was aged and the stand-in stopped.
fn badge_good() -> Vec<(&'static str, String)> {
    let drive = json!({"texts": ["Checking for updates", ABOUT_LINE],
                       "note": "Update information last verified on December 21, 2026.",
                       "errors": [], "button": "Update", "button_name": "Update",
                       "menu": ["Thoron 0.1.2 is available", "New tab Ctrl+T"], "tries": 1});
    let overdue = json!({"texts": ["Checking for updates", ABOUT_BLOCKED], "note": OVERDUE_NOTE,
                         "errors": [], "button": "Updates not verified", "button_name": OVERDUE_NAME,
                         "menu": [OVERDUE_ITEM, "New tab Ctrl+T"], "tries": 1});
    [
        ("install_exit", "0".to_string()),
        ("started", "yes".into()),
        ("drive-badge.json", thoron_qa::py::compact(&drive)),
        (
            "served.txt",
            "200 /KuchiSofts/thoron/releases/latest/download/update.json\n\
             200 /KuchiSofts/thoron/releases/latest/download/update.json.sig\n\
             404 /KuchiSofts/thoron/releases/latest/download/update.key"
                .into(),
        ),
        ("version-before.txt", "160.0.8195.4501-1".into()),
        ("version-after.txt", "160.0.8195.4501-1".into()),
        ("verify_exit", "0".into()),
        ("verify.txt", String::new()),
        ("closed", "yes".into()),
        ("age_exit", "0".into()),
        ("age.txt", "old: \"verified 1\\n\"\nnew: \"verified 2\\n\"".into()),
        ("overdue-started", "yes".into()),
        ("drive-overdue.json", thoron_qa::py::compact(&overdue)),
        ("overdue-closed", "yes".into()),
        ("root-asked.txt", String::new()),
    ]
    .into_iter()
    .collect()
}

fn with(good: Vec<(&'static str, String)>, changes: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
    let mut all = good;
    all.extend(changes.iter().map(|(n, t)| (*n, t.to_string())));
    all
}

#[test]
fn a_deb_copy_with_the_badge_that_installed_nothing_passes() {
    assert_eq!(badge_problems(&reader(badge_good())), Vec::<String>::new());
    let said = badge_said(&reader(badge_good()));
    assert!(said.ends_with("the app menu button 'Update' and 2 items"), "{said}");
    assert!(said.contains("Thoron couldn't check for updates"), "{said}");
    assert!(
        said.contains("hasn't been able to verify its update information since December 1, 2026"),
        "{said}"
    );
}

#[test]
fn each_failure_of_the_overdue_badge_is_named() {
    let overdue = |texts: &[&str], note: &str, button: &str, name: &str, menu: &[&str]| {
        thoron_qa::py::compact(&json!({"texts": texts, "note": note, "errors": [],
                                       "button": button, "button_name": name, "menu": menu, "tries": 1}))
    };
    let verified_note = "Update information last verified on December 1, 2026.";
    let first_with_overdue = thoron_qa::py::compact(&json!({
        "texts": ["Checking for updates", ABOUT_LINE],
        "note": "Update information last verified on December 21, 2026.",
        "errors": [], "button": "Update", "button_name": "Update",
        "menu": ["Thoron 0.1.2 is available", OVERDUE_ITEM, "New tab Ctrl+T"], "tries": 1
    }));
    let cases: Vec<(&'static str, String, &'static str)> = vec![
        ("age_exit", "1".into(), "record of the last verified look was not aged"),
        (
            "overdue-started",
            String::new(),
            "did not start again after the record was aged",
        ),
        (
            "drive-overdue.json",
            overdue(
                &["Checking for updates", ABOUT_LINE],
                OVERDUE_NOTE,
                "Updates not verified",
                OVERDUE_NAME,
                &[OVERDUE_ITEM],
            ),
            "last line did not say",
        ),
        (
            "drive-overdue.json",
            overdue(
                &[ABOUT_BLOCKED],
                verified_note,
                "Updates not verified",
                OVERDUE_NAME,
                &[OVERDUE_ITEM],
            ),
            "note under the status",
        ),
        (
            "drive-overdue.json",
            overdue(&[ABOUT_BLOCKED], OVERDUE_NOTE, "Update", OVERDUE_NAME, &[OVERDUE_ITEM]),
            "app menu button says 'Update', not 'Updates not verified'",
        ),
        (
            "drive-overdue.json",
            overdue(
                &[ABOUT_BLOCKED],
                OVERDUE_NOTE,
                "Updates not verified",
                "Update",
                &[OVERDUE_ITEM],
            ),
            "accessible name is 'Update', without 'Updates not verified'",
        ),
        (
            "drive-overdue.json",
            overdue(
                &[ABOUT_BLOCKED],
                OVERDUE_NOTE,
                "Updates not verified",
                OVERDUE_NAME,
                &["Thoron 0.1.2 is available"],
            ),
            "not an item starting with 'Updates not verified since ' and no 'Thoron 0.1.2 is available'",
        ),
        (
            "drive-badge.json",
            first_with_overdue,
            "first part's app menu shows 'Updates not verified since December 1, 2026'",
        ),
        ("overdue-closed", String::new(), "did not close after the second look"),
    ];
    for (field, value, words) in &cases {
        let found = badge_problems(&reader(with(badge_good(), &[(field, value.as_str())])));
        assert_eq!(found.len(), 1, "{field}: {found:?}");
        assert!(found[0].starts_with("overdue:"), "{field}: {found:?}");
        assert!(found[0].contains(words), "{field}: {found:?}");
    }
}

#[test]
fn age_keeps_other_values_and_sets_the_last_verified_look_20_days_back() {
    let tmp = Temp::new("age");
    let path = tmp.path().join("Local State");
    let original = concat!(
        r#"{"thoron_update":{"last_verified":"verified 1\n","other":"keep"},"#,
        r#""browser":{"x":42,"y":[true,null,"z"]}}"#
    );
    std::fs::write(&path, original).unwrap();
    let before = thoron_qa::py::time();
    let (old, new) = age(&path, 20).unwrap();
    let after = thoron_qa::py::time();
    assert_eq!(old, "verified 1\n");
    let stamp: i64 = new
        .strip_prefix("verified ")
        .and_then(|text| text.trim().parse().ok())
        .unwrap();
    let earliest = before as i64 - 20 * 86400 - 60;
    let latest = after as i64 - 20 * 86400 + 60;
    assert!((earliest..=latest).contains(&stamp), "{new} at {before}..{after}");
    let saved = thoron_qa::py::loads(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["thoron_update"]["last_verified"], json!(new));
    assert_eq!(saved["thoron_update"]["other"], json!("keep"));
    assert_eq!(saved["browser"]["x"], json!(42));
    assert_eq!(saved["browser"]["y"], json!([true, null, "z"]));
}

#[test]
fn age_refuses_a_file_without_the_last_verified_record() {
    let tmp = Temp::new("age-refused");
    for content in [
        r#"{"thoron_update":{"other":"x"}}"#,
        r#"{"browser":{"x":1}}"#,
        r#"{"thoron_update":{"last_verified":5}}"#,
    ] {
        let path = tmp.path().join("Local State");
        std::fs::write(&path, content).unwrap();
        let error = age(&path, 20).unwrap_err();
        assert!(error.to_string().contains("thoron_update.last_verified"), "{error}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }
}

#[test]
fn each_badge_result_keeps_its_own_accessibility_tree() {
    let first = tree_file(Path::new("drive-badge.json"));
    let second = tree_file(Path::new("drive-overdue.json"));
    assert_ne!(first, second);
    assert!(first.to_string_lossy().contains("drive-badge"));
    assert!(second.to_string_lossy().contains("drive-overdue"));
}

#[test]
fn each_failure_of_the_badge_is_named() {
    let drive = |line: &str, button: &str, name: &str, menu: &[&str]| {
        thoron_qa::py::compact(&json!({"texts": [line], "errors": ["menu, try 1: x"],
                                       "button": button, "button_name": name, "menu": menu}))
    };
    let item = ["Thoron 0.1.2 is available"];
    let error_label = drive(ABOUT_LINE, "Error", "Update", &item);
    // the notice of a copy that has not verified its updates holds the letters of "Update", not the word
    let error_name = drive(
        ABOUT_LINE,
        "Update",
        "Thoron (Updates not verified since 1 Dec 2026)",
        &item,
    );
    let no_item = drive(ABOUT_LINE, "Update", "Update", &["New tab Ctrl+T"]);
    let other_release = drive(&ABOUT_LINE.replace("0.1.2 (", "0.1.3 ("), "Update", "Update", &item);
    let not_by_apt = drive("Thoron 0.1.2 (160.0.8195.4502) is available", "Update", "Update", &item);
    let cases: [(&'static str, &str, &str); 12] = [
        (
            "drive-badge.json",
            &error_label,
            "the app menu button says 'Error', not 'Update'",
        ),
        (
            "drive-badge.json",
            &error_name,
            "the app menu button's accessible name is 'Thoron (Updates not verified since 1 Dec 2026)', without 'Update'",
        ),
        ("drive-badge.json", &other_release, "never said the release is out"),
        ("drive-badge.json", &not_by_apt, "never said the release is out"),
        (
            "served.txt",
            "200 /KuchiSofts/thoron/releases/latest/download/update.json\n\
             200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-160.0.8195.4502-linux-x64-avx2-update.delta",
            "the stand-in was asked for /KuchiSofts/thoron/releases/download/v0.1.2/thoron-160.0.8195.4502-linux-\
             x64-avx2-update.delta",
        ),
        (
            "drive-badge.json",
            &no_item,
            "the app menu has no 'Thoron 0.1.2 is available' (['New tab Ctrl+T']",
        ),
        (
            "served.txt",
            "200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-160.0.8195.4502-linux-x64-avx2-update.zip",
            "nothing installed: the stand-in was asked for /KuchiSofts/thoron/releases/download/v0.1.2/",
        ),
        (
            "version-after.txt",
            "160.0.8195.4502-1",
            "apt's version of thoron-browser was",
        ),
        (
            "verify.txt",
            "??5?????? /opt/kuchisofts/thoron/thoron",
            "dpkg --verify thoron-browser found",
        ),
        ("started", "", "did not start on the virtual display"),
        ("root-asked.txt", "123 sudo", "asked for root"),
        ("install_exit", "100", "apt did not install the .deb"),
    ];
    for (field, value, words) in cases {
        let found = badge_problems(&reader(with(badge_good(), &[(field, value)])));
        assert_eq!(found.len(), 1, "{field}: {found:?}");
        assert!(found[0].contains(words), "{field}: {found:?}");
    }
    // the look that never said the release is out, with what reading the page raised
    let silent = thoron_qa::py::compact(&json!({"texts": ["Checking for updates"], "errors": ["badge: x"],
                                                "button": "Update", "button_name": "Update",
                                                "menu": ["Thoron 0.1.2 is available"]}));
    let found = badge_problems(&reader(with(badge_good(), &[("drive-badge.json", &silent)])));
    assert_eq!(
        found,
        ["badge: the About page's look never said the release is out (['Checking for updates']; ['badge: x'])"]
    );
}

/// The results of two browsers of one copy: the one on 9336 found the update busy, its About page was opened
/// again and its install found the version current.
fn two_good() -> Vec<(&'static str, String)> {
    let relaunch = "Nearly up to date! Relaunch Thoron to finish updating.";
    let installs = json!({"texts": ["Checking for updates", "Updating Thoron (40%)", relaunch]});
    // a look that found the update busy ends without a line
    let busy = json!({"texts": ["Checking for updates"]});
    let again = json!({"texts": ["Checking for updates", "Updating Thoron (90%)", relaunch]});
    [
        ("deps_exit", "0".to_string()),
        ("unpack_exit", "0".into()),
        ("current-before.txt", OLDER.into()),
        ("first-started", "yes".into()),
        ("second-started", "yes".into()),
        ("drive-update-9335.json", thoron_qa::py::compact(&installs)),
        ("drive-update-9336.json", thoron_qa::py::compact(&busy)),
        ("again-on", "9336".into()),
        ("drive-again-9336.json", thoron_qa::py::compact(&again)),
        (
            "update.log",
            format!(
                "20260101T000000Z busy installed={OLDER}\n\
                 20260101T000010Z download_done version={NEWER}\n\
                 20260101T000011Z apply_package version={NEWER} current={NEWER} result=done code=0\n\
                 20260101T000011Z installed version={NEWER} thoron=0.1.2 installed={OLDER}\n\
                 20260101T000201Z installed version={NEWER} thoron=0.1.2 installed={OLDER}\n"
            ),
        ),
        ("both-closed", "yes".into()),
        ("current-after.txt", format!("{NEWER}\n{OLDER}")),
        ("folders-after.txt", format!("{OLDER}\n{NEWER}\nUpdate\ncurrent")),
        (
            "files-per-folder.txt",
            format!("{OLDER} 253 {SAME}\n{NEWER} 253 {SAME}\nUpdate 4 {OTHER}"),
        ),
        ("third-started", "yes".into()),
        (
            "running-exe.txt",
            format!("/home/tester/p/ThoronPortable/Application/{NEWER}/thoron"),
        ),
        ("root-asked.txt", String::new()),
    ]
    .into_iter()
    .collect()
}

#[test]
fn two_browsers_of_one_copy_that_end_with_one_update_pass() {
    assert_eq!(two_problems(&reader(two_good()), OLDER, NEWER), Vec::<String>::new());
    let said = two_said(&reader(two_good()));
    assert!(
        said.starts_with("9335: Checking for updates | Updating Thoron (40%) | Nearly"),
        "{said}"
    );
    assert!(said.contains("; 9336 again: Checking for updates"), "{said}");
}

/// A run whose log has one install and one that found its version current but no look that found the update
/// busy fails: nothing shows the lock was ever contended (a browser that waits for the lock instead of trying
/// once would give such a log). The same when the other browser's look hung, was stopped after two minutes and
/// its About page opened again.
#[test]
fn two_at_once_without_busy_fails() {
    let log = format!(
        "20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z apply_package version={NEWER} result=already_current code=11\n"
    );
    let relaunch =
        thoron_qa::py::compact(&json!({"texts": ["Nearly up to date! Relaunch Thoron to finish updating."]}));
    for changes in [
        // both looked, one after the other
        vec![
            ("update.log", log.as_str()),
            ("again-on", ""),
            ("drive-update-9336.json", relaunch.as_str()),
        ],
        // the second's look hung, was stopped, and its About page was opened again
        vec![("update.log", log.as_str())],
    ] {
        let found = two_problems(&reader(with(two_good(), &changes)), OLDER, NEWER);
        assert_eq!(
            found,
            [
                "two at once: update.log has no look that found the update busy, so the two did not meet \
              (['download_done', 'apply_package', 'apply_package'])"
            ],
            "{changes:?}"
        );
    }
}

#[test]
fn each_failure_of_two_at_once_is_named() {
    let two_installs = format!(
        "20260101T000000Z busy\n20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000012Z apply_package version={NEWER} result=done code=0\n"
    );
    let failed = format!(
        "20260101T000000Z busy\n20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z apply_package version={NEWER} result=io_error code=7\n"
    );
    let never_met = format!(
        "20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n"
    );
    let install_failed = format!(
        "20260101T000000Z busy\n20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z failed version={NEWER} reason=install_failed\n"
    );
    // 0.1.11's browsers downloaded the release again (P3.42)
    let two_downloads = format!(
        "{}20260101T000200Z download_done version={NEWER}\n",
        reader(two_good())("update.log")
    );
    let stuck = thoron_qa::py::compact(&json!({"texts": ["Checking for updates"]}));
    let refused = thoron_qa::py::compact(&json!({"texts": ["The update couldn't be installed. Try again."]}));
    let older_exe = format!("/home/tester/p/ThoronPortable/Application/{OLDER}/thoron");
    let cases: Vec<(&'static str, String, &str)> = vec![
        (
            "update.log",
            two_installs,
            "update.log has 2 installs (apply_package code=0), not one",
        ),
        (
            "update.log",
            two_downloads,
            "update.log has 2 downloads (download_done), not one",
        ),
        ("update.log", failed, "update.log: 20260101T000201Z apply_package"),
        ("update.log", never_met, "so the two did not meet"),
        ("update.log", install_failed, "reason=install_failed"),
        (
            "drive-again-9336.json",
            stuck,
            "the browser on 9336 never asked for a relaunch (['Checking for updates'], then ['Checking for updates'])",
        ),
        ("current-after.txt", format!("{OLDER}\n{NEWER}"), "current names"),
        (
            "folders-after.txt",
            format!("{OLDER}\n{NEWER}\n{NEWER}.staging"),
            "the Application folder holds",
        ),
        (
            "files-per-folder.txt",
            format!("{OLDER} 253 {SAME}\n{NEWER} 120 {OTHER}"),
            "the 160.0.8195.4502 folder holds 120 files, the 160.0.8195.4501 folder 253, and their contents \
             differ, so the update is not whole",
        ),
        (
            "files-per-folder.txt",
            format!("{OLDER} 253 {SAME}\n{NEWER} 253 {OTHER}"),
            "the 160.0.8195.4502 folder holds 253 files, the 160.0.8195.4501 folder 253, and their contents \
             differ, so the update is not whole",
        ),
        ("running-exe.txt", older_exe, "not the 160.0.8195.4502 folder"),
        ("second-started", String::new(), "the two browsers did not both start"),
        ("root-asked.txt", "77 pkexec".into(), "asked for root"),
    ];
    for (field, value, words) in &cases {
        let found = two_problems(&reader(with(two_good(), &[(field, value)])), OLDER, NEWER);
        assert_eq!(found.len(), 1, "{field}: {found:?}");
        assert!(found[0].contains(words), "{field}: {found:?}");
    }
    // a line that says the update couldn't be installed is named, as is the relaunch it never asked for
    let found = two_problems(
        &reader(with(two_good(), &[("drive-again-9336.json", &refused)])),
        OLDER,
        NEWER,
    );
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(
        found[1].starts_with("two at once: a line says \"The update couldn't be installed."),
        "{found:?}"
    );
}

#[test]
fn the_scripts_read_the_badge_in_a_window_and_start_two_browsers_of_one_copy() {
    let tmp = Temp::new("cases");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    for (script, name) in [(BADGE_SCRIPT, "badge"), (TWO_SCRIPT, "two")] {
        let folder = tmp.path().join(name);
        prepare_with(&src, &folder, &test_key(), script).unwrap();
        let written = std::fs::read_to_string(folder.join("check.sh")).unwrap();
        for placeholder in ["@PORT@", "@DEVTOOLS@", "@SECOND_DEVTOOLS@", "@UI_DEVTOOLS@"] {
            assert!(!written.contains(placeholder), "{name}: {placeholder}");
        }
        // apt's daily jobs are stopped first, as in every check (P2.36)
        assert!(written.contains("apt-daily-upgrade.service"), "{name}");
    }
    let badge = std::fs::read_to_string(tmp.path().join("badge/check.sh")).unwrap();
    for words in [
        "Xvfb :99",
        "/usr/bin/thoron-browser",
        "--enable-ui-devtools=9337",
        "--enable-features=ui-debug-tools-enable-synthetic-events",
        "--remote-debugging-port=9335",
        "drive badge 300",
        "dpkg --verify thoron-browser",
    ] {
        assert!(badge.contains(words), "{words}");
    }
    assert!(!badge.contains("--headless"));
    let two = std::fs::read_to_string(tmp.path().join("two/check.sh")).unwrap();
    for words in [
        "cp \"$W/take-up-now\" \"$APP/Update/take-up\"",
        "start_thoron first 9335 ./thoron",
        "'--user-data-dir=$PKG/second-profile'",
        "drive update 9335 900 & one=$!",
        "drive update 9336 900 & two=$!",
        "wait -n $one $two",
        "pkill -u tester -f \"browser-update-check drive update $port \"",
        "drive again \"$waiting\" 900",
        "files-per-folder.txt",
        "(cd \"$APP/$v\" && find . -type f -print0 | LC_ALL=C sort -z | xargs -0 -r sha256sum) | sha256sum",
    ] {
        assert!(two.contains(words), "{words}");
    }
}

#[test]
fn the_badge_script_ages_the_record_and_starts_the_browser_again() {
    let script = BADGE_SCRIPT;
    for words in [
        "step overdue",
        "kill \"$server\"",
        "wait \"$server\"",
        "linux-browser-update-check age \"/home/tester/badge-profile/Local State\" 20",
        "\"$out/age.txt\"",
        "\"$out/age_exit\"",
        "start_badge overdue && echo yes > \"$out/overdue-started\"",
        "drive badge 300 drive-overdue.json",
        "close_badge overdue-closed",
    ] {
        assert!(script.contains(words), "{words}");
    }
    let badge_at = script.find("step badge").unwrap();
    let overdue_at = script.find("step overdue").unwrap();
    let nothing_at = script.find("step \"nothing installed\"").unwrap();
    let done_at = script.find("step done").unwrap();
    assert!(badge_at < overdue_at && overdue_at < nothing_at && nothing_at < done_at);
    // the browser's switches are written once, in the start function both steps use
    for switch in [
        "--ozone-platform=x11",
        "--user-data-dir=/home/tester/badge-profile",
        "--enable-ui-devtools=@UI_DEVTOOLS@",
        "--enable-features=ui-debug-tools-enable-synthetic-events",
        "--host-resolver-rules=MAP github.com",
        "--ignore-certificate-errors-spki-list=$SPKI",
    ] {
        assert_eq!(script.matches(switch).count(), 1, "{switch}");
    }
    assert!(script.contains("start_badge() {"), "the start function");
    assert_eq!(
        script.matches("start_badge ").count(),
        2,
        "both starts use the function"
    );
}

#[test]
fn the_stand_in_sends_the_package_slowly_so_two_looks_meet() {
    use std::io::{Read, Write};
    let tmp = Temp::new("slow");
    let www = tmp.path().join("www");
    std::fs::create_dir(&www).unwrap();
    std::fs::write(www.join("p-update.zip"), vec![7u8; (1 << 20) * 2 + 5]).unwrap();
    std::fs::write(www.join("update.json.sig"), b"SIG").unwrap();
    let slept = std::sync::Arc::new(Mutex::new(Vec::<f64>::new()));
    let (served, log, kept) = (www.clone(), tmp.path().join("served.txt"), slept.clone());
    let server = thoron_qa::http::Server::start_handling(0, handling(), move |request, reply| {
        answer(request, reply, &served, &log, &|s| kept.lock().unwrap().push(s))
    })
    .unwrap();
    for (name, size) in [("p-update.zip", (1usize << 20) * 2 + 5), ("update.json.sig", 3)] {
        let mut conn = std::net::TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        conn.write_all(
            format!("GET /KuchiSofts/thoron/releases/download/v0.1.2/{name} HTTP/1.1\r\nHost: github.com\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut answered = Vec::new();
        conn.read_to_end(&mut answered).unwrap();
        assert!(
            answered.starts_with(b"HTTP/1.1 200 OK\r\n") && answered.len() > size,
            "{name}"
        );
    }
    // three blocks of 1 MB at most, each followed by a 30th of a second; the signature is sent at once
    assert_eq!(*slept.lock().unwrap(), vec![1.0 / 30.0; 3]);
}

/// The About page's line after the copy went back from the crashed release to the one before it.
const PASSED_OVER_LINE: &str = "Thoron 0.1.2 (160.0.8195.4502) is available: this copy went back from it to the \
                                 version before, so it waits for the next release.";
const UPDATE_LINE: &str = "Nearly up to date! Relaunch Thoron to finish updating.";

/// The results of a portable copy whose new version crashed at its first three starts and went back, then
/// updated to the release after it through the About page's Relaunch button.
fn crashed_good() -> Vec<(&'static str, String)> {
    let after = bump(NEWER, 1).unwrap();
    let update = json!({"texts": ["Checking for updates", "Updating Thoron (40%)", UPDATE_LINE]});
    let again = json!({"texts": ["Checking for updates", PASSED_OVER_LINE]});
    let next = json!({"texts": ["Checking for updates", "Updating Thoron (70%)", UPDATE_LINE]});
    let relaunch = json!({"pressed": "pressed", "again": true, "errors": []});
    let log = format!(
        "20260101T000010Z download_done version={NEWER}\n\
         20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000012Z installed version={NEWER} thoron=0.1.2 installed={OLDER}\n\
         20260101T000101Z start_crashed running={NEWER} crashed=1\n\
         20260101T000102Z start_crashed running={NEWER} crashed=2\n\
         20260101T000103Z start_crashed running={NEWER} crashed=3\n\
         20260101T000104Z start_fell_back running={NEWER} crashed=3 back={OLDER}\n"
    );
    [
        ("current-after-update.txt", NEWER.to_string()),
        ("crashes.txt", "1 0 1 yes\n2 1 2 yes\n3 2 3 yes".into()),
        ("update-back.log", log.clone()),
        (
            "running-exe.txt",
            format!("/home/tester/p/ThoronPortable/Application/{OLDER}/thoron"),
        ),
        ("current-back.txt", OLDER.into()),
        ("passed-over.txt", NEWER.into()),
        ("versions-running.txt", format!("{OLDER}\n")),
        ("drive-update.json", thoron_qa::py::compact(&update)),
        ("drive-again.json", thoron_qa::py::compact(&again)),
        ("served-before.txt", "5".into()),
        (
            "served-passed.txt",
            "200 /a\n200 /b\n200 /c\n200 /d\n200 /e\n200 /update.json\n200 /update.json.sig\n".into(),
        ),
        ("update-passed.log", log),
        ("current-passed.txt", OLDER.into()),
        ("drive-update-after.json", thoron_qa::py::compact(&next)),
        ("drive-relaunch.json", thoron_qa::py::compact(&relaunch)),
        (
            "running-exe-after.txt",
            format!("/home/tester/p/ThoronPortable/Application/{after}/thoron"),
        ),
        ("current-after.txt", after.clone()),
        ("versions-running-after.txt", format!("{after}\n")),
        ("compare_exit", "0".into()),
        ("root-asked.txt", String::new()),
    ]
    .into_iter()
    .collect()
}

#[test]
fn a_crashed_new_version_that_goes_back_by_itself_passes() {
    let after = bump(NEWER, 1).unwrap();
    assert_eq!(
        crashed_problems(&reader(crashed_good()), OLDER, NEWER, &after),
        Vec::<String>::new()
    );
    let said = crashed_said(&reader(crashed_good()));
    assert!(said.contains("Relaunch"), "{said}");
    assert!(said.contains("waits for the next release"), "{said}");
}

#[test]
fn each_failure_of_crashed_starts_is_named() {
    let after = bump(NEWER, 1).unwrap();
    let good = crashed_good();
    let get = |name: &str| {
        good.iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    };
    let log = get("update-back.log");
    let missing_start = log
        .lines()
        .filter(|l| !l.contains("crashed=2"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let with_start_good = format!("{log}20260101T000105Z start_good running={NEWER} crashed=0\n");
    let asked_package = format!(
        "{}200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-{NEWER}-{VARIANT}-update.zip\n",
        get("served-passed.txt")
    );
    let asked_delta = format!(
        "{}200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-{NEWER}-{VARIANT}-update.delta\n",
        get("served-passed.txt")
    );
    let with_download = format!(
        "{}20260101T000106Z download_done version={after}\n",
        get("update-passed.log")
    );
    let hidden = thoron_qa::py::compact(&json!({"pressed": "hidden", "again": false, "errors": []}));
    let no_relaunch = thoron_qa::py::compact(&json!({"texts": ["Checking for updates"]}));
    let cases: Vec<(&'static str, String, &str)> = vec![
        ("current-after-update.txt", OLDER.into(), "update: current names"),
        (
            "crashes.txt",
            "1 0 1 yes\n2 1 1 yes\n3 1 2 yes".into(),
            "one more crash report",
        ),
        (
            "crashes.txt",
            "1 0 1 yes\n2 1 2 no\n3 2 3 yes".into(),
            "not three starts that each ended",
        ),
        ("crashes.txt", String::new(), "not three starts"),
        ("update-back.log", missing_start, "way back: update.log has the starts"),
        (
            "update-back.log",
            with_start_good,
            "way back: update.log has the starts",
        ),
        (
            "running-exe.txt",
            format!("/home/tester/p/ThoronPortable/Application/{NEWER}/thoron"),
            "way back: the browser ran from",
        ),
        ("current-back.txt", NEWER.into(), "way back: current names"),
        ("passed-over.txt", String::new(), "way back: passed-over names"),
        (
            "versions-running.txt",
            format!("{OLDER}\n{NEWER}\n"),
            "way back: the running processes",
        ),
        (
            "drive-again.json",
            "{}".into(),
            "passed over: the About page does not say",
        ),
        (
            "served-passed.txt",
            asked_package,
            "passed over: a package was asked for",
        ),
        ("served-passed.txt", asked_delta, "passed over: a package was asked for"),
        (
            "served-before.txt",
            String::new(),
            "passed over: the older version did not look",
        ),
        (
            "served-before.txt",
            "7".into(),
            "passed over: the older version did not look",
        ),
        (
            "update-passed.log",
            with_download,
            "passed over: update.log has 2 downloads",
        ),
        (
            "update-passed.log",
            String::new(),
            "passed over: update.log has 0 downloads",
        ),
        ("current-passed.txt", NEWER.into(), "passed over: current names"),
        (
            "drive-update-after.json",
            no_relaunch,
            "next release: the About page never asked",
        ),
        (
            "drive-relaunch.json",
            hidden,
            "next release: the Relaunch button was 'hidden'",
        ),
        (
            "running-exe-after.txt",
            format!("/home/tester/p/ThoronPortable/Application/{OLDER}/thoron"),
            "next release: the browser ran from",
        ),
        ("current-after.txt", OLDER.into(), "next release: current names"),
        (
            "versions-running-after.txt",
            format!("{OLDER}\n{after}\n"),
            "next release: the running processes",
        ),
        ("compare_exit", "1".into(), "profile: thoron-profile-check"),
        ("root-asked.txt", "123 sudo".into(), "asked for root"),
    ];
    for (field, value, words) in cases {
        let mut files = crashed_good();
        files.push((field, value));
        let found = crashed_problems(&reader(files), OLDER, NEWER, &after);
        assert_eq!(found.len(), 1, "{field}: {found:?}");
        assert!(found[0].contains(words), "{field}: {found:?}");
    }
}

#[test]
fn missing_or_empty_crashed_starts_results_are_problems() {
    let after = bump(NEWER, 1).unwrap();
    for field in [
        "current-after-update.txt",
        "crashes.txt",
        "update-back.log",
        "running-exe.txt",
        "current-back.txt",
        "passed-over.txt",
        "versions-running.txt",
        "drive-again.json",
        "served-before.txt",
        "served-passed.txt",
        "update-passed.log",
        "current-passed.txt",
        "drive-update-after.json",
        "drive-relaunch.json",
        "running-exe-after.txt",
        "current-after.txt",
        "versions-running-after.txt",
        "compare_exit",
    ] {
        let mut files = crashed_good();
        files.push((field, String::new()));
        let found = crashed_problems(&reader(files), OLDER, NEWER, &after);
        assert!(!found.is_empty(), "{field}: {found:?}");
    }
}

#[test]
fn prepare_crashed_starts_makes_the_release_after_the_next_one() {
    let tmp = Temp::new("crashed-prepare");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("m");
    let (older, newer, _) = prepare_with(&src, &folder, &test_key(), CRASHED_SCRIPT).unwrap();
    assert_eq!(newer, bump(&older, 1).unwrap());
    let after = bump(&newer, 1).unwrap();
    let www = folder.join("www-after");
    let names: Vec<String> = std::fs::read_dir(&www)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let package = format!("thoron-{after}-{VARIANT}-update.zip");
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.contains(&"update.json".to_string()), "{names:?}");
    assert!(names.contains(&"update.json.sig".to_string()), "{names:?}");
    assert!(names.contains(&package), "{names:?}");
    let hosts = mf::Hosts::new(mf::DEFAULT_HOSTS).unwrap();
    let data = mf::verify(
        &std::fs::read(www.join("update.json")).unwrap(),
        &std::fs::read(www.join("update.json.sig")).unwrap(),
        &mf::public_key_of(&test_key()),
        &hosts,
    )
    .unwrap();
    assert_eq!(data.get("version").and_then(|v| v.as_str()), Some(after.as_str()));
    assert_eq!(data.get("thoron_version").and_then(|v| v.as_str()), Some(AFTER_THORON));
    let url = data
        .get("packages")
        .and_then(|p| p.get(VARIANT))
        .and_then(|v| v.get("portable"))
        .and_then(|p| p.get("full"))
        .and_then(|f| f.get("url"))
        .and_then(|u| u.as_str())
        .unwrap();
    assert!(url.ends_with(&package), "{url}");
    assert!(url.contains(&format!("/v{AFTER_THORON}/")), "{url}");
    let mut z = zip::open(&www.join(&package)).unwrap();
    let program = z
        .getinfo(&format!("ThoronPortable/Application/{after}/thoron"))
        .unwrap()
        .clone();
    let bytes = z.read(&program, None).unwrap();
    assert_eq!(bytes, format!("\x7fELF name={after}\0").as_bytes());
    let b_package = format!("thoron-{newer}-{VARIANT}-update.zip");
    let mut bz = zip::open(&folder.join("www").join(&b_package)).unwrap();
    let b_program = bz
        .getinfo(&format!("ThoronPortable/Application/{newer}/thoron"))
        .unwrap()
        .clone();
    let b_bytes = bz.read(&b_program, None).unwrap();
    assert_eq!(b_bytes, format!("\x7fELF name={newer}\0").as_bytes());
}

#[test]
fn the_crashed_starts_script_runs_in_a_window_through_the_launcher() {
    let tmp = Temp::new("crashed-script");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("crashed");
    prepare_with(&src, &folder, &test_key(), CRASHED_SCRIPT).unwrap();
    let written = std::fs::read_to_string(folder.join("check.sh")).unwrap();
    for placeholder in ["@PORT@", "@DEVTOOLS@", "@SECOND_DEVTOOLS@", "@UI_DEVTOOLS@"] {
        assert!(!written.contains(placeholder), "{placeholder}");
    }
    for words in [
        "apt-daily-upgrade.service",
        "Xvfb :99",
        "DISPLAY=:99",
        "--ozone-platform=x11",
        "--thoron-test-crash",
        "cd '$PKG' && exec ./thoron",
        "start_thoron first",
        "profile-before.json",
        "current-after-update.txt",
        "Crash Reports",
        "crashes.txt",
        "current-back.txt",
        "passed-over.txt",
        "versions-running.txt",
        "update-back.log",
        "served-before.txt",
        "drive again 120",
        "update-passed.log",
        "current-passed.txt",
        "drive close 30",
        "profile-after.json",
        "compare_exit",
        "cp \"$W/www-after\"/* \"$W/www/\"",
        "drive update 900 update-after",
        "drive relaunch 120",
        "running-exe-after.txt",
        "current-after.txt",
        "versions-running-after.txt",
        "root-asked.txt",
    ] {
        assert!(written.contains(words), "{words}");
    }
    assert!(!written.contains("--headless"));
    // the release after the crashed one draws a share of its own
    let (_, next) = written.split_once("step \"next release\"").unwrap();
    assert!(next.contains("as_tester cp \"$W/take-up-now\" \"$APP/Update/take-up\""));
}

#[test]
fn the_relaunch_button_is_pressed_through_its_shadow_root() {
    let js = thoron_qa::about_updater_states_check::js_press_relaunch();
    assert!(js.contains("el.id === 'relaunch'"), "{js}");
    assert!(js.contains("shadowRoot"), "{js}");
    assert!(js.contains("return 'hidden'"), "{js}");
    assert!(js.contains("return 'pressed'"), "{js}");
}

/// The newer release of `--profile-question`: one Chromium major version higher than [`OLDER`].
const HIGHER: &str = "161.0.8195.4501";

/// The arguments of the scripted zenity, one a line.
fn question(put_back: bool) -> String {
    let offer = if put_back {
        "--extra-button\nGo back and put my profile back\n"
    } else {
        ""
    };
    format!("--question\n--title\nThoron\n{offer}--extra-button\nGo back and keep my profile as it is\n")
}

/// The results of `--profile-question` where every case went as its answer says.
fn question_good() -> Vec<(&'static str, String)> {
    let asked = |answer: &str| {
        format!("20260101T000010Z start_asked running={HIGHER} crashed=3 back={OLDER} reason={answer}\n")
    };
    let back = format!("20260101T000011Z start_fell_back running={HIGHER} crashed=3 back={OLDER}\n");
    let put_back = format!("20260101T000012Z local_state_put_back running={HIGHER} crashed=0\n");
    let mut files: Vec<(&'static str, String)> = vec![
        ("current-after-update.txt", format!("{HIGHER}\n")),
        ("crashes.txt", "1 0 1 yes\n2 1 2 yes\n3 2 3 yes\n".into()),
        ("snapshot.txt", "yes\n".into()),
        ("put-back-update.log", asked("put_back") + &back + &put_back),
        ("keep-update.log", asked("keep") + &back),
        ("try-again-update.log", asked("try_again")),
        ("closed-update.log", asked("closed") + &asked("keep") + &back),
        ("damaged-update.log", asked("keep") + &back),
        ("closed-dialog-2.txt", question(true)),
        ("closed-ended.txt", "yes\n".into()),
        (
            "closed-start-guard.txt",
            format!("{HIGHER} 2 starting 13400000000000000\n"),
        ),
        ("real-dialog-window.txt", "yes\n".into()),
        ("real-dialog-ended.txt", "yes\n".into()),
        ("real-dialog-update.log", asked("closed")),
        ("root-asked.txt", String::new()),
    ];
    for [case, current, runs, passed, key, dialog] in [
        [
            "put-back",
            "put-back-current.txt",
            "put-back-running.txt",
            "put-back-passed-over.txt",
            "put-back-local-state.txt",
            "put-back-dialog-1.txt",
        ],
        [
            "keep",
            "keep-current.txt",
            "keep-running.txt",
            "keep-passed-over.txt",
            "keep-local-state.txt",
            "keep-dialog-1.txt",
        ],
        [
            "try-again",
            "try-again-current.txt",
            "try-again-running.txt",
            "try-again-passed-over.txt",
            "try-again-local-state.txt",
            "try-again-dialog-1.txt",
        ],
        [
            "closed",
            "closed-current.txt",
            "closed-running.txt",
            "closed-passed-over.txt",
            "closed-local-state.txt",
            "closed-dialog-1.txt",
        ],
        [
            "damaged",
            "damaged-current.txt",
            "damaged-running.txt",
            "damaged-passed-over.txt",
            "damaged-local-state.txt",
            "damaged-dialog-1.txt",
        ],
    ] {
        let version = if case == "try-again" { HIGHER } else { OLDER };
        files.push((current, format!("{version}\n")));
        files.push((runs, format!("{version}\n")));
        files.push((
            passed,
            if case == "try-again" {
                String::new()
            } else {
                format!("{HIGHER}\n")
            },
        ));
        files.push((key, if case == "put-back" { "no\n" } else { "yes\n" }.into()));
        files.push((dialog, question(case != "damaged")));
    }
    for bookmarks in [
        "put-back-Bookmarks.txt",
        "keep-Bookmarks.txt",
        "try-again-Bookmarks.txt",
        "closed-Bookmarks.txt",
        "damaged-Bookmarks.txt",
    ] {
        let which = if bookmarks.starts_with("put-back") {
            "before"
        } else {
            "after"
        };
        files.push((bookmarks, format!(r#"{{"url": "https://example.com/{which}"}}"#)));
    }
    files
}

#[test]
fn a_crashed_major_version_that_asks_about_the_profile_passes() {
    assert_eq!(
        question_problems(&reader(question_good()), OLDER, HIGHER),
        Vec::<String>::new()
    );
    assert_eq!(
        question_said(&reader(question_good())),
        "put-back: put_back; keep: keep; try-again: try_again; closed: closed then keep; damaged: keep; \
         real-dialog: closed"
    );
}

/// Every result is needed: one that is missing, or is another case's, is one problem that names its case or file.
#[test]
fn each_failure_of_the_profile_question_is_named() {
    let log = |events: &[&str]| -> String {
        events
            .iter()
            .map(|event| format!("20260101T000010Z {event}\n"))
            .collect()
    };
    let both = r#"{"url": "https://example.com/before"}, {"url": "https://example.com/after"}"#;
    let cases: Vec<(&'static str, String, &str)> = vec![
        ("current-after-update.txt", OLDER.into(), "current-after-update.txt: "),
        (
            "crashes.txt",
            "1 0 1 yes\n2 1 1 yes\n3 1 2 yes".into(),
            "crashes: not three starts",
        ),
        ("crashes.txt", String::new(), "crashes: not three starts"),
        ("snapshot.txt", String::new(), "snapshot.txt: "),
        ("put-back-current.txt", HIGHER.into(), "put-back-current.txt: "),
        ("keep-running.txt", format!("{OLDER}\n{HIGHER}"), "keep-running.txt: "),
        ("keep-running.txt", String::new(), "keep-running.txt: "),
        ("damaged-passed-over.txt", String::new(), "damaged-passed-over.txt: "),
        ("try-again-current.txt", OLDER.into(), "try-again-current.txt: "),
        (
            "try-again-passed-over.txt",
            HIGHER.into(),
            "try-again-passed-over.txt: ",
        ),
        ("put-back-local-state.txt", "yes".into(), "put-back-local-state.txt: "),
        ("keep-local-state.txt", "no".into(), "keep-local-state.txt: "),
        ("closed-ended.txt", "no".into(), "closed-ended.txt: "),
        (
            "closed-start-guard.txt",
            format!("{HIGHER} 3 ended 0"),
            "closed: start-guard",
        ),
        ("real-dialog-window.txt", String::new(), "real-dialog-window.txt: "),
        ("real-dialog-ended.txt", "no".into(), "real-dialog-ended.txt: "),
        (
            "real-dialog-update.log",
            log(&["start_asked reason=not_asked"]),
            "real dialog: update.log",
        ),
        ("root-asked.txt", "123 sudo".into(), "root-asked.txt: "),
        (
            "keep-dialog-1.txt",
            String::new(),
            "keep: zenity was started 0 time(s), not 1",
        ),
        (
            "keep-dialog-2.txt",
            question(true),
            "keep: zenity was started 2 time(s), not 1",
        ),
        (
            "keep-dialog-1.txt",
            question(false),
            "keep: the question does not offer",
        ),
        ("damaged-dialog-1.txt", question(true), "damaged: the question offers"),
        (
            "try-again-update.log",
            String::new(),
            "try-again: update.log has the answers",
        ),
        (
            "keep-update.log",
            log(&["start_asked reason=keep", "local_state_put_back crashed=0"]),
            "keep: update.log has local_state_put_back",
        ),
        (
            "put-back-update.log",
            log(&["start_asked reason=put_back"]),
            "put-back: update.log has no local_state_put_back",
        ),
        (
            "put-back-Bookmarks.txt",
            both.into(),
            "put-back: the profile's bookmarks",
        ),
        (
            "damaged-Bookmarks.txt",
            String::new(),
            "damaged: the profile's bookmarks",
        ),
    ];
    for (field, value, words) in cases {
        let found = question_problems(
            &reader(with(question_good(), &[(field, value.as_str())])),
            OLDER,
            HIGHER,
        );
        assert_eq!(found.len(), 1, "{field}: {found:?}");
        assert!(found[0].starts_with(words), "{field}: {found:?}");
    }
}

#[test]
fn the_profile_question_gets_two_bookmarks_files_and_a_release_one_major_version_higher() {
    let tmp = Temp::new("question-prepare");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("m");
    let (older, newer, _) = prepare_with(&src, &folder, &test_key(), QUESTION_SCRIPT).unwrap();
    assert_eq!((older.as_str(), newer.as_str()), ("159.0.8154.1300", "160.0.8154.1300"));
    for which in ["before", "after"] {
        let bookmarks = std::fs::read_to_string(folder.join(format!("bookmarks-{which}"))).unwrap();
        assert!(
            bookmarks.contains(&format!("https://example.com/{which}")),
            "{bookmarks}"
        );
    }
    let www = folder.join("www");
    let package = format!("thoron-{newer}-{VARIANT}-update.zip");
    let mut z = zip::open(&www.join(&package)).unwrap();
    let program = z
        .getinfo(&format!("ThoronPortable/Application/{newer}/thoron"))
        .unwrap()
        .clone();
    let bytes = z.read(&program, None).unwrap();
    assert_eq!(bytes, format!("\x7fELF name={newer}\0").as_bytes());
}

/// The browser asks nobody at a start with one of these switches, so the script may use none of them.
#[test]
fn the_profile_question_script_starts_the_copy_as_a_person_does() {
    let tmp = Temp::new("question-script");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("question");
    prepare_with(&src, &folder, &test_key(), QUESTION_SCRIPT).unwrap();
    let script = std::fs::read_to_string(folder.join("check.sh")).unwrap();
    for switch in [
        "--headless",
        "--no-startup-window",
        "--enable-automation",
        "--silent-launch",
    ] {
        assert!(!script.contains(switch), "{switch}");
    }
    assert!(!script.contains("DEVTOOLS@") && !script.contains("@PORT@"));
}

/// The results of a `--go-back` run that went well.
fn go_back_good() -> Vec<(&'static str, String)> {
    let mut files: Vec<(&'static str, String)> = vec![
        ("deps_exit", "0\n".into()),
        ("unpack_exit", "0\n".into()),
        ("per-user_exit", "0\n".into()),
        ("snapshot.txt", "yes\n".into()),
    ];
    for (case, act, major, no_copy) in GO_BACK_CASES {
        let new = if major { HIGHER } else { NEWER };
        let want = Expected {
            act,
            new,
            old: OLDER,
            major,
            no_copy,
        };
        let stays = act == Act::CalledOff;
        let put_back = major && act == Act::GoBack;
        let runs = if stays { new } else { OLDER };
        let mut log = String::new();
        if !stays {
            let reason = if put_back { "put_back" } else { "keep" };
            log = format!("20260101T000010Z went_back_as_asked running={new} crashed=0 back={OLDER} reason={reason}\n");
        }
        if put_back {
            log += &format!("20260101T000011Z local_state_put_back running={new} crashed=0\n");
        }
        log += &format!("20260101T000012Z start_good running={runs} crashed=0\n");
        let of = if put_back { "before" } else { "after" };
        let marked = r#"{"thoron_check_after_update":true}"#;
        for (what, text) in [
            ("drive.json", thoron_qa::py::compact(&as_wanted(&want))),
            ("current.txt", format!("{runs}\n")),
            ("running.txt", format!("{runs}\n")),
            (
                "passed-over.txt",
                if stays { String::new() } else { format!("{new}\n") },
            ),
            ("update.log", log),
            ("Bookmarks.txt", format!("https://example.com/{of}")),
            ("Local-State.txt", if put_back { "{}" } else { marked }.into()),
        ] {
            files.push((format!("{case}-{what}").leak(), text));
        }
    }
    files
}

#[test]
fn a_way_back_from_the_about_page_that_goes_well_passes() {
    let read = reader(go_back_good());
    assert_eq!(go_back_problems(&read, OLDER, NEWER, HIGHER), Vec::<String>::new());
    let said = go_back_said(&read);
    assert!(
        said.starts_with(&format!(
            "go-back: '{OLDER}'; called-off: '{NEWER}'; put-back: '{OLDER}'; "
        )),
        "{said}"
    );
}

#[test]
fn each_failure_of_the_way_back_is_named() {
    for (name, text, said) in [
        ("deps_exit", "1", "what the browser depends on did not install: "),
        ("unpack_exit", "1", "a package did not unpack: "),
        ("per-user_exit", "", "the install for one user failed: "),
        ("root-asked.txt", "77 sudo", "a process asked for root: 77 sudo"),
        (
            "snapshot.txt",
            "",
            "the first start across a major version took no snapshot",
        ),
        ("go-back-drive.json", "", "go-back: the page's run wrote nothing: "),
        ("called-off-current.txt", OLDER, "called-off: current names "),
        ("put-back-running.txt", "", "put-back: [] runs, not "),
        ("damaged-passed-over.txt", "", "damaged: passed-over is "),
        ("no-copy-update.log", "", "no-copy: update.log could not be read"),
        ("per-user-Bookmarks.txt", "", "per-user: Bookmarks could not be read"),
        (
            "put-back-Local-State.txt",
            "",
            "put-back: Local State could not be read",
        ),
    ] {
        let found = go_back_problems(&reader(with(go_back_good(), &[(name, text)])), OLDER, NEWER, HIGHER);
        assert_eq!(found.len(), 1, "{name}: {found:?}");
        assert!(found[0].starts_with(said), "{name}: {found:?}");
    }
}

#[test]
fn prepare_go_back_makes_the_two_later_archives_and_bookmarks() {
    let tmp = Temp::new("go-back-prepare");
    let src = super::browser_update::package(&tmp.path().join("old.tar.xz"), false);
    let folder = tmp.path().join("m");
    let (older, major, _) = prepare_with(&src, &folder, &test_key(), GO_BACK_SCRIPT).unwrap();
    let minor = bump(&older, 1).unwrap();
    let (major_part, rest) = older.split_once('.').unwrap();
    assert_eq!(major, format!("{}.{rest}", major_part.parse::<u32>().unwrap() + 1));
    for (archive, version) in [("minor.tar.xz", &minor), ("major.tar.xz", &major)] {
        let raw = pl::read_tar_xz(&folder.join(archive)).unwrap();
        let members = pl::tar_members(&raw).unwrap();
        let program = members
            .iter()
            .find(|m| m.0.name == format!("ThoronPortable/Application/{version}/thoron"))
            .unwrap();
        assert_eq!(program.1, format!("\x7fELF name={version}\0").as_bytes(), "{archive}");
        // the machine's script reads the version to start from here
        assert_eq!(&archive_version(&folder.join(archive)).unwrap(), version);
    }
    for which in ["before", "after"] {
        let bookmarks = std::fs::read_to_string(folder.join(format!("bookmarks-{which}"))).unwrap();
        assert!(
            bookmarks.contains(&format!("https://example.com/{which}")),
            "{bookmarks}"
        );
    }
}

#[test]
fn the_go_back_script_runs_the_cases_that_are_judged() {
    let cases: Vec<&str> = GO_BACK_CASES.iter().map(|(case, ..)| *case).collect();
    let script = GO_BACK_SCRIPT;
    assert!(script.contains(&format!("\nfor c in {}; do\n", cases.join(" "))));
    for file in [
        "drive.json",
        "running.txt",
        "current.txt",
        "passed-over.txt",
        "update.log",
        "Bookmarks.txt",
        "Local-State.txt",
    ] {
        assert!(script.contains(&format!("\"$out/$c-{file}\"")), "{file}");
    }
    assert!(script.contains("mkdir -p \"${PKG%/*}\""));
    // it goes back on a restart of its own: a person's copy, with no switch of the way back given to it
    for word in ["--thoron-go-back", "--thoron-test-crash", "--headless"] {
        assert!(!script.contains(word), "{word}");
    }
}
