// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! The tests of tools/qa/tests, one module per Python test file and under the same names, and the tests of what
//! the Rust programs do themselves (Python's number and text formats, its JSON, argparse, zip and gzip).

mod test_adblock_update_check;
mod test_cpu_trace;
mod test_delta_apply_check;
mod test_identity_check;
mod test_perf_gate;
mod test_profile_check;
mod test_python;
mod test_sandbox_sse4_sde_check;
mod test_updater_handoff_check;
mod test_xn_file;

use std::fs;
use std::path::{Path, PathBuf};

/// A folder for one test, removed afterwards.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(name: &str) -> Temp {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "thoron-qa-{name}-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        ));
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

/// A JSON value written as JSON.
pub fn json(text: &str) -> thoron_common::pyjson::Value {
    thoron_common::pyjson::loads(text).unwrap()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// What a program's `cli` printed and returned.
pub fn run_cli(
    cli: fn(&[String], &mut dyn std::io::Write, &mut dyn std::io::Write) -> u8,
    args: &[&str],
) -> (u8, String, String) {
    let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli(&argv, &mut out, &mut err);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}
