// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tests of the commands (online-bench, soak, sandbox-check, codec-check, video-check, safe-browsing-check,
//! credits-check, glic-check, language-detect-check, cookie-persistence-check, restored-tab-check, site-crash-check
//! and password-check) under the same names, and the ones for what this crate does itself. None starts a browser.

use std::path::PathBuf;

mod own;
mod test_codec_check;
mod test_cookie_persistence_check;
mod test_credits_check;
mod test_glic_check;
mod test_internal_scheme_check;
mod test_language_detect_check;
mod test_online_bench;
mod test_page_load;
mod test_password_check;
mod test_restored_tab_check;
mod test_rust_readers_check;
mod test_safe_browsing_check;
mod test_sandbox_check;
mod test_site_crash_check;
mod test_soak;
mod test_update_perf;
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
