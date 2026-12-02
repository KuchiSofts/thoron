// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-fuzz-sessions: mutated session files, read every way the import reads them, must never crash or hang.

use std::io;
use std::process::ExitCode;

use thoron_sessions::fuzz;
use thoron_sessions::pyrandom::Random;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let inputs = fuzz::corpus();
    let mutate = |rng: &mut Random| fuzz::mutate(rng, &inputs);
    let fuzzer = fuzz::fuzzer(&inputs, &mutate, &fuzz::check);
    // a crash is reported on one line with its seed, not where it happens
    let quiet = || std::panic::set_hook(Box::new(|_| {}));
    let code = fuzz::main_with(
        &fuzzer,
        &args,
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
        &quiet,
    );
    ExitCode::from(code as u8)
}
