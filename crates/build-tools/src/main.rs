// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-build: the helpers that build Thoron, one command each.

use std::process::ExitCode;

const USAGE: &str = "\
usage: thoron-build [-h]
                    {pipeline,buildinfo,source-tree,patch-edit,rebase-report,rebase-merge,release-args,rust-crates,wslconfig}
                    ...

The helpers that build Thoron, one command each (`thoron-build <command> --help` for its own help).

Commands:
    thoron-build pipeline preflight|apply|buildinfo ...   preflight checks, upstream's setup, the build record
    thoron-build buildinfo ...                            BUILDINFO.json, what a build was made from
    thoron-build source-tree export|verify|materialize    the browser's source on its pinned upstream commit
    thoron-build patch-edit snapshot|push ...             an edit of a built tree carried into its patch
    thoron-build rebase-report ...                        how the patch series fits a newer Chromium
    thoron-build rebase-merge ...                         the patch series moved to a newer Chromium
    thoron-build release-args compose|check ...           the release args.gn with Thoron's choices
    thoron-build rust-crates --src <chromium src>         Thoron's Rust crates vendored with gnrt
    thoron-build setup --chromium-src <src> ...           upstream's overlays, patch series and strings on a tree
    thoron-build setup-resume --chromium-src <src> ...    the setup's last two steps, after the series by hand
    thoron-build win-env [--build-root <folder>]          the build environment of a PowerShell window
    thoron-build wslconfig raise|restore|show             WSL's memory for a Linux build, restored after";

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let Some(command) = argv.first() else {
        eprintln!("thoron-build: a command is needed\n\n{USAGE}");
        return ExitCode::from(2);
    };
    if command == "-h" || command == "--help" {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match thoron_build::run(command, &argv[1..]) {
        Some(code) => ExitCode::from(code),
        None => {
            eprintln!("thoron-build: unknown command {command}\n\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
