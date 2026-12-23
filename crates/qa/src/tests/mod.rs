// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The Python tools' tests (those of `thoron-qa bench`, `sandbox-install-check`, `wsl-test-vm` and
//! `linux-package-check`, the shared parts' tests of the ad blocking checks, the tests of what other checks import
//! from a check (mail, netlog_hosts, shared_adblock, shared_checks)) under the same names, and the ones for what
//! this crate does itself (the WebSocket, local HTTP, Python's ways of writing
//! values, the command line). None starts a browser, a Sandbox or a WSL machine.

use std::fs;
use std::path::{Path, PathBuf};

mod adblock;
mod bench;
mod bench_build;
mod binary;
mod cdp;
mod files;
mod fuzz_run;
mod http;
mod linux_package_check;
mod mail;
mod netlog_hosts;
mod parity;
mod process;
mod py;
mod sandbox_install_check;
mod setting;
mod shared_adblock;
mod shared_checks;
mod static_files;
mod uia;
mod way_back_page;
#[cfg(windows)]
mod win;
mod wsl_test_vm;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-qa-{name}-{}-{n}", std::process::id()));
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
