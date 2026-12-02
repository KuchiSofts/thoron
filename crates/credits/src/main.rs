// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-credits: the upstream-contributor list in CREDITS.md, regenerated from GitHub.

use std::process::ExitCode;

use thoron_pytext::args::{parse, ArgError, Spec};

const USAGE: &str = "\
Regenerate the upstream-contributor list in CREDITS.md from GitHub.

Rewrites only the text between <!-- contributors:start --> and <!-- contributors:end -->.
Anonymous contributors are credited by name only (their e-mail is never written). Bots are excluded.
    thoron-credits --repo Alex313031/thorium --file CREDITS.md [--from-json FILE]

    --repo        the GitHub repository (default: Alex313031/thorium)
    --file        the file to rewrite (default: CREDITS.md)
    --from-json   use a saved contributors JSON instead of calling GitHub";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let specs = [Spec::value("--repo"), Spec::value("--file"), Spec::value("--from-json")];
    let options = match parse(&args, &specs) {
        Ok(options) => options,
        Err(ArgError::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(ArgError::Usage(text)) => {
            eprintln!("thoron-credits: {text}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let repo = options.value("--repo").unwrap_or("Alex313031/thorium");
    let file = options.value("--file").unwrap_or("CREDITS.md");
    match thoron_credits::run(repo, file, options.value("--from-json")) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("thoron-credits: {e}");
            ExitCode::from(1)
        }
    }
}
