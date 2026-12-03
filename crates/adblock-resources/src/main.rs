// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-adblock-resources: signs Thoron adblock's scriptlets and stand-ins, and checks a signed copy
//! (`--help` says how).

use std::io::{self, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let (mut out, mut err) = (io::stdout().lock(), io::stderr().lock());
    let code = thoron_adblock_resources::main_with(&argv, &mut out, &mut err);
    let _ = out.flush();
    ExitCode::from(code as u8)
}
