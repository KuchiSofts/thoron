// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-detect: the browsers of the Chromium family this user has, and their profiles.

use std::process::ExitCode;

const USAGE: &str = "\
Which browsers of the Chromium family this user has, and their profiles (the names are the person's own).

Usage:
    thoron-detect            what it finds, for a person
    thoron-detect --json     the same as JSON";

fn main() -> ExitCode {
    let mut json = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--json" => json = true,
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("thoron-detect: unknown argument {other}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let found = thoron_detect::detect(&|name| std::env::var_os(name));
    if json {
        println!("{}", thoron_detect::to_json(&found));
    } else {
        print!("{}", thoron_detect::to_text(&found));
    }
    ExitCode::SUCCESS
}
