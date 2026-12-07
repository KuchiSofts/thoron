// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The part of `thoron-qa-sandbox sandbox-portable-drive-check` (the portable package on exFAT and FAT32 drives,
//! ROADMAP P2.8, P3.12) that other Sandbox checks use: why Windows Sandbox cannot be started now.

use std::path::Path;

use crate::sandbox_install_check::{sandbox_running, SANDBOX};

/// `sandbox_refusal()`: why Windows Sandbox cannot be started for this check; None when it can.
pub fn sandbox_refusal() -> Option<String> {
    if !Path::new(SANDBOX).is_file() {
        return Some("Windows Sandbox is not on".into());
    }
    if sandbox_running() {
        return Some("a Windows Sandbox already runs; only one can, and this check closes its own at the end".into());
    }
    None
}
