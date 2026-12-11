// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-qa-portable: Thoron's checks of the portable copy, profiles and sessions, a command each, with the
//! arguments and the output of the Python checks they replace (see the library's docs).

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    // children get only the standard handles named for them, as from Python's subprocess
    thoron_common::python::keep_std_handles_from_children();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    ExitCode::from(thoron_qa_portable::main(&argv, &mut io::stdout(), &mut io::stderr()))
}
