// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Thoron's release tools (ROADMAP R track), one program with a command per tool, each the Rust program that
//! replaced the Python tool of the same name in tools/release: the same arguments, the same words and exit
//! status, the same files.
//!
//! - `version`: Thoron's version numbers and chrome/VERSION
//! - `changelog`: a release's notes
//! - `delta`: delta packages from one version's files to the next
//! - `portable`, `portable-linux`: the portable packages, their audits and the Linux update .zip
//! - `package-audit`, `pe-check`, `elf-check`, `symbols-check`: what a package holds, what its programs are built
//!   for, and whether kept symbols carry build-machine paths
//! - `authenticode`: Windows signatures (with signtool), and their check
//! - `apt-repo`: the signed flat APT repository (with gpg)
//! - `release`: the release itself: its checks, its folder, its signatures and its draft on GitHub
//! - `follow-up`: what a published release still owes (its long measurements), and their evidence
//!
//! The archives are written and read as Python's zipfile and tarfile write and read them, deflate as zlib does, so
//! the same files give the same bytes: zip and deflate by this crate, tar and xz by thoron-common.

pub mod apt_repo;
pub mod authenticode;
pub mod changelog;
pub mod delta;
pub mod elf_check;
pub mod package_audit;
pub mod page_load_gate;
pub mod pe_check;
pub mod perf_gate;
pub mod portable;
pub mod portable_linux;
pub mod py;
pub mod release;
pub mod run;
pub mod symbols_check;
pub mod version;
pub mod zip;

#[cfg(test)]
mod tests;

/// The tools, by their command name, with what each does.
pub const TOOLS: &[(&str, &str)] = &[
    ("version", "Thoron's version numbers and chrome/VERSION"),
    ("changelog", "a release's notes"),
    ("delta", "delta packages from one version's files to the next"),
    ("portable", "the Windows portable package and its audit"),
    (
        "portable-linux",
        "the Linux portable package, its audit and its update .zip",
    ),
    ("package-audit", "what a package holds"),
    ("pe-check", "what a Windows package's programs are built for and load"),
    ("elf-check", "what a Linux package's programs are built for"),
    ("symbols-check", "scan kept release symbols for private build paths"),
    ("authenticode", "Windows signatures with signtool, and their check"),
    ("apt-repo", "the signed flat APT repository, with gpg"),
    (
        "release",
        "the release: its checks, its folder, its signatures and its draft",
    ),
    (
        "follow-up",
        "what a published release still owes: its long measurements",
    ),
];

/// Runs one tool with its arguments (`argv` without the program's name), as its Python tool's `main` did.
pub fn main(argv: &[String], out: &mut dyn std::io::Write, err: &mut dyn std::io::Write) -> i32 {
    let usage = format!(
        "usage: thoron-release <tool> [arguments]\n\nThe tools:\n{}",
        TOOLS
            .iter()
            .map(|(n, h)| format!("    {n:<16}{h}\n"))
            .collect::<String>()
    );
    let Some(tool) = argv.first() else {
        let _ = write!(err, "{usage}");
        return 2;
    };
    let rest = &argv[1..];
    match tool.replace('_', "-").as_str() {
        "version" => version::main(rest, out, err),
        "changelog" => changelog::main(rest, out, err),
        "delta" => delta::main(rest, out, err),
        "portable" => portable::main(rest, out, err),
        "portable-linux" => portable_linux::main(rest, out, err),
        "package-audit" => package_audit::main(rest, out, err),
        "pe-check" => pe_check::main(rest, out, err),
        "elf-check" => elf_check::main(rest, out, err),
        "symbols-check" => symbols_check::main(rest, out, err),
        "authenticode" => authenticode::main(rest, out, err),
        "apt-repo" => apt_repo::main(rest, out, err),
        "release" => release::main(rest, out, err),
        "follow-up" => release::follow_up::main(rest, out, err),
        "-h" | "--help" => {
            let _ = write!(out, "{usage}");
            0
        }
        other => {
            let _ = write!(err, "thoron-release: unknown tool {other}\n\n{usage}");
            2
        }
    }
}
