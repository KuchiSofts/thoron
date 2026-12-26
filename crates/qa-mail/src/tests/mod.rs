// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the checks of this crate, the Python checks' tests under the same names (the tests of
//! what other checks share, the feeds, the mail server, the test key, are thoron-qa's). None starts a browser.

use std::fs;
use std::path::{Path, PathBuf};

use thoron_common::pyjson::Value;

mod about_updater;
mod about_updater_states;
mod mail;
mod mail_auto_backup;
mod mail_bridge;
mod mail_manage;
#[cfg(windows)]
mod mail_place;
mod mail_portable_bind;
mod mail_settings;
mod mail_signin;
mod mail_xn;
mod thoron_setup;
mod update_fuzz;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("thoron-qa-mail-{name}-{}-{n}", std::process::id()));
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

/// `dict(value, **changes)`: a copy of an object with some keys set.
pub fn with(value: &Value, changes: &[(&str, Value)]) -> Value {
    let mut out = value.clone();
    for (k, v) in changes {
        out[*k] = v.clone();
    }
    out
}
