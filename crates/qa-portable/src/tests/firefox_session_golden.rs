// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The golden Firefox session: GoldenTests.test_it_is_the_session_that_was_built of the Python tests of the Firefox
//! session reader (the reader's own tests are in crates/firefox-sessions), and the profile's settings as the Python
//! tool wrote them.

use std::fs;

use super::session_import_check::golden_folder;
use crate::firefox_session_golden as maker;
use crate::session_golden as golden;

#[test]
fn test_it_is_the_session_that_was_built() {
    let data = fs::read(golden_folder().join("firefox").join("sessionstore.jsonlz4")).unwrap();
    let reading = thoron_firefox_sessions::read_firefox_session(&data).unwrap();
    let reading = golden::to_json(&reading.to_value()).unwrap();
    // Firefox headless calls its first window maximized; everything else is as built
    assert_eq!(
        maker::plan_problems(&reading).unwrap(),
        ["window 0: show_state is 'maximized', not 'normal'"]
    );
}

#[test]
fn test_the_profile_s_settings_are_the_python_tool_s() {
    let text = maker::user_js(4242);
    assert!(
        text.starts_with("user_pref(\"network.proxy.type\", 1);\nuser_pref(\"network.proxy.http\", \"127.0.0.1\");\n")
    );
    assert!(text.contains("user_pref(\"network.proxy.allow_hijacking_localhost\", false);\n"));
    assert!(text
        .ends_with("user_pref(\"browser.sessionstore.privacy_level\", 0);\nuser_pref(\"marionette.port\", 4242);\n"));
    assert_eq!(text.lines().count(), 30);
}
