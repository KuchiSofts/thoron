// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the Sandbox checks (the Python checks' tests, under the same names) and of what runs
//! inside the Sandbox. None starts a Sandbox, a browser or an installer.

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::{Map, Value};

mod browser_update_cases;
mod convert_from_json;
mod fake_system;
mod guide_click;
mod guide_logon;
mod guide_run;
mod guide_setpw;
mod install_logon;
mod logon;
mod pages;
mod published_update;
mod sandbox_browser_update_check;
mod sandbox_chrome_passwords_check;
mod sandbox_first_run_check;
mod sandbox_go_back_check;
mod sandbox_guides_check;
mod sandbox_import_chrome_firefox_check;
mod sandbox_import_extensions_check;
mod sandbox_import_guide_check;
mod sandbox_import_tabs_check;
mod sandbox_mini_installer_check;
mod sandbox_native_messaging_check;
mod sandbox_policy_netlog;
mod sandbox_portable_drive_check;
mod sandbox_portable_passphrase_check;
mod sandbox_portable_traces;
mod sandbox_profile_question_check;
mod sandbox_settings_import_check;
mod sandbox_smartscreen_check;
mod sandbox_start_guard_check;
mod sandbox_start_snapshot_check;
mod sandbox_thoron_setup_check;
mod sandbox_vivaldi_opera_check;
mod shared;
mod update_checks;
mod without_admin;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-qa-sandbox-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(thoron_common::paths::resolve(&root))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A JSON object (a dict of the Python tests) as the findings of a run.
pub fn object(value: Value) -> Map {
    value.into_object().unwrap_or_default()
}

/// `{**a, **b}`: the later parts' keys replace the earlier ones'.
pub fn merge(parts: &[&Map]) -> Map {
    let mut out = Map::new();
    for part in parts {
        for (k, v) in part.iter() {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}
