// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of these checks in tools/qa/tests (test_portable_check.py, test_portable_launcher_check.py,
//! test_portable_update_check.py, test_launcher_variants_check.py, test_portable_passphrase_check.py,
//! test_passphrase_memory_check.py, test_profile_rehearsal.py, test_session_import_check.py, and the parts of
//! test_sandbox_portable_drive_check.py and tools/migrate/tests/test_firefox_sessions.py that test
//! portable_drive_events.py and firefox_session_golden.py), under the same names. None starts a browser, a
//! launcher, a Sandbox or a disk.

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
