// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/qa/tests (test_online_bench.py, test_soak.py, test_sandbox_check.py, test_codec_check.py,
//! test_video_check.py, test_safe_browsing_check.py, test_credits_check.py, test_glic_check.py,
//! test_language_detect_check.py, test_cookie_persistence_check.py, test_site_crash_check.py and
//! test_password_check.py) under the same names, and the ones for what this crate does itself. None starts a
//! browser.

use std::path::PathBuf;

mod own;
mod test_codec_check;
mod test_cookie_persistence_check;
mod test_credits_check;
mod test_glic_check;
mod test_language_detect_check;
mod test_online_bench;
mod test_password_check;
mod test_safe_browsing_check;
mod test_sandbox_check;
mod test_site_crash_check;
mod test_soak;
mod test_video_check;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        let base = std::env::temp_dir().join("thoron-qa-browser-tests");
        std::fs::create_dir_all(&base).unwrap();
        Temp(thoron_qa::files::mkdtemp(&format!("{name}-"), &base).unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `assertAlmostEqual(a, b, places=places)`: the difference rounds to 0 at that many places.
#[track_caller]
pub fn assert_almost(a: f64, b: f64, places: usize) {
    assert_eq!(
        thoron_qa::py::round(a - b, places),
        0.0,
        "{a} != {b} within {places} places"
    );
}

/// `assertAlmostEqual(a, b, delta=delta)`.
#[track_caller]
pub fn assert_near(a: f64, b: f64, delta: f64) {
    assert!((a - b).abs() <= delta, "{a} != {b} within {delta}");
}
