// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tests of these checks (portable-check, portable-launcher-check, portable-update-check,
//! launcher-variants-check, portable-passphrase-check, passphrase-memory-check, profile-rehearsal and
//! session-import-check, and the parts of the tests of `thoron-qa-sandbox sandbox-portable-drive-check` and of the
//! Firefox session reader that test portable-drive-events and firefox-session-golden), under the same names. None
//! starts a browser, a launcher, a Sandbox or a disk.

use std::fs;
use std::path::{Path, PathBuf};

mod firefox_session_golden;
mod launcher_variants_check;
mod passphrase_memory_check;
mod portable_check;
mod portable_drive_events;
mod portable_launcher_check;
mod portable_passphrase_check;
mod portable_update_check;
mod profile_rehearsal;
mod session_golden;
mod session_import_check;
mod util;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-qa-portable-{name}-{}-{n}", std::process::id()));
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

/// A file with its folders made.
pub fn put(path: &Path, data: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// What a check printed.
pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Arguments as the command line gives them.
pub fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}
