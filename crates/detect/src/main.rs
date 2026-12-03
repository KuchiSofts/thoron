// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-detect: which browsers of the Chromium family this user has, and their profiles.

use std::io::{self, Write};
use std::process::ExitCode;

use thoron_common::pyargs::{Opt, Parser};

/// The help's description: the Python tool's docstring, its command lines as this program has them.
pub const DESCRIPTION: &str = "\
Which browsers of the Chromium family this Windows user has, and their profiles (ROADMAP P3.13, I9).

What an import offers is found here: Thorium, Chrome, Edge, Brave, Vivaldi, Opera, Opera GX and Chromium, each in
the folders of the current user only (never another user's, never a system-wide one), with the profiles its
`Local State` lists. A browser counts as running while its `lockfile` exists, so an import can ask for it to be
closed first (it never closes it). Nothing is read beyond `Local State` and the profile folders' names.

    thoron-detect            prints what it finds (profile names are the person's own)
    thoron-detect --json
";

/// The command line as the Python tool's argparse read it.
pub fn parser() -> Parser {
    Parser::new("thoron-detect", DESCRIPTION, vec![Opt::flag("--json")])
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let a = match parser().parse(&args) {
        Ok(a) => a,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    let found = thoron_detect::detect(&|name| std::env::var_os(name));
    let mut out = io::stdout().lock();
    let _ = if a.flag("--json") {
        out.write_all(&thoron_detect::to_json(&found))
            .and_then(|()| out.write_all(b"\n"))
    } else {
        out.write_all(&thoron_detect::to_text(&found))
    };
    ExitCode::SUCCESS
}
