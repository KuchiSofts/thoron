// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-key-ceremony: makes Thoron's release keys offline, backs them up encrypted, restore-tests the backup and
//! unlocks the keys for a release (`--help` says how).

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let (mut out, mut err) = (io::stdout(), io::stderr());
    let mut ask = |prompt: &str| thoron_key_ceremony::getpass::getpass(prompt);
    let code = thoron_key_ceremony::cli::main_with(
        &argv,
        &mut thoron_key_ceremony::cli::Env {
            ceremony: thoron_key_ceremony::real(),
            ask: &mut ask,
            network_route: &thoron_key_ceremony::network_route,
            out: &mut out,
            err: &mut err,
        },
    );
    let _ = out.flush();
    ExitCode::from(code as u8)
}
