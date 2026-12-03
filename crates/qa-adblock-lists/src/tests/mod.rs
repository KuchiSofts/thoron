// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python checks' unit tests (tools/qa/tests), under the same names, and [`golden`]: what the Python checks
//! gave for fixed inputs, which the Rust ones must give too.

mod golden;
mod test_adblock_backup_check;
mod test_adblock_breakage;
mod test_adblock_context_check;
mod test_adblock_i18n_check;
mod test_adblock_icon_check;
mod test_adblock_live_update_check;
mod test_adblock_menulists_check;
mod test_adblock_proof;
mod test_adblock_resources_check;
mod test_adblock_trust_check;
mod test_parts;
mod test_ublock_backup_import;
mod test_ui_look_check;
mod test_windows_security_check;

use std::path::PathBuf;

/// A folder of its own for a test, removed when dropped.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(prefix: &str) -> TempDir {
        TempDir(thoron_qa::files::mkdtemp(prefix, &std::env::temp_dir()).expect("a temporary folder"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        thoron_qa::files::rmtree(&self.0);
    }
}

/// `repr()` of a list of texts.
pub fn repr(items: &[String]) -> String {
    thoron_common::python::list(items)
}
