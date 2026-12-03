// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-credits: the upstream-contributor list in CREDITS.md, regenerated from GitHub.

use std::process::ExitCode;

use thoron_common::pyargs::{Opt, Parser};

/// contributors.py's docstring, which argparse prints after the usage.
const DESCRIPTION: &str = "\
Regenerate the upstream-contributor list in CREDITS.md from GitHub.

Rewrites only the text between <!-- contributors:start --> and <!-- contributors:end -->.
Anonymous contributors are credited by name only (their e-mail is never written). Bots are excluded.
    thoron-credits --repo Alex313031/thorium --file CREDITS.md [--from-json FILE]
";

/// The command line, as contributors.py's argparse reads it.
fn parser() -> Parser {
    Parser::new(
        "thoron-credits",
        DESCRIPTION,
        vec![
            Opt::value("--repo").default("Alex313031/thorium"),
            Opt::value("--file").default("CREDITS.md"),
            Opt::value("--from-json").help("use a saved contributors JSON instead of calling GitHub"),
        ],
    )
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let options = match parser().parse(&args) {
        Ok(options) => options,
        Err(stop) => return ExitCode::from(stop.print() as u8),
    };
    let repo = options.get("--repo").unwrap_or("Alex313031/thorium");
    let file = options.get("--file").unwrap_or("CREDITS.md");
    match thoron_credits::run(repo, file, options.get("--from-json")) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            // what Python's traceback ends with
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
