// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of the Python checks (the Linux checks, the Widevine check and the netlog hosts check) under the same
//! names, with every assertion, and the ones for what this crate does itself (the certificate, the VM's results, the
//! stand-in for github.com, the file server). None starts a test machine or a browser.

use std::path::{Path, PathBuf};

use crate::machine::Steps;

mod browser_update;
mod crash_no_upload;
mod netlog;
mod own;
mod problems;
mod report;
mod shown;
mod steps;
mod update_cases;
mod update_from_previous;
mod update_variant;

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let path = std::env::temp_dir().join(format!("thoron-qa-linux-{}-{name}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `read(name)` of the given result files ("" for the others).
pub fn reader(files: Vec<(&'static str, String)>) -> impl Fn(&str) -> String {
    move |name: &str| {
        files
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    }
}

/// `{k: v for k, v in found.items() if v}`: the steps that failed, with their issues.
pub fn failing(steps: &Steps) -> Steps {
    steps.iter().filter(|(_, issues)| !issues.is_empty()).cloned().collect()
}

/// `[s for s, v in got.items() if v]`.
pub fn failed_names(steps: &Steps) -> Vec<String> {
    steps
        .iter()
        .filter(|(_, issues)| !issues.is_empty())
        .map(|(s, _)| s.clone())
        .collect()
}

/// chrome://sandbox of a browser whose sandbox is on (the SANDBOX of the Python tests of
/// `thoron-qa linux-package-check`).
pub const SANDBOX: &str = "Sandbox Status
Layer 1 Sandbox  Namespace
PID namespaces  Yes
Network namespaces  Yes
Seccomp-BPF sandbox  Yes
Seccomp-BPF sandbox supports TSYNC  Yes
Ptrace Protection  Yes
You are adequately sandboxed.";
