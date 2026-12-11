// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-mail about-updater-check`: the parts of the check that do not need a browser.

use thoron_common::pyjson::json;

use super::with;
use crate::about_updater_check::{github_lines, judge};

fn asked(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| n.to_string()).collect()
}

#[test]
fn test_github_names_are_found_once_and_others_are_not() {
    let log = "{\"host\":\"github.com\"} \"url\":\"https://github.com/KuchiSofts/thoron/releases/latest/download/update.json\" \
               \"objects.githubusercontent.com\" \"release-assets.githubusercontent.com\" \"example.com\" \
               \"notgithub.company\"";
    assert_eq!(
        github_lines(log),
        [
            "github.com",
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com"
        ]
    );
    assert!(github_lines("{\"host\":\"ublockorigin.github.io\"}").is_empty());
}

#[test]
fn test_without_a_key_nothing_is_shown_or_asked() {
    assert!(judge(&json!({"found": true, "shown": false}), &[], false)
        .unwrap()
        .is_empty());
    assert_eq!(
        judge(&json!({"found": true, "shown": true, "text": "x"}), &[], false)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        judge(&json!({"found": true, "shown": false}), &asked(&["github.com"]), false)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(judge(&json!({"found": false}), &[], false).unwrap().len(), 1);
}

#[test]
fn test_with_a_key_a_line_is_shown_and_github_is_asked() {
    assert!(
        judge(&json!({"found": true, "shown": true}), &asked(&["github.com"]), true)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        judge(&json!({"found": true, "shown": false}), &[], true).unwrap().len(),
        2
    );
}

#[test]
fn test_the_line_under_the_version_names_chromium() {
    let ok = json!({"found": true, "shown": true, "based": "Based on Chromium 159.0.8154.34"});
    let github = asked(&["github.com"]);
    assert!(judge(&ok, &github, true).unwrap().is_empty());
    // a build without the line
    assert!(judge(&with(&ok, &[("based", json!(""))]), &github, true)
        .unwrap()
        .is_empty());
    let found = judge(
        &with(&ok, &[("based", json!("Based on Thoron 159.0.8154.34"))]),
        &github,
        true,
    )
    .unwrap();
    assert!(found.iter().any(|p| p.contains("not 'Based on Chromium'")), "{found:?}");
}

#[test]
fn test_the_messages_are_python_s() {
    let found = judge(
        &json!({"found": true, "shown": true, "text": "Thoron is up to date", "based": "Based on Thoron 1"}),
        &asked(&["github.com", "objects.githubusercontent.com"]),
        false,
    )
    .unwrap();
    assert_eq!(
        found,
        [
            "page: the line under the version says 'Based on Thoron 1', not 'Based on Chromium'",
            "page: without a key, an update line is shown: 'Thoron is up to date'",
            "network: without a key, the updater asked github.com, objects.githubusercontent.com",
        ]
    );
}

// from qa-linux, which had a copy of the check (the same names as above, other assertions)
mod from_qa_linux {
    use thoron_common::pyjson::json;

    use crate::about_updater_check::{github_lines, judge};

    #[test]
    fn test_github_names_are_found_once_each() {
        let log =
            "\"host\":\"GitHub.com\" \"url\":\"https://objects.githubusercontent.com/x\" github.com notgithub.com";
        assert_eq!(github_lines(log), ["github.com", "objects.githubusercontent.com"]);
        assert_eq!(github_lines("nothing here"), Vec::<String>::new());
    }

    #[test]
    fn test_without_a_key_nothing_is_shown_or_asked() {
        let quiet = json!({"found": true, "shown": false, "text": "", "based": "Based on Chromium 159"});
        assert_eq!(judge(&quiet, &[], false).unwrap(), Vec::<String>::new());
        let asked = judge(&quiet, &["github.com".into()], false).unwrap();
        assert_eq!(asked, ["network: without a key, the updater asked github.com"]);
        let thoron = json!({"found": true, "shown": false, "based": "Based on Thoron"});
        assert_eq!(
            judge(&thoron, &[], false).unwrap(),
            ["page: the line under the version says 'Based on Thoron', not 'Based on Chromium'"]
        );
    }

    #[test]
    fn test_with_a_key_the_line_shows_and_github_is_asked() {
        let shown = json!({"found": true, "shown": true, "text": "x"});
        assert_eq!(
            judge(&shown, &["github.com".into()], true).unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            judge(&json!({"found": false}), &[], true).unwrap(),
            ["page: the About page's update line was not found"]
        );
    }
}
