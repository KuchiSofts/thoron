// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-update-manifest: builds, checks, signs and verifies Thoron's update manifest (`--help` says how).

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (mut out, mut err) = (io::stdout().lock(), io::stderr().lock());
    let code = thoron_update_manifest::cli::main_with(
        &argv,
        &mut thoron_update_manifest::cli::Env {
            now,
            private_key: None,
            out: &mut out,
            err: &mut err,
        },
    );
    let _ = out.flush();
    ExitCode::from(code as u8)
}
