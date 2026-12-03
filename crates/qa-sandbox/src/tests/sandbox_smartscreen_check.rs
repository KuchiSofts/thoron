// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! tools/qa/tests/test_sandbox_smartscreen_check.py: the install guide's SmartScreen step (ROADMAP D.2), the
//! reading of the results.

use serde_json::json;

use super::{merge, object};
use crate::sandbox_smartscreen_check::*;

#[test]
fn test_the_warning_and_run_anyway_pass() {
    let found = object(
        json!({"marked": "[ZoneTransfer]\nZoneId=3", "warning": true, "more_info": true,
        "run_anyway": true, "installer_started": true}),
    );
    assert_eq!(problems(&found), Vec::<String>::new());
}

#[test]
fn test_no_warning_but_the_installer_started_passes() {
    let found = object(json!({"marked": "ZoneId=3", "warning": false, "started_without_warning": true}));
    assert_eq!(problems(&found), Vec::<String>::new());
}

#[test]
fn test_each_failure_is_named() {
    let base = object(
        json!({"marked": "ZoneId=3", "warning": true, "more_info": true, "run_anyway": true,
        "installer_started": true}),
    );
    assert_eq!(
        problems(&merge(&[&base, &object(json!({"run_anyway": false}))])).len(),
        1
    );
    assert_eq!(
        problems(&merge(&[&base, &object(json!({"installer_started": false}))])).len(),
        1
    );
    assert_eq!(problems(&object(json!({"marked": "", "warning": false}))).len(), 2);
}

#[test]
fn test_the_script_names_the_release_address() {
    assert!(RUN.contains(RELEASE_URL));
    assert!(!RUN.contains("__URL__"));
}
