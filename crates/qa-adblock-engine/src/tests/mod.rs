// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the Python checks (tools/qa/tests/test_adblock_*_check.py) under the same names, with every
//! assertion, and the ones for what this crate does itself (the local web server, SHA-1, the ad test page).
//! None starts a browser.

use std::fs;
use std::path::{Path, PathBuf};

mod cname;
mod cosmetic;
mod earlyhints;
mod header;
mod htmlfilter;
mod pages;
mod redirect;
mod server;
mod site_switch;
mod steps;
mod syntax;
mod uritransform;
mod worker;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-qa-adblock-{name}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Temp(root)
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
