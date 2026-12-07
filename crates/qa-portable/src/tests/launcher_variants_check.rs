// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Tests of the parts of `thoron-qa-portable launcher-variants-check` that do not need the launcher: the Python check's
//! tests.

use crate::launcher_variants_check as lv;

#[test]
fn test_a_start_says_nothing_and_a_refusal_says_why() {
    assert!(lv::judge(0, "", 0, None));
    assert!(!lv::judge(0, "a message", 0, None));
    assert!(lv::judge(3, "made for processors with AVX-512", 3, Some("AVX-512")));
    assert!(!lv::judge(3, "", 3, Some("AVX-512")));
    assert!(!lv::judge(0, "", 3, Some("AVX-512")));
}

#[test]
fn test_every_known_variant_and_every_refusal_is_a_case() {
    let texts: Vec<Option<&str>> = lv::CASES.iter().map(|c| c.0).collect();
    for name in [
        Some("win-x64-avx2\n"),
        Some("win-x64-sse4\n"),
        Some("win-x64-avx512\n"),
        None,
    ] {
        assert!(texts.contains(&name), "{name:?}");
    }
    assert!(lv::CASES.iter().any(|c| c.2 == 3 && c.3 == Some("does not know")));
    assert!(lv::CASES.iter().any(|c| c.2 == 3 && c.3 == Some("too old")));
}
