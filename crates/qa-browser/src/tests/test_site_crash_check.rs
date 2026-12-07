// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of `thoron-qa-browser site-crash-check`: the parts of the check that do not need a browser.

use crate::site_crash_check as sc;

#[test]
fn test_only_a_crash_counts() {
    assert!(sc::crashed_in_error(
        "Runtime.evaluate: {'code': -32000, 'message': 'Target crashed'}"
    ));
    assert!(!sc::crashed_in_error(
        "Runtime.evaluate: Execution context was destroyed."
    ));
    assert!(sc::DEFAULT_URLS.iter().all(|u| u.starts_with("https://discord.com/")));
}
