// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-key-ceremony-sandbox: the key ceremony in a Windows Sandbox with no network (`--help` says how). In the
//! Sandbox the same program is the ceremony itself.

use std::io::{self, Write};
use std::process::ExitCode;
use thoron_key_ceremony::sandbox;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    if argv == [sandbox::IN_SANDBOX] {
        return ExitCode::from(sandbox::inside() as u8);
    }
    let (mut out, mut err) = (io::stdout(), io::stderr());
    let code = sandbox::main_with(&argv, &mut out, &mut err);
    let _ = out.flush();
    ExitCode::from(code as u8)
}
