// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `linux-browser-update-check --badge` (ROADMAP P3.33) and `--two-at-once` (P3.36): the reading of
//! the app menu, what the results say, and the scripts the machine runs. None starts a machine or a browser.

use std::sync::Mutex;

use thoron_common::pyjson::json;
use thoron_qa::about_updater_states_check::test_key;

use super::{reader, Temp};
use crate::browser_update::*;
use crate::update_cases::*;

const OLDER: &str = "160.0.8195.4501";
const NEWER: &str = "160.0.8195.4502";

/// The browser window's accessibility tree with the app menu open and the badge's item in it, as
/// chrome://accessibility dumps it (cut from a run of the test build, the badge's line added).
const TREE: &str =
    "id=132 window class_name=BrowserRootView name=Accessibility Internals - Thoron name_from=attribute \
url=chrome://accessibility/ (0, 0)-(1050, 780) \n\
++++++++++id=240 popUpButton FOCUSABLE class_name=BrowserAppMenuButton name=Update name_from=attribute \
offset_container_id=88 (0, 6)-(80, 34) action=open haspopup=menu \n\
++id=969 window class_name=MenuHostRootView name_from=attributeExplicitlyEmpty (0, 0)-(364, 671) \n\
++++id=962 menuBar VERTICAL class_name=MenuScrollViewContainer offset_container_id=969 (0, 0)-(364, 671) \n\
++++++++id=664 menu VERTICAL class_name=SubmenuView offset_container_id=966 (0, 0)-(364, 663) haspopup=menu \n\
++++++++++id=660 menuItem FOCUSABLE class_name=MenuItemView name=Thoron 0.1.2 is available name_from=attribute \
offset_container_id=664 (0, 0)-(364, 29) action=select setsize=23 posinset=1 selected=false \n\
++++++++++id=662 menuItem FOCUSABLE class_name=MenuItemView name=New tab Ctrl+T name_from=attribute \
offset_container_id=664 (0, 0)-(364, 29) action=select setsize=23 posinset=2 key_shortcuts=t selected=false \n\
++++++++++id=673 menuItemSeparator class_name=MenuSeparator offset_container_id=664 (0, 87)-(364, 17) \n\
++++++++++id=792 menuItem FOCUSABLE class_name=MenuItemView name=Zoom name_from=attribute offset_container_id=664 \n\
++++++++++++id=795 menuItem FOCUSABLE class_name=InMenuImageButton name=Make text smaller name_from=attribute \n";

#[test]
fn the_menu_and_its_button_are_read_from_the_accessibility_tree() {
    assert_eq!(
        menu_items(TREE),
        ["Thoron 0.1.2 is available", "New tab Ctrl+T", "Zoom"]
    );
    assert_eq!(button_name(TREE), "Update");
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

/// The results of a `.deb` copy that showed the badge and installed nothing.
fn badge_good() -> Vec<(&'static str, String)> {
    let drive = json!({"texts": ["Checking for updates",
                                 "Thoron 0.1.2 (160.0.8195.4502) is available: this copy was installed by your system's \
                                  package manager, which also updates it"],
                       "errors": [], "button": "Update", "button_name": "Update",
                       "menu": ["Thoron 0.1.2 is available", "New tab Ctrl+T"], "tries": 1});
    [
        ("install_exit", "0".to_string()),
        ("started", "yes".into()),
        ("drive-badge.json", thoron_qa::py::compact(&drive)),
        (
            "served.txt",
            "200 /KuchiSofts/thoron/releases/latest/download/update.json\n\
             200 /KuchiSofts/thoron/releases/latest/download/update.json.sig"
                .into(),
        ),
        ("version-before.txt", "160.0.8195.4501-1".into()),
        ("version-after.txt", "160.0.8195.4501-1".into()),
        ("verify_exit", "0".into()),
        ("verify.txt", String::new()),
        ("closed", "yes".into()),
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
    assert!(badge_said(&reader(badge_good())).ends_with("the app menu button 'Update' and 2 items"));
}

#[test]
fn each_failure_of_the_badge_is_named() {
    let drive = |button: &str, menu: &[&str]| {
        thoron_qa::py::compact(
            &json!({"texts": ["Thoron 0.1.2 (x) is available"], "errors": ["menu, try 1: x"],
                                       "button": button, "menu": menu}),
        )
    };
    let error_label = drive("Error", &["Thoron 0.1.2 is available"]);
    let no_item = drive("Update", &["New tab Ctrl+T"]);
    let cases: [(&'static str, &str, &str); 8] = [
        (
            "drive-badge.json",
            &error_label,
            "the app menu button says 'Error', not 'Update'",
        ),
        (
            "drive-badge.json",
            &no_item,
            "the app menu has no 'Thoron 0.1.2 is available' (['New tab Ctrl+T']",
        ),
        (
            "served.txt",
            "200 /KuchiSofts/thoron/releases/download/v0.1.2/thoron-160.0.8195.4502-linux-x64-avx2-update.zip",
            "nothing installed: the package was asked for",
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
                                                "button": "Update", "menu": ["Thoron 0.1.2 is available"]}));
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
                 20260101T000200Z download_done version={NEWER}\n\
                 20260101T000201Z apply_package version={NEWER} current={NEWER} result=already_current code=11\n\
                 20260101T000201Z installed version={NEWER} thoron=0.1.2 installed={OLDER}\n"
            ),
        ),
        ("both-closed", "yes".into()),
        ("current-after.txt", format!("{NEWER}\n{OLDER}")),
        ("folders-after.txt", format!("{OLDER}\n{NEWER}\nUpdate\ncurrent")),
        ("files-per-folder.txt", format!("{OLDER} 283\n{NEWER} 283\nUpdate 2")),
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
    // the other may also have looked after the install: no busy, its install found the version current
    let log = format!(
        "20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z apply_package version={NEWER} result=already_current code=11\n"
    );
    let relaunch =
        thoron_qa::py::compact(&json!({"texts": ["Nearly up to date! Relaunch Thoron to finish updating."]}));
    let found = two_problems(
        &reader(with(
            two_good(),
            &[
                ("update.log", &log),
                ("again-on", ""),
                ("drive-update-9336.json", &relaunch),
            ],
        )),
        OLDER,
        NEWER,
    );
    assert_eq!(found, Vec::<String>::new());
    let said = two_said(&reader(two_good()));
    assert!(
        said.starts_with("9335: Checking for updates | Updating Thoron (40%) | Nearly"),
        "{said}"
    );
    assert!(said.contains("; 9336 again: Checking for updates"), "{said}");
}

#[test]
fn each_failure_of_two_at_once_is_named() {
    let two_installs = format!(
        "20260101T000000Z busy\n20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000012Z apply_package version={NEWER} result=done code=0\n"
    );
    let failed = format!(
        "20260101T000000Z busy\n20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z apply_package version={NEWER} result=io_error code=7\n"
    );
    let never_met = format!("20260101T000011Z apply_package version={NEWER} result=done code=0\n");
    let install_failed = format!(
        "20260101T000000Z busy\n20260101T000011Z apply_package version={NEWER} result=done code=0\n\
         20260101T000201Z failed version={NEWER} reason=install_failed\n"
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
            format!("{OLDER} 283\n{NEWER} 120"),
            "so the update is not whole",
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
    ] {
        assert!(two.contains(words), "{words}");
    }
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
