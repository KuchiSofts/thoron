// Copyright 2026 KuchiSofts. Use of this source code is governed by a BSD-style license that can be found in the
// LICENSE file.

//! Security checks of upstream changes and releases: what a change adds, binaries, CRX signatures, release copies,
//! patch deltas.
//!
//! The checks run before every upstream merge and before every release. They only read; they never run anything
//! from the code or archives they inspect. Each module is one tool, with the output, exit codes and refusals of the
//! Python tool it replaced (tools/audit):
//! - [`audit_diff`]: what a revision adds relative to a base revision (binaries, submodules, CI workflows, network
//!   endpoints, suspicious patterns, security-feature changes);
//! - [`patch_delta`]: what changed inside the patch files between two revisions;
//! - [`crx_id`]: whether a CRX3 extension package is signed by the key of its declared ID;
//! - [`binary_policy`]: whether the repository carries only the binaries its allowlist records;
//! - [`compare_release`]: whether an installed copy is byte-identical to the release ZIP;
//! - [`chrome_watch`]: whether Chrome's latest Stable Desktop release is ahead of `source/UPSTREAM.json` (S.9).
//!
//! Text is read as Python 3.12 reads it (its regular expressions, whitespace, digits, `lower()`, `urlparse`, ZIP
//! files and their bzip2 and LZMA members, [`zip`], [`bzip2`], [`lzma`]), so a hostile change cannot look different
//! to these tools than it did to the Python ones.

pub mod audit_diff;
pub mod binary_policy;
pub mod bzip2;
pub mod chrome_watch;
pub mod compare_release;
pub mod crx_id;
pub mod help;
pub mod lzma;
pub mod patch_delta;
pub mod py;
pub mod pychars;
pub mod pyre;
pub mod url;
pub mod zip;

#[cfg(test)]
mod tests;
