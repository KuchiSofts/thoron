// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-installer-stand-in: the installer of `thoron-qa-mail thoron-setup-check` that ends with a code the check
//! chooses. It ends at once, whatever it is given, with the code in THORON_STAND_IN_EXIT, or 0 (an install, ROADMAP
//! P3.45) without it; ThoronSetup passes its own environment on to the installer it runs.

use std::process::ExitCode;

fn main() -> ExitCode {
    // every program of the workspace shows its usage with --help (the Rust tools' check in CI)
    if std::env::args().nth(1).as_deref() == Some("--help") {
        println!(
            "usage: thoron-installer-stand-in [anything]\n\nThe installer of thoron-qa-mail thoron-setup-check: \
             it ends at once, whatever it is given, with the code in THORON_STAND_IN_EXIT (0 without it)."
        );
        return ExitCode::SUCCESS;
    }
    let code = std::env::var("THORON_STAND_IN_EXIT")
        .ok()
        .and_then(|code| code.parse::<u8>().ok())
        .unwrap_or(0);
    ExitCode::from(code)
}
