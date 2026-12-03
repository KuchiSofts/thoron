// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! thoron-build: the helpers that build Thoron, each a command of its own (they replaced the Python tools of
//! tools/build with the same arguments, words, files and exit codes):
//!
//! - `pipeline`: preflight checks of the build drive, upstream's setup with reject detection, and `buildinfo`;
//! - `buildinfo`: BUILDINFO.json, what a build was made from, with no personal data;
//! - `source-tree`: the browser's source as an overlay on one pinned upstream commit (export, verify, materialize);
//! - `patch-edit`: an edit made in a built Chromium tree carried into its patch of the series;
//! - `rebase-report` and `rebase-merge`: how the series fits a newer Chromium, and moving it there;
//! - `release-args`: the release args.gn with Thoron's deliberate choices;
//! - `rust-crates`: Thoron's Rust crates vendored into a Chromium tree with gnrt;
//! - `wslconfig`: WSL's memory raised for a Linux build and the owner's .wslconfig restored byte for byte.

pub mod args;
pub mod buildinfo;
pub mod patch_edit;
pub mod pipeline;
pub mod py;
pub mod rebase_merge;
pub mod rebase_report;
pub mod release_args;
pub mod rust_crates;
pub mod source_tree;
pub mod wslconfig;

/// What `json.loads` raised, as the programs carry an exception.
impl From<thoron_common::pyjson::Error> for py::Failure {
    fn from(error: thoron_common::pyjson::Error) -> py::Failure {
        py::Failure::new(error.qualified_name(), error.to_string())
    }
}

#[cfg(test)]
mod tests;

/// Ends the program as Python's traceback would: its last line on stderr, exit status 1.
pub fn crash(failure: &py::Failure) -> u8 {
    eprintln!("{}", failure.traceback_line());
    1
}

/// The commands, with the module that runs each.
pub const COMMANDS: [&str; 9] = [
    "buildinfo",
    "patch-edit",
    "pipeline",
    "rebase-merge",
    "rebase-report",
    "release-args",
    "rust-crates",
    "source-tree",
    "wslconfig",
];

/// Runs one command with its arguments; the exit status.
pub fn run(command: &str, argv: &[String]) -> Option<u8> {
    let prog = format!("thoron-build {command}");
    Some(match command {
        "buildinfo" => buildinfo::main(&prog, argv),
        "patch-edit" => patch_edit::main(&prog, argv),
        "pipeline" => pipeline::main(&prog, argv),
        "rebase-merge" => rebase_merge::main(&prog, argv),
        "rebase-report" => rebase_report::main(&prog, argv),
        "release-args" => release_args::main(&prog, argv),
        "rust-crates" => rust_crates::main(&prog, argv),
        "source-tree" => source_tree::main(&prog, argv),
        "wslconfig" => wslconfig::main(&prog, argv),
        _ => return None,
    })
}
