// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! `thoron-qa-portable session-golden`'s reading of the session it built, against what the Python tool said of it.

use thoron_common::pyjson::json;

use crate::session_golden::{expected_plan, plan_problems};

#[test]
fn test_a_closed_window_that_was_not_open_is_named_as_python_named_it() {
    let base = "http://127.0.0.1:47615/p/";
    let want = expected_plan(base, true);
    let mut got = want.clone();
    assert_eq!(plan_problems(&want, &got), Vec::<String>::new());
    // f"...: {listed}": a list as its repr, a text as it is
    got["closed_windows"] = json!([["http://x.test/a"], "x"]);
    assert_eq!(
        plan_problems(&want, &got),
        vec![
            "a recently closed window that was not open: ['http://x.test/a']".to_string(),
            "a recently closed window that was not open: x".to_string()
        ]
    );
}
